//! What is kept of a copy and how a paste is sent (Ditto: a good part of its Advanced options), as
//! far as the clipboard, the keyboard and the history are concerned. The rules themselves are in
//! `ditto_core::copy_paste`.

use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use ditto_core::copy_buffer::BufferAction;
use ditto_core::copy_paste::default_string;
use ditto_core::custom_formats::CustomFormats;
use ditto_core::model::ClipContent;
use ditto_core::send_keys;
use ditto_core::settings::Settings;
use ditto_core::store::{AddOptions, Store};
use ditto_platform::clipboard::{self, ReadOptions, ReadOutcome};
use ditto_platform::{PlatformError, input, keystrokes, sound};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

use crate::hotkeys;
use crate::state::state;

/// Called once from `setup`.
pub fn init(app: &AppHandle) {
    listen_to(app, &mut state(app).store());
}

/// Be told of the clips that are added to a history, the one that is opened next too.
pub fn listen_to(app: &AppHandle, store: &mut Store) {
    let handle = app.clone();
    store.on_added(move || play_sound(&handle));
}

/// "On copy play the sound" (Ditto: the end of `CClip::AddToDB`). The history is in use meanwhile.
fn play_sound(app: &AppHandle) {
    let path = state(app).settings().copy_paste.sound_on_copy;
    if path.is_empty() {
        return;
    }
    // On the main thread, where AppKit wants it.
    if let Err(e) = app.run_on_main_thread(move || sound::play_file(&path)) {
        log::debug!("could not play the sound of a copy: {e}");
    }
}

/// The "Browse…" button beside "On copy play the sound" (Ditto: "Sounds(*.wav)").
#[tauri::command(rename_all = "snake_case")]
pub async fn copy_paste_pick_sound(app: AppHandle) -> Result<Option<String>, String> {
    let tr = crate::i18n::translator(&app);
    // Beside Ditto's, the kinds that the system's own sounds are.
    let kinds: &[&str] = if cfg!(target_os = "macos") {
        &["wav", "aiff", "aif", "mp3", "m4a"]
    } else if cfg!(target_os = "windows") {
        &["wav"]
    } else {
        &["wav", "oga", "ogg"]
    };
    let Some(path) = app.dialog().file().set_title(tr.t("On copy play the sound")).add_filter(tr.t("Sounds"), kinds).blocking_pick_file() else {
        return Ok(None);
    };
    Ok(Some(path.into_path().map_err(|e| e.to_string())?.display().to_string()))
}

// ---- copies (capture.rs) -----------------------------------------------------------------------

/// What is read of a copy made in `source_app`.
fn read_options(settings: &Settings, options: ReadOptions, source_app: Option<&str>) -> ReadOptions {
    let pictures = options.images_beside_text && !settings.copy_paste.ignores_images_from(source_app);
    let options = ReadOptions { images_beside_text: pictures, ..options };
    if settings.copy_paste.support_all_types { ReadOptions { text: true, html: true, rtf: true, images: true, files: true, ..options } } else { options }
}

/// The settings with every format of `names` in the list of formats to save.
fn with_all_types(settings: &Settings, names: Vec<String>) -> Settings {
    Settings { custom_formats: CustomFormats { names }, ..settings.clone() }
}

/// Read a copy for the history (Ditto: `CCopyThread::OnClipboardChange`), with what it is called if
/// not by its own formats. "Save Current Clipboard" (`forced`) is of no program and takes the
/// supported types as they are.
pub fn read(settings: &Settings, options: ReadOptions, source_app: Option<&str>, forced: bool) -> (ditto_platform::Result<ReadOutcome>, Option<String>) {
    if forced {
        return crate::custom_formats::read(settings, &options);
    }
    let options = read_options(settings, options, source_app);
    if settings.copy_paste.support_all_types {
        match ditto_platform::custom_formats::names() {
            Ok(names) => return crate::custom_formats::read(&with_all_types(settings, names), &options),
            Err(e) => log::warn!("could not list the formats of a copy: {e}"),
        }
    }
    crate::custom_formats::read(settings, &options)
}

/// Whether one of "Exclude clips by Regular Expressions" keeps a copy out of the history, which is
/// asked when the copy scripts have run (Ditto: the end of `CClip::LoadFromClipboard`).
pub fn excludes(settings: &Settings, content: &ClipContent, options: &AddOptions) -> bool {
    let called = options.description.clone().unwrap_or_else(|| content.description(settings.description_chars as usize));
    let excluded_by = settings.copy_paste.excluded_by(options.source_app.as_deref(), &called);
    if let Some(number) = excluded_by {
        log::info!("not saving a copy made in {:?} (regular expression {number})", options.source_app);
    }
    excluded_by.is_some()
}

// ---- several clips pasted together ---------------------------------------------------------------

/// Ditto waits this long before it reads such a paste back from the clipboard, "to allow the ctrl-v
/// to do a paste".
const LET_IT_BE_PASTED: Duration = Duration::from_millis(1500);
/// One that is not seen on the clipboard within this time is not waited for any more.
const SEEN_WITHIN: Duration = Duration::from_secs(3);

/// When several clips were last put on the clipboard together, to be saved from there.
static TO_BE_SAVED: Mutex<Option<Instant>> = Mutex::new(None);

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether what is put on the clipboard is saved as a clip of its own (Ditto: `SaveMultiPaste`).
fn becomes_a_clip(settings: &Settings, clips: usize) -> bool {
    clips > 1 && settings.copy_paste.save_multi_pastes
}

/// Put a paste of this many clips on the clipboard (Ditto: `CProcessPaste::DoPaste`).
pub fn write(settings: &Settings, clips: usize, content: &ClipContent) -> Result<(), String> {
    if !becomes_a_clip(settings, clips) {
        return clipboard::write(content).map_err(|e| e.to_string());
    }
    *lock(&TO_BE_SAVED) = Some(Instant::now());
    clipboard::write_as_copy(content).map_err(|e| {
        *lock(&TO_BE_SAVED) = None;
        e.to_string()
    })
}

/// Whether the change of the clipboard that was seen `now` is such a paste. It is asked once.
fn is_to_be_saved(since: &Mutex<Option<Instant>>, now: Instant) -> bool {
    lock(since).take().is_some_and(|put| now.saturating_duration_since(put) < SEEN_WITHIN)
}

/// Whether the change of the clipboard that was just seen is several clips pasted together, to be
/// saved. It is asked once for every change.
pub fn multi_paste_seen() -> bool {
    is_to_be_saved(&TO_BE_SAVED, Instant::now())
}

/// Leave such a paste the time to be pasted before it is read.
pub fn let_it_be_pasted() {
    std::thread::sleep(LET_IT_BE_PASTED);
}

/// What Ditto-RS is called among the programs that copies are made in.
pub fn own_name() -> String {
    let program = std::env::current_exe().ok().and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()));
    program.filter(|_| !cfg!(target_os = "macos")).unwrap_or_else(|| "Ditto-RS".into())
}

// ---- keystrokes ------------------------------------------------------------------------------------

/// How long the main thread is given to send keystrokes, which may have pauses in them.
const MAIN_THREAD_WAIT: Duration = Duration::from_secs(10);

/// The hot keys that the keystrokes sent last would press and when that was.
static SENT: Mutex<Option<(Instant, Vec<u32>)>> = Mutex::new(None);
/// How long after it such a hot key can still arrive.
const ARRIVES_WITHIN: Duration = Duration::from_secs(1);

fn is_our_own(sent: &Mutex<Option<(Instant, Vec<u32>)>>, hotkey: u32, now: Instant) -> bool {
    lock(sent).as_ref().is_some_and(|(at, pressed)| now.saturating_duration_since(*at) < ARRIVES_WITHIN && pressed.contains(&hotkey))
}

/// Whether a hot key was pressed by the keystrokes that were just sent and by nobody else. If it
/// did what it is for, it would send them once more, without end.
pub fn pressed_by_ourselves(hotkey: u32) -> bool {
    let ours = is_our_own(&SENT, hotkey, Instant::now());
    if ours {
        log::info!("a hot key is the same as the keystrokes that were sent: it is passed over");
    }
    ours
}

/// Send the keystrokes that paste, copy or cut in `program` (Ditto: `ExternalWindowTracker::SendPaste`
/// and its like) and wait until that is done. Not to be called on the main thread, which on macOS is
/// where keystrokes are sent from (paste.rs says why).
pub fn send(app: &AppHandle, action: BufferAction, program: Option<&str>) -> Result<(), String> {
    let settings = state(app).settings();
    let key_down = Duration::from_millis(settings.advanced.send_keys_delay_ms);
    let string = settings.copy_paste.string_for(action, program).to_string();
    log::debug!("sending {action:?} to {program:?}: {string}");
    if string.is_empty() {
        return Ok(());
    }
    let usual = string == default_string(action);
    let steps = send_keys::parse(&string).steps;
    let presses: Vec<u32> = send_keys::shortcuts(&steps).iter().filter_map(|shortcut| Some(hotkeys::parse(shortcut).ok()?.id())).collect();
    let press = move || -> Result<(), PlatformError> {
        *lock(&SENT) = Some((Instant::now(), presses.clone()));
        let result = match action {
            BufferAction::Paste if usual => input::send_paste(),
            BufferAction::Copy if usual => input::send_copy(),
            BufferAction::Cut if usual => input::send_cut(),
            _ => keystrokes::send(&steps, key_down),
        };
        *lock(&SENT) = Some((Instant::now(), presses));
        result
    };
    if !usual && !cfg!(target_os = "macos") {
        return press().map_err(|e| e.to_string());
    }
    let (sent, outcome) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = sent.send(press().map_err(|e| e.to_string()));
    })
    .map_err(|e| e.to_string())?;
    outcome.recv_timeout(MAIN_THREAD_WAIT).map_err(|_| "the keystroke was not sent in time".to_string())?
}

#[cfg(test)]
mod tests {
    use ditto_core::copy_paste::{CopyPasteSettings, RegexFilter};
    use ditto_core::formats;

    use super::*;

    fn with(change: impl FnOnce(&mut CopyPasteSettings)) -> Settings {
        let mut settings = Settings::default();
        change(&mut settings.copy_paste);
        settings.normalize();
        settings
    }

    #[test]
    fn the_picture_is_not_read_beside_the_text_of_the_programs_that_are_listed() {
        let settings = with(|s| s.ignore_images_from = "excel.exe; onenote.exe".into());
        let options = ReadOptions::from_settings(&settings);
        assert!(options.images_beside_text);
        assert_eq!(read_options(&settings, options, Some("Safari")), options);
        assert_eq!(read_options(&settings, options, None), options);
        assert_eq!(read_options(&settings, options, Some("EXCEL.EXE")), ReadOptions { images_beside_text: false, ..options });
        // Whatever else is read.
        let all = with(|s| (s.ignore_images_from, s.support_all_types) = ("excel.exe".into(), true));
        let read = read_options(&all, ReadOptions { images: false, text: false, ..options }, Some("excel.exe"));
        assert!(read.images && read.text && !read.images_beside_text);
    }

    #[test]
    fn with_all_types_everything_is_read_whatever_the_supported_types_say() {
        let mut settings = with(|s| s.support_all_types = true);
        settings.capture = ditto_core::settings::CaptureFormats { text: false, html: false, rtf: false, images: false, files: false };
        settings.max_clip_bytes = 4096;
        let read = read_options(&settings, ReadOptions::from_settings(&settings), Some("Safari"));
        assert!(read.text && read.html && read.rtf && read.images && read.files);
        // What keeps things out of the history still does.
        assert!(read.max_bytes == 4096 && read.respect_privacy_markers && !read.include_own_writes);
        settings.copy_paste.support_all_types = false;
        assert!(!read_options(&settings, ReadOptions::from_settings(&settings), None).text);

        let names = ["com.example.one", "public.html", "org.nspasteboard.ConcealedType", "application/x-one", "XML Spreadsheet"].map(String::from);
        let all = with_all_types(&settings, names.to_vec());
        let system = ditto_core::custom_formats::System::CURRENT;
        let saved = all.custom_formats.wanted(system, &names);
        assert!(!saved.is_empty() && !saved.contains(&names[2]), "never what marks a secret: {saved:?}");
        assert_eq!(Settings { custom_formats: settings.custom_formats.clone(), ..all }, settings, "nothing else is different");
    }

    #[test]
    fn a_filter_sees_what_the_clip_would_be_called() {
        let mut settings = with(|s| s.regex_filters[2] = RegexFilter { regex: "\\d+".into(), process_name: "bank.exe".into() });
        let options = |app: &str| AddOptions { source_app: Some(app.into()), ..Default::default() };
        let number = ClipContent::from_text("123456");
        assert!(excludes(&settings, &number, &options("Bank.exe")));
        assert!(!excludes(&settings, &number, &options("other.exe")));
        assert!(!excludes(&settings, &ClipContent::from_text("123456 "), &options("bank.exe")), "all of it");
        // Formatting does not hide the text. A name of its own is the one that counts.
        let rich = ClipContent::new().with(formats::HTML, b"<p>123</p>".to_vec());
        assert!(excludes(&settings, &rich, &options("bank.exe")));
        assert!(excludes(&settings, &ClipContent::from_text("text"), &AddOptions { description: Some("7".into()), ..options("bank.exe") }));
        assert!(!excludes(&settings, &number, &AddOptions { description: Some("called".into()), ..options("bank.exe") }));
        // As in Ditto it is the beginning that is looked at.
        settings.description_chars = 16;
        assert!(excludes(&settings, &ClipContent::from_text("1234567812345678 and more"), &options("bank.exe")));
        assert!(!excludes(&Settings::default(), &number, &options("bank.exe")));
    }

    #[test]
    fn only_a_paste_of_several_clips_is_saved_and_only_if_it_is_to_be() {
        let on = with(|s| s.save_multi_pastes = true);
        assert!(becomes_a_clip(&on, 2) && becomes_a_clip(&on, 7));
        assert!(!becomes_a_clip(&on, 1) && !becomes_a_clip(&on, 0));
        assert!(!becomes_a_clip(&Settings::default(), 2), "Ditto's default");
    }

    #[test]
    fn a_hot_key_that_our_own_keystrokes_press_does_not_send_them_again() {
        let id = |accelerator: &str| hotkeys::parse(accelerator).unwrap().id();
        let presses = |text: &str| send_keys::shortcuts(&send_keys::parse(text).steps).iter().map(|shortcut| id(shortcut)).collect::<Vec<_>>();
        for action in BufferAction::ALL {
            let key = match action {
                BufferAction::Paste => "KeyV",
                BufferAction::Copy => "KeyC",
                BufferAction::Cut => "KeyX",
            };
            assert_eq!(presses(default_string(action)), [id(&format!("CmdOrCtrl+{key}"))]);
        }
        let now = Instant::now();
        let sent = Mutex::new(Some((now, presses("^+v"))));
        assert!(is_our_own(&sent, id("Ctrl+Shift+KeyV"), now + Duration::from_millis(40)));
        assert!(!is_our_own(&sent, id("Ctrl+Digit1"), now + Duration::from_millis(40)), "another hot key is one that somebody pressed");
        assert!(!is_our_own(&sent, id("Ctrl+Shift+KeyV"), now + ARRIVES_WITHIN), "and so is this one later on");
        assert!(!is_our_own(&Mutex::new(None), id("Ctrl+Shift+KeyV"), now));
    }

    #[test]
    fn a_paste_is_waited_for_once_and_not_for_ever() {
        let now = Instant::now();
        let since = Mutex::new(None);
        assert!(!is_to_be_saved(&since, now), "another program's copy");
        *lock(&since) = Some(now);
        assert!(is_to_be_saved(&since, now + Duration::from_millis(200)));
        assert!(!is_to_be_saved(&since, now + Duration::from_millis(300)), "the copy after it is no paste");
        *lock(&since) = Some(now);
        assert!(!is_to_be_saved(&since, now + SEEN_WITHIN));
        assert!(!is_to_be_saved(&since, now));
        assert!(!own_name().is_empty() && !own_name().contains(['/', '\\']));
    }
}
