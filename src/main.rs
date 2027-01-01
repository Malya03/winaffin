#![windows_subsystem = "windows"]
//! winaffin - Window Capture Privacy Utility.
//!
//! Excludes user-picked windows from screen capture via the DWM privacy flag
//! WDA_EXCLUDEFROMCAPTURE, applied cross-process by a tiny injected call wrapper.

mod affinity;
mod ffi;
mod overlay;
mod pe;
mod rules_ui;
mod settings;
mod settings_ui;
mod theme;
mod ui;
mod win32_ui;
mod win_enum;

use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_BAR_CLASSES, ICC_LISTVIEW_CLASSES, ICC_STANDARD_CLASSES,
    INITCOMMONCONTROLSEX,
};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

use ffi::{load_library, proc_by_name};

/// Minimum build (Windows 10 2004) that supports WDA_EXCLUDEFROMCAPTURE.
const MIN_BUILD: u32 = 19041;

/// Query the real OS build via ntdll!RtlGetVersion (not subject to manifest shimming).
fn os_build() -> u32 {
    if let Some(ntdll) = load_library("ntdll.dll") {
        if let Some(p) = proc_by_name(ntdll, b"RtlGetVersion\0") {
            type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
            let f: RtlGetVersion = unsafe { std::mem::transmute(p) };
            let mut vi: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
            vi.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
            if unsafe { f(&mut vi) } == 0 {
                return vi.dwBuildNumber;
            }
        }
    }
    0
}

fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&icc);
    }

    let build = os_build();
    if build != 0 && build < MIN_BUILD {
        win32_ui::error_box(&format!(
            "winaffin needs Windows 10 build {} or newer.\nDetected build: {}.",
            MIN_BUILD, build
        ));
        return;
    }

    if pe::host_is_arm64() {
        win32_ui::error_box("winaffin does not support Windows on ARM64.");
        return;
    }

    if let Err(e) = ui::run() {
        win32_ui::error_box(&format!("Fatal error: {e}"));
    }
}
