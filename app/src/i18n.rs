//! What the interface asks about languages (`ui/i18n.js`). The translations themselves, and the
//! rules for looking a string up, are in `ditto_core::i18n`; the language in use is the
//! `language` setting.

use ditto_core::i18n::{Catalogue, LanguageList, Translator, catalogue, language_list};
use tauri::AppHandle;

use crate::state::state;

/// A translator into the language the user has chosen, for the text the program itself shows:
/// the tray menu, the titles of its windows and dialogs, the names of its hot keys.
pub fn translator(app: &AppHandle) -> Translator {
    Translator::new(&state(app).settings().language)
}

/// The languages the options offer (Ditto: the Language list of its General page), English among
/// them, with how many of the interface's strings each one translates.
#[tauri::command(rename_all = "snake_case")]
pub fn list_languages() -> &'static LanguageList {
    language_list()
}

/// The translations of one language, as its file in `ui/lang/` holds them. Nothing for English,
/// which needs none, and nothing for a code there is no language for: the interface then shows
/// its own English text.
#[tauri::command(rename_all = "snake_case")]
pub fn language_catalogue(code: String) -> Option<&'static Catalogue> {
    catalogue(&code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interface_is_handed_every_language_and_its_catalogue() {
        let list = list_languages();
        assert!(list.languages.iter().any(|l| l.code == "en" && l.name == "English"));
        for language in list.languages.iter().filter(|l| l.code != "en") {
            let found = language_catalogue(language.code.clone()).unwrap_or_else(|| panic!("no catalogue for {}", language.code));
            assert_eq!(found.language.code, language.code);
            assert_eq!(found.len(), language.translated);
        }
    }

    #[test]
    fn english_and_unknown_codes_have_no_catalogue() {
        for code in ["en", "", "xx", "../de", "de.json", "index", "DE/../fr"] {
            assert!(language_catalogue(code.into()).is_none(), "{code:?}");
        }
        // The code is not case sensitive, as a hand-edited settings file may spell it either way.
        assert_eq!(language_catalogue("PT-br".into()).unwrap().language.code, "pt-BR");
    }
}
