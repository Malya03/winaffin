//! Minimal shared Win32 glue: typed error, zero-cost RAII guards, dynamic
//! symbol resolution and small UTF-16 helpers. Each guard owns exactly the one
//! handle or pointer it wraps and releases it on drop.

use std::ffi::{c_void, CStr};
use std::fmt;
use std::path::PathBuf;

use windows_sys::core::{PCSTR, PWSTR};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HMODULE, HWND};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_FORMAT};
use windows_sys::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath};
use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;

/// A typed Win32 error carrying a GetLastError / HRESULT-style code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinError(pub u32);

impl WinError {
    /// Capture the calling thread's last error code.
    #[inline]
    pub fn last() -> Self {
        WinError(unsafe { GetLastError() })
    }
}

impl fmt::Display for WinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Win32 error {} (0x{:08X})", self.0, self.0)
    }
}

impl std::error::Error for WinError {}

pub type WinResult<T> = Result<T, WinError>;

/// Owns a kernel HANDLE and closes it on drop.
#[repr(transparent)]
pub struct OwnedHandle(HANDLE);

impl OwnedHandle {
    /// Wrap a handle, turning NULL / INVALID_HANDLE_VALUE into the last error.
    #[inline]
    pub fn new(h: HANDLE) -> WinResult<Self> {
        if h.is_null() || h as isize == -1 {
            Err(WinError::last())
        } else {
            Ok(OwnedHandle(h))
        }
    }
    #[inline]
    pub fn get(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

// --- UTF-16 helpers ---

/// NUL-terminated UTF-16 for a one-off literal (class names, titles, paths).
#[inline]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Decode a (possibly NUL-terminated) UTF-16 buffer into a String.
#[inline]
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Whether UTF-16 text (without its NUL) is `s`, ignoring ASCII case.
pub fn eq_wide(w: &[u16], s: &str) -> bool {
    let fold = |c: u16| if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c };
    w.iter().copied().map(fold).eq(s.encode_utf16().map(fold))
}

/// Whether a window is of the class `name`.
pub fn is_class(hwnd: HWND, name: &str) -> bool {
    let mut buf = [0u16; 64]; // a longer name is cut, and so never equal to ours
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    eq_wide(&buf[..n.max(0) as usize], name)
}

/// Full path of a process image; `buf` holds it with a NUL. Anything periodic should
/// ask for PROCESS_NAME_NATIVE: finding the drive letter for PROCESS_NAME_WIN32 costs
/// device I/O on every call.
pub fn image_path(proc: HANDLE, format: PROCESS_NAME_FORMAT, buf: &mut [u16]) -> Option<&[u16]> {
    let mut len = buf.len() as u32;
    (unsafe { QueryFullProcessImageNameW(proc, format, buf.as_mut_ptr(), &mut len) } != 0)
        .then(|| &buf[..len as usize])
}

/// Pack an RGB triple into a Win32 COLORREF (0x00BBGGRR).
#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

// --- dynamic resolution ---

/// Load a DLL from System32 only, never from the .exe's own folder.
pub fn load_library(name: &str) -> Option<HMODULE> {
    let w = wide(name);
    let h = unsafe { LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    (!h.is_null()).then_some(h)
}

/// Resolve an export by name; returns its raw address.
pub fn proc_by_name(module: HMODULE, name: &CStr) -> Option<*const c_void> {
    unsafe { GetProcAddress(module, name.as_ptr() as PCSTR) }.map(|f| f as *const c_void)
}

/// Resolve an export by ordinal (MAKEINTRESOURCE semantics).
pub fn proc_by_ordinal(module: HMODULE, ordinal: u16) -> Option<*const c_void> {
    unsafe { GetProcAddress(module, ordinal as usize as PCSTR) }.map(|f| f as *const c_void)
}

/// The user's Roaming AppData directory (`%APPDATA%`), with a Known Folder
/// fallback when the environment variable is missing.
pub fn roaming_appdata() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    let mut raw: PWSTR = std::ptr::null_mut();
    let hr = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_RoamingAppData,
            0,
            std::ptr::null_mut(),
            &mut raw,
        )
    };
    let path = (hr >= 0 && !raw.is_null()).then(|| {
        let mut len = 0usize;
        while unsafe { *raw.add(len) } != 0 {
            len += 1;
        }
        PathBuf::from(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw, len) }))
    });
    // To be freed even on failure; null is fine.
    unsafe { CoTaskMemFree(raw as *const c_void) };
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_text_compares_without_ascii_case() {
        let w: Vec<u16> = "ConHost.EXE".encode_utf16().collect();
        assert!(eq_wide(&w, "conhost.exe"));
        assert!(!eq_wide(&w[..7], "conhost.exe") && !eq_wide(&w, "conhost"));
        assert!(!eq_wide(&[0x40, 0x5B], "`{")); // the neighbors of A-Z
    }
}
