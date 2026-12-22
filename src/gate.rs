// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Fishcord's own opener for Discord Phoenix's client access gate.
//!
//! Phoenix draws "This app isn't available for your account" from a client-access read function
//! that answers `2` for "no gate". The read is called by an async page state machine next to a
//! diagnostic string (`desktop_access_gate_blocked` on older builds, `access gate shown blocked` on
//! newer ones), and its return value is compared with `2` right after the call.
//!
//! This module locates that function in a Phoenix ELF binary ahead of launch (no disassembler
//! dependency, just targeted x86-64 byte patterns), and `launch` passes its address and
//! `libfishcord_gate.so` to the client via `FISHCORD_GATE_RVA` and `LD_PRELOAD`. The shim patches
//! the function in memory to `mov al, 2; ret` before Phoenix starts drawing. Nothing on disk is
//! changed.

use crate::config::Paths;
use anyhow::{Context, Result, bail};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

const GATE_LITERALS: &[&str] = &["desktop_access_gate_blocked", "access gate shown blocked"];
const ALLOWED: [u8; 3] = [0xB0, 0x02, 0xC3]; // mov al, 2; ret
const GATE_LIB_NAME: &str = "libfishcord_gate.so";

#[derive(Clone, Debug)]
struct Segment {
    offset: u64,
    vaddr: u64,
    filesz: u64,
    flags: u32,
}

impl Segment {
    fn executable(&self) -> bool {
        self.flags & 1 != 0
    }
    fn readable(&self) -> bool {
        self.flags & 4 != 0
    }
}

#[derive(Clone, Debug)]
pub struct GateLocation {
    /// Virtual address (RVA) of the client-access read function to rewrite.
    pub rva: u64,
    /// Literal used to find it.
    pub literal: String,
    /// Call site whose result is compared with 2.
    pub call_site: u64,
    /// Bytes found at the function start (expected not to already be the answer).
    pub original: [u8; 3],
}

fn is_rex(b: u8) -> bool {
    (0x40..=0x4f).contains(&b)
}

fn parse_elf(file: &File) -> Result<Vec<Segment>> {
    let mut hdr = [0u8; 64];
    file.read_exact_at(&mut hdr, 0)
        .context("reading ELF header")?;
    if &hdr[0..4] != b"\x7fELF" {
        bail!("not an ELF binary");
    }
    if hdr[4] != 2 || hdr[5] != 1 {
        bail!("not a 64-bit little-endian ELF binary");
    }
    let e_type = u16::from_le_bytes([hdr[16], hdr[17]]);
    if e_type != 2 && e_type != 3 {
        bail!("not an executable ELF (type {e_type})");
    }
    let e_machine = u16::from_le_bytes([hdr[18], hdr[19]]);
    if e_machine != 0x3e {
        bail!("not an x86-64 ELF (machine {e_machine:#x})");
    }
    let phoff = u64::from_le_bytes(hdr[0x20..0x28].try_into().unwrap());
    let phentsize = u16::from_le_bytes([hdr[0x36], hdr[0x37]]) as usize;
    let phnum = u16::from_le_bytes([hdr[0x38], hdr[0x39]]) as usize;
    if phentsize < 56 || phnum == 0 {
        bail!("ELF has no usable program headers");
    }
    let mut table = vec![0u8; phentsize * phnum];
    file.read_exact_at(&mut table, phoff)
        .context("reading program headers")?;
    let mut segs = Vec::new();
    for i in 0..phnum {
        let ph = &table[i * phentsize..(i + 1) * phentsize];
        let p_type = u32::from_le_bytes(ph[0..4].try_into().unwrap());
        if p_type != 1 {
            continue;
        }
        segs.push(Segment {
            flags: u32::from_le_bytes(ph[4..8].try_into().unwrap()),
            offset: u64::from_le_bytes(ph[8..16].try_into().unwrap()),
            vaddr: u64::from_le_bytes(ph[16..24].try_into().unwrap()),
            filesz: u64::from_le_bytes(ph[32..40].try_into().unwrap()),
        });
    }
    if segs.is_empty() {
        bail!("ELF has no loadable segments");
    }
    Ok(segs)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let last = haystack.len() - needle.len();
    let mut i = 0;
    while i <= last {
        if haystack[i] == first && &haystack[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Find the virtual address of each gate literal present in non-executable load segments.
fn find_literals(file: &File, segs: &[Segment]) -> Result<Vec<(String, u64)>> {
    const CHUNK: usize = 4 * 1024 * 1024;
    let mut found = Vec::new();
    for seg in segs.iter().filter(|s| !s.executable() && s.readable()) {
        let needles: Vec<(&str, &[u8])> =
            GATE_LITERALS.iter().map(|s| (*s, s.as_bytes())).collect();
        let mut pending: Vec<(&str, &[u8])> = needles.clone();
        let mut pos: u64 = 0;
        let mut carry: Vec<u8> = Vec::new();
        while pos < seg.filesz && !pending.is_empty() {
            let n = (seg.filesz - pos).min(CHUNK as u64) as usize;
            let mut buf = vec![0u8; carry.len() + n];
            buf[..carry.len()].copy_from_slice(&carry);
            file.read_exact_at(&mut buf[carry.len()..], seg.offset + pos)
                .context("reading ELF segment")?;
            let base_in_seg = pos.saturating_sub(carry.len() as u64);
            pending.retain(|(name, needle)| {
                if let Some(i) = find_subslice(&buf, needle) {
                    found.push(((*name).to_string(), seg.vaddr + base_in_seg + i as u64));
                    false
                } else {
                    true
                }
            });
            let keep = needles.iter().map(|(_, n)| n.len()).max().unwrap_or(1) - 1;
            if buf.len() >= keep {
                carry = buf[buf.len() - keep..].to_vec();
            } else {
                carry = buf;
            }
            pos += n as u64;
        }
    }
    Ok(found)
}

/// If bytes at `b` start with an x86-64 RIP-relative load (`lea` or `mov`), return the loaded
/// address. `vaddr` is the virtual address of `b[0]`.
fn rip_load_target(b: &[u8], vaddr: u64) -> Option<u64> {
    if b.len() >= 7 && is_rex(b[0]) && matches!(b[1], 0x8d | 0x8b) && (b[2] & 0xc7) == 0x05 {
        let disp = i32::from_le_bytes([b[3], b[4], b[5], b[6]]) as i64;
        return Some((vaddr as i64 + 7 + disp) as u64);
    }
    if b.len() >= 6 && matches!(b[0], 0x8d | 0x8b) && (b[1] & 0xc7) == 0x05 {
        let disp = i32::from_le_bytes([b[2], b[3], b[4], b[5]]) as i64;
        return Some((vaddr as i64 + 6 + disp) as u64);
    }
    None
}

/// `(site, target)` pairs in executable code that load any of `targets` through a RIP-relative
/// `lea`/`mov`.
fn find_xrefs(file: &File, segs: &[Segment], targets: &[u64]) -> Result<Vec<(u64, u64)>> {
    const CHUNK: usize = 2 * 1024 * 1024;
    let mut sites = Vec::new();
    for seg in segs.iter().filter(|s| s.executable()) {
        let mut pos: u64 = 0;
        while pos < seg.filesz {
            let n = (seg.filesz - pos).min(CHUNK as u64) as usize;
            let want = ((seg.filesz - pos).min((CHUNK + 16) as u64)) as usize;
            let mut buf = vec![0u8; want];
            file.read_exact_at(&mut buf, seg.offset + pos)
                .context("reading ELF text")?;
            for i in 0..n {
                let va = seg.vaddr + pos + i as u64;
                if let Some(t) = rip_load_target(&buf[i..], va)
                    && targets.contains(&t)
                {
                    sites.push((va, t));
                }
            }
            pos += n as u64;
        }
    }
    sites.sort_unstable();
    sites.dedup();
    Ok(sites)
}

fn is_cmp_two(after: &[u8]) -> bool {
    after.starts_with(&[0x3c, 0x02]) // cmp al, 2
        || after.starts_with(&[0x83, 0xf8, 0x02]) // cmp eax, 2
        || after.starts_with(&[0x3d, 0x02, 0x00, 0x00, 0x00]) // cmp eax, 2 (imm32)
}

/// Locate Phoenix's client-access gate read function in an ELF binary.
pub fn locate_gate(path: &Path) -> Result<GateLocation> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let segs = parse_elf(&file)?;
    let literals = find_literals(&file, &segs)?;
    if literals.is_empty() {
        bail!("gate literal not found (unsupported Phoenix build?)");
    }
    let targets: Vec<u64> = literals.iter().map(|(_, va)| *va).collect();
    let sites = find_xrefs(&file, &segs, &targets)?;
    if sites.is_empty() {
        bail!("no code loads the gate literal");
    }
    let exec: Vec<&Segment> = segs.iter().filter(|s| s.executable()).collect();
    let mut counts: std::collections::BTreeMap<u64, (u32, u64, String)> =
        std::collections::BTreeMap::new();
    for &(site, lit_va) in &sites {
        let literal_name = literals
            .iter()
            .find(|(_, va)| *va == lit_va)
            .map(|(n, _)| n.clone())
            .unwrap_or_else(|| GATE_LITERALS[0].to_string());
        let Some(seg) = exec
            .iter()
            .find(|s| site >= s.vaddr && site < s.vaddr + s.filesz)
        else {
            continue;
        };
        let lo = site.saturating_sub(1024).max(seg.vaddr);
        let hi = (site + 1024).min(seg.vaddr + seg.filesz);
        let len = (hi - lo) as usize;
        let mut w = vec![0u8; len];
        file.read_exact_at(&mut w, seg.offset + (lo - seg.vaddr))
            .context("reading around literal xref")?;
        for i in 0..len.saturating_sub(5) {
            if w[i] != 0xE8 {
                continue;
            }
            let rel = i32::from_le_bytes([w[i + 1], w[i + 2], w[i + 3], w[i + 4]]) as i64;
            let call = lo + i as u64;
            let target = (call as i64 + 5 + rel) as u64;
            if !is_cmp_two(&w[i + 5..]) {
                continue;
            }
            if target >= seg.vaddr && target < seg.vaddr + seg.filesz {
                let entry = counts
                    .entry(target)
                    .or_insert((0, call, literal_name.clone()));
                entry.0 += 1;
            }
        }
    }
    let mut ranked: Vec<_> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
    let Some((rva, (_, call_site, literal))) = ranked.first().cloned() else {
        bail!("gate read function not found near the gate literal");
    };
    if ranked.len() > 1 && ranked[0].1.0 == ranked[1].1.0 {
        bail!("ambiguous gate read candidates: {ranked:?}");
    }
    // Read the first bytes so callers can show what is about to be patched.
    let original_bytes = read_va(&file, &segs, rva, 3).context("reading gate function entry")?;
    let original: [u8; 3] = original_bytes
        .as_slice()
        .try_into()
        .context("short read at gate function entry")?;
    if original == ALLOWED {
        bail!("gate function already starts with mov al, 2; ret");
    }
    Ok(GateLocation {
        rva,
        literal,
        call_site,
        original,
    })
}

fn read_va(file: &File, segs: &[Segment], va: u64, len: usize) -> Result<Vec<u8>> {
    let seg = segs
        .iter()
        .find(|s| va >= s.vaddr && va + len as u64 <= s.vaddr + s.filesz)
        .context("address not in a file-backed segment")?;
    let mut buf = vec![0u8; len];
    file.read_exact_at(&mut buf, seg.offset + (va - seg.vaddr))?;
    Ok(buf)
}

/// Where to find `libfishcord_gate.so`: explicit override, next to the running binary, or in the
/// Fishcord data directory (where `setup` copies it).
pub fn gate_library_path(paths: &Paths) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FISHCORD_GATE_LIB") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for cand in [
            dir.join(GATE_LIB_NAME),
            dir.join("../lib").join(GATE_LIB_NAME),
        ] {
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    let installed = paths.data.join(GATE_LIB_NAME);
    installed.is_file().then_some(installed)
}

/// Copy the gate shim next to the Fishcord data directory so installed binaries can find it.
pub fn install_library(paths: &Paths) -> Result<Option<PathBuf>> {
    let Some(src) = gate_library_path(paths) else {
        return Ok(None);
    };
    let dest = paths.data.join(GATE_LIB_NAME);
    if src == dest {
        return Ok(Some(dest));
    }
    std::fs::create_dir_all(&paths.data)?;
    std::fs::copy(&src, &dest).with_context(|| format!("copying shim to {}", dest.display()))?;
    Ok(Some(dest))
}

/// Information needed by `launch` to preload the shim and tell it which RVA to patch.
pub struct GatePatch {
    pub rva: u64,
    pub library: PathBuf,
    pub literal: String,
}

pub fn prepare(client: &Path, paths: &Paths) -> Result<GatePatch> {
    let loc = locate_gate(client)?;
    let library = gate_library_path(paths).context(
        "libfishcord_gate.so not found (run `cargo build --release` or `fishcord setup`)",
    )?;
    Ok(GatePatch {
        rva: loc.rva,
        library,
        literal: loc.literal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_gate_in_installed_builds() {
        let builds = [
            (
                "/home/bopery7/.local/opt/discord-phoenix/bin/discord-phoenix",
                0xff88684,
            ),
            (
                "/home/bopery7/.config/discord/phoenix-2.0.101989/bin/discord-phoenix",
                0xfdf235e,
            ),
        ];
        let mut tested = 0;
        for (path, want) in builds {
            let p = Path::new(path);
            if !p.is_file() {
                continue;
            }
            let loc = locate_gate(p).unwrap_or_else(|e| panic!("{path}: {e:#}"));
            assert_eq!(loc.rva, want, "{path}");
            let bytes = std::fs::read(p).unwrap();
            let segs = parse_elf(&File::open(p).unwrap()).unwrap();
            let off = read_va_offset(&segs, loc.rva).unwrap();
            assert_eq!(&bytes[off as usize..off as usize + 3], &loc.original);
            assert_eq!(&bytes[off as usize..off as usize + 3], &[0x41, 0x56, 0x53]);
            tested += 1;
        }
        if tested == 0 {
            eprintln!("no Phoenix builds installed; skipping");
        }
    }

    fn read_va_offset(segs: &[Segment], va: u64) -> Option<u64> {
        segs.iter()
            .find(|s| va >= s.vaddr && va < s.vaddr + s.filesz)
            .map(|s| s.offset + (va - s.vaddr))
    }
}
