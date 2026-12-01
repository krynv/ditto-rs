//! System tray / menu bar icon (Ditto: the tray icon and its `IDR_MENU` menu).

use std::sync::atomic::Ordering;
use std::time::Duration;

use ditto_core::i18n::{Translator, mark};
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager};

use crate::state::{EVENT_CAPTURE_CHANGED, EVENT_SETTINGS_CHANGED, state};
use crate::{capture, clip_data, clip_tools, commands, database, i18n, import_export, popup};

const TRAY_ID: &str = "main";
/// How long an icon that is not wanted is shown when the program starts (Ditto: `HIDE_ICON_TIMER`).
const SHOWN_AT_START: Duration = Duration::from_secs(40);

/// The entries of the menu: their id and their label in English, which is translated when the
/// menu is made and again whenever the language changes.
const SHOW: (&str, &str) = ("show", mark("Show Quick Paste"));
const CAPTURE: (&str, &str) = ("capture", mark("Connect To Clipboard"));
const SAVE_CURRENT: (&str, &str) = ("save_current", mark("Save Current Clipboard"));
const BACKUP: (&str, &str) = ("backup_database", mark("Backup Database"));
const RESTORE: (&str, &str) = ("restore_database", mark("Restore Database"));
const IMPORT_CLIPS: (&str, &str) = ("import_clips", mark("Import Clip(s)"));
const IMPORT: (&str, &str) = ("import", mark("Import Ditto Database…"));
const OPTIONS: (&str, &str) = ("options", mark("Options…"));
const GLOBAL_HOTKEYS: (&str, &str) = ("global_hotkeys", mark("Global Hot Keys"));
const DELETE_DATA: (&str, &str) = ("delete_data", mark("Delete Clip Data"));
const DELETE_NON_USED: (&str, &str) = ("delete_non_used", mark("Delete All Non Used Clips"));
const QUIT: (&str, &str) = ("quit", mark("Exit"));

/// The menu items, kept so that their state and their text can change at run time.
struct TrayItems {
    capture: CheckMenuItem<tauri::Wry>,
    plain: Vec<(MenuItem<tauri::Wry>, &'static str)>,
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let tr = i18n::translator(app);
    let paused = state(app).capture_paused.load(Ordering::Relaxed);
    let item = |(id, label): (&str, &'static str)| MenuItem::with_id(app, id, tr.t(label), true, None::<&str>).map(|item| (item, label));
    let (show, save_current, import, options, quit) = (item(SHOW)?, item(SAVE_CURRENT)?, item(IMPORT)?, item(OPTIONS)?, item(QUIT)?);
    let import_clips = item(IMPORT_CLIPS)?;
    let global_hotkeys = item(GLOBAL_HOTKEYS)?;
    let (delete_data, delete_non_used) = (item(DELETE_DATA)?, item(DELETE_NON_USED)?);
    let (backup, restore) = (item(BACKUP)?, item(RESTORE)?);
    let capture = CheckMenuItem::with_id(app, CAPTURE.0, tr.t(CAPTURE.1), true, !paused, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show.0,
            &PredefinedMenuItem::separator(app)?,
            &capture,
            &save_current.0,
            &PredefinedMenuItem::separator(app)?,
            &backup.0,
            &restore.0,
            &PredefinedMenuItem::separator(app)?,
            &import_clips.0,
            &import.0,
            &options.0,
            &global_hotkeys.0,
            &delete_data.0,
            &PredefinedMenuItem::separator(app)?,
            &delete_non_used.0,
            &PredefinedMenuItem::separator(app)?,
            &quit.0,
        ],
    )?;
    app.manage(TrayItems { capture, plain: vec![show, save_current, backup, restore, import_clips, import, options, global_hotkeys, delete_data, delete_non_used, quit] });

    #[cfg(target_os = "macos")]
    let (icon, template) = (tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?, true);
    #[cfg(not(target_os = "macos"))]
    let (icon, template) = (tauri::image::Image::from_bytes(include_bytes!("../icons/64x64.png"))?, false);

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .icon_as_template(template)
        .tooltip(tooltip(&tr, paused))
        .menu(&menu)
        // Ditto: left click opens the quick-paste window, right click shows the menu.
        // On macOS menu bar items conventionally open their menu on click.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(on_tray_event)
        .build(app)?;
    if !state(app).settings().advanced.show_tray_icon {
        // As in Ditto it is there for a while, for someone who has forgotten the hot key.
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(SHOWN_AT_START);
            follow_settings(&app);
        });
    }
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| follow_settings(&handle));
    Ok(())
}

/// "Display icon in system tray".
fn follow_settings(app: &AppHandle) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_visible(state(app).settings().advanced.show_tray_icon);
    }
}

fn tooltip(tr: &Translator, paused: bool) -> String {
    if paused { tr.t("Ditto-RS (not saving copies)").to_string() } else { "Ditto-RS".into() }
}

/// The language has changed: the menu and the tooltip are worded again.
pub fn retranslate(app: &AppHandle) {
    let tr = i18n::translator(app);
    if let Some(items) = app.try_state::<TrayItems>() {
        let _ = items.capture.set_text(tr.t(CAPTURE.1));
        for (item, label) in &items.plain {
            let _ = item.set_text(tr.t(label));
        }
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip(&tr, state(app).capture_paused.load(Ordering::Relaxed))));
    }
}

fn on_tray_event(tray: &TrayIcon, event: TrayIconEvent) {
    if cfg!(target_os = "macos") {
        return;
    }
    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
        popup::show(tray.app_handle());
    }
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "show" => popup::show(app),
        "capture" => {
            let paused = !state(app).capture_paused.load(Ordering::Relaxed);
            set_capture_paused(app, paused);
        }
        "save_current" => {
            let app = app.clone();
            std::thread::spawn(move || {
                capture::capture_now(&app, true);
            });
        }
        "backup_database" => {
            let app = app.clone();
            std::thread::spawn(move || database::back_up_from_tray(&app));
        }
        "restore_database" => {
            let app = app.clone();
            std::thread::spawn(move || database::restore_from_tray(&app));
        }
        "import_clips" => {
            let app = app.clone();
            std::thread::spawn(move || import_export::import_from_tray(&app));
        }
        "import" => {
            let app = app.clone();
            std::thread::spawn(move || commands::import_ditto_with_dialog(&app));
        }
        "options" => popup::open_settings(app),
        "global_hotkeys" => crate::hotkey_extras::show_list(app),
        "delete_data" => {
            let app = app.clone();
            std::thread::spawn(move || clip_data::open_from_tray(&app));
        }
        "delete_non_used" => {
            let app = app.clone();
            std::thread::spawn(move || clip_tools::delete_non_used_from_tray(&app));
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

/// Ditto "Connect To Clipboard" / "Disconnect From Clipboard".
pub fn set_capture_paused(app: &AppHandle, paused: bool) {
    state(app).capture_paused.store(paused, Ordering::Relaxed);
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip(&i18n::translator(app), paused)));
    }
    if let Some(items) = app.try_state::<TrayItems>() {
        let _ = items.capture.set_checked(!paused);
    }
    let _ = app.emit(EVENT_CAPTURE_CHANGED, paused);
}
