//! Safe, themed Win32 widget toolkit for winaffin.
//!
//! Together with overlay.rs this is the ONLY UI module allowed to use `unsafe`.
//! It owns the window class, the single generic `wnd_proc` bridge, every control,
//! the light/dark theme of each window, the custom painting where no native
//! control fits (list rows and header, color swatches, status strip, dark
//! checkbox labels), the tray icon and menus. Application logic (ui.rs,
//! rules_ui.rs, settings_ui.rs) talks to it purely through safe handles, the
//! `Handler` trait and the `Event` enum, so those modules compile under
//! `#![deny(unsafe_code)]`.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::OnceLock;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, CreateFontW, CreateSolidBrush, DeleteObject, DrawFocusRect, DrawTextW, FillRect, FrameRect,
    GetDC, GetStockObject, GetTextExtentPoint32W, InvalidateRect, Polygon, RedrawWindow, ReleaseDC,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, UpdateWindow, DEFAULT_CHARSET, DT_CALCRECT,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DC_BRUSH,
    FW_NORMAL, HBRUSH, HDC, HFONT, NULL_PEN, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
    SetDCBrushColor, TRANSPARENT,
};
use windows_sys::Win32::System::SystemServices::{
    SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_NOPREFIX, SS_OWNERDRAW,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_NATIVE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Controls::{
    CloseThemeData, DrawThemeBackground, GetComboBoxInfo, GetThemePartSize, ImageList_Create,
    ImageList_Destroy, ImageList_Draw, ImageList_GetIconSize, ImageList_ReplaceIcon,
    SetWindowTheme, BP_CHECKBOX, BST_CHECKED, BST_HOT, CBS_CHECKEDNORMAL, CBS_UNCHECKEDNORMAL,
    CDDS_ITEMPREPAINT, CDDS_POSTPAINT, CDDS_PREPAINT, CDIS_FOCUS, CDRF_DODEFAULT,
    CDRF_NOTIFYITEMDRAW, CDRF_NOTIFYPOSTPAINT, CDRF_SKIPDEFAULT, COMBOBOXINFO, DRAWITEMSTRUCT,
    EM_SETCUEBANNER, EM_SETMARGINS,
    HDITEMW, HDI_TEXT, HDM_GETITEMCOUNT, HDM_GETITEMRECT, HDM_GETITEMW, HIMAGELIST, ILC_COLOR32, ILC_MASK,
    ILD_TRANSPARENT, I_IMAGENONE, LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_IMAGE,
    LVIF_PARAM, LVIF_STATE, LVIF_TEXT, LVIR_BOUNDS, LVIR_ICON, LVIR_LABEL, LVIS_FOCUSED, LVIS_SELECTED,
    LVITEMW, LVM_DELETEALLITEMS, LVM_DELETEITEM, LVM_ENSUREVISIBLE, LVM_GETCOLUMNWIDTH, LVM_GETHEADER,
    LVM_GETIMAGELIST, LVM_GETITEMCOUNT, LVM_GETITEMRECT, LVM_GETITEMSTATE, LVM_GETITEMTEXTW,
    LVM_GETITEMW, LVM_GETNEXTITEM, LVM_GETSUBITEMRECT, LVM_INSERTCOLUMNW, LVM_INSERTITEMW,
    LVM_SETBKCOLOR, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETIMAGELIST,
    LVM_SETITEMSTATE, LVM_SETITEMW, LVM_SUBITEMHITTEST, LVHITTESTINFO, LVNI_FOCUSED, LVNI_SELECTED, LVN_COLUMNCLICK,
    LVN_ITEMCHANGED, LVSIL_SMALL, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_REPORT, NMCUSTOMDRAW, NMHDR,
    NMITEMACTIVATE, NMLISTVIEW, NMLVCUSTOMDRAW, NM_CUSTOMDRAW, NM_DBLCLK, NM_RCLICK, TS_DRAW,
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
    DefSubclassProc, SetWindowSubclass, SHGetFileInfoW, Shell_NotifyIconW,
    ShellExecuteW, NIF_ICON, NIF_MESSAGE,
    NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DispatchMessageW, GetAncestor, GetClientRect,
    GetCursorPos, GetForegroundWindow, GetMessageW, GetNextDlgTabItem, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsChild, IsDialogMessageW, IsIconic, IsWindow, IsWindowVisible, KillTimer, LoadCursorW,
    LoadImageW, MessageBoxW, MoveWindow, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SendMessageW,
    SetClassLongPtrW, SetForegroundWindow, SetTimer, SetWindowDisplayAffinity, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, ShowWindow, TrackPopupMenuEx, TranslateMessage, BM_GETCHECK,
    BM_GETSTATE, BM_SETCHECK, BN_CLICKED, BST_FOCUS, BST_PUSHED, BS_AUTOCHECKBOX,
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING,
    CB_GETCURSEL, CB_GETITEMHEIGHT, CB_SETCURSEL, CB_SETITEMHEIGHT, CBS_DROPDOWNLIST,
    CW_USEDEFAULT, EC_LEFTMARGIN, EC_RIGHTMARGIN, EN_CHANGE, ES_AUTOHSCROLL, GA_ROOT,
    GCLP_HBRBACKGROUND,
    GWLP_USERDATA, HICON, ICON_BIG, ICON_SMALL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTCOLOR,
    MB_ICONERROR, MB_OK, MF_STRING, MSG, MSGFLT_ALLOW, SM_CXICON, SM_CXSMICON, SW_HIDE,
    SW_RESTORE, SW_SHOW, SYSTEM_METRICS_INDEX, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_CONTEXTMENU, WM_APP, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_DRAWITEM, WM_ERASEBKGND, WM_GETFONT,
    WM_HOTKEY, WM_NCDESTROY, WM_NOTIFY, WM_SETFONT, WM_SETICON, WM_SETREDRAW, WM_SETTINGCHANGE, WM_SIZE,
    WM_CHAR, WM_GETDLGCODE, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
    CBN_SELCHANGE, DC_HASDEFID, DLGC_WANTALLKEYS, DM_GETDEFID, GW_CHILD, GW_HWNDNEXT, GW_OWNER, GetWindowLongW, PostMessageW, SetWindowLongW, WM_CLOSE,
    UISF_HIDEFOCUS, UIS_INITIALIZE, WA_INACTIVE, WM_ACTIVATE, WM_CHANGEUISTATE, WM_QUERYUISTATE,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WM_SETFOCUS, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW, WS_SYSMENU,
    WS_EX_CLIENTEDGE, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::ffi::{eq_wide, from_wide, image_path, is_class, wide, OwnedHandle, WinError, WinResult};
use crate::theme::{self, Palette};

const WM_TRAY: u32 = WM_APP + 1;
/// Posted by a HotkeyBox: wparam = key (0 if cancelled), lparam = MOD_* flags.
const WM_SHORTCUT: u32 = WM_APP + 2;
/// Posted by run_later.
const WM_TASK: u32 = WM_APP + 3;
const TRAY_UID: u32 = 1;
const SUBCLASS_ID: usize = 1;

// Extra bytes of our window class.
const EXTRA_FOCUS: i32 = 0; // the control to focus when the window is activated
const EXTRA_DEFAULT: i32 = 8; // id of the default button, 0 if none
// What painting needs. It lives here, not in the handler: painting can happen in
// the middle of an event, and the list and header subclasses know no handler.
const EXTRA_DARK: i32 = 16; // whether the window has the dark look
const EXTRA_TINTS: i32 = 24; // four COLORREFs, see set_row_tints
const EXTRA_BYTES: i32 = 40;

// Tags stored in a control's GWLP_USERDATA.
const TAG_CHECKBOX: isize = 0b001;
const TAG_CAPTURING: isize = 0b010;
/// The swatch's COLORREF sits above the tag bits.
const TAG_SWATCH: isize = 0b100;
const SWATCH_SHIFT: u32 = 8;

// Standard Windows dialog metrics for Segoe UI 9pt, in 96-DPI pixels.
const FONT_PT: i32 = 9;
pub const MARGIN: i32 = 11;
pub const GAP: i32 = 7;
/// Height of a button, an edit and a closed ComboBox.
pub const CTRL_H: i32 = 23;
pub const CHECK_H: i32 = 17;
const BUTTON_MIN_W: i32 = 75;
const BUTTON_PAD: i32 = 24;

/// Convert 96-DPI pixels to `dpi`.
pub fn scale(dpi: i32, v: i32) -> i32 {
    v * dpi / 96
}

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

/// Process-lifetime cached solid brush, for the few theme backgrounds that Windows
/// wants a brush for. Painting uses fill(), which creates none.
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

/// The text of a window in `buf`, cut to its size.
fn read_text(hwnd: HWND, buf: &mut [u16]) -> &[u16] {
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    &buf[..n.max(0) as usize]
}

fn ud(hwnd: HWND) -> isize {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }
}
fn set_ud(hwnd: HWND, v: isize) {
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, v) };
}

// --- events / handler ---

pub enum Event {
    Resize,
    Command(u16),
    ColumnClick(i32),
    /// A context menu is wanted: on the right-clicked row and column, or from the
    /// keyboard.
    RowMenu(Option<(usize, i32)>),
    RowDblClick(usize),
    Timer(u32),
    Hotkey,
    /// A HotkeyBox captured (MOD_* flags, key), or was cancelled.
    Shortcut(Option<(u32, u32)>),
    TrayLeft,
    TrayRight,
    DpiChanged(i32),
    TaskbarCreated,
    Destroy,
}

pub trait Handler: 'static {
    fn on_event(&mut self, ev: Event);
}

/// What GWLP_USERDATA points to: the handler and the events waiting for it.
struct Window<H> {
    handler: RefCell<H>,
    deferred: RefCell<VecDeque<Event>>,
}

impl<H: Handler> Window<H> {
    fn new(handler: H) -> Self {
        Window { handler: RefCell::new(handler), deferred: RefCell::default() }
    }

    /// Pass an event to the handler. Many Win32 calls send messages before they
    /// return, so an event can arrive while the handler is busy with another one:
    /// it waits until that one is done. A timer does not, it ticks again anyway.
    fn dispatch(&self, ev: Event) {
        let Ok(mut handler) = self.handler.try_borrow_mut() else {
            if !matches!(ev, Event::Timer(_)) {
                self.deferred.borrow_mut().push_back(ev);
            }
            return;
        };
        let mut next = Some(ev);
        while let Some(ev) = next {
            handler.on_event(ev);
            next = self.deferred.borrow_mut().pop_front();
        }
    }
}

// --- window handle ---

const LIST_CLASS: &str = "SysListView32";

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
    /// No-op, returning false, when the text is already `s`, so periodic updates
    /// don't repaint.
    pub fn set_text(self, s: &str) -> bool {
        let changed = self.text() != s;
        if changed {
            with_wide_str(s, |p| unsafe { SetWindowTextW(self.0, p) });
        }
        changed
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
    fn redraw_all(self) {
        unsafe {
            RedrawWindow(self.0, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN)
        };
    }
    pub fn enable(self, on: bool) {
        unsafe { EnableWindow(self.0, on as _) };
    }
    /// Close the window once the current event is done.
    pub fn close(self) {
        unsafe { PostMessageW(self.0, WM_CLOSE, 0, 0) };
    }
    /// Send the window an Event::Command once the current event is done.
    pub fn post_command(self, id: u16) {
        unsafe { PostMessageW(self.0, WM_COMMAND, id as WPARAM, 0) };
    }
    pub fn focus(self) {
        unsafe {
            let cmd = if IsIconic(self.0) != 0 { SW_RESTORE } else { SW_SHOW };
            ShowWindow(self.0, cmd);
            SetForegroundWindow(self.0);
        }
    }
    pub fn is_visible(self) -> bool {
        unsafe { IsWindowVisible(self.0) != 0 }
    }
    pub fn is_alive(self) -> bool {
        unsafe { IsWindow(self.0) != 0 }
    }
    fn children(self) -> impl Iterator<Item = Wnd> {
        let next = |hwnd, cmd| {
            let h = unsafe { GetWindow(hwnd, cmd) };
            (!h.is_null()).then_some(Wnd(h))
        };
        std::iter::successors(next(self.0, GW_CHILD), move |w| next(w.0, GW_HWNDNEXT))
    }
    /// Set the font of every control in the window.
    pub fn set_font(self, font: &Font) {
        for child in self.children() {
            child.send(WM_SETFONT, font.0 as WPARAM, 1);
        }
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
    /// Whether this window, or the one this control is in, has the dark look.
    pub fn is_dark(self) -> bool {
        unsafe { GetWindowLongPtrW(GetAncestor(self.0, GA_ROOT), EXTRA_DARK) != 0 }
    }
    fn palette(self) -> &'static Palette {
        theme::palette(self.is_dark())
    }
    /// Set the backgrounds of tinted list rows (see ListView::set_tint): tint 1 and
    /// 2 in the dark theme, then in the light one.
    pub fn set_row_tints(self, colors: [u32; 4]) {
        for (i, color) in (0..).zip(colors) {
            unsafe { SetWindowLongW(self.0, EXTRA_TINTS + 4 * i, color as i32) };
        }
        self.redraw_all();
    }
    fn row_tint(self, tint: i32) -> u32 {
        let i = if self.is_dark() { tint - 1 } else { tint + 1 };
        unsafe { GetWindowLongW(GetAncestor(self.0, GA_ROOT), EXTRA_TINTS + 4 * i) as u32 }
    }
    /// Switch a top-level window and its controls to the light or dark look.
    fn apply_theme(self, dark: bool) {
        unsafe { SetWindowLongPtrW(self.0, EXTRA_DARK, dark as isize) };
        theme::apply_window(self.0, dark);
        self.set_class_bg(theme::palette(dark).bg);
        for child in self.children() {
            let hwnd = child.0;
            if is_class(hwnd, "Button") {
                theme::set_explorer_theme(hwnd, dark);
            } else if is_class(hwnd, "Edit") {
                theme::set_theme(hwnd, dark, "Explorer", "DarkMode_CFD");
            } else if is_class(hwnd, "ComboBox") {
                theme::set_theme(hwnd, dark, "CFD", "DarkMode_CFD");
                // The drop-down is a separate window with its own scrollbar.
                let mut info: COMBOBOXINFO = unsafe { std::mem::zeroed() };
                info.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
                if unsafe { GetComboBoxInfo(hwnd, &mut info) } != 0 {
                    theme::set_explorer_theme(info.hwndList, dark);
                }
            } else if is_class(hwnd, LIST_CLASS) {
                ListView(child).apply_theme(dark);
            }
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
    /// The font of every window.
    pub fn new(dpi: i32) -> Font {
        let face = wide("Segoe UI");
        let h = unsafe {
            CreateFontW(
                -(FONT_PT * dpi / 72),
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                0,
                0,
                face.as_ptr(),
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
        let cy = scale(dpi, 16);
        ImageList(unsafe { ImageList_Create(cy, cy, ILC_COLOR32 | ILC_MASK, 16, 16) })
    }
    /// Extract the small shell icon of the program at the native path `image`, which
    /// process `pid` runs; -1 on failure.
    pub fn icon_index_for_pid(&self, pid: u32, image: &str) -> i32 {
        let Ok(h) =
            OwnedHandle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
        else {
            return -1;
        };
        let mut buf = [0u16; 1024];
        // The id may have been reused, and the icon is kept for `image`.
        let same = image_path(h.get(), PROCESS_NAME_NATIVE, &mut buf).is_some_and(|p| from_wide(p) == image);
        if !same {
            return -1;
        }
        // The shell needs a path with a drive letter.
        let Some(path) = image_path(h.get(), PROCESS_NAME_WIN32, &mut buf) else {
            return -1;
        };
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
        (text_width(font, &self.0.text()) + scale(dpi, BUTTON_PAD)).max(scale(dpi, BUTTON_MIN_W))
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
    pub fn focus(self) {
        unsafe { SetFocus(self.0 .0) };
    }
    /// Horizontal padding and a placeholder cue banner (shown until typed into).
    pub fn configure(self, dpi: i32, cue: &str) {
        let m = scale(dpi, 6) as u32;
        let margins = (m | (m << 16)) as LPARAM;
        self.0
            .send(EM_SETMARGINS, (EC_LEFTMARGIN | EC_RIGHTMARGIN) as WPARAM, margins);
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
        text_width(font, &self.0.text()) + scale(dpi, 24)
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
        Swatch(create(parent, "Static", "Sample", WS_CHILD | WS_VISIBLE | SS_OWNERDRAW, 0))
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
            WS_CHILD | WS_VISIBLE | SS_OWNERDRAW,
            id,
        ))
    }
    pub fn set_text(self, s: &str) {
        if self.0.set_text(s) {
            self.0.invalidate();
        }
    }
}

// --- list view ---

impl ListView {
    pub fn create(parent: Wnd, id: u16) -> ListView {
        let lv = ListView(create(
            parent,
            LIST_CLASS,
            "",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | LVS_REPORT,
            id,
        ));
        lv.0.send(
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM,
        );
        lv.set_sort_state(0); // paints the header
        lv
    }

    fn header(self) -> HWND {
        self.0.send(LVM_GETHEADER, 0, 0) as HWND
    }
    /// Install list_subclass, or change the sort indicator it draws: 0 for none,
    /// else (column + 1) << 1 | ascending.
    fn set_sort_state(self, state: usize) {
        unsafe { SetWindowSubclass(self.0 .0, Some(list_subclass), SUBCLASS_ID, state) };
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
    /// Give a row the background `tint` (1 or 2) of set_row_tints, or 0 for none.
    pub fn set_tint(self, row: usize, tint: u8) {
        let mut it: LVITEMW = unsafe { std::mem::zeroed() };
        it.mask = LVIF_PARAM;
        it.iItem = row as i32;
        it.lParam = tint as LPARAM;
        self.0.send(LVM_SETITEMW, 0, &it as *const LVITEMW as LPARAM);
        self.redraw_row(row);
    }
    /// Repaint a whole row: the list itself only repaints a changed cell, and
    /// may leave out the strip before the icon.
    fn redraw_row(self, row: usize) {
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
    /// Column at a point in client coordinates; None outside the cells.
    fn column_at(self, pt: POINT) -> Option<i32> {
        let mut hit: LVHITTESTINFO = unsafe { std::mem::zeroed() };
        hit.pt = pt;
        let row = self.0.send(LVM_SUBITEMHITTEST, 0, &mut hit as *mut LVHITTESTINFO as LPARAM);
        (row != -1).then_some(hit.iSubItem)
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
    fn apply_theme(self, dark: bool) {
        self.0.send(LVM_SETBKCOLOR, 0, theme::palette(dark).ctrl_bg as LPARAM);
        theme::set_explorer_theme(self.0 .0, dark);
        let header = Wnd(self.header());
        header.disable_theme();
        unsafe { SetWindowSubclass(header.0, Some(header_subclass), SUBCLASS_ID, 0) };
    }

    pub fn set_sort_indicator(self, col: i32, ascending: bool) {
        self.set_sort_state((col as usize + 1) << 1 | ascending as usize);
        Wnd(self.header()).invalidate();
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

/// Show a context menu at a screen position, by default the cursor, once the
/// current event is done. The choice arrives as Event::Command, like a button click.
pub fn show_popup(
    owner: Wnd,
    items: impl IntoIterator<Item = (&'static str, u16)> + 'static,
    at: Option<(i32, i32)>,
) {
    let (x, y) = at.unwrap_or_else(|| {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut pt) };
        (pt.x, pt.y)
    });
    run_later(owner, move || unsafe {
        let menu = CreatePopupMenu();
        for (label, id) in items {
            with_wide_str(label, |p| AppendMenuW(menu, MF_STRING, id as usize, p));
        }
        SetForegroundWindow(owner.0);
        TrackPopupMenuEx(menu, TPM_LEFTALIGN | TPM_RIGHTBUTTON, x, y, owner.0, null());
        DestroyMenu(menu);
    });
}

// --- painting helpers ---

/// The stock brush that SetDCBrushColor colors: nothing to create, cache or free.
fn dc_brush(hdc: HDC, color: u32) -> HBRUSH {
    unsafe {
        SetDCBrushColor(hdc, color as COLORREF);
        GetStockObject(DC_BRUSH) as HBRUSH
    }
}

pub fn fill(hdc: HDC, rc: &RECT, color: u32) {
    unsafe { FillRect(hdc, rc, dc_brush(hdc, color)) };
}

pub fn frame(hdc: HDC, rc: &RECT, color: u32) {
    unsafe { FrameRect(hdc, rc, dc_brush(hdc, color)) };
}

pub fn draw_text(hdc: HDC, text: &str, rc: &RECT, color: u32, flags: u32, font: &Font) {
    let w = wide(text);
    draw_wide(hdc, &w[..w.len() - 1], rc, color, flags, font.0);
}

/// Draw UTF-16 text, without its NUL.
fn draw_wide(hdc: HDC, text: &[u16], rc: &RECT, color: u32, flags: u32, font: HFONT) {
    let mut rc = *rc;
    unsafe {
        let old = SelectObject(hdc, font as _);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, color as COLORREF);
        DrawTextW(hdc, text.as_ptr(), text.len() as i32, &mut rc, flags);
        SelectObject(hdc, old);
    }
}

fn text_size(hdc: HDC, text: &[u16], font: HFONT) -> (i32, i32) {
    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe {
        let old = SelectObject(hdc, font as _);
        DrawTextW(hdc, text.as_ptr(), text.len() as i32, &mut rc, DT_CALCRECT | DT_SINGLELINE);
        SelectObject(hdc, old);
    }
    (rc.right, rc.bottom)
}

fn control_font(hwnd: HWND) -> HFONT {
    unsafe { SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT }
}

fn fill_triangle(hdc: HDC, pts: &[POINT], color: u32) {
    unsafe {
        let old_br = SelectObject(hdc, dc_brush(hdc, color) as _);
        let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
        Polygon(hdc, pts.as_ptr(), pts.len() as i32);
        SelectObject(hdc, old_br);
        SelectObject(hdc, old_pen);
    }
}

/// Sample text on the swatch's color, the way a list row shows it.
fn draw_swatch(dis: &DRAWITEMSTRUCT, theme: &Palette, color: u32) {
    fill(dis.hDC, &dis.rcItem, color);
    frame(dis.hDC, &dis.rcItem, theme.border);
    draw_wide(
        dis.hDC,
        read_text(dis.hwndItem, &mut [0; 64]),
        &dis.rcItem,
        theme::readable_text(color, theme.text),
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        control_font(dis.hwndItem),
    );
}

/// A checkbox in dark mode: the native themed box, and the label in our text
/// color, which the native painting ignores (it stays black).
fn draw_dark_checkbox(cd: &NMCUSTOMDRAW) {
    let (hdc, rc, hwnd) = (cd.hdc, cd.rc, cd.hdr.hwndFrom);
    let wnd = Wnd(hwnd);
    let theme = theme::palette(true);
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

    let mut size = SIZE { cx: scale(dpi, 13), cy: scale(dpi, 13) };
    unsafe {
        let style = with_wide_str("Button", |p| OpenThemeDataForDpi(hwnd, p, dpi as u32));
        GetThemePartSize(style, hdc, BP_CHECKBOX, state, null(), TS_DRAW, &mut size);
        let top = rc.top + (rc.bottom - rc.top - size.cy) / 2;
        let glyph =
            RECT { left: rc.left, top, right: rc.left + size.cx, bottom: top + size.cy };
        DrawThemeBackground(style, hdc, BP_CHECKBOX, state, &glyph, null());
        CloseThemeData(style);
    }

    let mut buf = [0; 128];
    let text = read_text(hwnd, &mut buf);
    let font = control_font(hwnd);
    let color = if enabled { theme.text } else { theme.border };
    let mut label = rc;
    label.left += size.cx + scale(dpi, 4);
    draw_wide(hdc, text, &label, color, DT_LEFT | DT_VCENTER | DT_SINGLELINE, font);

    let cues_hidden = wnd.send(WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS != 0;
    if bst & BST_FOCUS != 0 && !cues_hidden {
        let (w, h) = text_size(hdc, text, font);
        let top = rc.top + (rc.bottom - rc.top - h) / 2;
        let focus = RECT { left: label.left - 1, top, right: label.left + w + 1, bottom: top + h };
        unsafe { DrawFocusRect(hdc, &focus) };
    }
}

fn draw_status(dis: &DRAWITEMSTRUCT, theme: &Palette) {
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
    draw_wide(
        dis.hDC,
        read_text(dis.hwndItem, &mut [0; 512]),
        &text_rc,
        theme.text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        control_font(dis.hwndItem),
    );
}

fn draw_owner_item(dis: &DRAWITEMSTRUCT) {
    let theme = Wnd(dis.hwndItem).palette();
    let tag = ud(dis.hwndItem);
    if tag & TAG_SWATCH != 0 {
        draw_swatch(dis, theme, (tag >> SWATCH_SHIFT) as u32 & 0xFF_FFFF);
    } else {
        draw_status(dis, theme);
    }
}

// --- list item + header custom draw ---

fn list_customdraw(lp: LPARAM) -> LRESULT {
    let cd = unsafe { &*(lp as *const NMLVCUSTOMDRAW) }.nmcd;
    let list = ListView(Wnd(cd.hdr.hwndFrom));
    match cd.dwDrawStage {
        CDDS_PREPAINT => (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
        CDDS_ITEMPREPAINT => {
            draw_list_row(list, &cd);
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
                fill(cd.hdc, &RECT { left: 0, top, right, bottom }, list.0.palette().ctrl_bg);
            }
            CDRF_DODEFAULT as LRESULT
        }
        _ => CDRF_DODEFAULT as LRESULT,
    }
}

fn draw_list_row(list: ListView, cd: &NMCUSTOMDRAW) {
    let (hdc, row) = (cd.hdc, cd.dwItemSpec);
    // Not CDIS_SELECTED: the selection stays visible while a button has the focus.
    let mut it: LVITEMW = unsafe { std::mem::zeroed() };
    it.mask = LVIF_IMAGE | LVIF_PARAM;
    it.iItem = row as i32;
    list.0.send(LVM_GETITEMW, 0, &mut it as *mut LVITEMW as LPARAM);

    let theme = list.0.palette();
    let (bg, fg) = if list.0.send(LVM_GETITEMSTATE, row, LVIS_SELECTED as LPARAM) != 0 {
        (theme.sel_bg, theme.sel_text)
    } else if matches!(it.lParam, 1 | 2) {
        let bg = list.0.row_tint(it.lParam as i32);
        (bg, theme::readable_text(bg, theme.text))
    } else {
        (theme.ctrl_bg, theme.text)
    };
    let mut rc = list.item_rect(row, LVIR_BOUNDS);
    rc.right = rc.right.max(list.client_width());
    fill(hdc, &rc, bg);

    let images = list.0.send(LVM_GETIMAGELIST, LVSIL_SMALL as WPARAM, 0) as HIMAGELIST;
    let (mut cx, mut cy) = (0, 0);
    if it.iImage >= 0 && unsafe { ImageList_GetIconSize(images, &mut cx, &mut cy) } != 0 {
        let x = list.item_rect(row, LVIR_ICON).left;
        let y = rc.top + (rc.bottom - rc.top - cy) / 2;
        unsafe { ImageList_Draw(images, it.iImage, hdc, x, y, ILD_TRANSPARENT) };
    }

    let pad = scale(dpi_for(list.0), 6);
    let mut buf = [0u16; 512];
    unsafe {
        SetBkMode(hdc, TRANSPARENT as i32);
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

/// Header background with its bottom border, for a column or the empty tail.
fn fill_header(hdc: HDC, rc: &RECT, theme: &Palette) {
    fill(hdc, rc, theme.btn_face);
    fill(hdc, &RECT { top: rc.bottom - 1, ..*rc }, theme.border);
}

/// The header right of its last column, which the control itself would paint
/// in a system color.
fn draw_header_tail(hdc: HDC, header: HWND) {
    let wnd = Wnd(header);
    let (right, bottom) = wnd.client_size();
    let mut last = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let count = wnd.send(HDM_GETITEMCOUNT, 0, 0);
    if count > 0 {
        wnd.send(HDM_GETITEMRECT, count as WPARAM - 1, &mut last as *mut RECT as LPARAM);
    }
    if last.right < right {
        fill_header(hdc, &RECT { left: last.right, top: 0, right, bottom }, wnd.palette());
    }
}

/// `sort` as in ListView::set_sort_state.
fn draw_header_item(hdc: HDC, rc: RECT, col: usize, sort: usize, header: HWND) {
    let theme = Wnd(header).palette();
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
    let mut buf = [0u16; 128];
    let mut it: HDITEMW = unsafe { std::mem::zeroed() };
    it.mask = HDI_TEXT;
    it.pszText = buf.as_mut_ptr();
    it.cchTextMax = buf.len() as i32;
    Wnd(header).send(HDM_GETITEMW, col, &mut it as *mut HDITEMW as LPARAM);
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    draw_wide(
        hdc,
        &buf[..len],
        &text_rc,
        theme.text,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        control_font(header),
    );
    if sort >> 1 == col + 1 {
        let cx = rc.right - 11;
        let cy = (rc.top + rc.bottom) / 2;
        let pts = if sort & 1 != 0 {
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
    sort: usize,
) -> LRESULT {
    if msg == WM_NOTIFY {
        let nm = unsafe { &*(lp as *const NMHDR) };
        let hdr = ListView(Wnd(hwnd)).header();
        if nm.hwndFrom == hdr && nm.code == NM_CUSTOMDRAW {
            let cd = unsafe { &*(lp as *const NMCUSTOMDRAW) };
            return match cd.dwDrawStage {
                CDDS_PREPAINT => (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
                CDDS_POSTPAINT => {
                    draw_header_tail(cd.hdc, hdr);
                    CDRF_DODEFAULT as LRESULT
                }
                CDDS_ITEMPREPAINT => {
                    draw_header_item(cd.hdc, cd.rc, cd.dwItemSpec, sort, hdr);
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
    _refdata: usize,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        let wnd = Wnd(hwnd);
        let (right, bottom) = wnd.client_size();
        fill_header(wp as HDC, &RECT { left: 0, top: 0, right, bottom }, wnd.palette());
        return 1;
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

// --- generic window procedure ---

/// Whether the name of a changed setting, a NUL-terminated string, is the one for
/// the system colors.
fn is_color_set(name: *const u16) -> bool {
    let mut buf = [0u16; 32];
    let mut len = 0;
    while len < buf.len() {
        buf[len] = unsafe { *name.add(len) };
        if buf[len] == 0 {
            break;
        }
        len += 1;
    }
    eq_wide(&buf[..len], "ImmersiveColorSet")
}

/// The state of a window; None before spawn() stored it and after WM_NCDESTROY.
/// The Rc keeps it alive if the window is destroyed while an event is handled.
fn window<H: Handler>(hwnd: HWND) -> Option<Rc<Window<H>>> {
    let p = ud(hwnd) as *const Window<H>;
    (!p.is_null()).then(|| unsafe {
        Rc::increment_strong_count(p);
        Rc::from_raw(p)
    })
}

fn dispatch<H: Handler>(hwnd: HWND, ev: Event) {
    if let Some(w) = window::<H>(hwnd) {
        w.dispatch(ev);
    }
}

type Task = Box<dyn FnOnce()>;

thread_local! {
    static TASKS: RefCell<VecDeque<(HWND, Task)>> = const { RefCell::new(VecDeque::new()) };
}

/// Run `task` from the message loop, with no handler busy: for menus and dialogs,
/// which handle messages until they close. Dropped if `owner` is destroyed first.
fn run_later(owner: Wnd, task: impl FnOnce() + 'static) {
    TASKS.with_borrow_mut(|q| q.push_back((owner.0, Box::new(task))));
    unsafe { PostMessageW(owner.0, WM_TASK, 0, 0) };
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
            dispatch::<H>(hwnd, Event::Command(id));
            0
        }
        WM_NOTIFY => {
            let nm = unsafe { &*(lp as *const NMHDR) };
            if nm.code == NM_CUSTOMDRAW && ud(nm.hwndFrom) == TAG_CHECKBOX {
                let cd = unsafe { &*(lp as *const NMCUSTOMDRAW) };
                if cd.dwDrawStage == CDDS_PREPAINT && Wnd(hwnd).is_dark() {
                    draw_dark_checkbox(cd);
                    return CDRF_SKIPDEFAULT as LRESULT;
                }
                return CDRF_DODEFAULT as LRESULT;
            }
            if !is_class(nm.hwndFrom, LIST_CLASS) {
                return 0;
            }
            match nm.code {
                NM_CUSTOMDRAW => return list_customdraw(lp),
                LVN_ITEMCHANGED => {
                    let nlv = unsafe { &*(lp as *const NMLISTVIEW) };
                    if nlv.uChanged & LVIF_STATE != 0 && nlv.iItem >= 0 {
                        ListView(Wnd(nm.hwndFrom)).redraw_row(nlv.iItem as usize);
                    }
                }
                NM_RCLICK => {
                    let click = unsafe { &*(lp as *const NMITEMACTIVATE) };
                    if let Ok(row) = usize::try_from(click.iItem) {
                        let list = ListView(Wnd(nm.hwndFrom));
                        let col = list.column_at(click.ptAction).unwrap_or(click.iSubItem);
                        dispatch::<H>(hwnd, Event::RowMenu(Some((row, col))));
                    }
                    return 1; // handled: no WM_CONTEXTMENU for the mouse
                }
                NM_DBLCLK => {
                    let row = unsafe { &*(lp as *const NMITEMACTIVATE) }.iItem;
                    if let Ok(row) = usize::try_from(row) {
                        dispatch::<H>(hwnd, Event::RowDblClick(row));
                    }
                }
                LVN_COLUMNCLICK => {
                    let nlv = unsafe { &*(lp as *const NMLISTVIEW) };
                    dispatch::<H>(hwnd, Event::ColumnClick(nlv.iSubItem));
                }
                _ => {}
            }
            0
        }
        // Shift+F10 or the Menu key: the position is -1.
        WM_CONTEXTMENU if lp as i32 == -1 && is_class(wp as HWND, LIST_CLASS) => {
            dispatch::<H>(hwnd, Event::RowMenu(None));
            0
        }
        WM_DRAWITEM => {
            draw_owner_item(unsafe { &*(lp as *const DRAWITEMSTRUCT) });
            1
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
            let theme = Wnd(hwnd).palette();
            // Buttons and labels sit on the window, and the corners of a rounded
            // button show this brush; fields have their own background.
            let on_window = matches!(msg, WM_CTLCOLORSTATIC | WM_CTLCOLORBTN);
            let bg = if on_window { theme.bg } else { theme.ctrl_bg };
            let hdc = wp as HDC;
            unsafe {
                SetTextColor(hdc, theme.text as COLORREF);
                SetBkColor(hdc, bg as COLORREF);
            }
            brush_for(bg) as LRESULT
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
            let wnd = Wnd(hwnd);
            let (right, bottom) = wnd.client_size();
            fill(wp as HDC, &RECT { left: 0, top: 0, right, bottom }, wnd.palette().bg);
            1
        }
        WM_SIZE => {
            dispatch::<H>(hwnd, Event::Resize);
            0
        }
        WM_TIMER => {
            dispatch::<H>(hwnd, Event::Timer(wp as u32));
            0
        }
        WM_HOTKEY => {
            dispatch::<H>(hwnd, Event::Hotkey);
            0
        }
        m if m == WM_TRAY => {
            match lp as u32 & 0xFFFF {
                WM_RBUTTONUP => dispatch::<H>(hwnd, Event::TrayRight),
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => dispatch::<H>(hwnd, Event::TrayLeft),
                _ => {}
            }
            0
        }
        WM_SHORTCUT => {
            let keys = (wp != 0).then_some((lp as u32, wp as u32));
            dispatch::<H>(hwnd, Event::Shortcut(keys));
            0
        }
        WM_TASK => {
            let task = TASKS.with_borrow_mut(|q| {
                q.iter().position(|t| t.0 == hwnd).and_then(|i| q.remove(i))
            });
            if let Some((_, task)) = task {
                task();
            }
            0
        }
        WM_SETTINGCHANGE => {
            // Sent for many settings, and several times for one theme switch.
            if lp != 0 && is_color_set(lp as *const u16) {
                let dark = theme::system_is_dark();
                if dark != Wnd(hwnd).is_dark() {
                    Wnd(hwnd).apply_theme(dark);
                }
            }
            0
        }
        WM_DPICHANGED => {
            let dpi = (wp & 0xFFFF) as i32;
            Wnd(hwnd).set_icons(dpi);
            dispatch::<H>(hwnd, Event::DpiChanged(dpi));
            let rc = unsafe { &*(lp as *const RECT) };
            Wnd(hwnd).move_to(rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top);
            0
        }
        m if m == taskbar_created() => {
            dispatch::<H>(hwnd, Event::TaskbarCreated);
            0
        }
        // Activate the owner while the dialog still exists: destroying the active
        // window leaves the choice to Windows, which may take another program's.
        WM_CLOSE => {
            let owner = Wnd(unsafe { GetWindow(hwnd, GW_OWNER) });
            // Not an owner in the tray, which has to stay hidden.
            if owner.is_visible() && unsafe { GetForegroundWindow() } == hwnd {
                owner.focus();
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_DESTROY => {
            dispatch::<H>(hwnd, Event::Destroy);
            // The dialogs have an owner, the main window does not.
            if unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
                unsafe { PostQuitMessage(0) };
            }
            0
        }
        WM_NCDESTROY => {
            TASKS.with_borrow_mut(|q| q.retain(|t| t.0 != hwnd));
            let p = ud(hwnd) as *const Window<H>;
            if !p.is_null() {
                set_ud(hwnd, 0); // first: dropping it can let more messages in
                drop(unsafe { Rc::from_raw(p) });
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
/// children), store it, then apply the system theme and lay the window out. The
/// returned window participates in `pump`.
pub fn spawn<H: Handler>(cfg: WindowCfg, build: impl FnOnce(Wnd) -> H) -> WinResult<Wnd> {
    register_class::<H>(cfg.class_name);
    let cls = wide(cfg.class_name);
    let title = wide(cfg.title);
    // Created hidden on purpose: the theme (which sets the class background brush)
    // and the handler are in place before the first paint, so the initial frame is
    // never shown with the default white COLOR_WINDOW brush.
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
    if hwnd.is_null() {
        return Err(WinError::last());
    }
    // The monitor, and so the DPI, is only known once the window exists.
    let dpi = dpi_for(Wnd(hwnd));
    Wnd(hwnd).set_icons(dpi);
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            scale(dpi, cfg.width),
            scale(dpi, cfg.height),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    let state = Rc::new(Window::new(build(Wnd(hwnd))));
    set_ud(hwnd, Rc::into_raw(state) as isize); // released by WM_NCDESTROY
    Wnd(hwnd).apply_theme(theme::system_is_dark());
    dispatch::<H>(hwnd, Event::Resize);
    unsafe {
        // Focus rectangles appear once the keyboard is used, as in a dialog.
        SendMessageW(hwnd, WM_CHANGEUISTATE, UIS_INITIALIZE as WPARAM, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
    }
    Ok(Wnd(hwnd))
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

/// Let the user pick a color once the current event is done, starting from
/// `initial`; `picked` gets it unless they cancel. `custom` fills the first custom
/// color boxes.
pub fn pick_color(owner: Wnd, initial: u32, custom: &[u32], picked: impl FnOnce(u32) + 'static) {
    let mut boxes = [0xFF_FFFF; 16];
    for (slot, &color) in boxes.iter_mut().zip(custom) {
        *slot = color;
    }
    run_later(owner, move || {
        let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
        cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
        cc.hwndOwner = owner.0;
        cc.rgbResult = initial;
        cc.lpCustColors = boxes.as_mut_ptr();
        cc.Flags = CC_RGBINIT | CC_FULLOPEN;
        if unsafe { ChooseColorW(&mut cc) } != 0 {
            picked(cc.rgbResult);
        }
    });
}

/// Start an elevated copy with `args`; false if it failed or UAC was declined.
pub fn run_as_admin(args: &str) -> bool {
    let mut path = [0u16; 260];
    let n = unsafe { GetModuleFileNameW(null_mut(), path.as_mut_ptr(), path.len() as u32) };
    if n == 0 || n as usize == path.len() {
        return false; // no path, or cut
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Weak;

    /// Sends itself more events from within on_event, like a Win32 call would.
    struct Nested {
        window: Weak<Window<Nested>>,
        log: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Handler for Nested {
        fn on_event(&mut self, ev: Event) {
            let window = self.window.upgrade().unwrap();
            let log = |s| self.log.borrow_mut().push(s);
            match ev {
                Event::Command(1) => {
                    log("command in");
                    window.dispatch(Event::Timer(1));
                    window.dispatch(Event::Resize);
                    window.dispatch(Event::Hotkey);
                    log("command out");
                }
                Event::Resize => {
                    log("resize in");
                    window.dispatch(Event::Destroy);
                    log("resize out");
                }
                Event::Hotkey => log("hotkey"),
                Event::Destroy => log("destroy"),
                Event::Timer(_) => log("timer"),
                _ => {}
            }
        }
    }

    #[test]
    fn nested_events_wait_their_turn() {
        let log = Rc::default();
        let window = Rc::new_cyclic(|w| Window::new(Nested { window: w.clone(), log: Rc::clone(&log) }));
        window.dispatch(Event::Command(1));
        // The timer tick is skipped, everything else runs after the busy event.
        let expected =
            ["command in", "command out", "resize in", "resize out", "hotkey", "destroy"];
        assert_eq!(*log.borrow(), expected);
        window.dispatch(Event::Timer(1));
        assert_eq!(log.borrow().last(), Some(&"timer"));
    }
}
