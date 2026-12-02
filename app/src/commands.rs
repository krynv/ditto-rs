//! Commands invoked by the web UI (`window.__TAURI__.core.invoke`).

use std::sync::atomic::Ordering;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ditto_core::ditto_import::{self, ImportOptions, ImportReport};
use ditto_core::model::{ClipContent, ClipKind, ClipSummary, Group, png_dimensions};
use ditto_core::search::{CompiledSearch, SearchMode, SearchScopes, SearchSpec};
use ditto_core::settings::Settings;
use ditto_core::store::{AddOptions, DuplicatePolicy, ListPage, ListQuery, ListScope, OrderOp, Stats, StickyOp};
use ditto_core::TextTransform;
use ditto_platform::input;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::paste::{self, PasteRequest};
use crate::state::{EVENT_SETTINGS_CHANGED, emit_clips_changed, emit_groups_changed, state};
use crate::{capture, hotkeys, popup, tray};

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", B64.encode(bytes))
}

// ---- listing ------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct ListRequest {
    pub scope: ListScope,
    pub query: String,
    pub mode: Option<SearchMode>,
    pub scopes: Option<SearchScopes>,
    /// Ditto "Show Starred Clips": those that are never auto deleted, of every group.
    pub starred: bool,
    pub offset: usize,
    pub limit: usize,
}

impl Default for ListRequest {
    fn default() -> Self {
        Self { scope: ListScope::Main, query: String::new(), mode: None, scopes: None, starred: false, offset: 0, limit: 100 }
    }
}

#[derive(Debug, Serialize)]
pub struct ListResponse {
    #[serde(flatten)]
    page: ListPage,
    /// The groups that a search finds by their names, after the last of the clips (Ditto lists
    /// them as rows of the same list).
    groups: Vec<Group>,
    /// Set when the search pattern is invalid (the list is then unfiltered).
    search_error: Option<String>,
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_clips(app: AppHandle, request: ListRequest) -> CmdResult<ListResponse> {
    let st = state(&app);
    let settings = st.settings();
    let spec = SearchSpec {
        query: request.query.clone(),
        mode: request.mode.unwrap_or(settings.search_mode),
        scopes: request.scopes.unwrap_or(settings.search_scopes),
        regex_case_sensitive: !settings.advanced.regex_case_insensitive,
    };
    let (search, search_error) = match CompiledSearch::compile(&spec) {
        Ok(s) => (s, None),
        Err(e) => (None, Some(e.to_string())),
    };
    if search_error.is_some() {
        return Ok(ListResponse { page: ListPage { items: Vec::new(), has_more: false }, groups: Vec::new(), search_error });
    }
    let query = ListQuery {
        scope: request.scope,
        include_grouped: settings.show_grouped_in_main,
        search: search.as_ref(),
        starred: request.starred,
        offset: request.offset,
        limit: request.limit.clamp(1, 1000),
    };
    let store = st.store();
    let page = store.list(&query).map_err(err)?;
    let groups = match &search {
        Some(search) if !page.has_more && !request.starred => {
            let within = match request.scope {
                ListScope::Main => None,
                ListScope::Group(id) => Some(id),
            };
            let here = |g: &Group| within.is_none() || g.parent_id == within;
            store.groups().map_err(err)?.into_iter().filter(|g| here(g) && search.matches_group(&g.name)).collect()
        }
        _ => Vec::new(),
    };
    Ok(ListResponse { page, groups, search_error: None })
}

#[derive(Debug, Serialize)]
pub struct FormatInfo {
    name: String,
    size: usize,
}

#[derive(Debug, Serialize)]
pub struct ClipDetails {
    summary: ClipSummary,
    text: Option<String>,
    text_truncated: bool,
    html: Option<String>,
    rtf_text: Option<String>,
    image: Option<String>,
    image_size: Option<(u32, u32)>,
    /// Text recognised in an image clip: `None` = not read (yet), empty = none found.
    image_text: Option<String>,
    files: Vec<String>,
    /// Where the files are, when they are on another computer.
    remote_files: Option<crate::remote_files::Origin>,
    formats: Vec<FormatInfo>,
}

const PREVIEW_TEXT_LIMIT: usize = 2_000_000;

#[tauri::command(rename_all = "snake_case")]
pub fn clip_details(app: AppHandle, id: i64) -> CmdResult<ClipDetails> {
    let st = state(&app);
    let store = st.store();
    let summary = store.summary(id).map_err(err)?;
    let content = store.content(id).map_err(err)?;
    let mut text = content.text().map(str::to_string);
    let mut text_truncated = false;
    if let Some(t) = &mut text {
        if t.len() > PREVIEW_TEXT_LIMIT {
            let cut = ditto_core::text::truncate_chars(t, PREVIEW_TEXT_LIMIT).len();
            t.truncate(cut);
            text_truncated = true;
        }
    }
    Ok(ClipDetails {
        text,
        text_truncated,
        html: content.html().map(str::to_string),
        rtf_text: content.rtf().map(ditto_core::text::rtf_to_text),
        image: content.png().map(|p| data_url("image/png", p)),
        image_size: content.png().and_then(png_dimensions),
        image_text: store.image_text(id).map_err(err)?,
        files: content.listed_files(),
        remote_files: crate::remote_files::origin(&content),
        formats: content.formats().iter().map(|f| FormatInfo { name: f.name.clone(), size: f.data.len() }).collect(),
        summary,
    })
}

/// A clip's formatted text for its row in the list; nothing for a clip without RTF.
#[tauri::command(async, rename_all = "snake_case")]
pub fn clip_row(app: AppHandle, id: i64) -> CmdResult<Option<String>> {
    let content = state(&app).store().content(id).map_err(err)?;
    Ok(if content.rtf().is_some_and(|rtf| rtf.len() > EDIT_LIMIT) { None } else { ditto_core::rich::row(&content) })
}

#[tauri::command(rename_all = "snake_case")]
pub fn clip_thumbnail(app: AppHandle, id: i64) -> CmdResult<Option<String>> {
    Ok(state(&app).store().thumbnail(id).map_err(err)?.map(|t| data_url("image/png", &t)))
}

// ---- pasting ------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
pub fn paste_clips(app: AppHandle, request: PasteRequest) -> CmdResult<()> {
    paste::paste(&app, request)
}

/// Put the selection on the clipboard without pasting or closing (Ctrl+C in the list).
#[tauri::command(rename_all = "snake_case")]
pub fn copy_clips(app: AppHandle, ids: Vec<i64>, plain_text: bool) -> CmdResult<()> {
    // Ditto has an option of its own for this, whatever the one for pastes says.
    let move_to_top = Some(state(&app).settings().copy_paste.update_order_on_ctrl_c);
    paste::paste(&app, PasteRequest { ids, plain_text, move_to_top, send_paste: Some(false), ..Default::default() })
}

#[derive(Debug, Serialize)]
pub struct TransformInfo {
    id: TextTransform,
    label: &'static str,
}

#[tauri::command(rename_all = "snake_case")]
pub fn text_transforms() -> Vec<TransformInfo> {
    TextTransform::ALL.iter().map(|&t| TransformInfo { id: t, label: t.label() }).collect()
}

// ---- editing ------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
pub fn delete_clips(app: AppHandle, ids: Vec<i64>) -> CmdResult<usize> {
    let st = state(&app);
    let had_hotkey = ids.iter().any(|id| st.store().summary(*id).is_ok_and(|s| s.hotkey.is_some()));
    let n = st.store().delete_clips(&ids).map_err(err)?;
    if had_hotkey {
        hotkeys::register_all(&app);
    }
    emit_clips_changed(&app);
    emit_groups_changed(&app);
    Ok(n)
}

#[tauri::command(rename_all = "snake_case")]
pub fn update_clip_text(app: AppHandle, id: i64, text: String) -> CmdResult<()> {
    let st = state(&app);
    let settings = st.settings();
    let chars = settings.description_chars as usize;
    st.store().change_clip(id, settings.viewer.update_description, |store| store.update_text(id, &text, chars)).map_err(err)?;
    emit_clips_changed(&app);
    Ok(())
}

/// More than this is too much for the editor, which is a page.
const EDIT_LIMIT: usize = 8_000_000;

#[derive(Debug, Serialize)]
pub struct ClipToEdit {
    text: String,
    /// What it looks like in the editor; nothing for a plain clip.
    html: Option<String>,
}

/// A clip for the editor: the whole of it, because the rest would be lost when it is saved.
#[tauri::command(rename_all = "snake_case")]
pub fn clip_to_edit(app: AppHandle, id: i64) -> CmdResult<ClipToEdit> {
    let content = state(&app).store().content(id).map_err(err)?;
    if [content.text(), content.html(), content.rtf()].into_iter().flatten().any(|part| part.len() > EDIT_LIMIT) {
        return Err(crate::i18n::translator(&app).t("the clip is too long to edit").into());
    }
    Ok(ClipToEdit { text: content.text().unwrap_or_default().to_string(), html: ditto_core::rich::editable(&content) })
}

/// The formats that a clip is saved with once it has formatting (Ditto saves the types it captures).
fn saved_formats(app: &AppHandle) -> ditto_core::rich::Saved {
    let capture = state(app).settings().capture;
    ditto_core::rich::Saved { html: capture.html, rtf: capture.rtf }
}

/// A clip is in the editor, or is not any more.
#[tauri::command(rename_all = "snake_case")]
pub fn set_editing(app: AppHandle, on: bool) {
    state(&app).editing.store(on, Ordering::SeqCst);
}

/// The fonts of the system, for the editor.
#[tauri::command(async, rename_all = "snake_case")]
pub fn system_fonts() -> Vec<String> {
    ditto_platform::fonts::families()
}

/// Ditto "Edit Clip" of a clip with formatting, which it keeps.
#[tauri::command(rename_all = "snake_case")]
pub fn update_clip_rich(app: AppHandle, id: i64, html: String) -> CmdResult<()> {
    let st = state(&app);
    let settings = st.settings();
    let chars = settings.description_chars as usize;
    let saved = saved_formats(&app);
    {
        let mut store = st.store();
        let content = ditto_core::rich::edited(&store.content(id).map_err(err)?, &html, saved);
        store.replace_content_as(id, &content, chars, settings.viewer.update_description).map_err(err)?;
    }
    emit_clips_changed(&app);
    Ok(())
}

/// Ditto "New Clip". `html` is what the editor holds, if it was given formatting there.
#[tauri::command(rename_all = "snake_case")]
pub fn new_clip(app: AppHandle, text: String, html: Option<String>, group_id: Option<i64>) -> CmdResult<i64> {
    let content = match html {
        Some(html) => ditto_core::rich::edited(&ClipContent::default(), &html, saved_formats(&app)),
        None => ClipContent::from_text(text),
    };
    if content.text().is_none_or(str::is_empty) {
        return Err(crate::i18n::translator(&app).t("the clip is empty").into());
    }
    let st = state(&app);
    let opts = AddOptions {
        duplicates: DuplicatePolicy::MoveToTop,
        description_chars: st.settings().description_chars as usize,
        group_id,
        count_as_copy: false,
        ..Default::default()
    };
    let id = st.store().add_clip(&content, &opts).map_err(err)?.id();
    emit_clips_changed(&app);
    emit_groups_changed(&app);
    Ok(id)
}

#[derive(Debug, Deserialize)]
pub struct ClipProperties {
    description: String,
    quick_paste_text: Option<String>,
    never_auto_delete: bool,
    hotkey: Option<String>,
    /// "Hotkey available globally". Not given: as it is.
    #[serde(default)]
    hotkey_global: Option<bool>,
}

/// Ditto "Copy Properties" dialog.
#[tauri::command(rename_all = "snake_case")]
pub fn update_clip_properties(app: AppHandle, id: i64, properties: ClipProperties) -> CmdResult<Vec<String>> {
    let st = state(&app);
    let hotkey = properties.hotkey.as_deref().map(str::trim).filter(|h| !h.is_empty());
    if let Some(h) = hotkey {
        hotkeys::parse(h)?;
    }
    let hotkey_changed;
    {
        let mut store = st.store();
        let before = store.summary(id).map_err(err)?;
        if !properties.description.trim().is_empty() && properties.description != before.description {
            store.set_description(id, &properties.description).map_err(err)?;
        }
        store.set_quick_paste_text(id, properties.quick_paste_text.as_deref()).map_err(err)?;
        store.set_never_auto_delete(id, properties.never_auto_delete).map_err(err)?;
        let was_global = store.clip_hotkey_is_global(id).map_err(err)?;
        let global = properties.hotkey_global.unwrap_or(was_global);
        hotkey_changed = before.hotkey.as_deref() != hotkey || (hotkey.is_some() && global != was_global);
        if hotkey_changed {
            store.set_clip_hotkey(id, hotkey, global).map_err(err)?;
        }
    }
    let problems = if hotkey_changed { hotkeys::register_all(&app) } else { Vec::new() };
    emit_clips_changed(&app);
    Ok(problems)
}

#[tauri::command(rename_all = "snake_case")]
pub fn set_sticky(app: AppHandle, id: i64, op: StickyOp, scope: ListScope) -> CmdResult<()> {
    state(&app).store().set_sticky(id, op, scope).map_err(err)?;
    emit_clips_changed(&app);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn move_clip(app: AppHandle, id: i64, op: OrderOp, scope: ListScope) -> CmdResult<()> {
    let st = state(&app);
    let include_grouped = st.settings().show_grouped_in_main;
    st.store().move_clip(id, op, scope, include_grouped).map_err(err)?;
    emit_clips_changed(&app);
    Ok(())
}

// ---- groups -------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
pub fn list_groups(app: AppHandle) -> CmdResult<Vec<Group>> {
    state(&app).store().groups().map_err(err)
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_group(app: AppHandle, name: String, parent_id: Option<i64>, clip_ids: Option<Vec<i64>>) -> CmdResult<i64> {
    let st = state(&app);
    let id = {
        let mut store = st.store();
        let id = store.create_group(&name, parent_id).map_err(err)?;
        if let Some(ids) = clip_ids.filter(|ids| !ids.is_empty()) {
            store.move_to_group(&ids, Some(id)).map_err(err)?;
        }
        id
    };
    emit_groups_changed(&app);
    emit_clips_changed(&app);
    Ok(id)
}

#[tauri::command(rename_all = "snake_case")]
pub fn rename_group(app: AppHandle, id: i64, name: String) -> CmdResult<()> {
    state(&app).store().rename_group(id, &name).map_err(err)?;
    emit_groups_changed(&app);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn delete_group(app: AppHandle, id: i64, delete_clips: bool) -> CmdResult<()> {
    let had_hotkeys = state(&app).store().group_hotkeys(id).map_err(err)? != Default::default();
    state(&app).store().delete_group(id, delete_clips).map_err(err)?;
    // Its clips may have had some too.
    if had_hotkeys || delete_clips {
        hotkeys::register_all(&app);
    }
    emit_groups_changed(&app);
    emit_clips_changed(&app);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn move_to_group(app: AppHandle, ids: Vec<i64>, group_id: Option<i64>) -> CmdResult<()> {
    state(&app).store().move_to_group(&ids, group_id).map_err(err)?;
    emit_groups_changed(&app);
    emit_clips_changed(&app);
    Ok(())
}

// ---- settings -----------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
pub fn get_settings(app: AppHandle) -> Settings {
    state(&app).settings()
}

#[derive(Debug, Serialize)]
pub struct SaveSettingsResult {
    settings: Settings,
    /// Hotkeys that could not be registered, etc.
    warnings: Vec<String>,
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_settings(app: AppHandle, settings: Settings) -> CmdResult<SaveSettingsResult> {
    for hk in std::iter::once(&settings.hotkey_activate)
        .chain(std::iter::once(&settings.hotkey_text_only_paste))
        .chain(settings.position_hotkeys.iter())
        .filter(|h| !h.trim().is_empty())
    {
        hotkeys::parse(hk)?;
    }
    crate::copy_buffers::validate(&settings)?;
    crate::hotkey_extras::validate(&settings)?;
    let st = state(&app);
    let old_zoom = st.settings().ui_zoom;
    let old_language = st.settings().language;
    let old_copy_paste = st.settings().copy_paste;
    let settings = Settings { viewer: settings.viewer.clone().saved_by_options(&st.settings().viewer), ..settings };
    let settings = Settings { shell: settings.shell.clone().saved_by_options(&st.settings().shell), ..settings };
    let mut saved = st.set_settings(settings).map_err(err)?;
    if saved.language != old_language {
        // The windows follow through the settings-changed event; the tray menu and the title of
        // the options window are the program's own.
        tray::retranslate(&app);
        popup::retranslate(&app);
    }
    if saved.ui_zoom != old_zoom {
        // "Reset to Defaults" can change the interface size; the windows are resized to match.
        popup::zoom_changed(&app, old_zoom);
        saved = st.settings();
    }
    // Nothing is being recorded any more.
    st.hotkeys_suspended.store(false, Ordering::SeqCst);
    let mut warnings = hotkeys::register_all(&app);
    if let Err(e) = apply_autostart(&app, saved.start_on_login) {
        warnings.push(crate::i18n::translator(&app).t_with("Start on login: {error}", &[("error", &e)]));
    }
    // What cannot be used of what has just been entered.
    if saved.copy_paste != old_copy_paste {
        warnings.extend(saved.copy_paste.problems(&crate::i18n::translator(&app)));
    }
    if capture::apply_retention(&mut st.store(), &saved) > 0 {
        emit_clips_changed(&app);
    }
    let _ = app.emit(EVENT_SETTINGS_CHANGED, &saved);
    // "Read the text in images" may have been switched on.
    crate::image_text::wake(&app);
    Ok(SaveSettingsResult { settings: saved, warnings })
}

/// "Interface size" from the quick-paste menu, the options window or ⌘+ / ⌘−. Unlike the other
/// options it applies at once, so the effect is visible while choosing.
#[tauri::command(rename_all = "snake_case")]
pub fn set_ui_zoom(app: AppHandle, percent: u32) -> CmdResult<Settings> {
    let st = state(&app);
    let mut settings = st.settings();
    let old_zoom = settings.ui_zoom;
    settings.ui_zoom = percent;
    let saved = st.set_settings(settings).map_err(err)?;
    if saved.ui_zoom != old_zoom {
        popup::zoom_changed(&app, old_zoom);
    }
    // Read again: resizing the quick-paste window updated its saved size.
    let saved = st.settings();
    let _ = app.emit(EVENT_SETTINGS_CHANGED, &saved);
    Ok(saved)
}

pub fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let launcher = app.autolaunch();
    let current = launcher.is_enabled().unwrap_or(false);
    match autostart_change(enabled, current, state(app).paths.portable) {
        Some(true) => launcher.enable().map_err(err)?,
        Some(false) => launcher.disable().map_err(err)?,
        None => {}
    }
    Ok(())
}

/// What becomes of the system's entry that starts Ditto-RS at login: it is written (`Some(true)`),
/// removed (`Some(false)`) or left. One of the same name may be another copy's, so a portable copy
/// writes its own place each time, as Ditto does with "OK" (`SetRunOnStartUp`).
fn autostart_change(wanted: bool, there: bool, portable: bool) -> Option<bool> {
    match (wanted, there) {
        (true, false) => Some(true),
        (true, true) => portable.then_some(true),
        (false, true) => Some(false),
        (false, false) => None,
    }
}

/// At start the system is made to do what the options say. A portable copy only reads whether the
/// system starts one, as Ditto reads it for its options (`GetRunOnStartUp`), and writes nothing
/// before its options are saved: the entry may be that of a copy installed on this computer.
pub fn autostart_at_start(app: &AppHandle) {
    let st = state(app);
    if st.paths.portable {
        let there = app.autolaunch().is_enabled().unwrap_or(false);
        if there != st.settings().start_on_login {
            st.update_settings(|s| s.start_on_login = there);
        }
    } else if let Err(e) = apply_autostart(app, st.settings().start_on_login) {
        log::warn!("start on login: {e}");
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn reset_settings(app: AppHandle) -> CmdResult<SaveSettingsResult> {
    // The scripts are the user's own work, not an option: a reset leaves them alone.
    let scripts = state(&app).settings().scripts;
    let fresh = state(&app).paths.fresh_settings();
    save_settings(app, Settings { scripts, ..fresh })
}

// ---- app / database -----------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct AppInfo {
    version: &'static str,
    os: &'static str,
    data_dir: String,
    db_path: String,
    /// Why the history is not open, while it is waited for.
    database_problem: Option<String>,
    /// The description has a window of its own here.
    description_window: bool,
    portable: bool,
    can_paste: bool,
    /// Whether "Interface size" works here (the web view can zoom).
    zoom_supported: bool,
    capture_paused: bool,
    hotkey_problems: Vec<String>,
}

#[tauri::command(rename_all = "snake_case")]
pub fn app_info(app: AppHandle) -> AppInfo {
    let st = state(&app);
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        data_dir: st.paths.data_dir.display().to_string(),
        db_path: crate::database::path(&app).display().to_string(),
        database_problem: crate::database::problem(&app),
        // On Linux it took the keyboard and kept it (tried under WSLg): there it is shown in the list.
        description_window: !cfg!(target_os = "linux"),
        portable: st.paths.portable,
        can_paste: input::can_send_keystrokes(false),
        zoom_supported: ditto_platform::webview_zoom_supported(),
        capture_paused: st.capture_paused.load(Ordering::Relaxed),
        hotkey_problems: st.lock_hotkey_problems().clone(),
    }
}

#[tauri::command(rename_all = "snake_case")]
pub fn stats(app: AppHandle) -> CmdResult<Stats> {
    state(&app).store().stats().map_err(err)
}

/// Text recognition in image clips, for the options window.
#[derive(Debug, Serialize)]
pub struct ImageTextStatus {
    /// "Apple Vision", "Windows OCR" or "Tesseract".
    engine: &'static str,
    available: bool,
    /// The languages it reads, or what to install: a text to translate, with a place for `languages`.
    detail: &'static str,
    languages: String,
    /// Image clips whose text has been read, and those still waiting.
    read: i64,
    waiting: i64,
}

/// Async so it stays off the main thread: finding the engine can start a process (Linux).
#[tauri::command(rename_all = "snake_case")]
pub async fn image_text_status(app: AppHandle) -> CmdResult<ImageTextStatus> {
    let status = ditto_platform::ocr::status();
    let (read, waiting) = state(&app).store().image_text_progress().map_err(err)?;
    Ok(ImageTextStatus { engine: status.engine, available: status.available, detail: status.detail, languages: status.languages, read, waiting })
}

#[tauri::command(rename_all = "snake_case")]
pub fn compact_database(app: AppHandle) -> CmdResult<Stats> {
    let st = state(&app);
    let mut store = st.store();
    store.compact().map_err(err)?;
    store.stats().map_err(err)
}

#[tauri::command(rename_all = "snake_case")]
pub fn clear_history(app: AppHandle) -> CmdResult<usize> {
    let n = state(&app).store().clear_history().map_err(err)?;
    emit_clips_changed(&app);
    Ok(n)
}

/// Pick a Ditto.db with a file dialog and import it.
#[tauri::command(rename_all = "snake_case")]
pub async fn import_ditto_database(app: AppHandle) -> CmdResult<Option<ImportReport>> {
    let tr = crate::i18n::translator(&app);
    let Some(path) = app
        .dialog()
        .file()
        .set_title(tr.t("Import a Ditto database (Ditto.db)"))
        .add_filter(tr.t("Ditto database"), &["db"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = path.into_path().map_err(err)?;
    import_from(&app, &path).map(Some)
}

pub fn import_from(app: &AppHandle, path: &std::path::Path) -> CmdResult<ImportReport> {
    let st = state(app);
    let opts = ImportOptions { description_chars: st.settings().description_chars as usize, ..Default::default() };
    let report = ditto_import::import_ditto_db(path, &mut st.store(), &opts).map_err(|e| e.translated(&crate::i18n::now()))?;
    log::info!("imported {path:?}: {report:?}");
    hotkeys::register_all(app);
    emit_groups_changed(app);
    emit_clips_changed(app);
    crate::image_text::wake(app);
    Ok(report)
}

/// Tray menu entry: run the import and report the result in a message box.
pub fn import_ditto_with_dialog(app: &AppHandle) {
    let tr = crate::i18n::translator(app);
    let Some(path) = app.dialog().file().set_title(tr.t("Import a Ditto database (Ditto.db)")).add_filter(tr.t("Ditto database"), &["db"]).blocking_pick_file()
    else {
        return;
    };
    let message = match path.into_path().map_err(err).and_then(|p| import_from(app, &p)) {
        Ok(r) => tr.t_with(
            "Imported {clips} clip(s) and {groups} group(s).\n{duplicates} duplicate(s) and {unsupported} clip(s) without a supported format were skipped.",
            &[("clips", &r.clips_imported), ("groups", &r.groups_imported), ("duplicates", &r.duplicates_skipped), ("unsupported", &r.unsupported_skipped)],
        ),
        Err(e) => tr.t_with("Import failed: {error}", &[("error", &e)]),
    };
    app.dialog().message(message).title("Ditto-RS").kind(MessageDialogKind::Info).show(|_| {});
}

/// Ditto "Save To File" / "Export Clip(s) to Text/Image File(s)".
#[tauri::command(rename_all = "snake_case")]
pub async fn save_clip_to_file(app: AppHandle, id: i64) -> CmdResult<Option<String>> {
    let content = state(&app).store().content(id).map_err(err)?;
    let tr = crate::i18n::translator(&app);
    let (bytes, ext, filter) = match content.kind() {
        ClipKind::Image => (content.png().unwrap_or_default().to_vec(), "png", tr.t("PNG image")),
        _ => match (content.plain_text(), content.html()) {
            (Some(t), _) => (t.into_bytes(), "txt", tr.t("Text")),
            (None, Some(h)) => (h.as_bytes().to_vec(), "html", "HTML"),
            _ => return Err(tr.t("this clip has nothing that can be saved to a file").into()),
        },
    };
    let Some(path) = app.dialog().file().set_file_name(format!("clip-{id}.{ext}")).add_filter(filter, &[ext]).blocking_save_file() else {
        return Ok(None);
    };
    let path = path.into_path().map_err(err)?;
    std::fs::write(&path, bytes).map_err(err)?;
    Ok(Some(path.display().to_string()))
}

// ---- windows ------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
pub fn hide_popup(app: AppHandle) {
    popup::hide(&app);
}

#[tauri::command(rename_all = "snake_case")]
pub fn open_settings(app: AppHandle) {
    popup::open_settings(&app);
}

/// A hotkey is being recorded, or is not any more. Until it is, the hotkeys are keys like any
/// other (Ditto turns them off while its keyboard options are open).
#[tauri::command(rename_all = "snake_case")]
pub fn suspend_hotkeys(app: AppHandle, on: bool) {
    hotkeys::suspend(&app, on);
}

/// The quick-paste window is about to show a native context menu (see `popup::on_window_event`).
#[tauri::command(rename_all = "snake_case")]
pub fn context_menu_opening(app: AppHandle) {
    *state(&app).lock_menu_shown_at() = Some(std::time::Instant::now());
}

#[tauri::command(rename_all = "snake_case")]
pub fn set_capture_paused(app: AppHandle, paused: bool) -> bool {
    tray::set_capture_paused(&app, paused);
    paused
}

/// Ditto "Save Current Clipboard" (works even when capture is paused).
#[tauri::command(rename_all = "snake_case")]
pub async fn save_current_clipboard(app: AppHandle) -> Option<i64> {
    capture::capture_now(&app, true)
}

#[tauri::command(rename_all = "snake_case")]
pub fn toggle_keep_open(app: AppHandle) -> bool {
    let st = state(&app);
    let keep = !st.settings().keep_open_on_blur;
    st.update_settings(|s| s.keep_open_on_blur = keep);
    crate::window_look::keep_open_changed(&app);
    keep
}

#[tauri::command(rename_all = "snake_case")]
pub fn request_paste_permission() -> bool {
    input::can_send_keystrokes(true)
}

#[tauri::command(rename_all = "snake_case")]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::autostart_change;

    #[test]
    fn a_portable_copy_puts_its_own_place_in_the_entry() {
        for portable in [false, true] {
            assert_eq!(autostart_change(true, false, portable), Some(true));
            assert_eq!(autostart_change(false, true, portable), Some(false));
            assert_eq!(autostart_change(false, false, portable), None);
        }
        // An entry that is there may be that of an installed copy: only a portable one takes it over.
        assert_eq!(autostart_change(true, true, false), None);
        assert_eq!(autostart_change(true, true, true), Some(true));
    }
}
