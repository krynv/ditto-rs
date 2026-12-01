//! Import and export of single clips: Ditto's "Import Clip(s)" and "Export Clip(s)"
//! (`CCP_MainApp::ImportClips`, `CQPasteWnd::OnMenuExport`), and a file of exported clips named on
//! the command line, which goes to the clipboard (`CCP_MainApp::InitInstance`). The files
//! themselves are `ditto_core::clip_file`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ditto_core::Error;
use ditto_core::clip_file::{self, EXTENSION, ImportReport, Reader};
use ditto_core::i18n::Translator;
use ditto_core::model::ClipContent;
use ditto_core::settings::Settings;
use ditto_core::store::{AddOptions, DuplicatePolicy, Store};
use ditto_platform::clipboard;
use serde::Serialize;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, MessageDialogKind};

use crate::cli::{self, Command};
use crate::paths::Paths;
use crate::popup;
use crate::state::{emit_clips_changed, state};

/// How it went, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    text: String,
    error: bool,
    /// Went as it should, which needs no message box. Ditto says nothing after an export.
    #[serde(skip)]
    minor: bool,
}

impl Outcome {
    fn good(text: impl Into<String>) -> Outcome {
        Outcome { text: text.into(), error: false, minor: false }
    }

    fn bad(text: impl Into<String>) -> Outcome {
        Outcome { text: text.into(), error: true, minor: false }
    }
}

/// Ditto's words for a file that is not one, and why it is not.
fn not_parsed(tr: &Translator, why: &Error) -> Outcome {
    Outcome::bad(format!("{} - {}", tr.t("Error parsing exported clip"), why.translated(tr)))
}

// ---- import --------------------------------------------------------------------------------

/// How an imported clip is saved (`CClip::AddToDB`): like a copy of now. What is in the history
/// already is moved to the top, unless duplicates are kept.
fn add_options(settings: &Settings, description: &str) -> AddOptions {
    AddOptions {
        duplicates: if settings.allow_duplicates { DuplicatePolicy::Allow } else { DuplicatePolicy::MoveToTop },
        description_chars: settings.description_chars as usize,
        description: Some(description.to_string()),
        // Nobody copied it.
        count_as_copy: false,
        ..Default::default()
    }
}

/// Import a file into a history, which `save` adds a clip to.
fn import_file(file: &Path, settings: &Settings, tr: &Translator, mut save: impl FnMut(&ClipContent, &AddOptions) -> ditto_core::Result<()>) -> Outcome {
    let clips = match Reader::open(file) {
        Ok(clips) => clips,
        Err(e) => {
            log::info!("not importing {}: {e}", file.display());
            return not_parsed(tr, &e);
        }
    };
    let report = clip_file::import(clips, settings.description_chars as usize, |content, description| save(content, &add_options(settings, description)));
    log::info!("imported {}: {} clip(s), {} failed", file.display(), report.imported, report.failed);
    for problem in &report.problems {
        log::info!("importing {}: {problem}", file.display());
    }
    import_outcome(&report, tr)
}

fn import_outcome(report: &ImportReport, tr: &Translator) -> Outcome {
    if report.imported == 0 {
        return Outcome::bad(tr.t("Error importing exported clip"));
    }
    let mut text = tr.tn("Successfully imported 1 clip", "Successfully imported {count} clips", report.imported as u64, &[]);
    if report.failed > 0 {
        text.push_str(" - ");
        text.push_str(&tr.tn("1 clip could not be imported", "{count} clips could not be imported", report.failed as u64, &[]));
    }
    Outcome::good(text)
}

/// Ask for a file and import it. Nothing if none was chosen.
fn ask_and_import(app: &AppHandle) -> Option<Outcome> {
    let tr = crate::i18n::translator(app);
    let settings = state(app).settings();
    let dialog = app.dialog().file().set_title(tr.t("Import Clips")).add_filter(tr.t("Exported Ditto Clips (.dto)"), &[EXTENSION]);
    let file = match in_folder(dialog, &settings.last_import_dir).blocking_pick_file()?.into_path() {
        Ok(file) => file,
        Err(e) => return Some(Outcome::bad(e.to_string())),
    };
    if let Some(folder) = folder_of(&file) {
        state(app).update_settings(|s| s.last_import_dir = folder);
    }
    let outcome = import_file(&file, &settings, &tr, |content, options| state(app).store().add_clip(content, options).map(|_| ()));
    emit_clips_changed(app);
    // An imported picture is read in the background like a copied one.
    crate::image_text::wake(app);
    Some(outcome)
}

/// Ditto "Import Clip(s)" in the menus of the quick-paste window.
#[tauri::command(rename_all = "snake_case")]
pub async fn import_clips(app: AppHandle) -> Option<Outcome> {
    let outcome = ask_and_import(&app)?;
    for_the_window(&app, outcome)
}

/// Ditto "Import Clip(s)" in the tray menu.
pub fn import_from_tray(app: &AppHandle) {
    if let Some(outcome) = ask_and_import(app) {
        message_box(app, &outcome);
    }
}

/// `--import` with a file of exported clips. Returns the exit code of the process.
pub fn import_from_command_line(file: &Path, paths: &Paths) -> i32 {
    let mut store = match Store::open(&paths.db) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let settings = Settings::load(&paths.settings);
    let outcome = import_file(file, &settings, &Translator::new("en"), |content, options| store.add_clip(content, options).map(|_| ()));
    if outcome.error {
        eprintln!("{}", outcome.text);
        return 1;
    }
    println!("{}", outcome.text);
    0
}

// ---- export --------------------------------------------------------------------------------

/// Export clips of a history, which `load` hands out one at a time, to a file.
fn export_file(file: &Path, ids: &[i64], tr: &Translator, load: impl FnMut(i64) -> ditto_core::Result<(String, ClipContent)>) -> Outcome {
    match clip_file::export(file, ids, load) {
        Ok(report) => {
            log::info!("exported {} clip(s) to {}", report.exported, file.display());
            let mut outcome = Outcome::good(tr.t_with("Saved to {path}", &[("path", &file.display())]));
            if report.skipped > 0 {
                outcome.text.push_str(" - ");
                outcome.text.push_str(&tr.tn("1 clip could not be exported", "{count} clips could not be exported", report.skipped as u64, &[]));
            }
            outcome.minor = report.skipped == 0;
            outcome
        }
        Err(e) => {
            log::warn!("could not export to {}: {e}", file.display());
            Outcome::bad(e.translated(tr))
        }
    }
}

/// The name offered for the file: that of "Save To File…" for one clip.
fn suggested_name(ids: &[i64]) -> String {
    match ids {
        [id] => format!("clip-{id}.{EXTENSION}"),
        _ => format!("clips.{EXTENSION}"),
    }
}

/// Ditto adds ".dto" to a name without an ending (`lpstrDefExt`). Most systems' dialogs do so
/// themselves, and ask before a file is replaced. Where they do not, nothing was asked about the
/// longer name, so a file that has it is left alone.
fn with_extension(file: PathBuf) -> PathBuf {
    if file.extension().is_some() {
        return file;
    }
    let longer = file.with_extension(EXTENSION);
    if longer.exists() { file } else { longer }
}

fn ask_and_export(app: &AppHandle, ids: &[i64]) -> Option<Outcome> {
    let tr = crate::i18n::translator(app);
    let settings = state(app).settings();
    // Ditto opens the dialog where it imported from last and remembers the folder exported to
    // without ever going back to it. Here it is the other way round.
    let folder = if settings.last_export_dir.is_empty() { &settings.last_import_dir } else { &settings.last_export_dir };
    let dialog = app.dialog().file().set_file_name(suggested_name(ids)).add_filter(tr.t("Exported Ditto Clips (.dto)"), &[EXTENSION]);
    let file = match in_folder(dialog, folder).blocking_save_file()?.into_path() {
        Ok(file) => with_extension(file),
        Err(e) => return Some(Outcome::bad(e.to_string())),
    };
    if let Some(folder) = folder_of(&file) {
        state(app).update_settings(|s| s.last_export_dir = folder);
    }
    let load = |id| {
        let state = state(app);
        let store = state.store();
        Ok((store.summary(id)?.description, store.content(id)?))
    };
    Some(export_file(&file, ids, &tr, load))
}

/// Ditto "Export Clip(s)": the selected clips, in the order of the list.
#[tauri::command(rename_all = "snake_case")]
pub async fn export_clips(app: AppHandle, ids: Vec<i64>) -> Option<Outcome> {
    if ids.is_empty() {
        return None;
    }
    let outcome = ask_and_export(&app, &ids)?;
    for_the_window(&app, outcome)
}

// ---- to the clipboard ----------------------------------------------------------------------

/// The file named on the command line that started this process.
static AT_START: Mutex<Option<PathBuf>> = Mutex::new(None);

fn at_start() -> std::sync::MutexGuard<'static, Option<PathBuf>> {
    AT_START.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Remember the file named on the command line until the app is up ([`init`]).
pub fn open_when_started(file: PathBuf) {
    *at_start() = Some(file);
}

/// The app is up.
pub fn init(app: &AppHandle) {
    if let Some(file) = at_start().take() {
        open(app, file);
    }
}

/// The file named on the command line of a second launch, which names it as seen from the folder
/// it was launched in.
fn named_file(argv: &[String], folder: &str) -> Option<PathBuf> {
    match cli::parse(argv.get(1..)?) {
        Ok(Command::Open(file)) => Some(Path::new(folder).join(file)),
        _ => None,
    }
}

/// A second launch, whose command line this process was handed. Returns whether it named a file.
pub fn forwarded(app: &AppHandle, argv: &[String], folder: &str) -> bool {
    let Some(file) = named_file(argv, folder) else { return false };
    open(app, file);
    true
}

/// Put what is in the file on the clipboard, off the calling thread.
fn open(app: &AppHandle, file: PathBuf) {
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("open-clips".into()).spawn(move || {
        let outcome = to_clipboard(&file, &crate::i18n::translator(&app), |content| clipboard::write_as_copy(content).map_err(|e| e.to_string()));
        message_box(&app, &outcome);
    });
    if let Err(e) = spawned {
        log::error!("cannot open the file of exported clips: {e}");
    }
}

/// Like any other copy, what is put on the clipboard is then saved to the history, if copies are
/// being saved: Ditto does this in a process of its own, and the one in the tray sees the copy.
fn to_clipboard(file: &Path, tr: &Translator, write: impl FnOnce(&ClipContent) -> Result<(), String>) -> Outcome {
    let clips = match Reader::open(file) {
        Ok(clips) => clips,
        Err(e) => {
            log::info!("not opening {}: {e}", file.display());
            return not_parsed(tr, &e);
        }
    };
    let placed = clip_file::clipboard_content(clips).map_err(|e| e.translated(tr)).and_then(|content| write(&content));
    match placed {
        Ok(()) => Outcome::good(tr.t("Clip placed on clipboard")),
        Err(e) => Outcome::bad(format!("{} - {e}", tr.t("Error importing exported clip"))),
    }
}

// ---- dialogs -------------------------------------------------------------------------------

/// A dialog that opens in this folder, if there is such a folder.
fn in_folder(dialog: FileDialogBuilder<Wry>, folder: &str) -> FileDialogBuilder<Wry> {
    if !folder.is_empty() && Path::new(folder).is_dir() { dialog.set_directory(folder) } else { dialog }
}

/// The folder of a file, for the settings.
fn folder_of(file: &Path) -> Option<String> {
    file.parent().and_then(Path::to_str).filter(|folder| !folder.is_empty()).map(str::to_string)
}

/// The quick-paste window usually closes when a dialog opens. If it is still there it is handed
/// the outcome to show. Otherwise a message box shows it, as in Ditto.
fn for_the_window(app: &AppHandle, outcome: Outcome) -> Option<Outcome> {
    if app.get_webview_window(popup::POPUP).is_some_and(|window| window.is_visible().unwrap_or(false)) {
        return Some(outcome);
    }
    if !outcome.minor {
        message_box(app, &outcome);
    }
    None
}

fn message_box(app: &AppHandle, outcome: &Outcome) {
    let kind = if outcome.error { MessageDialogKind::Error } else { MessageDialogKind::Info };
    app.dialog().message(&outcome.text).title("Ditto-RS").kind(kind).show(|_| {});
}

#[cfg(test)]
mod tests;
