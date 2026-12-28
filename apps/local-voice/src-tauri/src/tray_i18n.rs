//! Tray menu internationalization
//!
//! Everything is auto-generated at compile time by build.rs from the
//! frontend locale files (src/i18n/locales/*/translation.json).
//!
//! The English translation.json is the single source of truth:
//! - TrayStrings struct fields are derived from the English "tray" keys
//! - Only the languages released in src/i18n/languages.json are compiled in
//!
//! To add a new tray menu item:
//! 1. Add the key to en/translation.json under "tray"
//! 2. Add translations to every released locale file (the build fails otherwise)
//! 3. Update tray.rs to use the new field (e.g., strings.new_field)

use once_cell::sync::Lazy;
use std::collections::HashMap;

// Include the auto-generated TrayStrings struct and TRANSLATIONS static
include!(concat!(env!("OUT_DIR"), "/tray_translations.rs"));

/// Released interface language (`freigegeben` in src/i18n/languages.json).
pub fn is_released_language(code: &str) -> bool {
    RELEASED_LANGUAGES.contains(&code)
}

/// Get localized tray menu strings based on the system locale.
///
/// Lookup order: exact locale → Chinese script/region fallback → language code → English.
/// The table only holds released languages, so every other language resolves to English.
pub fn get_tray_translations(locale: Option<String>) -> TrayStrings {
    lookup(&TRANSLATIONS, locale.as_deref())
        .or_else(|| TRANSLATIONS.get("en"))
        .cloned()
        .expect("English translations must exist")
}

/// Entry of `table` for a locale, `None` when the table lacks the language.
fn lookup<'a, T>(table: &'a HashMap<&'static str, T>, locale: Option<&str>) -> Option<&'a T> {
    let normalized = locale.unwrap_or("en").to_lowercase().replace('_', "-");
    let subtags: Vec<_> = normalized.split('-').collect();
    let language = subtags.first().copied().unwrap_or("en");
    let is_hant = subtags.contains(&"hant");
    let is_hans = subtags.contains(&"hans");
    let is_traditional_region = ["tw", "hk", "mo"]
        .iter()
        .any(|region| subtags.contains(region));

    let exact_match = table
        .iter()
        .find_map(|(code, entry)| code.eq_ignore_ascii_case(&normalized).then_some(entry));
    let fallback = match language {
        "zh" if is_hant || (!is_hans && is_traditional_region) => "zh-TW",
        // Cantonese uses Traditional Chinese unless explicitly tagged as Hans.
        "yue" if is_hans => "zh",
        "yue" => "zh-TW",
        _ => language,
    };

    exact_match.or_else(|| table.get(fallback))
}

#[cfg(test)]
mod tests {
    use super::{
        get_tray_translations, is_released_language, lookup, RELEASED_LANGUAGES, TRANSLATIONS,
    };
    use std::collections::HashMap;

    #[test]
    fn resolves_locale_fallbacks() {
        // Own table: the rules must hold for languages that are released later, too.
        let table: HashMap<&'static str, &'static str> = ["en", "fr", "zh", "zh-TW"]
            .into_iter()
            .map(|code| (code, code))
            .collect();
        for (locale, expected) in [
            ("zh-Hant-TW", "zh-TW"),
            ("zh-Hant-HK", "zh-TW"),
            ("zh-HK", "zh-TW"),
            ("zh-MO", "zh-TW"),
            ("ZH-TW", "zh-TW"),
            ("zh_Hant_TW", "zh-TW"),
            ("zh-Hans-CN", "zh"),
            ("yue-Hant-HK", "zh-TW"),
            ("yue-Hans-CN", "zh"),
            ("fr-FR", "fr"),
            ("xx-YY", "en"),
        ] {
            assert_eq!(
                lookup(&table, Some(locale)).copied().unwrap_or("en"),
                expected,
                "{locale} should resolve to {expected}"
            );
        }
    }

    #[test]
    fn unreleased_languages_get_the_english_tray() {
        assert_eq!(TRANSLATIONS.len(), RELEASED_LANGUAGES.len());
        assert!(is_released_language("de") && is_released_language("en"));
        assert!(!is_released_language("fr") && !is_released_language("de-DE"));
        let tray = |locale: &str| format!("{:?}", get_tray_translations(Some(locale.into())));
        for locale in ["fr-FR", "ar", "he", "zh-Hant-TW", "xx"] {
            assert_eq!(
                tray(locale),
                format!("{:?}", TRANSLATIONS["en"]),
                "{locale}"
            );
        }
        assert_eq!(tray("de-CH"), format!("{:?}", TRANSLATIONS["de"]));
    }
}
