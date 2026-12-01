//! "Delete Clip Data" (Ditto: `CDeleteClipData`): a window that lists every format of every clip,
//! so that what is large or old can be found and taken out of the history. What is in the window
//! is drawn by `ui/clip_data.js`, and the history's part is `ditto_core::clip_tools::data_items`.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use ditto_core::clip_tools::data_items::{DataItems, Deleted};
use ditto_core::clip_tools::file_contents;
use ditto_core::i18n::{Translator, mark};
use ditto_core::model::{ClipContent, ClipSummary, formats};
use ditto_core::store::Store;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Listener, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

use crate::popup::{self, POPUP};
use crate::state::{EVENT_SETTINGS_CHANGED, emit_clips_changed, emit_groups_changed, state};
use crate::{commands, database, hotkeys, i18n};

pub const WINDOW: &str = "clip-data";
/// Tells the quick-paste window to show the properties of a clip (its id).
pub const EVENT_SHOW_PROPERTIES: &str = "show-clip-properties";

/// Window size at 100 % "Interface size", in logical pixels (width, height).
const SIZE: (f64, f64) = (1180.0, 560.0);
const MIN: (f64, f64) = (640.0, 360.0);
/// More of a text than this is not shown.
const TEXT_LIMIT: usize = 500_000;

const GONE: &str = mark("This clip data is no longer in the history.");

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Held while the window is opened, so that asking for it twice at the same moment does not try to
/// create two.
static OPENING: Mutex<()> = Mutex::new(());

fn opening() -> MutexGuard<'static, ()> {
    OPENING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn init(app: &AppHandle) {
    // "Interface size" zooms every window, and the language is that of every window.
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| {
        if let Some(window) = handle.get_webview_window(WINDOW) {
            popup::apply_zoom(&window, popup::zoom_factor(&state(&handle).settings()));
            let _ = window.set_title(i18n::translator(&handle).t("Delete Clip Data"));
        }
    });
}

/// Open the window, or bring it to the front if it is there (Ditto: `CMainFrame::OnDeleteClipData`).
/// Not on the main thread: creating a window there can deadlock on Windows.
fn open(app: &AppHandle) -> CmdResult<()> {
    let _opening = opening();
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let zoom = popup::zoom_factor(&state(app).settings());
    // Larger at a larger interface size, but never larger than the screen (less its title bar).
    let screen = app.primary_monitor().ok().flatten().as_ref().map(popup::screen_of).map(|(w, h)| (w, h - 40.0));
    let ((width, height), (min_width, min_height)) = popup::scaled_size(SIZE, MIN, zoom, screen);
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("clip_data.html".into()))
        .title(i18n::translator(app).t("Delete Clip Data"))
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .center()
        .focused(true)
        .build()
        .map_err(err)?;
    popup::apply_zoom(&window, zoom);
    let _ = window.set_focus();
    Ok(())
}

pub fn open_from_tray(app: &AppHandle) {
    if let Err(e) = open(app) {
        log::error!("cannot open the window of the clip data: {e}");
    }
}

/// "Delete Clip Data" in the menu of the quick-paste window.
#[tauri::command(rename_all = "snake_case")]
pub async fn clip_data_open(app: AppHandle) -> CmdResult<()> {
    open(&app)
}

/// "Close" in the window.
#[tauri::command(rename_all = "snake_case")]
pub fn clip_data_close(app: AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.close();
    }
}

// ---- the list -----------------------------------------------------------------------------------

/// Everything there is, what the database takes up and which one it is.
#[derive(Debug, Serialize)]
pub struct Items {
    #[serde(flatten)]
    items: DataItems,
    db_bytes: i64,
    database: u64,
}

/// The items of all clips. Async: of a large history this takes a moment.
#[tauri::command(rename_all = "snake_case")]
pub async fn clip_data_items(app: AppHandle) -> CmdResult<Items> {
    let st = state(&app);
    let store = st.store();
    Ok(Items { items: store.data_items().map_err(err)?, db_bytes: store.stats().map_err(err)?.db_bytes, database: database::number(&app) })
}

/// Delete some of the items, each a clip and one of its formats. The window deletes many in
/// several steps, so that it can say how far it has got and be stopped. Returns how many are gone
/// and what the database takes up. Nothing is deleted of another history than the one that was listed.
#[tauri::command(rename_all = "snake_case")]
pub async fn clip_data_delete(app: AppHandle, items: Vec<(i64, String)>, database: u64) -> CmdResult<(Deleted, i64)> {
    let st = state(&app);
    let (deleted, db_bytes) = {
        let mut store = st.store();
        if database != database::number(&app) {
            return Err(i18n::translator(&app).t(GONE).into());
        }
        (store.delete_data_items(&items).map_err(err)?, store.stats().map_err(err)?.db_bytes)
    };
    log::info!("deleted {} item(s) of clips, and {} clip(s) of which nothing was left", deleted.items, deleted.clips);
    if deleted.hotkeys {
        hotkeys::register_all(&app);
    }
    if deleted.items > 0 {
        emit_clips_changed(&app);
        emit_groups_changed(&app);
    }
    Ok((deleted, db_bytes))
}

/// "Compact and Repair Database". Returns what the database takes up afterwards.
#[tauri::command(rename_all = "snake_case")]
pub async fn clip_data_compact(app: AppHandle) -> CmdResult<i64> {
    // Off the main thread, which the command of the options keeps waiting.
    Ok(commands::compact_database(app)?.db_bytes)
}

// ---- one item -------------------------------------------------------------------------------------

/// An item, as the window shows it in full (Ditto: `CDeleteClipData::SetDescriptionWindowText`).
/// Whatever cannot be shown is shown as the title of its clip.
#[derive(Debug, Serialize)]
pub struct Item {
    summary: ClipSummary,
    text: String,
    text_truncated: bool,
    html: Option<String>,
    image: Option<String>,
}

fn item(store: &Store, id: i64, format: &str) -> ditto_core::Result<Option<Item>> {
    let Some(data) = store.data_item(id, format)? else { return Ok(None) };
    let summary = store.summary(id)?;
    let content = ClipContent::new().with(format, data);
    let text = match format {
        formats::TEXT => content.text().map(str::to_string),
        formats::RTF => content.rtf().map(ditto_core::text::rtf_to_text),
        formats::FILES => Some(content.files().join("\n")),
        file_contents::FORMAT => Some(content.kept_files().into_iter().map(|file| file.path).collect::<Vec<_>>().join("\n")),
        _ => None,
    };
    let mut text = text.unwrap_or_else(|| summary.description.clone());
    let text_truncated = text.len() > TEXT_LIMIT;
    if text_truncated {
        let end = (0..=TEXT_LIMIT).rev().find(|&at| text.is_char_boundary(at)).unwrap_or(0);
        text.truncate(end);
    }
    let html = if format == formats::HTML { content.html().filter(|html| html.len() <= TEXT_LIMIT).map(str::to_string) } else { None };
    let image = content.png().map(|png| commands::data_url("image/png", png));
    Ok(Some(Item { summary, text, text_truncated, html, image }))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clip_data_item(app: AppHandle, id: i64, format: String) -> CmdResult<Option<Item>> {
    item(&state(&app).store(), id, &format).map_err(err)
}

/// What an item is as a file: what it ends in and what the dialog calls such files. Nothing if it
/// cannot be saved (Ditto: `CDeleteClipData::SaveClipDataItemToFile`).
fn file_type(tr: &Translator, format: &str) -> Option<(&'static str, String)> {
    match format {
        formats::PNG => Some(("png", tr.t("PNG image").into())),
        formats::TEXT => Some(("txt", tr.t("Text").into())),
        formats::RTF => Some(("rtf", "RTF".into())),
        _ => None,
    }
}

/// "Save To File" in the menu of the list. Returns the file, if one was chosen.
#[tauri::command(rename_all = "snake_case")]
pub async fn clip_data_save(app: AppHandle, id: i64, format: String) -> CmdResult<Option<String>> {
    let st = state(&app);
    let settings = st.settings();
    let tr = Translator::new(&settings.language);
    let Some((ending, files)) = file_type(&tr, &format) else {
        return Err(tr.t("this clip has nothing that can be saved to a file").into());
    };
    let Some(data) = st.store().data_item(id, &format).map_err(err)? else {
        return Err(tr.t(GONE).into());
    };
    let mut dialog = app.dialog().file().set_file_name(format!("clip-{id}.{ending}")).add_filter(files, &[ending]);
    if Path::new(&settings.last_import_dir).is_dir() {
        dialog = dialog.set_directory(&settings.last_import_dir);
    }
    let Some(path) = dialog.blocking_save_file() else { return Ok(None) };
    let path = path.into_path().map_err(err)?;
    std::fs::write(&path, data).map_err(err)?;
    Ok(Some(path.display().to_string()))
}

/// "Properties" in the menu of the list. They are shown where they always are.
#[tauri::command(rename_all = "snake_case")]
pub async fn clip_data_properties(app: AppHandle, id: i64) -> CmdResult<()> {
    state(&app).store().summary(id).map_err(|_| i18n::translator(&app).t(GONE).to_string())?;
    let handle = app.clone();
    app.run_on_main_thread(move || {
        popup::show(&handle);
        let _ = handle.emit_to(POPUP, EVENT_SHOW_PROPERTIES, id);
    })
    .map_err(err)
}

#[cfg(test)]
mod tests {
    use ditto_core::clip_tools::file_contents::KeptFile;
    use ditto_core::store::AddOptions;

    use super::*;

    fn add(store: &mut Store, content: &ClipContent) -> i64 {
        store.add_clip(content, &AddOptions::default()).unwrap().id()
    }

    #[test]
    fn the_window_gets_the_list_in_the_form_it_reads() {
        let mut store = Store::open_in_memory().unwrap();
        let id = add(&mut store, &ClipContent::from_text("hello").with(formats::HTML, b"<b>hello</b>".to_vec()));
        store.set_quick_paste_text(id, Some("sig")).unwrap();
        let clip = store.summary(id).unwrap();
        let json = serde_json::to_value(Items { items: store.data_items().unwrap(), db_bytes: 4096, database: 2 }).unwrap();
        assert_eq!(json, serde_json::json!({
            "clips": [[id, "hello", "sig", clip.created_at, clip.last_used_at]],
            "formats": ["html", "text"],
            "items": [[0, 0, 12], [0, 1, 5]],
            "db_bytes": 4096,
            "database": 2,
        }));
        // What is to be deleted is said as a clip and a format, and answered with a number to show.
        let items: Vec<(i64, String)> = serde_json::from_str(&format!(r#"[[{id}, "html"]]"#)).unwrap();
        let deleted = store.delete_data_items(&items).unwrap();
        assert_eq!(serde_json::to_string(&(deleted, 5)).unwrap(), r#"[{"items":1,"clips":0,"hotkeys":false},5]"#);
        let shown = serde_json::to_value(item(&store, id, "text").unwrap()).unwrap();
        for field in ["created_at", "last_used_at", "never_auto_delete", "quick_paste_text", "hotkey", "sticky", "description"] {
            assert!(shown["summary"].get(field).is_some(), "{field}");
        }
        assert_eq!((&shown["text"], &shown["text_truncated"], &shown["html"], &shown["image"]), (&"hello".into(), &false.into(), &().into(), &().into()));
    }

    #[test]
    fn an_item_is_shown_as_what_it_is() {
        let mut store = Store::open_in_memory().unwrap();
        let rich = ClipContent::from_text("hi ✓")
            .with(formats::HTML, b"<b>hi</b>".to_vec())
            .with(formats::RTF, b"{\\rtf1\\ansi formatted}".to_vec())
            .with(formats::PNG, vec![0x89, b'P', b'N', b'G'])
            .with("com.example.note", vec![0, 1, 255]);
        let id = add(&mut store, &rich);
        store.set_description(id, "greeting").unwrap();
        let shown = |format: &str| item(&store, id, format).unwrap().unwrap();
        assert_eq!((shown("text").text.as_str(), shown("text").html, shown("text").image), ("hi ✓", None, None));
        assert!(shown("rtf").text.contains("formatted") && !shown("rtf").text.contains("rtf1"));
        assert_eq!((shown("html").html.as_deref(), shown("html").text.as_str()), (Some("<b>hi</b>"), "greeting"));
        assert_eq!(shown("png").image.as_deref(), Some("data:image/png;base64,iVBORw=="));
        // What cannot be shown is shown as its clip is called.
        assert_eq!((shown("com.example.note").text.as_str(), shown("com.example.note").html), ("greeting", None));
        assert_eq!(shown("text").summary.id, id);
        assert!(item(&store, id, "files").unwrap().is_none() && item(&store, 99, "text").unwrap().is_none());
    }

    #[test]
    fn of_files_their_names_are_shown_and_not_what_is_in_them() {
        let mut store = Store::open_in_memory().unwrap();
        let id = add(&mut store, &ClipContent::from_files(&["/tmp/a.txt".into(), "/tmp/b.txt".into()]));
        store.keep_files(id, &[KeptFile::new("/tmp/a.txt", b"secret".to_vec())], 500).unwrap();
        assert_eq!(item(&store, id, "files").unwrap().unwrap().text, "/tmp/a.txt\n/tmp/b.txt");
        assert_eq!(item(&store, id, file_contents::FORMAT).unwrap().unwrap().text, "/tmp/a.txt");
    }

    #[test]
    fn a_long_text_is_cut() {
        let mut store = Store::open_in_memory().unwrap();
        let id = add(&mut store, &ClipContent::from_text("✓".repeat(TEXT_LIMIT / 3 + 1)));
        let shown = item(&store, id, "text").unwrap().unwrap();
        assert!(shown.text_truncated && shown.text.len() <= TEXT_LIMIT && shown.text.len() > TEXT_LIMIT - 3);
    }

    #[test]
    fn only_some_items_can_be_saved_as_files() {
        let tr = Translator::new("en");
        let ending = |format: &str| file_type(&tr, format).map(|(ending, _)| ending);
        assert_eq!((ending("png"), ending("text"), ending("rtf")), (Some("png"), Some("txt"), Some("rtf")));
        for format in ["html", "files", "remote_files", "com.example.note", file_contents::FORMAT] {
            assert_eq!(ending(format), None, "{format}");
        }
    }
}
