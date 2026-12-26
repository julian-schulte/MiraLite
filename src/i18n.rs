//! i18next-compatible localization engine for MiraLite.
//!
//! Loads standard nested JSON locale catalogs (`locales/en.json`, `locales/de.json`)
//! embedded at compile time, supports dot-separated keys (`"settings.autostart_title"`),
//! `{{placeholder}}` interpolation, and automatic fallback to English (`en`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

const EN_JSON: &str = include_str!("../locales/en.json");
const DE_JSON: &str = include_str!("../locales/de.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    De,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::En, Language::De];

    pub fn native_label(self) -> &'static str {
        match self {
            Language::En => "English",
            Language::De => "Deutsch",
        }
    }
}

struct Catalogs {
    en: HashMap<String, String>,
    de: HashMap<String, String>,
}

static CATALOGS: OnceLock<Catalogs> = OnceLock::new();

fn catalogs() -> &'static Catalogs {
    CATALOGS.get_or_init(|| Catalogs {
        en: parse_locale_json(EN_JSON),
        de: parse_locale_json(DE_JSON),
    })
}

fn parse_locale_json(raw: &str) -> HashMap<String, String> {
    let root: Value = serde_json::from_str(raw).expect("valid i18next locale JSON");
    let mut out = HashMap::new();
    flatten_value("", &root, &mut out);
    out
}

fn flatten_value(prefix: &str, val: &Value, out: &mut HashMap<String, String>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_value(&next, v, out);
            }
        }
        Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        _ => {}
    }
}

/// Look up a translated string by i18next dot-key, falling back to `en` then the key itself.
pub fn t(lang: Language, key: &str) -> String {
    let cats = catalogs();
    let table = match lang {
        Language::En => &cats.en,
        Language::De => &cats.de,
    };
    table
        .get(key)
        .or_else(|| cats.en.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Look up a translated string and interpolate `{{name}}` placeholders (i18next syntax).
pub fn t_args(lang: Language, key: &str, args: &[(&str, &str)]) -> String {
    let mut text = t(lang, key);
    for (name, value) in args {
        let token = format!("{{{{{name}}}}}");
        text = text.replace(&token, value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn extract_placeholders(s: &str) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        let mut rest = s;
        while let Some(start) = rest.find("{{") {
            let after = &rest[start + 2..];
            if let Some(end) = after.find("}}") {
                set.insert(after[..end].to_string());
                rest = &after[end + 2..];
            } else {
                break;
            }
        }
        set
    }

    #[test]
    fn locale_catalogs_have_full_key_and_placeholder_parity() {
        let cats = catalogs();
        assert!(!cats.en.is_empty());

        let en_keys: BTreeSet<&String> = cats.en.keys().collect();
        let de_keys: BTreeSet<&String> = cats.de.keys().collect();
        assert_eq!(en_keys, de_keys, "en.json and de.json must define identical keys");

        for (k, en_val) in &cats.en {
            let de_val = cats.de.get(k).expect("key exists in de.json");
            assert_eq!(
                extract_placeholders(en_val),
                extract_placeholders(de_val),
                "placeholder mismatch for key '{k}'"
            );
        }
    }

    #[test]
    fn interpolates_i18next_placeholders_and_falls_back() {
        assert_eq!(
            t_args(Language::En, "app.status.connected", &[("frames", "42")]),
            "Connected • 42 frames"
        );
        assert_eq!(
            t_args(Language::De, "app.status.connected", &[("frames", "42")]),
            "Verbunden • 42 Frames"
        );
        assert_eq!(t(Language::De, "nonexistent.key"), "nonexistent.key");
    }
}
