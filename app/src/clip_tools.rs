//! Clips and groups: the commands behind `ditto_core::clip_tools` that are carried out in the
//! quick-paste window, and the folder with the files that are made of clips. Dragging is in
//! `dragging.rs` and "Delete Clip Data" in `clip_data.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use ditto_core::clip_tools::drag::{self, DragName};
use ditto_core::clip_tools::file_contents::{self, Contents};
use ditto_core::i18n::{Translator, mark};
use ditto_core::model::ClipContent;
use ditto_core::net::received::{self, KEEP_FOR};
use ditto_core::store::{ListScope, Store};
use tauri::{AppHandle, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::paste::PasteRequest;
use crate::state::{emit_clips_changed, state};

type CmdResult<T> = Result<T, String>;

/// How often old files are looked for.
const SWEEP_EVERY: Duration = Duration::from_secs(15 * 60);

/// What Ditto asks before it deletes every clip that is not used.
pub const DELETE_NON_USED: &str =
    mark("Delete all clips that are not groups, in groups, marked as never auto delete, has a shortcut key or marked as sticky.\n\nThis cannot be undone.");

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---- files that are made ---------------------------------------------------------------------

/// The files that are made of clips: those of a drag, and those whose contents are kept in the
/// history (Ditto: `PATH_DRAG_FILES`).
struct Made {
    root: PathBuf,
    /// What went on the clipboard last. It may still be pasted.
    on_clipboard: Mutex<Vec<PathBuf>>,
    /// What was given with "Set Drag File Name".
    name: Mutex<DragName>,
}

static MADE: OnceLock<Made> = OnceLock::new();

/// The folder they are made in, once the app is up.
pub fn root() -> Option<&'static Path> {
    MADE.get().map(|made| made.root.as_path())
}

/// The name that counts for the next drag.
pub fn drag_name() -> Option<String> {
    MADE.get().and_then(|made| lock(&made.name).get(Instant::now()).map(str::to_string))
}

pub fn init(app: &AppHandle) {
    let root = state(app).paths.data_dir.join(drag::FOLDER);
    if MADE.set(Made { root, on_clipboard: Mutex::default(), name: Mutex::default() }).is_err() {
        return;
    }
    // What the last run left behind.
    sweep(None);
    let spawned = std::thread::Builder::new().name("drag-files".into()).spawn(|| loop {
        std::thread::sleep(SWEEP_EVERY);
        sweep(Some(KEEP_FOR));
    });
    if let Err(e) = spawned {
        log::warn!("old files of drags are not removed: {e}");
    }
}

fn sweep(older_than: Option<Duration>) {
    let Some(made) = MADE.get() else { return };
    let keep = if older_than.is_some() { lock(&made.on_clipboard).clone() } else { Vec::new() };
    let removed = received::sweep(&made.root, older_than, &keep);
    if removed > 0 {
        log::debug!("removed {removed} folder(s) of files that were made of clips");
    }
}

/// Ditto-RS is closing: the files go, as those that were received do.
pub fn on_run_event(event: &RunEvent) {
    if matches!(event, RunEvent::Exit) {
        sweep(None);
    }
}

// ---- files that are kept in the history ------------------------------------------------------

/// Turn the files that are kept with these clips into files again. Returns their folders.
pub fn put_back(contents: &mut [ClipContent], root: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for content in contents.iter_mut().filter(|content| content.has(file_contents::FORMAT)) {
        match file_contents::put_back(content, root) {
            Ok(folder) => folders.extend(folder),
            Err(e) => log::warn!("could not write the files of a clip: {e}"),
        }
    }
    folders
}

fn put_back_for_clipboard(contents: &mut [ClipContent]) {
    let Some(made) = MADE.get() else { return };
    let folders = put_back(contents, &made.root);
    if !folders.is_empty() {
        *lock(&made.on_clipboard) = folders;
    }
}

/// Whether a paste is of the clips as they are. Of text alone, or of pictures, no file is needed.
fn is_whole(req: &PasteRequest) -> bool {
    !req.plain_text && req.transform.is_none() && req.combine_images.is_none()
}

/// For a paste of these clips: the files that are kept with them are files again.
pub fn put_back_files(contents: &mut [ClipContent], req: &PasteRequest) {
    if is_whole(req) {
        put_back_for_clipboard(contents);
    }
}

/// The same for the clip of a copy buffer.
pub fn with_kept_files(mut content: ClipContent) -> ClipContent {
    put_back_for_clipboard(std::slice::from_mut(&mut content));
    content
}

/// The files of a clip whose contents are to be imported, or `None` if they are in the history
/// already, which Ditto says nothing about.
fn files_to_import(store: &Store, id: i64) -> ditto_core::Result<Option<Vec<String>>> {
    let listed = store.data_item(id, ditto_core::formats::FILES)?;
    let files = ClipContent::new().with(ditto_core::formats::FILES, listed.unwrap_or_default()).files();
    let kept = store.summary(id)?.formats.iter().any(|format| format == file_contents::FORMAT);
    Ok(if kept && !files.is_empty() { None } else { Some(files) })
}

/// Ditto "Import File Contents From CF_HDROP" (`CQPasteWnd::DoActionSaveCF_HDROP_FileData`): the
/// files of the selected clips are read into the history. Returns what could not be, in words.
/// Async, because files can be large: the history is free while they are read.
#[tauri::command(rename_all = "snake_case")]
pub async fn import_file_contents(app: AppHandle, ids: Vec<i64>) -> CmdResult<Vec<String>> {
    let st = state(&app);
    let settings = st.settings();
    let tr = Translator::new(&settings.language);
    let mut problems = Vec::new();
    for id in ids {
        // A clip that has been deleted meanwhile is passed over.
        let Ok(Some(files)) = files_to_import(&st.store(), id) else { continue };
        let Contents { files, problems: told } = file_contents::read(&files, settings.clip_tools.max_file_contents_size);
        problems.extend(told.iter().map(|problem| problem.translated(&tr)));
        if files.is_empty() {
            continue;
        }
        if let Err(e) = st.store().keep_files(id, &files, settings.description_chars as usize) {
            log::error!("could not keep the files of clip {id}: {e}");
            problems.push(tr.t("Error saving data to database.").into());
        }
    }
    emit_clips_changed(&app);
    Ok(problems)
}

// ---- the list ----------------------------------------------------------------------------------

/// Ditto "Toggle Last Group Toggle": the list that is to be shown, if there is one to go to.
#[tauri::command(rename_all = "snake_case")]
pub fn toggle_last_group(app: AppHandle, scope: ListScope) -> CmdResult<Option<ListScope>> {
    state(&app).store().toggle_last_group(scope).map_err(err)
}

/// Ditto "Go to Entry": where a clip is in a list that is not searched, if it is in it.
#[tauri::command(rename_all = "snake_case")]
pub fn clip_position(app: AppHandle, id: i64, scope: ListScope) -> CmdResult<Option<usize>> {
    let st = state(&app);
    let include_grouped = st.settings().show_grouped_in_main;
    st.store().position(id, scope, include_grouped).map_err(err)
}

/// The past searches, the last one at the end (Ditto: `CSymbolEdit::LoadPastSearches`).
#[tauri::command(rename_all = "snake_case")]
pub fn past_searches(app: AppHandle) -> CmdResult<Vec<String>> {
    state(&app).store().past_searches().map_err(err)
}

/// Remember a search. Returns them all.
#[tauri::command(rename_all = "snake_case")]
pub fn remember_search(app: AppHandle, text: String) -> CmdResult<Vec<String>> {
    state(&app).store().remember_search(&text).map_err(err)
}

/// Ditto "Clear List" in the menu of the past searches.
#[tauri::command(rename_all = "snake_case")]
pub fn forget_searches(app: AppHandle) -> CmdResult<()> {
    state(&app).store().forget_searches().map_err(err)
}

/// Ditto "Set Drag File Name": what the files of the next drags are called.
#[tauri::command(rename_all = "snake_case")]
pub fn set_drag_file_name(name: String) {
    if let Some(made) = MADE.get() {
        lock(&made.name).set(&name, Instant::now());
    }
}

// ---- deleting what is not used -------------------------------------------------------------------

/// Ditto "Delete All Non Used Clips" in the tray menu (`CMainFrame::OnFirstDeleteallnonusedclips`).
/// Waits for the answer, so not on the main thread.
pub fn delete_non_used_from_tray(app: &AppHandle) {
    let tr = crate::i18n::translator(app);
    let sure = app
        .dialog()
        .message(tr.t(DELETE_NON_USED))
        .title("Ditto-RS")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(tr.t("OK").into(), tr.t("Cancel").into()))
        .blocking_show();
    if !sure {
        return;
    }
    match crate::commands::clear_history(app.clone()) {
        Ok(deleted) => log::info!("deleted {deleted} clip(s) that were not used"),
        Err(e) => {
            log::error!("could not delete the clips that are not used: {e}");
            app.dialog().message(e).title("Ditto-RS").kind(MessageDialogKind::Error).show(|_| {});
        }
    }
}

#[cfg(test)]
mod tests {
    use ditto_core::TextTransform;
    use ditto_core::clip_tools::file_contents::KeptFile;
    use ditto_core::store::AddOptions;

    use super::*;
    use crate::paste::Combine;

    fn kept(path: &str, data: &[u8]) -> ClipContent {
        let mut content = ClipContent::from_files(&[path.to_string()]);
        content.add_kept_files(&[KeptFile::new(path, data.to_vec())]);
        content
    }

    #[test]
    fn the_files_of_a_paste_are_there_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(drag::FOLDER);
        let mut contents = [kept("/gone/a.txt", b"one"), ClipContent::from_text("text"), kept("/gone/a.txt", b"two")];
        let folders = put_back(&mut contents, &root);
        assert_eq!(folders.len(), 2);
        let read = |content: &ClipContent| std::fs::read(&content.files()[0]).unwrap();
        assert_eq!((read(&contents[0]), read(&contents[2])), (b"one".to_vec(), b"two".to_vec()));
        assert_eq!(contents[1], ClipContent::from_text("text"));
        assert!(!contents[0].has(file_contents::FORMAT));
        // What was put on the clipboard last outlives the others.
        assert_eq!(received::sweep(&root, None, &folders[1..]), 1);
        assert!(!folders[0].exists() && folders[1].exists());
        // Where nothing can be written the clip is what it was, without its files.
        let file = dir.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let mut contents = [kept("/gone/a.txt", b"one")];
        assert!(put_back(&mut contents, &file).is_empty());
        assert_eq!(contents[0].files(), ["/gone/a.txt"]);
    }

    #[test]
    fn only_a_paste_of_the_clip_itself_needs_its_files() {
        assert!(is_whole(&PasteRequest::default()));
        assert!(is_whole(&PasteRequest { keep_order: true, from_popup: true, script: Some("guid".into()), ..Default::default() }));
        assert!(!is_whole(&PasteRequest { plain_text: true, ..Default::default() }));
        assert!(!is_whole(&PasteRequest { transform: Some(TextTransform::UpperCase), ..Default::default() }));
        assert!(!is_whole(&PasteRequest { combine_images: Some(Combine::Vertical), ..Default::default() }));
    }

    #[test]
    fn files_are_imported_once() {
        let mut store = Store::open_in_memory().unwrap();
        let mut add = |content: &ClipContent| store.add_clip(content, &AddOptions::default()).unwrap().id();
        let files = add(&ClipContent::from_files(&["/tmp/a".into(), "/tmp/b".into()]));
        let text = add(&ClipContent::from_text("/tmp/a"));
        let elsewhere = add(&ClipContent::new().with(ditto_core::net::remote::FORMAT, b"OFFICE\n10.0.0.1\n/tmp/a".to_vec()));
        assert_eq!(files_to_import(&store, files).unwrap(), Some(vec!["/tmp/a".into(), "/tmp/b".into()]));
        // There is nothing to import, which is said.
        assert_eq!(files_to_import(&store, text).unwrap(), Some(vec![]));
        assert_eq!(files_to_import(&store, elsewhere).unwrap(), Some(vec![]));
        store.keep_files(files, &[KeptFile::new("/tmp/a", b"one".to_vec())], 500).unwrap();
        assert_eq!(files_to_import(&store, files).unwrap(), None);
        store.delete_data_items(&[(files, "files".into())]).unwrap();
        assert_eq!(files_to_import(&store, files).unwrap(), Some(vec![]));
        assert!(files_to_import(&store, 99).is_err());
    }

    #[test]
    fn scopes_are_what_the_window_says() {
        assert_eq!(serde_json::from_str::<ListScope>(r#"{"kind":"main"}"#).unwrap(), ListScope::Main);
        assert_eq!(serde_json::to_string(&Some(ListScope::Group(3))).unwrap(), r#"{"kind":"group","id":3}"#);
        assert_eq!(serde_json::to_string(&Some(ListScope::Main)).unwrap(), r#"{"kind":"main"}"#);
    }
}
