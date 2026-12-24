// SPDX-License-Identifier: GPL-3.0-or-later
//! Tiny local persistence: user preferences and the optional play history.
//!
//! Everything lives in plain-text files under the per-user config dir
//! (`%APPDATA%\Glintova` on Windows, `$XDG_CONFIG_HOME/glintova` or
//! `~/.config/glintova` elsewhere). No network, no telemetry, and nothing is
//! written unless a feature that needs it is switched on in the settings panel.

use std::path::{Path, PathBuf};

/// How many entries the "最近播放" history keeps.
pub const HISTORY_MAX: usize = 50;
const PREFS_FILE: &str = "settings.conf";
const HISTORY_FILE: &str = "history.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefs {
    /// Record opened files into the local "最近播放" list (default off).
    pub history_enabled: bool,
    /// Windows: allow launching multiple independent player windows (default off).
    pub multi_window: bool,
    /// Windows: resident Space quick-preview agent (default on; can be turned off).
    pub space_preview_enabled: bool,
    /// Custom screenshot folder; empty = the default `Pictures\Glintova`.
    pub screenshot_dir: String,
    /// UI language preference: "system" (default), "zh" or "en".
    pub language: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            history_enabled: false,
            multi_window: false,
            space_preview_enabled: true,
            screenshot_dir: String::new(),
            language: String::new(),
        }
    }
}

/// Default screenshot folder: `%USERPROFILE%\Pictures\Glintova` (Windows) or
/// `$XDG_PICTURES_DIR` / `~/Pictures/Glintova` elsewhere.
pub fn default_screenshot_dir() -> PathBuf {
    #[cfg(windows)]
    {
        let base = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Pictures").join("Glintova")
    }
    #[cfg(not(windows))]
    {
        if let Some(d) = std::env::var_os("XDG_PICTURES_DIR").filter(|v| !v.is_empty()) {
            return PathBuf::from(d).join("Glintova");
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join("Pictures").join("Glintova")
    }
}

/// Resolve the configured screenshot folder (empty pref = default folder).
pub fn resolve_screenshot_dir(pref: &str) -> PathBuf {
    let trimmed = pref.trim();
    if trimmed.is_empty() {
        default_screenshot_dir()
    } else {
        PathBuf::from(trimmed)
    }
}

fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Glintova"))
    }
    #[cfg(not(windows))]
    {
        if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(d).join("glintova"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("glintova"))
    }
}

fn parse_bool(v: &str) -> bool {
    matches!(v.trim(), "1" | "true" | "yes" | "on")
}

pub fn parse_prefs(text: &str) -> Prefs {
    let mut p = Prefs::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "history" => p.history_enabled = parse_bool(v),
            "multi_window" => p.multi_window = parse_bool(v),
            "space_preview" => p.space_preview_enabled = parse_bool(v),
            "screenshot_dir" => p.screenshot_dir = v.trim().to_string(),
            "language" => p.language = v.trim().to_ascii_lowercase(),
            _ => {}
        }
    }
    p
}

pub fn format_prefs(p: &Prefs) -> String {
    let mut out = format!("# Glintova preferences\nhistory={}\n", p.history_enabled as u8);
    if p.multi_window {
        out.push_str("multi_window=1\n");
    }
    if !p.space_preview_enabled {
        out.push_str("space_preview=0\n");
    }
    if !p.screenshot_dir.trim().is_empty() {
        out.push_str(&format!("screenshot_dir={}\n", p.screenshot_dir.trim()));
    }
    let lang = p.language.trim();
    if !lang.is_empty() && lang != "system" {
        out.push_str(&format!("language={lang}\n"));
    }
    out
}

pub fn load_prefs() -> Prefs {
    config_dir()
        .and_then(|d| std::fs::read_to_string(d.join(PREFS_FILE)).ok())
        .map(|t| parse_prefs(&t))
        .unwrap_or_default()
}

pub fn save_prefs(p: &Prefs) {
    let Some(dir) = config_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(PREFS_FILE), format_prefs(p));
    }
}

pub fn load_history() -> Vec<PathBuf> {
    config_dir()
        .and_then(|d| std::fs::read_to_string(d.join(HISTORY_FILE)).ok())
        .map(|t| {
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .take(HISTORY_MAX)
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_history(list: &[PathBuf]) {
    let Some(dir) = config_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_ok() {
        let mut body = String::new();
        for p in list.iter().take(HISTORY_MAX) {
            if let Some(s) = p.to_str() {
                body.push_str(s);
                body.push('\n');
            }
        }
        let _ = std::fs::write(dir.join(HISTORY_FILE), body);
    }
}

pub fn clear_history() {
    if let Some(dir) = config_dir() {
        let _ = std::fs::remove_file(dir.join(HISTORY_FILE));
    }
}

/// Move `path` to the front of `list` (dedupe, cap at [`HISTORY_MAX`]).
/// Returns true when the list changed.
pub fn push_history(list: &mut Vec<PathBuf>, path: &Path) -> bool {
    let changed = match list.iter().position(|p| p == path) {
        Some(0) => false,
        Some(pos) => {
            let p = list.remove(pos);
            list.insert(0, p);
            true
        }
        None => {
            list.insert(0, path.to_path_buf());
            true
        }
    };
    if list.len() > HISTORY_MAX {
        list.truncate(HISTORY_MAX);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_roundtrip_and_defaults() {
        assert_eq!(parse_prefs(""), Prefs::default());
        assert!(Prefs::default().space_preview_enabled);
        assert_eq!(parse_prefs("# c\nhistory=1\nspace_preview=on\n"), Prefs {
            history_enabled: true,
            multi_window: false,
            space_preview_enabled: true,
            screenshot_dir: String::new(),
            language: String::new(),
        });
        assert!(!parse_prefs("history=0\nspace_preview=no\nbogus=1\n").space_preview_enabled);
        let p = Prefs {
            history_enabled: true,
            multi_window: false,
            space_preview_enabled: true,
            screenshot_dir: String::new(),
            language: String::new(),
        };
        assert_eq!(parse_prefs(&format_prefs(&p)), p);
        assert!(!format_prefs(&p).contains("multi_window"));
        assert!(!format_prefs(&p).contains("space_preview"));
        let q = Prefs {
            history_enabled: false,
            multi_window: true,
            space_preview_enabled: false,
            screenshot_dir: "D:/shots/glintova".to_string(),
            language: "en".to_string(),
        };
        assert_eq!(parse_prefs(&format_prefs(&q)), q);
        assert!(format_prefs(&q).contains("multi_window=1"));
        assert!(format_prefs(&q).contains("space_preview=0"));
        assert!(format_prefs(&q).contains("language=en"));
        assert!(!format_prefs(&p).contains("language="));
        assert_eq!(resolve_screenshot_dir(""), default_screenshot_dir());
        assert_eq!(resolve_screenshot_dir(" D:/x "), PathBuf::from("D:/x"));
    }

    #[test]
    fn history_push_dedupes_and_caps() {
        let mut list: Vec<PathBuf> = Vec::new();
        let a = PathBuf::from("C:/v/a.avi");
        let b = PathBuf::from("C:/v/b.avi");
        let c = PathBuf::from("C:/v/c.avi");
        assert!(push_history(&mut list, &a));
        assert!(push_history(&mut list, &b));
        assert_eq!(list, vec![b.clone(), a.clone()]);
        // Re-opening the front entry is not a change.
        assert!(!push_history(&mut list, &b));
        // Re-opening an older entry moves it to the front.
        assert!(push_history(&mut list, &a));
        assert_eq!(list, vec![a.clone(), b.clone()]);
        push_history(&mut list, &c);
        assert_eq!(list, vec![c, a, b]);
        for i in 0..(HISTORY_MAX + 10) {
            push_history(&mut list, Path::new(&format!("C:/v/x{i}.avi")));
        }
        assert_eq!(list.len(), HISTORY_MAX);
        assert_eq!(list[0], PathBuf::from(format!("C:/v/x{}.avi", HISTORY_MAX + 9)));
    }
}
