//! Cross-process SetWindowDisplayAffinity via a tiny single-purpose call wrapper
//! injected into the target window's own process.
//!
//! There is no cross-process Win32 API to change another window's display
//! affinity ("the window must belong to the current process"), so we place a few
//! bytes of machine code in the target that call SetWindowDisplayAffinity (and,
//! if needed, LoadLibraryW("user32.dll")) with the exact arguments the user
//! picked, then run it on a remote thread and read back the BOOL result.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{
    ERROR_GEN_FAILURE, ERROR_MOD_NOT_FOUND, ERROR_PROC_NOT_FOUND, ERROR_TIMEOUT, HANDLE, HWND,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::Debug::{FlushInstructionCache, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, VirtualProtectEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE,
    PAGE_EXECUTE_READ, PAGE_READWRITE,
};
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, GetExitCodeThread, OpenProcess, WaitForSingleObject, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;

use crate::ffi::{wide, OwnedHandle, WinError, WinResult, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
use crate::pe::{self, TargetArch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffinityStatus {
    Normal,
    Excluded,
    Unknown,
}

impl AffinityStatus {
    pub fn label(self) -> &'static str {
        match self {
            AffinityStatus::Normal => "Visible",
            AffinityStatus::Excluded => "Hidden",
            AffinityStatus::Unknown => "Unknown",
        }
    }
}

/// Read a window's current display affinity across processes.
pub fn read_status(hwnd: HWND) -> AffinityStatus {
    let mut aff = 0u32;
    if unsafe { GetWindowDisplayAffinity(hwnd, &mut aff) } == 0 {
        AffinityStatus::Unknown
    } else if aff == WDA_EXCLUDEFROMCAPTURE {
        AffinityStatus::Excluded
    } else {
        AffinityStatus::Normal
    }
}

/// Owns a VirtualAllocEx region in a remote process; frees it on drop.
struct RemoteMemory {
    proc: HANDLE,
    ptr: *mut c_void,
}

impl RemoteMemory {
    fn alloc(proc: HANDLE, size: usize) -> WinResult<Self> {
        let ptr = unsafe {
            VirtualAllocEx(
                proc,
                std::ptr::null(),
                size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if ptr.is_null() {
            Err(WinError::last())
        } else {
            Ok(RemoteMemory { proc, ptr })
        }
    }
}

impl Drop for RemoteMemory {
    fn drop(&mut self) {
        unsafe { VirtualFreeEx(self.proc, self.ptr, 0, MEM_RELEASE) };
    }
}

// --- machine-code wrappers (built in fixed stack buffers) ---

#[inline]
fn put(buf: &mut [u8], at: &mut usize, bytes: &[u8]) {
    buf[*at..*at + bytes.len()].copy_from_slice(bytes);
    *at += bytes.len();
}

/// x64 wrapper calling SetWindowDisplayAffinity(hWnd, dwAffinity). 41 bytes.
fn wrap_x64_affinity(hwnd: u64, aff: u64, func: u64) -> ([u8; 64], usize) {
    let mut b = [0u8; 64];
    let mut n = 0;
    put(&mut b, &mut n, &[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
    put(&mut b, &mut n, &[0x48, 0xB9]); // mov rcx, imm64
    put(&mut b, &mut n, &hwnd.to_le_bytes());
    put(&mut b, &mut n, &[0x48, 0xBA]); // mov rdx, imm64
    put(&mut b, &mut n, &aff.to_le_bytes());
    put(&mut b, &mut n, &[0x48, 0xB8]); // mov rax, imm64
    put(&mut b, &mut n, &func.to_le_bytes());
    put(&mut b, &mut n, &[0xFF, 0xD0]); // call rax
    put(&mut b, &mut n, &[0x48, 0x83, 0xC4, 0x28]); // add rsp, 0x28
    put(&mut b, &mut n, &[0xC3]); // ret
    (b, n)
}

/// x86 __stdcall wrapper calling SetWindowDisplayAffinity. 20 bytes.
fn wrap_x86_affinity(hwnd: u32, aff: u32, func: u32) -> ([u8; 64], usize) {
    let mut b = [0u8; 64];
    let mut n = 0;
    put(&mut b, &mut n, &[0x68]); // push dwAffinity
    put(&mut b, &mut n, &aff.to_le_bytes());
    put(&mut b, &mut n, &[0x68]); // push hWnd
    put(&mut b, &mut n, &hwnd.to_le_bytes());
    put(&mut b, &mut n, &[0xB8]); // mov eax, funcAddr
    put(&mut b, &mut n, &func.to_le_bytes());
    put(&mut b, &mut n, &[0xFF, 0xD0]); // call eax
    put(&mut b, &mut n, &[0xC2, 0x04, 0x00]); // ret 4 (stdcall thread-proc cleanup)
    (b, n)
}

/// x64 wrapper calling LoadLibraryW(strPtr), normalizing HMODULE != 0 to 1.
fn wrap_x64_loadlib(str_ptr: u64, func: u64) -> ([u8; 64], usize) {
    let mut b = [0u8; 64];
    let mut n = 0;
    put(&mut b, &mut n, &[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
    put(&mut b, &mut n, &[0x48, 0xB9]); // mov rcx, strPtr
    put(&mut b, &mut n, &str_ptr.to_le_bytes());
    put(&mut b, &mut n, &[0x48, 0xB8]); // mov rax, func
    put(&mut b, &mut n, &func.to_le_bytes());
    put(&mut b, &mut n, &[0xFF, 0xD0]); // call rax
    put(&mut b, &mut n, &[0x48, 0x85, 0xC0]); // test rax, rax
    put(&mut b, &mut n, &[0x0F, 0x95, 0xC0]); // setne al
    put(&mut b, &mut n, &[0x0F, 0xB6, 0xC0]); // movzx eax, al
    put(&mut b, &mut n, &[0x48, 0x83, 0xC4, 0x28]); // add rsp, 0x28
    put(&mut b, &mut n, &[0xC3]); // ret
    (b, n)
}

/// x86 __stdcall wrapper calling LoadLibraryW(strPtr), normalizing to 1/0.
fn wrap_x86_loadlib(str_ptr: u32, func: u32) -> ([u8; 64], usize) {
    let mut b = [0u8; 64];
    let mut n = 0;
    put(&mut b, &mut n, &[0x68]); // push strPtr
    put(&mut b, &mut n, &str_ptr.to_le_bytes());
    put(&mut b, &mut n, &[0xB8]); // mov eax, func
    put(&mut b, &mut n, &func.to_le_bytes());
    put(&mut b, &mut n, &[0xFF, 0xD0]); // call eax
    put(&mut b, &mut n, &[0x85, 0xC0]); // test eax, eax
    put(&mut b, &mut n, &[0x0F, 0x95, 0xC0]); // setne al
    put(&mut b, &mut n, &[0x0F, 0xB6, 0xC0]); // movzx eax, al
    put(&mut b, &mut n, &[0xC2, 0x04, 0x00]); // ret 4
    (b, n)
}

// --- remote execution ---

fn write_remote(proc: HANDLE, mem: &RemoteMemory, data: &[u8]) -> WinResult<()> {
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            proc,
            mem.ptr,
            data.as_ptr() as *const c_void,
            data.len(),
            &mut written,
        )
    };
    if ok == 0 {
        Err(WinError::last())
    } else {
        Ok(())
    }
}

/// How long the UI thread waits for the target to run the wrapper.
const REMOTE_WAIT_MS: u32 = 1000;

/// Write code into the target, flip it to RX, run it on a remote thread and
/// return the thread's exit code (the wrapper's EAX). RAII frees the memory,
/// except on ERROR_TIMEOUT, where the thread may still run it later.
fn run_code(proc: HANDLE, code: &[u8]) -> WinResult<u32> {
    let mem = RemoteMemory::alloc(proc, code.len())?;
    write_remote(proc, &mem, code)?;

    let mut old = 0u32;
    if unsafe { VirtualProtectEx(proc, mem.ptr, code.len(), PAGE_EXECUTE_READ, &mut old) } == 0 {
        return Err(WinError::last());
    }
    unsafe { FlushInstructionCache(proc, mem.ptr, code.len()) };

    let start: unsafe extern "system" fn(*mut c_void) -> u32 =
        unsafe { std::mem::transmute(mem.ptr) };
    let thread = OwnedHandle::new(unsafe {
        CreateRemoteThread(
            proc,
            std::ptr::null(),
            0,
            Some(start),
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
        )
    })?;
    if unsafe { WaitForSingleObject(thread.get(), REMOTE_WAIT_MS) } != WAIT_OBJECT_0 {
        // Freeing code a suspended thread has yet to run would crash the target.
        std::mem::forget(mem);
        return Err(WinError(ERROR_TIMEOUT));
    }

    let mut exit = 0u32;
    if unsafe { GetExitCodeThread(thread.get(), &mut exit) } == 0 {
        return Err(WinError::last());
    }
    Ok(exit)
}

/// Ensure user32.dll is loaded in the target, loading it via injected
/// LoadLibraryW if needed; returns its module base.
fn ensure_user32(proc: HANDLE, arch: TargetArch) -> WinResult<usize> {
    if let Some(base) = pe::module_base(proc, arch, "user32.dll") {
        return Ok(base);
    }
    let kernel32 =
        pe::module_base(proc, arch, "kernel32.dll").ok_or(WinError(ERROR_MOD_NOT_FOUND))?;
    let ll_rva =
        pe::kernel32_loadlibraryw_rva(arch).ok_or(WinError(ERROR_PROC_NOT_FOUND))?;
    let loadlib = kernel32 + ll_rva as usize;

    let dll = wide("user32.dll");
    let bytes: &[u8] =
        unsafe { std::slice::from_raw_parts(dll.as_ptr() as *const u8, dll.len() * 2) };
    let str_mem = RemoteMemory::alloc(proc, bytes.len())?;
    write_remote(proc, &str_mem, bytes)?;

    let (code, len) = match arch {
        TargetArch::X64 => wrap_x64_loadlib(str_mem.ptr as u64, loadlib as u64),
        TargetArch::X86 => wrap_x86_loadlib(str_mem.ptr as u32, loadlib as u32),
    };
    let ret = run_code(proc, &code[..len]);
    if ret == Err(WinError(ERROR_TIMEOUT)) {
        std::mem::forget(str_mem); // the late thread still reads the DLL name
    }
    if ret? == 0 {
        return Err(WinError(ERROR_MOD_NOT_FOUND));
    }
    pe::module_base(proc, arch, "user32.dll").ok_or(WinError(ERROR_MOD_NOT_FOUND))
}

/// Apply or clear WDA_EXCLUDEFROMCAPTURE on a window owned by process pid.
pub fn set_affinity(pid: u32, hwnd: HWND, exclude: bool) -> WinResult<()> {
    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_WRITE
        | PROCESS_VM_READ;
    let proc = OwnedHandle::new(unsafe { OpenProcess(access, 0, pid) })?;
    let arch = pe::process_arch(proc.get())?;

    let user32 = ensure_user32(proc.get(), arch)?;
    let rva = pe::user32_affinity_rva(arch).ok_or(WinError(ERROR_PROC_NOT_FOUND))?;
    let func = user32 + rva as usize;
    let aff = if exclude {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };

    let (code, len) = match arch {
        TargetArch::X64 => wrap_x64_affinity(hwnd as u64, aff as u64, func as u64),
        TargetArch::X86 => wrap_x86_affinity(hwnd as u32, aff, func as u32),
    };
    // Wrapper returns SetWindowDisplayAffinity's BOOL directly in EAX.
    if run_code(proc.get(), &code[..len])? == 0 {
        Err(WinError(ERROR_GEN_FAILURE))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verify the hand-assembled wrappers match the documented byte layouts.
    #[test]
    fn wrapper_byte_layouts() {
        let (c, n) = wrap_x64_affinity(0xAABB, 0x11, 0xCCDD);
        assert_eq!(n, 41);
        assert_eq!(&c[0..4], &[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
        assert_eq!(&c[34..36], &[0xFF, 0xD0]); // call rax
        assert_eq!(&c[36..41], &[0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp,0x28; ret

        let (c, n) = wrap_x86_affinity(0xAABB, 0x11, 0xCCDD);
        assert_eq!(n, 20);
        assert_eq!(c[0], 0x68); // push imm32
        assert_eq!(&c[15..17], &[0xFF, 0xD0]); // call eax
        assert_eq!(&c[17..20], &[0xC2, 0x04, 0x00]); // ret 4

        let (c, n) = wrap_x64_loadlib(0xAABB, 0xCCDD);
        assert_eq!(n, 40);
        assert_eq!(&c[26..29], &[0x48, 0x85, 0xC0]); // test rax, rax
        assert_eq!(c[39], 0xC3); // ret

        let (c, n) = wrap_x86_loadlib(0xAABB, 0xCCDD);
        assert_eq!(n, 23);
        assert_eq!(&c[12..14], &[0x85, 0xC0]); // test eax, eax
        assert_eq!(&c[20..23], &[0xC2, 0x04, 0x00]); // ret 4
    }
}
