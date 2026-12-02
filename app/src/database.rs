//! Where the history is, as far as the app is concerned: another place for it (Ditto: "Database
//! Path", `COptionsGeneral::OnApply`), "Backup Database" and "Restore Database", waiting for one
//! that cannot be opened (`CNoDbFrameWnd`), and the statistics of Ditto's Stats page. What happens
//! to the files is `ditto_core::database`.
//!
//! The history in use is only let go of once the other one is open and the settings name it. Its
//! file stays where it is.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use ditto_core::database::{self, BACKUP_EXTENSION, Found};
use ditto_core::i18n::{Message, Translator, mark};
use ditto_core::settings::Settings;
use ditto_core::statistics::{Saved, Trip};
use ditto_core::store::Store;
use ditto_core::{Error, now_ms};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::paths::Paths;
use crate::popup;
use crate::state::{EVENT_SETTINGS_CHANGED, emit_clips_changed, emit_groups_changed, state};

/// Tells the windows that another history is open, or that "Remove All" has emptied this one. What
/// they know about clips and groups is not about any that are there.
pub const EVENT_DATABASE_CHANGED: &str = "database-changed";
/// How often a history that cannot be opened is tried again (Ditto: `TIMER_OPEN_DB`).
const TRY_AGAIN: Duration = Duration::from_secs(15);

type CmdResult<T> = Result<T, String>;

/// Managed by Tauri.
pub struct Database {
    path: Mutex<PathBuf>,
    /// Why it cannot be opened, while an empty one stands in for it.
    problem: Mutex<Option<String>>,
    /// Held while another one takes its place.
    moving: Mutex<()>,
    /// When the program was started.
    started: i64,
    /// Which history it is that is open: another number for every one that takes the place of the one
    /// before. The same numbers of clips mean other clips in it.
    number: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Database {
    fn new(path: PathBuf, problem: Option<String>) -> Database {
        Database { path: Mutex::new(path), problem: Mutex::new(problem), moving: Mutex::new(()), started: now_ms(), number: AtomicU64::new(0) }
    }
}

/// Open the history. One that cannot be opened is waited for: no other is begun in its place, and
/// what is copied meanwhile is not saved, as in Ditto.
pub fn open_at_start(paths: &Paths) -> (Store, Database) {
    match paths.open_store() {
        Ok(store) => (store, Database::new(paths.db.clone(), None)),
        Err(e) => {
            log::error!("cannot open the clip history {}: {e}", paths.db.display());
            let store = Store::stand_in().expect("a database in memory");
            (store, Database::new(paths.db.clone(), Some(e.to_string())))
        }
    }
}

pub fn init(app: &AppHandle) {
    if is_waiting(app) {
        wait(app);
    }
}

/// Where the history is.
pub fn path(app: &AppHandle) -> PathBuf {
    lock(&app.state::<Database>().path).clone()
}

/// Which history is open. It is that one for as long as the history is held.
pub fn number(app: &AppHandle) -> u64 {
    app.state::<Database>().number.load(Ordering::SeqCst)
}

/// Why the history is not open, if it is not.
pub fn problem(app: &AppHandle) -> Option<String> {
    app.try_state::<Database>().and_then(|db| lock(&db.problem).clone())
}

pub fn is_waiting(app: &AppHandle) -> bool {
    problem(app).is_some()
}

fn wait(app: &AppHandle) {
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("wait-for-database".into()).spawn(move || {
        while is_waiting(&app) {
            std::thread::sleep(TRY_AGAIN);
            let db = app.state::<Database>();
            let _moving = lock(&db.moving);
            if !is_waiting(&app) {
                return;
            }
            let path = path(&app);
            match state(&app).paths.open_at(&path) {
                Ok(store) => {
                    log::info!("the clip history {} can be opened now", path.display());
                    go_over(&app, state(&app).store(), store, path);
                }
                Err(e) => *lock(&db.problem) = Some(e.to_string()),
            }
        }
    });
    if let Err(e) = spawned {
        log::error!("cannot wait for the clip history: {e}");
    }
}

/// Go over to another history, which is open.
fn go_over(app: &AppHandle, mut current: MutexGuard<'_, Store>, store: Store, path: PathBuf) {
    log::info!("the clip history is {}", path.display());
    let mut store = store;
    crate::copy_paste::listen_to(app, &mut store);
    let before = std::mem::replace(&mut *current, store);
    {
        let db = app.state::<Database>();
        // While the history is held: whoever has it knows which one it is.
        db.number.fetch_add(1, Ordering::SeqCst);
        *lock(&db.path) = path;
        *lock(&db.problem) = None;
    }
    drop(current);
    drop(before);
    // What is open in an editor is not in this history.
    crate::external_edit::forget(app);
    crate::hotkeys::register_all(app);
    let _ = app.emit(EVENT_DATABASE_CHANGED, ());
    emit_groups_changed(app);
    emit_clips_changed(app);
    crate::image_text::wake(app);
}

// ---- another place ------------------------------------------------------------------------------

/// What there is at a path that was typed into the options.
#[derive(Debug, Serialize)]
pub struct Look {
    /// The path, with the environment variables in it filled in.
    path: String,
    found: Found,
    /// It is the history that is open.
    current: bool,
    /// There is a history that could be copied there.
    can_copy: bool,
}

/// Async, as reading through a large file takes a moment.
#[tauri::command(async, rename_all = "snake_case")]
pub fn database_look(app: AppHandle, path: String) -> Look {
    let target = database::resolve(&path, &state(&app).paths.data_dir);
    let waiting = is_waiting(&app);
    let current = !waiting && database::same_file(&target, &self::path(&app));
    Look { found: if current { Found::History } else { database::look(&target) }, path: target.display().to_string(), current, can_copy: !waiting }
}

/// A path with environment variables in it, for the line under its field. Nothing if there are none.
#[tauri::command(rename_all = "snake_case")]
pub fn database_resolve(app: AppHandle, path: String) -> Option<String> {
    database::has_variables(&path).then(|| database::resolve(&path, &state(&app).paths.data_dir).display().to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The history that is there.
    Open,
    /// This history, which goes along.
    Copy,
    /// A new one.
    Create,
}

/// A history that is open and ready to take the place of the one in use.
struct Ready {
    store: Store,
    settings: Settings,
    notes: Vec<Message>,
}

const INVALID: &str = mark("Invalid Database");
const DITTOS: &str = mark("This is a database of Ditto. “Import Ditto Database…” brings its clips over.");
const NEWER: &str = mark("{path} was made by a newer version of Ditto-RS.");
const MISSING: &str = mark("The database {path} does not exist.");
const RAISED: &str = mark("“Maximum number of saved copies” is {count} now, so that none of its clips are deleted.");
const NO_EXPIRY: &str = mark("“Paste entries expire after” is off now, so that none of its clips are deleted.");
const EDITING: &str = mark("Close the editor first: what is in it is a clip of this database.");
const NOT_OPEN: &str = mark("The database is not open.");

/// The limits of the settings are for the clips that come. A history that is taken over with more or
/// older ones would lose them with the next copy.
fn keep_all(store: &Store, settings: &mut Settings) -> ditto_core::Result<Vec<Message>> {
    let (by_number, by_age) = store.beyond_limits(settings.limit_entries.then_some(settings.max_entries), settings.expire_entries.then_some(settings.expire_days))?;
    let mut notes = Vec::new();
    if by_number > 0 {
        settings.max_entries = u32::try_from(store.count()?).unwrap_or(u32::MAX);
        notes.push(Message::new(RAISED).with("count", settings.max_entries));
    }
    if by_age > 0 {
        settings.expire_entries = false;
        notes.push(Message::new(NO_EXPIRY));
    }
    Ok(notes)
}

/// Everything that has to go well before the history in use is let go of: the other one is there, is
/// a history, is complete if it is a copy, and can be opened.
fn prepare(current: &Store, settings: &Settings, own: &Path, path: &Path, typed: &str, how: How) -> ditto_core::Result<Ready> {
    let mut settings = settings.clone();
    let open = |path: &Path| if path == own { Store::open(path) } else { Store::open_chosen(path) };
    let mut notes = Vec::new();
    let store = match how {
        How::Copy => {
            current.copy_to(path)?;
            open(path)?
        }
        How::Create => {
            let new = Store::create_chosen(path)?;
            if path == own {
                drop(new);
                Store::open(path)?
            } else {
                new
            }
        }
        How::Open => {
            match database::look(path) {
                Found::History => {}
                Found::Missing => return Err(Error::Message(Message::new(MISSING).with("path", path.display()))),
                Found::Newer => return Err(Error::Message(Message::new(NEWER).with("path", path.display()))),
                Found::Dittos => return Err(Error::Message(Message::new(DITTOS))),
                Found::Invalid => return Err(Error::Message(Message::new(INVALID))),
            }
            let store = open(path)?;
            notes = keep_all(&store, &mut settings)?;
            store
        }
    };
    settings.viewer.database_path = database::to_save(typed, path, own);
    Ok(Ready { store, settings, notes })
}

/// What has become of the settings with it, and what there is to say about that.
#[derive(Debug, Serialize)]
pub struct Moved {
    settings: Settings,
    path: String,
    /// Where the history of before is, if it is there.
    before: Option<String>,
    notes: Vec<String>,
}

fn move_to(app: &AppHandle, path: PathBuf, typed: &str, how: How) -> CmdResult<Moved> {
    let tr = crate::i18n::translator(app);
    let st = state(app);
    let db = app.state::<Database>();
    let _moving = lock(&db.moving);
    // What is saved from the editor later would go to another clip of the same number.
    if st.editing.load(Ordering::SeqCst) {
        return Err(tr.t(EDITING).into());
    }
    if how == How::Copy && is_waiting(app) {
        return Err(tr.t(NOT_OPEN).into());
    }
    let before = self::path(app);
    if !is_waiting(app) && database::same_file(&path, &before) {
        return Ok(Moved { settings: st.settings(), path: path.display().to_string(), before: None, notes: Vec::new() });
    }
    // Held from here on: what is copied meanwhile waits, and is saved to the other one.
    let current = st.store();
    let ready = prepare(&current, &st.settings(), &st.paths.own_db(), &path, typed, how).map_err(|e| e.translated(&tr))?;
    let saved = st.set_settings(ready.settings).map_err(|e| e.translated(&tr))?;
    go_over(app, current, ready.store, path.clone());
    let _ = app.emit(EVENT_SETTINGS_CHANGED, &saved);
    let notes = ready.notes.iter().map(|note| note.translated(&tr)).collect();
    let before = (before != path && before.exists()).then(|| before.display().to_string());
    Ok(Moved { settings: saved, path: path.display().to_string(), before, notes })
}

/// Another place for the history, once the options window has asked what is to become of it.
#[tauri::command(async, rename_all = "snake_case")]
pub fn database_move(app: AppHandle, path: String, how: How) -> CmdResult<Moved> {
    let target = database::resolve(&path, &state(&app).paths.data_dir);
    move_to(&app, target, &path, how)
}

/// Ditto's "..." button beside "Database Path": a history that is there already.
#[tauri::command(rename_all = "snake_case")]
pub async fn database_browse(app: AppHandle) -> CmdResult<Option<String>> {
    let tr = crate::i18n::translator(&app);
    let Some(file) = app.dialog().file().set_title(tr.t("Open Database")).add_filter(tr.t("Ditto-RS Databases"), &["db"]).blocking_pick_file() else {
        return Ok(None);
    };
    Ok(Some(file.into_path().map_err(|e| e.to_string())?.display().to_string()))
}

// ---- backup and restore -------------------------------------------------------------------------

/// How it went, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    text: String,
    error: bool,
}

fn outcome(result: CmdResult<String>) -> Outcome {
    match result {
        Ok(text) => Outcome { text, error: false },
        Err(text) => Outcome { text, error: true },
    }
}

/// A folder to look in for backups first: the one earlier versions have put them in.
fn backups_dir(app: &AppHandle) -> Option<PathBuf> {
    let dir = state(app).paths.backups_dir();
    std::fs::create_dir_all(&dir).is_ok().then_some(dir)
}

/// Ditto adds ".zdb" to a name without an ending. Where the dialog has not, nothing was asked about
/// the longer name, so a file that has it is left alone.
fn with_extension(file: PathBuf) -> PathBuf {
    if file.extension().is_some() {
        return file;
    }
    let longer = file.with_extension(BACKUP_EXTENSION);
    if longer.exists() { file } else { longer }
}

fn ask_and_back_up(app: &AppHandle) -> Option<Outcome> {
    let tr = crate::i18n::translator(app);
    if is_waiting(app) {
        return Some(outcome(Err(tr.t(NOT_OPEN).into())));
    }
    let name = format!("Ditto-RS {}.{BACKUP_EXTENSION}", chrono::Local::now().format("%Y-%m-%d %H-%M"));
    let mut dialog = app.dialog().file().set_title(tr.t("Backup Database")).set_file_name(name).add_filter(tr.t("Ditto database backups (.zdb)"), &[BACKUP_EXTENSION]);
    if let Some(dir) = backups_dir(app) {
        dialog = dialog.set_directory(dir);
    }
    let file = match dialog.blocking_save_file()?.into_path() {
        Ok(file) => with_extension(file),
        Err(e) => return Some(outcome(Err(e.to_string()))),
    };
    let done = database::backup(&state(app).store(), &file);
    Some(outcome(match done {
        Ok(()) => Ok(tr.t_with("Backup written to {path}", &[("path", &file.display())])),
        Err(e) => Err(e.translated(&tr)),
    }))
}

fn restore_from(app: &AppHandle, backup: &Path, tr: &Translator) -> CmdResult<String> {
    let st = state(app);
    if st.editing.load(Ordering::SeqCst) {
        return Err(tr.t(EDITING).into());
    }
    let restored = database::restore(backup, &st.paths.data_dir, st.settings().description_chars as usize).map_err(|e| e.translated(tr))?;
    // In the data folder a name is enough: it is right after the folder has been moved, too.
    let typed = restored.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let moved = move_to(app, restored.path, &typed, How::Open)?;
    let mut text = tr.tn("Restored 1 clip.", "Restored {count} clips.", u64::try_from(restored.clips).unwrap_or(0), &[]);
    let kept = moved.before.map(|path| tr.t_with("The database from before is still at {path}.", &[("path", &path)]));
    for part in kept.into_iter().chain(moved.notes) {
        text.push(' ');
        text.push_str(&part);
    }
    Ok(text)
}

fn ask_and_restore(app: &AppHandle) -> Option<Outcome> {
    let tr = crate::i18n::translator(app);
    let mut dialog = app.dialog().file().set_title(tr.t("Restore Database")).add_filter(tr.t("Ditto database backups (.zdb)"), &[BACKUP_EXTENSION, "db"]);
    if let Some(dir) = backups_dir(app) {
        dialog = dialog.set_directory(dir);
    }
    let file = match dialog.blocking_pick_file()?.into_path() {
        Ok(file) => file,
        Err(e) => return Some(outcome(Err(e.to_string()))),
    };
    Some(outcome(restore_from(app, &file, &tr)))
}

/// The window that asked shows how it went if it is still there: the quick-paste window usually
/// closes when a dialog opens. Otherwise a message box does.
fn for_the_window(window: &WebviewWindow, outcome: Outcome) -> Option<Outcome> {
    let there = if window.label() == popup::POPUP { crate::window_look::is_shown(window) } else { window.is_visible().unwrap_or(false) };
    if there {
        return Some(outcome);
    }
    message_box(window.app_handle(), &outcome);
    None
}

fn message_box(app: &AppHandle, outcome: &Outcome) {
    let kind = if outcome.error { MessageDialogKind::Error } else { MessageDialogKind::Info };
    app.dialog().message(&outcome.text).title("Ditto-RS").kind(kind).show(|_| {});
}

/// Ditto "Backup Database".
#[tauri::command(rename_all = "snake_case")]
pub async fn backup_database(window: WebviewWindow) -> Option<Outcome> {
    let outcome = ask_and_back_up(window.app_handle())?;
    for_the_window(&window, outcome)
}

/// Ditto "Restore Database".
#[tauri::command(rename_all = "snake_case")]
pub async fn restore_database(window: WebviewWindow) -> Option<Outcome> {
    let outcome = ask_and_restore(window.app_handle())?;
    for_the_window(&window, outcome)
}

/// The two in the tray menu.
pub fn back_up_from_tray(app: &AppHandle) {
    if let Some(outcome) = ask_and_back_up(app) {
        message_box(app, &outcome);
    }
}

pub fn restore_from_tray(app: &AppHandle) {
    if let Some(outcome) = ask_and_restore(app) {
        message_box(app, &outcome);
    }
}

// ---- statistics ---------------------------------------------------------------------------------

/// What Ditto's Stats page has besides the odometer.
#[derive(Debug, Serialize)]
pub struct MoreStats {
    trip: Trip,
    saved: Saved,
    /// Which history the figures are of (see [`number`]).
    database: u64,
    /// When the program was started, in milliseconds since the Unix epoch, and since then:
    last_started: i64,
    clips_sent: u64,
    clips_received: u64,
}

#[tauri::command(rename_all = "snake_case")]
pub fn more_stats(app: AppHandle) -> CmdResult<MoreStats> {
    let st = state(&app);
    let (trip, saved, database) = {
        let store = st.store();
        (store.trip().map_err(|e| e.to_string())?, store.saved().map_err(|e| e.to_string())?, number(&app))
    };
    let (clips_sent, clips_received) = crate::network::node(&app).map(|node| node.status()).map_or((0, 0), |s| (s.clips_sent, s.clips_received));
    Ok(MoreStats { trip, saved, database, last_started: app.state::<Database>().started, clips_sent, clips_received })
}

/// Ditto: the "Reset" button of the trip odometer.
#[tauri::command(rename_all = "snake_case")]
pub fn reset_trip(app: AppHandle) -> CmdResult<()> {
    state(&app).store().reset_trip().map_err(|e| e.to_string())
}

/// Why "Remove All" is not done now, if it is not. The windows let go of every clip they show
/// afterwards, the editor as well: what is in it would be lost.
fn cannot_remove_all(waiting: bool, editing: bool) -> Option<&'static str> {
    if waiting {
        Some(NOT_OPEN)
    } else if editing {
        Some(EDITING)
    } else {
        None
    }
}

/// Ditto's "Remove All" on its Stats page, once the options window has had the answer to Ditto's
/// warning (`COptionsStats::OnRemoveAll`). The windows are told as they are of another history: no
/// clip or group they know of is there any more. Async: a large history takes a moment.
#[tauri::command(async, rename_all = "snake_case")]
pub fn remove_all(app: AppHandle) -> CmdResult<()> {
    let tr = crate::i18n::translator(&app);
    let st = state(&app);
    // No other history takes the place of this one meanwhile.
    let db = app.state::<Database>();
    let _moving = lock(&db.moving);
    if let Some(why) = cannot_remove_all(is_waiting(&app), st.editing.load(Ordering::SeqCst)) {
        return Err(tr.t(why).into());
    }
    st.store().remove_all().map_err(|e| e.translated(&tr))?;
    log::info!("removed every clip and group");
    // Their hot keys go with them.
    crate::hotkeys::register_all(&app);
    let _ = app.emit(EVENT_DATABASE_CHANGED, ());
    emit_groups_changed(&app);
    emit_clips_changed(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use ditto_core::ClipContent;
    use ditto_core::store::{AddOptions, ListQuery};

    use super::*;

    fn add(s: &mut Store, text: &str) {
        s.add_clip(&ClipContent::from_text(text), &AddOptions::default()).unwrap();
    }

    fn texts(s: &Store) -> Vec<String> {
        s.list(&ListQuery { include_grouped: true, limit: 1000, ..Default::default() }).unwrap().items.into_iter().map(|c| c.description).collect()
    }

    /// The app's own folder with a history of two clips in it.
    fn place() -> (tempfile::TempDir, Paths, Store) {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let paths = Paths { db: data.join("history.db"), settings: data.join("settings.json"), data_dir: data, portable: false };
        let mut store = paths.open_store().unwrap();
        add(&mut store, "one");
        add(&mut store, "two");
        (dir, paths, store)
    }

    fn go(paths: &Paths, current: &Store, path: &Path, how: How) -> ditto_core::Result<Ready> {
        prepare(current, &Settings::default(), &paths.own_db(), path, &path.display().to_string(), how)
    }

    fn says(result: ditto_core::Result<Ready>) -> String {
        result.err().unwrap().translated(&Translator::new("en"))
    }

    #[test]
    fn a_history_that_goes_along_is_all_there_at_both_places() {
        let (dir, paths, store) = place();
        let target = dir.path().join("sync").join("clips.db");
        let ready = go(&paths, &store, &target, How::Copy).unwrap();
        assert_eq!(texts(&ready.store), ["two", "one"]);
        assert_eq!(ready.settings.viewer.database_path, target.display().to_string());
        assert_eq!(texts(&store), ["two", "one"], "and where it was");
        // The settings lead there the next time.
        ready.settings.save(&paths.settings).unwrap();
        assert_eq!(database::chosen_path(&paths.settings), Some(target.display().to_string()));
        assert!(says(go(&paths, &store, &target, How::Copy)).starts_with("There is something at "));
        // And back again: the old file is still there, so it can be gone back to, but not be replaced.
        let back = go(&paths, &ready.store, &paths.own_db(), How::Open).unwrap();
        assert_eq!((texts(&back.store).len(), back.settings.viewer.database_path.as_str()), (2, ""));
        assert!(go(&paths, &ready.store, &paths.own_db(), How::Copy).is_err());
    }

    #[test]
    fn a_new_one_is_begun_only_where_there_is_nothing() {
        let (dir, paths, store) = place();
        let target = dir.path().join("new.db");
        let ready = go(&paths, &store, &target, How::Create).unwrap();
        assert!(texts(&ready.store).is_empty());
        drop(ready);
        assert!(go(&paths, &store, &target, How::Create).is_err() && go(&paths, &store, &paths.own_db(), How::Create).is_err());
        assert_eq!(texts(&store), ["two", "one"]);
    }

    #[test]
    fn only_a_history_is_opened() {
        let (dir, paths, store) = place();
        let at = |name: &str| dir.path().join(name);
        std::fs::write(at("letter.db"), "dear reader").unwrap();
        assert_eq!(says(go(&paths, &store, &at("letter.db"), How::Open)), "Invalid Database");
        assert_eq!(says(go(&paths, &store, dir.path(), How::Open)), "Invalid Database");
        assert_eq!(says(go(&paths, &store, &at("nothing.db"), How::Open)), format!("The database {} does not exist.", at("nothing.db").display()));
        assert_eq!(std::fs::read_to_string(at("letter.db")).unwrap(), "dear reader");
        assert!(!at("nothing.db").exists());
    }

    #[test]
    fn the_limits_do_not_empty_a_history_that_is_taken_over() {
        let (dir, paths, store) = place();
        let other = dir.path().join("large.db");
        let mut large = Store::create_chosen(&other).unwrap();
        for i in 0..30 {
            add(&mut large, &format!("clip {i}"));
        }
        large.connection().execute("UPDATE clips SET last_used_at = 1 WHERE id < 10", []).unwrap();
        drop(large);
        let settings = Settings { max_entries: 20, expire_entries: true, ..Default::default() };
        let ready = prepare(&store, &settings, &paths.own_db(), &other, "large.db", How::Open).unwrap();
        assert_eq!((ready.settings.max_entries, ready.settings.expire_entries, ready.settings.limit_entries), (30, false, true));
        let said: Vec<String> = ready.notes.iter().map(|n| n.translated(&Translator::new("en"))).collect();
        assert_eq!(said, ["“Maximum number of saved copies” is 30 now, so that none of its clips are deleted.", "“Paste entries expire after” is off now, so that none of its clips are deleted."]);
        let mut taken_over = ready.store;
        assert_eq!(crate::capture::apply_retention(&mut taken_over, &ready.settings), 0);
        // With limits that it keeps to they stay as they are.
        let ready = prepare(&store, &Settings::default(), &paths.own_db(), &other, "large.db", How::Open).unwrap();
        assert_eq!((ready.settings.max_entries, ready.notes.len()), (500, 0));
    }

    #[test]
    fn a_history_that_cannot_be_opened_is_waited_for() {
        let (dir, mut paths, store) = place();
        drop(store);
        let (store, database) = open_at_start(&paths);
        assert_eq!((texts(&store).len(), lock(&database.problem).clone()), (2, None));
        // The disk that it is on is not there.
        paths.db = dir.path().join("no disk").join("clips.db");
        let (mut store, database) = open_at_start(&paths);
        assert!(lock(&database.problem).is_some() && !paths.db.exists(), "and no other is begun");
        assert_eq!(*lock(&database.path), paths.db);
        assert!(store.add_clip(&ClipContent::from_text("lost?"), &AddOptions::default()).is_err(), "what is copied is not saved to what is thrown away");
        // It is not a database at all.
        paths.db = dir.path().join("letter.db");
        std::fs::write(&paths.db, "dear reader").unwrap();
        assert!(lock(&open_at_start(&paths).1.problem).is_some());
        assert_eq!(std::fs::read_to_string(&paths.db).unwrap(), "dear reader");
    }

    #[test]
    fn remove_all_waits_for_the_history_and_for_the_editor() {
        let said = |waiting, editing| cannot_remove_all(waiting, editing).map(|why| Translator::new("en").t(why));
        assert_eq!(said(false, false), None);
        assert_eq!(said(true, false), Some("The database is not open."));
        assert_eq!(said(false, true), Some("Close the editor first: what is in it is a clip of this database."));
        assert_eq!(said(true, true), Some("The database is not open."));
    }

    #[test]
    fn a_backup_gets_dittos_ending() {
        let dir = tempfile::tempdir().unwrap();
        let name = |n: &str| with_extension(dir.path().join(n)).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!((name("clips"), name("clips.zdb"), name("clips.2026")), ("clips.zdb".into(), "clips.zdb".into(), "clips.2026".into()));
        std::fs::write(dir.path().join("clips.zdb"), "").unwrap();
        assert_eq!(name("clips"), "clips", "nobody was asked about that one");
    }
}
