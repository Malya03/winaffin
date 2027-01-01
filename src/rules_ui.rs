//! Regex auto-hide rules editor — a themed owned window, 100% safe Rust.
#![deny(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use regex::Regex;

use crate::settings::{AutoHideRule, RuleTarget, Settings};
use crate::theme;
use crate::win32_ui::{
    self, Button, CheckBox, ComboBox, Edit, Event, Font, Handler, Label, ListView, Theme, Wnd,
    WindowCfg, CHECK_H, CTRL_H, FONT_PT, GAP, MARGIN,
};

const ID_COMBO: u16 = 200;
const ID_PATTERN: u16 = 201;
const ID_ADD: u16 = 202;
const ID_TOGGLE: u16 = 203;
const ID_REMOVE: u16 = 204;
const ID_CLOSE: u16 = 2; // IDCANCEL, which Esc sends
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
    info: Label,
    settings: Rc<RefCell<Settings>>,
    font: Font,
    dpi: i32,
    dark: bool,
}

impl RulesDialog {
    fn new(win: Wnd, settings: Rc<RefCell<Settings>>, dark: bool) -> RulesDialog {
        let dpi = win32_ui::dpi_for(win);
        let font = Font::new(dpi, "Segoe UI", FONT_PT);
        // Created in Tab order.
        let combo = ComboBox::create(win, ID_COMBO);
        combo.add_item("Window");
        combo.add_item("Process");
        combo.select(0);
        let pattern = Edit::create(win, ID_PATTERN);
        let add_btn = Button::create_default(win, ID_ADD, "Add");
        let chk_auto =
            CheckBox::create(win, ID_AUTO_UNHIDE, "Auto-unhide when title stops matching");
        let list = ListView::create(win, ID_LIST);
        let toggle_btn = Button::create(win, ID_TOGGLE, "Toggle");
        let auto_btn = Button::create(win, ID_TOGGLE_AUTO, "Toggle Auto-Unhide");
        let remove_btn = Button::create(win, ID_REMOVE, "Remove");
        let close_btn = Button::create(win, ID_CLOSE, "Close");
        list.insert_column(0, "Enabled", scale(dpi, 86));
        list.insert_column(1, "Target", scale(dpi, 90));
        list.insert_column(2, "Auto-unhide", scale(dpi, 110));
        list.insert_column(3, "Pattern", scale(dpi, 300));
        let info = Label::create(win, "Enter a regex, pick a target, then Add.");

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
        dlg
    }

    fn set_dpi(&mut self, dpi: i32) {
        self.dpi = dpi;
        let font = Font::new(dpi, "Segoe UI", FONT_PT);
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
        self.win.apply_theme(self.dark);
        self.list.apply_theme(self.theme());
    }

    fn layout(&self) {
        let (w, h) = self.win.client_size();
        let px = |v| scale(self.dpi, v);
        let (m, gap, row_h, check_h) = (px(MARGIN), px(GAP), px(CTRL_H), px(CHECK_H));
        let button_w = |b: Button| b.width(&self.font, self.dpi);

        let combo_w = px(100);
        self.combo.wnd().move_to(m, m, combo_w, px(200)); // height of the drop-down
        self.combo.set_height(row_h);
        let pat_x = m + combo_w + gap;
        let add_x = w - m - button_w(self.add_btn);
        self.pattern.wnd().move_to(pat_x, m, add_x - gap - pat_x, row_h);
        self.add_btn.wnd().move_to(add_x, m, button_w(self.add_btn), row_h);
        let mut y = m + row_h + gap;

        self.chk_auto.wnd().move_to(m, y, self.chk_auto.width(&self.font, self.dpi), check_h);
        y += check_h + gap;
        self.info.wnd().move_to(m, y, w - 2 * m, check_h);
        y += check_h + gap;

        let by = h - m - row_h;
        self.list.wnd().move_to(m, y, w - 2 * m, by - m - y);
        self.fit_pattern();

        let mut x = m;
        for b in [self.toggle_btn, self.auto_btn, self.remove_btn] {
            b.wnd().move_to(x, by, button_w(b), row_h);
            x += button_w(b) + gap;
        }
        let close_w = button_w(self.close_btn);
        self.close_btn.wnd().move_to(w - m - close_w, by, close_w, row_h);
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
            self.info.set_text(&format!("Invalid regex: {e}").replace('\n', " "));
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
