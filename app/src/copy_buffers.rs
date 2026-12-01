//! Copy buffers (Ditto: `CDittoCopyBuffer`): extra clipboards, each with its own Copy, Paste and
//! Cut global hot key, that leave the normal clipboard as it was.
//!
//! The rules are in `ditto_core::copy_buffer`, where they are tested with fakes. This file is
//! the thin part that connects them to the real clipboard, keystrokes, history and hot keys.
//!
//! One worker thread owns the state machine and does everything in the order it was asked for,
//! so nothing here needs a lock. It is the only thread that waits: for the modifier keys of the
//! hot key to be released, and for the main thread to send a keystroke (paste.rs says why
//! keystrokes are sent there). The main thread never waits for the worker.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use ditto_core::copy_buffer::{self, BufferAction, CopyBuffers, Host, HostResult, SavedClipboard};
use ditto_core::i18n::Translator;
use ditto_core::model::ClipContent;
use ditto_core::settings::Settings;
use ditto_platform::clipboard::{self, ReadOptions};
use ditto_platform::input;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::hotkeys::{self, HotkeyAction};
use crate::state::{emit_clips_changed, state};
use crate::{paste, popup};

/// Tells the quick-paste window to put its selected clip in a buffer (payload: 0-based buffer).
pub const EVENT_PUT_SELECTED: &str = "copy-buffer-put";

/// How long a keystroke waits for the hot key's own modifier keys to be released (as paste.rs).
const MODIFIER_WAIT: Duration = Duration::from_millis(1500);
/// How long the worker waits for the main thread to send a keystroke.
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(5);

enum Message {
    /// A buffer's hot key was pressed.
    Hotkey(usize, BufferAction),
    /// A copy was saved to the history as this clip.
    ClipSaved(i64),
}

/// Managed by Tauri.
pub struct CopyBufferState {
    worker: Sender<Message>,
    /// A Copy or Cut is waiting for its copy (Ditto: `CDittoCopyBuffer::Active()`).
    copy_active: AtomicBool,
}

/// Start the worker. Called once from `setup`.
pub fn init(app: &AppHandle) -> anyhow::Result<()> {
    let (worker, messages) = mpsc::channel();
    app.manage(CopyBufferState { worker, copy_active: AtomicBool::new(false) });
    let handle = app.clone();
    std::thread::Builder::new().name("copy-buffers".into()).spawn(move || run(handle, messages))?;
    Ok(())
}

fn send(app: &AppHandle, message: Message) {
    if let Some(shared) = app.try_state::<CopyBufferState>() {
        let _ = shared.worker.send(message);
    }
}

fn copy_active(app: &AppHandle) -> bool {
    app.try_state::<CopyBufferState>().is_some_and(|shared| shared.copy_active.load(Ordering::SeqCst))
}

/// The worker: one hot key, saved clip or timer at a time.
fn run(app: AppHandle, messages: Receiver<Message>) {
    let mut buffers = CopyBuffers::new();
    let mut host = AppHost::new(&app);
    loop {
        // Sleep until something is asked for or a timer is due.
        let message = match buffers.next_deadline() {
            Some(deadline) => match messages.recv_timeout(Duration::from_millis(deadline.saturating_sub(host.now_ms()))) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match messages.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            },
        };
        let settings = state(&app).settings().copy_buffers;
        // What each of these did is logged where it is decided, in ditto-core.
        match message {
            Some(Message::Hotkey(buffer, BufferAction::Paste)) => {
                buffers.paste(&mut host, buffer, &settings);
            }
            Some(Message::Hotkey(buffer, action)) => {
                buffers.start_copy(&mut host, buffer, action == BufferAction::Cut);
            }
            Some(Message::ClipSaved(clip_id)) => {
                buffers.clip_saved(&mut host, clip_id, &settings);
            }
            None => {}
        }
        buffers.tick(&mut host);
        if let Some(shared) = app.try_state::<CopyBufferState>() {
            shared.copy_active.store(buffers.copy_active(), Ordering::SeqCst);
        }
    }
}

/// The real clipboard, keystrokes and history.
struct AppHost {
    app: AppHandle,
    started: Instant,
}

impl AppHost {
    fn new(app: &AppHandle) -> Self {
        Self { app: app.clone(), started: Instant::now() }
    }
}

impl Host for AppHost {
    fn now_ms(&mut self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn save_clipboard(&mut self) -> HostResult<SavedClipboard> {
        crate::custom_formats::save_clipboard(&state(&self.app).settings()).map_err(|e| e.to_string())
    }

    fn restore_clipboard(&mut self, saved: &SavedClipboard) -> HostResult<()> {
        clipboard::restore(saved).map_err(|e| e.to_string())
    }

    /// With every format the clip has, which is what a buffer keeps them for.
    fn write_clipboard(&mut self, content: &ClipContent) -> HostResult<()> {
        clipboard::write_whole(content).map_err(|e| e.to_string())
    }

    /// Blocks the worker until the keystroke has been sent: what follows it (the time limit of
    /// a copy, the delay before the clipboard is put back) is counted from then.
    fn send_keystroke(&mut self, keystroke: BufferAction) -> HostResult<()> {
        // Ditto releases the keys of the hot key itself (`AllKeysUp`); here they are waited for,
        // as for every other keystroke Ditto-RS sends.
        if !input::wait_for_modifiers_released(MODIFIER_WAIT) {
            log::debug!("modifier keys still held; sending the keystroke anyway");
        }
        std::thread::sleep(Duration::from_millis(state(&self.app).settings().paste_delay_ms));
        let (sent, outcome) = mpsc::channel();
        self.app
            .run_on_main_thread(move || {
                let result = match keystroke {
                    BufferAction::Copy => input::send_copy(),
                    BufferAction::Paste => input::send_paste(),
                    BufferAction::Cut => input::send_cut(),
                };
                let _ = sent.send(result.map_err(|e| e.to_string()));
            })
            .map_err(|e| e.to_string())?;
        outcome.recv_timeout(MAIN_THREAD_WAIT).map_err(|_| "the keystroke was not sent in time".to_string())?
    }

    fn shift_is_down(&mut self) -> bool {
        input::shift_is_down()
    }

    fn buffer_clip(&mut self, buffer: usize) -> HostResult<Option<(i64, ClipContent)>> {
        let (id, content) = {
            let st = state(&self.app);
            let store = st.store();
            let Some(id) = store.copy_buffer_clip(buffer).map_err(|e| e.to_string())? else { return Ok(None) };
            (id, store.content(id).map_err(|e| e.to_string())?)
        };
        // Copied files that are on another computer are fetched before anything is touched.
        Ok(Some((id, crate::remote_files::with_files_here(&self.app, content)?)))
    }

    fn set_buffer_clip(&mut self, buffer: usize, clip_id: i64) -> HostResult<()> {
        state(&self.app).store().set_copy_buffer(buffer, clip_id).map_err(|e| e.to_string())
    }

    /// As for every other paste: the time of the paste, and the top of the list if the options
    /// say so (Ditto pastes a buffer with `updateClipTime` left to the option).
    fn clip_pasted(&mut self, clip_id: i64) {
        let st = state(&self.app);
        let move_to_top = st.settings().move_to_top_on_paste;
        if let Err(e) = st.store().mark_pasted(&[clip_id], move_to_top, false) {
            log::warn!("could not update clip {clip_id}: {e}");
        }
        emit_clips_changed(&self.app);
    }

    fn play_sound(&mut self) {
        // On the main thread, where AppKit wants it.
        if let Err(e) = self.app.run_on_main_thread(ditto_platform::sound::beep) {
            log::debug!("could not play the copy buffer sound: {e}");
        }
    }
}

// ---- hot keys --------------------------------------------------------------------------------

/// The name a buffer's hot key is reported under, in the user's language.
fn hotkey_name(tr: &Translator, buffer: usize, action: BufferAction) -> String {
    tr.t_with("Copy Buffer {number} - {action}", &[("number", &(buffer + 1)), ("action", &tr.t(action.label()))])
}

/// The keystrokes the buffers send themselves: Cmd+C, Cmd+X and Cmd+V on macOS, Ctrl elsewhere.
/// As a buffer's hot key, any of them would press that hot key again each time it is sent.
fn is_own_keystroke(hotkey: &global_hotkey::hotkey::HotKey) -> bool {
    ["CmdOrCtrl+KeyC", "CmdOrCtrl+KeyX", "CmdOrCtrl+KeyV"].iter().any(|own| hotkeys::parse(own).is_ok_and(|own| own.id() == hotkey.id()))
}

/// Check the buffers' hot keys before the options are saved.
pub fn validate(settings: &Settings) -> Result<(), String> {
    // The options being saved say which language the answer is in.
    let tr = Translator::new(&settings.language);
    for (buffer, action, accelerator) in settings.copy_buffers.hotkeys() {
        if accelerator.trim().is_empty() {
            continue;
        }
        let name = hotkey_name(&tr, buffer, action);
        let hotkey = hotkeys::parse(accelerator).map_err(|e| format!("{name}: {e}"))?;
        if is_own_keystroke(&hotkey) {
            return Err(tr.t_with("{name}: {accelerator} cannot be used, because it is a keystroke the copy buffers send themselves", &[("name", &name), ("accelerator", &accelerator)]));
        }
    }
    Ok(())
}

/// The buffers' hot keys for `hotkeys::register_all`: accelerator, action and the name a
/// problem is reported under.
pub fn global_hotkeys(settings: &Settings) -> Vec<(String, HotkeyAction, String)> {
    let tr = Translator::new(&settings.language);
    settings
        .copy_buffers
        .hotkeys()
        // Also refused when saving; this is for a settings file edited by hand.
        .filter(|(_, _, accelerator)| !hotkeys::parse(accelerator).is_ok_and(|hotkey| is_own_keystroke(&hotkey)))
        .map(|(buffer, action, accelerator)| (accelerator.clone(), HotkeyAction::CopyBuffer(buffer, action), hotkey_name(&tr, buffer, action)))
        .collect()
}

/// What a buffer's hot key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// Copy or cut into the buffer, or paste it, in the active app.
    Run,
    /// The quick-paste window puts its selected clip in the buffer.
    PutSelectedClip,
    Nothing,
}

/// Ditto switches these hot keys off while its own window is active. There, the Copy hot key
/// of the first three buffers puts the selected clip in the buffer instead
/// (`CQListCtrl::LoadDittoCopyBufferHotkeys`), and the others do nothing.
fn effect(quick_paste_focused: bool, buffer: usize, action: BufferAction) -> Effect {
    if !quick_paste_focused {
        Effect::Run
    } else if action == BufferAction::Copy && buffer < copy_buffer::LIST_BUFFERS {
        Effect::PutSelectedClip
    } else {
        Effect::Nothing
    }
}

fn focused_quick_paste(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(popup::POPUP).filter(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false))
}

/// A buffer's hot key was pressed. Called on the main thread.
pub fn on_hotkey(app: &AppHandle, buffer: usize, action: BufferAction) {
    let quick_paste = focused_quick_paste(app);
    match effect(quick_paste.is_some(), buffer, action) {
        Effect::Run => {
            // Nothing is touched if the keystroke could not be sent anyway.
            if paste::can_send_keystrokes(app) && !crate::remote_files::copy_buffers_wait(app) {
                send(app, Message::Hotkey(buffer, action));
            }
        }
        Effect::PutSelectedClip => {
            if let Some(window) = quick_paste {
                let _ = window.emit(EVENT_PUT_SELECTED, buffer);
            }
        }
        Effect::Nothing => {}
    }
}

// ---- the capture loop (capture.rs) -------------------------------------------------------------

/// While a Copy or Cut is waiting, the copy is read with every format, whatever the "Supported
/// types" options say (Ditto: "save all to the database, so when we paste this it will paste
/// just like you were using Ctrl-V").
pub fn read_options(app: &AppHandle, options: ReadOptions) -> ReadOptions {
    if copy_active(app) { every_format(options) } else { options }
}

fn every_format(options: ReadOptions) -> ReadOptions {
    ReadOptions { text: true, html: true, rtf: true, images: true, files: true, ..options }
}

/// A copy has been saved to the history (Ditto: `OnCopyCompleted`). If a buffer is waiting for
/// one, this is it.
pub fn clip_saved(app: &AppHandle, clip_id: i64) {
    if copy_active(app) {
        send(app, Message::ClipSaved(clip_id));
    }
}

// ---- the quick-paste window ----------------------------------------------------------------------

/// Put a clip of the history in a buffer: what a buffer's Copy hot key does for the selected
/// clip in the quick-paste window (Ditto: `PutSelectedItemOnDittoCopyBuffer`).
#[tauri::command(rename_all = "snake_case")]
pub fn copy_buffer_put_clip(app: AppHandle, buffer: usize, id: i64) -> Result<(), String> {
    let settings = state(&app).settings().copy_buffers;
    copy_buffer::put_clip(&mut AppHost::new(&app), buffer, id, &settings)
}

#[cfg(test)]
mod tests {
    use ditto_core::copy_buffer::{BUFFER_COUNT, CopyBufferItem};

    use super::*;

    /// The modifier of the system's own copy, cut and paste, and one that is not.
    const OWN: &str = if cfg!(target_os = "macos") { "Super" } else { "Ctrl" };
    const OTHER: &str = if cfg!(target_os = "macos") { "Ctrl" } else { "Super" };

    fn with_hotkey(buffer: usize, action: BufferAction, accelerator: &str) -> Settings {
        let mut settings = Settings::default();
        let item = &mut settings.copy_buffers.buffers[buffer];
        match action {
            BufferAction::Copy => item.copy_hotkey = accelerator.into(),
            BufferAction::Paste => item.paste_hotkey = accelerator.into(),
            BufferAction::Cut => item.cut_hotkey = accelerator.into(),
        }
        settings
    }

    #[test]
    fn every_buffer_has_three_hot_keys_named_as_on_the_page() {
        let mut settings = Settings::default();
        settings.copy_buffers.buffers[1] = CopyBufferItem {
            copy_hotkey: "Ctrl+Alt+KeyC".into(),
            paste_hotkey: "Ctrl+Alt+KeyV".into(),
            cut_hotkey: "Ctrl+Alt+KeyX".into(),
            play_sound_on_copy: false,
        };
        let all = global_hotkeys(&settings);
        assert_eq!(all.len(), BUFFER_COUNT * 3);
        assert_eq!(all[0], (String::new(), HotkeyAction::CopyBuffer(0, BufferAction::Copy), "Copy Buffer 1 - Copy".to_string()));
        assert_eq!(all[3], ("Ctrl+Alt+KeyC".to_string(), HotkeyAction::CopyBuffer(1, BufferAction::Copy), "Copy Buffer 2 - Copy".to_string()));
        assert_eq!(all[4], ("Ctrl+Alt+KeyV".to_string(), HotkeyAction::CopyBuffer(1, BufferAction::Paste), "Copy Buffer 2 - Paste".to_string()));
        assert_eq!(all[5], ("Ctrl+Alt+KeyX".to_string(), HotkeyAction::CopyBuffer(1, BufferAction::Cut), "Copy Buffer 2 - Cut".to_string()));
        assert_eq!(all[14].2, "Copy Buffer 5 - Cut");
        // Every accelerator the options window can record for them registers.
        for (accelerator, _, name) in all.iter().filter(|(accelerator, _, _)| !accelerator.is_empty()) {
            assert!(hotkeys::parse(accelerator).is_ok(), "{name}");
        }
        assert_eq!(validate(&settings), Ok(()));
        assert_eq!(validate(&Settings::default()), Ok(()));
    }

    #[test]
    fn the_names_of_the_hot_keys_follow_the_language() {
        ditto_core::i18n::use_the_source_tree();
        let german = Translator::new("de");
        let copy = german.t("Copy");
        assert_ne!(copy, "Copy", "German has a word for it");
        let settings = Settings { language: "de".into(), ..with_hotkey(1, BufferAction::Copy, "Ctrl+Alt+KeyC") };
        let all = global_hotkeys(&settings);
        assert_eq!(all[3].2, german.t_with("Copy Buffer {number} - {action}", &[("number", &2), ("action", &copy)]));
        assert!(all[3].2.ends_with(copy) && !all[3].2.contains('{'), "{}", all[3].2);
        // A refusal names the field in the same language.
        let own = format!("{OWN}+KeyC");
        let error = validate(&Settings { language: "de".into(), ..with_hotkey(0, BufferAction::Copy, &own) }).unwrap_err();
        assert!(error.contains(copy) && error.contains(&own) && !error.contains('{'), "{error}");
        // A language there is no catalogue for is English.
        let settings = Settings { language: "xx".into(), ..with_hotkey(0, BufferAction::Copy, "F13") };
        assert_eq!(global_hotkeys(&settings)[0].2, "Copy Buffer 1 - Copy");
    }

    #[test]
    fn a_hot_key_that_is_the_keystroke_itself_is_refused() {
        // Copy Buffer 1's Copy on Cmd+C would send Cmd+C, which presses the hot key, which sends…
        for key in ["KeyC", "KeyX", "KeyV"] {
            for action in BufferAction::ALL {
                let own = format!("{OWN}+{key}");
                let settings = with_hotkey(2, action, &own);
                let error = validate(&settings).unwrap_err();
                assert!(error.starts_with(&format!("Copy Buffer 3 - {}: {own} cannot be used", action.label())), "{error}");
                assert!(global_hotkeys(&settings).iter().all(|(accelerator, _, _)| accelerator.is_empty()), "{own} is not registered either");
            }
        }
        // The same keystroke under its other names.
        assert!(validate(&with_hotkey(0, BufferAction::Copy, "CmdOrCtrl+KeyC")).is_err());
        assert!(validate(&with_hotkey(0, BufferAction::Paste, &format!("  {OWN}+KeyV "))).is_err());
        // Anything else with those keys is fine.
        for accelerator in [format!("{OWN}+Shift+KeyC"), format!("{OWN}+Alt+KeyV"), format!("{OTHER}+KeyC"), format!("{OWN}+KeyB"), format!("{OWN}+Digit1"), "F13".to_string()] {
            let settings = with_hotkey(4, BufferAction::Cut, &accelerator);
            assert_eq!(validate(&settings), Ok(()), "{accelerator}");
            assert_eq!(global_hotkeys(&settings)[14].0, accelerator);
        }
    }

    #[test]
    fn a_hot_key_that_cannot_be_read_is_refused_with_the_name_of_its_field() {
        for bad in ["Ctrl+NoSuchKey", "Ctrl+", "+", "Ctrl+Alt", "\u{0}", "Ctrl+Shift+KeyC+KeyD"] {
            let error = validate(&with_hotkey(4, BufferAction::Paste, bad)).unwrap_err();
            assert!(error.starts_with("Copy Buffer 5 - Paste: "), "{bad:?}: {error}");
        }
        // Not set is not an error, however it is spelt.
        assert_eq!(validate(&with_hotkey(0, BufferAction::Copy, "   ")), Ok(()));
        // More buffers than there are, in a file edited by hand, are not looked at.
        let mut settings = Settings::default();
        settings.copy_buffers.buffers.resize(9, CopyBufferItem { copy_hotkey: "Ctrl+NoSuchKey".into(), ..Default::default() });
        assert_eq!(validate(&settings), Ok(()));
        assert_eq!(global_hotkeys(&settings).len(), 15);
    }

    #[test]
    fn in_the_quick_paste_window_the_copy_hot_key_of_the_first_three_buffers_takes_the_selected_clip() {
        for buffer in 0..BUFFER_COUNT {
            for action in BufferAction::ALL {
                assert_eq!(effect(false, buffer, action), Effect::Run, "in another app");
            }
            let in_window = if buffer < 3 { Effect::PutSelectedClip } else { Effect::Nothing };
            assert_eq!(effect(true, buffer, BufferAction::Copy), in_window, "buffer {buffer}");
            assert_eq!(effect(true, buffer, BufferAction::Paste), Effect::Nothing);
            assert_eq!(effect(true, buffer, BufferAction::Cut), Effect::Nothing);
        }
        assert_eq!(effect(true, usize::MAX, BufferAction::Copy), Effect::Nothing);
    }

    #[test]
    fn a_copy_into_a_buffer_is_read_with_every_format() {
        let mut settings = Settings { max_clip_bytes: 4096, respect_privacy_markers: true, ..Default::default() };
        settings.capture.text = false;
        settings.capture.html = false;
        settings.capture.rtf = false;
        settings.capture.images = false;
        settings.capture.files = false;
        let usual = ReadOptions::from_settings(&settings);
        let all = every_format(usual);
        assert!(all.text && all.html && all.rtf && all.images && all.files);
        // The limits that keep things out of the history still hold.
        assert_eq!(all.max_bytes, 4096);
        assert!(all.respect_privacy_markers);
        assert!(!all.include_own_writes);
        assert_eq!(every_format(ReadOptions::default()), ReadOptions::default());
    }
}
