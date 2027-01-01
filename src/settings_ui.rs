//! Settings window: the global hotkey and the hidden-row colors, 100% safe Rust.
#![deny(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use windows_sys::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED;

use crate::ffi::WinResult;
use crate::settings::{Color, Hotkey, HotkeyFeedback, Settings};
use crate::theme;
use crate::win32_ui::{
    self, Button, ComboBox, Edit, Event, Font, Handler, HotkeyBox, Label, Swatch, Theme, Wnd, WindowCfg,
    CTRL_H, FONT_PT, GAP, MARGIN,
};

// Enter and Esc arrive as IDOK (1) and IDCANCEL (2).
const ID_SAVE: u16 = 1;
const ID_CANCEL: u16 = 2;
const ID_APPLY: u16 = 300;
const ID_HOTKEY: u16 = 301;
const ID_HOTKEY_DEFAULT: u16 = 302;
const ID_HOTKEY_CLEAR: u16 = 303;
const ID_COLORS_DEFAULT: u16 = 304;
const ID_FEEDBACK: u16 = 305;
const ID_EDIT: u16 = 310; // + row
const ID_PICK: u16 = 320; // + row

const HOTKEY_TOGGLE: i32 = 1;

/// (dark theme, label) of each color row.
const ROWS: [(bool, &str); 4] = [
    (true, "Hidden (external)"),
    (true, "Hidden (current session)"),
    (false, "Hidden (external)"),
    (false, "Hidden (current session)"),
];
const HINT: &str = "Click the shortcut to change it. Colors are #RRGGBB.";

fn scale(dpi: i32, v: i32) -> i32 {
    v * dpi / 96
}

fn hotkey_text(h: Option<Hotkey>) -> String {
    h.map_or_else(|| "Disabled".to_owned(), |h| h.to_string())
}

/// Replace the toggle hotkey registered on the main window; None removes it.
pub fn set_hotkey(main: Wnd, hotkey: Option<Hotkey>) -> WinResult<()> {
    main.unregister_hotkey(HOTKEY_TOGGLE);
    hotkey.map_or(Ok(()), |h| main.register_hotkey(HOTKEY_TOGGLE, h.mods(), h.vk()))
}

/// set_hotkey with a message for the user on failure.
pub fn try_hotkey(main: Wnd, hotkey: Option<Hotkey>) -> Result<(), String> {
    set_hotkey(main, hotkey).map_err(|e| {
        let name = hotkey_text(hotkey);
        if e.0 == ERROR_HOTKEY_ALREADY_REGISTERED {
            format!("{name} is already used by another program")
        } else {
            format!("Could not register {name}: {e}")
        }
    })
}

fn default_color(row: usize) -> u32 {
    let p = theme::palette(ROWS[row].0);
    if row % 2 == 0 { p.hidden_bg } else { p.session_bg }
}

struct ColorRow {
    label: Label,
    swatch: Swatch,
    edit: Edit,
    pick: Button,
}

impl ColorRow {
    fn color(&self) -> Option<Color> {
        self.edit.text().parse().ok()
    }
}

struct SettingsDialog {
    win: Wnd,
    main: Wnd,
    hotkey_label: Label,
    hotkey_box: HotkeyBox,
    hotkey_default: Button,
    hotkey_clear: Button,
    feedback_label: Label,
    feedback: ComboBox,
    dark_label: Label,
    light_label: Label,
    rows: [ColorRow; 4],
    colors_default: Button,
    info: Label,
    save_btn: Button,
    apply_btn: Button,
    cancel_btn: Button,
    settings: Rc<RefCell<Settings>>,
    /// Shown in the box, not in use until Save or Apply.
    hotkey: Option<Hotkey>,
    /// The hotkey is off meanwhile, so that pressing it can be captured.
    capturing: bool,
    font: Font,
    dpi: i32,
    dark: bool,
}

impl SettingsDialog {
    fn new(win: Wnd, main: Wnd, settings: Rc<RefCell<Settings>>, dark: bool) -> SettingsDialog {
        let dpi = win32_ui::dpi_for(win);
        let s = settings.borrow();
        let custom = [
            s.dark_row_colors.hidden,
            s.dark_row_colors.session,
            s.light_row_colors.hidden,
            s.light_row_colors.session,
        ];
        let (hotkey, shown) = (s.hotkey, s.hotkey_feedback);
        if s.hide_self {
            win32_ui::set_self_affinity(win, true);
        }
        drop(s);

        // Created in Tab order.
        let hotkey_label = Label::create(win, "Hide / unhide active window:");
        let hotkey_box = HotkeyBox::create(win, ID_HOTKEY);
        let reset = format!("Reset Default ({})", Hotkey::DEFAULT);
        let hotkey_default = Button::create(win, ID_HOTKEY_DEFAULT, &reset);
        let hotkey_clear = Button::create(win, ID_HOTKEY_CLEAR, "Clear (Disabled)");
        let feedback_label = Label::create(win, "Hotkey feedback:");
        let feedback = ComboBox::create(win, ID_FEEDBACK);
        for (i, (value, label)) in HotkeyFeedback::ALL.into_iter().enumerate() {
            feedback.add_item(label);
            if value == shown {
                feedback.select(i);
            }
        }
        let dark_label = Label::create(win, "Row colors in the dark theme:");
        let light_label = Label::create(win, "Row colors in the light theme:");
        let rows = std::array::from_fn(|i| {
            let color = custom[i].unwrap_or(Color(default_color(i)));
            let row = ColorRow {
                label: Label::create(win, ROWS[i].1),
                swatch: Swatch::create(win),
                edit: Edit::create(win, ID_EDIT + i as u16),
                pick: Button::create(win, ID_PICK + i as u16, "Pick..."),
            };
            row.edit.set_text(&color.to_string());
            row.swatch.set_color(color.0);
            row
        });
        let dlg = SettingsDialog {
            win,
            main,
            hotkey_label,
            hotkey_box,
            hotkey_default,
            hotkey_clear,
            feedback_label,
            feedback,
            dark_label,
            light_label,
            rows,
            colors_default: Button::create(win, ID_COLORS_DEFAULT, "Reset Defaults"),
            info: Label::create(win, HINT),
            save_btn: Button::create_default(win, ID_SAVE, "Save"),
            cancel_btn: Button::create(win, ID_CANCEL, "Cancel"),
            apply_btn: Button::create(win, ID_APPLY, "Apply"),
            settings,
            hotkey,
            capturing: false,
            font: Font::new(dpi, "Segoe UI", FONT_PT),
            dpi,
            dark,
        };
        for w in dlg.children() {
            w.set_font(&dlg.font);
        }
        dlg.show_hotkey();
        dlg.apply_theme();
        dlg.layout();
        dlg
    }

    fn children(&self) -> Vec<Wnd> {
        let mut v = vec![
            self.hotkey_label.wnd(),
            self.hotkey_box.wnd(),
            self.hotkey_default.wnd(),
            self.hotkey_clear.wnd(),
            self.feedback_label.wnd(),
            self.feedback.wnd(),
            self.dark_label.wnd(),
            self.light_label.wnd(),
            self.colors_default.wnd(),
            self.info.wnd(),
            self.save_btn.wnd(),
            self.apply_btn.wnd(),
            self.cancel_btn.wnd(),
        ];
        for r in &self.rows {
            v.extend([r.label.wnd(), r.swatch.wnd(), r.edit.wnd(), r.pick.wnd()]);
        }
        v
    }

    fn apply_theme(&self) {
        self.win.apply_theme(self.dark);
    }

    fn set_dpi(&mut self, dpi: i32) {
        self.dpi = dpi;
        let font = Font::new(dpi, "Segoe UI", FONT_PT);
        for w in self.children() {
            w.set_font(&font);
        }
        self.font = font;
        self.layout();
    }

    fn layout(&self) {
        let (w, h) = self.win.client_size();
        let px = |v| scale(self.dpi, v);
        let (m, gap, row_h) = (px(MARGIN), px(GAP), px(CTRL_H));
        let button_w = |b: Button| b.width(&self.font, self.dpi);
        let label_w =
            win32_ui::text_width(&self.font, &self.hotkey_label.wnd().text()) + px(MARGIN);

        let mut y = m;
        self.hotkey_label.wnd().move_to(m, y, label_w, row_h);
        self.hotkey_box.wnd().move_to(m + label_w, y, w - 2 * m - label_w, row_h);
        y += row_h + gap;
        let mut x = m + label_w;
        for b in [self.hotkey_default, self.hotkey_clear] {
            b.wnd().move_to(x, y, button_w(b), row_h);
            x += button_w(b) + gap;
        }
        y += row_h + gap;
        self.feedback_label.wnd().move_to(m, y, label_w, row_h);
        // The height is the drop-down's.
        self.feedback.wnd().move_to(m + label_w, y, px(140), px(200));
        self.feedback.set_height(row_h);
        y += row_h + m;

        let pick_w = button_w(self.rows[0].pick);
        let edit_w = px(70);
        for (i, r) in self.rows.iter().enumerate() {
            if i % 2 == 0 {
                let heading = if ROWS[i].0 { self.dark_label } else { self.light_label };
                heading.wnd().move_to(m, y, w - 2 * m, row_h);
                y += row_h;
            }
            let mut x = w - m - pick_w;
            r.pick.wnd().move_to(x, y, pick_w, row_h);
            x -= gap + edit_w;
            r.edit.wnd().move_to(x, y, edit_w, row_h);
            let left = m + label_w;
            r.swatch.wnd().move_to(left, y, x - gap - left, row_h);
            r.label.wnd().move_to(m + px(12), y, label_w - px(12), row_h);
            y += row_h + gap;
        }
        self.colors_default
            .wnd()
            .move_to(m + label_w, y, button_w(self.colors_default), row_h);

        let by = h - m - row_h;
        self.info.wnd().move_to(m, by - gap - row_h, w - 2 * m, row_h);
        let mut x = w - m;
        for b in [self.apply_btn, self.cancel_btn, self.save_btn] {
            x -= button_w(b);
            b.wnd().move_to(x, by, button_w(b), row_h);
            x -= gap;
        }
    }

    fn show_hotkey(&self) {
        self.hotkey_box.wnd().set_text(&hotkey_text(self.hotkey));
    }

    /// Put the saved hotkey back after a capture.
    fn end_capture(&mut self) {
        if std::mem::take(&mut self.capturing) {
            let _ = set_hotkey(self.main, self.settings.borrow().hotkey);
        }
    }

    fn on_shortcut(&mut self, keys: Option<(u32, u32)>) {
        self.end_capture();
        self.info.set_text(HINT);
        if let Some((mods, vk)) = keys {
            match Hotkey::new(mods, vk) {
                Some(h) => self.hotkey = Some(h),
                None => self.info.set_text("Add Ctrl, Alt or Win: this key alone is needed for typing."),
            }
        }
        self.show_hotkey();
    }

    /// Check everything, then switch to it and save. The message on failure is
    /// for the user; nothing has changed then.
    fn apply(&mut self) -> Result<(), String> {
        let mut custom = [None; 4];
        for (i, r) in self.rows.iter().enumerate() {
            let Some(color) = r.color() else {
                let theme = if ROWS[i].0 { "dark" } else { "light" };
                return Err(format!("{} in the {theme} theme: use #RRGGBB", ROWS[i].1));
            };
            custom[i] = (color.0 != default_color(i)).then_some(color);
        }
        let old = self.settings.borrow().hotkey;
        if let Err(e) = try_hotkey(self.main, self.hotkey) {
            let _ = set_hotkey(self.main, old);
            self.hotkey = old;
            self.show_hotkey();
            return Err(format!("{e}. Kept {}.", hotkey_text(old)));
        }
        let mut s = self.settings.borrow_mut();
        s.hotkey = self.hotkey;
        s.hotkey_feedback = HotkeyFeedback::ALL[self.feedback.selected()].0;
        [s.dark_row_colors.hidden, s.dark_row_colors.session] = [custom[0], custom[1]];
        [s.light_row_colors.hidden, s.light_row_colors.session] = [custom[2], custom[3]];
        s.save();
        drop(s);
        self.main.redraw_all();
        Ok(())
    }

    fn on_command(&mut self, id: u16) {
        match id {
            ID_SAVE | ID_APPLY => {
                let result = self.apply();
                if result.is_ok() && id == ID_SAVE {
                    self.win.destroy();
                    return; // self is gone
                }
                self.info.set_text(match &result {
                    Ok(()) => "Settings applied.",
                    Err(e) => e,
                });
            }
            ID_CANCEL => self.win.destroy(),
            ID_HOTKEY => {
                self.capturing = true;
                let _ = set_hotkey(self.main, None);
                self.info.set_text("Press the new shortcut, Esc to cancel.");
                self.hotkey_box.capture();
            }
            ID_HOTKEY_DEFAULT | ID_HOTKEY_CLEAR => {
                self.hotkey = (id == ID_HOTKEY_DEFAULT).then_some(Hotkey::DEFAULT);
                self.show_hotkey();
            }
            ID_COLORS_DEFAULT => {
                for (i, r) in self.rows.iter().enumerate() {
                    r.edit.set_text(&Color(default_color(i)).to_string());
                }
            }
            _ => {
                if let Some(r) = id.checked_sub(ID_PICK).and_then(|i| self.rows.get(i as usize)) {
                    let current: Vec<u32> =
                        self.rows.iter().filter_map(|r| r.color()).map(|c| c.0).collect();
                    let edit = r.edit;
                    let initial = r.color().map_or(0, |c| c.0);
                    // Closing winaffin meanwhile frees self: only the copied handle
                    // may be used after this.
                    if let Some(c) = win32_ui::pick_color(self.win, initial, &current) {
                        edit.set_text(&Color(c).to_string());
                    }
                } else if let Some(r) = id.checked_sub(ID_EDIT).and_then(|i| self.rows.get(i as usize))
                    && let Some(c) = r.color()
                {
                    r.swatch.set_color(c.0);
                }
            }
        }
    }
}

impl Handler for SettingsDialog {
    fn theme(&self) -> Theme {
        win32_ui::make_theme(self.dark)
    }

    fn quits_app_on_close(&self) -> bool {
        false
    }

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Resize => self.layout(),
            Event::Command(id) => self.on_command(id),
            Event::Shortcut(keys) => self.on_shortcut(keys),
            Event::ThemeChanged => {
                self.dark = theme::system_is_dark();
                self.apply_theme();
            }
            Event::DpiChanged(dpi) => self.set_dpi(dpi),
            Event::Destroy => self.end_capture(),
            _ => {}
        }
    }
}

/// Open the modeless settings window owned by the main window.
pub fn open(main: Wnd, settings: Rc<RefCell<Settings>>, dark: bool) -> Wnd {
    let cfg = WindowCfg {
        class_name: "WinAffinSettingsWindow",
        title: "Settings",
        width: 540,
        height: 410,
        owner: Some(main),
    };
    win32_ui::spawn(cfg, move |win| SettingsDialog::new(win, main, settings, dark))
}
