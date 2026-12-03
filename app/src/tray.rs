//! System tray / menu bar icon (Ditto: the tray icon and its `IDR_MENU` menu).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use ditto_core::i18n::{Translator, mark};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager};

use crate::state::{EVENT_CAPTURE_CHANGED, EVENT_SETTINGS_CHANGED, state};
use crate::{capture, clip_data, clip_tools, commands, database, i18n, import_export, popup, shell};

pub const TRAY_ID: &str = "main";
/// How long an icon that is not wanted is shown when the program starts (Ditto: `HIDE_ICON_TIMER`).
const SHOWN_AT_START: Duration = Duration::from_secs(40);

/// The entries of the menu: their id and their label in English, which is translated when the
/// menu is made and again whenever the language changes.
const SHOW: (&str, &str) = ("show", mark("Show Quick Paste"));
const OPTIONS: (&str, &str) = ("options", mark("Options…"));
const STARTUP_MESSAGE: (&str, &str) = ("startup_message", mark("Show Startup Message"));
const GLOBAL_HOTKEYS: (&str, &str) = ("global_hotkeys", mark("Global Hot Keys"));
const DELETE_DATA: (&str, &str) = ("delete_data", mark("Delete Clip Data"));
const DELETE_NON_USED: (&str, &str) = ("delete_non_used", mark("Delete All Non Used Clips"));
const BACKUP: (&str, &str) = ("backup_database", mark("Backup Database"));
const RESTORE: (&str, &str) = ("restore_database", mark("Restore Database"));
const IMPORT_CLIPS: (&str, &str) = ("import_clips", mark("Import Clip(s)"));
const IMPORT: (&str, &str) = ("import", mark("Import Ditto Database…"));
const NEW_CLIP: (&str, &str) = ("new_clip", mark("New Clip"));
const HELP: (&str, &str) = ("help", mark("Help"));
const CAPTURE: &str = "capture";
/// What "Connect To Clipboard" says: Ditto names it after what it does (`UpdateMenuConnectCV`).
const CONNECT: &str = mark("Connect to Clipboard");
const DISCONNECT: &str = mark("Disconnect from Clipboard");
const SAVE_CURRENT: (&str, &str) = ("save_current", mark("Save Current Clipboard"));
const QUIT: (&str, &str) = ("quit", mark("Exit"));
/// What the tooltip says after the name while copies are not saved (Ditto: "Ditto [Disconnected]").
const DISCONNECTED: &str = mark("[Disconnected]");

/// An entry of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Plain((&'static str, &'static str)),
    /// "Show Startup Message", ticked while it is on.
    StartupMessage,
    /// Connect to the clipboard or disconnect from it.
    Capture,
    Separator,
}

/// Ditto's menu (`IDR_MENU`), in its order. "Import Ditto Database…" is beside "Import Clip(s)", above it.
const MENU: [Entry; 22] = [
    Entry::Plain(SHOW),
    Entry::Plain(OPTIONS),
    Entry::Separator,
    Entry::StartupMessage,
    Entry::Plain(GLOBAL_HOTKEYS),
    Entry::Plain(DELETE_DATA),
    Entry::Separator,
    Entry::Plain(DELETE_NON_USED),
    Entry::Separator,
    Entry::Plain(BACKUP),
    Entry::Plain(RESTORE),
    Entry::Separator,
    Entry::Plain(IMPORT),
    Entry::Plain(IMPORT_CLIPS),
    Entry::Plain(NEW_CLIP),
    Entry::Separator,
    Entry::Plain(HELP),
    Entry::Separator,
    Entry::Capture,
    Entry::Plain(SAVE_CURRENT),
    Entry::Separator,
    Entry::Plain(QUIT),
];

/// What the icon shows (Ditto: `IDR_MAINFRAME`, `IDI_DITTO_NOCOPYCB` with its yellow dot and
/// `IDI_MAINFRAME_NO_DB` with its red one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Connected,
    Disconnected,
    /// The database cannot be opened and is waited for.
    NoDatabase,
}

fn look(waiting: bool, paused: bool) -> Look {
    if waiting {
        Look::NoDatabase
    } else if paused {
        Look::Disconnected
    } else {
        Look::Connected
    }
}

/// The pictures of a look: in colour, and of one colour for macOS, which draws its menu bar icons in
/// the colour of the menu bar. There the dot is a shape with a mark in it for the problem. Both are in
/// every build, so that every build finds out whether they are there.
fn pictures(look: Look) -> (&'static [u8], &'static [u8]) {
    match look {
        Look::Connected => (include_bytes!("../icons/64x64.png"), include_bytes!("../icons/tray-template.png")),
        Look::Disconnected => (include_bytes!("../icons/tray-disconnected.png"), include_bytes!("../icons/tray-template-disconnected.png")),
        Look::NoDatabase => (include_bytes!("../icons/tray-no-db.png"), include_bytes!("../icons/tray-template-no-db.png")),
    }
}

fn picture(look: Look) -> &'static [u8] {
    let (colour, template) = pictures(look);
    if cfg!(target_os = "macos") { template } else { colour }
}

/// The menu items, kept so that their state and their text can change at run time.
struct TrayItems {
    capture: MenuItem<tauri::Wry>,
    startup_message: CheckMenuItem<tauri::Wry>,
    plain: Vec<(MenuItem<tauri::Wry>, &'static str)>,
    /// What the icon shows now.
    shown: Mutex<Look>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let tr = i18n::translator(app);
    let paused = state(app).capture_paused.load(Ordering::Relaxed);
    let menu = Menu::new(app)?;
    let startup_message = CheckMenuItem::with_id(app, STARTUP_MESSAGE.0, tr.t(STARTUP_MESSAGE.1), true, state(app).settings().shell.show_startup_message, None::<&str>)?;
    let capture = MenuItem::with_id(app, CAPTURE, tr.t(connect_label(paused)), true, None::<&str>)?;
    let mut plain = Vec::new();
    for entry in MENU {
        match entry {
            Entry::Plain((id, label)) => {
                let item = MenuItem::with_id(app, id, tr.t(label), true, None::<&str>)?;
                menu.append(&item)?;
                plain.push((item, label));
            }
            Entry::StartupMessage => menu.append(&startup_message)?,
            Entry::Capture => menu.append(&capture)?,
            Entry::Separator => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    let now = look(database::is_waiting(app), paused);
    app.manage(TrayItems { capture, startup_message, plain, shown: Mutex::new(now) });

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::from_bytes(picture(now))?)
        .icon_as_template(cfg!(target_os = "macos"))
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
        show_for_a_while(app);
    }
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| follow_settings(&handle));
    Ok(())
}

/// Which showing of the icon "for a while" is the last: only its end hides the icon again.
static SHOWN_FOR: AtomicU64 = AtomicU64::new(0);

/// Show the icon for 40 seconds although "Display icon in system tray" is off, at start and when
/// Ditto-RS is started again (Ditto: HIDE_ICON_TIMER, CMainFrame::OnShowTrayIcon). With the option
/// on it is there anyway.
pub fn show_for_a_while(app: &AppHandle) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let shown = tray.set_visible(true);
        log::info!("tray icon shown for {} s: {shown:?}", SHOWN_AT_START.as_secs());
    } else {
        log::warn!("there is no tray icon to show");
    }
    let this = SHOWN_FOR.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SHOWN_AT_START);
        if SHOWN_FOR.load(Ordering::Relaxed) == this {
            follow_settings(&app);
        }
    });
}

/// "Display icon in system tray" and "Show Startup Message", changed in the window or the options.
fn follow_settings(app: &AppHandle) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_visible(state(app).settings().advanced.show_tray_icon);
    }
    refresh(app);
}

fn tooltip(tr: &Translator, paused: bool) -> String {
    if paused { format!("Ditto-RS {}", tr.t(DISCONNECTED)) } else { "Ditto-RS".into() }
}

fn connect_label(paused: bool) -> &'static str {
    if paused { CONNECT } else { DISCONNECT }
}

/// The icon, its tooltip and the entries that change, as things are now (whether copies are saved,
/// whether the database is open, which language).
pub fn refresh(app: &AppHandle) {
    let tr = i18n::translator(app);
    let paused = state(app).capture_paused.load(Ordering::Relaxed);
    let Some(items) = app.try_state::<TrayItems>() else { return };
    let _ = items.capture.set_text(tr.t(connect_label(paused)));
    let _ = items.startup_message.set_text(tr.t(STARTUP_MESSAGE.1));
    let _ = items.startup_message.set_checked(state(app).settings().shell.show_startup_message);
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let now = look(database::is_waiting(app), paused);
    // Not held while the icon changes: that waits for the main thread, which may be here too.
    if std::mem::replace(&mut *lock(&items.shown), now) != now {
        // Both at once: on macOS one after the other makes the icon flicker.
        let changed = Image::from_bytes(picture(now)).and_then(|icon| tray.set_icon_with_as_template(Some(icon), cfg!(target_os = "macos")));
        if let Err(e) = changed {
            log::warn!("could not change the tray icon: {e}");
        }
    }
    // After the icon: on Windows a new icon can bring its old tooltip back with it.
    let _ = tray.set_tooltip(Some(tooltip(&tr, paused)));
}

/// The language has changed: the menu and the tooltip are worded again.
pub fn retranslate(app: &AppHandle) {
    let tr = i18n::translator(app);
    if let Some(items) = app.try_state::<TrayItems>() {
        for (item, label) in &items.plain {
            let _ = item.set_text(tr.t(label));
        }
    }
    refresh(app);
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
        CAPTURE => {
            let paused = !state(app).capture_paused.load(Ordering::Relaxed);
            set_capture_paused(app, paused);
        }
        "startup_message" => {
            // Ditto: `CMainFrame::OnFirstShowstartupmessage`.
            let st = state(app);
            st.update_settings(|s| s.shell.show_startup_message = !s.shell.show_startup_message);
            let _ = app.emit(EVENT_SETTINGS_CHANGED, st.settings());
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
        "new_clip" => {
            let app = app.clone();
            std::thread::spawn(move || shell::new_clip(&app));
        }
        "help" => {
            std::thread::spawn(|| {
                if let Err(e) = shell::open_help() {
                    log::warn!("could not open the help: {e}");
                }
            });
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

/// Ditto "Connect To Clipboard" / "Disconnect From Clipboard" (`CCP_MainApp::SetConnectCV`), which
/// is remembered for the next start.
pub fn set_capture_paused(app: &AppHandle, paused: bool) {
    let st = state(app);
    st.capture_paused.store(paused, Ordering::Relaxed);
    if st.settings().shell.connected_to_clipboard == paused {
        st.update_settings(|s| s.shell.connected_to_clipboard = !paused);
    }
    refresh(app);
    let _ = app.emit(EVENT_CAPTURE_CHANGED, paused);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels() -> Vec<&'static str> {
        MENU.iter()
            .map(|entry| match entry {
                Entry::Plain((_, label)) => label,
                Entry::StartupMessage => STARTUP_MESSAGE.1,
                Entry::Capture => "Connect To Clipboard",
                Entry::Separator => "-",
            })
            .collect()
    }

    #[test]
    fn the_menu_is_dittos() {
        // `IDR_MENU` of Ditto, and "Import Ditto Database…" before "Import Clip(s)".
        assert_eq!(labels(), [
            "Show Quick Paste", "Options…", "-", "Show Startup Message", "Global Hot Keys", "Delete Clip Data", "-", "Delete All Non Used Clips", "-",
            "Backup Database", "Restore Database", "-", "Import Ditto Database…", "Import Clip(s)", "New Clip", "-", "Help", "-", "Connect To Clipboard",
            "Save Current Clipboard", "-", "Exit",
        ]);
        let ids: Vec<&str> = MENU.iter().filter_map(|entry| if let Entry::Plain((id, _)) = entry { Some(*id) } else { None }).collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "{ids:?}");
        assert!(!ids.contains(&CAPTURE) && !ids.contains(&STARTUP_MESSAGE.0));
    }

    #[test]
    fn the_icon_and_its_words_say_what_is_going_on() {
        assert_eq!(look(false, false), Look::Connected);
        assert_eq!(look(false, true), Look::Disconnected);
        // A database that cannot be opened goes before the clipboard, as Ditto's window for it does.
        assert_eq!(look(true, false), Look::NoDatabase);
        assert_eq!(look(true, true), Look::NoDatabase);
        let english = Translator::new("en");
        assert_eq!(tooltip(&english, false), "Ditto-RS");
        assert_eq!(tooltip(&english, true), "Ditto-RS [Disconnected]");
        assert_eq!((connect_label(false), connect_label(true)), ("Disconnect from Clipboard", "Connect to Clipboard"));
        // Pictures of their own, each one a PNG.
        let all: Vec<&[u8]> = [Look::Connected, Look::Disconnected, Look::NoDatabase].into_iter().flat_map(|look| <[&[u8]; 2]>::from(pictures(look))).collect();
        for (i, one) in all.iter().enumerate() {
            assert!(one.starts_with(b"\x89PNG"), "{i}");
            assert!(all.iter().skip(i + 1).all(|other| other != one), "{i}");
        }
        assert_eq!(picture(Look::Disconnected), if cfg!(target_os = "macos") { pictures(Look::Disconnected).1 } else { pictures(Look::Disconnected).0 });
    }
}
