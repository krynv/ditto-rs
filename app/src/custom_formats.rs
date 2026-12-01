//! Custom clipboard formats (Ditto: Options → Supported Types): copies are read with them, the
//! clipboard is remembered with them for the copy buffers, and the options window is told which
//! formats there are to add.
//!
//! What a format can be called and what a clip keeps of them is in
//! `ditto_core::custom_formats`, how they are read and written in
//! `ditto_platform::custom_formats`. Everything else treats them as formats of a clip like any
//! other: the history, pasting, "Send To", scripts and the details of a clip.

use ditto_core::copy_buffer::SavedClipboard;
use ditto_core::custom_formats::{CustomFormats, System, choices};
use ditto_core::i18n::Translator;
use ditto_core::settings::Settings;
use ditto_platform::clipboard::{self, ReadOptions, ReadOutcome};
use ditto_platform::custom_formats as platform;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

// ---- the capture loop (capture.rs) and the copy buffers ------------------------------------------

/// Read a copy for the history: [`clipboard::read`] and the formats of the list. The second
/// part is what the clip is called, if not by its own formats. Without a list this is
/// `clipboard::read` and nothing more.
pub fn read(settings: &Settings, options: &ReadOptions) -> (ditto_platform::Result<ReadOutcome>, Option<String>) {
    let list = &settings.custom_formats;
    if list.is_empty() {
        return (clipboard::read(options), None);
    }
    let copied = match platform::open() {
        Ok(mut source) => platform::read(&mut source, list, options, || clipboard::read(options)),
        Err(e) => {
            log::warn!("could not look for custom formats: {e}");
            return (clipboard::read(options), None);
        }
    };
    match copied {
        Ok(copied) => (Ok(copied.outcome), description(settings, copied.description)),
        Err(e) => (Err(e), None),
    }
}

/// Ditto calls a copy whose text it does not save by that text all the same, cut to the length
/// of a description. Once a copy script has run, it names the clip afresh by what the clip has.
fn description(settings: &Settings, text: Option<String>) -> Option<String> {
    let scripts_run = settings.scripts.copy_scripts().next().is_some();
    text.filter(|_| !scripts_run).map(|text| ditto_core::text::truncate_chars(&text, settings.description_chars as usize).to_string())
}

/// Remember the clipboard for the copy buffers: [`clipboard::save`] and the formats of the list.
pub fn save_clipboard(settings: &Settings) -> ditto_platform::Result<SavedClipboard> {
    let list = &settings.custom_formats;
    if list.is_empty() {
        return clipboard::save();
    }
    match platform::open() {
        Ok(mut source) => platform::save(&mut source, list, clipboard::save),
        Err(_) => clipboard::save(),
    }
}

// ---- commands of the options window --------------------------------------------------------------

/// Where the formats to choose from are taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// "Current Clipboard Types".
    Current,
    /// "Primary Clipboard Types".
    Primary,
}

/// A format to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    name: String,
    /// Why it cannot be added, for the user. Nothing when it can.
    note: Option<String>,
}

fn offers(system: System, names: &[String], listed: CustomFormats, tr: &Translator) -> Vec<Offer> {
    choices(system, names, &listed).into_iter().map(|choice| Offer { name: choice.name, note: choice.refusal.map(|why| why.translated(tr)) }).collect()
}

/// The formats to choose from in "Add Supported Type". This is the only place where the formats
/// on the clipboard are listed for the user, and it is asked only when the user opens that
/// list. Only their names are asked for. `listed`: what the list holds by now, saved or not.
///
/// Async so that it stays off the main thread: another program may have the clipboard open.
#[tauri::command(rename_all = "snake_case")]
pub async fn custom_format_choices(app: AppHandle, source: Source, listed: Vec<String>) -> Result<Vec<Offer>, String> {
    let names = match source {
        Source::Current => platform::names().map_err(|e| e.to_string())?,
        Source::Primary => System::CURRENT.primary().iter().map(|name| name.to_string()).collect(),
    };
    Ok(offers(System::CURRENT, &names, CustomFormats { names: listed }, &crate::i18n::translator(&app)))
}

/// The name under which a format goes into the list, or why it cannot ("Custom Clipboard Type").
#[tauri::command(rename_all = "snake_case")]
pub fn custom_format_check(app: AppHandle, name: String, listed: Vec<String>) -> Result<String, String> {
    CustomFormats { names: listed }.check(System::CURRENT, &name).map_err(|why| why.translated(&crate::i18n::translator(&app)))
}

#[cfg(test)]
mod tests {
    use ditto_core::model::{ClipContent, ClipKind};
    use ditto_core::script::{self, Limits, ScriptEnv, ScriptItem};
    use ditto_core::store::{AddOptions, Store};
    use ditto_core::{formats, net};
    use ditto_platform::custom_formats::{Copied, FormatSource, Found};

    use super::*;
    use crate::paste::{PasteRequest, build_content};

    /// A format this system can have.
    const NAME: &str = match System::CURRENT {
        System::Windows => "XML Spreadsheet",
        System::MacOs => "com.microsoft.xml-spreadsheet",
        System::Linux => "application/xml-spreadsheet",
    };

    /// A pretend clipboard that holds one format beside its text.
    struct Pretend {
        marked: bool,
    }

    impl FormatSource for Pretend {
        fn stamp(&mut self) -> ditto_platform::Result<u64> {
            Ok(1)
        }
        fn names(&mut self) -> ditto_platform::Result<Vec<String>> {
            let mut names = vec![NAME.to_string()];
            names.extend(self.marked.then(|| "org.nspasteboard.ConcealedType".to_string()));
            Ok(names)
        }
        fn read(&mut self, name: &str, _limit: usize) -> ditto_platform::Result<Found> {
            Ok(if name == NAME { Found::Data(b"<Workbook/>".to_vec()) } else { Found::Nothing })
        }
        fn text(&mut self) -> Option<String> {
            Some("1\t2".into())
        }
    }

    fn with_list() -> Settings {
        Settings { custom_formats: CustomFormats { names: vec![NAME.into()] }, ..Settings::default() }
    }

    fn copy(settings: &Settings, marked: bool, rest: ReadOutcome) -> Copied {
        let options = ReadOptions::from_settings(settings);
        platform::read(&mut Pretend { marked }, &settings.custom_formats, &options, || Ok(rest)).unwrap()
    }

    #[test]
    fn a_copy_goes_into_the_history_with_the_format_and_is_pasted_and_sent_with_it() {
        let mut settings = with_list();
        settings.normalize();
        let copied = copy(&settings, false, ReadOutcome::Content(ClipContent::from_text("1\t2")));
        let ReadOutcome::Content(content) = copied.outcome else { panic!("nothing was read") };
        let mut store = Store::open_in_memory().unwrap();
        let options = AddOptions { description: description(&settings, copied.description), ..AddOptions::default() };
        let id = store.add_clip(&content, &options).unwrap().id();
        let summary = store.summary(id).unwrap();
        assert_eq!((summary.kind, summary.description.as_str(), summary.size_bytes), (ClipKind::Text, "1\t2", 14));
        assert!(summary.formats.contains(&NAME.to_string()) && summary.formats.contains(&"text".to_string()));

        // Pasted as it is, or as plain text without it (Ditto: "Paste Plain Text Only").
        let paste = |plain_text| build_content(&store, &settings, &PasteRequest { ids: vec![id], plain_text, ..Default::default() }).unwrap();
        assert_eq!(paste(false), ClipContent::from_text("1\t2").with(NAME, b"<Workbook/>".to_vec()));
        assert_eq!(paste(true), ClipContent::from_text("1\t2"));
        // Sent to another computer, which keeps it although its own list may be empty.
        let wire = net::formats::to_wire(&paste(false)).formats;
        assert!(wire.contains(&(NAME.to_string(), b"<Workbook/>".to_vec())));
        assert_eq!(net::formats::from_wire(wire).content, paste(false));
        // Removed from the list, it is still a format of the clip.
        let emptied = Settings::default();
        assert_eq!(build_content(&store, &emptied, &PasteRequest { ids: vec![id], ..Default::default() }).unwrap(), paste(false));
    }

    #[test]
    fn a_marked_copy_does_not_get_in() {
        for respect_privacy_markers in [true, false] {
            let settings = Settings { respect_privacy_markers, ..with_list() };
            let copied = copy(&settings, true, ReadOutcome::Empty);
            assert_eq!((copied.outcome, copied.description), (ReadOutcome::Empty, None));
        }
    }

    #[test]
    fn a_clip_whose_text_is_not_saved_is_called_by_it_unless_a_script_has_run() {
        let mut settings = with_list();
        settings.capture.text = false;
        let copied = copy(&settings, false, ReadOutcome::Empty);
        let ReadOutcome::Content(content) = &copied.outcome else { panic!("nothing was read") };
        assert_eq!(content.format_names(), [NAME]);
        assert_eq!(description(&settings, copied.description.clone()).as_deref(), Some("1\t2"));
        settings.description_chars = 2;
        assert_eq!(description(&settings, copied.description.clone()).as_deref(), Some("1\t"), "no longer than a description");
        // A script that is not active does not run.
        settings.scripts.on_copy = vec![ScriptItem { active: false, script: "return false".into(), ..ScriptItem::default() }];
        assert!(description(&settings, copied.description.clone()).is_some());
        settings.scripts.on_copy[0].active = true;
        assert_eq!(description(&settings, copied.description.clone()), None);
        let run = script::run_copy_scripts(&settings.scripts, content.clone(), &ScriptEnv::default(), 500, &Limits::default());
        assert_eq!(run.copy.unwrap().content.description(500), NAME);
        assert_eq!(description(&Settings::default(), None), None);
    }

    #[test]
    fn without_a_list_the_options_are_what_they_were() {
        let settings = Settings::default();
        assert!(settings.custom_formats.is_empty());
        let rest = ReadOutcome::Content(ClipContent::from_text("x").with(formats::HTML, b"<b>x</b>".to_vec()));
        assert_eq!(copy(&settings, false, rest.clone()), Copied { outcome: rest, description: None });
    }

    #[test]
    fn the_formats_to_choose_from_are_offered_with_the_reason_why_not() {
        let english = Translator::new("en");
        let names: Vec<String> = ["com.adobe.pdf", "public.html", "org.nspasteboard.ConcealedType", "com.example.listed", "NSStringPboardType"].map(String::from).into();
        let offered = offers(System::MacOs, &names, CustomFormats { names: vec!["com.example.listed".into()] }, &english);
        let note = |name: &str| offered.iter().find(|offer| offer.name == name).unwrap_or_else(|| panic!("{name} is not offered")).note.clone();
        assert_eq!(note("com.adobe.pdf"), None);
        assert_eq!(note("public.html").as_deref(), Some("“public.html” is saved by the tick box “HTML”."));
        assert_eq!(note("com.example.listed").as_deref(), Some("“com.example.listed” is already in the list."));
        assert!(note("org.nspasteboard.ConcealedType").unwrap().contains("It can never be added."));
        assert_eq!(offered.len(), 4, "an old name of a type that has an identifier is left out");
        // What the interface is sent.
        let json = serde_json::to_value(&offered[0]).unwrap();
        assert_eq!(json, serde_json::json!({ "name": "com.adobe.pdf", "note": null }));
        assert_eq!(serde_json::from_str::<Source>("\"current\"").unwrap(), Source::Current);
        assert_eq!(serde_json::from_str::<Source>("\"primary\"").unwrap(), Source::Primary);
        assert!(serde_json::from_str::<Source>("\"custom\"").is_err());
    }

    #[test]
    fn the_settings_the_interface_sends_back_are_tidied() {
        // As `save_settings` gets them: the interface is not trusted with what can never be added.
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(value["custom_formats"], serde_json::json!({ "names": [] }));
        value["custom_formats"]["names"] = serde_json::json!(["zeta", "org.nspasteboard.ConcealedType", "Alpha", "zeta", "", "a,b", "Clipboard Viewer Ignore"]);
        let mut settings: Settings = serde_json::from_value(value).unwrap();
        settings.normalize();
        assert_eq!(settings.custom_formats.names, ["Alpha", "zeta"]);
    }
}
