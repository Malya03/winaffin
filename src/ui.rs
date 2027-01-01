//! Main application window logic — 100% safe Rust over the win32_ui toolkit.
//!
//! No `unsafe` here (enforced by the crate attribute below): every platform
//! touch goes through safe wrappers in win32_ui / theme / affinity / win_enum.
#![deny(unsafe_code)]

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_TIMEOUT, HWND};

use crate::affinity::{self, AffinityStatus};
use crate::ffi::WinError;
use crate::overlay::{Outcome, Overlay};
use crate::rules_ui;
use crate::settings::{HotkeyFeedback, Settings};
use crate::settings_ui;
use crate::theme;
use crate::win32_ui::{
    self, Button, CheckBox, Edit, Event, Font, Handler, ImageList, ListView, SortOrder,
    StatusStrip, Theme, Wnd, WindowCfg, CHECK_H, CTRL_H, FONT_PT, GAP, MARGIN,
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

fn scale(dpi: i32, v: i32) -> i32 {
    v * dpi / 96
}

/// Row highlight: tells windows we hid from those hidden before or by others.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tint {
    None,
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
#[derive(PartialEq)]
struct Row {
    hwnd: HWND,
    icon: i32,
    tint: Tint,
    cells: [String; NCOLS as usize],
}

/// How often the rules tried to hide each window. Windows the user unhid are
/// settled, so the rules leave them alone until Refresh.
#[derive(Default)]
struct Attempts(HashMap<isize, u8>);

impl Attempts {
    const MAX: u8 = 3;

    fn due(&self, hwnd: HWND) -> bool {
        self.0.get(&(hwnd as isize)).is_none_or(|&n| n < Self::MAX)
    }
    fn count(&mut self, hwnd: HWND) {
        let n = self.0.entry(hwnd as isize).or_default();
        *n = n.saturating_add(1);
    }
    fn settle(&mut self, hwnd: HWND) {
        self.0.insert(hwnd as isize, Self::MAX);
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
    icon_cache: HashMap<String, i32>,
    windows: Vec<WindowInfo>,
    filtered: Vec<usize>,
    shown: Vec<Row>,
    managed: Vec<(u32, HWND)>,
    /// Windows we hid that are still hidden, for the row tint. `managed` also
    /// keeps those that dropped the flag, so the watchdog can hide them again.
    session_hidden: HashSet<isize>,
    /// Windows only an auto-unhide rule hid, never the user: the ones a rule may
    /// unhide. Always a subset of `managed`.
    rule_hidden: HashSet<isize>,
    attempted: Attempts,
    /// Last failure, shown in the status strip until the next user action.
    notice: Option<String>,
    rules_win: Option<Wnd>,
    settings_win: Option<Wnd>,
    /// Hotkey feedback on the screen, until TIMER_OVERLAY.
    overlay: Option<Overlay>,
    settings: Rc<RefCell<Settings>>,
    dpi: i32,
    dark: bool,
    tray: win32_ui::TrayIcon,
}

impl App {
    fn new(main: Wnd, settings: Rc<RefCell<Settings>>) -> App {
        let dpi = win32_ui::dpi_for(main);
        let font = Font::new(dpi, "Segoe UI", FONT_PT);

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

        let dark = theme::system_is_dark();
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
            settings_win: None,
            overlay: None,
            settings,
            dpi,
            dark,
            tray,
        };

        for w in app.children() {
            w.set_font(&app.font);
        }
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
                    app.rule_hidden.insert(hwnd as isize);
                }
            }
        }

        app.apply_theme();
        app.refresh_sort_indicator(sort_col as i32, ascending);
        app.refresh();
        app.layout();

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
        let font = Font::new(dpi, "Segoe UI", FONT_PT);
        for w in self.children() {
            w.set_font(&font);
        }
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

    fn children(&self) -> Vec<Wnd> {
        let mut v = vec![
            self.search.wnd(),
            self.list.wnd(),
            self.status.wnd(),
            self.chk_hide_self.wnd(),
            self.chk_watchdog.wnd(),
            self.chk_autorefresh.wnd(),
            self.chk_rules.wnd(),
        ];
        v.extend(self.buttons.iter().map(|b| b.wnd()));
        v
    }

    fn apply_theme(&self) {
        self.main.apply_theme(self.dark);
        self.list.apply_theme(self.theme());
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

    fn refresh_sort_indicator(&self, col: i32, ascending: bool) {
        self.list.set_sort_indicator(
            col,
            if ascending {
                SortOrder::Ascending
            } else {
                SortOrder::Descending
            },
        );
    }

    fn compute_filtered(&mut self) {
        let needle = self.search.text().to_ascii_lowercase();
        let (col, ascending) = self.sort_state();
        self.filtered.clear();
        for (i, w) in self.windows.iter().enumerate() {
            if needle.is_empty()
                || w.name.to_ascii_lowercase().contains(&needle)
                || w.title.to_ascii_lowercase().contains(&needle)
            {
                self.filtered.push(i);
            }
        }
        let win = &self.windows;
        self.filtered.sort_by(|&a, &b| {
            let o = cmp_col(&win[a], &win[b], col);
            if ascending { o } else { o.reverse() }
        });
    }

    fn capture_sel(&self) -> (Vec<HWND>, Option<HWND>) {
        let sel = self
            .list
            .selected_indices()
            .into_iter()
            .filter_map(|r| self.filtered.get(r).copied())
            .map(|i| self.windows[i].hwnd)
            .collect();
        let foc = self
            .list
            .focused_index()
            .and_then(|r| self.filtered.get(r).copied())
            .map(|i| self.windows[i].hwnd);
        (sel, foc)
    }

    /// Bring the list in line with `windows`, touching only cells that differ so
    /// the periodic refresh neither flickers nor moves the scroll position.
    fn fill_and_restore(&mut self, sel: &[HWND], foc: Option<HWND>) {
        self.compute_filtered();
        let (windows, icons, imagelist) = (&self.windows, &mut self.icon_cache, &self.imagelist);
        let session = &self.session_hidden;
        let rows: Vec<Row> = self
            .filtered
            .iter()
            .map(|&i| {
                let w = &windows[i];
                let icon = match icons.get(&w.name) {
                    Some(&idx) => idx,
                    None => {
                        let idx = imagelist.icon_index_for_pid(w.display_pid);
                        icons.insert(w.name.clone(), idx);
                        idx
                    }
                };
                Row {
                    hwnd: w.hwnd,
                    icon,
                    tint: Tint::of(w.status, session.contains(&(w.hwnd as isize))),
                    cells: [
                        w.title.clone(),
                        w.name.clone(),
                        w.display_pid.to_string(),
                        w.arch.label().to_owned(),
                        w.status.label().to_owned(),
                        format!("0x{:X}", w.hwnd as usize),
                    ],
                }
            })
            .collect();

        if rows != self.shown {
            for (r, row) in rows.iter().enumerate() {
                let old = self.shown.get(r);
                if old.is_none() {
                    self.list.insert_row(r as i32, &row.cells[0]);
                }
                if old.is_none_or(|o| o.icon != row.icon) {
                    self.list.set_icon(r as i32, row.icon);
                }
                for (c, text) in row.cells.iter().enumerate() {
                    if old.is_none_or(|o| o.cells[c] != *text) {
                        self.list.set_cell(r as i32, c as i32, text);
                    }
                }
            }
            for r in (rows.len()..self.shown.len()).rev() {
                self.list.delete_row(r as i32);
            }
            // Selection belongs to row numbers: move it along with its windows.
            if !rows.iter().map(|r| r.hwnd).eq(self.shown.iter().map(|r| r.hwnd)) {
                for (r, row) in rows.iter().enumerate() {
                    self.list
                        .set_selection(r, sel.contains(&row.hwnd), foc == Some(row.hwnd));
                }
            }
            let old = std::mem::replace(&mut self.shown, rows);
            for (r, row) in self.shown.iter().enumerate() {
                if old.get(r).is_none_or(|o| o.tint != row.tint) {
                    self.list.redraw_row(r);
                }
            }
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

    fn reload(&mut self) {
        let (sel, foc) = self.capture_sel();
        self.windows = win_enum::enumerate(self.main.raw());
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
            .retain(|&(pid, hwnd)| win_enum::target_pid(hwnd) == Some(pid));
        self.attempted.0.retain(|&h, _| Wnd(h as HWND).is_alive());
        // Closed windows read as Unknown, so this drops them too.
        self.session_hidden
            .retain(|&h| affinity::read_status(h as HWND) == AffinityStatus::Excluded);
        let managed = &self.managed;
        self.rule_hidden
            .retain(|&h| managed.iter().any(|&(_, m)| m as isize == h));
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

    fn selected_targets(&self) -> Vec<(u32, HWND)> {
        self.list
            .selected_indices()
            .into_iter()
            .filter_map(|r| self.filtered.get(r).copied())
            .map(|i| (self.windows[i].target_pid, self.windows[i].hwnd))
            .collect()
    }

    fn track(&mut self, pid: u32, hwnd: HWND) {
        self.session_hidden.insert(hwnd as isize);
        if !self.managed.iter().any(|&(p, h)| p == pid && h == hwnd) {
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
                    self.session_hidden.remove(&(hwnd as isize));
                    self.rule_hidden.remove(&(hwnd as isize));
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
        for &(_, hwnd) in targets {
            self.rule_hidden.remove(&(hwnd as isize));
        }
        self.notice = self.set_all(targets, exclude);
        self.refresh();
    }

    fn apply_selected(&mut self, exclude: bool) {
        self.set_by_user(&self.selected_targets(), exclude);
    }

    fn hide_process(&mut self) {
        let pids: Vec<u32> = self
            .selected_targets()
            .iter()
            .filter_map(|&(_, hwnd)| self.windows.iter().find(|w| w.hwnd == hwnd).map(|w| w.display_pid))
            .collect();
        let targets: Vec<(u32, HWND)> = self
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
        let (outcome, message) = match (hidden == exclude, hidden) {
            (true, true) => (Outcome::Hidden, "HIDDEN FROM CAPTURE"),
            (true, false) => (Outcome::Visible, "VISIBLE IN CAPTURE"),
            (false, _) => (Outcome::Failed, self.notice.as_deref().unwrap_or("Could not change the window")),
        };
        let mode = self.settings.borrow().hotkey_feedback;
        let ms = match mode {
            HotkeyFeedback::Toast => {
                let name = win_enum::display_name(target.raw()).unwrap_or_default();
                self.overlay =
                    Overlay::toast(target, outcome, name, message.to_owned(), self.dark);
                1300
            }
            HotkeyFeedback::Border => {
                self.overlay = Overlay::border(target, outcome);
                800
            }
            HotkeyFeedback::Off => return,
        };
        self.main.set_timer(TIMER_OVERLAY, ms);
    }

    /// The row actions of the top buttons. Right-clicking outside the selection
    /// moves it to that row first.
    fn show_row_menu(&self, clicked: Option<usize>) {
        let selected = self.list.selected_indices();
        let at = match clicked {
            Some(row) => {
                if !selected.contains(&row) {
                    self.list.select_only(row);
                }
                None
            }
            None => {
                let focused = self.list.focused_index().filter(|r| selected.contains(r));
                let Some(row) = focused.or(selected.first().copied()) else {
                    return;
                };
                Some(self.list.menu_point(row))
            }
        };
        win32_ui::show_popup(self.main, &BTN_LABELS[..ROW_ACTIONS], at);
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
        if !self.settings.borrow().auto_hide_rules_enabled {
            return;
        }
        let (mut hide, mut unhide, mut auto) = (Vec::new(), Vec::new(), Vec::new());
        {
            let mut s = self.settings.borrow_mut();
            for w in &self.windows {
                let target = (w.target_pid, w.hwnd);
                let can_hide = w.status == AffinityStatus::Normal && self.attempted.due(w.hwnd);
                let by_rule = self.rule_hidden.contains(&(w.hwnd as isize));
                if !can_hide && !by_rule {
                    continue;
                }
                match s.rule_match(&w.title, &w.name) {
                    Some(auto_unhide) if can_hide => {
                        hide.push(target);
                        // One in `managed` was hidden by the user or another rule
                        // and only dropped the flag: it stays theirs.
                        if auto_unhide && !self.managed.contains(&target) {
                            auto.push(w.hwnd as isize);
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
            self.rule_hidden.remove(&(t.1 as isize));
            if !self.managed.contains(t) {
                // Not the user's doing, so hide it again when its title matches again.
                self.attempted.0.remove(&(t.1 as isize));
            }
        }
        // Reflect the new hidden states (without recursing into apply_rules).
        self.reload();
    }

    fn on_column_click(&mut self, col: i32) {
        if col < 0 || col >= NCOLS {
            return;
        }
        {
            let mut s = self.settings.borrow_mut();
            if s.sort_column == col as usize {
                s.sort_ascending = !s.sort_ascending;
            } else {
                s.sort_column = col as usize;
                s.sort_ascending = true;
            }
        }
        self.settings.borrow().save();
        let (col, ascending) = self.sort_state();
        self.refresh_sort_indicator(col, ascending);
        self.rebuild();
    }

    fn set_toggle(&self, field: impl FnOnce(&mut Settings, bool), checked: bool) {
        {
            let mut s = self.settings.borrow_mut();
            field(&mut s, checked);
        }
        self.settings.borrow().save();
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
                self.refresh();
            }
            ID_RUNAS => {
                // The new copy takes over the hotkey and the windows we hid.
                let _ = settings_ui::set_hotkey(self.main, None);
                let hidden: Vec<String> = self
                    .managed
                    .iter()
                    .map(|&(_, hwnd)| {
                        let by_rule = self.rule_hidden.contains(&(hwnd as isize));
                        format!("{}{}", if by_rule { "r" } else { "" }, hwnd as usize)
                    })
                    .collect();
                if win32_ui::run_as_admin(&hidden.join(" ")) {
                    self.main.destroy();
                } else {
                    self.register_hotkey();
                }
            }
            ID_HIDE_TRAY => self.main.show(false),
            ID_RULES => {
                if let Some(w) = self.rules_win.filter(|w| w.is_alive()) {
                    w.focus();
                } else {
                    self.rules_win =
                        Some(rules_ui::open(self.main, self.settings.clone(), self.dark));
                }
            }
            ID_SETTINGS => {
                if let Some(w) = self.settings_win.filter(|w| w.is_alive()) {
                    w.focus();
                } else {
                    self.settings_win =
                        Some(settings_ui::open(self.main, self.settings.clone(), self.dark));
                }
            }
            ID_HIDE_SELF => {
                let on = self.chk_hide_self.is_checked();
                win32_ui::set_self_affinity(self.main, on);
                for w in [self.rules_win, self.settings_win].into_iter().flatten() {
                    win32_ui::set_self_affinity(w, on);
                }
                self.set_toggle(|s, v| s.hide_self = v, on);
            }
            ID_WATCHDOG => {
                let on = self.chk_watchdog.is_checked();
                if on {
                    self.main.set_timer(TIMER_WATCHDOG, 1000);
                } else {
                    self.main.kill_timer(TIMER_WATCHDOG);
                }
                self.set_toggle(|s, v| s.watchdog = v, on);
            }
            ID_AUTOREFRESH => {
                let on = self.chk_autorefresh.is_checked();
                self.set_toggle(|s, v| s.auto_refresh = v, on);
                self.sync_refresh_timer();
            }
            ID_RULES_TOGGLE => {
                let on = self.chk_rules.is_checked();
                self.set_toggle(|s, v| s.auto_hide_rules_enabled = v, on);
                self.sync_refresh_timer();
                self.attempted.0.clear();
                self.refresh();
            }
            ID_TRAY_RESTORE => self.main.focus(),
            ID_TRAY_UNHIDE_EXIT => {
                // No refresh before exit: the rules could hide a new window.
                self.unhide_all();
                if self.notice.is_none() {
                    self.main.destroy();
                } else {
                    self.refresh();
                    self.main.focus(); // some windows are still hidden: show why
                }
            }
            ID_TRAY_EXIT => self.main.destroy(),
            _ => {}
        }
    }
}

impl Handler for App {
    fn theme(&self) -> Theme {
        win32_ui::make_theme(self.dark)
    }

    fn row_colors(&self, row: usize) -> (u32, u32) {
        let theme = self.theme();
        let s = self.settings.borrow();
        let custom = if self.dark { s.dark_row_colors } else { s.light_row_colors };
        let bg = match self.shown.get(row).map(|r| r.tint) {
            Some(Tint::Hidden) => custom.hidden.map_or(theme.hidden_bg, |c| c.0),
            Some(Tint::Session) => custom.session.map_or(theme.session_bg, |c| c.0),
            _ => theme.ctrl_bg,
        };
        (bg, theme::readable_text(bg, theme.text))
    }

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Resize => self.layout(),
            Event::Command(id) => self.on_command(id),
            Event::ColumnClick(col) => self.on_column_click(col),
            Event::Timer(TIMER_WATCHDOG) => self.watchdog_tick(),
            Event::Timer(TIMER_REFRESH) => self.refresh(),
            Event::Timer(TIMER_OVERLAY) => {
                self.main.kill_timer(TIMER_OVERLAY);
                self.overlay = None;
            }
            Event::Timer(_) => {}
            Event::RowMenu(row) => self.show_row_menu(row),
            Event::Hotkey => self.toggle_foreground(),
            Event::TrayLeft => self.main.focus(),
            Event::TrayRight => {
                let items = [
                    ("Restore", ID_TRAY_RESTORE),
                    ("Unhide All & Exit", ID_TRAY_UNHIDE_EXIT),
                    ("Exit", ID_TRAY_EXIT),
                ];
                win32_ui::show_popup(self.main, &items, None);
            }
            Event::ThemeChanged => {
                self.dark = theme::system_is_dark();
                self.apply_theme();
            }
            Event::DpiChanged(dpi) => self.set_dpi(dpi),
            Event::TaskbarCreated => self.tray.add(),
            Event::Shortcut(_) => {}
            Event::Destroy => {
                let _ = settings_ui::set_hotkey(self.main, None);
            }
        }
    }
}

/// Compare two windows on a column (text columns case-insensitive).
fn cmp_col(a: &WindowInfo, b: &WindowInfo, col: i32) -> Ordering {
    match col {
        0 => a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()),
        1 => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
        2 => a.display_pid.cmp(&b.display_pid),
        3 => a.arch.label().cmp(b.arch.label()),
        4 => a.status.label().cmp(b.status.label()),
        5 => (a.hwnd as usize).cmp(&(b.hwnd as usize)),
        _ => Ordering::Equal,
    }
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
    win32_ui::spawn(cfg, move |hwnd| App::new(hwnd, settings));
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
    }
}
