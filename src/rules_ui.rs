//! Regex auto-hide rules editor — a themed owned window, 100% safe Rust.
#![deny(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use regex::Regex;

use crate::settings::{AutoHideRule, RuleTarget, Settings};
use crate::theme;
use crate::win32_ui::{
    self, Button, CheckBox, ComboBox, Edit, Event, Font, Handler, ListView, StatusStrip, Theme, Wnd,
    WindowCfg,
};

const ID_COMBO: u16 = 200;
const ID_PATTERN: u16 = 201;
const ID_ADD: u16 = 202;
const ID_TOGGLE: u16 = 203;
const ID_REMOVE: u16 = 204;
const ID_CLOSE: u16 = 205;
const ID_LIST: u16 = 206;
const ID_AUTO_UNHIDE: u16 = 207;
const ID_TOGGLE_AUTO: u16 = 208;

const PATTERN_CUE: &str = "Regex pattern, e.g. ^Private";

fn scale(dpi: i32, v: i32) -> i32 {
    v * dpi / 96
}

struct RulesDialog {
    win: Wnd,
    combo: ComboBox,
    pattern: Edit,
    add_btn: Button,
    chk_auto: CheckBox,
    toggle_btn: Button,
    auto_btn: Button,
    remove_btn: Button,
    close_btn: Button,
    list: ListView,
    info: StatusStrip,
    settings: Rc<RefCell<Settings>>,
    font: Font,
    dpi: i32,
    dark: bool,
}

impl RulesDialog {
    fn new(win: Wnd, settings: Rc<RefCell<Settings>>, dark: bool) -> RulesDialog {
        let dpi = win32_ui::dpi_for(win);
        let font = Font::new(dpi, "Segoe UI", 14);
        let combo = ComboBox::create(win, ID_COMBO);
        combo.add_item("Window");
        combo.add_item("Process");
        combo.select(0);
        let pattern = Edit::create(win, ID_PATTERN);
        let add_btn = Button::create(win, ID_ADD, "Add");
        let chk_auto =
            CheckBox::create(win, ID_AUTO_UNHIDE, "Auto-unhide when title stops matching");
        let toggle_btn = Button::create(win, ID_TOGGLE, "Toggle");
        let auto_btn = Button::create(win, ID_TOGGLE_AUTO, "Toggle Auto-Unhide");
        let remove_btn = Button::create(win, ID_REMOVE, "Remove");
        let close_btn = Button::create(win, ID_CLOSE, "Close");
        let list = ListView::create(win, ID_LIST);
        list.insert_column(0, "Enabled", scale(dpi, 86));
        list.insert_column(1, "Target", scale(dpi, 90));
        list.insert_column(2, "Auto-unhide", scale(dpi, 110));
        list.insert_column(3, "Pattern", scale(dpi, 300));
        let info = StatusStrip::create(win, 0);

        if settings.borrow().hide_self {
            win32_ui::set_self_affinity(win, true);
        }
        let dlg = RulesDialog {
            win,
            combo,
            pattern,
            add_btn,
            chk_auto,
            toggle_btn,
            auto_btn,
            remove_btn,
            close_btn,
            list,
            info,
            settings,
            font,
            dpi,
            dark,
        };
        for w in dlg.children() {
            w.set_font(&dlg.font);
        }
        dlg.pattern.configure(dpi, PATTERN_CUE);
        dlg.apply_theme();
        dlg.populate();
        dlg.layout();
        dlg.info.set_text("Enter a regex, pick a target, then Add.");
        dlg
    }

    fn set_dpi(&mut self, dpi: i32) {
        self.dpi = dpi;
        let font = Font::new(dpi, "Segoe UI", 14);
        for w in self.children() {
            w.set_font(&font);
        }
        self.font = font;
        self.pattern.configure(dpi, PATTERN_CUE);
        self.layout();
    }

    fn children(&self) -> Vec<Wnd> {
        vec![
            self.combo.wnd(),
            self.pattern.wnd(),
            self.add_btn.wnd(),
            self.chk_auto.wnd(),
            self.toggle_btn.wnd(),
            self.auto_btn.wnd(),
            self.remove_btn.wnd(),
            self.close_btn.wnd(),
            self.list.wnd(),
            self.info.wnd(),
        ]
    }

    fn apply_theme(&self) {
        let theme = win32_ui::make_theme(self.dark);
        theme::apply_window(self.win.raw(), self.dark);
        self.win.set_class_bg(theme.bg);
        self.list.apply_theme(theme, self.dark);
        self.combo.apply_theme(self.dark);
        self.pattern.wnd().set_cfd_theme(self.dark);
        self.win.invalidate();
        for w in self.children() {
            w.invalidate();
        }
    }

    fn layout(&self) {
        let (w, h) = self.win.client_size();
        let m = scale(self.dpi, 8);
        let gap = scale(self.dpi, 6);
        let combo_w = scale(self.dpi, 110);
        let add_w = scale(self.dpi, 70);

        let row_y = m;
        self.combo.wnd().move_to(m, row_y, combo_w, scale(self.dpi, 200));
        // ComboBox, Pattern edit and Add button share one top edge and height
        // (the ComboBox's auto-sized field height); the edit's WS_EX_CLIENTEDGE
        // themed border then lines up with the ComboBox border.
        let row_h = self
            .combo
            .wnd()
            .window_height()
            .clamp(scale(self.dpi, 20), scale(self.dpi, 32));
        let pat_x = m + combo_w + gap;
        let pat_w = w - pat_x - add_w - 2 * gap - m;
        self.pattern.wnd().move_to(pat_x, row_y, pat_w, row_h);
        self.add_btn.wnd().move_to(w - m - add_w, row_y, add_w, row_h);
        let mut y = row_y + row_h + gap;

        self.chk_auto.wnd().move_to(m, y, w - 2 * m, scale(self.dpi, 22));
        y += scale(self.dpi, 22) + gap;

        let info_h = scale(self.dpi, 20);
        self.info.wnd().move_to(0, y, w, info_h);
        y += info_h + m;

        let btn_h = scale(self.dpi, 26);
        let list_bottom = h - m - btn_h - m;
        self.list.wnd().move_to(m, y, w - 2 * m, list_bottom - y);
        self.fit_pattern();

        let bw = scale(self.dpi, 90);
        let by = h - m - btn_h;
        self.toggle_btn.wnd().move_to(m, by, bw, btn_h);
        let auto_x = m + bw + gap;
        let auto_w = win32_ui::text_width(&self.font, &self.auto_btn.wnd().text()) + scale(self.dpi, 24);
        self.auto_btn.wnd().move_to(auto_x, by, auto_w, btn_h);
        self.remove_btn.wnd().move_to(auto_x + auto_w + gap, by, bw, btn_h);
        self.close_btn.wnd().move_to(w - m - bw, by, bw, btn_h);
    }

    /// Fit the Pattern column to the list's own client width (excludes the
    /// vertical scrollbar when shown).
    fn fit_pattern(&self) {
        let cw = self.list.client_width();
        if cw <= 0 {
            return;
        }
        self.list.set_column_width(0, scale(self.dpi, 86));
        self.list.set_column_width(1, scale(self.dpi, 90));
        self.list.set_column_width(2, scale(self.dpi, 110));
        let fixed = scale(self.dpi, 86 + 90 + 110);
        let pat_w = (cw - fixed).max(scale(self.dpi, 160));
        self.list.set_column_width(3, pat_w);
    }

    fn populate(&self) {
        self.list.set_redraw(false);
        self.list.clear();
        let s = self.settings.borrow();
        for (i, rule) in s.rules.iter().enumerate() {
            let r = i as i32;
            self.list
                .insert_row(r, if rule.enabled { "Yes" } else { "No" });
            self.list.set_cell(r, 1, rule.target.label());
            let auto = match rule.target {
                RuleTarget::Window if rule.auto_unhide => "Yes",
                RuleTarget::Window => "No",
                RuleTarget::Process => "-",
            };
            self.list.set_cell(r, 2, auto);
            self.list.set_cell(r, 3, &rule.pattern);
        }
        self.list.set_redraw(true);
        self.list.wnd().invalidate();
        self.fit_pattern();
    }

    fn selected(&self) -> Option<usize> {
        self.list.selected_indices().first().copied()
    }

    fn target(&self) -> RuleTarget {
        if self.combo.selected() == 1 {
            RuleTarget::Process
        } else {
            RuleTarget::Window
        }
    }

    /// Only a title can stop matching, so Process rules have no auto-unhide.
    fn on_target(&self) {
        let window = self.target() == RuleTarget::Window;
        if !window {
            self.chk_auto.set_checked(false);
        }
        self.chk_auto.wnd().enable(window);
    }

    fn on_toggle_auto(&self) {
        let Some(i) = self.selected() else {
            self.info.set_text("Select a rule first.");
            return;
        };
        {
            let mut s = self.settings.borrow_mut();
            let Some(rule) = s.rules.get_mut(i) else { return };
            if rule.target == RuleTarget::Process {
                self.info.set_text("Only Window rules can auto-unhide.");
                return;
            }
            rule.auto_unhide = !rule.auto_unhide;
        }
        self.settings.borrow().save();
        self.populate();
        self.list.set_selection(i, true, true);
    }

    fn on_add(&self) {
        let pat = self.pattern.text();
        if pat.is_empty() {
            self.info.set_text("Pattern is empty.");
            return;
        }
        if let Err(e) = Regex::new(&pat) {
            self.info.set_text(&format!("Invalid regex: {e}"));
            return;
        }
        self.settings
            .borrow_mut()
            .rules
            .push(AutoHideRule::new(self.target(), pat, self.chk_auto.is_checked()));
        self.settings.borrow().save();
        self.pattern.set_text("");
        self.populate();
        self.info.set_text("Rule added.");
    }

    fn on_toggle(&self) {
        if let Some(i) = self.selected() {
            {
                let mut s = self.settings.borrow_mut();
                if let Some(rule) = s.rules.get_mut(i) {
                    rule.enabled = !rule.enabled;
                }
            }
            self.settings.borrow().save();
            self.populate();
        }
    }

    fn on_remove(&self) {
        if let Some(i) = self.selected() {
            {
                let mut s = self.settings.borrow_mut();
                if i < s.rules.len() {
                    s.rules.remove(i);
                }
            }
            self.settings.borrow().save();
            self.populate();
            self.info.set_text("Rule removed.");
        }
    }
}

impl Handler for RulesDialog {
    fn theme(&self) -> Theme {
        win32_ui::make_theme(self.dark)
    }

    fn quits_app_on_close(&self) -> bool {
        false
    }

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Resize => self.layout(),
            Event::Command(ID_ADD) => self.on_add(),
            Event::Command(ID_COMBO) => self.on_target(),
            Event::Command(ID_TOGGLE) => self.on_toggle(),
            Event::Command(ID_TOGGLE_AUTO) => self.on_toggle_auto(),
            Event::Command(ID_REMOVE) => self.on_remove(),
            Event::Command(ID_CLOSE) => self.win.destroy(),
            Event::ThemeChanged => {
                self.dark = theme::system_is_dark();
                self.apply_theme();
            }
            Event::DpiChanged(dpi) => self.set_dpi(dpi),
            _ => {}
        }
    }
}

/// Open the modeless rules editor owned by `owner`.
pub fn open(owner: Wnd, settings: Rc<RefCell<Settings>>, dark: bool) -> Wnd {
    let cfg = WindowCfg {
        class_name: "WinAffinRulesWindow",
        title: "Auto-Hide Rules",
        width: 600,
        height: 450,
        owner: Some(owner),
    };
    win32_ui::spawn(cfg, move |hwnd| RulesDialog::new(hwnd, settings, dark))
}
