//! Main application window logic — 100% safe Rust over the win32_ui toolkit.
//!
//! No `unsafe` here (enforced by the crate attribute below): every platform
//! touch goes through safe wrappers in win32_ui / theme / affinity / win_enum.
#![deny(unsafe_code)]

use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_WINDOW_HANDLE, ERROR_TIMEOUT, HWND,
};

use crate::affinity::{self, AffinityStatus};
use crate::ffi::WinError;
use crate::overlay::Overlay;
use crate::rules_ui;
use crate::settings::{HotkeyFeedback, RuleTarget, Settings};
use crate::settings_ui;
use crate::theme;
use crate::win32_ui::{
    self, scale, Button, CheckBox, Edit, Event, Font, Handler, ImageList, ListView, StatusStrip,
    Wnd, WindowCfg, CHECK_H, CTRL_H, GAP, MARGIN,
};
use crate::win_enum::{self, WindowInfo};

const NCOLS: i32 = 6;
/// Column titles and unscaled widths; Window and Process stretch (fit_columns).
const COLS: [(&str, i32); NCOLS as usize] = [
    ("Window", 240),
    ("Process", 130),
    ("PID", 60),
    ("Arch", 72),
    ("Status", 72),
    ("HWND", 110),
];
const SEARCH_CUE: &str = "Filter by window title or process...";

// Button ids.
const ID_HIDE: u16 = 110;
const ID_UNHIDE: u16 = 111;
const ID_HIDE_PROC: u16 = 112;
const ID_UNHIDE_ALL: u16 = 113;
const ID_REFRESH: u16 = 114;
const ID_RUNAS: u16 = 115;
const ID_HIDE_TRAY: u16 = 116;
const ID_RULES: u16 = 117;
const ID_SETTINGS: u16 = 118;
// Search + checkbox ids.
const ID_SEARCH: u16 = 100;
const ID_LIST: u16 = 101;
const ID_STATUS: u16 = 102;
const ID_HIDE_SELF: u16 = 120;
const ID_WATCHDOG: u16 = 121;
const ID_AUTOREFRESH: u16 = 122;
const ID_RULES_TOGGLE: u16 = 123;
// Row menu ids, besides the buttons'.
const ID_RULE_WINDOW: u16 = 125;
const ID_RULE_PROCESS: u16 = 126;
// Tray menu ids.
const ID_TRAY_RESTORE: u16 = 130;
const ID_TRAY_UNHIDE_EXIT: u16 = 131;
const ID_TRAY_EXIT: u16 = 132;

const TIMER_WATCHDOG: u32 = 1;
const TIMER_REFRESH: u32 = 2;
const TIMER_OVERLAY: u32 = 3;

const BTN_LABELS: [(&str, u16); 9] = [
    ("Hide", ID_HIDE),
    ("Unhide", ID_UNHIDE),
    ("Hide Process", ID_HIDE_PROC),
    ("Unhide All", ID_UNHIDE_ALL),
    ("Refresh", ID_REFRESH),
    ("Run as Admin", ID_RUNAS),
    ("Hide to Tray", ID_HIDE_TRAY),
    ("Rules", ID_RULES),
    ("Settings...", ID_SETTINGS),
];
const RULES_BTN_IDX: usize = 7;
/// The first buttons act on the selected rows; the context menu repeats them.
const ROW_ACTIONS: usize = 3;
/// The rest of the context menu, in the order of the columns they belong to.
const RULE_ITEMS: [(&str, u16); 2] = [
    ("Create Window Rule...", ID_RULE_WINDOW),
    ("Create Process Rule...", ID_RULE_PROCESS),
];

/// Row highlight: tells windows we hid from those hidden before or by others.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tint {
    // The values are those of ListView::set_tint.
    None = 0,
    Hidden,
    Session,
}

impl Tint {
    fn of(status: AffinityStatus, by_session: bool) -> Tint {
        match (status, by_session) {
            (AffinityStatus::Excluded, true) => Tint::Session,
            (AffinityStatus::Excluded, false) => Tint::Hidden,
            _ => Tint::None,
        }
    }
}

/// One displayed list row, kept so a refresh only touches what changed.
struct Row {
    window: WindowInfo,
    tint: Tint,
}

/// How often the rules tried to hide each window. Windows the user unhid and those
/// that hang are settled, so the rules leave them alone until Refresh.
#[derive(Default)]
struct Attempts(HashMap<HWND, u8>);

impl Attempts {
    const MAX: u8 = 3;
    const SETTLED: u8 = u8::MAX;

    fn due(&self, hwnd: HWND) -> bool {
        self.0.get(&hwnd).is_none_or(|&n| n < Self::MAX)
    }
    fn count(&mut self, hwnd: HWND) {
        let n = self.0.entry(hwnd).or_default();
        *n = n.saturating_add(1);
    }
    fn settle(&mut self, hwnd: HWND) {
        self.0.insert(hwnd, Self::SETTLED);
    }
    /// Try again where the rules failed, for an edited rule.
    fn forget_failures(&mut self) {
        self.0.retain(|_, n| *n == Self::SETTLED);
    }
}

pub struct App {
    main: Wnd,
    search: Edit,
    list: ListView,
    status: StatusStrip,
    buttons: Vec<Button>,
    chk_hide_self: CheckBox,
    chk_watchdog: CheckBox,
    chk_autorefresh: CheckBox,
    chk_rules: CheckBox,
    imagelist: ImageList,
    font: Font,
    /// By WindowInfo::image. Failures are not kept.
    icon_cache: HashMap<String, i32>,
    windows: Vec<WindowInfo>,
    filtered: Vec<usize>,
    shown: Vec<Row>,
    managed: Vec<(u32, HWND)>,
    /// Windows we hid that are still hidden, for the row tint. `managed` also
    /// keeps those that dropped the flag, so the watchdog can hide them again.
    session_hidden: HashSet<HWND>,
    /// Windows only an auto-unhide rule hid, never the user: the ones a rule may
    /// unhide. Always a subset of `managed`.
    rule_hidden: HashSet<HWND>,
    attempted: Attempts,
    /// Last failure, shown in the status strip until the next user action.
    notice: Option<String>,
    rules_win: Option<Wnd>,
    rule_draft: rules_ui::Draft,
    /// Title and process of the row the context menu is for. A refresh can move the
    /// row while the menu is open.
    menu_row: (String, String),
    settings_win: Option<Wnd>,
    /// Hotkey feedback on the screen, until TIMER_OVERLAY.
    overlay: Option<Overlay>,
    settings: Rc<RefCell<Settings>>,
    dpi: i32,
    tray: win32_ui::TrayIcon,
}

impl App {
    fn new(main: Wnd, settings: Rc<RefCell<Settings>>) -> App {
        let dpi = win32_ui::dpi_for(main);
        let font = Font::new(dpi);

        let search = Edit::create(main, ID_SEARCH);
        // Created in Tab order.
        let buttons: Vec<Button> = BTN_LABELS
            .iter()
            .map(|&(txt, id)| Button::create(main, id, txt))
            .collect();
        let chk_hide_self = CheckBox::create(main, ID_HIDE_SELF, "Hide Self");
        let chk_watchdog = CheckBox::create(main, ID_WATCHDOG, "Watchdog");
        let chk_autorefresh = CheckBox::create(main, ID_AUTOREFRESH, "Auto-Refresh");
        let chk_rules = CheckBox::create(main, ID_RULES_TOGGLE, "Auto-Hide Rules");
        let list = ListView::create(main, ID_LIST);
        let status = StatusStrip::create(main, ID_STATUS);

        for (i, &(name, w)) in COLS.iter().enumerate() {
            list.insert_column(i as i32, name, scale(dpi, w));
        }
        let imagelist = ImageList::new(dpi);
        list.set_image_list(&imagelist);

        let (sort_col, ascending, hide_self, watchdog, autorefresh, rules_on) = {
            let s = settings.borrow();
            (
                s.sort_column.min((NCOLS - 1) as usize),
                s.sort_ascending,
                s.hide_self,
                s.watchdog,
                s.auto_refresh,
                s.auto_hide_rules_enabled,
            )
        };

        let tray = win32_ui::TrayIcon::new(main, "winaffin");
        let mut app = App {
            main,
            search,
            list,
            status,
            buttons,
            chk_hide_self,
            chk_watchdog,
            chk_autorefresh,
            chk_rules,
            imagelist,
            font,
            icon_cache: HashMap::new(),
            windows: Vec::new(),
            filtered: Vec::new(),
            shown: Vec::new(),
            managed: Vec::new(),
            session_hidden: HashSet::new(),
            rule_hidden: HashSet::new(),
            attempted: Attempts::default(),
            notice: None,
            rules_win: None,
            rule_draft: rules_ui::Draft::default(),
            menu_row: Default::default(),
            settings_win: None,
            overlay: None,
            settings,
            dpi,
            tray,
        };

        main.set_font(&app.font);
        main.set_row_tints(settings_ui::row_tints(&app.settings.borrow()));
        app.search.configure(dpi, SEARCH_CUE);
        app.chk_hide_self.set_checked(hide_self);
        app.chk_watchdog.set_checked(watchdog);
        app.chk_autorefresh.set_checked(autorefresh);
        app.chk_rules.set_checked(rules_on);

        // Windows hidden by the copy that relaunched us (Run as Admin); an "r"
        // marks those in `rule_hidden`.
        for arg in std::env::args().skip(1) {
            let by_rule = arg.strip_prefix('r');
            let Ok(hwnd) = by_rule.unwrap_or(&arg).parse::<usize>() else {
                continue;
            };
            let hwnd = hwnd as HWND;
            if affinity::read_status(hwnd) == AffinityStatus::Excluded
                && let Some(pid) = win_enum::target_pid(hwnd)
            {
                app.track(pid, hwnd);
                if by_rule.is_some() {
                    app.rule_hidden.insert(hwnd);
                }
            }
        }

        app.list.set_sort_indicator(sort_col as i32, ascending);
        app.refresh();

        app.register_hotkey();
        app.update_status();
        if hide_self {
            win32_ui::set_self_affinity(main, true);
        }
        if watchdog {
            main.set_timer(TIMER_WATCHDOG, 1000);
        }
        app.sync_refresh_timer();
        app
    }

    fn register_hotkey(&mut self) {
        let hotkey = self.settings.borrow().hotkey;
        if let Err(e) = settings_ui::try_hotkey(self.main, hotkey) {
            self.notice = Some(e);
        }
    }

    /// One timer serves both Auto-Refresh and the rules.
    fn sync_refresh_timer(&self) {
        let s = self.settings.borrow();
        if s.auto_hide_rules_enabled {
            self.main.set_timer(TIMER_REFRESH, 1500);
        } else if s.auto_refresh {
            self.main.set_timer(TIMER_REFRESH, 2000);
        } else {
            self.main.kill_timer(TIMER_REFRESH);
        }
    }

    fn set_dpi(&mut self, dpi: i32) {
        self.dpi = dpi;
        let font = Font::new(dpi);
        self.main.set_font(&font);
        self.font = font;
        self.search.configure(dpi, SEARCH_CUE);

        // Icons are extracted per size, so every row gets a new one.
        let (sel, foc) = self.capture_sel();
        self.imagelist = ImageList::new(dpi);
        self.list.set_image_list(&self.imagelist);
        self.icon_cache.clear();
        self.list.clear();
        self.shown.clear();
        self.fill_and_restore(&sel, foc);
        self.layout();
    }

    fn layout(&self) {
        let (w, h) = self.main.client_size();
        let px = |v| scale(self.dpi, v);
        let (m, gap, row_h, check_h, status_h) =
            (px(MARGIN), px(GAP), px(CTRL_H), px(CHECK_H), px(CTRL_H));

        let mut y = m;
        self.search.wnd().move_to(m, y, w - 2 * m, row_h);
        y += row_h + gap;

        let mut x = m;
        for b in &self.buttons {
            let bw = b.width(&self.font, self.dpi);
            b.wnd().move_to(x, y, bw, row_h);
            x += bw + gap;
        }
        y += row_h + gap;

        let mut x = m;
        for c in [
            self.chk_hide_self,
            self.chk_watchdog,
            self.chk_autorefresh,
            self.chk_rules,
        ] {
            let cw = c.width(&self.font, self.dpi);
            c.wnd().move_to(x, y, cw, check_h);
            x += cw + m;
        }
        y += check_h + gap;

        self.list.wnd().move_to(m, y, w - 2 * m, h - y - status_h - gap);
        self.status.wnd().move_to(0, h - status_h, w, status_h);
        self.fit_columns();
    }

    /// Fit Window/Process to the ListView's own client width, which already
    /// excludes the vertical scrollbar when one is shown — so there is no dead
    /// strip when absent and no horizontal scrollbar when present.
    fn fit_columns(&self) {
        let cw = self.list.client_width();
        if cw <= 0 {
            return;
        }
        let mut fixed = 0;
        for (i, &(_, w)) in COLS.iter().enumerate().skip(2) {
            let w = scale(self.dpi, w);
            self.list.set_column_width(i as i32, w);
            fixed += w;
        }
        let avail = (cw - fixed).max(scale(self.dpi, 210));
        let win_w = (avail * 58 / 100).max(scale(self.dpi, 120));
        let proc_w = (avail - win_w).max(scale(self.dpi, 90));
        self.list.set_column_width(0, win_w);
        self.list.set_column_width(1, proc_w);
    }

    fn sort_state(&self) -> (i32, bool) {
        let s = self.settings.borrow();
        (s.sort_column.min((NCOLS - 1) as usize) as i32, s.sort_ascending)
    }

    fn compute_filtered(&mut self) {
        let needle = self.search.text();
        let (col, ascending) = self.sort_state();
        let win = &self.windows;
        self.filtered.clear();
        self.filtered.extend((0..win.len()).filter(|&i| {
            contains_ignore_case(&win[i].name, &needle) || contains_ignore_case(&win[i].title, &needle)
        }));
        self.filtered.sort_unstable_by(|&a, &b| {
            let (a, b) = (&win[a], &win[b]);
            let o = cmp_col(a, b, col);
            // Windows come in Z-order: without a tie-break, equal rows would change
            // places whenever another window is activated.
            (if ascending { o } else { o.reverse() }).then(a.hwnd.cmp(&b.hwnd))
        });
    }

    fn selected(&self) -> impl Iterator<Item = &WindowInfo> {
        self.list
            .selected_indices()
            .into_iter()
            .filter_map(|r| self.filtered.get(r))
            .map(|&i| &self.windows[i])
    }

    fn capture_sel(&self) -> (Vec<HWND>, Option<HWND>) {
        let focused = self.list.focused_index().and_then(|r| self.filtered.get(r));
        (self.selected().map(|w| w.hwnd).collect(), focused.map(|&i| self.windows[i].hwnd))
    }

    /// Bring the list in line with `windows`, touching only cells that differ so
    /// the periodic refresh neither flickers nor moves the scroll position.
    fn fill_and_restore(&mut self, sel: &[HWND], foc: Option<HWND>) {
        self.compute_filtered();
        let hwnds = self.filtered.iter().map(|&i| self.windows[i].hwnd);
        let moved = !hwnds.eq(self.shown.iter().map(|r| r.window.hwnd));
        let mut changed = moved;

        for (r, &i) in self.filtered.iter().enumerate() {
            let w = &self.windows[i];
            let tint = Tint::of(w.status, self.session_hidden.contains(&w.hwnd));
            let old = self.shown.get(r);
            if old.is_some_and(|o| o.tint == tint && o.window == *w) {
                continue;
            }
            changed = true;
            let row = r as i32;
            if old.is_none() {
                self.list.insert_row(row, "");
            }
            if old.is_none_or(|o| o.window.image != w.image) {
                let icon = match self.icon_cache.get(&w.image) {
                    Some(&icon) => icon,
                    None if w.image.is_empty() => -1,
                    None => {
                        let icon = self.imagelist.icon_index_for_pid(w.display_pid, &w.image);
                        if icon >= 0 {
                            self.icon_cache.insert(w.image.clone(), icon);
                        }
                        icon
                    }
                };
                self.list.set_icon(row, icon);
            }
            for col in 0..NCOLS {
                let text = cell_text(w, col);
                if old.is_none_or(|o| cell_text(&o.window, col) != text) {
                    self.list.set_cell(row, col, &text);
                }
            }
            let retinted = old.is_none_or(|o| o.tint != tint);
            let new = Row { window: w.clone(), tint };
            match self.shown.get_mut(r) {
                Some(slot) => *slot = new,
                None => self.shown.push(new),
            }
            if retinted {
                self.list.set_tint(r, tint as u8);
            }
        }
        for r in (self.filtered.len()..self.shown.len()).rev() {
            self.list.delete_row(r as i32);
        }
        self.shown.truncate(self.filtered.len());

        // Selection belongs to row numbers: move it along with its windows.
        if moved {
            for (r, row) in self.shown.iter().enumerate() {
                let hwnd = row.window.hwnd;
                self.list.set_selection(r, sel.contains(&hwnd), foc == Some(hwnd));
            }
        }
        if changed {
            self.fit_columns(); // re-fit now the scrollbar state is known
        }
        self.update_status();
    }

    /// Re-enumerate, update the list (preserving selection/scroll), then apply rules.
    fn refresh(&mut self) {
        self.prune();
        self.reload();
        self.apply_rules();
    }

    /// In the tray nobody sees the list, and only the rules need it.
    fn refresh_tick(&mut self) {
        if self.main.is_visible() || self.settings.borrow().auto_hide_rules_enabled {
            self.refresh();
        }
    }

    /// Show the window again, with the refreshes it missed in the tray.
    fn restore(&mut self) {
        if !self.main.is_visible() && self.settings.borrow().auto_refresh {
            self.refresh();
        }
        self.main.focus();
    }

    fn reload(&mut self) {
        let (sel, foc) = self.capture_sel();
        self.windows = win_enum::enumerate(self.main.raw(), std::mem::take(&mut self.windows));
        self.fill_and_restore(&sel, foc);
    }

    /// Update after a filter/sort change (window set unchanged).
    fn rebuild(&mut self) {
        let (sel, foc) = self.capture_sel();
        self.fill_and_restore(&sel, foc);
    }

    /// Forget closed windows, so nothing is injected on their behalf.
    fn prune(&mut self) {
        self.managed
            .retain(|&(pid, hwnd)| win_enum::owned_by(hwnd, pid));
        self.attempted.0.retain(|&h, _| Wnd(h).is_alive());
        // Closed windows read as Unknown, so this drops them too.
        self.session_hidden
            .retain(|&h| affinity::read_status(h) == AffinityStatus::Excluded);
        let managed = &self.managed;
        self.rule_hidden
            .retain(|&h| managed.iter().any(|&(_, m)| m == h));
    }

    fn update_status(&self) {
        let hidden = self
            .windows
            .iter()
            .filter(|w| w.status == AffinityStatus::Excluded)
            .count();
        let mut text = format!(
            "{} windows  |  {} hidden  |  {} shown",
            self.windows.len(),
            hidden,
            self.filtered.len()
        );
        if let Some(n) = &self.notice {
            text.push_str("  |  ");
            text.push_str(n);
        }
        self.status.set_text(&text);
        let n = self.settings.borrow().active_rule_count();
        self.buttons[RULES_BTN_IDX]
            .wnd()
            .set_text(&format!("Rules ({n})"));
    }

    fn track(&mut self, pid: u32, hwnd: HWND) {
        self.session_hidden.insert(hwnd);
        if !self.managed.contains(&(pid, hwnd)) {
            self.managed.push((pid, hwnd));
        }
    }

    /// Hide or unhide the targets, keeping `managed` and `attempted` in step.
    /// Returns a message for the status strip if any of them failed.
    fn set_all(&mut self, targets: &[(u32, HWND)], exclude: bool) -> Option<String> {
        let mut hung = Vec::new();
        let mut failed = 0;
        let mut last = None;
        for &(pid, hwnd) in targets {
            // The list may be old: the window can be closed and its ids reused.
            if !win_enum::owned_by(hwnd, pid) {
                failed += 1;
                last = Some(WinError(ERROR_INVALID_WINDOW_HANDLE));
                continue;
            }
            if !exclude {
                self.attempted.settle(hwnd);
            }
            if hung.contains(&pid) {
                failed += 1;
                continue;
            }
            match affinity::set_affinity(pid, hwnd, exclude) {
                Ok(()) if exclude => self.track(pid, hwnd),
                Ok(()) => {
                    self.managed.retain(|&t| t != (pid, hwnd));
                    self.session_hidden.remove(&hwnd);
                    self.rule_hidden.remove(&hwnd);
                }
                Err(e) => {
                    if e == WinError(ERROR_TIMEOUT) {
                        // The call stays queued in the target: repeating it would
                        // only pile up threads and block the UI again.
                        hung.push(pid);
                        self.managed.retain(|&t| t != (pid, hwnd));
                        self.attempted.settle(hwnd);
                    }
                    failed += 1;
                    last = Some(e);
                }
            }
        }
        last.map(|e| {
            let verb = if exclude { "hide" } else { "unhide" };
            let hint = match e.0 {
                ERROR_ACCESS_DENIED => ", try Run as Admin",
                ERROR_TIMEOUT => ", the program is not responding",
                _ => "",
            };
            format!("Could not {verb} {failed} window(s): {e}{hint}")
        })
    }

    /// The user's own Hide or Unhide: from now on no rule unhides these windows.
    fn set_by_user(&mut self, targets: &[(u32, HWND)], exclude: bool) {
        for (_, hwnd) in targets {
            self.rule_hidden.remove(hwnd);
        }
        self.notice = self.set_all(targets, exclude);
        self.refresh();
    }

    fn apply_selected(&mut self, exclude: bool) {
        let targets: Vec<_> = self.selected().map(|w| (w.target_pid, w.hwnd)).collect();
        self.set_by_user(&targets, exclude);
    }

    fn hide_process(&mut self) {
        let pids: Vec<u32> = self.selected().map(|w| w.display_pid).collect();
        let targets: Vec<_> = self
            .windows
            .iter()
            .filter(|w| pids.contains(&w.display_pid))
            .map(|w| (w.target_pid, w.hwnd))
            .collect();
        self.set_by_user(&targets, true);
    }

    /// Only windows we hid: others (e.g. password managers) hide themselves.
    fn unhide_all(&mut self) {
        self.prune();
        let targets = self.managed.clone();
        self.notice = self.set_all(&targets, false);
    }

    fn toggle_foreground(&mut self) {
        let Some(fw) = win32_ui::foreground_window() else {
            return;
        };
        if fw.raw() == self.main.raw() {
            return;
        }
        let Some(pid) = win_enum::target_pid(fw.raw()) else {
            return;
        };
        let exclude = affinity::read_status(fw.raw()) != AffinityStatus::Excluded;
        self.set_by_user(&[(pid, fw.raw())], exclude);
        self.show_feedback(fw, exclude);
    }

    /// Show what the hotkey did to `target`. Pressing it again replaces the
    /// previous feedback and restarts the timer.
    fn show_feedback(&mut self, target: Wnd, exclude: bool) {
        self.overlay = None;
        let hidden = affinity::read_status(target.raw()) == AffinityStatus::Excluded;
        let s = self.settings.borrow();
        let (accent, message) = match (hidden == exclude, hidden) {
            (true, true) => (
                s.notification_hidden_color.map_or(theme::NOTIFY_HIDDEN, |c| c.0),
                "HIDDEN FROM CAPTURE",
            ),
            (true, false) => (
                s.notification_visible_color.map_or(theme::NOTIFY_VISIBLE, |c| c.0),
                "VISIBLE IN CAPTURE",
            ),
            (false, _) => (
                theme::NOTIFY_FAILED,
                self.notice.as_deref().unwrap_or("Could not change the window"),
            ),
        };
        let ms = match s.hotkey_feedback {
            HotkeyFeedback::Toast => {
                let name = win_enum::display_name(target.raw()).unwrap_or_default();
                self.overlay =
                    Overlay::toast(target, accent, name, message.to_owned(), self.main.is_dark());
                1300
            }
            HotkeyFeedback::Border => {
                self.overlay = Overlay::border(target, accent);
                800
            }
            HotkeyFeedback::Off => return,
        };
        self.main.set_timer(TIMER_OVERLAY, ms);
    }

    /// The row actions of the top buttons, and a new rule for the clicked column
    /// (for either one from elsewhere). Right-clicking outside the selection moves it
    /// to that row first.
    fn show_row_menu(&mut self, clicked: Option<(usize, i32)>) {
        let selected = self.list.selected_indices();
        let (row, at) = match clicked {
            Some((row, _)) => {
                if !selected.contains(&row) {
                    self.list.select_only(row);
                }
                (row, None)
            }
            None => {
                let focused = self.list.focused_index().filter(|r| selected.contains(r));
                let Some(row) = focused.or(selected.first().copied()) else {
                    return;
                };
                (row, Some(self.list.menu_point(row)))
            }
        };
        let Some(&i) = self.filtered.get(row) else { return };
        let w = &self.windows[i];
        self.menu_row = (w.title.clone(), w.name.clone());
        let rules = match clicked {
            Some((_, 0)) => &RULE_ITEMS[..1],
            Some((_, 1)) => &RULE_ITEMS[1..],
            _ => &RULE_ITEMS,
        };
        let items = BTN_LABELS[..ROW_ACTIONS].iter().chain(rules).copied();
        win32_ui::show_popup(self.main, items, at);
    }

    fn open_rules(&mut self) {
        if let Some(w) = self.rules_win.filter(|w| w.is_alive()) {
            w.focus();
        } else {
            let (settings, draft) = (self.settings.clone(), self.rule_draft.clone());
            self.rules_win = rules_ui::open(self.main, settings, draft).ok();
        }
    }

    /// Open the rules with a new one for the row of the context menu filled in.
    fn draft_rule(&mut self, target: RuleTarget) {
        let text = match target {
            RuleTarget::Window => &self.menu_row.0,
            RuleTarget::Process => &self.menu_row.1,
        };
        self.rule_draft.set(Some((target, exact_pattern(text))));
        self.open_rules();
        if let Some(w) = self.rules_win {
            w.post_command(rules_ui::ID_USE_DRAFT);
        }
    }

    fn on_rule_edited(&mut self) {
        self.prune();
        self.reload();
        {
            // Hidden by an auto-unhide rule, now matched only by rules without it.
            let s = self.settings.borrow();
            for w in &self.windows {
                if s.rule_match(&w.title, &w.name) == Some(false) {
                    self.rule_hidden.remove(&w.hwnd);
                }
            }
        }
        self.attempted.forget_failures();
        self.apply_rules();
    }

    fn watchdog_tick(&mut self) {
        self.prune();
        let reset: Vec<(u32, HWND)> = self
            .managed
            .iter()
            .copied()
            .filter(|&(_, hwnd)| affinity::read_status(hwnd) != AffinityStatus::Excluded)
            .collect();
        if let Some(n) = self.set_all(&reset, true) {
            self.notice = Some(n);
            self.update_status();
        }
    }

    /// Hide windows matching an enabled rule, and unhide those an auto-unhide rule
    /// hid that match none anymore. Each window gets a few tries, so a failure is
    /// retried but elevated targets aren't spammed.
    fn apply_rules(&mut self) {
        let (mut hide, mut unhide, mut auto) = (Vec::new(), Vec::new(), Vec::new());
        {
            let s = self.settings.borrow();
            if !s.auto_hide_rules_enabled {
                return;
            }
            for w in &self.windows {
                let target = (w.target_pid, w.hwnd);
                let can_hide = w.status == AffinityStatus::Normal && self.attempted.due(w.hwnd);
                let by_rule = self.rule_hidden.contains(&w.hwnd);
                if !can_hide && !by_rule {
                    continue;
                }
                match s.rule_match(&w.title, &w.name) {
                    Some(auto_unhide) if can_hide => {
                        hide.push(target);
                        // One in `managed` was hidden by the user or another rule
                        // and only dropped the flag: it stays theirs.
                        if auto_unhide && !self.managed.contains(&target) {
                            auto.push(w.hwnd);
                        }
                    }
                    None if by_rule => unhide.push(target),
                    _ => {}
                }
            }
        }
        if hide.is_empty() && unhide.is_empty() {
            return;
        }
        for &(_, hwnd) in &hide {
            self.attempted.count(hwnd);
        }
        if let Some(n) = self.set_all(&hide, true) {
            self.notice = Some(n);
        }
        auto.retain(|h| self.session_hidden.contains(h)); // the ones that worked
        self.rule_hidden.extend(auto);

        if let Some(n) = self.set_all(&unhide, false) {
            self.notice = Some(n);
        }
        for t in &unhide {
            // One try: after a failure the window stays hidden, and the notice says so.
            self.rule_hidden.remove(&t.1);
            if !self.managed.contains(t) {
                // Not the user's doing, so hide it again when its title matches again.
                self.attempted.0.remove(&t.1);
            }
        }
        // Reflect the new hidden states (without recursing into apply_rules).
        self.reload();
    }

    fn on_column_click(&mut self, col: i32) {
        {
            let mut s = self.settings.borrow_mut();
            s.sort_ascending = s.sort_column != col as usize || !s.sort_ascending;
            s.sort_column = col as usize;
            s.save();
        }
        let (col, ascending) = self.sort_state();
        self.list.set_sort_indicator(col, ascending);
        self.rebuild();
    }

    /// Change the settings and save them.
    fn update_settings(&self, change: impl FnOnce(&mut Settings)) {
        let mut s = self.settings.borrow_mut();
        change(&mut s);
        s.save();
    }

    fn on_command(&mut self, id: u16) {
        match id {
            ID_SEARCH => self.rebuild(),
            ID_HIDE => self.apply_selected(true),
            ID_UNHIDE => self.apply_selected(false),
            ID_HIDE_PROC => self.hide_process(),
            ID_UNHIDE_ALL => {
                self.unhide_all();
                self.refresh();
            }
            ID_REFRESH => {
                self.attempted.0.clear();
                self.notice = None;
                // Ask about every process again, and for the icons that failed.
                for w in &mut self.windows {
                    w.resolved = false;
                }
                for r in &mut self.shown {
                    r.window.image.clear();
                }
                self.refresh();
            }
            ID_RUNAS => {
                // The new copy takes over the hotkey and the windows we hid.
                let _ = settings_ui::set_hotkey(self.main, None);
                let hidden: Vec<String> = self
                    .managed
                    .iter()
                    .map(|&(_, hwnd)| {
                        let by_rule = self.rule_hidden.contains(&hwnd);
                        format!("{}{}", if by_rule { "r" } else { "" }, hwnd as usize)
                    })
                    .collect();
                if win32_ui::run_as_admin(&hidden.join(" ")) {
                    self.main.close();
                } else {
                    self.register_hotkey();
                }
            }
            ID_HIDE_TRAY => self.main.show(false),
            ID_RULES => self.open_rules(),
            ID_RULE_WINDOW => self.draft_rule(RuleTarget::Window),
            ID_RULE_PROCESS => self.draft_rule(RuleTarget::Process),
            rules_ui::ID_RULE_EDITED => self.on_rule_edited(),
            ID_SETTINGS => {
                if let Some(w) = self.settings_win.filter(|w| w.is_alive()) {
                    w.focus();
                } else {
                    self.settings_win = settings_ui::open(self.main, self.settings.clone()).ok();
                }
            }
            ID_HIDE_SELF => {
                let on = self.chk_hide_self.is_checked();
                win32_ui::set_self_affinity(self.main, on);
                for w in [self.rules_win, self.settings_win].into_iter().flatten() {
                    win32_ui::set_self_affinity(w, on);
                }
                self.update_settings(|s| s.hide_self = on);
            }
            ID_WATCHDOG => {
                let on = self.chk_watchdog.is_checked();
                if on {
                    self.main.set_timer(TIMER_WATCHDOG, 1000);
                } else {
                    self.main.kill_timer(TIMER_WATCHDOG);
                }
                self.update_settings(|s| s.watchdog = on);
            }
            ID_AUTOREFRESH => {
                let on = self.chk_autorefresh.is_checked();
                self.update_settings(|s| s.auto_refresh = on);
                self.sync_refresh_timer();
            }
            ID_RULES_TOGGLE => {
                let on = self.chk_rules.is_checked();
                self.update_settings(|s| s.auto_hide_rules_enabled = on);
                self.sync_refresh_timer();
                self.attempted.0.clear();
                self.refresh();
            }
            ID_TRAY_RESTORE => self.restore(),
            ID_TRAY_UNHIDE_EXIT => {
                // No refresh before exit: the rules could hide a new window.
                self.unhide_all();
                if self.notice.is_none() {
                    self.main.close();
                } else {
                    self.refresh();
                    self.main.focus(); // some windows are still hidden: show why
                }
            }
            ID_TRAY_EXIT => self.main.close(),
            _ => {}
        }
    }
}

impl Handler for App {
    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Resize => self.layout(),
            Event::Command(id) => self.on_command(id),
            Event::ColumnClick(col) => self.on_column_click(col),
            Event::Timer(TIMER_WATCHDOG) => self.watchdog_tick(),
            Event::Timer(TIMER_REFRESH) => self.refresh_tick(),
            Event::Timer(TIMER_OVERLAY) => {
                self.main.kill_timer(TIMER_OVERLAY);
                self.overlay = None;
            }
            Event::Timer(_) => {}
            Event::RowMenu(clicked) => self.show_row_menu(clicked),
            Event::Hotkey => self.toggle_foreground(),
            Event::TrayLeft => self.restore(),
            Event::TrayRight => {
                let items = [
                    ("Restore", ID_TRAY_RESTORE),
                    ("Unhide All & Exit", ID_TRAY_UNHIDE_EXIT),
                    ("Exit", ID_TRAY_EXIT),
                ];
                win32_ui::show_popup(self.main, items, None);
            }
            Event::DpiChanged(dpi) => self.set_dpi(dpi),
            Event::TaskbarCreated => self.tray.add(),
            Event::Shortcut(_) | Event::RowDblClick(_) => {}
            Event::Destroy => {
                let _ = settings_ui::set_hotkey(self.main, None);
            }
        }
    }
}

fn cell_text(w: &WindowInfo, col: i32) -> Cow<'_, str> {
    match col {
        0 => w.title.as_str().into(),
        1 => w.name.as_str().into(),
        2 => w.display_pid.to_string().into(),
        3 => w.arch.label().into(),
        4 => w.status.label().into(),
        _ => format!("0x{:X}", w.hwnd as usize).into(),
    }
}

/// A regex that matches exactly `text`.
fn exact_pattern(text: &str) -> String {
    format!("^{}$", regex::escape(text))
}

/// Compare two windows on a column (text columns ignore ASCII case).
fn cmp_col(a: &WindowInfo, b: &WindowInfo, col: i32) -> Ordering {
    match col {
        0 => cmp_ignore_case(&a.title, &b.title),
        1 => cmp_ignore_case(&a.name, &b.name),
        2 => a.display_pid.cmp(&b.display_pid),
        3 => a.arch.label().cmp(b.arch.label()),
        4 => a.status.label().cmp(b.status.label()),
        _ => a.hwnd.cmp(&b.hwnd),
    }
}

fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    let fold = |c: u8| c.to_ascii_lowercase();
    a.bytes().map(fold).cmp(b.bytes().map(fold))
}

/// ASCII case only, like the sorting.
fn contains_ignore_case(text: &str, needle: &str) -> bool {
    needle.is_empty()
        || text
            .as_bytes()
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Register the main window class, create it and pump messages.
pub fn run() -> crate::ffi::WinResult<()> {
    let settings = Rc::new(RefCell::new(Settings::load()));
    let cfg = WindowCfg {
        class_name: "WinAffinMainWindow",
        title: "winaffin - Window Capture Privacy Utility",
        width: 980,
        height: 580,
        owner: None,
    };
    win32_ui::spawn(cfg, move |hwnd| App::new(hwnd, settings))?;
    win32_ui::pump();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hidden_rows_are_tinted() {
        assert_eq!(Tint::of(AffinityStatus::Excluded, true), Tint::Session);
        assert_eq!(Tint::of(AffinityStatus::Excluded, false), Tint::Hidden);
        // A window we hid that dropped the flag is visible again.
        assert_eq!(Tint::of(AffinityStatus::Normal, true), Tint::None);
        assert_eq!(Tint::of(AffinityStatus::Unknown, true), Tint::None);
    }

    #[test]
    fn text_compares_without_ascii_case() {
        assert_eq!(cmp_ignore_case("Edge", "edge"), Ordering::Equal);
        assert_eq!(cmp_ignore_case("chrome", "Edge"), Ordering::Less);
        assert_eq!(cmp_ignore_case("Edge 2", "edge"), Ordering::Greater);
        for (text, needle, found) in [
            ("Private Tab", "", true),
            ("Private Tab", "TE t", true),
            ("Tab", "table", false),
            ("Почта - Mail", "Почта - mAIL", true),
            ("", "x", false),
        ] {
            assert_eq!(contains_ignore_case(text, needle), found, "{text} / {needle}");
        }
    }

    // Rules used to re-hide a window right after the user unhid it.
    #[test]
    fn rules_leave_settled_windows_alone() {
        let (a, b) = (0x10 as HWND, 0x20 as HWND);
        let mut at = Attempts::default();
        assert!(at.due(a));
        at.settle(a);
        assert!(!at.due(a) && at.due(b));
        at.count(a);
        assert!(!at.due(a));

        for _ in 0..Attempts::MAX {
            assert!(at.due(b));
            at.count(b);
        }
        assert!(!at.due(b));

        // An edited rule is tried again, but not on windows the user unhid.
        at.forget_failures();
        assert!(at.due(b) && !at.due(a));
    }

    #[test]
    fn exact_patterns_match_only_their_text() {
        let title = r"C:\a+b (1) [x] | 100% #1 - Почта.*";
        let re = regex::Regex::new(&exact_pattern(title)).unwrap();
        assert!(re.is_match(title));
        assert!(!re.is_match(&format!("{title}!")) && !re.is_match(&format!("!{title}")));
    }
}
