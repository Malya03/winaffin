//! Click-through popups that show what the hotkey did, without ever appearing in
//! a screen capture.
//!
//! Every popup is excluded from capture while it is still hidden, and is not
//! shown at all if that fails. They are layered with a constant alpha only: a
//! color key can turn the exclusion into a black box. They have no title, so
//! win_enum skips them, and never take the focus.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, MonitorFromWindow, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, GetWindowRect,
    RegisterClassExW, SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, GWLP_USERDATA, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_SHOWNOACTIVATE, WM_ERASEBKGND, WM_NCDESTROY, WM_PAINT, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::ffi::{rgb, wide, WDA_EXCLUDEFROMCAPTURE};
use crate::theme;
use crate::win32_ui::{self, Font, Wnd, FONT_PT};

#[derive(Clone, Copy, PartialEq)]
pub enum Outcome {
    Hidden,
    Visible,
    Failed,
}

impl Outcome {
    fn accent(self) -> u32 {
        match self {
            Outcome::Hidden => rgb(16, 124, 65),
            Outcome::Visible => rgb(247, 168, 37),
            Outcome::Failed => rgb(196, 43, 28),
        }
    }
}

/// Popups on the screen; dropping this removes them.
pub struct Overlay(Vec<HWND>);

impl Drop for Overlay {
    fn drop(&mut self) {
        for &hwnd in &self.0 {
            unsafe { DestroyWindow(hwnd) };
        }
    }
}

/// What a popup shows, owned by its window.
struct Content {
    accent: u32,
    /// None for a border strip, which is all accent color.
    toast: Option<Toast>,
}

struct Toast {
    name: String,
    message: String,
    font: Font,
    dpi: i32,
    dark: bool,
}

// Toast layout in 96-DPI pixels.
const PAD: i32 = 12;
const LINE_H: i32 = 18;
const BADGE_GAP: i32 = 6;
const BADGE_H: i32 = 24;
const BADGE_PAD: i32 = 8;
const MIN_W: i32 = 200;
const MAX_W: i32 = 460;
const SCREEN_MARGIN: i32 = 16;
const BORDER: i32 = 3;

impl Overlay {
    /// A card with the program's name and a colored badge in the bottom right
    /// corner of the target's monitor.
    pub fn toast(target: Wnd, outcome: Outcome, name: String, message: String, dark: bool) -> Option<Overlay> {
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let monitor = unsafe { MonitorFromWindow(target.raw(), MONITOR_DEFAULTTONEAREST) };
        if unsafe { GetMonitorInfoW(monitor, &mut mi) } == 0 {
            return None;
        }
        let work = mi.rcWork;
        let overlay = Overlay(vec![popup(&work, 242)?]);
        let hwnd = overlay.0[0];
        // Its own DPI is the monitor's; the target may not be DPI-aware.
        let dpi = win32_ui::dpi_for(Wnd(hwnd));
        let px = |v: i32| v * dpi / 96;
        let font = Font::new(dpi, "Segoe UI", FONT_PT);
        let w = (win32_ui::text_width(&font, &name) + px(2 * PAD))
            .max(win32_ui::text_width(&font, &message) + px(2 * (PAD + BADGE_PAD)))
            .clamp(px(MIN_W), px(MAX_W));
        let h = px(2 * PAD + LINE_H + BADGE_GAP + BADGE_H);
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                work.right - px(SCREEN_MARGIN) - w,
                work.bottom - px(SCREEN_MARGIN) - h,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            // Windows 11 only; fails harmlessly on Windows 10.
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &DWMWCP_ROUND as *const _ as *const c_void,
                size_of::<i32>() as u32,
            );
        }
        let toast = Toast { name, message, font, dpi, dark };
        set_content(hwnd, Content { accent: outcome.accent(), toast: Some(toast) });
        overlay.show()
    }

    /// Four strips along the inner edges of the target.
    pub fn border(target: Wnd, outcome: Outcome) -> Option<Overlay> {
        let bounds = frame_bounds(target.raw())?;
        let mut overlay = Overlay(Vec::with_capacity(4));
        for _ in 0..4 {
            let hwnd = popup(&bounds, 230)?;
            overlay.0.push(hwnd);
            set_content(hwnd, Content { accent: outcome.accent(), toast: None });
        }
        let thickness = BORDER * win32_ui::dpi_for(Wnd(overlay.0[0])) / 96;
        for (&hwnd, rc) in overlay.0.iter().zip(strips(&bounds, thickness)) {
            let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
            unsafe {
                SetWindowPos(hwnd, null_mut(), rc.left, rc.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE)
            };
        }
        overlay.show()
    }

    fn show(self) -> Option<Overlay> {
        for &hwnd in &self.0 {
            unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
        Some(self)
    }
}

/// Visible bounds of a window, without the invisible resize borders.
fn frame_bounds(hwnd: HWND) -> Option<RECT> {
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let p = &mut rc as *mut RECT;
    let found = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            p as *mut c_void,
            size_of::<RECT>() as u32,
        ) == 0
            || GetWindowRect(hwnd, p) != 0
    };
    (found && rc.left < rc.right && rc.top < rc.bottom).then_some(rc)
}

/// Top, bottom, left and right edge of `rc`, inside it so that the border of a
/// maximized window stays on its monitor.
fn strips(rc: &RECT, thickness: i32) -> [RECT; 4] {
    let t = thickness.clamp(1, ((rc.bottom - rc.top) / 2).max(1));
    let (top, bottom) = (rc.top + t, rc.bottom - t);
    [
        RECT { bottom: top, ..*rc },
        RECT { top: bottom, ..*rc },
        RECT { top, bottom, right: rc.left + t, ..*rc },
        RECT { top, bottom, left: rc.right - t, ..*rc },
    ]
}

/// A hidden popup on the monitor of `rc`, already excluded from capture; None if
/// it could not be.
fn popup(rc: &RECT, alpha: u8) -> Option<HWND> {
    static REGISTER: Once = Once::new();
    let class = wide("WinAffinOverlay");
    REGISTER.call_once(|| {
        let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(overlay_proc);
        wc.hInstance = win32_ui::module();
        wc.lpszClassName = class.as_ptr();
        unsafe { RegisterClassExW(&wc) };
    });
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            class.as_ptr(),
            null(),
            WS_POPUP,
            rc.left,
            rc.top,
            1,
            1,
            null_mut(),
            null_mut(),
            win32_ui::module(),
            null(),
        );
        if hwnd.is_null() {
            return None;
        }
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
            DestroyWindow(hwnd);
            return None;
        }
        SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
        Some(hwnd)
    }
}

fn set_content(hwnd: HWND, content: Content) {
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(content)) as isize) };
}

extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let content = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Content;
    match msg {
        WM_ERASEBKGND => 1, // WM_PAINT covers everything
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            unsafe { BeginPaint(hwnd, &mut ps) };
            if let Some(content) = unsafe { content.as_ref() } {
                paint(hwnd, &ps, content);
            }
            unsafe { EndPaint(hwnd, &ps) };
            0
        }
        WM_NCDESTROY => {
            if !content.is_null() {
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
                drop(unsafe { Box::from_raw(content) });
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn paint(hwnd: HWND, ps: &PAINTSTRUCT, content: &Content) {
    let (right, bottom) = Wnd(hwnd).client_size();
    let rc = RECT { left: 0, top: 0, right, bottom };
    let Some(toast) = &content.toast else {
        win32_ui::fill(ps.hdc, &rc, content.accent);
        return;
    };
    let px = |v: i32| v * toast.dpi / 96;
    let palette = theme::palette(toast.dark);
    let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
    win32_ui::fill(ps.hdc, &rc, palette.ctrl_bg);
    win32_ui::frame(ps.hdc, &rc, palette.btn_border);

    let pad = px(PAD);
    let name = RECT { left: pad, top: pad, right: right - pad, bottom: pad + px(LINE_H) };
    win32_ui::draw_text(ps.hdc, &toast.name, &name, palette.text, flags, toast.font.0);

    let badge = RECT { top: name.bottom + px(BADGE_GAP), bottom: bottom - pad, ..name };
    win32_ui::fill(ps.hdc, &badge, content.accent);
    let text = RECT { left: badge.left + px(BADGE_PAD), right: badge.right - px(BADGE_PAD), ..badge };
    let color = theme::readable_text(content.accent, rgb(255, 255, 255));
    win32_ui::draw_text(ps.hdc, &toast.message, &text, color, flags, toast.font.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_frame_the_window_without_overlapping() {
        let area = |r: &RECT| (r.right - r.left) * (r.bottom - r.top);
        let rc = RECT { left: -100, top: 50, right: 300, bottom: 250 };
        let all = strips(&rc, 3);
        assert_eq!(all.iter().map(area).sum::<i32>(), 400 * 200 - 394 * 194);
        for s in &all {
            assert!(s.left >= rc.left && s.right <= rc.right);
            assert!(s.top >= rc.top && s.bottom <= rc.bottom && area(s) > 0);
        }
    }
}
