//! Whole flows of the copy buffers against the real history (a `Store`), with the clipboard, the
//! active app and the clock faked.
//!
//! The capture loop of the app is played here by [`World::capture`]: what an app copies is saved
//! like any other copy, and what Ditto-RS wrote itself, or what an app marked as private, is not.
//! Time is simulated: an app takes a moment to copy, and the capture loop looks at a changed
//! clipboard a little later still, as the real one does.
#![cfg(feature = "store")]

use ditto_core::copy_buffer::{
    BufferAction, COPY_TIMEOUT_MS, CopyBufferSettings, CopyBuffers, CopyStart, Host, HostResult, PasteStart, SavedClipboard, TimerEvent,
};
use ditto_core::model::{ClipContent, ClipFormat, ClipKind, formats};
use ditto_core::store::{AddOptions, AddOutcome, ListQuery, Store};

const CONCEALED: &str = "org.nspasteboard.ConcealedType";
/// How long after a change the capture loop reads the clipboard (on macOS: up to 250 ms for
/// the watcher to notice, then 120 ms for the copy to settle).
const CAPTURE_DELAY: u64 = 370;

struct World {
    store: Store,
    buffers: CopyBuffers,
    options: CopyBufferSettings,
    now: u64,
    clipboard: SavedClipboard,
    /// What is on the clipboard was put there by Ditto-RS (the marker the capture loop checks).
    own_write: bool,
    /// When the clipboard last changed, if the capture loop has not looked since.
    changed_at: Option<u64>,
    /// What the active app has selected, and whether it marks its copies as private.
    selection: Option<ClipContent>,
    app_is_password_manager: bool,
    /// How long the active app takes to put a copy on the clipboard, and a copy on its way.
    app_delay: u64,
    copy_on_its_way: Option<(u64, SavedClipboard)>,
    /// What the active app received with each paste keystroke.
    pasted: Vec<ClipContent>,
    shift: bool,
    sounds: usize,
    /// "Connect To Clipboard" switched off.
    capture_paused: bool,
    /// "Supported types": images are saved.
    capture_images: bool,
}

impl World {
    fn new(store: Store) -> Self {
        World {
            store,
            buffers: CopyBuffers::new(),
            options: CopyBufferSettings::default(),
            now: 0,
            clipboard: SavedClipboard::default(),
            own_write: false,
            changed_at: None,
            selection: None,
            app_is_password_manager: false,
            app_delay: 10,
            copy_on_its_way: None,
            pasted: Vec::new(),
            shift: false,
            sounds: 0,
            capture_paused: false,
            capture_images: true,
        }
    }

    fn in_memory() -> Self {
        Self::new(Store::open_in_memory().unwrap())
    }

    /// The user copies `text` the ordinary way: it is on the clipboard and in the history.
    fn user_copies(&mut self, text: &str) -> i64 {
        self.app_puts_on_clipboard(SavedClipboard { content: ClipContent::from_text(text), privacy_markers: Vec::new() });
        self.capture().expect("an ordinary copy is saved")
    }

    fn app_puts_on_clipboard(&mut self, what: SavedClipboard) {
        self.clipboard = what;
        self.own_write = false;
        self.changed_at = Some(self.now);
    }

    /// The app's capture loop (capture.rs): look at a changed clipboard and save it, unless it
    /// is our own write, private, or capture is switched off. Returns the saved clip.
    fn capture(&mut self) -> Option<i64> {
        self.changed_at.take()?;
        if self.capture_paused || self.own_write || !self.clipboard.privacy_markers.is_empty() {
            return None;
        }
        let mut content = self.clipboard.content.clone();
        // Every format while a buffer is waiting for its copy; otherwise what the options allow.
        if !self.buffers.copy_active() && !self.capture_images {
            content.remove(formats::PNG);
        }
        if content.is_empty() {
            return None;
        }
        let id = self.store.add_clip(&content, &AddOptions::default()).unwrap().id();
        if self.buffers.copy_active() {
            let options = self.options.clone();
            let mut buffers = std::mem::take(&mut self.buffers);
            buffers.clip_saved(self, id, &options);
            self.buffers = buffers;
        }
        Some(id)
    }

    fn press(&mut self, buffer: usize, action: BufferAction) -> Pressed {
        let options = self.options.clone();
        let mut buffers = std::mem::take(&mut self.buffers);
        let pressed = match action {
            BufferAction::Paste => Pressed::Paste(buffers.paste(self, buffer, &options)),
            _ => Pressed::Copy(buffers.start_copy(self, buffer, action == BufferAction::Cut)),
        };
        self.buffers = buffers;
        pressed
    }

    /// Let `ms` pass. Whatever falls due on the way happens in order: the app's copy reaching
    /// the clipboard, the capture loop reading it, and the copy buffers' timers.
    fn wait(&mut self, ms: u64) -> Vec<TimerEvent> {
        let until = self.now + ms;
        let mut events = Vec::new();
        loop {
            let lands = self.copy_on_its_way.as_ref().map(|(at, _)| *at);
            let captured = self.changed_at.map(|at| at + CAPTURE_DELAY);
            let timer = self.buffers.next_deadline();
            let Some(next) = [lands, captured, timer].into_iter().flatten().min().filter(|at| *at <= until) else {
                self.now = until;
                return events;
            };
            self.now = next.max(self.now);
            if lands == Some(next) {
                let (_, copy) = self.copy_on_its_way.take().unwrap();
                self.app_puts_on_clipboard(copy);
            } else if timer == Some(next) {
                let mut buffers = std::mem::take(&mut self.buffers);
                events.extend(buffers.tick(self));
                self.buffers = buffers;
            } else {
                self.capture();
            }
        }
    }

    fn history(&self) -> Vec<String> {
        self.store.list(&ListQuery { include_grouped: true, limit: 100, ..Default::default() }).unwrap().items.into_iter().map(|c| c.description).collect()
    }

    fn clipboard_text(&self) -> Option<&str> {
        self.clipboard.content.text()
    }
}

#[derive(Debug, PartialEq)]
enum Pressed {
    Copy(CopyStart),
    Paste(PasteStart),
}

impl Host for World {
    fn now_ms(&mut self) -> u64 {
        self.now
    }

    fn save_clipboard(&mut self) -> HostResult<SavedClipboard> {
        Ok(self.clipboard.clone())
    }

    fn restore_clipboard(&mut self, saved: &SavedClipboard) -> HostResult<()> {
        self.clipboard = saved.clone();
        self.own_write = true;
        self.changed_at = Some(self.now);
        Ok(())
    }

    fn write_clipboard(&mut self, content: &ClipContent) -> HostResult<()> {
        self.clipboard = SavedClipboard { content: content.clone(), privacy_markers: Vec::new() };
        self.own_write = true;
        self.changed_at = Some(self.now);
        Ok(())
    }

    fn send_keystroke(&mut self, keystroke: BufferAction) -> HostResult<()> {
        // The hot key's modifiers are released first, which takes a moment.
        self.now += 150;
        match keystroke {
            BufferAction::Paste => self.pasted.push(self.clipboard.content.clone()),
            BufferAction::Copy | BufferAction::Cut => {
                let selection = if keystroke == BufferAction::Cut { self.selection.take() } else { self.selection.clone() };
                if let Some(content) = selection {
                    let privacy_markers =
                        if self.app_is_password_manager { vec![ClipFormat { name: CONCEALED.into(), data: Vec::new() }] } else { Vec::new() };
                    self.copy_on_its_way = Some((self.now + self.app_delay, SavedClipboard { content, privacy_markers }));
                }
            }
        }
        Ok(())
    }

    fn shift_is_down(&mut self) -> bool {
        self.shift
    }

    fn buffer_clip(&mut self, buffer: usize) -> HostResult<Option<(i64, ClipContent)>> {
        let Some(id) = self.store.copy_buffer_clip(buffer).map_err(|e| e.to_string())? else { return Ok(None) };
        Ok(Some((id, self.store.content(id).map_err(|e| e.to_string())?)))
    }

    fn set_buffer_clip(&mut self, buffer: usize, clip_id: i64) -> HostResult<()> {
        self.store.set_copy_buffer(buffer, clip_id).map_err(|e| e.to_string())
    }

    fn clip_pasted(&mut self, clip_id: i64) {
        self.store.mark_pasted(&[clip_id], true, false).unwrap();
    }

    fn play_sound(&mut self) {
        self.sounds += 1;
    }
}

fn tiny_png() -> Vec<u8> {
    ditto_core::imaging::encode_png(&image::DynamicImage::new_rgb8(3, 2)).unwrap()
}

#[test]
fn copy_into_a_buffer_in_one_app_and_paste_it_in_another() {
    let mut w = World::in_memory();
    w.user_copies("an earlier copy");
    let on_clipboard = w.user_copies("what the user copied last");
    assert_eq!(w.history(), ["what the user copied last", "an earlier copy"]);

    // In the first app: the Copy hot key of buffer 2.
    w.selection = Some(ClipContent::from_text("123 Example Street"));
    assert_eq!(w.press(1, BufferAction::Copy), Pressed::Copy(CopyStart::Waiting));
    assert!(w.buffers.copy_active());
    assert_eq!(w.clipboard_text(), Some("what the user copied last"), "the app has not copied yet");
    assert_eq!(w.wait(100), []);
    assert_eq!(w.clipboard_text(), Some("123 Example Street"), "now it has, and the capture loop has not looked yet");
    assert_eq!(w.store.copy_buffer_clip(1).unwrap(), None);
    // The capture loop reads the copy a little later and saves it like any other.
    assert_eq!(w.wait(300), []);
    let address = w.store.copy_buffer_clip(1).unwrap().expect("buffer 2 is filled");
    assert_eq!(w.store.content(address).unwrap().text(), Some("123 Example Street"));
    assert!(!w.buffers.copy_active());
    // It is an ordinary clip of the history, at the top, as in Ditto.
    assert_eq!(w.history(), ["123 Example Street", "what the user copied last", "an earlier copy"]);
    // The normal clipboard is as it was, and putting it back was not saved as a new clip.
    assert_eq!(w.clipboard_text(), Some("what the user copied last"));
    assert_eq!(w.wait(5000), []);
    assert_eq!(w.store.count().unwrap(), 3);

    // In the second app, later: the Paste hot key of buffer 2.
    w.selection = None;
    assert_eq!(w.press(1, BufferAction::Paste), Pressed::Paste(PasteStart::Pasted { clip_id: address }));
    assert_eq!(w.pasted.len(), 1);
    assert_eq!(w.pasted[0].text(), Some("123 Example Street"));
    assert_eq!(w.clipboard_text(), Some("123 Example Street"), "still there while the app reads it");
    assert_eq!(w.wait(749), []);
    assert_eq!(w.wait(1), [TimerEvent::ClipboardRestored]);
    assert_eq!(w.clipboard_text(), Some("what the user copied last"));
    // Neither the buffer's clip on the clipboard nor the restore became a new clip.
    assert_eq!(w.store.count().unwrap(), 3);
    assert_eq!(w.history()[0], "123 Example Street", "the pasted clip is at the top, like any pasted clip");
    assert_eq!(w.store.stats().unwrap().total_pastes, 1);

    // The user's own clip is untouched and still pastes as before.
    assert_eq!(w.store.content(on_clipboard).unwrap().text(), Some("what the user copied last"));
    // And the buffer pastes again.
    assert!(matches!(w.press(1, BufferAction::Paste), Pressed::Paste(PasteStart::Pasted { .. })));
    assert_eq!(w.pasted.len(), 2);
}

#[test]
fn cut_moves_text_from_one_app_to_another_through_a_buffer() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    w.selection = Some(ClipContent::from_text("a paragraph"));
    assert_eq!(w.press(0, BufferAction::Cut), Pressed::Copy(CopyStart::Waiting));
    assert_eq!(w.selection, None, "the paragraph left the first app");
    w.wait(400);
    assert_eq!(w.clipboard_text(), Some("on the clipboard"));
    w.press(0, BufferAction::Paste);
    assert_eq!(w.pasted[0].text(), Some("a paragraph"));
    w.wait(750);
    assert_eq!(w.clipboard_text(), Some("on the clipboard"));
}

#[test]
fn the_buffers_are_independent_of_each_other() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    for (buffer, text) in ["one", "two", "three", "four", "five"].into_iter().enumerate() {
        w.selection = Some(ClipContent::from_text(text));
        assert_eq!(w.press(buffer, BufferAction::Copy), Pressed::Copy(CopyStart::Waiting));
        w.wait(400);
    }
    assert_eq!(w.store.copy_buffers().unwrap().len(), 5);
    assert_eq!(w.clipboard_text(), Some("on the clipboard"));
    for buffer in [3, 0, 4, 1, 2] {
        w.press(buffer, BufferAction::Paste);
        w.wait(750);
    }
    let pasted: Vec<_> = w.pasted.iter().map(|c| c.text().unwrap()).collect();
    assert_eq!(pasted, ["four", "one", "five", "two", "three"]);
    assert_eq!(w.clipboard_text(), Some("on the clipboard"));
    assert_eq!(w.store.count().unwrap(), 6);
}

#[test]
fn nothing_copied_in_time_leaves_the_clipboard_and_the_history_alone() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    // Nothing is selected in the active app.
    assert_eq!(w.press(2, BufferAction::Copy), Pressed::Copy(CopyStart::Waiting));
    assert_eq!(w.wait(COPY_TIMEOUT_MS - 1), []);
    assert_eq!(w.wait(1), [TimerEvent::CopyTimedOut { buffer: 2 }]);
    assert_eq!(w.clipboard_text(), Some("on the clipboard"));
    assert!(!w.own_write, "the clipboard was never written to");
    assert_eq!(w.store.count().unwrap(), 1);
    assert_eq!(w.store.copy_buffers().unwrap(), []);
    // A copy made after that is an ordinary copy.
    w.user_copies("later");
    assert_eq!(w.store.copy_buffers().unwrap(), []);
    assert_eq!(w.clipboard_text(), Some("later"));
}

#[test]
fn a_copy_that_is_read_after_the_time_limit_is_an_ordinary_copy() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    // A slow app: its copy reaches the clipboard 1.3 s after the keystroke and is read 370 ms
    // after that, which is past the 1.5 s the buffer waits.
    w.app_delay = 1300;
    w.selection = Some(ClipContent::from_text("too late"));
    w.press(0, BufferAction::Copy);
    assert_eq!(w.wait(COPY_TIMEOUT_MS), [TimerEvent::CopyTimedOut { buffer: 0 }]);
    assert_eq!(w.store.count().unwrap(), 1);
    assert_eq!(w.wait(1000), []);
    // It is saved like any other copy, it is not in the buffer, and the clipboard keeps it.
    assert_eq!(w.history(), ["too late", "on the clipboard"]);
    assert_eq!(w.store.copy_buffers().unwrap(), []);
    assert_eq!(w.clipboard_text(), Some("too late"));
    assert!(!w.own_write, "nothing was put back");

    // A little faster and it is read just in time.
    w.app_delay = 1100;
    w.selection = Some(ClipContent::from_text("just in time"));
    w.press(0, BufferAction::Copy);
    assert_eq!(w.wait(COPY_TIMEOUT_MS), []);
    assert!(w.store.copy_buffer_clip(0).unwrap().is_some());
    assert_eq!(w.clipboard_text(), Some("too late"), "the clipboard from before this copy is back");
}

#[test]
fn a_copy_of_something_already_in_the_history_points_the_buffer_at_that_clip() {
    let mut w = World::in_memory();
    let existing = w.user_copies("already saved");
    w.user_copies("on the clipboard");
    w.selection = Some(ClipContent::from_text("already saved"));
    w.press(0, BufferAction::Copy);
    w.wait(400);
    assert_eq!(w.store.copy_buffer_clip(0).unwrap(), Some(existing));
    assert_eq!(w.store.count().unwrap(), 2, "no second copy of it");
    assert_eq!(w.history()[0], "already saved", "moved to the top, as a repeated copy is");
    assert_eq!(w.clipboard_text(), Some("on the clipboard"));
}

#[test]
fn deleting_the_clip_empties_the_buffer() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    w.selection = Some(ClipContent::from_text("short-lived"));
    w.press(0, BufferAction::Copy);
    w.wait(400);
    let clip = w.store.copy_buffer_clip(0).unwrap().unwrap();
    w.store.delete_clips(&[clip]).unwrap();
    assert_eq!(w.press(0, BufferAction::Paste), Pressed::Paste(PasteStart::Empty));
    assert!(w.pasted.is_empty(), "no keystroke was sent");
    assert_eq!(w.clipboard_text(), Some("on the clipboard"));
    assert!(!w.buffers.paste_pending());
    // Filling it again works.
    w.selection = Some(ClipContent::from_text("new"));
    w.press(0, BufferAction::Copy);
    w.wait(400);
    assert!(matches!(w.press(0, BufferAction::Paste), Pressed::Paste(PasteStart::Pasted { .. })));
    assert_eq!(w.pasted[0].text(), Some("new"));
}

#[test]
fn auto_delete_can_empty_a_buffer_as_in_ditto() {
    let mut w = World::in_memory();
    w.selection = Some(ClipContent::from_text("kept in a buffer, not for ever"));
    w.press(0, BufferAction::Copy);
    w.wait(400);
    assert!(w.store.copy_buffer_clip(0).unwrap().is_some());
    for i in 0..5 {
        w.user_copies(&format!("newer {i}"));
    }
    // "Maximum number of saved copies": 3.
    w.store.enforce_retention(Some(3), None).unwrap();
    assert_eq!(w.store.copy_buffer_clip(0).unwrap(), None);
    assert_eq!(w.press(0, BufferAction::Paste), Pressed::Paste(PasteStart::Empty));
    assert!(w.pasted.is_empty());
}

#[test]
fn a_buffer_is_still_filled_after_the_app_is_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.db");
    {
        let mut w = World::new(Store::open(&path).unwrap());
        w.user_copies("on the clipboard");
        w.selection = Some(ClipContent::from_text("kept across a restart"));
        w.press(4, BufferAction::Copy);
        w.wait(400);
    }
    // A new process: a new state machine, the same history.
    let mut w = World::new(Store::open(&path).unwrap());
    w.clipboard.content = ClipContent::from_text("another day's clipboard");
    assert!(matches!(w.press(4, BufferAction::Paste), Pressed::Paste(PasteStart::Pasted { .. })));
    assert_eq!(w.pasted[0].text(), Some("kept across a restart"));
    w.wait(750);
    assert_eq!(w.clipboard_text(), Some("another day's clipboard"));
}

#[test]
fn a_password_on_the_clipboard_comes_back_private_and_is_never_saved() {
    let mut w = World::in_memory();
    // A password manager put a password on the clipboard and marked it as private.
    let secret =
        SavedClipboard { content: ClipContent::from_text("hunter2"), privacy_markers: vec![ClipFormat { name: CONCEALED.into(), data: Vec::new() }] };
    w.app_puts_on_clipboard(secret.clone());
    assert_eq!(w.capture(), None, "the capture loop skips it");

    w.selection = Some(ClipContent::from_text("a user name"));
    w.press(0, BufferAction::Copy);
    w.wait(400);
    // The password is back, still marked, and the restore did not put it in the history.
    assert_eq!(w.clipboard, secret);
    w.wait(5000);
    assert_eq!(w.history(), ["a user name"]);

    // The same after pasting the buffer.
    w.press(0, BufferAction::Paste);
    assert_eq!(w.wait(750), [TimerEvent::ClipboardRestored]);
    assert_eq!(w.clipboard, secret);
    w.wait(5000);
    assert_eq!(w.history(), ["a user name"]);
}

#[test]
fn a_private_copy_does_not_go_into_a_buffer_or_the_history() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    // The Copy hot key is pressed in a password manager, which marks what it copies.
    w.app_is_password_manager = true;
    w.selection = Some(ClipContent::from_text("hunter2"));
    assert_eq!(w.press(0, BufferAction::Copy), Pressed::Copy(CopyStart::Waiting));
    assert_eq!(w.wait(COPY_TIMEOUT_MS), [TimerEvent::CopyTimedOut { buffer: 0 }]);
    assert_eq!(w.history(), ["on the clipboard"]);
    assert_eq!(w.store.copy_buffers().unwrap(), []);
    // As after an ordinary copy there, the password is on the clipboard, still marked.
    assert_eq!(w.clipboard_text(), Some("hunter2"));
    assert_eq!(w.clipboard.privacy_markers.len(), 1);
}

#[test]
fn nothing_is_saved_while_capture_is_switched_off() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    w.capture_paused = true;
    w.selection = Some(ClipContent::from_text("not saved"));
    w.press(0, BufferAction::Copy);
    assert_eq!(w.wait(COPY_TIMEOUT_MS), [TimerEvent::CopyTimedOut { buffer: 0 }]);
    assert_eq!(w.store.count().unwrap(), 1);
    assert_eq!(w.store.copy_buffers().unwrap(), []);
    // A buffer that was filled before still pastes.
    w.capture_paused = false;
    w.selection = Some(ClipContent::from_text("saved"));
    w.press(1, BufferAction::Copy);
    w.wait(400);
    w.capture_paused = true;
    assert!(matches!(w.press(1, BufferAction::Paste), Pressed::Paste(PasteStart::Pasted { .. })));
    assert_eq!(w.pasted[0].text(), Some("saved"));
}

#[test]
fn an_image_goes_into_a_buffer_with_every_format_even_when_images_are_not_saved() {
    let mut w = World::in_memory();
    w.capture_images = false;
    let picture = ClipContent::from_png(tiny_png()).with(formats::HTML, b"<img src=\"cat.png\">".to_vec());

    // An ordinary copy of it is saved without the image.
    w.app_puts_on_clipboard(SavedClipboard { content: picture.clone(), privacy_markers: Vec::new() });
    let ordinary = w.capture().unwrap();
    assert!(!w.store.content(ordinary).unwrap().has(formats::PNG));

    // Into a buffer it goes whole, "so when we paste this it will paste just like Ctrl-V".
    w.selection = Some(picture.clone());
    w.press(0, BufferAction::Copy);
    w.wait(400);
    let clip = w.store.copy_buffer_clip(0).unwrap().unwrap();
    assert_ne!(clip, ordinary);
    assert_eq!(w.store.content(clip).unwrap(), picture);
    assert_eq!(w.store.summary(clip).unwrap().kind, ClipKind::Image);
    // The clipboard that held a picture came back with the picture.
    assert_eq!(w.clipboard.content, picture);

    w.clipboard.content = ClipContent::from_files(&["/Users/alex/report.pdf".into()]);
    w.press(0, BufferAction::Paste);
    assert_eq!(w.pasted[0], picture);
    w.wait(750);
    assert_eq!(w.clipboard.content.files(), ["/Users/alex/report.pdf"], "and one that held files comes back with the files");
}

#[test]
fn shift_keeps_the_buffer_on_the_clipboard_and_it_is_still_not_saved_again() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    w.selection = Some(ClipContent::from_text("in the buffer"));
    w.press(0, BufferAction::Copy);
    w.wait(400);
    w.press(0, BufferAction::Paste);
    w.shift = true;
    assert_eq!(w.wait(750), [TimerEvent::ClipboardKept]);
    w.shift = false;
    assert_eq!(w.wait(5000), []);
    assert_eq!(w.clipboard_text(), Some("in the buffer"));
    assert_eq!(w.store.count().unwrap(), 2);
    // It is the user's clipboard now: the next buffer copy puts it back, not the older one.
    w.selection = Some(ClipContent::from_text("something else"));
    w.press(1, BufferAction::Copy);
    w.wait(400);
    assert_eq!(w.clipboard_text(), Some("in the buffer"));
}

#[test]
fn a_double_press_of_paste_pastes_once() {
    let mut w = World::in_memory();
    w.user_copies("on the clipboard");
    w.selection = Some(ClipContent::from_text("in the buffer"));
    w.press(0, BufferAction::Copy);
    w.wait(400);
    assert!(matches!(w.press(0, BufferAction::Paste), Pressed::Paste(PasteStart::Pasted { .. })));
    assert_eq!(w.press(0, BufferAction::Paste), Pressed::Paste(PasteStart::TooSoon));
    w.wait(300);
    assert_eq!(w.press(0, BufferAction::Paste), Pressed::Paste(PasteStart::TooSoon));
    assert_eq!(w.pasted.len(), 1);
    assert_eq!(w.wait(450), [TimerEvent::ClipboardRestored]);
    assert_eq!(w.clipboard_text(), Some("on the clipboard"), "not the buffer's clip, which a second paste would have remembered");
    assert!(matches!(w.press(0, BufferAction::Paste), Pressed::Paste(PasteStart::Pasted { .. })));
}

#[test]
fn the_sound_plays_when_the_copy_has_arrived() {
    let mut w = World::in_memory();
    w.options.buffers[1].play_sound_on_copy = true;
    w.selection = Some(ClipContent::from_text("ding"));
    w.press(1, BufferAction::Copy);
    assert_eq!(w.sounds, 0);
    w.wait(400);
    assert_eq!(w.sounds, 1);
    w.press(0, BufferAction::Copy);
    w.wait(400);
    assert_eq!(w.sounds, 1, "buffer 1 is silent");
    w.press(1, BufferAction::Paste);
    w.wait(750);
    assert_eq!(w.sounds, 1);
    // Outcome of the copy that filled a silent buffer, for completeness.
    assert_eq!(w.store.add_clip(&ClipContent::from_text("ding"), &AddOptions::default()).unwrap(), AddOutcome::Duplicate(w.store.copy_buffer_clip(1).unwrap().unwrap()));
}
