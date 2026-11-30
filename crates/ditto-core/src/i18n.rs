//! Translations of the interface (Ditto: `CMultiLanguage` and the files of its Language folder).
//!
//! The interface is written in British English, and that text is the key: a [`Catalogue`] maps
//! an English string to its translation, and a string it does not hold is shown in English, so
//! nothing is ever blank (Ditto does the same: an item without a translation keeps its text).
//!
//! The catalogues are the files in `ui/lang/`, one per language. `tools/i18n_convert.py` makes
//! them: from Ditto's own language files where the English text is one Ditto-RS uses, and from
//! `tools/i18n/machine/` for the rest, which was translated by machine. The two are kept apart
//! in the file, and what a person wrote goes before what a machine did. The interface
//! (`ui/i18n.js`) reads the same files by the same rules.
//!
//! The program holds the files once, compressed, among the pages of the interface. It says here
//! how to get at them ([`set_source`]), and a catalogue is read the first time it is needed.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Display;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The language the interface is written in. It has no catalogue.
pub const SOURCE_LANGUAGE: &str = "en";

/// Every catalogue in `ui/lang/`, by its code. A test checks this list against the folder.
const CODES: &[&str] = &[
    "bg", "cs", "da", "de", "el", "es", "fa", "fi", "fr", "he", "hr", "hu", "it", "ja", "ko", "nl", "pl", "pt-BR", "pt-PT", "ro", "sk", "sl", "sv",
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
    /// How many of the interface's strings Ditto's translators translated.
    #[serde(default)]
    pub translated: usize,
    /// How many of the others were translated by machine.
    #[serde(default)]
    pub machine: usize,
}

/// The languages there are (`ui/lang/index.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageList {
    /// How many strings the interface has: what `translated` and `machine` are out of.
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

/// A form of a word by the number it stands with, as Unicode (CLDR) names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    One,
    Two,
    Few,
    Many,
    Other,
}

/// The form a whole number takes in a language. The rules are Unicode's for the languages of
/// Ditto; `ui/i18n.js` has the same ones.
pub fn plural_category(code: &str, n: u64) -> Category {
    use Category::*;
    let (ten, hundred) = (n % 10, n % 100);
    let two_to_four = (2..=4).contains(&ten) && !(12..=14).contains(&hundred);
    let ends_in_one = ten == 1 && hundred != 11;
    match code {
        "ja" | "ko" | "zh-Hans" | "zh-Hant" => Other,
        "cs" | "sk" => match n {
            1 => One,
            2..=4 => Few,
            _ => Other,
        },
        "pl" if n == 1 => One,
        "pl" => if two_to_four { Few } else { Many },
        "uk" => if ends_in_one { One } else if two_to_four { Few } else { Many },
        "hr" => if ends_in_one { One } else if two_to_four { Few } else { Other },
        "sl" => match hundred {
            1 => One,
            2 => Two,
            3 | 4 => Few,
            _ => Other,
        },
        "ro" => match n {
            1 => One,
            _ if n == 0 || (1..=19).contains(&hundred) => Few,
            _ => Other,
        },
        "he" => match n {
            1 => One,
            2 => Two,
            _ => Other,
        },
        "fa" | "fr" | "pt-BR" => if n <= 1 { One } else { Other },
        _ => if n == 1 { One } else { Other },
    }
}

/// A translation: text, or the forms of a text that stands with a number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Text {
    Plain(String),
    /// Holds [`Category::Other`] at least.
    Forms(BTreeMap<Category, String>),
}

impl Text {
    /// Read what stands in a catalogue for `english`. Nothing when it cannot be used: it is not
    /// text, it is empty, or a placeholder of the English is missing.
    fn read(english: &str, value: serde_json::Value) -> Option<Text> {
        let usable = |text: &str| !text.trim().is_empty() && placeholders(english) == placeholders(text);
        match value {
            serde_json::Value::String(text) if usable(&text) => Some(Text::Plain(text)),
            serde_json::Value::Object(_) => {
                let forms: BTreeMap<Category, String> = serde_json::from_value(value).ok()?;
                (forms.contains_key(&Category::Other) && forms.values().all(|text| usable(text))).then_some(Text::Forms(forms))
            }
            _ => None,
        }
    }

    fn any(&self) -> &str {
        self.of(Category::Other)
    }

    fn of(&self, category: Category) -> &str {
        match self {
            Text::Plain(text) => text,
            Text::Forms(forms) => forms.get(&category).or_else(|| forms.get(&Category::Other)).map_or("", String::as_str),
        }
    }
}

/// The translations of one language: English text to translated text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Catalogue {
    pub language: CatalogueLanguage,
    strings: HashMap<String, Text>,
}

/// A catalogue as it is on disk: anything may stand where a translation should.
#[derive(Deserialize)]
struct CatalogueFile {
    language: CatalogueLanguage,
    /// What Ditto's translators wrote.
    strings: HashMap<String, serde_json::Value>,
    /// What was translated by machine.
    #[serde(default)]
    machine: HashMap<String, serde_json::Value>,
}

impl Catalogue {
    /// Read a catalogue. Entries that are not text, that are empty or that lost a placeholder of
    /// their English are left out, so that those strings fall back to English.
    pub fn parse(json: &str) -> Result<Catalogue> {
        let file: CatalogueFile = serde_json::from_str(json)?;
        if !is_code(&file.language.code) {
            return Err(Error::Invalid(format!("“{}” is not a language code", file.language.code)));
        }
        let mut strings = HashMap::with_capacity(file.strings.len() + file.machine.len());
        for (english, value) in file.strings.into_iter().chain(file.machine) {
            if strings.contains_key(&english) {
                continue;
            }
            if let Some(text) = Text::read(&english, value) {
                strings.insert(english, text);
            }
        }
        Ok(Catalogue { language: file.language, strings })
    }

    /// The translation of `english`, or `english` itself when there is none.
    pub fn translate<'a>(&'a self, english: &'a str) -> &'a str {
        self.strings.get(english).map_or(english, Text::any)
    }

    /// The form of `english` that stands with the number `n`.
    pub fn translate_for<'a>(&'a self, english: &'a str, n: u64) -> &'a str {
        self.strings.get(english).map_or(english, |text| text.of(plural_category(&self.language.code, n)))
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

/// How the text of a language's file is got at, by its code.
pub type Source = Box<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

static SOURCE: OnceLock<Source> = OnceLock::new();
static READ: Mutex<BTreeMap<&'static str, &'static Catalogue>> = Mutex::new(BTreeMap::new());

/// Say where the catalogues are. To be called once, before the first text is translated; until
/// then everything is English.
pub fn set_source(source: Source) {
    let _ = SOURCE.set(source);
}

/// The catalogue of a language, by its code in any mix of capitals. `None` for English, which
/// needs none, and for a language there is no catalogue for.
pub fn catalogue(code: &str) -> Option<&'static Catalogue> {
    let code = known(code)?;
    let mut read = READ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(found) = read.get(code) {
        return Some(found);
    }
    let bytes = SOURCE.get()?(code)?;
    match std::str::from_utf8(&bytes).map_err(|e| e.to_string()).and_then(|json| Catalogue::parse(json).map_err(|e| e.to_string())) {
        // Kept for as long as the program runs: there are few languages, and one is in use.
        Ok(found) => Some(*read.entry(code).or_insert(Box::leak(Box::new(found)))),
        Err(e) => {
            // The tests read every catalogue, so this cannot happen in a build that passed them.
            log::error!("the {code} translation cannot be read: {e}");
            None
        }
    }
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

/// The code of a language there is a catalogue for, as its file spells it.
fn known(code: &str) -> Option<&'static str> {
    let code = code.trim();
    CODES.iter().find(|known| known.eq_ignore_ascii_case(code)).copied()
}

/// The code to use for the `language` setting: `code` as its catalogue spells it, or English
/// when there is no such language.
pub fn resolve(code: &str) -> &'static str {
    known(code).unwrap_or(SOURCE_LANGUAGE)
}

/// Marks a string for translation where it is written down, for text that is translated where it
/// is shown (a label handed to the interface). `tools/i18n_extract.py` reads these calls.
pub const fn mark(english: &'static str) -> &'static str {
    english
}

/// Something to tell a person: an English text (a key of the catalogues) and the values of its
/// `{name}` placeholders, so that it can be translated where it is shown. As text it is English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    english: &'static str,
    values: Vec<(&'static str, String)>,
}

impl Message {
    pub fn new(english: &'static str) -> Message {
        Message { english, values: Vec::new() }
    }

    pub fn with(mut self, name: &'static str, value: impl Display) -> Message {
        self.values.push((name, value.to_string()));
        self
    }

    pub fn translated(&self, t: &Translator) -> String {
        let values: Vec<(&str, &dyn Display)> = self.values.iter().map(|(name, value)| (*name, value as &dyn Display)).collect();
        t.t_with(self.english, &values)
    }
}

impl Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.translated(&Translator { catalogue: None }))
    }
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

    /// For a count: `one` when it is 1, otherwise `other`, in the form the language has for that
    /// number. Both may use `{count}`.
    pub fn tn(&self, one: &str, other: &str, count: u64, params: &[(&str, &dyn Display)]) -> String {
        let mut all: Vec<(&str, &dyn Display)> = vec![("count", &count)];
        all.extend_from_slice(params);
        let english = if count == 1 { one } else { other };
        format(self.catalogue.map_or(english, |catalogue| catalogue.translate_for(english, count)), &all)
    }
}

/// The catalogues as they are in the source tree: for the tests of this crate and of the app.
#[doc(hidden)]
pub fn use_the_source_tree() {
    set_source(Box::new(|code| std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/lang").join(format!("{code}.json"))).ok()));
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
        let listed: BTreeSet<String> = CODES.iter().map(|code| code.to_string()).collect();
        assert_eq!(listed, on_disk, "CODES in i18n.rs must name every file of ui/lang");
        assert_eq!(listed.len(), CODES.len(), "a code is listed twice");
        assert_eq!(all().len(), CODES.len(), "a catalogue could not be read");
    }

    /// Every catalogue there is, read from the source tree.
    fn all() -> Vec<&'static Catalogue> {
        use_the_source_tree();
        CODES.iter().filter_map(|code| catalogue(code)).collect()
    }

    #[test]
    fn every_catalogue_is_complete_and_says_who_translated_it() {
        for (code, catalogue) in CODES.iter().zip(all()) {
            let json = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../ui/lang/{code}.json"))).unwrap();
            let language = &catalogue.language;
            assert_eq!(&language.code, code, "the code is the file's name");
            assert!(!language.name.trim().is_empty() && !language.english_name.trim().is_empty(), "{code}: names");
            assert!(!language.translators.trim().is_empty(), "{code}: the translators are credited");
            assert_eq!(language.source.project, "Ditto", "{code}");
            assert!(!language.source.version.is_empty() && language.source.file.ends_with(".xml") && !language.source.licence.is_empty(), "{code}: source");
            assert!(!catalogue.is_empty(), "{code} translates nothing");
            // Nothing was dropped on reading: no empty value, no lost placeholder, nothing but text.
            let raw: serde_json::Value = serde_json::from_str(&json).unwrap();
            let (people, machine) = (raw["strings"].as_object().unwrap(), raw["machine"].as_object().unwrap());
            assert!(people.keys().all(|english| !machine.contains_key(english)), "{code}: what a person translated needs no machine");
            assert_eq!(people.len() + machine.len(), catalogue.len(), "{code}: an entry was left out as unusable");
            for english in catalogue.keys() {
                let translated = catalogue.translate(english);
                assert_eq!(translated, translated.trim(), "{code}: {english:?}");
            }
        }
        // Hebrew and Persian are written from right to left, the rest from left to right.
        let rtl: Vec<&str> = all().iter().filter(|c| c.language.direction == Direction::Rtl).map(|c| c.language.code.as_str()).collect();
        assert_eq!(rtl, ["fa", "he"]);
    }

    #[test]
    fn the_list_of_languages_matches_the_catalogues() {
        let list = language_list();
        assert!(list.strings > 0);
        assert_eq!(list.languages.len(), all().len() + 1, "every catalogue and English");
        let english = list.languages.iter().find(|l| l.code == SOURCE_LANGUAGE).expect("English is in the list");
        assert_eq!((english.name.as_str(), english.direction, english.translated), ("English", Direction::Ltr, list.strings));
        for catalogue in all() {
            let language = &catalogue.language;
            let entry = list.languages.iter().find(|l| l.code == language.code).unwrap_or_else(|| panic!("{} is not in index.json", language.code));
            assert_eq!((&entry.name, &entry.english_name, entry.direction, &entry.translators), (&language.name, &language.english_name, language.direction, &language.translators));
            assert_eq!(entry.translated + entry.machine, catalogue.len(), "{}", language.code);
            assert!(catalogue.len() <= list.strings);
        }
        let codes: BTreeSet<&str> = list.languages.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes.len(), list.languages.len(), "a language is listed twice");
    }

    #[test]
    fn a_language_is_found_by_its_code_and_anything_else_is_english() {
        use_the_source_tree();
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
        use_the_source_tree();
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
    fn a_message_is_english_until_it_is_shown() {
        let message = Message::new("Moved {clip} to {group}").with("clip", "A").with("group", 7);
        assert_eq!(message.to_string(), "Moved A to 7");
        let json = r#"{ "language": { "code": "xx", "name": "X", "english_name": "X" }, "strings": { "Moved {clip} to {group}": "{group} <- {clip}" } }"#;
        let t = Translator { catalogue: Some(Box::leak(Box::new(Catalogue::parse(json).unwrap()))) };
        assert_eq!(message.translated(&t), "7 <- A");
        assert_eq!(crate::Error::Message(message).translated(&t), "7 <- A");
        assert_eq!(crate::Error::Invalid("something else".into()).translated(&t), "something else");
    }

    #[test]
    fn counts_take_the_form_the_language_has_for_them() {
        let json = r#"{
            "language": { "code": "pl", "name": "Polski", "english_name": "Polish" },
            "strings": { "{count} line": "{count} wiersz" },
            "machine": {
                "{count} line": "not this one",
                "{count} lines": { "few": "{count} wiersze", "many": "{count} wierszy", "other": "{count} wiersza" },
                "{count} clips": { "few": "{count} klipy" },
                "{count} files": { "few": "pliki", "other": "{count} plików" },
                "{count} words": { "some": "{count} x", "other": "{count} y" },
                "{count} pages": "{count} str."
            }
        }"#;
        let catalogue: &'static Catalogue = Box::leak(Box::new(Catalogue::parse(json).unwrap()));
        let t = Translator { catalogue: Some(catalogue) };
        let lines = |n| t.tn("{count} line", "{count} lines", n, &[]);
        assert_eq!([1, 2, 4, 5, 12, 22, 25, 0].map(lines), ["1 wiersz", "2 wiersze", "4 wiersze", "5 wierszy", "12 wierszy", "22 wiersze", "25 wierszy", "0 wierszy"]);
        // Where no number decides, the form for fractions and the rest.
        assert_eq!(t.t("{count} lines"), "{count} wiersza");
        // Forms without the last resort, without their placeholder or of an unknown kind are no translation.
        assert_eq!(t.tn("x", "{count} clips", 2, &[]), "2 clips");
        assert_eq!(t.tn("x", "{count} files", 2, &[]), "2 files");
        assert_eq!(t.tn("x", "{count} words", 2, &[]), "2 words");
        // One text for every number is a translation too.
        assert_eq!(t.tn("x", "{count} pages", 2, &[]), "2 str.");
        assert_eq!(t.tn("x", "{count} pages", 5, &[]), "5 str.");
        assert_eq!(catalogue.len(), 3);
    }

    /// The same cases the interface is tested with (tests/ui/i18n.test.mjs), which checks them
    /// against the Unicode data built into Node as well.
    #[test]
    fn the_plural_rules_are_those_of_the_interface() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../../tests/ui/fixtures/plural-cases.json")).unwrap();
        let languages = cases["languages"].as_object().unwrap();
        assert_eq!(languages.keys().map(String::as_str).collect::<BTreeSet<_>>(), CODES.iter().copied().collect::<BTreeSet<_>>());
        for (code, forms) in languages {
            for (n, expected) in cases["numbers"].as_array().unwrap().iter().zip(forms.as_array().unwrap()) {
                let found = serde_json::to_value(plural_category(code, n.as_u64().unwrap())).unwrap();
                assert_eq!(&found, expected, "{code}: {n}");
            }
        }
    }

    #[test]
    fn the_command_output_has_the_shape_of_the_files() {
        use_the_source_tree();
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
