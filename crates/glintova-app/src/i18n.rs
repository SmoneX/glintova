// SPDX-License-Identifier: GPL-3.0-or-later
//! UI language: Simplified Chinese or English.
//!
//! The preference (`settings.conf`: `language=system|zh|en`) defaults to
//! `system`: Chinese when the user/system UI language is Chinese, English
//! otherwise. All UI strings go through [`tr`] so switching applies instantly.


#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
}

/// Preference values in cycle order (settings row「语言 / Language」).
pub const PREF_VALUES: [&str; 3] = ["system", "zh", "en"];

/// Resolve a preference value ("system"/"zh"/"en", anything else = system).
pub fn resolve(pref: &str) -> Lang {
    match pref.trim().to_ascii_lowercase().as_str() {
        "" | "system" | "auto" => system_lang(),
        "en" | "en-us" | "english" => Lang::En,
        _ => Lang::Zh,
    }
}

/// Display label for the preference value in the given UI language.
pub fn pref_label(lang: Lang, pref: &str) -> &'static str {
    match pref.trim().to_ascii_lowercase().as_str() {
        "zh" => "中文",
        "en" => "English",
        _ => tr(lang, "跟随系统", "System"),
    }
}

/// Translate one string (Chinese when `lang == Zh`, English otherwise).
pub fn tr(lang: Lang, zh: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::Zh => zh,
        Lang::En => en,
    }
}

/// Localized name of a metadata language code (audio track `lang` field).
pub fn lang_name(lang: Lang, code: &str) -> String {
    let c = code.trim().to_ascii_lowercase();
    let zh = match c.as_str() {
        "chi" | "zho" | "zh" | "chs" | "cht" => "中文",
        "eng" | "en" => "英语",
        "jpn" | "ja" => "日语",
        "kor" | "ko" => "韩语",
        "fre" | "fra" | "fr" => "法语",
        "ger" | "deu" | "de" => "德语",
        "spa" | "es" => "西班牙语",
        "rus" | "ru" => "俄语",
        "ita" | "it" => "意大利语",
        "por" | "pt" => "葡萄牙语",
        "tha" | "th" => "泰语",
        _ => "",
    };
    if !zh.is_empty() {
        return match lang {
            Lang::Zh => zh.to_string(),
            Lang::En => match c.as_str() {
                "chi" | "zho" | "zh" | "chs" | "cht" => "Chinese".to_string(),
                "eng" | "en" => "English".to_string(),
                "jpn" | "ja" => "Japanese".to_string(),
                "kor" | "ko" => "Korean".to_string(),
                "fre" | "fra" | "fr" => "French".to_string(),
                "ger" | "deu" | "de" => "German".to_string(),
                "spa" | "es" => "Spanish".to_string(),
                "rus" | "ru" => "Russian".to_string(),
                "ita" | "it" => "Italian".to_string(),
                "por" | "pt" => "Portuguese".to_string(),
                "tha" | "th" => "Thai".to_string(),
                _ => code.trim().to_ascii_uppercase(),
            },
        };
    }
    code.trim().to_ascii_uppercase()
}

#[cfg(windows)]
fn system_lang() -> Lang {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let id = unsafe { GetUserDefaultUILanguage() };
    // Primary language id 0x04 = Chinese (any script/region).
    if id & 0x03ff == 0x04 {
        Lang::Zh
    } else {
        Lang::En
    }
}

#[cfg(not(windows))]
fn system_lang() -> Lang {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(key) {
            let v = v.trim().to_ascii_lowercase();
            if !v.is_empty() {
                return if v.starts_with("zh") { Lang::Zh } else { Lang::En };
            }
        }
    }
    Lang::En
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pref_resolution_and_labels() {
        assert_eq!(resolve("zh"), Lang::Zh);
        assert_eq!(resolve(" EN "), Lang::En);
        assert_eq!(resolve("english"), Lang::En);
        assert_eq!(tr(Lang::Zh, "打开", "Open"), "打开");
        assert_eq!(tr(Lang::En, "打开", "Open"), "Open");
        assert_eq!(pref_label(Lang::Zh, "system"), "跟随系统");
        assert_eq!(pref_label(Lang::En, "system"), "System");
        assert_eq!(pref_label(Lang::Zh, "en"), "English");
        assert_eq!(lang_name(Lang::En, "chi"), "Chinese");
        assert_eq!(lang_name(Lang::Zh, "jpn"), "日语");
        assert_eq!(lang_name(Lang::En, "xyz"), "XYZ");
        assert_eq!(PREF_VALUES.len(), 3);
    }
}
