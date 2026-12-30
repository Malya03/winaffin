//! Main application window logic — 100% safe Rust over the win32_ui toolkit.
//!
//! No `unsafe` here (enforced by the crate attribute below): every platform
//! touch goes through safe wrappers in win32_ui / theme / affinity / win_enum.
#![deny(unsafe_code)]

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};

use crate::affinity::{self, AffinityStatus};
use crate::rules_ui;
use crate::settings::{RuleTarget, Settings};
use crate::theme;
use crate::win32_ui::{
    self, Button, CheckBox, Edit, Event, Font, Handler, ImageList, ListView, SortOrder,
    StatusStrip, Theme, Wnd, WindowCfg,
};
use crate::win_enum::{self, WindowInfo};

const NCOLS: i32 = 6;

// Button ids.
const ID_HIDE: u16 = 110;
const ID_UNHIDE: u16 = 111;
const ID_HIDE_PROC: u16 = 112;
const ID_UNHIDE_ALL: u16 = 113;
const ID_REFRESH: u16 = 114;
const ID_RUNAS: u16 = 115;
const ID_HIDE_TRAY: u16 = 116;
const ID_RULES: u16 = 117;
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
const TIMER_AUTOREFRESH: u32 = 2;
const TIMER_RULES: u32 = 3;
const HOTKEY_TOGGLE: i32 = 1;

const BTN_LABELS: [(&str, u16); 8] = [
    ("Hide", ID_HIDE),
    ("Unhide", ID_UNHIDE),
    ("Hide Process", ID_HIDE_PROC),
    ("Unhide All", ID_UNHIDE_ALL),
    ("Refresh", ID_REFRESH),
    ("Run as Admin", ID_RUNAS),
    ("Hide to Tray", ID_HIDE_TRAY),
    ("Rules", ID_RULES),
];
const RULES_BTN_IDX: usize = 7;

fn scale(dpi: i32, v: i32) -> i32 {
    v * dpi / 96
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
    managed: Vec<(u32, HWND)>,
    attempted: HashSet<isize>,
    settings: Rc<RefCell<Settings>>,
    dpi: i32,
    dark: bool,
    _tray: win32_ui::TrayIcon,
}

impl App {
    fn new(main: Wnd, settings: Rc<RefCell<Settings>>) -> App {
        let dpi = win32_ui::dpi_for(main);
        let font = Font::new(dpi, "Segoe UI", 14);

        let search = Edit::create(main, ID_SEARCH);
        let list = ListView::create(main, ID_LIST);
        let status = StatusStrip::create(main, ID_STATUS);
        let buttons: Vec<Button> = BTN_LABELS
            .iter()
            .map(|&(txt, id)| Button::create(main, id, txt))
            .collect();
        let chk_hide_self = CheckBox::create(main, ID_HIDE_SELF, "Hide Self");
        let chk_watchdog = CheckBox::create(main, ID_WATCHDOG, "Watchdog");
        let chk_autorefresh = CheckBox::create(main, ID_AUTOREFRESH, "Auto-Refresh");
        let chk_rules = CheckBox::create(main, ID_RULES_TOGGLE, "Auto-Hide Rules");

        let cols = [
            ("Window", 240),
            ("Process", 130),
            ("PID", 60),
            ("Arch", 72),
            ("Status", 72),
            ("HWND", 110),
        ];
        for (i, &(name, w)) in cols.iter().enumerate() {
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
            managed: Vec::new(),
            attempted: HashSet::new(),
            settings,
            dpi,
            dark,
            _tray: tray,
        };

        for w in app.children() {
            w.set_font(&app.font);
        }
        app.search
            .configure(dpi, "Filter by window title or process...");
        app.chk_hide_self.set_checked(hide_self);
        app.chk_watchdog.set_checked(watchdog);
        app.chk_autorefresh.set_checked(autorefresh);
        app.chk_rules.set_checked(rules_on);

        app.apply_theme();
        app.refresh_sort_indicator(sort_col as i32, ascending);
        app.refresh();
        app.layout();

        main.register_hotkey(HOTKEY_TOGGLE, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'H' as u32);
        if hide_self {
            win32_ui::set_self_affinity(main, true);
        }
        if watchdog {
            main.set_timer(TIMER_WATCHDOG, 1000);
        }
        if autorefresh {
            main.set_timer(TIMER_AUTOREFRESH, 2000);
        }
        if rules_on {
            main.set_timer(TIMER_RULES, 1500);
        }
        app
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
        let theme = win32_ui::make_theme(self.dark);
        theme::apply_window(self.main.raw(), self.dark);
        self.main.set_class_bg(theme.bg);
        self.list.apply_theme(theme);
        self.search.wnd().set_cfd_theme(self.dark);
        self.main.invalidate();
        for w in self.children() {
            w.invalidate();
        }
    }

    fn layout(&self) {
        let (w, h) = self.main.client_size();
        let m = scale(self.dpi, 8);
        let gap = scale(self.dpi, 6);
        let bh = scale(self.dpi, 26);
        let ch = scale(self.dpi, 22);
        let sh = scale(self.dpi, 24);

        // Search edit: WS_EX_CLIENTEDGE themed border, full row height.
        let row_h = scale(self.dpi, 24);
        let mut y = m;
        self.search.wnd().move_to(m, y, w - 2 * m, row_h);
        y += row_h + m;

        // Buttons sized to their (possibly dynamic) label width.
        let btn_pad = scale(self.dpi, 24);
        let min_bw = scale(self.dpi, 60);
        let mut x = m;
        for b in &self.buttons {
            let bw = (win32_ui::text_width(&self.font, &b.wnd().text()) + btn_pad).max(min_bw);
            b.wnd().move_to(x, y, bw, bh);
            x += bw + gap;
        }
        y += bh + m;

        // Checkboxes sized to the square + label so nothing clips.
        let chk_lead = scale(self.dpi, 26); // left padding + square + gap
        let chk_pad = scale(self.dpi, 10);
        let mut x = m;
        for c in [
            self.chk_hide_self,
            self.chk_watchdog,
            self.chk_autorefresh,
            self.chk_rules,
        ] {
            let cw = chk_lead + win32_ui::text_width(&self.font, &c.wnd().text()) + chk_pad;
            c.wnd().move_to(x, y, cw, ch);
            x += cw + gap;
        }
        y += ch + m;

        let list_w = w - 2 * m;
        self.list.wnd().move_to(m, y, list_w, h - y - sh - m);
        self.status.wnd().move_to(0, h - sh, w, sh);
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
        let fixed = scale(self.dpi, 60 + 72 + 72 + 110); // PID+Arch+Status+HWND
        let avail = (cw - fixed).max(scale(self.dpi, 210));
        let win_w = (avail * 58 / 100).max(scale(self.dpi, 120));
        let proc_w = (avail - win_w).max(scale(self.dpi, 90));
        self.list.set_column_width(0, win_w);
        self.list.set_column_width(1, proc_w);
    }

    fn icon_for(&mut self, pid: u32, name: &str) -> i32 {
        if let Some(&idx) = self.icon_cache.get(name) {
            return idx;
        }
        let idx = self.imagelist.icon_index_for_pid(pid);
        self.icon_cache.insert(name.to_owned(), idx);
        idx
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

    fn capture_sel(&self) -> (Vec<HWND>, Option<HWND>, i32) {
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
        (sel, foc, self.list.top_index())
    }

    fn fill_and_restore(&mut self, sel: &[HWND], foc: Option<HWND>, top: i32) {
        self.compute_filtered();
        let order = self.filtered.clone();
        let icons: Vec<i32> = order
            .iter()
            .map(|&i| {
                let pid = self.windows[i].display_pid;
                let name = self.windows[i].name.clone();
                self.icon_for(pid, &name)
            })
            .collect();

        self.list.set_redraw(false);
        self.list.clear();
        for (row, &i) in order.iter().enumerate() {
            let w = &self.windows[i];
            let r = row as i32;
            self.list.insert_row(r, &w.title, icons[row], w.hwnd as isize);
            self.list.set_cell(r, 1, &w.name);
            self.list.set_cell(r, 2, &w.display_pid.to_string());
            self.list.set_cell(r, 3, w.arch.label());
            self.list.set_cell(r, 4, w.status.label());
            self.list.set_cell(r, 5, &format!("0x{:X}", w.hwnd as usize));
        }
        for (row, &i) in order.iter().enumerate() {
            let hw = self.windows[i].hwnd;
            let mut state = 0u32;
            if sel.contains(&hw) {
                state |= 0x0002; // LVIS_SELECTED
            }
            if foc == Some(hw) {
                state |= 0x0001; // LVIS_FOCUSED
            }
            if state == 0x0003 {
                self.list.select_and_focus(row);
            } else if state != 0 {
                self.list.set_item_state(row as isize, state, 0x0003);
            }
        }
        let count = self.list.item_count();
        if count > 0 {
            self.list.ensure_visible(count - 1);
            self.list.ensure_visible(top.clamp(0, count - 1));
        }
        self.list.set_redraw(true);
        self.list.wnd().invalidate();
        self.fit_columns(); // re-fit now the scrollbar state is known
        let (col, asc) = self.sort_state();
        self.refresh_sort_indicator(col, asc);
        self.update_status();
    }

    /// Re-enumerate, rebuild (preserving selection/scroll), then apply rules.
    fn refresh(&mut self) {
        let (sel, foc, top) = self.capture_sel();
        self.windows = win_enum::enumerate(self.main.raw());
        self.fill_and_restore(&sel, foc, top);
        self.apply_rules();
    }

    /// Rebuild after a filter/sort change (window set unchanged).
    fn rebuild(&mut self) {
        let (sel, foc, top) = self.capture_sel();
        self.fill_and_restore(&sel, foc, top);
    }

    fn update_status(&self) {
        let hidden = self
            .windows
            .iter()
            .filter(|w| w.status == AffinityStatus::Excluded)
            .count();
        self.status.set_text(&format!(
            "{} windows  |  {} hidden  |  {} shown",
            self.windows.len(),
            hidden,
            self.filtered.len()
        ));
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
        if !self.managed.iter().any(|&(p, h)| p == pid && h == hwnd) {
            self.managed.push((pid, hwnd));
        }
    }

    fn apply_selected(&mut self, exclude: bool) {
        for (pid, hwnd) in self.selected_targets() {
            if affinity::set_affinity(pid, hwnd, exclude).is_ok() {
                if exclude {
                    self.track(pid, hwnd);
                } else {
                    self.managed.retain(|&(p, h)| !(p == pid && h == hwnd));
                }
            }
        }
        if !exclude {
            self.attempted.clear();
        }
        self.refresh();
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
        for (pid, hwnd) in targets {
            if affinity::set_affinity(pid, hwnd, true).is_ok() {
                self.track(pid, hwnd);
            }
        }
        self.refresh();
    }

    fn unhide_all(&mut self) {
        let targets: Vec<(u32, HWND)> = self
            .windows
            .iter()
            .filter(|w| w.status == AffinityStatus::Excluded)
            .map(|w| (w.target_pid, w.hwnd))
            .chain(self.managed.iter().copied())
            .collect();
        for (pid, hwnd) in targets {
            let _ = affinity::set_affinity(pid, hwnd, false);
        }
        self.managed.clear();
        self.attempted.clear();
        self.refresh();
    }

    fn toggle_foreground(&mut self) {
        let Some((fw, pid)) = win32_ui::foreground_window() else {
            return;
        };
        if fw.raw() == self.main.raw() {
            return;
        }
        let (pid, exclude) = match self.windows.iter().find(|w| w.hwnd == fw.raw()) {
            Some(w) => (w.target_pid, w.status != AffinityStatus::Excluded),
            None => (pid, affinity::read_status(fw.raw()) != AffinityStatus::Excluded),
        };
        if affinity::set_affinity(pid, fw.raw(), exclude).is_ok() {
            if exclude {
                self.track(pid, fw.raw());
            } else {
                self.managed.retain(|&(_, h)| h != fw.raw());
            }
        }
        self.refresh();
    }

    fn watchdog_tick(&mut self) {
        for (pid, hwnd) in self.managed.clone() {
            if affinity::read_status(hwnd) != AffinityStatus::Excluded {
                let _ = affinity::set_affinity(pid, hwnd, true);
            }
        }
    }

    /// Hide newly-seen windows matching an enabled rule (once per window until
    /// Refresh/Unhide clears the attempt set, so elevated targets aren't spammed).
    fn apply_rules(&mut self) {
        if !self.settings.borrow().auto_hide_rules_enabled {
            return;
        }
        let candidates: Vec<(u32, HWND, String, String)> = self
            .windows
            .iter()
            .filter(|w| w.status == AffinityStatus::Normal)
            .map(|w| (w.target_pid, w.hwnd, w.title.clone(), w.name.clone()))
            .collect();

        let mut to_hide = Vec::new();
        {
            let mut s = self.settings.borrow_mut();
            for (pid, hwnd, title, name) in &candidates {
                if self.attempted.contains(&(*hwnd as isize)) {
                    continue;
                }
                let mut matched = false;
                for rule in s.rules.iter_mut().filter(|r| r.enabled) {
                    let hay = match rule.target {
                        RuleTarget::Window => title,
                        RuleTarget::Process => name,
                    };
                    if let Some(re) = rule.regex() {
                        if re.is_match(hay) {
                            matched = true;
                            break;
                        }
                    }
                }
                if matched {
                    to_hide.push((*pid, *hwnd));
                }
            }
        }
        if to_hide.is_empty() {
            return;
        }
        for (pid, hwnd) in to_hide {
            self.attempted.insert(hwnd as isize);
            if affinity::set_affinity(pid, hwnd, true).is_ok() {
                self.track(pid, hwnd);
            }
        }
        // Reflect the new hidden states (without recursing into apply_rules).
        let (sel, foc, top) = self.capture_sel();
        self.windows = win_enum::enumerate(self.main.raw());
        self.fill_and_restore(&sel, foc, top);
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
            ID_UNHIDE_ALL => self.unhide_all(),
            ID_REFRESH => {
                self.attempted.clear();
                self.refresh();
            }
            ID_RUNAS => win32_ui::run_as_admin(),
            ID_HIDE_TRAY => self.main.show(false),
            ID_RULES => {
                self.attempted.clear();
                rules_ui::open(self.main, self.settings.clone(), self.dark);
            }
            ID_HIDE_SELF => {
                let on = self.chk_hide_self.is_checked();
                win32_ui::set_self_affinity(self.main, on);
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
                if on {
                    self.main.set_timer(TIMER_AUTOREFRESH, 2000);
                } else {
                    self.main.kill_timer(TIMER_AUTOREFRESH);
                }
                self.set_toggle(|s, v| s.auto_refresh = v, on);
            }
            ID_RULES_TOGGLE => {
                let on = self.chk_rules.is_checked();
                if on {
                    self.main.set_timer(TIMER_RULES, 1500);
                } else {
                    self.main.kill_timer(TIMER_RULES);
                }
                self.set_toggle(|s, v| s.auto_hide_rules_enabled = v, on);
                self.attempted.clear();
                self.refresh();
            }
            ID_TRAY_RESTORE => self.main.focus(),
            ID_TRAY_UNHIDE_EXIT => {
                self.unhide_all();
                self.main.destroy();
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

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Resize => self.layout(),
            Event::Command(id) => self.on_command(id),
            Event::ColumnClick(col) => self.on_column_click(col),
            Event::Timer(TIMER_WATCHDOG) => self.watchdog_tick(),
            Event::Timer(TIMER_AUTOREFRESH) | Event::Timer(TIMER_RULES) => self.refresh(),
            Event::Timer(_) => {}
            Event::Hotkey => self.toggle_foreground(),
            Event::TrayLeft => self.main.focus(),
            Event::TrayRight => {
                let items = [
                    ("Restore", ID_TRAY_RESTORE),
                    ("Unhide All & Exit", ID_TRAY_UNHIDE_EXIT),
                    ("Exit", ID_TRAY_EXIT),
                ];
                if let Some(cmd) = win32_ui::show_popup(self.main, &items) {
                    self.on_command(cmd);
                }
            }
            Event::ThemeChanged => {
                self.dark = theme::system_is_dark();
                self.apply_theme();
            }
            Event::Close => {}
            Event::Destroy => {
                self.main.unregister_hotkey(HOTKEY_TOGGLE);
                self.settings.borrow().save();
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
    let s = settings.clone();
    win32_ui::spawn(cfg, move |hwnd| App::new(hwnd, s));
    win32_ui::pump();
    settings.borrow().save();
    Ok(())
}
