//! Persistent user settings (pretty JSON at %APPDATA%\winaffin\settings.json).
//!
//! 100% safe Rust: the only platform touch is `ffi::roaming_appdata`, which
//! resolves the folder; everything here is serde + std::fs.
#![deny(unsafe_code)]

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::ffi;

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
#[derive(Clone, Serialize, Deserialize)]
pub struct AutoHideRule {
    pub target: RuleTarget,
    pub pattern: String,
    pub enabled: bool,
    #[serde(skip)]
    compiled: Option<Regex>,
}

impl AutoHideRule {
    pub fn new(target: RuleTarget, pattern: String, enabled: bool) -> Self {
        let compiled = Regex::new(&pattern).ok();
        AutoHideRule {
            target,
            pattern,
            enabled,
            compiled,
        }
    }

    /// Cached compiled regex (compiles once on first use after load).
    pub fn regex(&mut self) -> Option<&Regex> {
        if self.compiled.is_none() {
            self.compiled = Regex::new(&self.pattern).ok();
        }
        self.compiled.as_ref()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hide_self: bool,
    pub watchdog: bool,
    pub auto_refresh: bool,
    pub auto_hide_rules_enabled: bool,
    pub sort_column: usize,
    pub sort_ascending: bool,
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
        Self::file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Write pretty JSON, creating the directory as needed. Errors are ignored
    /// (settings persistence must never crash the UI).
    pub fn save(&self) {
        let Some(path) = Self::file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn active_rule_count(&self) -> usize {
        self.rules.iter().filter(|r| r.enabled).count()
    }
}
