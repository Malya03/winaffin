//! Safe, themed Win32 widget toolkit for winaffin.
//!
//! Together with overlay.rs this is the ONLY UI module allowed to use `unsafe`.
//! It owns the window
//! class, the single generic `wnd_proc` bridge, every control, the custom
//! painting where no native control fits (list rows and header, color swatches,
//! status strip, dark checkbox labels), the tray icon and menus. Application
//! logic (ui.rs, rules_ui.rs) talks to it purely through safe handles, the
//! `Handler` trait and the `Event` enum, so those modules compile under
//! `#![deny(unsafe_code)]`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CreateFontW, CreateSolidBrush, DeleteObject, DrawFocusRect, DrawTextW, FillRect, FrameRect,
    GetDC, GetStockObject, GetTextExtentPoint32W, InvalidateRect, Polygon, RedrawWindow, ReleaseDC,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, UpdateWindow, DEFAULT_CHARSET, DT_CALCRECT,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, HFONT,
    NULL_PEN, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
};
use windows_sys::Win32::System::SystemServices::{
    SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_NOPREFIX, SS_OWNERDRAW,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Controls::{
    CloseThemeData, DrawThemeBackground, GetComboBoxInfo, GetThemePartSize, ImageList_Create,
    ImageList_Destroy, ImageList_Draw, ImageList_GetIconSize, ImageList_ReplaceIcon,
    SetWindowTheme, BP_CHECKBOX, BST_CHECKED, BST_HOT, CBS_CHECKEDNORMAL, CBS_UNCHECKEDNORMAL,
    CDDS_ITEMPREPAINT, CDDS_POSTPAINT, CDDS_PREPAINT, CDIS_FOCUS, CDRF_DODEFAULT,
    CDRF_NOTIFYITEMDRAW, CDRF_NOTIFYPOSTPAINT, CDRF_SKIPDEFAULT, COMBOBOXINFO, DRAWITEMSTRUCT,
    HDITEMW, HDI_TEXT, HDM_GETITEMCOUNT, HDM_GETITEMRECT, HDM_GETITEMW, HIMAGELIST, ILC_COLOR32, ILC_MASK,
    ILD_TRANSPARENT, I_IMAGENONE, LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_IMAGE,
    LVIF_STATE, LVIF_TEXT, LVIR_BOUNDS, LVIR_ICON, LVIR_LABEL, LVIS_FOCUSED, LVIS_SELECTED,
    LVITEMW, LVM_DELETEALLITEMS, LVM_DELETEITEM, LVM_ENSUREVISIBLE, LVM_GETCOLUMNWIDTH, LVM_GETHEADER,
    LVM_GETIMAGELIST, LVM_GETITEMCOUNT, LVM_GETITEMRECT, LVM_GETITEMSTATE, LVM_GETITEMTEXTW,
    LVM_GETITEMW, LVM_GETNEXTITEM, LVM_GETSUBITEMRECT, LVM_INSERTCOLUMNW, LVM_INSERTITEMW,
    LVM_SETBKCOLOR, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETIMAGELIST,
    LVM_SETITEMSTATE, LVM_SETITEMW, LVNI_FOCUSED, LVNI_SELECTED, LVN_COLUMNCLICK,
    LVN_ITEMCHANGED, LVSIL_SMALL, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, NMCUSTOMDRAW, NMHDR,
    NMITEMACTIVATE, NMLISTVIEW, NMLVCUSTOMDRAW, NM_CUSTOMDRAW, NM_RCLICK, TS_DRAW,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi, OpenThemeDataForDpi,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, RegisterHotKey, SetFocus,
    UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    VK_SNAPSHOT,
};
use windows_sys::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, SetWindowSubclass, SHGetFileInfoW, Shell_NotifyIconW,
    ShellExecuteW, NIF_ICON, NIF_MESSAGE,
    NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetAncestor, GetClassNameW, GetClientRect,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetNextDlgTabItem, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsChild, IsDialogMessageW, IsIconic, IsWindow, KillTimer, LoadCursorW,
    LoadImageW, MessageBoxW, MoveWindow, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SendMessageW,
    SetClassLongPtrW, SetForegroundWindow, SetTimer, SetWindowDisplayAffinity, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TrackPopupMenuEx, TranslateMessage, BM_GETCHECK,
    BM_GETSTATE, BM_SETCHECK, BN_CLICKED, BST_FOCUS, BST_PUSHED, BS_AUTOCHECKBOX,
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING,
    CB_GETCURSEL, CB_GETITEMHEIGHT, CB_SETCURSEL, CB_SETITEMHEIGHT, CBS_DROPDOWNLIST,
    CW_USEDEFAULT, EN_CHANGE, ES_AUTOHSCROLL, GA_ROOT,
    GCLP_HBRBACKGROUND,
    GWLP_USERDATA, HICON, ICON_BIG, ICON_SMALL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR,
    MB_ICONERROR, MB_OK, MF_STRING, MSG, MSGFLT_ALLOW, SM_CXICON, SM_CXSMICON, SW_HIDE,
    SW_RESTORE, SW_SHOW, SYSTEM_METRICS_INDEX, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_CONTEXTMENU, WM_APP, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_DRAWITEM, WM_ERASEBKGND, WM_GETFONT,
    WM_HOTKEY, WM_NCDESTROY, WM_NOTIFY, WM_SETFONT, WM_SETICON, WM_SETREDRAW, WM_SETTINGCHANGE, WM_SIZE,
    WM_CHAR, WM_GETDLGCODE, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
    CBN_SELCHANGE, DC_HASDEFID, DLGC_WANTALLKEYS, DM_GETDEFID, GW_CHILD, GW_HWNDNEXT, PostMessageW,
    UISF_HIDEFOCUS, UIS_INITIALIZE, WA_INACTIVE, WM_ACTIVATE, WM_CHANGEUISTATE, WM_QUERYUISTATE,
    WM_SETFOCUS,
    WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW, WS_SYSMENU,
    WS_EX_CLIENTEDGE, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::ffi::{
    from_wide, wide, OwnedHandle, WinError, WinResult, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};
use crate::theme;

const WM_TRAY: u32 = WM_APP + 1;
/// Posted by a HotkeyBox: wparam = key (0 if cancelled), lparam = MOD_* flags.
const WM_SHORTCUT: u32 = WM_APP + 2;
const TRAY_UID: u32 = 1;
const SUBCLASS_ID: usize = 1;

// Extra bytes of our window class.
const EXTRA_FOCUS: i32 = 0; // the control to focus when the window is activated
const EXTRA_DEFAULT: i32 = 8; // id of the default button, 0 if none
const EXTRA_BYTES: i32 = 16;

// Tags stored in a control's GWLP_USERDATA.
const TAG_CHECKBOX: isize = 0b001;
const TAG_CAPTURING: isize = 0b010;
/// The swatch's COLORREF sits above the tag bits.
const TAG_SWATCH: isize = 0b100;
const SWATCH_SHIFT: u32 = 8;

// Standard Windows dialog metrics for Segoe UI 9pt, in 96-DPI pixels.
pub const FONT_PT: i32 = 9;
pub const MARGIN: i32 = 11;
pub const GAP: i32 = 7;
/// Height of a button, an edit and a closed ComboBox.
pub const CTRL_H: i32 = 23;
pub const CHECK_H: i32 = 17;
const BUTTON_MIN_W: i32 = 75;
const BUTTON_PAD: i32 = 24;

// Edit control messages (not re-exported by windows-sys in a stable path).
const EM_SETMARGINS: u32 = 0x00D3;
const EM_SETCUEBANNER: u32 = 0x1501;
const EC_LEFTMARGIN: usize = 0x0001;
const EC_RIGHTMARGIN: usize = 0x0002;

// --- shared helpers (unsafe confined here) ---

thread_local! {
    static BRUSHES: RefCell<HashMap<u32, isize>> = RefCell::new(HashMap::new());
    static ICONS: RefCell<HashMap<i32, isize>> = RefCell::new(HashMap::new());
}

/// Process-lifetime cached app icon (resource 1, see build.rs) in the `metric`
/// size for `dpi`. Not LR_SHARED: that cache ignores the requested size.
fn app_icon(dpi: i32, metric: SYSTEM_METRICS_INDEX) -> HICON {
    let size = unsafe { GetSystemMetricsForDpi(metric, dpi as u32) };
    ICONS.with(|m| {
        *m.borrow_mut().entry(size).or_insert_with(|| unsafe {
            LoadImageW(module(), 1 as PCWSTR, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) as isize
        }) as HICON
    })
}

/// Process-lifetime cached solid brush for a color (bounded by palette size).
fn brush_for(color: u32) -> HBRUSH {
    BRUSHES.with(|b| {
        let mut m = b.borrow_mut();
        *m.entry(color)
            .or_insert_with(|| unsafe { CreateSolidBrush(color as COLORREF) } as isize) as HBRUSH
    })
}

pub fn module() -> HINSTANCE {
    unsafe { GetModuleHandleW(null()) }
}

/// Encode a &str as NUL-terminated UTF-16 (stack buffer, heap fallback).
pub fn with_wide_str<R>(s: &str, f: impl FnOnce(*const u16) -> R) -> R {
    const CAP: usize = 256;
    let mut buf = [0u16; CAP];
    let mut n = 0usize;
    for u in s.encode_utf16() {
        if n + 1 >= CAP {
            let mut v: Vec<u16> = s.encode_utf16().collect();
            v.push(0);
            return f(v.as_ptr());
        }
        buf[n] = u;
        n += 1;
    }
    buf[n] = 0;
    f(buf.as_ptr())
}

fn get_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    from_wide(&buf[..n.max(0) as usize])
}

fn ud(hwnd: HWND) -> isize {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }
}
fn set_ud(hwnd: HWND, v: isize) {
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, v) };
}

// --- theme ---

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub bg: u32,
    pub ctrl_bg: u32,
    pub text: u32,
    pub border: u32,
    pub btn_face: u32,
    pub btn_border: u32,
    pub sel_bg: u32,
    pub sel_text: u32,
    pub hidden_bg: u32,
    pub session_bg: u32,
}

// --- events / handler ---

pub enum Event {
    Resize,
    Command(u16),
    ColumnClick(i32),
    /// A context menu is wanted: on the right-clicked row, or from the keyboard.
    RowMenu(Option<usize>),
    Timer(u32),
    Hotkey,
    /// A HotkeyBox captured (MOD_* flags, key), or was cancelled.
    Shortcut(Option<(u32, u32)>),
    TrayLeft,
    TrayRight,
    ThemeChanged,
    DpiChanged(i32),
    TaskbarCreated,
    Destroy,
}

pub trait Handler: 'static {
    fn on_event(&mut self, ev: Event);
    fn theme(&self) -> Theme;
    /// Background and text of an unselected list row.
    fn row_colors(&self, _row: usize) -> (u32, u32) {
        let theme = self.theme();
        (theme.ctrl_bg, theme.text)
    }
    fn quits_app_on_close(&self) -> bool {
        true
    }
}

/// Build a toolkit Theme from the app palette for a light/dark mode.
pub fn make_theme(dark: bool) -> Theme {
    let p = crate::theme::palette(dark);
    Theme {
        dark,
        bg: p.bg,
        ctrl_bg: p.ctrl_bg,
        text: p.text,
        border: p.btn_border,
        btn_face: p.btn_face,
        btn_border: p.btn_border,
        sel_bg: p.sel_bg,
        sel_text: p.sel_text,
        hidden_bg: p.hidden_bg,
        session_bg: p.session_bg,
    }
}

// --- window handle ---

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Wnd(pub HWND);

impl Wnd {
    #[inline]
    pub fn raw(self) -> HWND {
        self.0
    }
    fn send(self, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { SendMessageW(self.0, msg, w, l) }
    }
    pub fn text(self) -> String {
        let len = unsafe { GetWindowTextLengthW(self.0) }.max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = unsafe { GetWindowTextW(self.0, buf.as_mut_ptr(), buf.len() as i32) };
        from_wide(&buf[..n.max(0) as usize])
    }
    /// No-op when the text is already `s`, so periodic updates don't repaint.
    pub fn set_text(self, s: &str) {
        if self.text() == s {
            return;
        }
        with_wide_str(s, |p| unsafe { SetWindowTextW(self.0, p) });
    }
    pub fn move_to(self, x: i32, y: i32, w: i32, h: i32) {
        unsafe { MoveWindow(self.0, x, y, w.max(0), h.max(0), 1) };
    }
    pub fn show(self, visible: bool) {
        unsafe { ShowWindow(self.0, if visible { SW_SHOW } else { SW_HIDE }) };
    }
    pub fn invalidate(self) {
        unsafe { InvalidateRect(self.0, null(), 1) };
    }
    /// Repaint the window and all its controls.
    pub fn redraw_all(self) {
        unsafe {
            RedrawWindow(self.0, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN)
        };
    }
    pub fn enable(self, on: bool) {
        unsafe { EnableWindow(self.0, on as _) };
    }
    pub fn destroy(self) {
        unsafe { DestroyWindow(self.0) };
    }
    pub fn focus(self) {
        unsafe {
            let cmd = if IsIconic(self.0) != 0 { SW_RESTORE } else { SW_SHOW };
            ShowWindow(self.0, cmd);
            SetForegroundWindow(self.0);
        }
    }
    pub fn is_alive(self) -> bool {
        unsafe { IsWindow(self.0) != 0 }
    }
    pub fn set_font(self, font: &Font) {
        self.send(WM_SETFONT, font.0 as WPARAM, 1);
    }
    fn set_icons(self, dpi: i32) {
        self.send(WM_SETICON, ICON_BIG as WPARAM, app_icon(dpi, SM_CXICON) as LPARAM);
        self.send(WM_SETICON, ICON_SMALL as WPARAM, app_icon(dpi, SM_CXSMICON) as LPARAM);
    }
    pub fn set_timer(self, id: u32, ms: u32) {
        unsafe { SetTimer(self.0, id as usize, ms, None) };
    }
    pub fn kill_timer(self, id: u32) {
        unsafe { KillTimer(self.0, id as usize) };
    }
    pub fn register_hotkey(self, id: i32, mods: u32, vk: u32) -> WinResult<()> {
        match unsafe { RegisterHotKey(self.0, id, mods | MOD_NOREPEAT, vk) } {
            0 => Err(WinError::last()),
            _ => Ok(()),
        }
    }
    pub fn unregister_hotkey(self, id: i32) {
        unsafe { UnregisterHotKey(self.0, id) };
    }
    pub fn client_size(self) -> (i32, i32) {
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetClientRect(self.0, &mut rc) };
        (rc.right - rc.left, rc.bottom - rc.top)
    }
    fn window_height(self) -> i32 {
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(self.0, &mut rc) };
        rc.bottom - rc.top
    }
    /// Theme a top-level window and its native controls. Lists have more to set:
    /// see ListView::apply_theme.
    pub fn apply_theme(self, dark: bool) {
        theme::apply_window(self.0, dark);
        self.set_class_bg(theme::palette(dark).bg);
        let mut child = unsafe { GetWindow(self.0, GW_CHILD) };
        while !child.is_null() {
            match get_class(child).as_str() {
                "Button" => theme::set_explorer_theme(child, dark),
                "Edit" => theme::set_theme(child, dark, "Explorer", "DarkMode_CFD"),
                "ComboBox" => {
                    theme::set_theme(child, dark, "CFD", "DarkMode_CFD");
                    // The drop-down is a separate window with its own scrollbar.
                    let mut info: COMBOBOXINFO = unsafe { std::mem::zeroed() };
                    info.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
                    if unsafe { GetComboBoxInfo(child, &mut info) } != 0 {
                        theme::set_explorer_theme(info.hwndList, dark);
                    }
                }
                _ => {}
            }
            child = unsafe { GetWindow(child, GW_HWNDNEXT) };
        }
        self.redraw_all();
    }
    /// Strip visual styles so only our own painting shows.
    fn disable_theme(self) {
        with_wide_str("", |p| unsafe { SetWindowTheme(self.0, p, p) });
    }
    /// Point the window class background brush at `color`. This is what the
    /// system (and the DWM capture-exclusion surface used by Hide Self) fills
    /// with when it erases outside our WM_ERASEBKGND — without it the default
    /// COLOR_WINDOW (white) shows through as a patch.
    fn set_class_bg(self, color: u32) {
        unsafe { SetClassLongPtrW(self.0, GCLP_HBRBACKGROUND, brush_for(color) as isize) };
    }
}

/// Width in pixels of `s` rendered with `font` (DPI-scaled, via the screen DC).
pub fn text_width(font: &Font, s: &str) -> i32 {
    let w = wide(s);
    let n = (w.len() as i32 - 1).max(0); // drop the NUL terminator
    unsafe {
        let hdc = GetDC(null_mut());
        let old = SelectObject(hdc, font.0 as _);
        let mut sz = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(hdc, w.as_ptr(), n, &mut sz);
        SelectObject(hdc, old);
        ReleaseDC(null_mut(), hdc);
        sz.cx
    }
}

// --- font ---

pub struct Font(pub HFONT);

impl Font {
    pub fn new(dpi: i32, face: &str, pt: i32) -> Font {
        let w = wide(face);
        let h = unsafe {
            CreateFontW(
                -(pt * dpi / 72),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                0,
                0,
                w.as_ptr(),
            )
        };
        Font(h)
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0 as _) };
        }
    }
}

// --- image list ---

pub struct ImageList(HIMAGELIST);

impl ImageList {
    pub fn new(dpi: i32) -> ImageList {
        let cy = 16 * dpi / 96;
        ImageList(unsafe { ImageList_Create(cy, cy, ILC_COLOR32 | ILC_MASK, 16, 16) })
    }
    /// Extract the small shell icon of a process image; -1 on failure.
    pub fn icon_index_for_pid(&self, pid: u32) -> i32 {
        let Ok(h) =
            OwnedHandle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
        else {
            return -1;
        };
        let mut path = [0u16; 260];
        let mut len = path.len() as u32;
        if unsafe { QueryFullProcessImageNameW(h.get(), 0, path.as_mut_ptr(), &mut len) } == 0 {
            return -1;
        }
        let mut sfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let r = unsafe {
            SHGetFileInfoW(
                path.as_ptr(),
                0,
                &mut sfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_SMALLICON,
            )
        };
        if r == 0 || sfi.hIcon.is_null() {
            return -1;
        }
        let idx = unsafe { ImageList_ReplaceIcon(self.0, -1, sfi.hIcon) };
        unsafe { DestroyIcon(sfi.hIcon) };
        idx
    }
}

// --- controls ---

fn create(parent: Wnd, class: &str, text: &str, style: u32, id: u16) -> Wnd {
    create_ex(parent, 0, class, text, style, id)
}

fn create_ex(parent: Wnd, ex_style: u32, class: &str, text: &str, style: u32, id: u16) -> Wnd {
    let h = with_wide_str(class, |c| {
        with_wide_str(text, |t| unsafe {
            CreateWindowExW(
                ex_style,
                c,
                t,
                style,
                0,
                0,
                0,
                0,
                parent.0,
                id as usize as _,
                module(),
                null(),
            )
        })
    });
    Wnd(h)
}

macro_rules! control {
    ($name:ident) => {
        #[derive(Clone, Copy)]
        #[repr(transparent)]
        pub struct $name(pub Wnd);
        impl $name {
            #[inline]
            pub fn wnd(self) -> Wnd {
                self.0
            }
        }
    };
}

control!(Button);
control!(Edit);
control!(CheckBox);
control!(ComboBox);
control!(StatusStrip);
control!(Label);
control!(Swatch);
control!(HotkeyBox);
control!(ListView);

impl Button {
    pub fn create(parent: Wnd, id: u16, text: &str) -> Button {
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32;
        Button(create(parent, "Button", text, style, id))
    }
    /// The button Enter presses; one per window.
    pub fn create_default(parent: Wnd, id: u16, text: &str) -> Button {
        unsafe { SetWindowLongPtrW(parent.0, EXTRA_DEFAULT, id as isize) };
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32;
        Button(create(parent, "Button", text, style, id))
    }
    /// Width for the current label.
    pub fn width(self, font: &Font, dpi: i32) -> i32 {
        (text_width(font, &self.0.text()) + BUTTON_PAD * dpi / 96).max(BUTTON_MIN_W * dpi / 96)
    }
}

impl Edit {
    pub fn create(parent: Wnd, id: u16) -> Edit {
        // With visual styles WS_EX_CLIENTEDGE is the themed 1px edit border.
        Edit(create_ex(
            parent,
            WS_EX_CLIENTEDGE,
            "Edit",
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            id,
        ))
    }
    pub fn text(self) -> String {
        self.0.text()
    }
    pub fn set_text(self, s: &str) {
        self.0.set_text(s);
    }
    /// Horizontal padding and a placeholder cue banner (shown until typed into).
    pub fn configure(self, dpi: i32, cue: &str) {
        let m = (6 * dpi / 96) as u32;
        let margins = (m | (m << 16)) as LPARAM;
        self.0
            .send(EM_SETMARGINS, EC_LEFTMARGIN | EC_RIGHTMARGIN, margins);
        with_wide_str(cue, |p| self.0.send(EM_SETCUEBANNER, 1, p as LPARAM));
    }
}

impl CheckBox {
    pub fn create(parent: Wnd, id: u16, text: &str) -> CheckBox {
        let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32;
        let c = CheckBox(create(parent, "Button", text, style, id));
        set_ud(c.0 .0, TAG_CHECKBOX);
        c
    }
    pub fn is_checked(self) -> bool {
        self.0.send(BM_GETCHECK, 0, 0) == BST_CHECKED as LRESULT
    }
    pub fn set_checked(self, on: bool) {
        self.0.send(BM_SETCHECK, on as WPARAM, 0);
    }
    /// Width of the box, its label and the focus rectangle.
    pub fn width(self, font: &Font, dpi: i32) -> i32 {
        text_width(font, &self.0.text()) + 24 * dpi / 96
    }
}

impl ComboBox {
    pub fn create(parent: Wnd, id: u16) -> ComboBox {
        ComboBox(create(
            parent,
            "ComboBox",
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
            id,
        ))
    }
    pub fn add_item(self, s: &str) {
        with_wide_str(s, |p| self.0.send(CB_ADDSTRING, 0, p as LPARAM));
    }
    pub fn selected(self) -> usize {
        let i = self.0.send(CB_GETCURSEL, 0, 0);
        if i < 0 { 0 } else { i as usize }
    }
    pub fn select(self, i: usize) {
        self.0.send(CB_SETCURSEL, i, 0);
    }
    /// Set the height of the closed box, which otherwise follows from the font.
    /// Moving the window only sizes the drop-down.
    pub fn set_height(self, h: i32) {
        const FIELD: WPARAM = usize::MAX; // -1: the field, not the list items
        let mut item = self.0.send(CB_GETITEMHEIGHT, FIELD, 0) as i32;
        // The second pass corrects for a frame that differs from the reported one.
        for _ in 0..2 {
            item += h - self.0.window_height();
            self.0.send(CB_SETITEMHEIGHT, FIELD, item as LPARAM);
        }
    }
}

/// One line of text, vertically centered.
impl Label {
    pub fn create(parent: Wnd, text: &str) -> Label {
        let style = WS_CHILD | WS_VISIBLE | SS_CENTERIMAGE | SS_ENDELLIPSIS | SS_NOPREFIX;
        Label(create(parent, "Static", text, style, 0))
    }
    pub fn set_text(self, s: &str) {
        self.0.set_text(s);
    }
}

/// A color preview showing sample text the way a list row would.
impl Swatch {
    pub fn create(parent: Wnd) -> Swatch {
        Swatch(create(parent, "Static", "Sample", WS_CHILD | WS_VISIBLE | SS_OWNERDRAW as u32, 0))
    }
    pub fn set_color(self, color: u32) {
        set_ud(self.0 .0, TAG_SWATCH | (color as isize) << SWATCH_SHIFT);
        self.0.invalidate();
    }
}

/// A button that records the next key combination and reports it to its parent
/// as Event::Shortcut. Esc or losing the focus cancels.
impl HotkeyBox {
    pub fn create(parent: Wnd, id: u16) -> HotkeyBox {
        let b = HotkeyBox(Button::create(parent, id, "").wnd());
        unsafe { SetWindowSubclass(b.0 .0, Some(hotkey_subclass), SUBCLASS_ID, 0) };
        b
    }
    pub fn capture(self) {
        set_ud(self.0 .0, TAG_CAPTURING);
        self.0.set_text("Press shortcut...");
        unsafe { SetFocus(self.0 .0) };
    }
}

extern "system" fn hotkey_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _refdata: usize,
) -> LRESULT {
    // Posted, not sent: the focus can change while the parent handles an event.
    let finish = |vk: usize, mods: u32| {
        set_ud(hwnd, 0);
        unsafe { PostMessageW(GetAncestor(hwnd, GA_ROOT), WM_SHORTCUT, vk, mods as LPARAM) };
    };
    if ud(hwnd) & TAG_CAPTURING != 0 {
        match msg {
            WM_GETDLGCODE => return DLGC_WANTALLKEYS as LRESULT,
            // Print Screen only ever sends the key-up.
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP
                if msg != WM_KEYUP || wp == VK_SNAPSHOT as usize =>
            {
                let vk = wp as u16;
                if !matches!(vk, VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN) {
                    let down = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
                    let mut mods = 0;
                    for (key, flag) in [
                        (VK_CONTROL, MOD_CONTROL),
                        (VK_SHIFT, MOD_SHIFT),
                        (VK_MENU, MOD_ALT),
                        (VK_LWIN, MOD_WIN),
                        (VK_RWIN, MOD_WIN),
                    ] {
                        if down(key) {
                            mods |= flag;
                        }
                    }
                    let cancel = vk == VK_ESCAPE && mods == 0;
                    finish(if cancel { 0 } else { wp }, mods);
                }
                return 0;
            }
            WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR => return 0,
            WM_KILLFOCUS => finish(0, 0),
            _ => {}
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

impl StatusStrip {
    pub fn create(parent: Wnd, id: u16) -> StatusStrip {
        StatusStrip(create(
            parent,
            "Static",
            "",
            WS_CHILD | WS_VISIBLE | SS_OWNERDRAW as u32,
            id,
        ))
    }
    pub fn set_text(self, s: &str) {
        if self.0.text() != s {
            self.0.set_text(s);
            self.0.invalidate();
        }
    }
}

// --- list view ---

#[derive(Clone, Copy)]
pub enum SortOrder {
    Ascending,
    Descending,
}

/// Per-list state the header subclass reads to owner-draw the header.
struct HeaderState {
    sort_col: i32,
    ascending: bool,
    theme: Theme,
}

impl ListView {
    pub fn create(parent: Wnd, id: u16) -> ListView {
        let lv = ListView(create(
            parent,
            "SysListView32",
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | 0x0001, /* LVS_REPORT */
            id,
        ));
        lv.0.send(
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM,
        );
        // Leak a HeaderState for process life (one list per window, lives as
        // long as the window) and subclass the list to owner-draw its header.
        let hs = Box::into_raw(Box::new(HeaderState {
            sort_col: -1,
            ascending: true,
            theme: make_theme(false), // placeholder; set by apply_theme()
        }));
        unsafe {
            SetWindowSubclass(lv.0 .0, Some(list_subclass), SUBCLASS_ID, hs as usize);
        }
        lv
    }

    fn header(self) -> HWND {
        self.0.send(LVM_GETHEADER, 0, 0) as HWND
    }
    fn hs(self) -> *mut HeaderState {
        let mut refdata: usize = 0;
        unsafe { GetWindowSubclass(self.0 .0, Some(list_subclass), SUBCLASS_ID, &mut refdata) };
        refdata as *mut HeaderState
    }

    /// The list owns its current image list; free the one it replaces.
    pub fn set_image_list(self, il: &ImageList) {
        let old = self
            .0
            .send(LVM_SETIMAGELIST, LVSIL_SMALL as WPARAM, il.0 as LPARAM);
        if old != 0 {
            unsafe { ImageList_Destroy(old as HIMAGELIST) };
        }
    }
    pub fn set_redraw(self, on: bool) {
        self.0.send(WM_SETREDRAW, on as WPARAM, 0);
    }
    pub fn clear(self) {
        self.0.send(LVM_DELETEALLITEMS, 0, 0);
    }
    pub fn insert_column(self, idx: i32, text: &str, width: i32) {
        with_wide_str(text, |p| {
            let mut col: LVCOLUMNW = unsafe { std::mem::zeroed() };
            col.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM;
            col.cx = width;
            col.pszText = p as *mut u16;
            col.iSubItem = idx;
            self.0
                .send(LVM_INSERTCOLUMNW, idx as WPARAM, &col as *const LVCOLUMNW as LPARAM);
        });
    }
    /// No-op when unchanged: setting a width always repaints the list.
    pub fn set_column_width(self, col: i32, width: i32) {
        let width = width.max(0) as LPARAM;
        if self.0.send(LVM_GETCOLUMNWIDTH, col as WPARAM, 0) != width {
            self.0.send(LVM_SETCOLUMNWIDTH, col as WPARAM, width);
        }
    }
    /// Client width of the list itself; excludes the vertical scrollbar when
    /// one is shown (GetClientRect semantics).
    pub fn client_width(self) -> i32 {
        self.0.client_size().0
    }
    pub fn insert_row(self, row: i32, text: &str) {
        with_wide_str(text, |p| {
            let mut it: LVITEMW = unsafe { std::mem::zeroed() };
            it.mask = LVIF_TEXT;
            it.iItem = row;
            it.pszText = p as *mut u16;
            self.0.send(LVM_INSERTITEMW, 0, &it as *const LVITEMW as LPARAM);
        });
    }
    pub fn delete_row(self, row: i32) {
        self.0.send(LVM_DELETEITEM, row as WPARAM, 0);
    }
    /// Set a row's icon; a negative index means none.
    pub fn set_icon(self, row: i32, image: i32) {
        let mut it: LVITEMW = unsafe { std::mem::zeroed() };
        it.mask = LVIF_IMAGE;
        it.iItem = row;
        it.iImage = if image < 0 { I_IMAGENONE } else { image };
        self.0.send(LVM_SETITEMW, 0, &it as *const LVITEMW as LPARAM);
    }
    pub fn set_cell(self, row: i32, col: i32, text: &str) {
        with_wide_str(text, |p| {
            let mut it: LVITEMW = unsafe { std::mem::zeroed() };
            it.mask = LVIF_TEXT;
            it.iItem = row;
            it.iSubItem = col;
            it.pszText = p as *mut u16;
            self.0.send(LVM_SETITEMW, 0, &it as *const LVITEMW as LPARAM);
        });
    }
    /// Repaint a whole row: the list itself only repaints a changed cell, and
    /// may leave out the strip before the icon.
    pub fn redraw_row(self, row: usize) {
        let mut rc = self.item_rect(row, LVIR_BOUNDS);
        rc.left = 0;
        rc.right = rc.right.max(self.client_width());
        unsafe { InvalidateRect(self.0 .0, &rc, 0) };
    }
    fn item_rect(self, row: usize, part: u32) -> RECT {
        let mut rc = RECT { left: part as i32, top: 0, right: 0, bottom: 0 };
        self.0.send(LVM_GETITEMRECT, row, &mut rc as *mut RECT as LPARAM);
        rc
    }
    fn cell_rect(self, row: usize, col: i32) -> RECT {
        if col == 0 {
            return self.item_rect(row, LVIR_LABEL); // "bounds" would be the whole row
        }
        let mut rc = RECT { left: LVIR_BOUNDS as i32, top: col, right: 0, bottom: 0 };
        self.0.send(LVM_GETSUBITEMRECT, row, &mut rc as *mut RECT as LPARAM);
        rc
    }
    pub fn selected_indices(self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i: isize = -1;
        loop {
            i = self.0.send(LVM_GETNEXTITEM, i as WPARAM, LVNI_SELECTED as LPARAM);
            if i == -1 {
                break;
            }
            out.push(i as usize);
        }
        out
    }
    pub fn focused_index(self) -> Option<usize> {
        let i = self.0.send(LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as LPARAM);
        (i != -1).then_some(i as usize)
    }
    pub fn set_selection(self, row: usize, selected: bool, focused: bool) {
        let mut it: LVITEMW = unsafe { std::mem::zeroed() };
        it.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
        it.state = if selected { LVIS_SELECTED } else { 0 } | if focused { LVIS_FOCUSED } else { 0 };
        self.0
            .send(LVM_SETITEMSTATE, row, &it as *const LVITEMW as LPARAM);
    }

    /// Select only `row`.
    pub fn select_only(self, row: usize) {
        self.set_selection(usize::MAX, false, false); // -1: every row
        self.set_selection(row, true, true);
    }
    /// Scroll `row` into view and return the screen position just below its
    /// label, where a menu opened from the keyboard goes.
    pub fn menu_point(self, row: usize) -> (i32, i32) {
        self.0.send(LVM_ENSUREVISIBLE, row, 0);
        let rc = self.item_rect(row, LVIR_LABEL);
        let mut pt = POINT { x: rc.left, y: rc.bottom };
        unsafe { ClientToScreen(self.0 .0, &mut pt) };
        (pt.x, pt.y)
    }

    /// The list gets the Explorer style for its scrollbar only. That style also
    /// draws faint column guidelines down the client, so rows are fully
    /// owner-drawn and the area below them is repainted (see list_customdraw).
    /// The header is owner-drawn too and carries no style.
    pub fn apply_theme(self, theme: Theme) {
        self.0.send(LVM_SETBKCOLOR, 0, theme.ctrl_bg as LPARAM);
        theme::set_explorer_theme(self.0 .0, theme.dark);
        let hdr = self.header();
        if !hdr.is_null() {
            Wnd(hdr).disable_theme();
        }
        let hs = self.hs();
        if !hs.is_null() {
            unsafe { (*hs).theme = theme };
            if !hdr.is_null() {
                unsafe { SetWindowSubclass(hdr, Some(header_subclass), SUBCLASS_ID, hs as usize) };
            }
        }
        self.0.invalidate();
        if !hdr.is_null() {
            unsafe { InvalidateRect(hdr, null(), 1) };
        }
    }

    pub fn set_sort_indicator(self, col: i32, order: SortOrder) {
        let hs = self.hs();
        if !hs.is_null() {
            unsafe {
                (*hs).sort_col = col;
                (*hs).ascending = matches!(order, SortOrder::Ascending);
            }
        }
        let hdr = self.header();
        if !hdr.is_null() {
            unsafe { InvalidateRect(hdr, null(), 1) };
        }
    }
}

// --- tray icon ---

/// Broadcast by Explorer when it (re)creates the taskbar, losing all icons.
fn taskbar_created() -> u32 {
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    *MSG_ID.get_or_init(|| {
        with_wide_str("TaskbarCreated", |p| unsafe { RegisterWindowMessageW(p) })
    })
}

pub struct TrayIcon {
    owner: HWND,
    tip: &'static str,
}

impl TrayIcon {
    pub fn new(owner: Wnd, tip: &'static str) -> TrayIcon {
        // Without this an elevated winaffin never gets Explorer's broadcast.
        unsafe {
            ChangeWindowMessageFilterEx(owner.0, taskbar_created(), MSGFLT_ALLOW, null_mut())
        };
        let tray = TrayIcon { owner: owner.0, tip };
        tray.add();
        tray
    }
    pub fn add(&self) {
        let mut nid = tray_data(self.owner);
        let w = wide(self.tip);
        let n = w.len().min(nid.szTip.len());
        nid.szTip[..n].copy_from_slice(&w[..n]);
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let nid = tray_data(self.owner);
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }
}

fn tray_data(owner: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = owner;
    nid.uID = TRAY_UID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = app_icon(dpi_for(Wnd(owner)), SM_CXSMICON);
    nid
}

/// Show a context menu at a screen position, by default the cursor. The choice
/// arrives as Event::Command, like a button click.
pub fn show_popup(owner: Wnd, items: &[(&str, u16)], at: Option<(i32, i32)>) {
    unsafe {
        let menu = CreatePopupMenu();
        for (label, id) in items {
            with_wide_str(label, |p| AppendMenuW(menu, MF_STRING, *id as usize, p));
        }
        let mut pt = POINT { x: 0, y: 0 };
        match at {
            Some((x, y)) => pt = POINT { x, y },
            None => _ = GetCursorPos(&mut pt),
        }
        SetForegroundWindow(owner.0);
        TrackPopupMenuEx(menu, TPM_LEFTALIGN | TPM_RIGHTBUTTON, pt.x, pt.y, owner.0, null());
        DestroyMenu(menu);
    }
}

// --- painting helpers ---

pub fn fill(hdc: HDC, rc: &RECT, color: u32) {
    unsafe { FillRect(hdc, rc, brush_for(color)) };
}

pub fn frame(hdc: HDC, rc: &RECT, color: u32) {
    unsafe { FrameRect(hdc, rc, brush_for(color)) };
}

pub fn draw_text(hdc: HDC, text: &str, rc: &RECT, color: u32, flags: u32, font: HFONT) {
    unsafe {
        let old = if font.is_null() {
            null_mut()
        } else {
            SelectObject(hdc, font as _)
        };
        SetBkMode(hdc, 1); // TRANSPARENT
        SetTextColor(hdc, color as COLORREF);
        let w = wide(text);
        let mut r = *rc;
        DrawTextW(hdc, w.as_ptr(), -1, &mut r, flags);
        if !old.is_null() {
            SelectObject(hdc, old);
        }
    }
}

fn text_size(hdc: HDC, text: &str, font: HFONT) -> (i32, i32) {
    let w = wide(text);
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe {
        let old = SelectObject(hdc, font as _);
        DrawTextW(hdc, w.as_ptr(), -1, &mut rc, DT_CALCRECT | DT_SINGLELINE);
        SelectObject(hdc, old);
    }
    (rc.right, rc.bottom)
}

fn control_font(hwnd: HWND) -> HFONT {
    unsafe { SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT }
}

fn fill_triangle(hdc: HDC, pts: &[POINT], color: u32) {
    unsafe {
        let br = CreateSolidBrush(color as COLORREF);
        let old_br = SelectObject(hdc, br as _);
        let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
        Polygon(hdc, pts.as_ptr(), pts.len() as i32);
        SelectObject(hdc, old_br);
        SelectObject(hdc, old_pen);
        DeleteObject(br as _);
    }
}

/// Sample text on the swatch's color, the way a list row shows it.
fn draw_swatch(dis: &DRAWITEMSTRUCT, theme: Theme, color: u32) {
    fill(dis.hDC, &dis.rcItem, color);
    frame(dis.hDC, &dis.rcItem, theme.btn_border);
    draw_text(
        dis.hDC,
        &Wnd(dis.hwndItem).text(),
        &dis.rcItem,
        theme::readable_text(color, theme.text),
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        control_font(dis.hwndItem),
    );
}

/// A checkbox in dark mode: the native themed box, and the label in our text
/// color, which the native painting ignores (it stays black).
fn draw_dark_checkbox(cd: &NMCUSTOMDRAW, theme: Theme) {
    let (hdc, rc, hwnd) = (cd.hdc, cd.rc, cd.hdr.hwndFrom);
    let wnd = Wnd(hwnd);
    let dpi = dpi_for(wnd);
    let bst = wnd.send(BM_GETSTATE, 0, 0) as u32;
    let enabled = unsafe { IsWindowEnabled(hwnd) } != 0;
    // Each group of states is ordered normal, hot, pressed, disabled.
    let state = if bst & BST_CHECKED != 0 { CBS_CHECKEDNORMAL } else { CBS_UNCHECKEDNORMAL }
        + match () {
            _ if !enabled => 3,
            _ if bst & BST_PUSHED != 0 => 2,
            _ if bst & BST_HOT != 0 => 1,
            _ => 0,
        };
    fill(hdc, &rc, theme.bg);

    let mut size = SIZE { cx: 13 * dpi / 96, cy: 13 * dpi / 96 };
    unsafe {
        let style = with_wide_str("Button", |p| OpenThemeDataForDpi(hwnd, p, dpi as u32));
        GetThemePartSize(style, hdc, BP_CHECKBOX, state, null(), TS_DRAW, &mut size);
        let top = rc.top + (rc.bottom - rc.top - size.cy) / 2;
        let glyph =
            RECT { left: rc.left, top, right: rc.left + size.cx, bottom: top + size.cy };
        DrawThemeBackground(style, hdc, BP_CHECKBOX, state, &glyph, null());
        CloseThemeData(style);
    }

    let text = wnd.text();
    let font = control_font(hwnd);
    let color = if enabled { theme.text } else { theme.btn_border };
    let mut label = rc;
    label.left += size.cx + 4 * dpi / 96;
    draw_text(hdc, &text, &label, color, DT_LEFT | DT_VCENTER | DT_SINGLELINE, font);

    let cues_hidden = wnd.send(WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS != 0;
    if bst & BST_FOCUS != 0 && !cues_hidden {
        let (w, h) = text_size(hdc, &text, font);
        let top = rc.top + (rc.bottom - rc.top - h) / 2;
        let focus = RECT { left: label.left - 1, top, right: label.left + w + 1, bottom: top + h };
        unsafe { DrawFocusRect(hdc, &focus) };
    }
}

fn draw_status(dis: &DRAWITEMSTRUCT, theme: Theme) {
    fill(dis.hDC, &dis.rcItem, theme.bg);
    let sep = RECT {
        left: dis.rcItem.left,
        top: dis.rcItem.top,
        right: dis.rcItem.right,
        bottom: dis.rcItem.top + 1,
    };
    fill(dis.hDC, &sep, theme.border);
    let mut text_rc = dis.rcItem;
    text_rc.left += 8;
    text_rc.top += 1;
    let text = Wnd(dis.hwndItem).text();
    draw_text(
        dis.hDC,
        &text,
        &text_rc,
        theme.text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        control_font(dis.hwndItem),
    );
}

fn draw_owner_item(dis: &DRAWITEMSTRUCT, theme: Theme) {
    let tag = ud(dis.hwndItem);
    if tag & TAG_SWATCH != 0 {
        draw_swatch(dis, theme, (tag >> SWATCH_SHIFT) as u32 & 0xFF_FFFF);
    } else {
        draw_status(dis, theme);
    }
}

// --- list item + header custom draw ---

fn list_customdraw(lp: LPARAM, h: &impl Handler) -> LRESULT {
    let cd = unsafe { &*(lp as *const NMLVCUSTOMDRAW) }.nmcd;
    let list = ListView(Wnd(cd.hdr.hwndFrom));
    match cd.dwDrawStage {
        CDDS_PREPAINT => (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
        CDDS_ITEMPREPAINT => {
            draw_list_row(list, &cd, h);
            CDRF_SKIPDEFAULT as LRESULT
        }
        CDDS_POSTPAINT => {
            // Cover the guidelines below the last row.
            let (right, bottom) = list.0.client_size();
            let top = match list.0.send(LVM_GETITEMCOUNT, 0, 0) {
                0 => Wnd(list.header()).client_size().1,
                n => list.item_rect(n as usize - 1, LVIR_BOUNDS).bottom,
            };
            if top < bottom {
                fill(cd.hdc, &RECT { left: 0, top, right, bottom }, h.theme().ctrl_bg);
            }
            CDRF_DODEFAULT as LRESULT
        }
        _ => CDRF_DODEFAULT as LRESULT,
    }
}

fn draw_list_row(list: ListView, cd: &NMCUSTOMDRAW, h: &impl Handler) {
    let (hdc, row) = (cd.hdc, cd.dwItemSpec);
    // Not CDIS_SELECTED: the selection stays visible while a button has the focus.
    let (bg, fg) = if list.0.send(LVM_GETITEMSTATE, row, LVIS_SELECTED as LPARAM) != 0 {
        let theme = h.theme();
        (theme.sel_bg, theme.sel_text)
    } else {
        h.row_colors(row)
    };
    let mut rc = list.item_rect(row, LVIR_BOUNDS);
    rc.right = rc.right.max(list.client_width());
    fill(hdc, &rc, bg);

    let mut it: LVITEMW = unsafe { std::mem::zeroed() };
    it.mask = LVIF_IMAGE;
    it.iItem = row as i32;
    list.0.send(LVM_GETITEMW, 0, &mut it as *mut LVITEMW as LPARAM);
    let images = list.0.send(LVM_GETIMAGELIST, LVSIL_SMALL as WPARAM, 0) as HIMAGELIST;
    let (mut cx, mut cy) = (0, 0);
    if it.iImage >= 0 && unsafe { ImageList_GetIconSize(images, &mut cx, &mut cy) } != 0 {
        let x = list.item_rect(row, LVIR_ICON).left;
        let y = rc.top + (rc.bottom - rc.top - cy) / 2;
        unsafe { ImageList_Draw(images, it.iImage, hdc, x, y, ILD_TRANSPARENT) };
    }

    let pad = 6 * dpi_for(list.0) / 96;
    let mut buf = [0u16; 512];
    unsafe {
        SetBkMode(hdc, 1); // TRANSPARENT
        SetTextColor(hdc, fg as COLORREF);
    }
    for col in 0..Wnd(list.header()).send(HDM_GETITEMCOUNT, 0, 0) as i32 {
        it.iSubItem = col;
        it.pszText = buf.as_mut_ptr();
        it.cchTextMax = buf.len() as i32;
        let n = list.0.send(LVM_GETITEMTEXTW, row, &mut it as *mut LVITEMW as LPARAM);
        let mut cell = list.cell_rect(row, col);
        cell.left += if col == 0 { pad / 3 } else { pad };
        cell.right -= pad;
        let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
        unsafe { DrawTextW(hdc, buf.as_ptr(), n as i32, &mut cell, flags) };
    }
    if cd.uItemState & CDIS_FOCUS != 0 {
        rc.left = list.item_rect(row, LVIR_LABEL).left;
        unsafe { DrawFocusRect(hdc, &rc) };
    }
}

fn header_item_text(header: HWND, col: i32) -> String {
    let mut buf = [0u16; 128];
    let mut it: HDITEMW = unsafe { std::mem::zeroed() };
    it.mask = HDI_TEXT;
    it.pszText = buf.as_mut_ptr();
    it.cchTextMax = buf.len() as i32;
    unsafe { SendMessageW(header, HDM_GETITEMW, col as WPARAM, &mut it as *mut HDITEMW as LPARAM) };
    from_wide(&buf)
}

/// Header background with its bottom border, for a column or the empty tail.
fn fill_header(hdc: HDC, rc: &RECT, theme: Theme) {
    fill(hdc, rc, theme.btn_face);
    fill(hdc, &RECT { top: rc.bottom - 1, ..*rc }, theme.border);
}

/// The header right of its last column, which the control itself would paint
/// in a system color.
fn draw_header_tail(hdc: HDC, header: HWND, theme: Theme) {
    let wnd = Wnd(header);
    let (right, bottom) = wnd.client_size();
    let mut last = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let count = wnd.send(HDM_GETITEMCOUNT, 0, 0);
    if count > 0 {
        wnd.send(HDM_GETITEMRECT, count as WPARAM - 1, &mut last as *mut RECT as LPARAM);
    }
    if last.right < right {
        fill_header(hdc, &RECT { left: last.right, top: 0, right, bottom }, theme);
    }
}

fn draw_header_item(hdc: HDC, rc: RECT, col: i32, hs: &HeaderState, header: HWND) {
    let theme = hs.theme;
    fill_header(hdc, &rc, theme);
    let div = RECT {
        left: rc.right - 1,
        top: rc.top,
        right: rc.right,
        bottom: rc.bottom,
    };
    fill(hdc, &div, theme.border);
    let mut text_rc = rc;
    text_rc.left += 6;
    text_rc.right -= 18;
    let text = header_item_text(header, col);
    draw_text(
        hdc,
        &text,
        &text_rc,
        theme.text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        control_font(header),
    );
    if hs.sort_col == col {
        let cx = rc.right - 11;
        let cy = (rc.top + rc.bottom) / 2;
        let pts = if hs.ascending {
            [
                POINT { x: cx, y: cy + 3 },
                POINT { x: cx + 8, y: cy + 3 },
                POINT { x: cx + 4, y: cy - 3 },
            ]
        } else {
            [
                POINT { x: cx, y: cy - 3 },
                POINT { x: cx + 8, y: cy - 3 },
                POINT { x: cx + 4, y: cy + 3 },
            ]
        };
        fill_triangle(hdc, &pts, theme.text);
    }
}

extern "system" fn list_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    refdata: usize,
) -> LRESULT {
    if msg == WM_NOTIFY {
        let nm = unsafe { &*(lp as *const NMHDR) };
        let hdr = unsafe { SendMessageW(hwnd, LVM_GETHEADER, 0, 0) } as HWND;
        if nm.hwndFrom == hdr && nm.code == NM_CUSTOMDRAW && refdata != 0 {
            let cd = unsafe { &mut *(lp as *mut NMCUSTOMDRAW) };
            let hs = unsafe { &*(refdata as *const HeaderState) };
            return match cd.dwDrawStage {
                CDDS_PREPAINT => (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
                CDDS_POSTPAINT => {
                    draw_header_tail(cd.hdc, hdr, hs.theme);
                    CDRF_DODEFAULT as LRESULT
                }
                CDDS_ITEMPREPAINT => {
                    draw_header_item(cd.hdc, cd.rc, cd.dwItemSpec as i32, hs, hdr);
                    CDRF_SKIPDEFAULT as LRESULT
                }
                _ => CDRF_DODEFAULT as LRESULT,
            };
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

/// Erases the header in its own color, so that resizing a column does not flash.
extern "system" fn header_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    refdata: usize,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        let hs = unsafe { &*(refdata as *const HeaderState) };
        let (right, bottom) = Wnd(hwnd).client_size();
        fill_header(wp as HDC, &RECT { left: 0, top: 0, right, bottom }, hs.theme);
        return 1;
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

// --- generic window procedure ---

fn handler_ref<'a, H: Handler>(hwnd: HWND) -> Option<&'a mut H> {
    let p = ud(hwnd) as *mut H;
    unsafe { p.as_mut() }
}

extern "system" fn wnd_proc<H: Handler>(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            // Clicks, text edits and ComboBox choices only; controls also report
            // focus and pre-paint.
            let code = (wp >> 16) as u32 & 0xFFFF;
            if !matches!(code, BN_CLICKED | EN_CHANGE | CBN_SELCHANGE) {
                return 0;
            }
            let id = (wp & 0xFFFF) as u16;
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::Command(id));
            }
            0
        }
        WM_NOTIFY => {
            let nm = unsafe { &*(lp as *const NMHDR) };
            if nm.code == NM_CUSTOMDRAW && ud(nm.hwndFrom) == TAG_CHECKBOX {
                let cd = unsafe { &*(lp as *const NMCUSTOMDRAW) };
                let theme = handler_ref::<H>(hwnd).map(|h| h.theme());
                if let Some(theme) = theme.filter(|t| t.dark && cd.dwDrawStage == CDDS_PREPAINT) {
                    draw_dark_checkbox(cd, theme);
                    return CDRF_SKIPDEFAULT as LRESULT;
                }
                return CDRF_DODEFAULT as LRESULT;
            }
            if get_class(nm.hwndFrom) == "SysListView32" {
                if nm.code == NM_CUSTOMDRAW {
                    if let Some(h) = handler_ref::<H>(hwnd) {
                        return list_customdraw(lp, h);
                    }
                }
                if nm.code == LVN_ITEMCHANGED {
                    let nlv = unsafe { &*(lp as *const NMLISTVIEW) };
                    if nlv.uChanged & LVIF_STATE != 0 && nlv.iItem >= 0 {
                        ListView(Wnd(nm.hwndFrom)).redraw_row(nlv.iItem as usize);
                    }
                }
                if nm.code == NM_RCLICK {
                    let row = unsafe { &*(lp as *const NMITEMACTIVATE) }.iItem;
                    if let (Ok(row), Some(h)) = (usize::try_from(row), handler_ref::<H>(hwnd)) {
                        h.on_event(Event::RowMenu(Some(row)));
                    }
                    return 1; // handled: no WM_CONTEXTMENU for the mouse
                }
                if nm.code == LVN_COLUMNCLICK {
                    let nlv = unsafe { &*(lp as *const NMLISTVIEW) };
                    if let Some(h) = handler_ref::<H>(hwnd) {
                        h.on_event(Event::ColumnClick(nlv.iSubItem));
                    }
                }
            }
            0
        }
        // Shift+F10 or the Menu key: the position is -1.
        WM_CONTEXTMENU if lp as i32 == -1 && get_class(wp as HWND) == "SysListView32" => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::RowMenu(None));
            }
            0
        }
        WM_DRAWITEM => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                let theme = h.theme();
                let dis = unsafe { &*(lp as *const DRAWITEMSTRUCT) };
                draw_owner_item(dis, theme);
            }
            1
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                let theme = h.theme();
                // Buttons and labels sit on the window, and the corners of a rounded
                // button show this brush; fields have their own background.
                let on_window = matches!(msg, WM_CTLCOLORSTATIC | WM_CTLCOLORBTN);
                let bg = if on_window { theme.bg } else { theme.ctrl_bg };
                let hdc = wp as HDC;
                unsafe {
                    SetTextColor(hdc, theme.text as COLORREF);
                    SetBkColor(hdc, bg as COLORREF);
                }
                return brush_for(bg) as LRESULT;
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        // What the dialog manager does for a real dialog: the focus comes back to
        // the same control, and Enter finds the default button.
        WM_ACTIVATE => {
            if wp as u32 & 0xFFFF == WA_INACTIVE {
                let focus = unsafe { GetFocus() };
                if unsafe { IsChild(hwnd, focus) } != 0 {
                    unsafe { SetWindowLongPtrW(hwnd, EXTRA_FOCUS, focus as isize) };
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_SETFOCUS => {
            unsafe {
                let mut ctl = GetWindowLongPtrW(hwnd, EXTRA_FOCUS) as HWND;
                if IsChild(hwnd, ctl) == 0 || IsWindowEnabled(ctl) == 0 {
                    ctl = GetNextDlgTabItem(hwnd, null_mut(), 0);
                }
                SetFocus(ctl);
            }
            0
        }
        DM_GETDEFID => match unsafe { GetWindowLongPtrW(hwnd, EXTRA_DEFAULT) } {
            0 => 0,
            id => id | (DC_HASDEFID as LRESULT) << 16,
        },
        WM_ERASEBKGND => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                let theme = h.theme();
                let hdc = wp as HDC;
                let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                unsafe { GetClientRect(hwnd, &mut rc) };
                fill(hdc, &rc, theme.bg);
                return 1;
            }
            0
        }
        WM_SIZE => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::Resize);
            }
            0
        }
        WM_TIMER => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::Timer(wp as u32));
            }
            0
        }
        WM_HOTKEY => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::Hotkey);
            }
            0
        }
        m if m == WM_TRAY => {
            let ev = (lp & 0xFFFF) as u32;
            if let Some(h) = handler_ref::<H>(hwnd) {
                if ev == 0x0205 {
                    h.on_event(Event::TrayRight);
                } else if ev == 0x0203 || ev == 0x0202 {
                    h.on_event(Event::TrayLeft);
                }
            }
            0
        }
        WM_SHORTCUT => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::Shortcut((wp != 0).then_some((lp as u32, wp as u32))));
            }
            0
        }
        WM_SETTINGCHANGE => {
            if lp != 0 {
                let mut buf = [0u16; 32];
                let p = lp as *const u16;
                for (i, slot) in buf.iter_mut().enumerate() {
                    let c = unsafe { *p.add(i) };
                    *slot = c;
                    if c == 0 {
                        break;
                    }
                }
                if from_wide(&buf).eq_ignore_ascii_case("ImmersiveColorSet") {
                    if let Some(h) = handler_ref::<H>(hwnd) {
                        h.on_event(Event::ThemeChanged);
                    }
                }
            }
            0
        }
        WM_DPICHANGED => {
            let dpi = (wp & 0xFFFF) as i32;
            Wnd(hwnd).set_icons(dpi);
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::DpiChanged(dpi));
            }
            let rc = unsafe { &*(lp as *const RECT) };
            Wnd(hwnd).move_to(rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top);
            0
        }
        m if m == taskbar_created() => {
            if let Some(h) = handler_ref::<H>(hwnd) {
                h.on_event(Event::TaskbarCreated);
            }
            0
        }
        WM_DESTROY => {
            let quit = handler_ref::<H>(hwnd).map(|h| {
                h.on_event(Event::Destroy);
                h.quits_app_on_close()
            });
            if quit == Some(true) {
                unsafe { PostQuitMessage(0) };
            }
            0
        }
        WM_NCDESTROY => {
            let p = ud(hwnd) as *mut H;
            if !p.is_null() {
                drop(unsafe { Box::from_raw(p) });
                set_ud(hwnd, 0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

// --- window creation / message loop ---

pub struct WindowCfg<'a> {
    pub class_name: &'a str,
    pub title: &'a str,
    pub width: i32,
    pub height: i32,
    pub owner: Option<Wnd>,
}

fn register_class<H: Handler>(name: &str) {
    let cls = wide(name);
    let dpi = unsafe { GetDpiForSystem() } as i32;
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(wnd_proc::<H>),
        cbClsExtra: 0,
        cbWndExtra: EXTRA_BYTES,
        hInstance: module(),
        hIcon: app_icon(dpi, SM_CXICON),
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: app_icon(dpi, SM_CXSMICON),
    };
    unsafe { RegisterClassExW(&wc) };
}

/// Register the class, create the window, build the handler (which creates its
/// children), and store it. The returned window participates in `pump`.
pub fn spawn<H: Handler>(cfg: WindowCfg, build: impl FnOnce(Wnd) -> H) -> Wnd {
    register_class::<H>(cfg.class_name);
    let cls = wide(cfg.class_name);
    let title = wide(cfg.title);
    // Created hidden on purpose: build() applies the theme (which sets the class
    // background brush via SetClassLongPtrW) and stores the handler before the
    // first paint, so the initial frame is never shown with the default white
    // COLOR_WINDOW brush. ShowWindow below reveals it already themed.
    let (style, parent) = match cfg.owner {
        Some(o) => (WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN, o.0),
        None => (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, null_mut()),
    };
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            cfg.width,
            cfg.height,
            parent,
            null_mut(),
            module(),
            null(),
        )
    };
    // The monitor, and so the DPI, is only known once the window exists.
    let dpi = dpi_for(Wnd(hwnd));
    Wnd(hwnd).set_icons(dpi);
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            cfg.width * dpi / 96,
            cfg.height * dpi / 96,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    let boxed = Box::into_raw(Box::new(build(Wnd(hwnd)))) as isize;
    set_ud(hwnd, boxed);
    unsafe {
        // Focus rectangles appear once the keyboard is used, as in a dialog.
        SendMessageW(hwnd, WM_CHANGEUISTATE, UIS_INITIALIZE as WPARAM, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
    }
    Wnd(hwnd)
}

/// Run the shared message loop until WM_QUIT.
pub fn pump() {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        unsafe {
            // IsDialogMessageW gives our plain windows Tab, Enter and Esc handling.
            let root = GetAncestor(msg.hwnd, GA_ROOT);
            if root.is_null() || IsDialogMessageW(root, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

pub fn error_box(text: &str) {
    with_wide_str(text, |t| {
        with_wide_str("winaffin", |c| unsafe {
            MessageBoxW(null_mut(), t, c, MB_OK | MB_ICONERROR)
        })
    });
}

/// Let the user pick a color, starting from `initial`; None if cancelled.
/// `custom` fills the first custom color boxes.
pub fn pick_color(owner: Wnd, initial: u32, custom: &[u32]) -> Option<u32> {
    let mut boxes = [0xFF_FFFF; 16];
    for (slot, &color) in boxes.iter_mut().zip(custom) {
        *slot = color;
    }
    let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
    cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
    cc.hwndOwner = owner.0;
    cc.rgbResult = initial;
    cc.lpCustColors = boxes.as_mut_ptr();
    cc.Flags = CC_RGBINIT | CC_FULLOPEN;
    (unsafe { ChooseColorW(&mut cc) } != 0).then_some(cc.rgbResult)
}

/// Start an elevated copy with `args`; false if it failed or UAC was declined.
pub fn run_as_admin(args: &str) -> bool {
    let mut path = [0u16; 260];
    let n = unsafe { GetModuleFileNameW(null_mut(), path.as_mut_ptr(), path.len() as u32) };
    if n == 0 {
        return false;
    }
    let ret = with_wide_str("runas", |verb| {
        with_wide_str(args, |args| unsafe {
            ShellExecuteW(null_mut(), verb, path.as_ptr(), args, null(), SW_SHOW)
        })
    });
    ret as isize > 32
}

/// DPI for a window (fallback 96).
pub fn dpi_for(w: Wnd) -> i32 {
    let d = unsafe { GetDpiForWindow(w.0) } as i32;
    if d == 0 { 96 } else { d }
}

pub fn foreground_window() -> Option<Wnd> {
    let fw = unsafe { GetForegroundWindow() };
    (!fw.is_null()).then_some(Wnd(fw))
}

/// Set our own window's display affinity (hide-self toggle).
pub fn set_self_affinity(w: Wnd, exclude: bool) {
    let aff = if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    unsafe { SetWindowDisplayAffinity(w.0, aff) };
}
