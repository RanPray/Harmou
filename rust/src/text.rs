//! The app's texts, from the same string files as Android's resources.
use crate::locale::Locale;
use std::collections::HashMap;
use std::sync::OnceLock;

type Table = HashMap<&'static str, String>;

fn parse(xml: &'static str) -> Table {
    xml.lines()
        .filter_map(|l| l.trim().strip_prefix("<string name=\"harmou_")?.strip_suffix("</string>")?.split_once("\">"))
        .map(|(key, text)| (key, text.replace("&amp;", "&")))
        .collect()
}

/// The text for `key`, in English where a language lacks it.
pub fn text(locale: Locale, key: &str) -> &'static str {
    static TABLES: OnceLock<[Table; 7]> = OnceLock::new();
    macro_rules! table { ($dir:literal) => { parse(include_str!(concat!("../../app/src/main/res/", $dir, "/harmou.xml"))) }; }
    let tables = TABLES.get_or_init(|| [table!("values"), table!("values-id"), table!("values-ar"), table!("values-ja"), table!("values-vi"), table!("values-zh-rCN"), table!("values-zh-rTW")]);
    tables[locale as usize].get(key).or_else(|| tables[0].get(key)).map_or("", |s| s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_text() {
        let keys = parse(include_str!("../../app/src/main/res/values/harmou.xml"));
        for locale in Locale::ALL.into_iter().skip(1) {
            for (key, english) in &keys {
                let other = text(locale, key);
                assert!(!other.is_empty() && !other.contains('\''), "{locale:?} {key}");
                assert_eq!(other.matches('%').count(), english.matches('%').count(), "{locale:?} {key}");
                assert!(other != english || ["firmware", "version", "remove_short", "system", "gpu_turnip", "gpu_panvk"].contains(key), "{locale:?} {key} is not translated");
            }
        }
    }
}
