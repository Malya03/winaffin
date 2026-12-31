//! System light/dark theme detection and application via DWM + undocumented
//! uxtheme ordinals, with safe fallbacks when an ordinal is missing.

use std::ffi::c_void;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Controls::SetWindowTheme;

use crate::ffi::{load_library, proc_by_ordinal, rgb, wide, DWMWA_USE_IMMERSIVE_DARK_MODE};

// PreferredAppMode values (uxtheme ordinal 135 on 1809+).
const APPMODE_DEFAULT: i32 = 0;
const APPMODE_ALLOW_DARK: i32 = 1;

pub struct Palette {
    pub bg: u32,
    pub text: u32,
    pub ctrl_bg: u32,
    pub btn_face: u32,
    pub btn_pressed: u32,
    pub btn_border: u32,
    pub sel_bg: u32,
    pub sel_text: u32,
    /// Row tints: hidden before or outside this session / hidden by this session.
    pub hidden_bg: u32,
    pub session_bg: u32,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: rgb(32, 32, 32),
            text: rgb(240, 240, 240),
            ctrl_bg: rgb(45, 45, 48),
            btn_face: rgb(55, 55, 58),
            btn_pressed: rgb(80, 80, 84),
            btn_border: rgb(90, 90, 94),
            sel_bg: rgb(0, 95, 184),
            sel_text: rgb(255, 255, 255),
            hidden_bg: rgb(48, 60, 86),
            session_bg: rgb(28, 74, 64),
        }
    } else {
        Palette {
            bg: rgb(240, 240, 240),
            text: rgb(0, 0, 0),
            ctrl_bg: rgb(255, 255, 255),
            btn_face: rgb(225, 225, 225),
            btn_pressed: rgb(200, 200, 200),
            btn_border: rgb(160, 160, 160),
            sel_bg: rgb(0, 120, 215),
            sel_text: rgb(255, 255, 255),
            hidden_bg: rgb(204, 216, 242),
            session_bg: rgb(190, 236, 216),
        }
    }
}

/// Read HKCU AppsUseLightTheme: 0 => dark, 1 => light (default light on error).
pub fn system_is_dark() -> bool {
    let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let val = wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    rc == 0 && data == 0
}

/// Apply the dark/light look to a top-level window and its non-client frame.
pub fn apply_window(hwnd: HWND, dark: bool) {
    let flag: BOOL = dark as BOOL;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &flag as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as u32,
        );
    }

    if let Some(ux) = load_library("uxtheme.dll") {
        if let Some(p) = proc_by_ordinal(ux, 135) {
            type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
            let f: SetPreferredAppMode = unsafe { std::mem::transmute(p) };
            unsafe {
                f(if dark {
                    APPMODE_ALLOW_DARK
                } else {
                    APPMODE_DEFAULT
                })
            };
        }
        allow_dark_for_window(ux, hwnd, dark);
        if let Some(p) = proc_by_ordinal(ux, 136) {
            type FlushMenuThemes = unsafe extern "system" fn();
            let f: FlushMenuThemes = unsafe { std::mem::transmute(p) };
            unsafe { f() };
        }
    }

    let theme = if dark {
        wide("DarkMode_Explorer")
    } else {
        wide("Explorer")
    };
    unsafe { SetWindowTheme(hwnd, theme.as_ptr(), std::ptr::null()) };
}

/// uxtheme ordinal 133 AllowDarkModeForWindow(hwnd, allow); also used per child.
pub fn allow_dark_for_window(ux: windows_sys::Win32::Foundation::HMODULE, hwnd: HWND, dark: bool) {
    if let Some(p) = proc_by_ordinal(ux, 133) {
        type AllowDarkModeForWindow = unsafe extern "system" fn(HWND, BOOL) -> BOOL;
        let f: AllowDarkModeForWindow = unsafe { std::mem::transmute(p) };
        unsafe { f(hwnd, dark as BOOL) };
    }
}
