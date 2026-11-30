//! Translations of the interface (Ditto: `CMultiLanguage` and the files of its Language folder).
//!
//! The interface is written in British English, and that text is the key: a [`Catalogue`] maps
//! an English string to its translation, and a string it does not hold is shown in English, so
//! nothing is ever blank (Ditto does the same: an item without a translation keeps its text).
//!
//! The catalogues are the files in `ui/lang/`, one per language. `tools/i18n_convert.py` makes
//! them from Ditto's own language files and carries a translation over only where the English
//! text is one Ditto-RS uses; nothing is translated by machine. They are built into the program
//! here, and the interface (`ui/i18n.js`) reads the same files by the same rules.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The language the interface is written in. It has no catalogue.
pub const SOURCE_LANGUAGE: &str = "en";

/// Every catalogue in `ui/lang/`, by its code. A test checks this list against the folder.
macro_rules! catalogues {
    ($($code:literal),* $(,)?) => {
        &[$(($code, include_str!(concat!("../../../ui/lang/", $code, ".json")))),*]
    };
}

const CATALOGUE_FILES: &[(&str, &str)] = catalogues![
    "bg", "cs", "da", "de", "el", "es", "fa", "fi", "fr", "he", "hr", "hu", "it", "ja", "ko", "nl", "pl", "pt-BR", "pt-PT", "ro", "ru", "sk", "sl", "sv",
    "ta", "tr", "uk", "zh-Hans", "zh-Hant",
];
/// The list of languages, as `tools/i18n_convert.py` writes it beside the catalogues.
const LANGUAGE_LIST: &str = include_str!("../../../ui/lang/index.json");

/// Which way a language is written. Hebrew and Persian run right to left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Ltr,
    Rtl,
}

/// One language in the list the options offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageInfo {
    /// Its BCP 47 code ("de", "pt-BR", "zh-Hans"): the name of its catalogue and the value of the
    /// `language` setting.
    pub code: String,
    /// The language's own name ("Deutsch").
    pub name: String,
    pub english_name: String,
    #[serde(default)]
    pub direction: Direction,
    /// Who translated it, as Ditto's language file credits them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub translators: String,
    /// How many of the interface's strings it translates.
    #[serde(default)]
    pub translated: usize,
}

/// The languages there are (`ui/lang/index.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageList {
    /// How many strings the interface has: what `translated` is out of.
    #[serde(default)]
    pub strings: usize,
    pub languages: Vec<LanguageInfo>,
}

/// Where a catalogue's translations come from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogueSource {
    /// "Ditto".
    pub project: String,
    /// The Ditto release the language file was taken from.
    pub version: String,
    /// The language file ("Deutsch.xml") and the version its translator gave it.
    pub file: String,
    pub file_version: String,
    /// The licence the translations come under: Ditto's.
    pub licence: String,
}

/// The language of a catalogue and the people to thank for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogueLanguage {
    pub code: String,
    pub name: String,
    pub english_name: String,
    #[serde(default)]
    pub direction: Direction,
    /// The Author of Ditto's language file, as written there.
    #[serde(default)]
    pub translators: String,
    /// The Notes of Ditto's language file.
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub source: CatalogueSource,
}

/// The translations of one language: English text to translated text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Catalogue {
    pub language: CatalogueLanguage,
    strings: HashMap<String, String>,
}

/// A catalogue as it is on disk: anything may stand where a translation should.
#[derive(Deserialize)]
struct CatalogueFile {
    language: CatalogueLanguage,
    strings: HashMap<String, serde_json::Value>,
}

impl Catalogue {
    /// Read a catalogue. Entries that are not text, that are empty or that lost a placeholder of
    /// their English are left out, so that those strings fall back to English.
    pub fn parse(json: &str) -> Result<Catalogue> {
        let file: CatalogueFile = serde_json::from_str(json)?;
        if !is_code(&file.language.code) {
            return Err(Error::Invalid(format!("“{}” is not a language code", file.language.code)));
        }
        let strings = file
            .strings
            .into_iter()
            .filter_map(|(english, value)| match value {
                serde_json::Value::String(translated) if !translated.trim().is_empty() && placeholders(&english) == placeholders(&translated) => Some((english, translated)),
                _ => None,
            })
            .collect();
        Ok(Catalogue { language: file.language, strings })
    }

    /// The translation of `english`, or `english` itself when there is none.
    pub fn translate<'a>(&'a self, english: &'a str) -> &'a str {
        self.strings.get(english).map_or(english, String::as_str)
    }

    /// How many strings the catalogue translates.
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// The English strings it translates, in no particular order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.strings.keys().map(String::as_str)
    }
}

/// The names of the `{name}` placeholders of a string, sorted and without repeats.
pub fn placeholders(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        if let Some(name) = placeholder_name(rest) {
            names.push(name);
            rest = &rest[name.len() + 1..];
        }
    }
    names.sort_unstable();
    names.dedup();
    names
}

/// `text` is what follows a `{`: the name, if a `}` closes it and it is made of letters, digits
/// and underscores.
fn placeholder_name(text: &str) -> Option<&str> {
    let close = text.find('}')?;
    let name = &text[..close];
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).then_some(name)
}

/// Fill the `{name}` placeholders of `template`. One that `params` does not name is left as it
/// is written, so a mistake shows instead of vanishing.
pub fn format(template: &str, params: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match placeholder_name(after).and_then(|name| params.iter().find(|(key, _)| *key == name).map(|(_, value)| (name, value))) {
            Some((name, value)) => {
                out.push_str(&value.to_string());
                rest = &after[name.len() + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether `code` has the shape of a language code ("de", "pt-BR", "zh-Hans"), so that it can
/// name a file: up to four parts of up to eight letters and digits.
fn is_code(code: &str) -> bool {
    let mut parts = 0;
    code.split('-').all(|part| {
        parts += 1;
        (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    }) && parts <= 4
}

fn embedded() -> &'static [Catalogue] {
    static CATALOGUES: OnceLock<Vec<Catalogue>> = OnceLock::new();
    CATALOGUES.get_or_init(|| {
        CATALOGUE_FILES
            .iter()
            .filter_map(|(code, json)| match Catalogue::parse(json) {
                Ok(catalogue) => Some(catalogue),
                Err(e) => {
                    // The tests read every catalogue, so this cannot happen in a build that passed them.
                    log::error!("the {code} translation cannot be read: {e}");
                    None
                }
            })
            .collect()
    })
}

/// The catalogue of a language, by its code in any mix of capitals. `None` for English, which
/// needs none, and for a language there is no catalogue for.
pub fn catalogue(code: &str) -> Option<&'static Catalogue> {
    let code = code.trim();
    embedded().iter().find(|c| c.language.code.eq_ignore_ascii_case(code))
}

/// The languages the options offer, with English among them.
pub fn language_list() -> &'static LanguageList {
    static LIST: OnceLock<LanguageList> = OnceLock::new();
    LIST.get_or_init(|| {
        serde_json::from_str(LANGUAGE_LIST).unwrap_or_else(|e| {
            log::error!("the list of languages cannot be read: {e}");
            LanguageList { strings: 0, languages: Vec::new() }
        })
    })
}

/// The code to use for the `language` setting: `code` as its catalogue spells it, or English
/// when there is no such language.
pub fn resolve(code: &str) -> &'static str {
    catalogue(code).map_or(SOURCE_LANGUAGE, |c| c.language.code.as_str())
}

/// Marks a string for translation where it is written down, for text that is translated where it
/// is shown (a label handed to the interface). `tools/i18n_extract.py` reads these calls.
pub const fn mark(english: &'static str) -> &'static str {
    english
}

/// Translates into one language: for the text the program itself shows (the tray menu).
#[derive(Debug, Clone, Copy)]
pub struct Translator {
    catalogue: Option<&'static Catalogue>,
}

impl Translator {
    /// For the language with this code. An unknown code, like "en", gives English.
    pub fn new(code: &str) -> Translator {
        Translator { catalogue: catalogue(code) }
    }

    /// The code of the language in use.
    pub fn language(&self) -> &'static str {
        self.catalogue.map_or(SOURCE_LANGUAGE, |c| c.language.code.as_str())
    }

    pub fn direction(&self) -> Direction {
        self.catalogue.map_or(Direction::Ltr, |c| c.language.direction)
    }

    /// `english` in this language, or `english` itself where the language has no translation.
    pub fn t<'a>(&self, english: &'a str) -> &'a str {
        match self.catalogue {
            Some(catalogue) => catalogue.translate(english),
            None => english,
        }
    }

    /// Like [`Translator::t`], then with the `{name}` placeholders filled in.
    pub fn t_with(&self, english: &str, params: &[(&str, &dyn Display)]) -> String {
        format(self.t(english), params)
    }

    /// For a count: `one` when it is 1, otherwise `other`. Both may use `{count}`.
    pub fn tn(&self, one: &str, other: &str, count: u64, params: &[(&str, &dyn Display)]) -> String {
        let mut all: Vec<(&str, &dyn Display)> = vec![("count", &count)];
        all.extend_from_slice(params);
        format(self.t(if count == 1 { one } else { other }), &all)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const SAMPLE: &str = r#"{
        "language": { "code": "xx", "name": "Xxish", "english_name": "Test", "direction": "rtl", "translators": "A. Translator" },
        "strings": {
            "Paste": "Etsap",
            "Delete {count} clips?": "{count} spilc eteled?",
            "Moved to {name}": "Devom",
            "Empty": "  ",
            "Number": 7,
            "Nothing": null
        }
    }"#;

    fn params<'a>(pairs: &'a [(&'a str, String)]) -> Vec<(&'a str, &'a dyn Display)> {
        pairs.iter().map(|(k, v)| (*k, v as &dyn Display)).collect()
    }

    #[test]
    fn a_missing_string_stays_english() {
        let c = Catalogue::parse(SAMPLE).unwrap();
        assert_eq!(c.translate("Paste"), "Etsap");
        assert_eq!(c.translate("Paste Plain Text Only"), "Paste Plain Text Only");
        assert_eq!(c.translate(""), "");
        // The key is the exact text: capitals and spaces count.
        assert_eq!(c.translate("paste"), "paste");
        assert_eq!(c.translate("Paste "), "Paste ");
    }

    #[test]
    fn empty_wrong_and_incomplete_entries_are_left_out() {
        let c = Catalogue::parse(SAMPLE).unwrap();
        // Blank, a number, null: not translations.
        for english in ["Empty", "Number", "Nothing"] {
            assert_eq!(c.translate(english), english);
        }
        // A translation that lost its placeholder would swallow the value: English is shown.
        assert_eq!(c.translate("Moved to {name}"), "Moved to {name}");
        assert_eq!(c.len(), 2);
        assert!(!c.is_empty());
        assert_eq!(c.keys().collect::<BTreeSet<_>>(), BTreeSet::from(["Delete {count} clips?", "Paste"]));
        assert_eq!(c.language.direction, Direction::Rtl);
        assert_eq!(c.language.translators, "A. Translator");
    }

    #[test]
    fn what_is_not_a_catalogue_is_an_error_not_a_panic() {
        for bad in ["", "not json", "[]", "{}", r#"{"strings": {}}"#, r#"{"language": {"code": "de", "name": "D", "english_name": "G"}}"#, r#"{"language": {"code": "de", "name": "D", "english_name": "G"}, "strings": []}"#] {
            assert!(Catalogue::parse(bad).is_err(), "{bad}");
        }
        // The code names a file, so it must look like a code.
        for code in ["", "../de", "de/..", "de.json", "a-b-c-d-e", "abcdefghi", "d e", "dé"] {
            let json = format!(r#"{{"language": {{"code": {}, "name": "D", "english_name": "G"}}, "strings": {{}}}}"#, serde_json::to_string(code).unwrap());
            assert!(Catalogue::parse(&json).is_err(), "{code:?}");
        }
        let ok = r#"{"language": {"code": "zh-Hans", "name": "D", "english_name": "G"}, "strings": {}, "something_new": 1}"#;
        let c = Catalogue::parse(ok).unwrap();
        assert!(c.is_empty());
        assert_eq!(c.language.direction, Direction::Ltr);
    }

    #[test]
    fn placeholders_are_filled_and_unknown_ones_are_kept() {
        let seven = 7;
        assert_eq!(format("Delete {count} clips?", &[("count", &seven)]), "Delete 7 clips?");
        assert_eq!(format("{a}{b}{a}", &[("a", &"x"), ("b", &"y")]), "xyx");
        assert_eq!(format("Moved to {name}", &[]), "Moved to {name}");
        assert_eq!(format("{name} and {other}", &[("name", &"A")]), "A and {other}");
        // Not placeholders: no name, a space, no closing brace, a brace inside.
        for plain in ["{}", "{ name }", "{name", "name}", "{{name}", "{na me}", "100%", "{a-b}"] {
            let filled = format(plain, &[("name", &"X"), ("a", &"X")]);
            assert_eq!(filled, if plain == "{{name}" { "{X".to_string() } else { plain.to_string() }, "{plain}");
        }
        // A value is put in as it is: it is not read again for placeholders.
        assert_eq!(format("{a}", &[("a", &"{b}"), ("b", &"no")]), "{b}");
        assert_eq!(format("“{name}” → {name}", &[("name", &"Žluťoučký 剪贴板")]), "“Žluťoučký 剪贴板” → Žluťoučký 剪贴板");
        assert_eq!(format("", &[("a", &"x")]), "");
    }

    #[test]
    fn placeholder_names_are_found() {
        assert_eq!(placeholders("Delete {count} clips?"), ["count"]);
        assert_eq!(placeholders("{b} {a} {b} {a_1}"), ["a", "a_1", "b"]);
        assert!(placeholders("no placeholders: {}, { x }, {x").is_empty());
        assert_eq!(placeholders("{{name}"), ["name"]);
    }

    /// The same cases the interface is tested with (tests/ui/i18n.test.mjs): both sides must
    /// give the same text for the same catalogue.
    #[test]
    fn rust_and_the_interface_translate_alike() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../../tests/ui/fixtures/lookup-cases.json")).unwrap();
        let catalogue = Catalogue::parse(&cases["catalogue"].to_string()).unwrap();
        let list = cases["cases"].as_array().unwrap();
        assert!(list.len() >= 10);
        for case in list {
            let english = case["english"].as_str().unwrap();
            let pairs: Vec<(&str, String)> = case["params"]
                .as_object()
                .map(|o| o.iter().map(|(k, v)| (k.as_str(), v.as_str().map_or_else(|| v.to_string(), str::to_string))).collect())
                .unwrap_or_default();
            assert_eq!(format(catalogue.translate(english), &params(&pairs)), case["expected"].as_str().unwrap(), "{english}");
        }
    }

    #[test]
    fn every_catalogue_in_the_folder_is_built_in() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/lang");
        let on_disk: BTreeSet<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".json") && name != "index.json")
            .map(|name| name.trim_end_matches(".json").to_string())
            .collect();
        let listed: BTreeSet<String> = CATALOGUE_FILES.iter().map(|(code, _)| code.to_string()).collect();
        assert_eq!(listed, on_disk, "CATALOGUE_FILES in i18n.rs must name every file of ui/lang");
        assert_eq!(listed.len(), CATALOGUE_FILES.len(), "a code is listed twice");
        assert_eq!(embedded().len(), CATALOGUE_FILES.len(), "a catalogue could not be read");
    }

    #[test]
    fn every_catalogue_is_complete_and_says_who_translated_it() {
        for ((code, json), catalogue) in CATALOGUE_FILES.iter().zip(embedded()) {
            let language = &catalogue.language;
            assert_eq!(&language.code, code, "the code is the file's name");
            assert!(!language.name.trim().is_empty() && !language.english_name.trim().is_empty(), "{code}: names");
            assert!(!language.translators.trim().is_empty(), "{code}: the translators are credited");
            assert_eq!(language.source.project, "Ditto", "{code}");
            assert!(!language.source.version.is_empty() && language.source.file.ends_with(".xml") && !language.source.licence.is_empty(), "{code}: source");
            assert!(!catalogue.is_empty(), "{code} translates nothing");
            // Nothing was dropped on reading: no empty value, no lost placeholder, nothing but text.
            let raw: serde_json::Value = serde_json::from_str(json).unwrap();
            assert_eq!(raw["strings"].as_object().unwrap().len(), catalogue.len(), "{code}: an entry was left out as unusable");
            for english in catalogue.keys() {
                let translated = catalogue.translate(english);
                assert_ne!(translated, english, "{code}: {english:?} is not translated");
                assert_eq!(translated, translated.trim(), "{code}: {english:?}");
            }
        }
        // Hebrew and Persian are written from right to left, the rest from left to right.
        let rtl: Vec<&str> = embedded().iter().filter(|c| c.language.direction == Direction::Rtl).map(|c| c.language.code.as_str()).collect();
        assert_eq!(rtl, ["fa", "he"]);
    }

    #[test]
    fn the_list_of_languages_matches_the_catalogues() {
        let list = language_list();
        assert!(list.strings > 0);
        assert_eq!(list.languages.len(), embedded().len() + 1, "every catalogue and English");
        let english = list.languages.iter().find(|l| l.code == SOURCE_LANGUAGE).expect("English is in the list");
        assert_eq!((english.name.as_str(), english.direction, english.translated), ("English", Direction::Ltr, list.strings));
        for catalogue in embedded() {
            let language = &catalogue.language;
            let entry = list.languages.iter().find(|l| l.code == language.code).unwrap_or_else(|| panic!("{} is not in index.json", language.code));
            assert_eq!((&entry.name, &entry.english_name, entry.direction, &entry.translators), (&language.name, &language.english_name, language.direction, &language.translators));
            assert_eq!(entry.translated, catalogue.len(), "{}", language.code);
            assert!(entry.translated <= list.strings);
        }
        let codes: BTreeSet<&str> = list.languages.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes.len(), list.languages.len(), "a language is listed twice");
    }

    #[test]
    fn a_language_is_found_by_its_code_and_anything_else_is_english() {
        assert_eq!(resolve("de"), "de");
        assert_eq!(resolve("DE"), "de");
        assert_eq!(resolve(" pt-br "), "pt-BR");
        assert_eq!(resolve("ZH-HANS"), "zh-Hans");
        for unknown in ["", "en", "EN", "xx", "de-DE", "deutsch", "../de", "de.json", "index"] {
            assert_eq!(resolve(unknown), SOURCE_LANGUAGE, "{unknown:?}");
            assert!(catalogue(unknown).is_none(), "{unknown:?}");
        }
    }

    #[test]
    fn the_translator_falls_back_to_english() {
        let english = Translator::new("en");
        assert_eq!(english.language(), "en");
        assert_eq!(english.direction(), Direction::Ltr);
        assert_eq!(english.t("Show Quick Paste"), "Show Quick Paste");
        assert_eq!(Translator::new("no such language").t("Exit"), "Exit");

        let german = Translator::new("de");
        assert_eq!(german.language(), "de");
        // From Ditto's Deutsch.xml.
        assert_eq!(german.t("Cancel"), "Abbrechen");
        assert_eq!(german.t("Options…"), "Optionen…");
        // Not in Ditto: Ditto-RS's own text stays as it is written.
        assert_eq!(german.t("A string Ditto never had"), "A string Ditto never had");
        assert_eq!(german.t_with("A string with {count} in it", &[("count", &3)]), "A string with 3 in it");
        assert_eq!(Translator::new("he").direction(), Direction::Rtl);
        assert_eq!(Translator::new("FA").direction(), Direction::Rtl);
        assert_eq!(mark("Paste"), "Paste");
    }

    /// The `language` setting (crate::settings): kept here with the rest of the translations.
    #[test]
    fn the_language_setting_is_english_until_one_is_chosen() {
        assert_eq!(crate::Settings::default().language, "en");
        // A code is kept in the spelling of its catalogue; what is not a language becomes English.
        for (given, kept) in [("de", "de"), ("DE", "de"), ("pt-br", "pt-BR"), ("zh-hant", "zh-Hant"), ("en", "en"), ("", "en"), ("klingon", "en"), ("../de", "en")] {
            let mut s = crate::Settings { language: given.into(), ..Default::default() };
            s.normalize();
            assert_eq!(s.language, kept, "{given:?}");
        }
        // A settings file from before there were translations has no language: English.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"max_entries": 7}"#).unwrap();
        assert_eq!(crate::Settings::load(&path).language, "en");
        // The choice is saved and read back, and a file that names no real language still loads.
        crate::Settings { language: "fa".into(), ..Default::default() }.save(&path).unwrap();
        assert_eq!(crate::Settings::load(&path).language, "fa");
        std::fs::write(&path, r#"{"language": "xx", "max_entries": 7}"#).unwrap();
        let loaded = crate::Settings::load(&path);
        assert_eq!((loaded.language.as_str(), loaded.max_entries), ("en", 7));
        // Not text at all: the file is invalid as a whole, as for any other option.
        std::fs::write(&path, r#"{"language": 5}"#).unwrap();
        assert_eq!(crate::Settings::load(&path), crate::Settings::default());
    }

    #[test]
    fn counts_choose_between_two_strings() {
        let t = Translator::new("en");
        assert_eq!(t.tn("Delete this clip?", "Delete {count} clips?", 1, &[]), "Delete this clip?");
        assert_eq!(t.tn("Delete this clip?", "Delete {count} clips?", 3, &[]), "Delete 3 clips?");
        assert_eq!(t.tn("{count} clip in {group}", "{count} clips in {group}", 0, &[("group", &"Tips")]), "0 clips in Tips");
        assert_eq!(t.tn("{count} clip in {group}", "{count} clips in {group}", 1, &[("group", &"Tips")]), "1 clip in Tips");
    }

    #[test]
    fn the_command_output_has_the_shape_of_the_files() {
        let german = catalogue("de").unwrap();
        let json = serde_json::to_value(german).unwrap();
        assert_eq!(json["language"]["code"], "de");
        assert_eq!(json["language"]["direction"], "ltr");
        assert_eq!(json["strings"]["Cancel"], "Abbrechen");
        // What the interface is handed can be read back as a catalogue.
        assert_eq!(&Catalogue::parse(&json.to_string()).unwrap(), german);
        let list = serde_json::to_value(language_list()).unwrap();
        assert!(list["strings"].as_u64().unwrap() > 0);
        assert!(list["languages"].as_array().unwrap().iter().any(|l| l["code"] == "he" && l["direction"] == "rtl"));
    }
}
