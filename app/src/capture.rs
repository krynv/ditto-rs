//! Clipboard capture: watch for changes, read them and save them to the history
//! (Ditto: `CClipboardViewer` + `CCopyThread` + `CClip::AddToDB`).

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ditto_core::settings::Settings;
use ditto_core::store::{AddOptions, DuplicatePolicy, Store};
use ditto_platform::clipboard::{self, ReadOptions, ReadOutcome};
use ditto_platform::focus;
use tauri::AppHandle;

use crate::state::{emit_clip_captured, emit_clips_changed, state};

/// Delay before reading a change: some apps publish their formats in several steps
/// (Ditto: `ProcessDrawClipboardDelay`, 100 ms).
const SETTLE_DELAY: Duration = Duration::from_millis(120);

/// Whether a copy comes too soon after the last one that was looked at (Ditto: `SaveClipDelay`).
fn too_soon(since_the_last: Option<Duration>, wait: Duration) -> bool {
    !wait.is_zero() && since_the_last.is_some_and(|passed| passed <= wait)
}

pub fn start(app: &AppHandle) -> anyhow::Result<()> {
    let (tx, rx) = mpsc::channel::<()>();
    let watcher = clipboard::watch(move || {
        let _ = tx.send(());
    })?;
    *state(app).lock_watcher() = Some(watcher);

    let handle = app.clone();
    std::thread::Builder::new().name("clip-capture".into()).spawn(move || {
        let mut last: Option<Instant> = None;
        while rx.recv().is_ok() {
            std::thread::sleep(SETTLE_DELAY);
            while rx.try_recv().is_ok() {}
            // Several clips that were pasted together, to be saved: that is a copy made here.
            let made_here = crate::copy_paste::multi_paste_seen();
            let wait = Duration::from_millis(state(&handle).settings().ignore_copies_faster_ms);
            if too_soon(last.map(|at| at.elapsed()), wait) {
                log::info!("not saving a copy made within {wait:?} of the last one");
                continue;
            }
            last = Some(Instant::now());
            let source_app = if made_here {
                crate::copy_paste::let_it_be_pasted();
                Some(crate::copy_paste::own_name())
            } else {
                focus::foreground_app_name()
            };
            capture_from(&handle, false, source_app);
        }
    })?;

    // Hourly sweep so "expire after N days" also applies while nothing is copied.
    let handle = app.clone();
    std::thread::Builder::new().name("retention".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_secs(3600));
        let st = state(&handle);
        let settings = st.settings();
        if apply_retention(&mut st.store(), &settings) > 0 {
            emit_clips_changed(&handle);
        }
    })?;
    Ok(())
}

/// Read the clipboard and save it. `forced` ignores the pause switch and app filters
/// ("Save Current Clipboard"). Returns the id of the saved (or matching existing) clip.
pub fn capture_now(app: &AppHandle, forced: bool) -> Option<i64> {
    capture_from(app, forced, focus::foreground_app_name())
}

fn capture_from(app: &AppHandle, forced: bool, source_app: Option<String>) -> Option<i64> {
    let st = state(app);
    if !forced && st.capture_paused.load(Ordering::Relaxed) {
        return None;
    }
    if crate::database::is_waiting(app) {
        log::info!("not saving a copy: the history is not open");
        return None;
    }
    let settings = st.settings();
    if !forced && !settings.accepts_app(source_app.as_deref()) {
        log::info!("not saving a copy made in {source_app:?} (include/exclude list)");
        return None;
    }
    let options = crate::copy_buffers::read_options(app, ReadOptions::from_settings(&settings));
    let (outcome, description) = crate::copy_paste::read(&settings, options, source_app.as_deref(), forced);
    match outcome {
        Ok(ReadOutcome::Content(content)) => {
            // A group's hotkey has made this copy: it goes straight into the group.
            let group = if forced { None } else { crate::hotkey_extras::group_of_copy(app) };
            let opts = AddOptions {
                // Ditto does not look whether a copy that goes straight into a group is there already.
                duplicates: if group.is_some() { DuplicatePolicy::Always } else { settings.duplicate_policy() },
                group_id: group,
                description_chars: settings.description_chars as usize,
                description,
                source_app,
                ..Default::default()
            };
            // Ditto's "On Copy Scripts": they may change the copy or stop it from being saved.
            let mut copy = crate::scripts::on_copy(app, &settings, content, opts.source_app.as_deref())?;
            // As in Ditto, "Save Current Clipboard" saves what a filter would keep out.
            if !forced && crate::copy_paste::excludes(&settings, &copy.content, &opts) {
                return None;
            }
            if group.is_some() {
                // As in Ditto, over the group that a script may have chosen.
                copy.group_id = None;
            }
            let result = {
                let mut store = st.store();
                let result = copy.save(&mut store, &opts);
                if result.is_ok() {
                    apply_retention(&mut store, &settings);
                }
                result
            };
            match result {
                Ok(outcome) => {
                    log::debug!("saved clip: {outcome:?}");
                    // A copy buffer may be waiting for this copy (Ditto: `OnCopyCompleted`).
                    crate::copy_buffers::clip_saved(app, outcome.id());
                    emit_clip_captured(app, outcome.id());
                    emit_clips_changed(app);
                    crate::hotkey_extras::saved(app, outcome.id(), group);
                    // A new image is read in the background so it can be found by its text.
                    crate::image_text::wake(app);
                    Some(outcome.id())
                }
                Err(e) => {
                    log::warn!("could not save clip: {e}");
                    None
                }
            }
        }
        Ok(ReadOutcome::OwnWrite) => {
            log::debug!("ignoring our own clipboard write");
            None
        }
        Ok(ReadOutcome::Concealed) => {
            log::info!("not saving a copy marked as private by its app");
            None
        }
        Ok(ReadOutcome::TooLarge(size)) => {
            log::info!("not saving a {size}-byte clip (limit {} bytes)", settings.max_clip_bytes);
            None
        }
        Ok(ReadOutcome::Empty) => None,
        Err(e) => {
            log::warn!("could not read the clipboard: {e}");
            None
        }
    }
}

/// Ditto's `RemoveOldEntries` with the user's limits. Returns the number of deleted clips.
pub fn apply_retention(store: &mut Store, settings: &Settings) -> usize {
    let max = settings.limit_entries.then_some(settings.max_entries);
    let days = settings.expire_entries.then_some(settings.expire_days);
    if max.is_none() && days.is_none() {
        return 0;
    }
    match store.enforce_retention(max, days) {
        Ok(n) => {
            if n > 0 {
                log::info!("auto-deleted {n} old clip(s)");
            }
            n
        }
        Err(e) => {
            log::warn!("auto-delete failed: {e}");
            0
        }
    }
}
