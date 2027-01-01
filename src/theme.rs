//! System light/dark theme detection and application via DWM + undocumented
//! uxtheme ordinals, with safe fallbacks when an ordinal is missing.

use std::ffi::c_void;
use std::mem::transmute;
use std::sync::OnceLock;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Controls::SetWindowTheme;

use crate::ffi::{load_library, proc_by_ordinal, rgb, wide};

// PreferredAppMode values (uxtheme ordinal 135 on 1809+).
const APPMODE_DEFAULT: i32 = 0;
const APPMODE_ALLOW_DARK: i32 = 1;

/// COLORREFs of everything we paint.
pub struct Palette {
    pub bg: u32,
    pub text: u32,
    pub ctrl_bg: u32,
    pub btn_face: u32,
    pub border: u32,
    pub sel_bg: u32,
    pub sel_text: u32,
    /// Row tints: hidden before or outside this session / hidden by this session.
    pub hidden_bg: u32,
    pub session_bg: u32,
}

static DARK: Palette = Palette {
    bg: rgb(32, 32, 32),
    text: rgb(240, 240, 240),
    ctrl_bg: rgb(45, 45, 48),
    btn_face: rgb(55, 55, 58),
    border: rgb(90, 90, 94),
    sel_bg: rgb(0, 95, 184),
    sel_text: rgb(255, 255, 255),
    hidden_bg: rgb(48, 60, 86),
    session_bg: rgb(28, 74, 64),
};

static LIGHT: Palette = Palette {
    bg: rgb(240, 240, 240),
    text: rgb(0, 0, 0),
    ctrl_bg: rgb(255, 255, 255),
    btn_face: rgb(225, 225, 225),
    border: rgb(160, 160, 160),
    sel_bg: rgb(0, 120, 215),
    sel_text: rgb(255, 255, 255),
    hidden_bg: rgb(204, 216, 242),
    session_bg: rgb(190, 236, 216),
};

pub fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

// Hotkey notification colors, the same in both themes. The first two are the
// defaults of a setting.
pub const NOTIFY_HIDDEN: u32 = rgb(16, 124, 65);
pub const NOTIFY_VISIBLE: u32 = rgb(247, 168, 37);
pub const NOTIFY_FAILED: u32 = rgb(196, 43, 28);

/// WCAG relative luminance of a COLORREF.
fn luminance(color: u32) -> f32 {
    let channel = |shift: u32| {
        let v = (color >> shift & 0xFF) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(0) + 0.7152 * channel(8) + 0.0722 * channel(16)
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `preferred` if it is readable on `bg` (WCAG AA), else black or white.
pub fn readable_text(bg: u32, preferred: u32) -> u32 {
    const BLACK: u32 = rgb(0, 0, 0);
    const WHITE: u32 = rgb(255, 255, 255);
    if contrast(bg, preferred) >= 4.5 {
        preferred
    } else if contrast(bg, BLACK) >= contrast(bg, WHITE) {
        BLACK
    } else {
        WHITE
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

/// The undocumented dark mode functions of uxtheme, None where missing.
struct DarkMode {
    /// Ordinal 133, AllowDarkModeForWindow.
    allow_for_window: Option<unsafe extern "system" fn(HWND, BOOL) -> BOOL>,
    /// Ordinal 135, SetPreferredAppMode.
    set_app_mode: Option<unsafe extern "system" fn(i32) -> i32>,
    /// Ordinal 136, FlushMenuThemes.
    flush_menus: Option<unsafe extern "system" fn()>,
}

fn dark_mode() -> &'static DarkMode {
    static CELL: OnceLock<DarkMode> = OnceLock::new();
    CELL.get_or_init(|| {
        let ux = load_library("uxtheme.dll");
        let proc = |ordinal| ux.and_then(|ux| proc_by_ordinal(ux, ordinal));
        unsafe {
            DarkMode {
                allow_for_window: proc(133)
                    .map(|p| transmute::<*const c_void, unsafe extern "system" fn(HWND, BOOL) -> BOOL>(p)),
                set_app_mode: proc(135)
                    .map(|p| transmute::<*const c_void, unsafe extern "system" fn(i32) -> i32>(p)),
                flush_menus: proc(136)
                    .map(|p| transmute::<*const c_void, unsafe extern "system" fn()>(p)),
            }
        }
    })
}

/// Apply the dark/light look to a top-level window and its non-client frame.
pub fn apply_window(hwnd: HWND, dark: bool) {
    let flag: BOOL = dark as BOOL;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &flag as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as u32,
        );
    }
    if let Some(f) = dark_mode().set_app_mode {
        unsafe { f(if dark { APPMODE_ALLOW_DARK } else { APPMODE_DEFAULT }) };
    }
    set_explorer_theme(hwnd, dark);
    if let Some(f) = dark_mode().flush_menus {
        unsafe { f() };
    }
}

/// Explorer's visual style, which includes the flat Windows 10/11 scrollbar.
pub fn set_explorer_theme(hwnd: HWND, dark: bool) {
    set_theme(hwnd, dark, "Explorer", "DarkMode_Explorer");
}

/// Switch a control to the `light_name` or `dark_name` visual style. Dark mode has to
/// be allowed first: SetWindowTheme makes the control reload its theme
/// (WM_THEMECHANGED) right away.
pub fn set_theme(hwnd: HWND, dark: bool, light_name: &str, dark_name: &str) {
    if let Some(f) = dark_mode().allow_for_window {
        unsafe { f(hwnd, dark as BOOL) };
    }
    let theme = wide(if dark { dark_name } else { light_name });
    unsafe { SetWindowTheme(hwnd, theme.as_ptr(), std::ptr::null()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_readable_on_any_color() {
        for dark in [false, true] {
            let p = palette(dark);
            for bg in [p.ctrl_bg, p.hidden_bg, p.session_bg] {
                assert_eq!(readable_text(bg, p.text), p.text);
            }
            for i in 0..4096u32 {
                let bg = rgb((i >> 8) as u8 * 17, (i >> 4 & 15) as u8 * 17, (i & 15) as u8 * 17);
                assert!(contrast(bg, readable_text(bg, p.text)) >= 4.5, "{bg:06X}");
            }
        }
    }
}
