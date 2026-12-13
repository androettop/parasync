//! Translations.
//!
//! Texts live in `locales/<language>.yml`, one `key: text` per line, and are
//! embedded in the binary. `{name}` in a text is replaced by an argument.
//! Keys missing from a language fall back to English.

use gpui::SharedString;
use parasync_core::instruments;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::LazyLock;

/// Languages the app is translated to: code, file and native name.
pub const LANGUAGES: &[(&str, &str, &str)] =
    &[("en", include_str!("../locales/en.yml"), "English"), ("es", include_str!("../locales/es.yml"), "Español")];

type Catalog = HashMap<String, String>;

static CATALOGS: LazyLock<Vec<Catalog>> = LazyLock::new(|| {
    LANGUAGES
        .iter()
        .map(|(code, text, _)| serde_yaml::from_str(text).unwrap_or_else(|err| panic!("locales/{code}.yml: {err}")))
        .collect()
});

/// Index in [`LANGUAGES`] of the language in use.
static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Uses `code` ("es", "en-US", …), or the system language when `None`.
/// Unknown languages fall back to English.
pub fn set_language(code: Option<&str>) {
    let system = sys_locale::get_locale();
    let code = code.or(system.as_deref()).unwrap_or("en");
    let base = code.split(['-', '_']).next().unwrap_or(code).to_ascii_lowercase();
    CURRENT.store(LANGUAGES.iter().position(|(c, ..)| *c == base).unwrap_or(0), Relaxed);
}

fn lookup(key: &str) -> Option<&'static str> {
    let catalogs: &'static [Catalog] = &CATALOGS;
    catalogs[CURRENT.load(Relaxed)].get(key).or_else(|| catalogs[0].get(key)).map(String::as_str)
}

/// Text of `key` in the current language.
pub fn t(key: &str) -> SharedString {
    match lookup(key) {
        Some(text) => SharedString::new_static(text),
        None => {
            debug_assert!(false, "missing translation: {key}");
            SharedString::from(key.to_string())
        }
    }
}

/// Text of `key` with each `{name}` replaced by its value.
pub fn t_with(key: &str, args: &[(&str, &dyn Display)]) -> SharedString {
    let mut text = t(key).to_string();
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), &value.to_string());
    }
    text.into()
}

/// Error message: `key` with `{error}` replaced by the error and its causes.
pub fn error(key: &str, err: &anyhow::Error) -> SharedString {
    t_with(key, &[("error", &format!("{err:#}"))])
}

/// `key.one` or `key.other` depending on `count`, which fills `{count}`.
pub fn t_count(key: &str, count: usize) -> SharedString {
    let key = if count == 1 { format!("{key}.one") } else { format!("{key}.other") };
    t_with(&key, &[("count", &count)])
}

/// Name of an instrument class in the current language.
pub fn instrument(class: &str) -> SharedString {
    match lookup(&format!("instrument.{class}")) {
        Some(text) => SharedString::new_static(text),
        None => instruments::display_name(class).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_language_has_the_same_keys() {
        let english: BTreeSet<_> = CATALOGS[0].keys().collect();
        for (i, (code, ..)) in LANGUAGES.iter().enumerate().skip(1) {
            let keys: BTreeSet<_> = CATALOGS[i].keys().collect();
            assert_eq!(english.difference(&keys).collect::<Vec<_>>(), Vec::<&&String>::new(), "missing in {code}");
            assert_eq!(keys.difference(&english).collect::<Vec<_>>(), Vec::<&&String>::new(), "unused in {code}");
        }
    }

    #[test]
    fn every_key_used_in_the_code_exists() {
        let pattern = ["t(\"", "t_with(\"", "t_count(\"", "error(\""];
        let mut missing = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(path) = stack.pop() {
            if path.is_dir() {
                stack.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            for call in pattern {
                for (start, _) in source.match_indices(call) {
                    // Skip other functions whose name ends the same way.
                    if source[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let rest = &source[start + call.len()..];
                    let key = &rest[..rest.find('"').unwrap()];
                    let found = if call == "t_count(\"" {
                        CATALOGS[0].contains_key(&format!("{key}.one"))
                            && CATALOGS[0].contains_key(&format!("{key}.other"))
                    } else {
                        CATALOGS[0].contains_key(key)
                    };
                    if !found {
                        missing.push(format!("{}: {key}", path.display()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "missing keys:\n{}", missing.join("\n"));
    }

    #[test]
    fn languages_fall_back_to_english() {
        set_language(Some("es-AR"));
        assert_eq!(t("tab.library"), "Biblioteca");
        assert_eq!(t_count("library.songs", 1), "1 canción");
        assert_eq!(instrument("BP_Snare_C"), "Caja");
        set_language(Some("fr"));
        assert_eq!(t("tab.library"), "Library");
        assert_eq!(t_with("sheet.charted_by", &[("name", &"Ana")]), "Charted by Ana");
        set_language(Some("en"));
    }
}
