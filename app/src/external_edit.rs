//! Editing clips in other programs (Ditto: `CCP_MainApp::EditItems` and `CClipEditThread`). What is
//! written to the files and read from them is `ditto_core::external_edit`; here the programs are
//! started and the files are looked at.
//!
//! One thread looks at them, and only while there are any.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ditto_core::external_edit::{self as files, Clip, Editor, Watch};
use ditto_core::model::ClipContent;
use ditto_platform::{input, programs};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::state::{emit_clips_changed, state};

/// How often the files are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How often old files are looked for (Ditto: `MAX_TIMEOUT`).
const SWEEP_EVERY: Duration = Duration::from_secs(86_400);

/// Managed by Tauri.
pub struct ExternalEdit {
    watch: Mutex<Watch>,
    wake: Sender<()>,
}

fn lock(watch: &Mutex<Watch>) -> MutexGuard<'_, Watch> {
    watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn folder(app: &AppHandle) -> PathBuf {
    state(app).paths.data_dir.join(files::FOLDER)
}

pub fn init(app: &AppHandle) {
    let (wake, woken) = mpsc::channel();
    let folder = folder(app);
    files::remove_files(&folder, files::KEEP_FILES_FOR);
    let mut watch = Watch::default();
    // An editor may still have a file open from the last time.
    watch.open_again(&folder, |id| clip(app, id));
    app.manage(ExternalEdit { watch: Mutex::new(watch), wake });
    let handle = app.clone();
    if let Err(e) = std::thread::Builder::new().name("edited-files".into()).spawn(move || look_after(&handle, &woken)) {
        log::error!("clips cannot be edited in other programs: {e}");
    }
}

fn clip(app: &AppHandle, id: i64) -> Option<Clip> {
    state(app).store().summary(id).ok().map(|summary| (id, summary.created_at))
}

/// Another history is open: what is being edited is not in it.
pub fn forget(app: &AppHandle) {
    if let Some(edit) = app.try_state::<ExternalEdit>() {
        lock(&edit.watch).forget();
    }
}

fn look_after(app: &AppHandle, woken: &Receiver<()>) {
    let edit = app.state::<ExternalEdit>();
    let mut swept = Instant::now();
    loop {
        // Looked up before waiting: the lock is not held while there is nothing to do.
        let nothing_to_do = lock(&edit.watch).is_empty();
        if nothing_to_do {
            if woken.recv().is_err() {
                return;
            }
        } else if woken.recv_timeout(LOOK_EVERY) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
        look(app, &edit);
        if swept.elapsed() > SWEEP_EVERY {
            files::remove_files(&folder(app), files::KEEP_FILES_FOR);
            let folder = folder(app);
            lock(&edit.watch).drop_missing(|name| folder.join(name).exists());
            swept = Instant::now();
        }
    }
}

fn look(app: &AppHandle, edit: &ExternalEdit) {
    let settings = state(app).settings().viewer;
    let folder = folder(app);
    let seconds = |n: u32| Duration::from_secs(u64::from(n));
    let (after_load, after_save) = (seconds(settings.save_delay_after_load_seconds), seconds(settings.save_delay_after_save_seconds));
    let saved = lock(&edit.watch).look(Instant::now(), after_load, after_save, |name| files::stamp_of(&folder.join(name)));
    for (name, clip) in saved {
        match save(app, &name, clip) {
            Ok(Some(new)) => {
                log::info!("{name} was saved to clip {}", new.0);
                lock(&edit.watch).is_now(&name, new);
                emit_clips_changed(app);
                // A picture that was edited is read again.
                crate::image_text::wake(app);
            }
            Ok(None) => log::debug!("{name} says what the clip says"),
            Err(e) => log::warn!("{name} could not be saved to its clip: {e}"),
        }
    }
}

/// Save a file to its clip, or to a new one. Returns the clip if there was anything to save.
fn save(app: &AppHandle, name: &str, clip: Option<Clip>) -> Result<Option<Clip>, String> {
    let path = folder(app).join(name);
    let extension = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let content = files::from_file(&bytes, &extension).map_err(|e| e.to_string())?;
    let st = state(app);
    let settings = st.settings();
    let mut store = st.store();
    if let Some((id, made)) = clip {
        let now = store.summary(id).map_err(|e| e.to_string())?.created_at;
        if now != made {
            return Err(format!("clip {id} is another one now"));
        }
    }
    let saved = files::save(&mut store, clip.map(|(id, _)| id), &content, &settings).map_err(|e| e.to_string())?;
    match saved {
        Some((id, _)) => Ok(Some((id, store.summary(id).map_err(|e| e.to_string())?.created_at))),
        None => Ok(None),
    }
}

/// Write a clip, or a new one, to a file and open that in an editor.
fn open(app: &AppHandle, id: Option<i64>, content: Option<&ClipContent>, kind: files::Kind, program: &str) -> Result<(), String> {
    let folder = folder(app);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = id.map_or_else(|| files::new_file(&folder), |id| files::file_of(&folder, id, kind));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let edit = app.state::<ExternalEdit>();
    // Before it is written: what is written now is no change.
    lock(&edit.watch).open(&name, id.and_then(|id| clip(app, id)), Instant::now());
    std::fs::write(&path, files::to_file(content, kind)).map_err(|e| e.to_string())?;
    programs::open(program, &path).map_err(|e| e.to_string())?;
    let _ = edit.wake.send(());
    log::info!("opened {} in {}", path.display(), if program.is_empty() { "the program the system has for it" } else { program });
    Ok(())
}

/// What is to be done with the clips that were to be edited.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Editing {
    /// They are for the editor of Ditto-RS.
    pub(crate) own: Vec<i64>,
    /// How many are open in another program.
    opened: usize,
    /// How many cannot be edited.
    not_editable: usize,
    pub(crate) problems: Vec<String>,
}

/// Ditto "Edit Clip". With Shift held down only the text of a clip is edited.
#[tauri::command(async, rename_all = "snake_case")]
pub fn edit_clips(app: AppHandle, ids: Vec<i64>) -> Editing {
    let text_only = input::shift_is_down();
    let settings = state(&app).settings().viewer;
    let tr = crate::i18n::translator(&app);
    let mut editing = Editing::default();
    for id in ids.into_iter().take(files::MAX_CLIPS) {
        // Not in the condition, which would hold the history for as long as the program takes to start.
        let content = state(&app).store().content(id);
        let Ok(content) = content else { continue };
        let Some(kind) = files::kind_of(Some(&content), text_only) else {
            // Formatted text without any text of its own is for our editor too.
            if content.html().is_some() { editing.own.push(id) } else { editing.not_editable += 1 }
            continue;
        };
        let program = match files::editor_for(kind, &settings) {
            Editor::Own => {
                editing.own.push(id);
                continue;
            }
            Editor::System => "",
            Editor::Program(program) => program,
        };
        match open(&app, Some(id), Some(&content), kind, program) {
            Ok(()) => editing.opened += 1,
            Err(e) => editing.problems.push(tr.t_with("The editor could not be started: {error}", &[("error", &e)])),
        }
    }
    editing
}

/// Ditto "New Clip". Whether another program has been opened for it: if not, it is for our editor.
#[tauri::command(async, rename_all = "snake_case")]
pub fn edit_new_clip(app: AppHandle) -> Result<bool, String> {
    let settings = state(&app).settings().viewer;
    let Some(kind) = files::kind_of(None, true) else { return Ok(false) };
    match files::editor_for(kind, &settings) {
        Editor::Own | Editor::System => Ok(false),
        Editor::Program(program) => {
            let opened = open(&app, None, None, kind, program);
            opened.map(|()| true).map_err(|e| crate::i18n::translator(&app).t_with("The editor could not be started: {error}", &[("error", &e)]))
        }
    }
}

/// The "Browse…" buttons beside the paths of the editors in the options.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_program(app: AppHandle) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file();
    if cfg!(windows) {
        dialog = dialog.add_filter(crate::i18n::translator(&app).t("Applications"), &["exe"]);
    }
    let Some(path) = dialog.blocking_pick_file() else { return Ok(None) };
    Ok(Some(path.into_path().map_err(|e| e.to_string())?.display().to_string()))
}
