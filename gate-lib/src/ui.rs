// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Fishcord's native settings page, injected into Discord Phoenix's User Settings.
//!
//! The page takes over Phoenix's flag-gated `Other -> Phoenix Dev` page (page 25 on the supported
//! 2.0.101652 build): its visibility guard is lowered by one, its label/id renamed to Fishcord,
//! and the shared `host::section` render function is hooked so page 25 draws our plugin list with
//! native Mana switches. Toggling a switch calls Fishcord's local control API on the proxy port,
//! which updates the live config immediately.
//!
//! Addresses are RVAs for Phoenix 2.0.101652 (verified by matching the bytes at each site before
//! anything is patched; unsupported builds simply keep their own settings page).

use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64)
    -> *mut c_void;
}

// ---- Phoenix 2.0.101652 profile -----------------------------------------------------------------

const HOST_SECTION_RVA: usize = 0xa5f56f1;
const HOST_SECTION_RET: usize = 0xa5f5702;
const HOST_SECTION_PROLOGUE: [u8; 17] = [
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x53, 0x48, 0x81, 0xec, 0x48, 0x02, 0x00,
    0x00,
];
const PAGE_OFFSET: usize = 1556;
const PAGE_NUMBER: u8 = 25;

const VISIBILITY_CMP_RVA: usize = 0x12b46189;
const VISIBILITY_EXPECT: [u8; 3] = [0x83, 0xfa, 0x10];
const VISIBILITY_PATCH: [u8; 3] = [0x83, 0xfa, 0x0f];

const LABEL_RVA: usize = 0x54072c0;
const LABEL_EXPECT: &[u8] = b"Phoenix Dev";
const LABEL_PATCH: &[u8] = b"Fishcord UI";
const ID_SUFFIX_RVA: usize = 0x54072d3;
const ID_SUFFIX_EXPECT: &[u8] = b"PHOENIX";
const ID_SUFFIX_PATCH: &[u8] = b"FISHCORD";

const DIV_NEW_RVA: usize = 0x1515c0f0;
const DIV_FLEX_RVA: usize = 0x151a0ee0;
const DIV_FLEX_COL_RVA: usize = 0x151a1200;
const DIV_STYLE_MUT_RVA: usize = 0x15181c40;
const DIV_CHILD_DIV_RVA: usize = 0x1501b400;
const DIV_INTO_ANY_RVA: usize = 0x151a1390;
const TEXT_BLOCK_RVA: usize = 0xa5f87ee;
const SWITCH_NEW_RVA: usize = 0x11394f42;
const SWITCH_INTO_DIV_RVA: usize = 0xa6290fa;
const ALLOC_OR_OOM_RVA: usize = 0xab6abdb;
const CALLER_LOC_RVA: usize = 0x193ffff0;

// Mana Switch field offsets / sizes (GpuiLayout::switch).
const SWITCH_LABEL: usize = 152;
const SWITCH_DESCRIPTION: usize = 176;
const SWITCH_ON_CHANGE: usize = 576;

// gpui::StyleRefinement field offsets (GpuiLayout::style).
const STYLE_SIZE_W: usize = 488;
const STYLE_MAX_W: usize = 520;
const STYLE_GAP: [usize; 2] = [440, 448];
const STYLE_ALIGN_ITEMS: usize = 633;

const W_FULL: u64 = 0x3F80_0000_0000_0002;
const ALIGN_CENTER: u8 = 4;

fn gpui_px(px: f32) -> u64 {
    (px.to_bits() as u64) << 32
}

// ---- scratch structs ----------------------------------------------------------------------------

#[repr(C, align(16))]
struct RawDiv([u8; 0x100]);
impl RawDiv {
    fn zeroed() -> Self {
        Self([0; 0x100])
    }
}

#[repr(C, align(16))]
struct RawSwitch([u8; 0x800]);
impl RawSwitch {
    fn zeroed() -> Self {
        Self([0; 0x800])
    }
    fn put<T>(&mut self, at: usize, value: T) {
        if at + std::mem::size_of::<T>() <= self.0.len() {
            unsafe {
                self.0
                    .as_mut_ptr()
                    .add(at)
                    .cast::<T>()
                    .write_unaligned(value);
            }
        }
    }
}

#[repr(C, align(8))]
struct RawAny([u8; 0x20]);

#[repr(C)]
struct SharedString {
    tag: u8,
    pad: [u8; 7],
    ptr: *const u8,
    len: usize,
}

impl SharedString {
    fn static_str(s: &'static str) -> Self {
        Self {
            tag: 0x18,
            pad: [0; 7],
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }
}

#[repr(C)]
struct RcInner {
    strong: usize,
    weak: usize,
    action_id: u64,
}

#[repr(C)]
struct RcFnVtbl {
    drop_in_place: *const c_void,
    size: usize,
    align: usize,
    call_once: *const c_void,
    call_mut: *const c_void,
    call: *const c_void,
    extra: *const c_void,
}

unsafe impl Sync for RcFnVtbl {}
unsafe impl Send for RcFnVtbl {}

type DivNewFn = unsafe extern "C" fn(*mut RawDiv, *const c_void) -> *mut RawDiv;
type DivMutFn = unsafe extern "C" fn(*mut RawDiv, *mut RawDiv) -> *mut RawDiv;
type DivStyleMutFn = unsafe extern "C" fn(*mut RawDiv) -> *mut u8;
type DivChildDivFn = unsafe extern "C" fn(*mut RawDiv, *mut RawDiv, *mut RawDiv) -> *mut RawDiv;
type DivIntoAnyFn = unsafe extern "C" fn(*mut RawAny, *mut RawDiv) -> *mut RawAny;
type TextBlockFn =
    unsafe extern "C" fn(*mut RawDiv, *const SharedString, *const SharedString) -> *mut RawDiv;
type SwitchNewFn = unsafe extern "C" fn(*mut RawSwitch, *const u8, usize, u8) -> *mut RawSwitch;
type SwitchIntoDivFn = unsafe extern "C" fn(*mut RawDiv, *mut RawSwitch) -> *mut RawDiv;
type AllocFn = unsafe extern "C" fn(usize, usize) -> *mut u8;

// ---- plugin list cache (from Fishcord proxy control API) ----------------------------------------

#[derive(Clone, Copy)]
struct Row {
    id: &'static str,
    name: &'static str,
    desc: &'static str,
    enabled: bool,
}

struct Cache {
    rows: Vec<Row>,
    ids: Vec<&'static str>,
    last: Option<Instant>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn proxy_http(method: &str, path: &str) -> Option<String> {
    let addr: SocketAddr = "127.0.0.1:18463".parse().ok()?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(80)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(250))).ok()?;
    s.set_write_timeout(Some(Duration::from_millis(80))).ok()?;
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    s.write_all(req.as_bytes()).ok()?;
    let mut buf = String::new();
    s.read_to_string(&mut buf).ok()?;
    let (head, body) = buf.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.1 200") {
        return None;
    }
    Some(body.to_string())
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn refresh(force: bool) {
    let mut guard = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if !force
        && let Some(c) = guard.as_ref()
        && c.last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(350))
    {
        return;
    }
    let Some(body) = proxy_http("GET", "/fishcord/plugins") else {
        if let Some(c) = guard.as_mut() {
            c.last = Some(Instant::now());
        }
        return;
    };
    let old = guard.as_ref().map(|c| c.rows.clone()).unwrap_or_default();
    let mut rows = Vec::new();
    for (i, line) in body.lines().enumerate() {
        let mut parts = line.splitn(4, '\t');
        let (Some(id), Some(name), Some(desc), Some(en)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (id_s, name_s, desc_s) = match old.get(i) {
            Some(o) if o.id == id && o.name == name && o.desc == desc => (o.id, o.name, o.desc),
            _ => (
                leak(id.to_string()),
                leak(name.to_string()),
                leak(desc.to_string()),
            ),
        };
        rows.push(Row {
            id: id_s,
            name: name_s,
            desc: desc_s,
            enabled: en == "1",
        });
    }
    if rows.is_empty() {
        if let Some(c) = guard.as_mut() {
            c.last = Some(Instant::now());
        }
        return;
    }
    let ids = rows.iter().map(|r| r.id).collect();
    *guard = Some(Cache {
        rows,
        ids,
        last: Some(Instant::now()),
    });
}

fn toggle(index: usize, on: bool) {
    let id = {
        let guard = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        guard.as_ref().and_then(|c| c.ids.get(index).copied())
    };
    let Some(id) = id else { return };
    let path = format!("/fishcord/toggle?id={id}&enabled={}", u8::from(on));
    let _ = proxy_http("POST", &path);
    let mut guard = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(c) = guard.as_mut() {
        if let Some(row) = c.rows.get_mut(index) {
            row.enabled = on;
        }
        c.last = None;
    }
}

/// Rust ABI like the `Fn::call` slot it fills (checked is a `u8`, not widened).
unsafe fn switch_callback(
    self_ptr: *const u64,
    checked: u8,
    _window: *mut c_void,
    _app: *mut c_void,
) {
    if self_ptr.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        let len = CACHE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or(0, |c| c.ids.len());
        // `self_ptr` points at the action id (or at the Rc header whose third word is the id).
        let mut idx = unsafe { *self_ptr } as usize;
        if idx >= len {
            idx = unsafe { *self_ptr.add(2) } as usize;
        }
        if idx < len {
            toggle(idx, checked != 0);
        }
    });
}

static SWITCH_VTBL: RcFnVtbl = RcFnVtbl {
    drop_in_place: std::ptr::null(),
    size: std::mem::size_of::<u64>(),
    align: std::mem::align_of::<u64>(),
    call_once: switch_callback as *const c_void,
    call_mut: switch_callback as *const c_void,
    call: switch_callback as *const c_void,
    extra: std::ptr::null(),
};

// ---- GPUI builders ------------------------------------------------------------------------------

struct Gpui {
    base: usize,
}

impl Gpui {
    fn raw_div(&self) -> RawDiv {
        let f: DivNewFn = unsafe { std::mem::transmute(self.base + DIV_NEW_RVA) };
        let mut d = RawDiv::zeroed();
        unsafe {
            f(&mut d, (self.base + CALLER_LOC_RVA) as *const c_void);
        }
        d
    }

    fn style(&self, div: &mut RawDiv, f: impl FnOnce(*mut u8)) {
        let get: DivStyleMutFn = unsafe { std::mem::transmute(self.base + DIV_STYLE_MUT_RVA) };
        let ptr = unsafe { get(div) };
        if !ptr.is_null() {
            f(ptr);
        }
    }

    fn chain(&self, rva: usize, mut div: RawDiv) -> RawDiv {
        let f: DivMutFn = unsafe { std::mem::transmute(self.base + rva) };
        let mut out = RawDiv::zeroed();
        unsafe {
            f(&mut out, &mut div);
        }
        out
    }

    fn v_stack(&self, gap: f32) -> RawDiv {
        let mut d = self.chain(DIV_FLEX_RVA, self.raw_div());
        d = self.chain(DIV_FLEX_COL_RVA, d);
        self.style(&mut d, |ptr| unsafe {
            let gap = gpui_px(gap);
            ptr.add(STYLE_GAP[0]).cast::<u64>().write_unaligned(gap);
            ptr.add(STYLE_GAP[1]).cast::<u64>().write_unaligned(gap);
        });
        d
    }

    fn push_div(&self, mut parent: RawDiv, mut child: RawDiv) -> RawDiv {
        let f: DivChildDivFn = unsafe { std::mem::transmute(self.base + DIV_CHILD_DIV_RVA) };
        let mut out = RawDiv::zeroed();
        unsafe {
            f(&mut out, &mut parent, &mut child);
        }
        out
    }

    fn text_block(&self, title: &'static str, subtitle: &'static str) -> RawDiv {
        let f: TextBlockFn = unsafe { std::mem::transmute(self.base + TEXT_BLOCK_RVA) };
        let title = SharedString::static_str(title);
        let subtitle = SharedString::static_str(subtitle);
        let mut out = RawDiv::zeroed();
        unsafe {
            f(&mut out, &title, &subtitle);
        }
        out
    }

    fn switch_row(&self, row: &Row, index: usize) -> Option<RawDiv> {
        let new: SwitchNewFn = unsafe { std::mem::transmute(self.base + SWITCH_NEW_RVA) };
        let into_div: SwitchIntoDivFn =
            unsafe { std::mem::transmute(self.base + SWITCH_INTO_DIV_RVA) };
        let alloc: AllocFn = unsafe { std::mem::transmute(self.base + ALLOC_OR_OOM_RVA) };
        let mut sw = RawSwitch::zeroed();
        let id = row.id.as_bytes();
        unsafe {
            new(&mut sw, id.as_ptr(), id.len(), u8::from(row.enabled));
        }
        sw.put(SWITCH_LABEL, SharedString::static_str(row.name));
        if !row.desc.is_empty() {
            sw.put(SWITCH_DESCRIPTION, SharedString::static_str(row.desc));
        }
        let inner = unsafe {
            alloc(
                std::mem::align_of::<RcInner>(),
                std::mem::size_of::<RcInner>(),
            )
        } as *mut RcInner;
        if inner.is_null() {
            return None;
        }
        unsafe {
            inner.write(RcInner {
                strong: 1,
                weak: 1,
                action_id: index as u64,
            });
        }
        sw.put(SWITCH_ON_CHANGE, inner as usize);
        sw.put(
            SWITCH_ON_CHANGE + 8,
            &SWITCH_VTBL as *const RcFnVtbl as usize,
        );
        let mut out = RawDiv::zeroed();
        unsafe {
            into_div(&mut out, &mut sw);
        }
        Some(out)
    }

    fn write_any(&self, mut div: RawDiv, sret: *mut RawAny) {
        let f: DivIntoAnyFn = unsafe { std::mem::transmute(self.base + DIV_INTO_ANY_RVA) };
        unsafe {
            f(sret, &mut div);
        }
    }
}

unsafe fn render_page(sret: *mut RawAny) -> bool {
    let base = MAIN_BASE.load(std::sync::atomic::Ordering::Acquire);
    if base == 0 {
        return false;
    }
    refresh(false);
    let rows = {
        let guard = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.as_ref() {
            Some(c) if !c.rows.is_empty() => c.rows.clone(),
            _ => return false,
        }
    };
    let g = Gpui { base };
    let mut root = g.v_stack(0.0);
    g.style(&mut root, |ptr| unsafe {
        ptr.add(STYLE_SIZE_W).cast::<u64>().write_unaligned(W_FULL);
        ptr.add(STYLE_ALIGN_ITEMS).write(ALIGN_CENTER);
    });
    let mut column = g.v_stack(12.0);
    g.style(&mut column, |ptr| unsafe {
        ptr.add(STYLE_SIZE_W).cast::<u64>().write_unaligned(W_FULL);
        ptr.add(STYLE_MAX_W)
            .cast::<u64>()
            .write_unaligned(gpui_px(720.0));
    });
    column = g.push_div(
        column,
        g.text_block(
            "Fishcord",
            "Plugins from the Fishcord proxy. Toggling applies live.",
        ),
    );
    for (i, row) in rows.iter().enumerate() {
        if let Some(sw) = g.switch_row(row, i) {
            column = g.push_div(column, sw);
        }
    }
    root = g.push_div(root, column);
    g.write_any(root, sret);
    true
}

// ---- hook ----------------------------------------------------------------------------------------

static MAIN_BASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

type SectionFn = unsafe extern "C" fn(*mut RawAny, u32, *const PackedArgs) -> *mut RawAny;

#[repr(C)]
struct PackedArgs {
    host_state: *mut c_void,
    _host_data: *mut c_void,
    _host_vtable: *const c_void,
    _window: *mut c_void,
    _cx: *mut c_void,
}

static mut ORIG_SECTION: usize = 0;

unsafe extern "C" fn section_hook(
    sret: *mut RawAny,
    span: u32,
    args: *const PackedArgs,
) -> *mut RawAny {
    if !args.is_null() && !sret.is_null() {
        let host_state = unsafe { (*args).host_state };
        if !host_state.is_null() {
            let page = unsafe { *(host_state as *const u8).add(PAGE_OFFSET) };
            if page == PAGE_NUMBER {
                let rendered =
                    std::panic::catch_unwind(|| unsafe { render_page(sret) }).unwrap_or(false);
                if rendered {
                    return sret;
                }
            }
        }
    }
    let orig: SectionFn = unsafe { std::mem::transmute(ORIG_SECTION) };
    unsafe { orig(sret, span, args) }
}

fn write_mem(addr: usize, bytes: &[u8]) -> bool {
    let page = addr & !0xfff;
    let end = (addr + bytes.len() + 0xfff) & !0xfff;
    let len = end - page;
    unsafe {
        if mprotect(page as *mut c_void, len, 7) != 0 {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
        mprotect(page as *mut c_void, len, 5) == 0
    }
}

fn matches(base: usize, rva: usize, expect: &[u8]) -> bool {
    let p = (base + rva) as *const u8;
    let got = unsafe { std::slice::from_raw_parts(p, expect.len()) };
    got == expect
}

/// Install the Fishcord settings page if this binary matches the supported profile.
pub fn install(base: usize) {
    if std::env::var_os("FISHCORD_UI").is_some_and(|v| v == "0") {
        return;
    }
    if !matches(base, HOST_SECTION_RVA, &HOST_SECTION_PROLOGUE)
        || !matches(base, VISIBILITY_CMP_RVA, &VISIBILITY_EXPECT)
        || !matches(base, LABEL_RVA, LABEL_EXPECT)
        || !matches(base, ID_SUFFIX_RVA, ID_SUFFIX_EXPECT)
    {
        eprintln!("[fishcord-ui] unsupported Phoenix build; settings page not installed");
        return;
    }
    MAIN_BASE.store(base, std::sync::atomic::Ordering::Release);

    // 1. Make the last gated settings page visible.
    if !write_mem(base + VISIBILITY_CMP_RVA, &VISIBILITY_PATCH) {
        eprintln!("[fishcord-ui] visibility patch failed");
        return;
    }
    // 2. Rename the page and its id from Phoenix Dev to Fishcord UI.
    let _ = write_mem(base + LABEL_RVA, LABEL_PATCH);
    let _ = write_mem(base + ID_SUFFIX_RVA, ID_SUFFIX_PATCH);

    // 3. Build a trampoline holding the original prologue and hook `host::section`.
    let tramp = unsafe {
        mmap(
            std::ptr::null_mut(),
            4096,
            7,    // PROT_READ | PROT_WRITE | PROT_EXEC
            0x22, // MAP_PRIVATE | MAP_ANONYMOUS
            -1,
            0,
        )
    };
    if tramp as isize == -1 || tramp.is_null() {
        eprintln!("[fishcord-ui] trampoline mmap failed");
        return;
    }
    let tramp = tramp as usize;
    unsafe {
        std::ptr::copy_nonoverlapping(
            (base + HOST_SECTION_RVA) as *const u8,
            tramp as *mut u8,
            HOST_SECTION_PROLOGUE.len(),
        );
        let back = (base + HOST_SECTION_RET) as u64;
        let tail: [u8; 14] = [
            0xff,
            0x25,
            0x00,
            0x00,
            0x00,
            0x00,
            back.to_le_bytes()[0],
            back.to_le_bytes()[1],
            back.to_le_bytes()[2],
            back.to_le_bytes()[3],
            back.to_le_bytes()[4],
            back.to_le_bytes()[5],
            back.to_le_bytes()[6],
            back.to_le_bytes()[7],
        ];
        std::ptr::copy_nonoverlapping(
            tail.as_ptr(),
            (tramp + HOST_SECTION_PROLOGUE.len()) as *mut u8,
            14,
        );
        ORIG_SECTION = tramp;
    }
    let hook = section_hook as *const () as usize as u64;
    let mut patch = [0u8; 17];
    patch[0] = 0xff;
    patch[1] = 0x25;
    patch[6..14].copy_from_slice(&hook.to_le_bytes());
    patch[14..17].copy_from_slice(&[0x90, 0x90, 0x90]);
    if write_mem(base + HOST_SECTION_RVA, &patch) {
        eprintln!("[fishcord-ui] settings page installed (Fishcord UI, page {PAGE_NUMBER})");
    } else {
        eprintln!("[fishcord-ui] text patch failed");
    }
}
