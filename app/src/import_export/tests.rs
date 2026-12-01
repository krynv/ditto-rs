//! Import and export as the menus and the command line use them, with histories in memory and a
//! pretend clipboard. No dialog is opened and the real clipboard is left alone.

use ditto_core::formats;
use ditto_core::store::{DuplicatePolicy, ListQuery};
use tempfile::TempDir;

use super::*;

fn folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn english() -> Translator {
    Translator::new("en")
}

fn store_with(texts: &[&str]) -> (Store, Vec<i64>) {
    let mut store = Store::open_in_memory().unwrap();
    let ids = texts.iter().map(|text| store.add_clip(&ClipContent::from_text(*text), &AddOptions::default()).unwrap().id()).collect();
    (store, ids)
}

/// Export as `ask_and_export` does.
fn export(store: &Store, file: &Path, ids: &[i64]) -> Outcome {
    export_file(file, ids, &english(), |id| Ok((store.summary(id)?.description, store.content(id)?)))
}

/// Import as `ask_and_import` does.
fn import(store: &mut Store, file: &Path, settings: &Settings) -> Outcome {
    import_file(file, settings, &english(), |content, options| store.add_clip(content, options).map(|_| ()))
}

fn list(store: &Store) -> Vec<String> {
    store.list(&ListQuery { limit: 50, ..Default::default() }).unwrap().items.into_iter().map(|clip| clip.description).collect()
}

#[test]
fn clips_go_from_one_history_to_another() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let (store, ids) = store_with(&["oldest", "middle", "newest"]);
    // The selection, in the order of the list.
    let saved = export(&store, &file, &[ids[2], ids[0]]);
    // Ditto says nothing after an export, so there is no message box about it either.
    assert_eq!(saved, Outcome { minor: true, ..Outcome::good(format!("Saved to {}", file.display())) });

    let (mut other, _) = store_with(&["already there"]);
    assert_eq!(import(&mut other, &file, &Settings::default()), Outcome::good("Successfully imported 2 clips"));
    assert_eq!(list(&other), ["newest", "oldest", "already there"]);
    // The same file again: the clips are moved to the top, which counts as imported, as in Ditto.
    other.add_clip(&ClipContent::from_text("copied since"), &AddOptions::default()).unwrap();
    assert_eq!(import(&mut other, &file, &Settings::default()), Outcome::good("Successfully imported 2 clips"));
    assert_eq!(list(&other), ["newest", "oldest", "copied since", "already there"]);
    // Two clips were copied, whatever was imported.
    assert_eq!(other.stats().unwrap().total_copies, 2);
}

#[test]
fn the_options_apply_to_what_is_imported() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let (store, ids) = store_with(&["a text that is longer than sixteen characters", "other"]);
    export(&store, &file, &ids);
    let settings = Settings { description_chars: 16, allow_duplicates: true, ..Settings::default() };
    let (mut other, _) = store_with(&["other", "a text that is longer than sixteen characters", "newest"]);
    assert_eq!(import(&mut other, &file, &settings), Outcome::good("Successfully imported 2 clips"));
    let clips = list(&other);
    assert_eq!(clips[..2], ["a text that is l".to_string(), "other".into()]);
    assert_eq!(clips.len(), 5, "duplicates are kept");
    let options = add_options(&Settings::default(), "its description");
    assert_eq!((options.duplicates, options.description.as_deref(), options.count_as_copy), (DuplicatePolicy::MoveToTop, Some("its description"), false));
    assert_eq!((options.group_id, options.created_at, options.quick_paste_text, options.never_auto_delete), (None, None, None, false));
}

#[test]
fn how_it_went_is_told_in_dittos_words() {
    let tell = |imported, failed| import_outcome(&ImportReport { imported, failed, problems: Vec::new() }, &english());
    assert_eq!(tell(1, 0), Outcome::good("Successfully imported 1 clip"));
    assert_eq!(tell(12, 0), Outcome::good("Successfully imported 12 clips"));
    assert_eq!(tell(1, 1), Outcome::good("Successfully imported 1 clip - 1 clip could not be imported"));
    assert_eq!(tell(2, 30), Outcome::good("Successfully imported 2 clips - 30 clips could not be imported"));
    assert_eq!(tell(0, 0), Outcome::bad("Error importing exported clip"));
    assert_eq!(tell(0, 3), Outcome::bad("Error importing exported clip"));
}

#[test]
fn a_file_that_is_not_one_is_told_apart() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let (mut store, ids) = store_with(&["here"]);
    let missing = import(&mut store, &file, &Settings::default());
    assert!(missing.error && missing.text.starts_with(&format!("Error parsing exported clip - {} cannot be read: ", file.display())), "{missing:?}");
    std::fs::write(&file, "not a file of clips").unwrap();
    assert_eq!(import(&mut store, &file, &Settings::default()), Outcome::bad(format!("Error parsing exported clip - {} is not a file of exported clips", file.display())));
    assert_eq!(list(&store), ["here"]);
    // A history is an SQLite file too, but not one of these.
    let history = dir.path().join("history.db");
    Store::open(&history).unwrap();
    assert!(import(&mut store, &history, &Settings::default()).text.ends_with("is not a file of exported clips"));
    let _ = ids;
}

#[test]
fn an_export_that_fails_says_why() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let (mut store, ids) = store_with(&["here", "gone"]);
    store.delete_clips(&ids[1..]).unwrap();
    assert_eq!(export(&store, &file, &ids), Outcome::good(format!("Saved to {} - 1 clip could not be exported", file.display())));
    let odd = store.add_clip(&ClipContent::new().with("DataObject", vec![1]), &AddOptions::default()).unwrap().id();
    assert_eq!(export(&store, &file, &[odd, ids[0], ids[1]]), Outcome::good(format!("Saved to {} - 2 clips could not be exported", file.display())));
    let before = std::fs::read(&file).unwrap();
    assert_eq!(export(&store, &file, &[odd]), Outcome::bad("the selected clips have nothing that can be exported"));
    assert_eq!(std::fs::read(&file).unwrap(), before);
    let nowhere = dir.path().join("missing").join("clips.dto");
    let failed = export(&store, &nowhere, &ids);
    assert!(failed.error && failed.text.starts_with(&format!("{} cannot be written: ", nowhere.display())), "{failed:?}");
}

#[test]
fn a_file_named_on_the_command_line_goes_to_the_clipboard() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let rich = ClipContent::from_text("Bold").with(formats::RTF, b"{\\rtf1 \\b Bold\\b0}".to_vec());
    let mut store = Store::open_in_memory().unwrap();
    let id = store.add_clip(&rich, &AddOptions::default()).unwrap().id();
    export(&store, &file, &[id]);

    let mut clipboard = None;
    let put = |clipboard: &mut Option<ClipContent>| {
        to_clipboard(&file, &english(), |content| {
            *clipboard = Some(content.clone());
            Ok(())
        })
    };
    assert_eq!(put(&mut clipboard), Outcome::good("Clip placed on clipboard"));
    assert_eq!(clipboard, Some(rich), "a single clip with every format it has");

    let more = store.add_clip(&ClipContent::from_text("plain"), &AddOptions::default()).unwrap().id();
    export(&store, &file, &[more, id]);
    assert_eq!(put(&mut clipboard), Outcome::good("Clip placed on clipboard"));
    assert_eq!(clipboard, Some(ClipContent::from_text(format!("Bold{}plain", ditto_core::transform::LINE_ENDING))), "of several the text");
}

#[test]
fn what_cannot_go_to_the_clipboard_is_told() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let untouched = |_: &ClipContent| -> Result<(), String> { panic!("the clipboard is left alone") };
    let missing = to_clipboard(&file, &english(), untouched);
    assert!(missing.error && missing.text.starts_with("Error parsing exported clip - "), "{missing:?}");
    let picture = |name: &[u8]| ClipContent::from_png([include_bytes!("../../../crates/ditto-platform/tests/fixtures/ocr-sample.png").as_slice(), name].concat());
    let mut store = Store::open_in_memory().unwrap();
    let ids = [picture(b"one"), picture(b"two")].map(|content| store.add_clip(&content, &AddOptions::default()).unwrap().id());
    export(&store, &file, &ids);
    assert_eq!(to_clipboard(&file, &english(), untouched), Outcome::bad("Error importing exported clip - the clips in the file have no text to put on the clipboard"));
    export(&store, &file, &ids[..1]);
    assert_eq!(to_clipboard(&file, &english(), |_| Err("the clipboard is busy".into())), Outcome::bad("Error importing exported clip - the clipboard is busy"));
}

#[test]
fn the_command_line_imports_into_the_history() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let (store, ids) = store_with(&["one", "two"]);
    export(&store, &file, &ids);
    let data = dir.path().join("data");
    let paths = Paths { db: data.join("history.db"), settings: data.join("settings.json"), data_dir: data, portable: false };
    assert_eq!(import_from_command_line(&file, &paths), 0);
    assert_eq!(list(&Store::open(&paths.db).unwrap()), ["one", "two"]);
    assert_eq!(import_from_command_line(&dir.path().join("missing.dto"), &paths), 1);
    // `--import` with any other file is the import of a Ditto.db, as it was.
    assert!(clip_file::is_export(&file) && !clip_file::is_export(&paths.db));
}

#[test]
fn a_second_launch_names_its_file_from_where_it_was_launched() {
    let named = |args: &[&str], folder: &str| named_file(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>(), folder);
    let here = std::env::temp_dir();
    let here = here.to_str().unwrap();
    assert_eq!(named(&["ditto-rs", "clips.dto"], here), Some(Path::new(here).join("clips.dto")));
    let absolute = Path::new(here).join("other").join("clips.dto");
    assert_eq!(named(&["ditto-rs", absolute.to_str().unwrap()], "somewhere else"), Some(absolute));
    for other in [&[][..], &["ditto-rs"], &["ditto-rs", "--show"], &["ditto-rs", "--bogus"], &["clips.dto"], &["ditto-rs", "--import", "clips.dto"]] {
        assert_eq!(named(other, here), None, "{other:?}");
    }
}

#[test]
fn the_file_gets_the_ending_unless_that_takes_the_place_of_another() {
    let dir = folder();
    let at = |name: &str| dir.path().join(name);
    assert_eq!(with_extension(at("clips.dto")), at("clips.dto"));
    assert_eq!(with_extension(at("clips.backup")), at("clips.backup"));
    assert_eq!(with_extension(at("clips")), at("clips.dto"));
    // The dialog asked about "clips", not about "clips.dto".
    std::fs::write(at("clips.dto"), "something else").unwrap();
    assert_eq!(with_extension(at("clips")), at("clips"));
    assert_eq!(suggested_name(&[7]), "clip-7.dto");
    assert_eq!(suggested_name(&[7, 8]), "clips.dto");
}

#[test]
fn the_folder_is_remembered() {
    assert_eq!(folder_of(Path::new("/home/alex/clips.dto")).as_deref(), Some("/home/alex"));
    assert_eq!(folder_of(Path::new("clips.dto")), None);
    let mut settings = Settings::default();
    assert_eq!((settings.last_import_dir.as_str(), settings.last_export_dir.as_str()), ("", ""));
    settings.last_import_dir = "/home/alex".into();
    settings.normalize();
    assert_eq!(settings.last_import_dir, "/home/alex");
    // Options saved by a version that could not import yet have no folder.
    let older: Settings = serde_json::from_str(r#"{"max_entries": 7}"#).unwrap();
    assert_eq!((older.max_entries, older.last_import_dir.as_str(), older.last_export_dir.as_str()), (7, "", ""));
}

#[test]
fn the_window_is_handed_what_it_shows() {
    let json = serde_json::to_value(Outcome::bad("no")).unwrap();
    assert_eq!(json, serde_json::json!({ "text": "no", "error": true }));
    let minor = Outcome { minor: true, ..Outcome::good("yes") };
    assert_eq!(serde_json::to_value(minor).unwrap(), serde_json::json!({ "text": "yes", "error": false }));
}

/// What a damaged or hostile file can do is tested where files are read (`ditto_core::clip_file`).
/// Here it is enough that none of it gets past an import.
#[test]
fn rubbish_is_never_a_clip() {
    let dir = folder();
    let file = dir.path().join("clips.dto");
    let (mut store, ids) = store_with(&["one"]);
    export(&store, &file, &ids);
    let whole = std::fs::read(&file).unwrap();
    for length in (0..whole.len()).step_by(1024) {
        std::fs::write(&file, &whole[..length]).unwrap();
        let outcome = import(&mut store, &file, &Settings::default());
        assert!(outcome.error || outcome.text == "Successfully imported 1 clip", "{length}: {outcome:?}");
        assert_eq!(list(&store), ["one"]);
    }
}
