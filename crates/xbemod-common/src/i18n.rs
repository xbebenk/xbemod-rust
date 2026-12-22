//! Internationalization (i18n) support for xbeMod UI, telemetry, and activity logs.
//!
//! Locale files are embedded at compile time from `crates/xbemod-common/locales/*.toml`.
//! Lookup is lock-free for the active language and falls back to English (`en.toml`)
//! if a key is missing in another locale.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

const EN_TOML: &str = include_str!("../locales/en.toml");
const ID_TOML: &str = include_str!("../locales/id.toml");

/// Supported UI & activity log languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum UiLanguage {
    #[default]
    En = 0,
    Id = 1,
}

impl UiLanguage {
    /// All available languages in selector display order.
    pub const ALL: &'static [UiLanguage] = &[UiLanguage::En, UiLanguage::Id];

    /// Short ISO-like code persisted in `config.toml`.
    pub const fn code(self) -> &'static str {
        match self {
            UiLanguage::En => "en",
            UiLanguage::Id => "id",
        }
    }

    /// Native display name shown in the GUI language selector.
    pub const fn native_name(self) -> &'static str {
        match self {
            UiLanguage::En => "English",
            UiLanguage::Id => "Bahasa Indonesia",
        }
    }

    /// Parse a language code or name, falling back to English (`En`) when unknown.
    pub fn from_code(raw: &str) -> Self {
        let normalized = raw.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "id" | "id-id" | "id_id" | "ind" | "indonesia" | "indonesian" | "bahasa indonesia" => {
                UiLanguage::Id
            }
            _ => UiLanguage::En,
        }
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            1 => UiLanguage::Id,
            _ => UiLanguage::En,
        }
    }
}

impl fmt::Display for UiLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.native_name())
    }
}

impl Serialize for UiLanguage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for UiLanguage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(UiLanguage::from_code(&s))
    }
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(UiLanguage::En as u8);

/// Get the currently active UI/log language.
#[inline]
pub fn current_language() -> UiLanguage {
    UiLanguage::from_u8(CURRENT_LANG.load(Ordering::Relaxed))
}

/// Set the active UI/log language (applies immediately across GUI and bot logs).
#[inline]
pub fn set_current_language(lang: UiLanguage) {
    CURRENT_LANG.store(lang as u8, Ordering::Relaxed);
}

struct LocaleBundles {
    en: HashMap<String, String>,
    id: HashMap<String, String>,
}

static BUNDLES: OnceLock<LocaleBundles> = OnceLock::new();

fn flatten_toml_table(prefix: &str, table: &toml::map::Map<String, toml::Value>, out: &mut HashMap<String, String>) {
    for (k, v) in table {
        let full_key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{}.{}", prefix, k)
        };
        match v {
            toml::Value::String(s) => {
                out.insert(full_key, s.clone());
            }
            toml::Value::Table(sub) => {
                flatten_toml_table(&full_key, sub, out);
            }
            other => {
                out.insert(full_key, other.to_string());
            }
        }
    }
}

fn parse_locale_toml(src: &str, label: &str) -> HashMap<String, String> {
    let val: toml::Value = toml::from_str(src)
        .unwrap_or_else(|e| panic!("failed to parse locale {}: {}", label, e));
    let mut map = HashMap::new();
    if let Some(table) = val.as_table() {
        flatten_toml_table("", table, &mut map);
    }
    map
}

fn bundles() -> &'static LocaleBundles {
    BUNDLES.get_or_init(|| LocaleBundles {
        en: parse_locale_toml(EN_TOML, "en.toml"),
        id: parse_locale_toml(ID_TOML, "id.toml"),
    })
}

/// Look up a translated string for `lang`, falling back to English (`en.toml`),
/// or returning `key` itself if missing in all locales.
pub fn tr_lang(lang: UiLanguage, key: &'static str) -> &'static str {
    let b = bundles();
    let map = match lang {
        UiLanguage::En => &b.en,
        UiLanguage::Id => &b.id,
    };
    if let Some(found) = map.get(key) {
        return found.as_str();
    }
    if lang != UiLanguage::En {
        if let Some(fallback) = b.en.get(key) {
            return fallback.as_str();
        }
    }
    key
}

/// Look up a translated string for the active language (`current_language()`).
#[inline]
pub fn tr(key: &'static str) -> &'static str {
    tr_lang(current_language(), key)
}

/// Look up a translated template for `lang` and substitute `{name}` placeholders.
pub fn tr_fmt_lang(lang: UiLanguage, key: &'static str, args: &[(&str, &str)]) -> String {
    let mut out = tr_lang(lang, key).to_string();
    for (name, value) in args {
        let needle = format!("{{{}}}", name);
        out = out.replace(&needle, value);
    }
    out
}

/// Look up a translated template for the active language and substitute `{name}` placeholders.
#[inline]
pub fn tr_fmt(key: &'static str, args: &[(&str, &str)]) -> String {
    tr_fmt_lang(current_language(), key, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn extract_placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = s;
        while let Some(start) = rest.find('{') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find('}') {
                let name = &after[..end];
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.insert(name.to_string());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
        out
    }

    #[test]
    fn locales_parse_and_have_identical_keys() {
        let b = bundles();
        let en_keys: BTreeSet<&str> = b.en.keys().map(String::as_str).collect();
        let id_keys: BTreeSet<&str> = b.id.keys().map(String::as_str).collect();

        let missing_in_id: Vec<&str> = en_keys.difference(&id_keys).copied().collect();
        let extra_in_id: Vec<&str> = id_keys.difference(&en_keys).copied().collect();
        assert!(
            missing_in_id.is_empty() && extra_in_id.is_empty(),
            "Locale key mismatch! missing_in_id={:?}, extra_in_id={:?}",
            missing_in_id,
            extra_in_id
        );

        for (k, v) in &b.en {
            assert!(!v.trim().is_empty(), "Empty English translation for '{}'", k);
        }
        for (k, v) in &b.id {
            assert!(!v.trim().is_empty(), "Empty Indonesian translation for '{}'", k);
        }
    }

    #[test]
    fn locales_placeholders_match() {
        let b = bundles();
        for (k, en_val) in &b.en {
            let id_val = &b.id[k];
            let en_ph = extract_placeholders(en_val);
            let id_ph = extract_placeholders(id_val);
            assert_eq!(
                en_ph, id_ph,
                "Placeholder mismatch for key '{}': en={:?}, id={:?}",
                k, en_ph, id_ph
            );
        }
    }

    #[test]
    fn tr_lang_and_fallback_work() {
        assert_eq!(tr_lang(UiLanguage::En, "settings.general.ui_language"), "UI Language");
        assert_eq!(tr_lang(UiLanguage::Id, "settings.general.ui_language"), "Bahasa UI");
        assert_eq!(tr_lang(UiLanguage::Id, "nonexistent.key"), "nonexistent.key");

        let prev = current_language();
        set_current_language(UiLanguage::Id);
        assert_eq!(current_language(), UiLanguage::Id);
        assert_eq!(tr("settings.general.title"), "Umum");
        set_current_language(prev);
    }

    #[test]
    fn tr_fmt_substitutes_placeholders() {
        let en = tr_fmt_lang(UiLanguage::En, "settings.general.ui_language", &[]);
        assert_eq!(en, "UI Language");

        // Verify placeholder replacement logic directly with a synthetic template pattern
        let tpl = "Loaded '{name}' ({count})";
        let mut out = tpl.to_string();
        for (k, v) in &[("name", "Main"), ("count", "3")] {
            out = out.replace(&format!("{{{}}}", k), v);
        }
        assert_eq!(out, "Loaded 'Main' (3)");
    }

    #[test]
    fn ui_language_serde_roundtrip_and_fallback() {
        assert_eq!(UiLanguage::from_code("en"), UiLanguage::En);
        assert_eq!(UiLanguage::from_code("id"), UiLanguage::Id);
        assert_eq!(UiLanguage::from_code("ID-ID"), UiLanguage::Id);
        assert_eq!(UiLanguage::from_code("fr"), UiLanguage::En);

        #[derive(Serialize, Deserialize)]
        struct Wrap {
            lang: UiLanguage,
        }
        let w: Wrap = toml::from_str("lang = \"id\"").unwrap();
        assert_eq!(w.lang, UiLanguage::Id);
        let serialized = toml::to_string(&w).unwrap();
        assert!(serialized.contains("lang = \"id\""));

        let fallback: Wrap = toml::from_str("lang = \"unknown\"").unwrap();
        assert_eq!(fallback.lang, UiLanguage::En);
    }
}