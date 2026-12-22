// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Fishcord's own access-gate opener, loaded into Discord Phoenix with `LD_PRELOAD`.
//!
//! Phoenix checks a client access gate ("This app isn't available for your account") from a read
//! function that answers 2 for "no gate". Fishcord's launcher locates that function in the client
//! binary ahead of time (see `src/gate.rs`) and passes its address in `FISHCORD_GATE_RVA`. This
//! library's constructor runs before the client's own code and rewrites the function's first bytes
//! to `mov al, 2; ret`, so the gate opens before Phoenix settles on it. Nothing on disk is modified.
//!
//! Linux x86-64 PIE executables only. If `FISHCORD_GATE_RVA` is missing or anything fails, the
//! library does nothing and Phoenix runs as shipped.

mod ui;

use std::ffi::c_void;

unsafe extern "C" {
    fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
}

/// Load bias of the main executable. For PIE binaries (Phoenix is one) the mapping at file offset 0
/// starts at the load bias; for ET_EXEC the bias is 0.
fn main_base() -> Option<usize> {
    let exe = std::fs::read_link("/proc/self/exe").ok()?;
    let exe = exe.to_string_lossy().into_owned();
    // ELF e_type is at offset 16 (little endian u16): 2 = ET_EXEC, 3 = ET_DYN (PIE).
    let mut hdr = [0u8; 18];
    let mut f = std::fs::File::open("/proc/self/exe").ok()?;
    std::io::Read::read_exact(&mut f, &mut hdr).ok()?;
    let e_type = u16::from_le_bytes([hdr[16], hdr[17]]);
    if e_type == 2 {
        return Some(0);
    }
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let range = parts.next()?;
        let _perms = parts.next()?;
        let offset = parts.next()?;
        let _dev = parts.next()?;
        let _inode = parts.next()?;
        let path = parts.collect::<Vec<_>>().join(" ");
        if offset != "00000000" || path != exe {
            continue;
        }
        let (start, _) = range.split_once('-')?;
        return usize::from_str_radix(start, 16).ok();
    }
    None
}

fn parse_rva(s: &str) -> Option<usize> {
    let s = s.trim();
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    usize::from_str_radix(s, 16).ok()
}

pub extern "C" fn open_gate() {
    // Helper processes (media probes, crash handler, ...) inherit LD_PRELOAD and the env; only
    // patch the client executable itself.
    if let Some(expected) = std::env::var_os("FISHCORD_GATE_EXE") {
        match std::fs::read_link("/proc/self/exe") {
            Ok(exe) if exe == std::path::Path::new(&expected) => {}
            _ => return,
        }
    }
    let Ok(raw) = std::env::var("FISHCORD_GATE_RVA") else {
        return;
    };
    let Some(rva) = parse_rva(&raw) else {
        eprintln!("[fishcord-gate] bad FISHCORD_GATE_RVA={raw}");
        return;
    };
    let Some(base) = main_base() else {
        eprintln!("[fishcord-gate] could not find the main executable mapping");
        return;
    };
    let addr = base.saturating_add(rva);
    let page = addr & !0xfff;
    let len = ((addr + 3 - page) + 0xfff) & !0xfff;
    // PROT_READ | PROT_WRITE | PROT_EXEC while writing, then back to R-X.
    let wrote = unsafe {
        if mprotect(page as *mut c_void, len, 7) != 0 {
            false
        } else {
            let p = addr as *mut u8;
            p.write(0xB0); // mov al, 2
            p.add(1).write(0x02);
            p.add(2).write(0xC3); // ret
            mprotect(page as *mut c_void, len, 5) == 0
        }
    };
    if wrote {
        if std::env::var_os("FISHCORD_GATE_QUIET").is_none() {
            eprintln!("[fishcord-gate] access gate open at {addr:#x}");
        }
        ui::install(base);
    } else {
        eprintln!("[fishcord-gate] could not make {addr:#x} writable");
    }
}

#[used]
#[unsafe(link_section = ".init_array")]
static INIT: extern "C" fn() = open_gate;
