//! Global hotkeys (Ditto: `CHotKeys`): open the window, text-only paste, paste positions
//! 1–10 ("Global Hot Keys for Last Ten Items Copied") and per-clip hotkeys. What the others do is
//! in their own files (`hotkey_extras.rs`, `copy_buffers.rs`); all of them are registered here.
//!
//! Uses the `global-hotkey` crate directly (0.10 recognises ISO keys such as
//! `IntlBackslash`, which tauri-plugin-global-shortcut's pinned 0.8 rejects). macOS requires
//! the manager to be created and used on the main thread, so every call is routed through
//! `AppHandle::run_on_main_thread` (which runs inline when already on the main thread).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use ditto_core::i18n::mark;
use ditto_core::store::ListScope;
use global_hotkey::hotkey::HotKey;
#[cfg(any(windows, test))]
use global_hotkey::hotkey::Code;
#[cfg(windows)]
use global_hotkey::hotkey::Modifiers;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tauri::{AppHandle, Emitter, Manager};

use crate::paste::{self, PasteRequest};
use crate::popup;
use crate::state::{EVENT_HOTKEYS_CHANGED, state};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    ShowPopup,
    TextOnlyPaste,
    /// 0-based position in the main list, or in the group that the window has open (last_ten.rs).
    PastePosition(usize),
    PasteClip(i64),
    /// The Copy, Paste or Cut hot key of a copy buffer (0-based).
    CopyBuffer(usize, ditto_core::copy_buffer::BufferAction),
    /// Save what is on the clipboard, or what is copied first.
    SaveClipboard,
    CopyAndSaveClipboard,
    /// A group's: open it, or save the selection straight into it.
    OpenGroup(i64),
    SaveToGroup(i64),
}

/// How often a hotkey that another program has is asked for again.
const RETRY: Duration = Duration::from_secs(2);

struct HotkeyManager {
    manager: GlobalHotKeyManager,
    registered: Mutex<Vec<HotKey>>,
    /// Those that another program has.
    taken: Mutex<Vec<Taken>>,
    /// Somebody is waiting for them to be free.
    waiting: AtomicBool,
    /// Those that the library has no name for (see [`Place`]).
    #[cfg(windows)]
    raw: Mutex<Option<ditto_platform::keyboard_layout::RawHotkeys>>,
}

#[derive(Clone, Copy)]
enum Taken {
    Named(HotKey),
    #[cfg(windows)]
    Raw(ditto_platform::keyboard_layout::RawHotkey),
}

impl HotkeyManager {
    /// Give all hotkeys back.
    fn release(&self) {
        let mut registered = self.registered.lock().unwrap_or_else(|p| p.into_inner());
        if !registered.is_empty() {
            if let Err(e) = self.manager.unregister_all(&registered) {
                log::warn!("could not unregister hotkeys: {e}");
            }
            registered.clear();
        }
        #[cfg(windows)]
        {
            *self.raw.lock().unwrap_or_else(|p| p.into_inner()) = None;
        }
    }

    /// Whether one of those that another program had can be had now.
    fn one_is_free(&self) -> bool {
        let taken = self.taken.lock().unwrap_or_else(|p| p.into_inner()).clone();
        taken.into_iter().any(|t| match t {
            Taken::Named(hotkey) => self.manager.register(hotkey).is_ok_and(|()| self.manager.unregister(hotkey).is_ok()),
            #[cfg(windows)]
            Taken::Raw(hotkey) => ditto_platform::keyboard_layout::RawHotkeys::register(vec![hotkey], |_| {}).1.is_empty(),
        })
    }
}

// SAFETY: the manager is created in `setup` and only used inside `on_main_thread`, i.e. on
// the main thread, which is what the platform implementations require.
unsafe impl Send for HotkeyManager {}
unsafe impl Sync for HotkeyManager {}

/// The paste positions as Ditto names them.
const POSITIONS: [&str; 10] = [
    mark("Position 1"), mark("Position 2"), mark("Position 3"), mark("Position 4"), mark("Position 5"),
    mark("Position 6"), mark("Position 7"), mark("Position 8"), mark("Position 9"), mark("Position 10"),
];

/// Parse an accelerator such as `Ctrl+Shift+KeyV`, `Super+Backquote` or `Ctrl+IntlBackslash`.
pub fn parse(accelerator: &str) -> Result<HotKey, String> {
    accelerator.trim().parse::<HotKey>().map_err(|e| format!("“{accelerator}”: {e}"))
}

/// Which virtual key of Windows the library takes for a key, and where that key is on a keyboard
/// (its scan code): the keys that are in other places on other layouts.
#[cfg(any(windows, test))]
fn layout_keys() -> Vec<(Code, u16, u16)> {
    use Code::*;
    let mut keys = vec![
        (Backquote, 0xC0, 0x29), (Minus, 0xBD, 0x0C), (Equal, 0xBB, 0x0D), (BracketLeft, 0xDB, 0x1A), (BracketRight, 0xDD, 0x1B), (Backslash, 0xDC, 0x2B),
        (Semicolon, 0xBA, 0x27), (Quote, 0xDE, 0x28), (Comma, 0xBC, 0x33), (Period, 0xBE, 0x34), (Slash, 0xBF, 0x35), (IntlBackslash, 0xE2, 0x56),
    ];
    let letters = [KeyQ, KeyW, KeyE, KeyR, KeyT, KeyY, KeyU, KeyI, KeyO, KeyP, KeyA, KeyS, KeyD, KeyF, KeyG, KeyH, KeyJ, KeyK, KeyL, KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN, KeyM];
    for (i, (code, name)) in letters.into_iter().zip("QWERTYUIOPASDFGHJKLZXCVBNM".bytes()).enumerate() {
        keys.push((code, u16::from(name), match i { 0..=9 => 0x10 + i as u16, 10..=18 => 0x1E + (i as u16 - 10), _ => 0x2C + (i as u16 - 19) }));
    }
    for (i, code) in [Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0].into_iter().enumerate() {
        keys.push((code, 0x30 + (i as u16 + 1) % 10, 0x02 + i as u16));
    }
    keys
}

/// How a key is asked for on this keyboard, so that it is the one at that place.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
enum Place {
    /// By this name of the library's, its own or another one.
    Named(Code),
    /// By its virtual key: the library has no name for it.
    Raw(u16),
}

#[cfg(any(windows, test))]
fn place_of(code: Code, virtual_key_at: impl Fn(u16) -> u16) -> Place {
    let keys = layout_keys();
    let Some((_, own, scan)) = keys.iter().find(|(c, ..)| *c == code) else { return Place::Named(code) };
    match virtual_key_at(*scan) {
        0 => Place::Named(code),
        there if there == *own => Place::Named(code),
        there => keys.iter().find(|(_, key, _)| *key == there).map_or(Place::Raw(there), |(c, ..)| Place::Named(*c)),
    }
}

/// Create the OS hotkey manager and route its events. Call from `setup` (main thread).
pub fn init(app: &AppHandle) -> anyhow::Result<()> {
    let manager = GlobalHotKeyManager::new()?;
    app.manage(Arc::new(HotkeyManager {
        manager,
        registered: Mutex::new(Vec::new()),
        taken: Mutex::new(Vec::new()),
        waiting: AtomicBool::new(false),
        #[cfg(windows)]
        raw: Mutex::new(None),
    }));
    let handle = app.clone();
    #[cfg(windows)]
    follow_layout(app);
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state() != HotKeyState::Pressed {
            return;
        }
        let app = handle.clone();
        let _ = handle.run_on_main_thread(move || on_hotkey(&app, event.id()));
    }));
    Ok(())
}

/// While a hotkey is being recorded the others are off: a key that is one would open the window
/// instead of getting to the field.
pub fn suspend(app: &AppHandle, on: bool) {
    let st = state(app);
    if st.hotkeys_suspended.swap(on, Ordering::SeqCst) == on {
        return;
    }
    if on {
        on_main_thread(app, HotkeyManager::release);
        st.lock_hotkeys().clear();
    } else {
        register_all(app);
    }
}

/// Register the hotkeys again as soon as one that another program had is free.
fn wait_for_taken(app: &AppHandle) {
    let Some(manager) = app.try_state::<Arc<HotkeyManager>>().map(|m| m.inner().clone()) else { return };
    let none = |m: &HotkeyManager| m.taken.lock().unwrap_or_else(|p| p.into_inner()).is_empty();
    if none(&manager) || manager.waiting.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        while !none(&manager) {
            std::thread::sleep(RETRY);
            if state(&app).hotkeys_suspended.load(Ordering::SeqCst) {
                continue;
            }
            match on_main_thread(&app, HotkeyManager::one_is_free) {
                Some(true) => _ = register_all(&app),
                Some(false) => {}
                None => return,
            }
        }
        manager.waiting.store(false, Ordering::SeqCst);
        // One may have been taken just now.
        wait_for_taken(&app);
    });
}

/// The virtual keys at the places that [`layout_keys`] knows.
#[cfg(windows)]
fn layout_now() -> Vec<u16> {
    layout_keys().iter().map(|(_, _, scan)| ditto_platform::keyboard_layout::virtual_key_at(*scan)).collect()
}

/// Register the hotkeys again when another layout is switched to, or a window with another one
/// comes to the front: the same keys are other virtual keys then.
#[cfg(windows)]
fn follow_layout(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut known = layout_now();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let now = layout_now();
            if now != known && now.iter().any(|key| *key != 0) {
                known = now;
                register_all(&app);
            }
        }
    });
}

/// Run `f` with the manager on the main thread and wait for its result.
fn on_main_thread<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(&HotkeyManager) -> T + Send + 'static) -> Option<T> {
    let manager = app.try_state::<Arc<HotkeyManager>>()?.inner().clone();
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f(&manager));
    })
    .ok()?;
    rx.recv().ok()
}

/// (Re-)register every hotkey from the settings and the clips. Returns problems found
/// (invalid accelerators, combinations taken by another app, duplicates).
pub fn register_all(app: &AppHandle) -> Vec<String> {
    let st = state(app);
    if st.hotkeys_suspended.load(Ordering::SeqCst) {
        // It happens when they are turned on again.
        return st.lock_hotkey_problems().clone();
    }
    let settings = st.settings();
    // The names the problems are reported under, in the user's language.
    let tr = crate::i18n::translator(app);

    // In the order in which Ditto makes them, which is that of its list of them.
    let mut wanted: Vec<(String, HotkeyAction, String)> = Vec::new();
    let [second, third, save, copy_and_save] = crate::hotkey_extras::global_hotkeys(&settings, &tr);
    wanted.push((settings.hotkey_activate.clone(), HotkeyAction::ShowPopup, tr.t("Open Ditto-RS").into()));
    wanted.extend([second, third]);
    for (i, hk) in settings.position_hotkeys.iter().enumerate() {
        // Ditto's own ten labels, so that its translations of them apply.
        let label = POSITIONS.get(i).map_or_else(|| format!("Position {}", i + 1), |english| tr.t(english).to_string());
        wanted.push((hk.clone(), HotkeyAction::PastePosition(i), label));
    }
    wanted.extend(crate::copy_buffers::global_hotkeys(&settings));
    wanted.push((settings.hotkey_text_only_paste.clone(), HotkeyAction::TextOnlyPaste, tr.t("Text Only Paste").into()));
    wanted.extend([save, copy_and_save]);
    wanted.extend(crate::hotkey_extras::of_clips_and_groups(&st.store(), &tr));

    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    let mut parsed = Vec::new();
    let mut listed = Vec::new();
    for (accelerator, action, label) in wanted {
        if accelerator.trim().is_empty() {
            continue;
        }
        listed.push((label.clone(), accelerator.clone(), action));
        match parse(&accelerator) {
            Ok(hotkey) if crate::hotkey_extras::sends_itself(action, &hotkey) => problems.push(crate::hotkey_extras::sends_itself_text(&tr, &label, &accelerator)),
            Ok(hotkey) if !seen.insert(hotkey.id()) => {
                problems.push(tr.t_with("{label}: {accelerator} is already used by another Ditto-RS hotkey", &[("label", &label), ("accelerator", &accelerator)]));
            }
            Ok(hotkey) => parsed.push((hotkey, action, label, accelerator)),
            Err(e) => problems.push(format!("{label}: {e}")),
        }
    }

    #[cfg(windows)]
    let pressed_by = app.clone();
    let outcome = on_main_thread(app, move |m| {
        m.release();
        let mut registered = m.registered.lock().unwrap_or_else(|p| p.into_inner());
        let mut taken = Vec::new();
        let in_use = |label: &String, accelerator: &String| {
            tr.t_with("{label}: could not register {accelerator} ({error})", &[("label", label), ("accelerator", accelerator), ("error", &tr.t("another program is using it"))])
        };
        let mut actions = HashMap::new();
        let mut failures = Vec::new();
        // By the names they have in the settings: on Windows they are registered by others.
        let mut kept = HashSet::new();
        #[cfg(windows)]
        let mut raw = Vec::new();
        for (hotkey, action, label, accelerator) in parsed {
            // The key at the place that the window showed when it was recorded.
            #[cfg(windows)]
            let hotkey = match place_of(hotkey.key, ditto_platform::keyboard_layout::virtual_key_at) {
                Place::Named(code) => HotKey::new(Some(hotkey.mods), code),
                Place::Raw(virtual_key) => {
                    let has = |m: Modifiers| u32::from(hotkey.mods.intersects(m));
                    // Either name of the Windows key.
                    #[allow(deprecated)]
                    let windows_key = Modifiers::META | Modifiers::SUPER;
                    let modifiers = has(Modifiers::ALT) | (has(Modifiers::CONTROL) << 1) | (has(Modifiers::SHIFT) << 2) | (has(windows_key) << 3);
                    raw.push((ditto_platform::keyboard_layout::RawHotkey { id: hotkey.id(), modifiers, virtual_key }, action, label, accelerator));
                    continue;
                }
            };
            match m.manager.register(hotkey) {
                Ok(()) => {
                    registered.push(hotkey);
                    actions.insert(hotkey.id(), action);
                    kept.insert(accelerator);
                }
                Err(global_hotkey::Error::AlreadyRegistered(_)) => {
                    taken.push(Taken::Named(hotkey));
                    failures.push(in_use(&label, &accelerator));
                }
                Err(e) => failures.push(tr.t_with("{label}: could not register {accelerator} ({error})", &[("label", &label), ("accelerator", &accelerator), ("error", &e)])),
            }
        }
        #[cfg(windows)]
        if !raw.is_empty() {
            let handle = pressed_by.clone();
            let on_press = move |id| {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || on_hotkey(&app, id));
            };
            let (those, refused) = ditto_platform::keyboard_layout::RawHotkeys::register(raw.iter().map(|r| r.0).collect(), on_press);
            *m.raw.lock().unwrap_or_else(|p| p.into_inner()) = Some(those);
            for (hotkey, action, label, accelerator) in raw {
                if refused.contains(&hotkey.id) {
                    taken.push(Taken::Raw(hotkey));
                    failures.push(in_use(&label, &accelerator));
                } else {
                    actions.insert(hotkey.id, action);
                    kept.insert(accelerator);
                }
            }
        }
        *m.taken.lock().unwrap_or_else(|p| p.into_inner()) = taken;
        (actions, failures, kept)
    });
    let (actions, failures, kept) =
        outcome.unwrap_or_else(|| (HashMap::new(), vec![tr.t("global hotkeys are unavailable on this system").into()], HashSet::new()));
    crate::hotkey_extras::registered(app, listed, &kept);
    problems.extend(failures);
    for p in &problems {
        log::warn!("hotkey: {p}");
    }
    *st.lock_hotkeys() = actions;
    let before = std::mem::replace(&mut *st.lock_hotkey_problems(), problems.clone());
    if before != problems {
        // What the windows say about them may be out of date.
        let _ = app.emit(EVENT_HOTKEYS_CHANGED, &problems);
    }
    wait_for_taken(app);
    problems
}

fn on_hotkey(app: &AppHandle, id: u32) {
    if crate::copy_paste::pressed_by_ourselves(id) {
        return;
    }
    let Some(action) = state(app).lock_hotkeys().get(&id).copied() else { return };
    if crate::hotkey_extras::is_for_the_window(app, action) {
        return;
    }
    match action {
        HotkeyAction::ShowPopup => popup::on_hotkey(app),
        HotkeyAction::TextOnlyPaste => {
            let app = app.clone();
            std::thread::spawn(move || paste::paste_clipboard_as_plain_text(&app));
        }
        HotkeyAction::PastePosition(position) => {
            crate::hotkey_extras::call_off(app);
            let st = state(app);
            let settings = st.settings();
            // The group open in the window, if its clips are to be taken (last_ten.rs): a paste
            // from it moves the clip in that group's order.
            let group = crate::last_ten::group(app, &settings);
            let scope = group.map_or(ListScope::Main, ListScope::Group);
            let id = st.store().clip_at(scope, settings.show_grouped_in_main, position).ok().flatten();
            if let Some(id) = id {
                run_paste(app, id, Some(settings.position_hotkeys_send_paste), !settings.position_hotkeys_move_to_top, group.is_some());
            }
        }
        HotkeyAction::PasteClip(id) => {
            crate::hotkey_extras::call_off(app);
            run_paste(app, id, Some(true), false, false);
        }
        HotkeyAction::CopyBuffer(buffer, action) => crate::copy_buffers::on_hotkey(app, buffer, action),
        HotkeyAction::SaveClipboard | HotkeyAction::CopyAndSaveClipboard | HotkeyAction::OpenGroup(_) | HotkeyAction::SaveToGroup(_) => {
            crate::hotkey_extras::on_hotkey(app, action);
        }
    }
}

fn run_paste(app: &AppHandle, id: i64, send_paste: Option<bool>, keep_order: bool, from_group: bool) {
    let req = PasteRequest { ids: vec![id], send_paste, keep_order, from_group, ..Default::default() };
    if let Err(e) = paste::paste(app, req) {
        log::warn!("hotkey paste failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hotkey_is_the_key_at_its_place_whatever_the_layout() {
        let american = |scan: u16| layout_keys().iter().find(|(_, _, s)| *s == scan).map_or(0, |k| k.1);
        for (code, ..) in layout_keys() {
            assert_eq!(place_of(code, american), Place::Named(code));
        }
        // A British keyboard, as Windows reports it.
        let british = |scan: u16| match scan { 0x29 => 0xDF, 0x28 => 0xC0, 0x2B => 0xDE, 0x56 => 0xDC, _ => american(scan) };
        assert_eq!(place_of(Code::Backquote, british), Place::Raw(0xDF));
        assert_eq!(place_of(Code::Quote, british), Place::Named(Code::Backquote));
        assert_eq!(place_of(Code::Backslash, british), Place::Named(Code::Quote));
        assert_eq!(place_of(Code::IntlBackslash, british), Place::Named(Code::Backslash));
        assert_eq!(place_of(Code::KeyV, british), Place::Named(Code::KeyV));
        // A Ukrainian one has the American place of that key.
        assert_eq!(place_of(Code::Backquote, american), Place::Named(Code::Backquote));
        // A French one: A and Q change places.
        let french = |scan: u16| match scan { 0x10 => 0x41, 0x1E => 0x51, _ => american(scan) };
        assert_eq!(place_of(Code::KeyQ, french), Place::Named(Code::KeyA));
        assert_eq!(place_of(Code::KeyA, french), Place::Named(Code::KeyQ));
        // What does not depend on the layout, or cannot be found out, stays.
        assert_eq!(place_of(Code::F12, british), Place::Named(Code::F12));
        assert_eq!(place_of(Code::Numpad5, french), Place::Named(Code::Numpad5));
        assert_eq!(place_of(Code::Backquote, |_| 0), Place::Named(Code::Backquote));
    }

    #[test]
    fn parses_the_accelerators_the_ui_records() {
        // The options window stores KeyboardEvent.code names with our modifier names.
        for acc in ["Ctrl+Backquote", "Super+IntlBackslash", "Ctrl+Shift+KeyV", "Alt+Digit1", "Ctrl+Alt+Numpad0", "Shift+F12"] {
            assert!(parse(acc).is_ok(), "{acc} should parse");
        }
        assert!(parse("Ctrl+NoSuchKey").is_err());
        assert_ne!(parse("Super+IntlBackslash").unwrap().id(), parse("Super+Backquote").unwrap().id());
    }
}
