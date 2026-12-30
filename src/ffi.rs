//! Minimal shared Win32 glue: typed error, zero-cost RAII guards, dynamic
//! symbol resolution and small UTF-16 helpers. Each guard owns exactly the one
//! handle or pointer it wraps and releases it on drop.

use std::ffi::c_void;
use std::fmt;
use std::path::PathBuf;

use windows_sys::core::{PCSTR, PWSTR};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, HMODULE};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath};

// Small constants kept local so feature churn in windows-sys cannot break us.
pub const WDA_NONE: u32 = 0x00;
pub const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
pub const DWMWA_CLOAKED: u32 = 14;
pub const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
pub const LIST_MODULES_32BIT: u32 = 0x01;
pub const LIST_MODULES_64BIT: u32 = 0x02;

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

/// Resolve an export by (NUL-terminated) name; returns its raw address.
pub fn proc_by_name(module: HMODULE, name: &[u8]) -> Option<*const c_void> {
    unsafe { GetProcAddress(module, name.as_ptr() as PCSTR) }.map(|f| f as *const c_void)
}

/// Resolve an export by ordinal (MAKEINTRESOURCE semantics).
pub fn proc_by_ordinal(module: HMODULE, ordinal: u16) -> Option<*const c_void> {
    unsafe { GetProcAddress(module, ordinal as usize as PCSTR) }.map(|f| f as *const c_void)
}

/// The user's Roaming AppData directory (`%APPDATA%`), with a Known Folder
/// fallback when the environment variable is missing.
pub fn roaming_appdata() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("APPDATA") {
        if !v.is_empty() {
            return Some(PathBuf::from(v));
        }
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
    if hr < 0 || raw.is_null() {
        return None;
    }
    let mut len = 0usize;
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw, len) });
    unsafe { CoTaskMemFree(raw as *const c_void) };
    Some(PathBuf::from(s))
}
