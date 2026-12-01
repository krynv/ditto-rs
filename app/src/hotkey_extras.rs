//! What the hotkeys do that Ditto has beside the first one that opens its window: the second and
//! the third, "Save Current Clipboard" and "Copy And Save Current Clipboard", those of groups, and
//! those of clips and groups that only work in the window. And its list of all that are global
//! (Ditto: `GlobalClips`).
//!
//! The rules are in `ditto_core::hotkey_extras`, where they are tested. The global ones are
//! registered by `hotkeys.rs` with all others; those for the window are found by the page
//! (`ui/hotkey_extras.js`).

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ditto_core::copy_buffer::{self, BufferAction};
use ditto_core::hotkey_extras::{GroupHotkeys, GroupPress, GroupPresses, HotkeyOf, NextCopy, StoredHotkey};
use ditto_core::i18n::Translator;
use ditto_core::settings::Settings;
use ditto_core::store::Store;
use ditto_core::text::truncate_chars;
use ditto_platform::{focus, input};
use global_hotkey::hotkey::HotKey;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Listener, LogicalSize, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::hotkeys::{self, HotkeyAction};
use crate::state::{EVENT_SETTINGS_CHANGED, emit_groups_changed, state};
use crate::{capture, paste, popup};

/// A global hotkey that is the window's while it is in front was pressed there (its accelerator).
pub const EVENT_PRESSED: &str = "popup-hotkey-pressed";
/// A group's hotkey, once the window is in front: the group that is to be opened.
pub const EVENT_OPEN_GROUP: &str = "popup-open-group";
/// The modifiers of the hotkey that has opened the window are not held any more.
pub const EVENT_KEYS_UP: &str = "popup-keys-up";
/// Something to tell the user.
pub const EVENT_MESSAGE: &str = "hotkey-message";

/// The window that lists the global hotkeys.
pub const WINDOW: &str = "global_hotkeys";
/// Its size at 100 % "Interface size", in logical pixels (width, height).
const SIZE: (f64, f64) = (620.0, 380.0);
const MIN: (f64, f64) = (360.0, 220.0);

/// How long the copy keystroke waits for the hotkey's own modifiers to be released (as paste.rs).
const MODIFIER_WAIT: Duration = Duration::from_millis(1500);
/// For how long after it has sent the copy keystroke no hotkey that sends it is heard, in
/// milliseconds. On some layouts that keystroke can be the hotkey itself, whatever [`sends_itself`]
/// knows of them: it would press itself again and again.
const OWN_KEYSTROKE_MS: u64 = 500;
/// How much of a clip is named when it was saved into a group.
const NAMED_CHARS: usize = 35;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A hotkey of the last registration.
struct Listed {
    label: String,
    accelerator: String,
    action: HotkeyAction,
    registered: bool,
}

/// Managed by Tauri.
struct Extras {
    started: Instant,
    presses: Mutex<GroupPresses>,
    next_copy: Mutex<NextCopy>,
    /// When the copy keystroke was sent last.
    sent: Mutex<Option<u64>>,
    /// The group that the window opens with the next time.
    to_open: Mutex<Option<i64>>,
    listed: Mutex<Vec<Listed>>,
    /// Held while the list's window is opened, so that two that ask for it at the same moment do
    /// not both make one. (Its zoom has a lock of its own: the main thread, which makes the window,
    /// must not wait for this one.)
    opening: Mutex<()>,
    zoom: Mutex<f64>,
}

impl Extras {
    fn now(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Call before the hotkeys are registered for the first time.
pub fn init(app: &AppHandle) {
    app.manage(Extras {
        started: Instant::now(),
        presses: Mutex::default(),
        next_copy: Mutex::default(),
        sent: Mutex::default(),
        to_open: Mutex::default(),
        listed: Mutex::default(),
        opening: Mutex::default(),
        zoom: Mutex::new(1.0),
    });
    // "Interface size" zooms every window, and the language is that of every window.
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| follow_settings(&handle));
}

// ---- what is registered --------------------------------------------------------------------------

/// The four of the settings for `hotkeys::register_all`: accelerator, action and the name a
/// problem is reported under.
pub fn global_hotkeys(settings: &Settings, tr: &Translator) -> [(String, HotkeyAction, String); 4] {
    let [second, third, save, copy_and_save] = settings.hotkeys_more.hotkeys();
    let entry = |(name, accelerator): (&'static str, &String), action| (accelerator.clone(), action, tr.t(name).to_string());
    [
        entry(second, HotkeyAction::ShowPopup),
        entry(third, HotkeyAction::ShowPopup),
        entry(save, HotkeyAction::SaveClipboard),
        entry(copy_and_save, HotkeyAction::CopyAndSaveClipboard),
    ]
}

/// Those of clips and groups that are "available globally".
pub fn of_clips_and_groups(store: &Store, tr: &Translator) -> Vec<(String, HotkeyAction, String)> {
    let (stored, groups) = match store.stored_hotkeys().and_then(|stored| Ok((stored, store.groups()?))) {
        Ok(found) => found,
        Err(e) => {
            log::warn!("could not read the hotkeys of clips and groups: {e}");
            return Vec::new();
        }
    };
    let name_of = |id: i64| groups.iter().find(|g| g.id == id).map_or_else(String::new, |g| g.name.clone());
    let entry = |h: StoredHotkey| {
        let (action, label) = match h.of {
            HotkeyOf::Clip => (HotkeyAction::PasteClip(h.id), tr.t_with("Clip {id}", &[("id", &h.id)])),
            HotkeyOf::Group => (HotkeyAction::OpenGroup(h.id), format!("{}: {}", tr.t("Group"), name_of(h.id))),
            HotkeyOf::MoveToGroup => (HotkeyAction::SaveToGroup(h.id), format!("{}: {}", tr.t("Save/Move To Group"), name_of(h.id))),
        };
        (h.accelerator, action, label)
    };
    stored.into_iter().filter(|h| h.global).map(entry).collect()
}

/// Whether a hotkey sends the copy keystroke.
fn copies(action: HotkeyAction) -> bool {
    matches!(action, HotkeyAction::CopyAndSaveClipboard | HotkeyAction::OpenGroup(_) | HotkeyAction::SaveToGroup(_))
}

/// Whether a hotkey would press itself: it is the copy keystroke, which it sends.
pub fn sends_itself(action: HotkeyAction, hotkey: &HotKey) -> bool {
    copies(action) && hotkeys::parse("CmdOrCtrl+KeyC").is_ok_and(|own| own.id() == hotkey.id())
}

pub fn sends_itself_text(tr: &Translator, name: &str, accelerator: &str) -> String {
    tr.t_with("{name}: {accelerator} cannot be used, because it is the keystroke that this hot key sends", &[("name", &name), ("accelerator", &accelerator)])
}

/// A hotkey that is about to be saved.
fn check(tr: &Translator, name: &str, accelerator: &str, action: HotkeyAction) -> CmdResult<()> {
    if accelerator.trim().is_empty() {
        return Ok(());
    }
    let hotkey = hotkeys::parse(accelerator).map_err(|e| format!("{name}: {e}"))?;
    if sends_itself(action, &hotkey) { Err(sends_itself_text(tr, name, accelerator)) } else { Ok(()) }
}

/// Check the hotkeys of the options before they are saved.
pub fn validate(settings: &Settings) -> CmdResult<()> {
    let tr = Translator::new(&settings.language);
    global_hotkeys(settings, &tr).iter().try_for_each(|(accelerator, action, name)| check(&tr, name, accelerator, *action))
}

/// The hotkeys have been registered: all that were asked for, and the accelerators of those that
/// could be had.
pub fn registered(app: &AppHandle, asked: Vec<(String, String, HotkeyAction)>, kept: &HashSet<String>) {
    let Some(extras) = app.try_state::<Extras>() else { return };
    let mut had = kept.clone();
    // One that is asked for twice is only had once: by the first.
    let list = asked.into_iter().map(|(label, accelerator, action)| Listed { registered: had.remove(&accelerator), label, accelerator, action });
    *lock(&extras.listed) = list.collect();
}

// ---- in the window ------------------------------------------------------------------------------

fn window_in_front(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(popup::POPUP).filter(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false))
}

/// Whether Ditto gives a hotkey back while its window is in front (`m_bUnRegisterOnShowDitto`).
fn given_back(action: HotkeyAction) -> bool {
    match action {
        HotkeyAction::ShowPopup | HotkeyAction::SaveClipboard | HotkeyAction::CopyAndSaveClipboard => false,
        // These put the selected clip in their buffer there (copy_buffers.rs).
        HotkeyAction::CopyBuffer(buffer, BufferAction::Copy) if buffer < copy_buffer::LIST_BUFFERS => false,
        HotkeyAction::CopyBuffer(..) | HotkeyAction::TextOnlyPaste | HotkeyAction::PastePosition(_) | HotkeyAction::PasteClip(_) => true,
        HotkeyAction::OpenGroup(_) | HotkeyAction::SaveToGroup(_) => true,
    }
}

/// A hotkey was pressed in the window, where it is a key like any other: the page says what it
/// means there. (It is not really given back: to register all of them again whenever the window
/// comes or goes would take the activation hotkey away from under the fingers that hold it.)
pub fn is_for_the_window(app: &AppHandle, action: HotkeyAction) -> bool {
    if !given_back(action) {
        return false;
    }
    let (Some(window), Some(extras)) = (window_in_front(app), app.try_state::<Extras>()) else { return false };
    let accelerator = lock(&extras.listed).iter().find(|l| l.registered && l.action == action).map(|l| l.accelerator.clone());
    let Some(accelerator) = accelerator else { return false };
    let _ = window.emit(EVENT_PRESSED, accelerator);
    true
}

/// The hot keys of clips and groups, for the page.
#[tauri::command(rename_all = "snake_case")]
pub fn window_hotkeys(app: AppHandle) -> CmdResult<Vec<StoredHotkey>> {
    state(&app).store().stored_hotkeys().map_err(err)
}

/// Esc, with the modifiers of the hotkey still held.
#[tauri::command(rename_all = "snake_case")]
pub fn hotkeys_let_go(app: AppHandle) {
    popup::let_go(&app);
}

// ---- pressed anywhere -----------------------------------------------------------------------------

/// Another hotkey has been pressed: a group's that waits for a second press waits no longer.
pub fn call_off(app: &AppHandle) {
    if let Some(extras) = app.try_state::<Extras>() {
        lock(&extras.presses).call_off();
    }
}

fn is_own_keystroke(sent: Option<u64>, now: u64) -> bool {
    sent.is_some_and(|at| now.saturating_sub(at) < OWN_KEYSTROKE_MS)
}

/// Called on the main thread.
pub fn on_hotkey(app: &AppHandle, action: HotkeyAction) {
    let Some(extras) = app.try_state::<Extras>() else { return };
    if copies(action) && is_own_keystroke(*lock(&extras.sent), extras.now()) {
        return;
    }
    match action {
        HotkeyAction::SaveClipboard => {
            let app = app.clone();
            std::thread::spawn(move || capture::capture_now(&app, true));
        }
        HotkeyAction::CopyAndSaveClipboard => copy_and_save(app),
        HotkeyAction::OpenGroup(group) => group_pressed(app, group),
        HotkeyAction::SaveToGroup(group) => {
            call_off(app);
            save_selection(app, group);
        }
        _ => {}
    }
}

/// Send the copy keystroke to the program in front (Ditto: `ExternalWindowTracker::SendCopy`).
/// Ditto releases the keys of the hotkey itself; here they are waited for, as for every other
/// keystroke that Ditto-RS sends. `before` is done right before it.
fn send_copy(app: &AppHandle, before: impl FnOnce()) -> bool {
    if !input::wait_for_modifiers_released(MODIFIER_WAIT) {
        log::debug!("modifier keys still held; copying anyway");
    }
    std::thread::sleep(Duration::from_millis(state(app).settings().paste_delay_ms));
    if let Some(extras) = app.try_state::<Extras>() {
        *lock(&extras.sent) = Some(extras.now());
    }
    before();
    // Some programs have keystrokes of their own.
    let result = crate::copy_paste::send(app, BufferAction::Copy, focus::foreground_app_name().as_deref());
    if let Err(e) = &result {
        log::warn!("could not send the copy keystroke: {e}");
    }
    result.is_ok()
}

/// "Copy And Save Current Clipboard" (Ditto: `CMainFrame::OnHotKey`).
fn copy_and_save(app: &AppHandle) {
    if !paste::can_send_keystrokes(app) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if send_copy(&app, || {}) {
            std::thread::sleep(Duration::from_millis(state(&app).settings().hotkeys_more.copy_and_save_delay_ms));
            capture::capture_now(&app, true);
        }
    });
}

/// A group's hotkey: the first press opens it, unless a second one follows (Ditto: `PasteOrShowGroup`).
fn group_pressed(app: &AppHandle, group: i64) {
    let Some(extras) = app.try_state::<Extras>() else { return };
    let double_press = state(app).settings().hotkeys_more.group_double_press_ms;
    let pressed = lock(&extras.presses).press(group, extras.now(), double_press);
    match pressed {
        GroupPress::Save => save_selection(app, group),
        GroupPress::Wait(turn) => {
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(double_press));
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    let Some(extras) = handle.try_state::<Extras>() else { return };
                    let due = lock(&extras.presses).due(turn, extras.now(), double_press);
                    if let Some(group) = due {
                        open_group(&handle, group);
                    }
                });
            });
        }
    }
}

/// Open the window with a group in it. Called on the main thread.
fn open_group(app: &AppHandle, group: i64) {
    let Some(extras) = app.try_state::<Extras>() else { return };
    if !is_there(app, group) {
        return;
    }
    if let Some(window) = window_in_front(app) {
        let _ = window.emit(EVENT_OPEN_GROUP, group);
        return;
    }
    *lock(&extras.to_open) = Some(group);
    popup::show_for_hotkey(app);
    *lock(&extras.to_open) = None;
}

/// The group that the window opens with, when it is a group's hotkey that opens it.
pub fn group_to_open(app: &AppHandle) -> Option<i64> {
    app.try_state::<Extras>().and_then(|extras| lock(&extras.to_open).take())
}

fn is_there(app: &AppHandle, group: i64) -> bool {
    state(app).store().groups().is_ok_and(|groups| groups.iter().any(|g| g.id == group))
}

/// Copy what is selected in the program in front, straight into a group.
fn save_selection(app: &AppHandle, group: i64) {
    if !paste::can_send_keystrokes(app) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(extras) = app.try_state::<Extras>() else { return };
        send_copy(&app, || lock(&extras.next_copy).goes_into(group, extras.now()));
    });
}

// ---- the capture loop (capture.rs) ----------------------------------------------------------------

/// The group that the copy just made goes into: its hotkey has made it (Ditto: `GetActiveGroupId`).
pub fn group_of_copy(app: &AppHandle) -> Option<i64> {
    let extras = app.try_state::<Extras>()?;
    let timeout = state(app).settings().hotkeys_more.save_to_group_timeout_ms;
    let group = lock(&extras.next_copy).take(extras.now(), timeout)?;
    is_there(app, group).then_some(group)
}

/// A copy has been saved, into this group if into one.
pub fn saved(app: &AppHandle, id: i64, group: Option<i64>) {
    let Some(group) = group else { return };
    emit_groups_changed(app);
    let settings = state(app).settings();
    if !settings.hotkeys_more.show_saved_to_group {
        return;
    }
    let text = {
        let st = state(app);
        let store = st.store();
        saved_text(&Translator::new(&settings.language), &store, id, group)
    };
    log::info!("{text}");
    let _ = app.emit_to(popup::POPUP, EVENT_MESSAGE, text);
}

fn saved_text(tr: &Translator, store: &Store, id: i64, group: i64) -> String {
    let clip = store.summary(id).map(|s| one_line(&s.description, NAMED_CHARS)).unwrap_or_default();
    tr.t_with("Saved new clip \"{clip}\" directly to the group \"{group}\"", &[("clip", &clip), ("group", &group_name(store, group))])
}

fn group_name(store: &Store, id: i64) -> String {
    store.groups().ok().and_then(|groups| groups.into_iter().find(|g| g.id == id)).map_or_else(String::new, |g| g.name)
}

fn one_line(text: &str, chars: usize) -> String {
    truncate_chars(&text.split_whitespace().collect::<Vec<_>>().join(" "), chars).to_string()
}

// ---- a group's properties --------------------------------------------------------------------------

/// What "Properties" of a group shows.
#[tauri::command(rename_all = "snake_case")]
pub fn group_properties(app: AppHandle, id: i64) -> CmdResult<GroupHotkeys> {
    state(&app).store().group_hotkeys(id).map_err(err)
}

#[derive(Debug, Deserialize)]
pub struct GroupProperties {
    name: String,
    #[serde(flatten)]
    hotkeys: GroupHotkeys,
}

/// Ditto's "Copy Properties" of a group. Returns what was wrong with the hotkeys, if anything was.
#[tauri::command(rename_all = "snake_case")]
pub fn set_group_properties(app: AppHandle, id: i64, properties: GroupProperties) -> CmdResult<Vec<String>> {
    let tr = crate::i18n::translator(&app);
    let keys = &properties.hotkeys;
    let open = if keys.hotkey_global { HotkeyAction::OpenGroup(id) } else { HotkeyAction::PasteClip(id) };
    let save = if keys.move_global { HotkeyAction::SaveToGroup(id) } else { HotkeyAction::PasteClip(id) };
    check(&tr, tr.t("Hot Key"), keys.hotkey.as_deref().unwrap_or_default(), open)?;
    check(&tr, tr.t("Save/Move To Group"), keys.move_hotkey.as_deref().unwrap_or_default(), save)?;
    {
        let st = state(&app);
        let mut store = st.store();
        store.rename_group(id, &properties.name).map_err(err)?;
        store.set_group_hotkeys(id, keys).map_err(err)?;
    }
    let problems = hotkeys::register_all(&app);
    emit_groups_changed(&app);
    Ok(problems)
}

// ---- the list of them ------------------------------------------------------------------------------

/// A row of the list.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct GlobalHotkey {
    description: String,
    accelerator: String,
    registered: bool,
}

/// What a hotkey is called there. As in Ditto a group's is marked like a clip's, unless it is the
/// one that saves into the group.
fn described(store: &Store, tr: &Translator, label: &str, action: HotkeyAction) -> String {
    let clip = tr.t("(Clip)");
    match action {
        HotkeyAction::PasteClip(id) => format!("{clip} {}", store.summary(id).map_or_else(|_| id.to_string(), |s| one_line(&s.description, 200))),
        HotkeyAction::OpenGroup(id) => format!("{clip} {}", group_name(store, id)),
        HotkeyAction::SaveToGroup(id) => format!("({}) {}", tr.t("Move to Group"), group_name(store, id)),
        _ => label.to_string(),
    }
}

fn rows(store: &Store, tr: &Translator, listed: &[Listed]) -> Vec<GlobalHotkey> {
    let row = |l: &Listed| GlobalHotkey { description: described(store, tr, &l.label, l.action), accelerator: l.accelerator.clone(), registered: l.registered };
    listed.iter().map(row).collect()
}

/// Every global hotkey that is set (Ditto: `GlobalClips::LoadItems`).
#[tauri::command(rename_all = "snake_case")]
pub fn global_hotkeys_list(app: AppHandle) -> Vec<GlobalHotkey> {
    let Some(extras) = app.try_state::<Extras>() else { return Vec::new() };
    let tr = crate::i18n::translator(&app);
    let st = state(&app);
    rows(&st.store(), &tr, &lock(&extras.listed))
}

/// Ditto "Global Hot Keys". Async, so that it runs off the main thread: creating a window from the
/// main thread can deadlock on Windows.
#[tauri::command(rename_all = "snake_case")]
pub async fn global_hotkeys_show(app: AppHandle) -> CmdResult<()> {
    open_list(&app)
}

/// The same from the tray.
pub fn show_list(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = open_list(&app) {
            log::error!("{e}");
        }
    });
}

fn open_list(app: &AppHandle) -> CmdResult<()> {
    let extras = app.state::<Extras>();
    let _opening = lock(&extras.opening);
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let tr = crate::i18n::translator(app);
    let zoom = popup::zoom_factor(&state(app).settings());
    // Larger at a larger interface size, but never larger than the screen (less its title bar).
    let screen = app.primary_monitor().ok().flatten().as_ref().map(popup::screen_of).map(|(w, h)| (w, h - 40.0));
    let ((width, height), (min_width, min_height)) = popup::scaled_size(SIZE, MIN, zoom, screen);
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("global_hotkeys.html".into()))
        .title(tr.t("Global Hot Keys"))
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .center()
        .focused(true)
        .build()
        .map_err(err)?;
    popup::apply_zoom(&window, zoom);
    *lock(&extras.zoom) = zoom;
    let _ = window.set_focus();
    Ok(())
}

/// The options were saved, or "Interface size" was changed.
fn follow_settings(app: &AppHandle) {
    let (Some(window), Some(extras)) = (app.get_webview_window(WINDOW), app.try_state::<Extras>()) else { return };
    let _ = window.set_title(crate::i18n::translator(app).t("Global Hot Keys"));
    let zoom = popup::zoom_factor(&state(app).settings());
    let old = std::mem::replace(&mut *lock(&extras.zoom), zoom);
    if (old - zoom).abs() < 0.001 {
        return;
    }
    popup::apply_zoom(&window, zoom);
    // Like the options window it remembers no size: the one it has is scaled.
    if let Some((w, h)) = popup::logical_inner_size(&window) {
        let screen = window.current_monitor().ok().flatten().as_ref().map(popup::screen_of);
        let (size, min) = popup::scaled_size((w / old, h / old), MIN, zoom, screen);
        let _ = window.set_min_size(Some(LogicalSize::new(min.0, min.1)));
        let _ = window.set_size(LogicalSize::new(size.0, size.1));
    }
}

/// "Close", or Esc.
#[tauri::command(rename_all = "snake_case")]
pub fn global_hotkeys_close(app: AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.close();
    }
}

#[cfg(test)]
mod tests {
    use ditto_core::hotkey_extras::HotkeyExtras;
    use ditto_core::model::ClipContent;
    use ditto_core::store::AddOptions;

    use super::*;

    /// The modifier of the system's own copy, and one that is not.
    const OWN: &str = if cfg!(target_os = "macos") { "Super" } else { "Ctrl" };
    const OTHER: &str = if cfg!(target_os = "macos") { "Ctrl" } else { "Super" };

    fn with(more: HotkeyExtras) -> Settings {
        Settings { hotkeys_more: more, ..Settings::default() }
    }

    #[test]
    fn the_four_of_the_options_have_dittos_names() {
        let settings = with(HotkeyExtras { activate_2: "F9".into(), copy_and_save_clipboard: "F11".into(), ..Default::default() });
        assert_eq!(global_hotkeys(&settings, &Translator::new("en")), [
            ("F9".to_string(), HotkeyAction::ShowPopup, "Open Ditto-RS".to_string()),
            (String::new(), HotkeyAction::ShowPopup, "Open Ditto-RS".to_string()),
            (String::new(), HotkeyAction::SaveClipboard, "Save Current Clipboard".to_string()),
            ("F11".to_string(), HotkeyAction::CopyAndSaveClipboard, "Copy And Save Current Clipboard".to_string()),
        ]);
        assert_eq!(validate(&settings), Ok(()));
        assert_eq!(validate(&Settings::default()), Ok(()));
    }

    #[test]
    fn a_hotkey_that_cannot_be_read_is_refused_with_its_name() {
        let bad = || "Ctrl+NoSuchKey".to_string();
        for (more, name) in [
            (HotkeyExtras { activate_2: bad(), ..Default::default() }, "Open Ditto-RS"),
            (HotkeyExtras { activate_3: bad(), ..Default::default() }, "Open Ditto-RS"),
            (HotkeyExtras { save_clipboard: bad(), ..Default::default() }, "Save Current Clipboard"),
            (HotkeyExtras { copy_and_save_clipboard: bad(), ..Default::default() }, "Copy And Save Current Clipboard"),
        ] {
            let error = validate(&with(more)).unwrap_err();
            assert!(error.starts_with(&format!("{name}: ")), "{error}");
        }
        assert_eq!(validate(&with(HotkeyExtras { activate_2: "   ".into(), ..Default::default() })), Ok(()));
    }

    #[test]
    fn one_that_sends_the_copy_keystroke_cannot_be_it() {
        // Otherwise it would press itself again and again.
        let copy = hotkeys::parse(&format!("{OWN}+KeyC")).unwrap();
        for action in [HotkeyAction::CopyAndSaveClipboard, HotkeyAction::OpenGroup(1), HotkeyAction::SaveToGroup(1)] {
            assert!(sends_itself(action, &copy), "{action:?}");
            for other in [format!("{OTHER}+KeyC"), format!("{OWN}+Shift+KeyC"), format!("{OWN}+KeyV"), "F9".to_string()] {
                assert!(!sends_itself(action, &hotkeys::parse(&other).unwrap()), "{other}");
            }
        }
        for action in [HotkeyAction::ShowPopup, HotkeyAction::SaveClipboard, HotkeyAction::PasteClip(1), HotkeyAction::PastePosition(0)] {
            assert!(!sends_itself(action, &copy), "{action:?}");
        }
        for same in [format!("{OWN}+KeyC"), "CmdOrCtrl+KeyC".to_string()] {
            let error = validate(&with(HotkeyExtras { copy_and_save_clipboard: same.clone(), ..Default::default() })).unwrap_err();
            assert!(error.starts_with(&format!("Copy And Save Current Clipboard: {same} cannot be used")), "{error}");
            assert_eq!(validate(&with(HotkeyExtras { save_clipboard: same, ..Default::default() })), Ok(()));
        }
    }

    #[test]
    fn its_own_keystroke_is_not_taken_for_a_hotkey() {
        assert!(!is_own_keystroke(None, 10_000));
        for (after, own) in [(0, true), (OWN_KEYSTROKE_MS - 1, true), (OWN_KEYSTROKE_MS, false), (60_000, false)] {
            assert_eq!(is_own_keystroke(Some(10_000), 10_000 + after), own, "{after}");
        }
        for action in [HotkeyAction::CopyAndSaveClipboard, HotkeyAction::OpenGroup(1), HotkeyAction::SaveToGroup(1)] {
            assert!(copies(action), "{action:?}");
        }
        for action in [HotkeyAction::ShowPopup, HotkeyAction::SaveClipboard, HotkeyAction::PasteClip(1), HotkeyAction::TextOnlyPaste] {
            assert!(!copies(action), "{action:?}");
        }
    }

    #[test]
    fn in_the_window_dittos_hotkeys_are_given_back_but_for_three_kinds() {
        for action in [HotkeyAction::ShowPopup, HotkeyAction::SaveClipboard, HotkeyAction::CopyAndSaveClipboard] {
            assert!(!given_back(action), "{action:?}");
        }
        for action in [HotkeyAction::TextOnlyPaste, HotkeyAction::PastePosition(9), HotkeyAction::PasteClip(1), HotkeyAction::OpenGroup(1), HotkeyAction::SaveToGroup(1)] {
            assert!(given_back(action), "{action:?}");
        }
        // The Copy hot key of the first three buffers has something to do there.
        for buffer in 0..copy_buffer::BUFFER_COUNT {
            assert_eq!(given_back(HotkeyAction::CopyBuffer(buffer, BufferAction::Copy)), buffer >= 3);
            assert!(given_back(HotkeyAction::CopyBuffer(buffer, BufferAction::Paste)) && given_back(HotkeyAction::CopyBuffer(buffer, BufferAction::Cut)));
        }
    }

    fn history() -> (Store, i64, i64) {
        let mut store = Store::open_in_memory().unwrap();
        let clip = store.add_clip(&ClipContent::from_text("  Best regards,\n\tAlex"), &AddOptions::default()).unwrap().id();
        let group = store.create_group("Work", None).unwrap();
        (store, clip, group)
    }

    #[test]
    fn only_what_is_available_globally_is_registered() {
        let tr = Translator::new("en");
        let (mut store, clip, group) = history();
        assert_eq!(of_clips_and_groups(&store, &tr), vec![]);
        store.set_clip_hotkey(clip, Some("F8"), false).unwrap();
        let mut keys = GroupHotkeys { hotkey: Some("F9".into()), move_hotkey: Some("F11".into()), ..Default::default() };
        store.set_group_hotkeys(group, &keys).unwrap();
        assert_eq!(of_clips_and_groups(&store, &tr), vec![], "those are for the window");
        store.set_clip_hotkey(clip, Some("F8"), true).unwrap();
        (keys.hotkey_global, keys.move_global) = (true, true);
        store.set_group_hotkeys(group, &keys).unwrap();
        assert_eq!(of_clips_and_groups(&store, &tr), vec![
            ("F8".to_string(), HotkeyAction::PasteClip(clip), format!("Clip {clip}")),
            ("F9".to_string(), HotkeyAction::OpenGroup(group), "Group: Work".to_string()),
            ("F11".to_string(), HotkeyAction::SaveToGroup(group), "Save/Move To Group: Work".to_string()),
        ]);
    }

    #[test]
    fn the_list_says_what_each_is_for_and_whether_it_could_be_had() {
        let tr = Translator::new("en");
        let (store, clip, group) = history();
        let entry = |label: &str, accelerator: &str, action, registered| Listed { label: label.into(), accelerator: accelerator.into(), action, registered };
        let listed = [
            entry("Open Ditto-RS", "Ctrl+Backquote", HotkeyAction::ShowPopup, true),
            entry("Position 1", "Ctrl+Alt+Digit1", HotkeyAction::PastePosition(0), false),
            entry("Clip 1", "F8", HotkeyAction::PasteClip(clip), true),
            entry("Group: Work", "F9", HotkeyAction::OpenGroup(group), true),
            entry("Save/Move To Group: Work", "F11", HotkeyAction::SaveToGroup(group), false),
            entry("Clip 99", "F12", HotkeyAction::PasteClip(99), true),
        ];
        let shown: Vec<(String, String, bool)> = rows(&store, &tr, &listed).into_iter().map(|r| (r.description, r.accelerator, r.registered)).collect();
        let row = |description: &str, accelerator: &str, registered| (description.to_string(), accelerator.to_string(), registered);
        assert_eq!(shown, vec![
            row("Open Ditto-RS", "Ctrl+Backquote", true),
            row("Position 1", "Ctrl+Alt+Digit1", false),
            row("(Clip) Best regards, Alex", "F8", true),
            row("(Clip) Work", "F9", true),
            row("(Move to Group) Work", "F11", false),
            // Deleted since.
            row("(Clip) 99", "F12", true),
        ]);
    }

    #[test]
    fn it_is_said_what_was_saved_into_which_group() {
        let tr = Translator::new("en");
        let (mut store, clip, group) = history();
        assert_eq!(saved_text(&tr, &store, clip, group), "Saved new clip \"Best regards, Alex\" directly to the group \"Work\"");
        let long = store.add_clip(&ClipContent::from_text("ä".repeat(50)), &AddOptions::default()).unwrap().id();
        assert_eq!(saved_text(&tr, &store, long, group), format!("Saved new clip \"{}\" directly to the group \"Work\"", "ä".repeat(35)));
    }

    #[test]
    fn the_properties_of_a_group_are_read_as_the_page_sends_them() {
        let sent = r#"{"name": "Work", "hotkey": "F9", "hotkey_global": true, "move_hotkey": null, "move_global": false}"#;
        let read: GroupProperties = serde_json::from_str(sent).unwrap();
        assert_eq!((read.name.as_str(), read.hotkeys), ("Work", GroupHotkeys { hotkey: Some("F9".into()), hotkey_global: true, ..Default::default() }));
        let least: GroupProperties = serde_json::from_str(r#"{"name": "Work"}"#).unwrap();
        assert_eq!(least.hotkeys, GroupHotkeys::default());
    }
}
