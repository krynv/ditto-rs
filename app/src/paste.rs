//! Pasting (Ditto: `CProcessPaste` / `COleClipSource`): build the content, put it on the
//! clipboard, give focus back to the target window and send the paste keystroke.

use std::sync::atomic::Ordering;
use std::time::Duration;

use ditto_core::copy_buffer::BufferAction;
use ditto_core::copy_paste::SpecialPaste;
use ditto_core::i18n::Translator;
use ditto_core::model::ClipContent;
use ditto_core::settings::Settings;
use ditto_core::store::Store;
use ditto_core::{TextTransform, imaging, transform};
use ditto_platform::clipboard::{self, ReadOptions, ReadOutcome};
use ditto_platform::focus::{self, ForeignWindow};
use ditto_platform::input;
use serde::Deserialize;
use tauri::AppHandle;

use crate::state::{emit_clips_changed, state};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PasteRequest {
    /// In list order (top first).
    pub ids: Vec<i64>,
    /// "Paste Plain Text Only" (Shift+Enter).
    pub plain_text: bool,
    /// A Special Paste text transform.
    pub transform: Option<TextTransform>,
    /// "Paste new Guid" and "Paste as Image".
    pub special: Option<SpecialPaste>,
    /// "Multiple Images Horizontally/Vertically".
    pub combine_images: Option<Combine>,
    /// "Paste, Don't Change Clip Order".
    pub keep_order: bool,
    /// Whether the clips move to the top, if that is not for the option of pastes to say: Ctrl+C in
    /// the list has one of its own.
    pub move_to_top: Option<bool>,
    /// Override "send paste after selection" (false = only load the clipboard).
    pub send_paste: Option<bool>,
    /// The request comes from the quick-paste window (hide it and restore focus).
    pub from_popup: bool,
    /// It is made in a group's list (Ditto: `m_pastedFromGroup`): that list's order changes.
    pub from_group: bool,
    /// The paste script picked from Special Paste, by its `guid` (Ditto: `m_pasteScriptGuid`).
    pub script: Option<String>,
}

/// Build what goes on the clipboard.
pub fn build_content(store: &Store, settings: &Settings, req: &PasteRequest) -> Result<ClipContent, String> {
    let tr = Translator::new(&settings.language);
    if req.ids.is_empty() {
        return Err(tr.t("nothing selected").into());
    }
    let contents = req.ids.iter().map(|&id| store.content(id)).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    combine(contents, settings, req)
}

/// The same, of clips that have been read from the history.
pub fn combine(contents: Vec<ClipContent>, settings: &Settings, req: &PasteRequest) -> Result<ClipContent, String> {
    match req.special {
        // Nothing of the clips is in it.
        Some(SpecialPaste::NewGuid) => Ok(SpecialPaste::NewGuid.apply(ClipContent::new())),
        Some(special) => together(contents, settings, req).map(|content| special.apply(content)),
        None => together(contents, settings, req),
    }
}

fn together(mut contents: Vec<ClipContent>, settings: &Settings, req: &PasteRequest) -> Result<ClipContent, String> {
    let tr = Translator::new(&settings.language);
    crate::clip_tools::put_back_files(&mut contents, req);
    if let Some(direction) = req.combine_images {
        let pngs: Vec<&[u8]> = contents.iter().filter_map(ClipContent::png).collect();
        if pngs.is_empty() {
            return Err(tr.t("none of the selected clips is an image").into());
        }
        let png = imaging::combine_png(&pngs, direction == Combine::Horizontal).map_err(|e| e.to_string())?;
        return Ok(ClipContent::from_png(png));
    }

    if contents.len() == 1 && !req.plain_text && req.transform.is_none() {
        return Ok(contents.remove(0));
    }

    // Multi-paste: Ditto pastes bottom-up (oldest first) by default.
    if settings.multi_paste_reverse {
        contents.reverse();
    }
    if contents.len() > 1 && req.transform.is_none() && !req.plain_text {
        let merged = ditto_core::multi_paste::join(&contents, &transform::expand_separator(&settings.multi_paste_separator));
        if !merged.is_empty() {
            return Ok(merged);
        }
    }
    let texts: Vec<String> = contents.iter().filter_map(ClipContent::plain_text).collect();
    if texts.is_empty() {
        return Err(tr.t("the selected clips have no text").into());
    }
    let mut text = texts.join(&transform::expand_separator(&settings.multi_paste_separator));
    if let Some(t) = req.transform {
        text = t.apply_with(&text, &settings.copy_paste.slugify_separator);
    }
    Ok(ClipContent::from_text(text))
}

pub fn paste(app: &AppHandle, req: PasteRequest) -> Result<(), String> {
    log::debug!("paste request: {req:?}");
    let st = state(app);
    let settings = st.settings();
    // Copied files that are on another computer are fetched first. The paste goes on from there.
    if crate::remote_files::fetch_first(app, &req)? {
        return Ok(());
    }
    let content = build_content(&st.store(), &settings, &req)?;
    put_on_clipboard(app, &settings, &req, content)?;

    let target = if req.from_popup { st.lock_previous_window().clone() } else { None };
    if req.from_popup {
        crate::window_look::pasted(app);
    }
    if req.send_paste.unwrap_or(settings.paste_after_selection) {
        send_paste_to(app, target, settings.paste_delay_ms);
    }
    Ok(())
}

/// Whether the clips of a paste move to the top of the list.
fn moves_to_top(settings: &Settings, req: &PasteRequest) -> bool {
    req.move_to_top.unwrap_or(settings.move_to_top_on_paste && !req.keep_order)
}

/// The paste as far as the clipboard and the history are concerned.
pub fn put_on_clipboard(app: &AppHandle, settings: &Settings, req: &PasteRequest, content: ClipContent) -> Result<(), String> {
    let st = state(app);
    // As in Ditto, a paste script sees the clip last, after any other Special Paste change.
    let content = crate::scripts::on_paste(app, settings, req.script.as_deref(), content)?;
    crate::copy_paste::write(settings, req.ids.len(), &content)?;
    {
        let mut store = st.store();
        let move_to_top = moves_to_top(settings, req);
        if let Err(e) = store.mark_pasted(&req.ids, move_to_top, req.from_group) {
            log::warn!("could not update the clips {:?}: {e}", req.ids);
        }
    }
    emit_clips_changed(app);
    Ok(())
}

/// Whether keystrokes can be sent to other apps. If not (macOS without the Accessibility
/// permission), the permission is asked for once per session and `false` is returned.
pub fn can_send_keystrokes(app: &AppHandle) -> bool {
    if input::can_send_keystrokes(false) {
        return true;
    }
    if !state(app).accessibility_prompted.swap(true, Ordering::SeqCst) {
        input::can_send_keystrokes(true);
    }
    log::warn!("sending keystrokes needs the Accessibility permission (System Settings → Privacy & Security)");
    false
}

/// Give focus back to `target` (if any) and send the paste keystroke.
///
/// The waiting happens on a helper thread, but focus changes and the keystroke itself are
/// dispatched to the main thread: on macOS, enigo resolves the layout-dependent key code
/// through the Text Input Sources API, which traps when called off the main queue.
pub fn send_paste_to(app: &AppHandle, target: Option<ForeignWindow>, delay_ms: u64) {
    // Without it the clip is on the clipboard all the same, to be pasted by hand.
    if !can_send_keystrokes(app) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let focus_app = app.clone();
        let focus_target = target.clone();
        let refocus = app.run_on_main_thread(move || {
            let activated = focus_target.as_ref().is_some_and(focus::activate);
            log::debug!("gave focus back to {:?}: {activated}", focus_target.as_ref().map(|t| &t.app_name));
            #[cfg(target_os = "macos")]
            if !activated {
                // Hiding the app hands activation back to the previously active app.
                let _ = focus_app.hide();
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (activated, &focus_app);
        });
        if let Err(e) = refocus {
            log::warn!("could not restore focus: {e}");
        }
        // Activation is asynchronous; do not type into whatever happens to be in front.
        if let Some(t) = &target {
            if !focus::wait_until_foreground(t, Duration::from_millis(800)) {
                log::debug!("{:?} did not come to the front in time", t.app_name);
            }
        }
        if !input::wait_for_modifiers_released(Duration::from_millis(1500)) {
            log::debug!("modifier keys still held; pasting anyway");
        }
        std::thread::sleep(Duration::from_millis(delay_ms));
        // Some programs have keystrokes of their own.
        let program = target.and_then(|t| t.app_name).or_else(focus::foreground_app_name);
        if let Err(e) = crate::copy_paste::send(&app, BufferAction::Paste, program.as_deref()) {
            log::warn!("could not send the paste keystroke: {e}");
        }
    });
}

/// "Text Only Paste" global hotkey: paste the current clipboard as plain text.
pub fn paste_clipboard_as_plain_text(app: &AppHandle) {
    let settings = state(app).settings();
    let opts = ReadOptions { images: false, respect_privacy_markers: false, include_own_writes: true, ..ReadOptions::default() };
    let text = match clipboard::read(&opts) {
        Ok(ReadOutcome::Content(c)) => c.plain_text(),
        _ => None,
    };
    let Some(text) = text else { return };
    if let Err(e) = clipboard::write(&ClipContent::from_text(text)) {
        log::warn!("text-only paste failed: {e}");
        return;
    }
    send_paste_to(app, None, settings.paste_delay_ms);
}

#[cfg(test)]
mod tests {
    use ditto_core::formats;
    use ditto_core::store::AddOptions;

    use super::*;

    fn setup() -> (Store, Vec<i64>) {
        let mut store = Store::open_in_memory().unwrap();
        let ids = ["first", "second", "third"]
            .iter()
            .map(|t| store.add_clip(&ClipContent::from_text(*t), &AddOptions::default()).unwrap().id())
            .collect::<Vec<_>>();
        (store, ids)
    }

    #[test]
    fn single_clip_keeps_all_formats() {
        let mut store = Store::open_in_memory().unwrap();
        let rich = ClipContent::from_text("hi").with(formats::HTML, b"<b>hi</b>".to_vec());
        let id = store.add_clip(&rich, &AddOptions::default()).unwrap().id();
        let s = Settings::default();
        let req = PasteRequest { ids: vec![id], ..Default::default() };
        assert_eq!(build_content(&store, &s, &req).unwrap(), rich);
        let plain = PasteRequest { ids: vec![id], plain_text: true, ..Default::default() };
        assert_eq!(build_content(&store, &s, &plain).unwrap(), ClipContent::from_text("hi"));
    }

    #[test]
    fn multi_paste_order_separator_and_transform() {
        let (store, ids) = setup();
        let mut s = Settings::default();
        // UI order is newest first: third, second, first.
        let ui_order = vec![ids[2], ids[1], ids[0]];
        let req = PasteRequest { ids: ui_order.clone(), ..Default::default() };
        let nl = transform::LINE_ENDING;
        assert_eq!(build_content(&store, &s, &req).unwrap().text().unwrap(), format!("first{nl}second{nl}third"));
        s.multi_paste_reverse = false;
        s.multi_paste_separator = ", ".into();
        assert_eq!(build_content(&store, &s, &req).unwrap().text().unwrap(), "third, second, first");
        let upper = PasteRequest { ids: ui_order, transform: Some(TextTransform::UpperCase), ..Default::default() };
        assert_eq!(build_content(&store, &s, &upper).unwrap().text().unwrap(), "THIRD, SECOND, FIRST");
        assert!(build_content(&store, &s, &PasteRequest::default()).is_err());
    }

    #[test]
    fn a_slug_is_made_with_the_separator_of_the_options() {
        let (store, ids) = setup();
        let mut s = Settings::default();
        let slug = PasteRequest { ids: vec![ids[1], ids[0]], transform: Some(TextTransform::Slugify), ..Default::default() };
        assert_eq!(build_content(&store, &s, &slug).unwrap().text().unwrap(), "first-second");
        s.copy_paste.slugify_separator = "_".into();
        assert_eq!(build_content(&store, &s, &slug).unwrap().text().unwrap(), "first_second");
    }

    #[test]
    fn a_new_guid_is_pasted_whatever_is_selected_and_a_picture_for_its_path() {
        let mut store = Store::open_in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("picture.png");
        let picture = include_bytes!("../../crates/ditto-platform/tests/fixtures/ocr-sample.png").to_vec();
        std::fs::write(&path, &picture).unwrap();
        let mut add = |content: ClipContent| store.add_clip(&content, &AddOptions::default()).unwrap().id();
        let named = add(ClipContent::from_text(path.display().to_string()));
        let text = add(ClipContent::from_text("just text"));
        let image = add(ClipContent::from_png(picture.clone()));
        let other = add(ClipContent::from_png(imaging::combine_png(&[&picture, &picture], true).unwrap()));
        let s = Settings::default();
        let paste = |ids: &[i64], special| build_content(&store, &s, &PasteRequest { ids: ids.to_vec(), special: Some(special), ..Default::default() });
        for ids in [&[text][..], &[image], &[text, named], &[image, other]] {
            let guid = paste(ids, SpecialPaste::NewGuid).unwrap();
            assert_eq!((guid.format_names(), guid.text().unwrap().len()), (vec!["text".to_string()], 36), "{ids:?}");
        }
        assert!(paste(&[], SpecialPaste::NewGuid).is_err(), "Ditto wants a clip to be selected");
        assert_ne!(paste(&[text], SpecialPaste::NewGuid).unwrap(), paste(&[text], SpecialPaste::NewGuid).unwrap());
        assert_eq!(paste(&[named], SpecialPaste::AsImage).unwrap(), ClipContent::from_png(picture.clone()));
        assert_eq!(paste(&[text], SpecialPaste::AsImage).unwrap(), ClipContent::from_text("just text"));
        assert_eq!(paste(&[image], SpecialPaste::AsImage).unwrap(), ClipContent::from_png(picture));
        // Two texts are no path and are pasted as two texts.
        assert!(paste(&[text, named], SpecialPaste::AsImage).unwrap().text().unwrap().ends_with("just text"));
    }

    #[test]
    fn ctrl_c_has_an_option_of_its_own_for_the_order() {
        let moves = |on_paste, req: &PasteRequest| moves_to_top(&Settings { move_to_top_on_paste: on_paste, ..Settings::default() }, req);
        assert!(moves(true, &PasteRequest::default()) && !moves(false, &PasteRequest::default()));
        assert!(!moves(true, &PasteRequest { keep_order: true, ..Default::default() }));
        for on_paste in [false, true] {
            assert!(moves(on_paste, &PasteRequest { move_to_top: Some(true), ..Default::default() }));
            assert!(!moves(on_paste, &PasteRequest { move_to_top: Some(false), ..Default::default() }));
        }
        // What the window sends has neither of the two.
        let sent: PasteRequest = serde_json::from_str(r#"{"ids": [1], "special": null, "keep_order": false}"#).unwrap();
        assert_eq!((sent.special, sent.move_to_top), (None, None));
        let guid: PasteRequest = serde_json::from_str(r#"{"ids": [1], "special": "new_guid"}"#).unwrap();
        assert_eq!(guid.special, Some(SpecialPaste::NewGuid));
    }

    #[test]
    fn file_lists_are_merged() {
        let mut store = Store::open_in_memory().unwrap();
        let a = store.add_clip(&ClipContent::from_files(&["/a".into()]), &AddOptions::default()).unwrap().id();
        let b = store.add_clip(&ClipContent::from_files(&["/b".into(), "/c".into()]), &AddOptions::default()).unwrap().id();
        let merged = build_content(&store, &Settings::default(), &PasteRequest { ids: vec![b, a], ..Default::default() }).unwrap();
        assert_eq!(merged.files(), vec!["/a", "/b", "/c"]);
    }
}
