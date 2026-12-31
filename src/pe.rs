//! Target-process bitness detection and on-disk PE export resolution.
//!
//! We run as an x64 binary, but a picked window may belong to a 32-bit process.
//! To build a correct call wrapper we need the real address of
//! user32!SetWindowDisplayAffinity inside that process: module base (live, via
//! EnumProcessModulesEx) + export RVA (parsed once from the matching DLL on disk
//! and cached in OnceLock).

use std::env;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HANDLE, HMODULE, MAX_PATH};
use windows_sys::Win32::System::ProcessStatus::{EnumProcessModulesEx, GetModuleBaseNameW};
use windows_sys::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_ARM64;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};

use crate::ffi::{from_wide, WinError, WinResult, LIST_MODULES_32BIT, LIST_MODULES_64BIT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetArch {
    X86,
    X64,
}

impl TargetArch {
    pub fn label(self) -> &'static str {
        match self {
            TargetArch::X86 => "x86",
            TargetArch::X64 => "x64",
        }
    }
}

/// (process machine, native machine) of a process, from IsWow64Process2.
fn machines(proc: HANDLE) -> WinResult<(u16, u16)> {
    let (mut process, mut native) = (0u16, 0u16);
    if unsafe { IsWow64Process2(proc, &mut process, &mut native) } == 0 {
        Err(WinError::last())
    } else {
        Ok((process, native))
    }
}

/// Detect a target process' bitness as seen from this x64 process.
pub fn process_arch(proc: HANDLE) -> WinResult<TargetArch> {
    // IMAGE_FILE_MACHINE_UNKNOWN (0) means not running under WOW64, i.e. x64.
    machines(proc).map(|(process, _)| if process == 0 { TargetArch::X64 } else { TargetArch::X86 })
}

/// On ARM64 hosts native ARM64 processes look like x64 ones, and our wrappers
/// would crash them.
pub fn host_is_arm64() -> bool {
    machines(unsafe { GetCurrentProcess() })
        .is_ok_and(|(_, native)| native == IMAGE_FILE_MACHINE_ARM64)
}

/// Live base address of a loaded module inside the target process.
pub fn module_base(proc: HANDLE, arch: TargetArch, name: &str) -> Option<usize> {
    let flag = match arch {
        TargetArch::X86 => LIST_MODULES_32BIT,
        TargetArch::X64 => LIST_MODULES_64BIT,
    };
    let mut modules = [std::ptr::null_mut::<c_void>(); 512];
    let mut needed = 0u32;
    let cb = std::mem::size_of_val(&modules) as u32;
    if unsafe { EnumProcessModulesEx(proc, modules.as_mut_ptr(), cb, &mut needed, flag) } == 0 {
        return None;
    }
    let count = (needed as usize / std::mem::size_of::<HMODULE>()).min(modules.len());
    let mut buf = [0u16; MAX_PATH as usize];
    for &m in &modules[..count] {
        let n = unsafe { GetModuleBaseNameW(proc, m, buf.as_mut_ptr(), buf.len() as u32) };
        if n != 0 && from_wide(&buf[..n as usize]).eq_ignore_ascii_case(name) {
            return Some(m as usize);
        }
    }
    None
}

// --- on-disk PE export parsing ---

fn dll_path(arch: TargetArch, dll: &str) -> PathBuf {
    let root = env::var("SystemRoot").unwrap_or_else(|_| String::from("C:\\Windows"));
    // From a 64-bit process there is no FS redirection: System32 is the 64-bit
    // copy, SysWOW64 the 32-bit one.
    let sub = match arch {
        TargetArch::X64 => "System32",
        TargetArch::X86 => "SysWOW64",
    };
    Path::new(&root).join(sub).join(dll)
}

#[inline]
fn rd_u16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
#[inline]
fn rd_u32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_at(f: &mut File, off: u64, buf: &mut [u8]) -> std::io::Result<usize> {
    f.seek(SeekFrom::Start(off))?;
    let mut total = 0;
    while total < buf.len() {
        let n = f.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

fn cstr_eq(b: &[u8], at: usize, s: &str) -> bool {
    let bytes = s.as_bytes();
    match b.get(at..at + bytes.len() + 1) {
        Some(slice) => &slice[..bytes.len()] == bytes && slice[bytes.len()] == 0,
        None => false,
    }
}

/// Parse the export directory of a DLL on disk and return the RVA of func.
/// Only the PE headers and the export data directory are read.
fn export_rva(arch: TargetArch, dll: &str, func: &str) -> Option<u32> {
    let mut file = File::open(dll_path(arch, dll)).ok()?;

    let mut hdr = vec![0u8; 0x1000];
    let read = read_at(&mut file, 0, &mut hdr).ok()?;
    hdr.truncate(read);

    if rd_u16(&hdr, 0)? != 0x5A4D {
        return None; // "MZ"
    }
    let e_lfanew = rd_u32(&hdr, 0x3C)? as usize;
    if rd_u32(&hdr, e_lfanew)? != 0x0000_4550 {
        return None; // "PE\0\0"
    }
    let coff = e_lfanew + 4;
    let num_sections = rd_u16(&hdr, coff + 2)? as usize;
    let opt_size = rd_u16(&hdr, coff + 16)? as usize;
    let opt = coff + 20;
    // Export data directory lives at index 0; its offset depends on PE32 vs PE32+.
    let dir_off = match rd_u16(&hdr, opt)? {
        0x10B => opt + 96,  // PE32  (x86)
        0x20B => opt + 112, // PE32+ (x64)
        _ => return None,
    };
    let export_rva0 = rd_u32(&hdr, dir_off)?;
    let export_size = rd_u32(&hdr, dir_off + 4)? as usize;
    if export_rva0 == 0 || export_size == 0 {
        return None;
    }

    // Section table follows the optional header; build the RVA -> file map.
    let sec_tbl = opt + opt_size;
    let mut sections: Vec<(u32, u32, u32)> = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let s = sec_tbl + i * 40;
        let vaddr = rd_u32(&hdr, s + 12)?;
        let vsize = rd_u32(&hdr, s + 8)?;
        let raw_size = rd_u32(&hdr, s + 16)?;
        let raw_ptr = rd_u32(&hdr, s + 20)?;
        sections.push((vaddr, vsize.max(raw_size), raw_ptr));
    }
    let rva_to_off = |rva: u32| -> Option<u32> {
        sections
            .iter()
            .find(|&&(va, sz, _)| rva >= va && rva < va + sz)
            .map(|&(va, _, ptr)| rva - va + ptr)
    };

    // Read the whole export region; all inner tables/strings live inside it.
    let exp_off = rva_to_off(export_rva0)?;
    let mut exp = vec![0u8; export_size];
    let got = read_at(&mut file, exp_off as u64, &mut exp).ok()?;
    exp.truncate(got);

    let inner = |rva: u32| -> Option<usize> { rva.checked_sub(export_rva0).map(|d| d as usize) };
    let num_names = rd_u32(&exp, 0x18)? as usize;
    let funcs_base = inner(rd_u32(&exp, 0x1C)?)?;
    let names_base = inner(rd_u32(&exp, 0x20)?)?;
    let ords_base = inner(rd_u32(&exp, 0x24)?)?;

    for i in 0..num_names {
        let name_off = inner(rd_u32(&exp, names_base + i * 4)?)?;
        if cstr_eq(&exp, name_off, func) {
            let ord = rd_u16(&exp, ords_base + i * 2)? as usize;
            return rd_u32(&exp, funcs_base + ord * 4);
        }
    }
    None
}

/// Cached RVA of user32!SetWindowDisplayAffinity for the given bitness.
pub fn user32_affinity_rva(arch: TargetArch) -> Option<u32> {
    static X86: OnceLock<Option<u32>> = OnceLock::new();
    static X64: OnceLock<Option<u32>> = OnceLock::new();
    let cell = match arch {
        TargetArch::X86 => &X86,
        TargetArch::X64 => &X64,
    };
    *cell.get_or_init(|| export_rva(arch, "user32.dll", "SetWindowDisplayAffinity"))
}

/// Cached RVA of kernel32!LoadLibraryW for the given bitness.
pub fn kernel32_loadlibraryw_rva(arch: TargetArch) -> Option<u32> {
    static X86: OnceLock<Option<u32>> = OnceLock::new();
    static X64: OnceLock<Option<u32>> = OnceLock::new();
    let cell = match arch {
        TargetArch::X86 => &X86,
        TargetArch::X64 => &X64,
    };
    *cell.get_or_init(|| export_rva(arch, "kernel32.dll", "LoadLibraryW"))
}

#[cfg(all(test, windows))] // needs the real loader
mod tests {
    use super::*;
    use crate::ffi::{load_library, proc_by_name};

    // A wrong RVA would make the wrapper call a random address in the target.
    #[test]
    fn export_rva_matches_loader() {
        for (dll, func, name) in [
            ("user32.dll", "SetWindowDisplayAffinity", &b"SetWindowDisplayAffinity\0"[..]),
            ("kernel32.dll", "LoadLibraryW", &b"LoadLibraryW\0"[..]),
        ] {
            let base = load_library(dll).unwrap();
            let rva = export_rva(TargetArch::X64, dll, func).unwrap();
            assert_eq!(base as usize + rva as usize, proc_by_name(base, name).unwrap() as usize);
        }
        assert_eq!(export_rva(TargetArch::X64, "user32.dll", "NoSuchExport"), None);
    }
}
