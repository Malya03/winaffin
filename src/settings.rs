//! Persistent user settings (pretty JSON at %APPDATA%\winaffin\settings.json).
//!
//! 100% safe Rust: the only platform touch is `ffi::roaming_appdata`, which
//! resolves the folder; everything here is serde + std::fs.
#![deny(unsafe_code)]

use std::cell::OnceCell;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN};

use crate::ffi;

/// A COLORREF, written as `#RRGGBB`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Color(pub u32);

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06X}", self.0.swap_bytes() >> 8)
    }
}

impl FromStr for Color {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        let hex = s.trim().strip_prefix('#').ok_or(())?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(());
        }
        let rgb = u32::from_str_radix(hex, 16).map_err(|_| ())?;
        Ok(Color(rgb.swap_bytes() >> 8))
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

/// Custom colors of hidden rows; None is the theme's own color.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RowColors {
    #[serde(deserialize_with = "color_or_none")]
    pub hidden: Option<Color>,
    #[serde(deserialize_with = "color_or_none")]
    pub session: Option<Color>,
}

// A bad value falls back to its default: an error would reset every setting.

fn color_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Color>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().and_then(|s| s.parse().ok()))
}

fn hotkey_or_default<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Hotkey>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v.as_str() {
        Some("") => None,
        s => Some(s.and_then(|s| s.parse().ok()).unwrap_or(Hotkey::DEFAULT)),
    })
}

fn feedback_or_default<'de, D: Deserializer<'de>>(d: D) -> Result<HotkeyFeedback, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(HotkeyFeedback::deserialize(v).unwrap_or_default())
}

/// An empty string is a disabled hotkey.
fn hotkey_string<S: Serializer>(h: &Option<Hotkey>, s: S) -> Result<S::Ok, S::Error> {
    match h {
        Some(h) => s.collect_str(h),
        None => s.serialize_str(""),
    }
}

/// A global shortcut, written like `Ctrl+Shift+H`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    mods: u32,
    vk: u32,
}

const MODS: [(u32, &str); 4] = [
    (MOD_CONTROL, "Ctrl"),
    (MOD_SHIFT, "Shift"),
    (MOD_ALT, "Alt"),
    (MOD_WIN, "Win"),
];

impl Hotkey {
    pub const DEFAULT: Hotkey = Hotkey {
        mods: MOD_CONTROL | MOD_SHIFT,
        vk: 'H' as u32,
    };

    /// None for keys that would break normal typing: only F1-F24 may go
    /// without Ctrl, Alt or Win.
    pub fn new(mods: u32, vk: u32) -> Option<Hotkey> {
        let typing = mods & (MOD_CONTROL | MOD_ALT | MOD_WIN) == 0 && !(0x70..=0x87).contains(&vk);
        ((8..=254).contains(&vk) && !typing).then_some(Hotkey { mods, vk })
    }
    pub fn mods(self) -> u32 {
        self.mods
    }
    pub fn vk(self) -> u32 {
        self.vk
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in MODS {
            if self.mods & bit != 0 {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.vk))
    }
}

impl FromStr for Hotkey {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        let (mut mods, mut vk) = (0, None);
        for part in s.split('+').map(str::trim) {
            if vk.is_some() {
                return Err(()); // the key comes last
            }
            match MODS.iter().find(|(_, n)| n.eq_ignore_ascii_case(part)) {
                Some((bit, _)) => mods |= bit,
                None => vk = Some((8..=254).find(|&k| key_name(k).eq_ignore_ascii_case(part)).ok_or(())?),
            }
        }
        vk.and_then(|vk| Hotkey::new(mods, vk)).ok_or(())
    }
}

/// Name of a virtual key; punctuation is named as on a US keyboard.
fn key_name(vk: u32) -> String {
    let name = match vk {
        0x30..=0x39 | 0x41..=0x5A => return char::from(vk as u8).to_string(),
        0x60..=0x69 => return format!("Num{}", vk - 0x60),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "PrintScreen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x6A => "Num*",
        0x6B => "NumPlus",
        0x6D => "Num-",
        0x6E => "Num.",
        0x6F => "Num/",
        0x91 => "ScrollLock",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return format!("VK_{vk:02X}"),
    };
    name.to_owned()
}

/// What the screen shows after the hotkey hid or unhid a window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HotkeyFeedback {
    #[default]
    Toast,
    Border,
    Off,
}

impl HotkeyFeedback {
    pub const ALL: [(HotkeyFeedback, &str); 3] = [
        (HotkeyFeedback::Toast, "OSD Toast"),
        (HotkeyFeedback::Border, "Window Border"),
        (HotkeyFeedback::Off, "Off"),
    ];
}

/// What a rule matches against.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleTarget {
    #[default]
    Window,
    Process,
}

impl RuleTarget {
    pub fn label(self) -> &'static str {
        match self {
            RuleTarget::Window => "Window",
            RuleTarget::Process => "Process",
        }
    }
}

/// A regex auto-hide rule. The compiled `Regex` is cached in memory so ticks
/// never recompile; it is never serialized.
#[derive(Serialize, Deserialize)]
pub struct AutoHideRule {
    pub target: RuleTarget,
    pub pattern: String,
    pub enabled: bool,
    /// Unhide a window this rule hid once its title matches no rule anymore.
    /// Window rules only: a process name never changes.
    #[serde(default)]
    pub auto_unhide: bool,
    /// None inside if the pattern, edited by hand, is invalid.
    #[serde(skip)]
    compiled: OnceCell<Option<Regex>>,
}

impl AutoHideRule {
    pub fn new(target: RuleTarget, pattern: String, auto_unhide: bool) -> Self {
        AutoHideRule {
            target,
            pattern,
            enabled: true,
            auto_unhide: auto_unhide && target == RuleTarget::Window,
            compiled: OnceCell::new(),
        }
    }

    fn is_match(&self, text: &str) -> bool {
        self.compiled
            .get_or_init(|| Regex::new(&self.pattern).ok())
            .as_ref()
            .is_some_and(|re| re.is_match(text))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hide_self: bool,
    pub watchdog: bool,
    pub auto_refresh: bool,
    pub auto_hide_rules_enabled: bool,
    pub sort_column: usize,
    pub sort_ascending: bool,
    #[serde(serialize_with = "hotkey_string", deserialize_with = "hotkey_or_default")]
    pub hotkey: Option<Hotkey>,
    #[serde(deserialize_with = "feedback_or_default")]
    pub hotkey_feedback: HotkeyFeedback,
    /// Colors of the hotkey feedback; None is the built-in one.
    #[serde(deserialize_with = "color_or_none")]
    pub notification_hidden_color: Option<Color>,
    #[serde(deserialize_with = "color_or_none")]
    pub notification_visible_color: Option<Color>,
    pub dark_row_colors: RowColors,
    pub light_row_colors: RowColors,
    pub rules: Vec<AutoHideRule>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hide_self: false,
            watchdog: false,
            auto_refresh: false,
            auto_hide_rules_enabled: false,
            sort_column: 0,
            sort_ascending: true,
            hotkey: Some(Hotkey::DEFAULT),
            hotkey_feedback: HotkeyFeedback::default(),
            notification_hidden_color: None,
            notification_visible_color: None,
            dark_row_colors: RowColors::default(),
            light_row_colors: RowColors::default(),
            rules: Vec::new(),
        }
    }
}

impl Settings {
    fn file() -> Option<PathBuf> {
        ffi::roaming_appdata().map(|p| p.join("winaffin").join("settings.json"))
    }

    /// Load from disk, falling back to defaults on any error.
    pub fn load() -> Settings {
        Self::file().map_or_else(Settings::default, |p| Self::load_from(&p))
    }

    /// An unreadable file is set aside as settings.json.bad: the next save would
    /// overwrite it, and the user's rules with it.
    fn load_from(path: &Path) -> Settings {
        let text = match fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Settings::default(),
            text => text.ok(),
        };
        text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| {
            let _ = fs::rename(path, path.with_extension("json.bad"));
            Settings::default()
        })
    }

    /// Write pretty JSON, creating the directory as needed. Errors are ignored
    /// (settings persistence must never crash the UI).
    pub fn save(&self) {
        if let Some(path) = Self::file() {
            let _ = self.save_to(&path);
        }
    }

    /// Replaces the file in one step, so a crash cannot leave half of it.
    fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let mut file = File::create(&tmp)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(tmp, path)
    }

    pub fn active_rule_count(&self) -> usize {
        self.rules.iter().filter(|r| r.enabled).count()
    }

    /// Replace a rule but keep it enabled or disabled as it was; false if nothing
    /// changed.
    pub fn replace_rule(&mut self, i: usize, mut rule: AutoHideRule) -> bool {
        let Some(old) = self.rules.get_mut(i) else { return false };
        if (old.target, &old.pattern, old.auto_unhide)
            == (rule.target, &rule.pattern, rule.auto_unhide)
        {
            return false;
        }
        rule.enabled = old.enabled;
        *old = rule;
        true
    }

    /// None if no enabled rule matches the window, else whether one of those
    /// that do asks to unhide it once its title changes.
    pub fn rule_match(&self, title: &str, process: &str) -> Option<bool> {
        let mut hit = None;
        for rule in self.rules.iter().filter(|r| r.enabled) {
            let hay = match rule.target {
                RuleTarget::Window => title,
                RuleTarget::Process => process,
            };
            if rule.is_match(hay) {
                if rule.auto_unhide && rule.target == RuleTarget::Window {
                    return Some(true);
                }
                hit = Some(false);
            }
        }
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_round_trip_as_text() {
        assert_eq!("Ctrl+Shift+H".parse(), Ok(Hotkey::DEFAULT));
        assert_eq!(" shift + ctrl + h ".parse(), Ok(Hotkey::DEFAULT));
        for vk in 8..=254 {
            let h = Hotkey::new(MOD_CONTROL | MOD_ALT | MOD_WIN, vk).unwrap();
            assert_eq!(h.to_string().parse(), Ok(h), "{h}");
        }
        assert!("F9".parse::<Hotkey>().is_ok());
        for bad in ["", "H", "Shift+H", "Ctrl", "Ctrl+", "H+Ctrl", "Ctrl+Nope", "Ctrl+A+B"] {
            assert!(bad.parse::<Hotkey>().is_err(), "{bad}");
        }
    }

    #[test]
    fn colors_round_trip_as_hex() {
        assert_eq!("#1E3A30".parse(), Ok(Color(ffi::rgb(0x1E, 0x3A, 0x30))));
        assert_eq!(Color(ffi::rgb(0x1E, 0x3A, 0x30)).to_string(), "#1E3A30");
        for bad in ["1E3A30", "#1E3A3", "#1E3A301", "#+E3A30", "#GG0000", ""] {
            assert!(bad.parse::<Color>().is_err(), "{bad}");
        }
    }

    // A parse error resets every setting, including the user's rules.
    #[test]
    fn old_and_hand_edited_files_keep_their_rules() {
        let old = r#"{"watchdog": true, "rules":
            [{"target": "window", "pattern": "x", "enabled": true}]}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert!(s.watchdog && !s.rules[0].auto_unhide && s.hotkey == Some(Hotkey::DEFAULT));
        assert_eq!((s.notification_hidden_color, s.notification_visible_color), (None, None));

        let bad = r##"{"hotkey": "Bogus", "hotkey_feedback": "Bogus",
            "notification_hidden_color": "red", "notification_visible_color": "#0A0B0C", "dark_row_colors": {"hidden": 7, "session": "#010203"},
            "rules": [{"target": "window", "pattern": "x", "enabled": true}]}"##;
        let s: Settings = serde_json::from_str(bad).unwrap();
        assert_eq!((s.hotkey, s.rules.len()), (Some(Hotkey::DEFAULT), 1));
        assert_eq!(s.hotkey_feedback, HotkeyFeedback::Toast);
        assert_eq!(s.notification_hidden_color, None);
        assert_eq!(s.notification_visible_color, Some(Color(ffi::rgb(10, 11, 12))));
        assert_eq!(s.dark_row_colors.hidden, None);
        assert_eq!(s.dark_row_colors.session, Some(Color(ffi::rgb(1, 2, 3))));

        let off = Settings { hotkey: None, hotkey_feedback: HotkeyFeedback::Border, ..s };
        let json = serde_json::to_string(&off).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!((back.hotkey, back.dark_row_colors), (None, off.dark_row_colors));
        assert_eq!(back.hotkey_feedback, HotkeyFeedback::Border);
        assert_eq!(back.notification_visible_color, off.notification_visible_color);
    }

    #[test]
    fn a_broken_file_is_kept_and_a_save_replaces_the_old_one() {
        let dir = std::env::temp_dir().join(format!("winaffin-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        let bad = dir.join("settings.json.bad");
        let files = || fs::read_dir(&dir).unwrap().count();

        // The first start: no file is normal.
        assert!(!Settings::load_from(&path).watchdog && !dir.exists());

        let mut s = Settings { watchdog: true, ..Settings::default() };
        s.save_to(&path).unwrap();
        s.rules.push(AutoHideRule::new(RuleTarget::Window, "x".into(), true));
        s.save_to(&path).unwrap();
        let back = Settings::load_from(&path);
        assert!(back.watchdog && back.rules.len() == 1);
        assert_eq!(files(), 1); // no temporary file left

        // A save that fails leaves the old file alone.
        let (tmp, old) = (dir.join("settings.json.tmp"), fs::read(&path).unwrap());
        fs::create_dir(&tmp).unwrap();
        assert!(Settings::default().save_to(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), old);
        fs::remove_dir(&tmp).unwrap();

        for broken in [&b"{\"rules\": ["[..], b"\xFF"] {
            fs::write(&path, broken).unwrap();
            assert!(!Settings::load_from(&path).watchdog);
            assert!(!path.exists());
            assert_eq!(fs::read(&bad).unwrap(), broken);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_replaced_rule_keeps_its_place_and_enabled_state() {
        let rule = |pattern: &str, auto| AutoHideRule::new(RuleTarget::Window, pattern.into(), auto);
        let mut s = Settings { rules: vec![rule("a", false), rule("b", false)], ..Settings::default() };
        assert_eq!(s.rule_match("a", ""), Some(false)); // compiles the old pattern
        assert!(!s.replace_rule(0, rule("a", false)) && !s.replace_rule(2, rule("c", false)));

        assert!(s.replace_rule(0, rule("c", true)));
        assert_eq!((s.rule_match("a", ""), s.rule_match("c", "")), (None, Some(true)));
        s.rules[1].enabled = false;
        assert!(s.replace_rule(1, rule("d", false)));
        assert!(!s.rules[1].enabled && s.rules[1].pattern == "d" && s.rules.len() == 2);
    }

    #[test]
    fn rule_match_reports_auto_unhide() {
        let mut s = Settings {
            rules: vec![
                AutoHideRule::new(RuleTarget::Process, "^app".into(), true),
                AutoHideRule::new(RuleTarget::Window, "Private".into(), true),
                AutoHideRule::new(RuleTarget::Window, "Bank".into(), false),
                AutoHideRule::new(RuleTarget::Window, "(".into(), true), // invalid: no match
            ],
            ..Settings::default()
        };
        assert_eq!(s.rule_match("Private tab", "web.exe"), Some(true));
        assert_eq!(s.rule_match("Private tab", "app.exe"), Some(true));
        assert_eq!(s.rule_match("Bank", "web.exe"), Some(false));
        // Process rules never auto-unhide, whatever was asked for.
        assert_eq!(s.rule_match("News", "app.exe"), Some(false));
        assert_eq!(s.rule_match("News", "web.exe"), None);
        s.rules[1].enabled = false;
        assert_eq!(s.rule_match("Private tab", "web.exe"), None);
    }
}
