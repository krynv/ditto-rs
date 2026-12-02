//! What Ditto does around its windows: its switches on the command line (`DittoCommandLineInfo`, and
//! what `CCP_MainApp::InitInstance` hands to the instance that runs), "Connect To Clipboard" as it was
//! when it last ran (`CCP_MainApp::StartCopyThread`), the tray's "New Clip" and "Help"
//! (`CMainFrame::OnFirstNewclip`, `OnFirstHelp`) and the message at start-up (`CMainFrame::OnCreate`,
//! and `CNoDbFrameWnd` while the database cannot be opened).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ditto_core::i18n::mark;
use ditto_core::shell::{Connection, connected_at_start};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Listener, Manager};

use crate::cli::Switch;
use crate::database::{self, EVENT_DATABASE_CHANGED};
use crate::hotkeys::HotkeyAction;
use crate::paste::{self, PasteRequest};
use crate::popup::{self, POPUP};
use crate::state::state;
use crate::{balloon, tray};

/// Ditto's "Help" opens its wiki. What says how Ditto-RS is used is its README.
const HELP_URL: &str = "https://github.com/krynv/ditto-rs#readme";
/// Tells the quick-paste window to open clips, or a new one, in its editor ([`ToEdit`]).
const EVENT_EDIT: &str = "edit-clips";
/// Ditto: `GetString("StartupMsg")`.
const STARTUP_MESSAGE: &str = if cfg!(target_os = "macos") {
    // A Mac has no task tray: its icon is in the menu bar.
    mark("Ditto-RS is running minimised, Ditto-RS can be opened by hot keys or by clicking its icon in the menu bar")
} else {
    mark("Ditto-RS is running minimised, Ditto-RS can be opened by hot keys or by clicking the task tray icon")
};
/// Ditto: `GetString("StartupNoDbMsg")`, with the path after it.
const NO_DATABASE: &str = mark("Ditto-RS was unable to open its database, waiting until it can be opened. Update the path in Options if needed. Path:");
/// How long a database that cannot be opened is waited for before that is said (Ditto: `TIMER_ERROR_MSG`).
const NO_DATABASE_AFTER: Duration = Duration::from_secs(180);

/// Managed by Tauri.
struct Shell {
    /// The message at start-up waits for the database: Ditto shows it as its main window is made, which
    /// is once the database is open.
    held: AtomicBool,
}

/// Those of Ditto's switches that only tell the instance that runs what to do. Without one there is
/// nothing to do (`InitInstance` returns): only Connect and Disconnect start the program.
pub fn needs_a_running_instance(switch: Switch) -> bool {
    !matches!(switch, Switch::Connect | Switch::Disconnect)
}

/// Before the tray icon is made: connected to the clipboard or not.
pub fn start(app: &AppHandle, switch: Option<Switch>) {
    let st = state(app);
    let remembered = st.settings().shell.connected_to_clipboard;
    let asked = match switch {
        Some(Switch::Connect) => Some(Connection::Connect),
        Some(Switch::Disconnect) => Some(Connection::Disconnect),
        _ => None,
    };
    let connected = connected_at_start(remembered, asked);
    st.capture_paused.store(!connected, Ordering::Relaxed);
    if connected != remembered {
        // Ditto's `SetConnectCV` remembers what it is set to, at start too.
        st.update_settings(|s| s.shell.connected_to_clipboard = connected);
    }
    if !connected {
        log::info!("not connected to the clipboard (command line: {asked:?}, last time: {remembered})");
    }
}

/// Once everything is there: the message at start-up and what is to be done when the database opens.
pub fn init(app: &AppHandle) {
    // Held before the database is looked at, so that it is shown once, whenever that opens.
    app.manage(Shell { held: AtomicBool::new(true) });
    let handle = app.clone();
    app.listen(EVENT_DATABASE_CHANGED, move |_| {
        tray::refresh(&handle);
        startup_message(&handle);
    });
    if database::is_waiting(app) {
        say_there_is_no_database(app);
    } else {
        startup_message(app);
    }
}

/// "Ditto-RS is running minimised…", once, while "Show Startup Message" is on.
fn startup_message(app: &AppHandle) {
    if app.state::<Shell>().held.swap(false, Ordering::SeqCst) && state(app).settings().shell.show_startup_message {
        balloon::show(app, STARTUP_MESSAGE, None, true);
    }
}

/// Said once, if the database still cannot be opened after a while.
fn say_there_is_no_database(app: &AppHandle) {
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("no-database".into()).spawn(move || {
        std::thread::sleep(NO_DATABASE_AFTER);
        if database::is_waiting(&app) {
            let path = database::path(&app).display().to_string();
            balloon::show(&app, NO_DATABASE, Some(path), false);
        }
    });
    if let Err(e) = spawned {
        log::warn!("cannot wait to say that the database is not open: {e}");
    }
}

/// One of Ditto's switches that a second launch has passed on. Called on the main thread.
pub fn forwarded(app: &AppHandle, switch: Switch) {
    log::info!("command line: {switch:?}");
    match switch {
        // `CMainFrame::OnSetConnected`.
        Switch::Connect => tray::set_capture_paused(app, false),
        Switch::Disconnect => tray::set_capture_paused(app, true),
        // `OnOpenCloseWindow`.
        Switch::Open => popup::open_as_by_hotkey(app),
        Switch::Close => popup::hide(app),
        Switch::Exit => app.exit(0),
        // `OnPlainTextPaste`: what the Text Only Paste hot key does.
        Switch::PlainTextPaste => {
            let app = app.clone();
            std::thread::spawn(move || paste::paste_clipboard_as_plain_text(&app));
        }
        Switch::Paste(id) => paste_or_show_group(app, id),
        Switch::Edit(id) => {
            let app = app.clone();
            std::thread::spawn(move || edit(&app, id));
        }
    }
}

/// Ditto's `PasteOrShowGroup`, as `OnPasteClip` calls it: a clip is pasted into the program in front and
/// goes to the top of the list. A group is opened in the window, but is given what is selected when it is
/// asked for twice in a row, as its hot key does.
fn paste_or_show_group(app: &AppHandle, id: i64) {
    let is_group = state(app).store().groups().is_ok_and(|groups| groups.iter().any(|group| group.id == id));
    if is_group {
        crate::hotkey_extras::on_hotkey(app, HotkeyAction::OpenGroup(id));
        return;
    }
    crate::hotkey_extras::call_off(app);
    let request = PasteRequest { ids: vec![id], send_paste: Some(true), move_to_top: Some(true), ..Default::default() };
    if let Err(e) = paste::paste(app, request) {
        log::warn!("paste:{id}: {e}");
    }
}

/// What the editor of the quick-paste window is to open.
#[derive(Debug, Clone, Serialize)]
struct ToEdit {
    clips: Vec<Named>,
    /// A new clip.
    new_clip: bool,
}

#[derive(Debug, Clone, Serialize)]
struct Named {
    id: i64,
    name: String,
}

/// Ditto's `OnEditClip`, which is "Edit Clip" of that clip: in the program the options name for clips of
/// its kind or else in the editor. Only its text while Shift is held.
fn edit(app: &AppHandle, id: i64) {
    let editing = crate::external_edit::edit_clips(app.clone(), vec![id]);
    for problem in &editing.problems {
        log::warn!("edit:{id}: {problem}");
    }
    let clips: Vec<Named> = {
        let st = state(app);
        let store = st.store();
        editing.own.iter().filter_map(|&id| store.summary(id).ok().map(|clip| Named { id, name: clip.description })).collect()
    };
    if !clips.is_empty() {
        to_the_editor(app, ToEdit { clips, new_clip: false });
    }
}

/// The tray's "New Clip": in the program the options name for text or else in the editor.
pub fn new_clip(app: &AppHandle) {
    match crate::external_edit::edit_new_clip(app.clone()) {
        Ok(true) => {}
        Ok(false) => to_the_editor(app, ToEdit { clips: Vec::new(), new_clip: true }),
        Err(e) => log::warn!("New Clip: {e}"),
    }
}

/// The editor is in the quick-paste window, which opens for it.
fn to_the_editor(app: &AppHandle, what: ToEdit) {
    let handle = app.clone();
    let opened = app.run_on_main_thread(move || {
        popup::show(&handle);
        let _ = handle.emit_to(POPUP, EVENT_EDIT, what);
    });
    if let Err(e) = opened {
        log::warn!("cannot open the editor: {e}");
    }
}

/// "Help" in the tray and in the window's menu (Ditto: `OnFirstHelp`, `OnMenuHelp`), in the browser.
#[tauri::command(async, rename_all = "snake_case")]
pub fn open_help() -> Result<(), String> {
    ditto_platform::programs::open_link(HELP_URL).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_connect_and_disconnect_start_the_program() {
        for switch in [Switch::Open, Switch::Close, Switch::Exit, Switch::PlainTextPaste, Switch::Paste(1), Switch::Edit(1)] {
            assert!(needs_a_running_instance(switch), "{switch:?}");
        }
        assert!(!needs_a_running_instance(Switch::Connect) && !needs_a_running_instance(Switch::Disconnect));
    }
}
