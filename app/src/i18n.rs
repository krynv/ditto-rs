//! What the interface asks about languages (`ui/i18n.js`). The translations themselves, and the
//! rules for looking a string up, are in `ditto_core::i18n`; the language in use is the
//! `language` setting.

use std::sync::RwLock;

use ditto_core::i18n::{Catalogue, LanguageList, SOURCE_LANGUAGE, Translator, catalogue, language_list, resolve, set_source};
use tauri::AppHandle;

use crate::state::state;

/// Say where the catalogues are: among the pages of the interface, which the program holds
/// compressed. To be called before anything is shown.
pub fn init(app: &AppHandle) {
    let handle = app.clone();
    set_source(Box::new(move |code| handle.asset_resolver().get(format!("lang/{code}.json")).map(|file| file.bytes)));
    let wanted = state(app).settings().language;
    let found = catalogue(&wanted);
    log::info!("language: {}", found.map_or("en".into(), |c| format!("{} ({} texts)", c.language.code, c.len())));
    set_language(&wanted);
    if found.is_none() && wanted != SOURCE_LANGUAGE {
        log::warn!("the {wanted} translation is not in this build: the interface is shown in English");
    }
}

/// The language in use, for code that has no handle of the app at hand.
static NOW: RwLock<&'static str> = RwLock::new(SOURCE_LANGUAGE);

/// Called whenever the settings change (`AppState::set_settings`).
pub fn set_language(code: &str) {
    *NOW.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = resolve(code);
}

/// A translator into the language in use.
pub fn now() -> Translator {
    let code = *NOW.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    Translator::new(code)
}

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
        ditto_core::i18n::use_the_source_tree();
        let list = list_languages();
        assert!(list.languages.iter().any(|l| l.code == "en" && l.name == "English"));
        for language in list.languages.iter().filter(|l| l.code != "en") {
            let found = language_catalogue(language.code.clone()).unwrap_or_else(|| panic!("no catalogue for {}", language.code));
            assert_eq!(found.language.code, language.code);
            assert_eq!(found.len(), language.translated + language.machine);
        }
    }

    #[test]
    fn english_and_unknown_codes_have_no_catalogue() {
        for code in ["en", "", "xx", "../de", "de.json", "index", "DE/../fr"] {
            assert!(language_catalogue(code.into()).is_none(), "{code:?}");
        }
        ditto_core::i18n::use_the_source_tree();
        // The code is not case sensitive, as a hand-edited settings file may spell it either way.
        assert_eq!(language_catalogue("PT-br".into()).unwrap().language.code, "pt-BR");
    }
}
