//! Copy buffers: extra clipboards, each with its own Copy, Paste and Cut hot key, that leave the
//! normal clipboard as it was (Ditto: `CDittoCopyBuffer` in DittoCopyBuffer.cpp, the "Copy
//! Buffers" options page and the `CopyBuffers` table).
//!
//! * **Copy and Cut** (Ditto `StartCopy`): remember what is on the clipboard, send the copy or
//!   cut keystroke to the active app and wait. When the resulting copy has been saved to the
//!   history within [`COPY_TIMEOUT_MS`] (Ditto `EndCopy`), the remembered clipboard is put back
//!   and the new clip is tied to the buffer. If nothing is copied in time, the attempt is
//!   forgotten and the clipboard is left alone.
//! * **Paste** (Ditto `PastCopyBuffer`): remember the clipboard, put the buffer's clip on it,
//!   send the paste keystroke and put the remembered clipboard back after
//!   [`CopyBufferSettings::restore_delay_ms`], unless Shift is held at that moment: then the
//!   buffer's clip stays on the clipboard. A second paste is refused until the first one has
//!   put the clipboard back.
//!
//! [`CopyBuffers`] is the state machine. It never touches the system itself: the clipboard, the
//! keystrokes, the clock and the history are reached through [`Host`], so every path is tested
//! with a fake. Nothing here waits or sleeps: the caller asks [`CopyBuffers::next_deadline`]
//! when [`CopyBuffers::tick`] is due.
//!
//! The clip a buffer holds is an ordinary clip of the history (it shows in the list like any
//! other copy, as in Ditto) and is remembered in the `copy_buffers` table.

use serde::{Deserialize, Serialize};

use crate::model::{ClipContent, ClipFormat};

/// How many copy buffers there are (Ditto's Copy Buffers page: "Copy Buffer 1" to "Copy Buffer 5").
pub const BUFFER_COUNT: usize = 5;
/// In the quick-paste window, the Copy hot key of this many buffers puts the selected clip in
/// the buffer. Ditto wires up the first three only (`COPY_BUFFER_HOT_KEY_1_ID` to `_3_ID` in
/// QListCtrl.cpp), left from when it had three buffers.
pub const LIST_BUFFERS: usize = 3;
/// How long a Copy or Cut waits for the copy to arrive, in milliseconds (Ditto
/// `StartCopyTimer`: `WaitForSingleObject(…, 1500)`).
pub const COPY_TIMEOUT_MS: u64 = 1500;
/// Ditto `RestoreClipboardDelay`: "Clipboard restore delay after copy buffer sent paste (ms,
/// default: 750)".
pub const DEFAULT_RESTORE_DELAY_MS: u64 = 750;
/// Largest restore delay kept by [`CopyBufferSettings::normalize`]. While the clipboard is
/// waiting to be put back no buffer can be pasted, so a mistyped delay must not last for ever.
pub const MAX_RESTORE_DELAY_MS: u64 = 60_000;

// ---- options ---------------------------------------------------------------------------------

/// A copy buffer's three hot keys, and the keystroke each one sends to the active app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BufferAction {
    Copy,
    Paste,
    Cut,
}

impl BufferAction {
    /// In the order of Ditto's page.
    pub const ALL: [BufferAction; 3] = [BufferAction::Copy, BufferAction::Paste, BufferAction::Cut];

    /// Ditto's label on the Copy Buffers page.
    pub fn label(self) -> &'static str {
        match self {
            BufferAction::Copy => "Copy",
            BufferAction::Paste => "Paste",
            BufferAction::Cut => "Cut",
        }
    }
}

/// One buffer's options (Ditto: `CCopyBufferItem`, a "Copy Buffer N" box of the page).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyBufferItem {
    /// Global hot key that copies into this buffer (Ditto `CopyBufferCopyHotKey_N`, unset).
    pub copy_hotkey: String,
    /// Global hot key that pastes this buffer (Ditto `CopyBufferPasteHotKey_N`, unset).
    pub paste_hotkey: String,
    /// Global hot key that cuts into this buffer (Ditto `CopyBufferCutHotKey_N`, unset).
    pub cut_hotkey: String,
    /// "Play Sound on Copy" (Ditto `CopyBufferPlaySound_N`, off).
    pub play_sound_on_copy: bool,
}

impl CopyBufferItem {
    pub fn hotkey(&self, action: BufferAction) -> &String {
        match action {
            BufferAction::Copy => &self.copy_hotkey,
            BufferAction::Paste => &self.paste_hotkey,
            BufferAction::Cut => &self.cut_hotkey,
        }
    }
}

/// The `copy_buffers` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyBufferSettings {
    /// Always [`BUFFER_COUNT`] entries after [`CopyBufferSettings::normalize`].
    pub buffers: Vec<CopyBufferItem>,
    /// How long after the paste keystroke the clipboard is put back, in milliseconds (Ditto
    /// `RestoreClipboardDelay` = 750).
    pub restore_delay_ms: u64,
}

impl Default for CopyBufferSettings {
    fn default() -> Self {
        Self { buffers: vec![CopyBufferItem::default(); BUFFER_COUNT], restore_delay_ms: DEFAULT_RESTORE_DELAY_MS }
    }
}

impl CopyBufferSettings {
    /// Bring a hand-edited or older settings file into shape.
    pub fn normalize(&mut self) {
        self.buffers.resize(BUFFER_COUNT, CopyBufferItem::default());
        self.restore_delay_ms = self.restore_delay_ms.min(MAX_RESTORE_DELAY_MS);
    }

    /// Every hot key of every buffer, set or not: (0-based buffer, which one, accelerator).
    pub fn hotkeys(&self) -> impl Iterator<Item = (usize, BufferAction, &String)> {
        self.buffers
            .iter()
            .take(BUFFER_COUNT)
            .enumerate()
            .flat_map(|(buffer, item)| BufferAction::ALL.into_iter().map(move |action| (buffer, action, item.hotkey(action))))
    }

    /// "Play Sound on Copy" of a buffer (off for a buffer that does not exist).
    pub fn plays_sound(&self, buffer: usize) -> bool {
        buffer < BUFFER_COUNT && self.buffers.get(buffer).is_some_and(|item| item.play_sound_on_copy)
    }
}

// ---- the outside world -------------------------------------------------------------------------

/// What was on the clipboard before a copy buffer borrowed it (Ditto: `CClipboardSaveRestore`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SavedClipboard {
    /// Every format that can be read, whatever the "Supported types" options say. Empty when
    /// the clipboard was empty.
    pub content: ClipContent,
    /// "Do not record this" markers set by the app that made the copy (a password manager,
    /// say), as native format name and bytes. They are put back with the content, so that
    /// what was private before is still private afterwards.
    pub privacy_markers: Vec<ClipFormat>,
}

/// Says what kind of thing was remembered, never the thing itself: it may be a password, and
/// this must be safe to log.
impl std::fmt::Debug for SavedClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedClipboard")
            .field("formats", &self.content.format_names())
            .field("bytes", &self.content.total_size())
            .field("privacy_markers", &self.privacy_markers.iter().map(|m| m.name.as_str()).collect::<Vec<_>>())
            .finish()
    }
}

pub type HostResult<T> = std::result::Result<T, String>;

/// The outside world as the copy buffers see it. The app implements it with the real
/// clipboard, keystrokes and history; the tests with fakes.
pub trait Host {
    /// Milliseconds on a clock that only moves forward.
    fn now_ms(&mut self) -> u64;
    /// Remember what is on the clipboard (Ditto: `CClipboardSaveRestore::Save`).
    fn save_clipboard(&mut self) -> HostResult<SavedClipboard>;
    /// Put a remembered clipboard back, in a way that does not save it as a new clip (Ditto:
    /// `CClipboardSaveRestore::Restore`).
    fn restore_clipboard(&mut self, saved: &SavedClipboard) -> HostResult<()>;
    /// Put a clip on the clipboard for pasting, again without saving it as a new clip.
    fn write_clipboard(&mut self, content: &ClipContent) -> HostResult<()>;
    /// Send the copy, paste or cut keystroke to the active app. Returns once it has been sent.
    fn send_keystroke(&mut self, keystroke: BufferAction) -> HostResult<()>;
    /// Whether a Shift key is held down right now.
    fn shift_is_down(&mut self) -> bool;
    /// The clip a buffer holds and its content, if it holds one that still exists.
    fn buffer_clip(&mut self, buffer: usize) -> HostResult<Option<(i64, ClipContent)>>;
    /// Tie a buffer to a clip of the history.
    fn set_buffer_clip(&mut self, buffer: usize, clip_id: i64) -> HostResult<()>;
    /// A buffer's clip has been put on the clipboard to be pasted (Ditto: `MarkAsPasted`).
    fn clip_pasted(&mut self, clip_id: i64);
    /// "Play Sound on Copy".
    fn play_sound(&mut self);
}

// ---- the state machine -----------------------------------------------------------------------

/// What a Copy or Cut hot key did ([`CopyBuffers::start_copy`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyStart {
    /// The keystroke was sent. The copy has [`COPY_TIMEOUT_MS`] to arrive.
    Waiting,
    NoSuchBuffer,
    /// The clipboard could not be remembered, so nothing was sent (Ditto: "Failed to save buffer").
    ClipboardNotSaved(String),
    /// The keystroke could not be sent, so there is nothing to wait for.
    KeystrokeNotSent(String),
}

/// A saved clip went into a buffer ([`CopyBuffers::clip_saved`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyEnd {
    pub buffer: usize,
    pub clip_id: i64,
    /// Why the remembered clipboard could not be put back, if it could not.
    pub restore_error: Option<String>,
    /// Why the clip could not be tied to the buffer, if it could not.
    pub link_error: Option<String>,
}

/// What a Paste hot key did ([`CopyBuffers::paste`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteStart {
    /// The buffer's clip was pasted. The clipboard is put back after the delay.
    Pasted { clip_id: i64 },
    /// The paste before this one has not put the clipboard back yet (Ditto: "Copy Buffer
    /// pasted to fast").
    TooSoon,
    NoSuchBuffer,
    /// The buffer holds nothing: it was never filled, or its clip has been deleted.
    Empty,
    /// Nothing was pasted and the clipboard is as it was.
    Failed(String),
}

/// What a timer did ([`CopyBuffers::tick`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimerEvent {
    /// Nothing was copied in time: the Copy or Cut is forgotten.
    CopyTimedOut { buffer: usize },
    /// The clipboard is as it was before the paste.
    ClipboardRestored,
    /// Shift was held: the buffer's clip stays on the clipboard.
    ClipboardKept,
    RestoreFailed(String),
}

/// A Copy or Cut that is waiting for its copy to arrive (Ditto: `m_bActive`,
/// `m_lCurrentDittoBuffer`, `m_SavedClipboard` and the timer thread).
#[derive(Debug)]
struct PendingCopy {
    buffer: usize,
    saved: SavedClipboard,
    /// When it is given up.
    deadline: u64,
}

/// A paste whose clipboard has not been put back yet (Ditto: `m_Pasting`, `m_pClipboard` and
/// the restore thread).
#[derive(Debug)]
struct PendingRestore {
    saved: SavedClipboard,
    /// When the clipboard is put back.
    due: u64,
}

/// The copy buffers' state machine (Ditto: `CDittoCopyBuffer`).
#[derive(Debug, Default)]
pub struct CopyBuffers {
    copy: Option<PendingCopy>,
    paste: Option<PendingRestore>,
}

impl CopyBuffers {
    pub fn new() -> Self {
        Self::default()
    }

    /// A Copy or Cut is waiting for its copy (Ditto: `Active()`). While it is, the next clip
    /// that is saved goes into the buffer, and it should be saved with every format.
    pub fn copy_active(&self) -> bool {
        self.copy.is_some()
    }

    /// A paste has not put the clipboard back yet.
    pub fn paste_pending(&self) -> bool {
        self.paste.is_some()
    }

    /// When [`CopyBuffers::tick`] has to be called next, on the host's clock.
    pub fn next_deadline(&self) -> Option<u64> {
        let copy = self.copy.as_ref().map(|c| c.deadline);
        let paste = self.paste.as_ref().map(|p| p.due);
        match (copy, paste) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// A buffer's Copy or Cut hot key was pressed (Ditto: `StartCopy`).
    pub fn start_copy(&mut self, host: &mut impl Host, buffer: usize, cut: bool) -> CopyStart {
        if buffer >= BUFFER_COUNT {
            return CopyStart::NoSuchBuffer;
        }
        self.expire_copy(host);
        // Ditto: "Make sure the end copy thread has exited". A paste that is still waiting puts
        // the clipboard back now, so that what is remembered next is the user's clipboard and
        // not the clip of the buffer that was pasted.
        if let Some(event) = self.finish_paste(host) {
            log::debug!("copy buffer {}: the earlier paste was finished first: {event:?}", buffer + 1);
        }
        let (saved, earlier) = match self.copy.take() {
            // Already waiting for a copy: the clipboard may hold that copy by now, so what was
            // remembered at the first press is still what has to come back.
            Some(waiting) => (waiting.saved, Some((waiting.buffer, waiting.deadline))),
            None => match host.save_clipboard() {
                Ok(saved) => (saved, None),
                Err(e) => {
                    log::warn!("copy buffer {}: the clipboard could not be remembered: {e}", buffer + 1);
                    return CopyStart::ClipboardNotSaved(e);
                }
            },
        };
        let keystroke = if cut { BufferAction::Cut } else { BufferAction::Copy };
        if let Err(e) = host.send_keystroke(keystroke) {
            // Nothing was sent, so nothing has changed: no new copy is awaited, and one that was
            // already awaited still is.
            log::warn!("copy buffer {}: the {} keystroke could not be sent: {e}", buffer + 1, keystroke.label().to_lowercase());
            self.copy = earlier.map(|(buffer, deadline)| PendingCopy { buffer, saved, deadline });
            return CopyStart::KeystrokeNotSent(e);
        }
        // Ditto starts its timer once the keystroke has been sent.
        let deadline = host.now_ms().saturating_add(COPY_TIMEOUT_MS);
        self.copy = Some(PendingCopy { buffer, saved, deadline });
        log::debug!("copy buffer {}: waiting for the {}", buffer + 1, keystroke.label().to_lowercase());
        CopyStart::Waiting
    }

    /// A copy has been saved to the history as `clip_id` (Ditto: `EndCopy`, called from
    /// `OnCopyCompleted`). Returns `None` when no Copy or Cut was waiting for one.
    pub fn clip_saved(&mut self, host: &mut impl Host, clip_id: i64, settings: &CopyBufferSettings) -> Option<CopyEnd> {
        self.expire_copy(host);
        let waiting = self.copy.take()?;
        // Ditto's order: the clipboard first, then the buffer.
        let restore_error = host.restore_clipboard(&waiting.saved).err();
        if let Some(e) = &restore_error {
            log::warn!("copy buffer {}: the clipboard could not be put back: {e}", waiting.buffer + 1);
        }
        let link_error = put_clip(host, waiting.buffer, clip_id, settings).err();
        match &link_error {
            Some(e) => log::warn!("copy buffer {}: clip {clip_id} could not be put in it: {e}", waiting.buffer + 1),
            None => log::debug!("copy buffer {} now holds clip {clip_id}", waiting.buffer + 1),
        }
        Some(CopyEnd { buffer: waiting.buffer, clip_id, restore_error, link_error })
    }

    /// A buffer's Paste hot key was pressed (Ditto: `PastCopyBuffer`).
    pub fn paste(&mut self, host: &mut impl Host, buffer: usize, settings: &CopyBufferSettings) -> PasteStart {
        // A restore that is due happens first, so a paste that comes after the delay is never
        // refused because the timer has not been looked at yet.
        self.tick(host);
        // Ditto: "Can't paste while another is still active".
        if self.paste.is_some() {
            log::debug!("copy buffer {}: pasted too fast, the earlier paste has not finished", buffer.saturating_add(1));
            return PasteStart::TooSoon;
        }
        if buffer >= BUFFER_COUNT {
            return PasteStart::NoSuchBuffer;
        }
        let (clip_id, content) = match host.buffer_clip(buffer) {
            Ok(Some(clip)) => clip,
            Ok(None) => {
                log::debug!("copy buffer {} holds nothing to paste", buffer + 1);
                return PasteStart::Empty;
            }
            Err(e) => {
                log::warn!("copy buffer {}: its clip could not be read: {e}", buffer + 1);
                return PasteStart::Failed(e);
            }
        };
        let saved = match host.save_clipboard() {
            Ok(saved) => saved,
            Err(e) => {
                log::warn!("copy buffer {}: the clipboard could not be remembered: {e}", buffer + 1);
                return PasteStart::Failed(e);
            }
        };
        if let Err(e) = host.write_clipboard(&content) {
            log::warn!("copy buffer {}: its clip could not be put on the clipboard: {e}", buffer + 1);
            self.undo_paste(host, &saved);
            return PasteStart::Failed(e);
        }
        host.clip_pasted(clip_id);
        if let Err(e) = host.send_keystroke(BufferAction::Paste) {
            log::warn!("copy buffer {}: the paste keystroke could not be sent: {e}", buffer + 1);
            self.undo_paste(host, &saved);
            return PasteStart::Failed(e);
        }
        // "then wait a little and restore the original clipboard data"
        let due = host.now_ms().saturating_add(settings.restore_delay_ms);
        self.paste = Some(PendingRestore { saved, due });
        log::debug!("copy buffer {}: pasted clip {clip_id}; the clipboard is put back in {} ms", buffer + 1, settings.restore_delay_ms);
        PasteStart::Pasted { clip_id }
    }

    /// Run the timers that are due: give up a Copy or Cut whose copy did not arrive, and put the
    /// clipboard back after a paste.
    pub fn tick(&mut self, host: &mut impl Host) -> Vec<TimerEvent> {
        let mut events = Vec::new();
        events.extend(self.expire_copy(host));
        let now = host.now_ms();
        if self.paste.as_ref().is_some_and(|p| now >= p.due) {
            events.extend(self.finish_paste(host));
        }
        events
    }

    /// Ditto's timer thread: "if thread has exited before they have copied something then the
    /// copy buffer copy is canceled". The clipboard is not touched.
    fn expire_copy(&mut self, host: &mut impl Host) -> Option<TimerEvent> {
        let now = host.now_ms();
        let waiting = self.copy.take_if(|c| now >= c.deadline)?;
        log::debug!("copy buffer {}: nothing was copied in time", waiting.buffer + 1);
        Some(TimerEvent::CopyTimedOut { buffer: waiting.buffer })
    }

    /// Ditto's `DelayRestoreClipboard`, once its wait is over: put the clipboard back, unless
    /// Shift is held.
    fn finish_paste(&mut self, host: &mut impl Host) -> Option<TimerEvent> {
        let pending = self.paste.take()?;
        if host.shift_is_down() {
            log::debug!("Shift is down: the copy buffer's clip stays on the clipboard");
            return Some(TimerEvent::ClipboardKept);
        }
        Some(match host.restore_clipboard(&pending.saved) {
            Ok(()) => {
                log::debug!("the clipboard is as it was before the copy buffer was pasted");
                TimerEvent::ClipboardRestored
            }
            Err(e) => {
                log::warn!("the clipboard could not be put back after pasting a copy buffer: {e}");
                TimerEvent::RestoreFailed(e)
            }
        })
    }

    /// A paste that did not happen leaves the clipboard as it was.
    fn undo_paste(&mut self, host: &mut impl Host, saved: &SavedClipboard) {
        if let Err(e) = host.restore_clipboard(saved) {
            log::warn!("the clipboard could not be put back: {e}");
        }
    }
}

/// Tie a buffer to a clip that is in the history, and play the buffer's sound if it has one
/// (Ditto: `PutClipOnDittoCopyBuffer`, which also serves a buffer's Copy hot key in the
/// quick-paste window).
pub fn put_clip(host: &mut impl Host, buffer: usize, clip_id: i64, settings: &CopyBufferSettings) -> HostResult<()> {
    if buffer >= BUFFER_COUNT {
        return Err(no_such_buffer(buffer));
    }
    host.set_buffer_clip(buffer, clip_id)?;
    if settings.plays_sound(buffer) {
        host.play_sound();
    }
    Ok(())
}

fn no_such_buffer(buffer: usize) -> String {
    format!("there is no copy buffer {}", buffer.saturating_add(1))
}

// ---- the history -----------------------------------------------------------------------------

#[cfg(feature = "store")]
pub(crate) use history::TABLE;

#[cfg(feature = "store")]
mod history {
    use rusqlite::{OptionalExtension, params};

    use super::{BUFFER_COUNT, no_such_buffer};
    use crate::store::Store;
    use crate::{Error, Result};

    /// Which clip each buffer holds (Ditto: `CopyBuffers(lID, lClipID, lCopyBuffer)`). A row
    /// goes when its clip goes, so a buffer never points at a clip that has been deleted or
    /// auto-deleted. Created by `Store::open`; older versions of Ditto-RS do not look at it.
    pub(crate) const TABLE: &str = "
CREATE TABLE IF NOT EXISTS copy_buffers (
    buffer  INTEGER PRIMARY KEY,
    clip_id INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE
);";

    fn index(buffer: usize) -> Result<i64> {
        if buffer >= BUFFER_COUNT {
            return Err(Error::Invalid(no_such_buffer(buffer)));
        }
        Ok(buffer as i64)
    }

    impl Store {
        /// Tie a copy buffer (0-based) to a clip, replacing what it held (Ditto:
        /// `PutClipOnDittoCopyBuffer`).
        pub fn set_copy_buffer(&mut self, buffer: usize, clip_id: i64) -> Result<()> {
            let buffer = index(buffer)?;
            // Through `clips`, so that a clip that is gone is never linked.
            let linked = self.connection().execute(
                "INSERT INTO copy_buffers (buffer, clip_id) SELECT ?1, id FROM clips WHERE id = ?2
                 ON CONFLICT(buffer) DO UPDATE SET clip_id = excluded.clip_id",
                params![buffer, clip_id],
            )?;
            if linked == 0 {
                return Err(Error::NotFound(format!("clip {clip_id}")));
            }
            Ok(())
        }

        /// The clip a copy buffer holds, if it holds one that still exists (Ditto joins
        /// `CopyBuffers` with `Main` for the same reason).
        pub fn copy_buffer_clip(&self, buffer: usize) -> Result<Option<i64>> {
            let buffer = index(buffer)?;
            Ok(self
                .connection()
                .query_row(
                    "SELECT c.id FROM copy_buffers b JOIN clips c ON c.id = b.clip_id WHERE b.buffer = ?1",
                    [buffer],
                    |r| r.get(0),
                )
                .optional()?)
        }

        /// Every buffer that holds a clip, as (0-based buffer, clip id), in buffer order.
        pub fn copy_buffers(&self) -> Result<Vec<(usize, i64)>> {
            let mut stmt = self.connection().prepare(
                "SELECT b.buffer, c.id FROM copy_buffers b JOIN clips c ON c.id = b.clip_id
                 WHERE b.buffer >= 0 AND b.buffer < ?1 ORDER BY b.buffer",
            )?;
            let rows = stmt.query_map([BUFFER_COUNT as i64], |r| Ok((r.get::<_, i64>(0)? as usize, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        }
    }
}


#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::model::formats;

    /// A write to the fake clipboard that came through the host.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Wrote {
        Restored(SavedClipboard),
        Clip(ClipContent),
    }

    /// The outside world, faked: a clipboard, an app with a selection, a clock and a history.
    #[derive(Default)]
    struct FakeHost {
        now: u64,
        clipboard: SavedClipboard,
        /// What the active app has selected. A copy or cut keystroke puts it on the clipboard.
        selection: Option<ClipContent>,
        /// What the active app received with each paste keystroke.
        pasted: Vec<ClipContent>,
        keystrokes: Vec<BufferAction>,
        /// Every clipboard write made through the host, in order.
        wrote: Vec<Wrote>,
        shift: bool,
        /// The history: clip id to content, and buffer to clip id.
        clips: BTreeMap<i64, ClipContent>,
        links: BTreeMap<usize, i64>,
        marked_pasted: Vec<i64>,
        sounds: usize,
        saves: usize,
        /// How long sending a keystroke takes (the hot key's modifiers have to be released first).
        keystroke_takes: u64,
        fail_save: bool,
        fail_restore: bool,
        fail_write: bool,
        fail_keystroke: bool,
        fail_link: bool,
        fail_read: bool,
    }

    impl FakeHost {
        /// A host whose clipboard holds `text`.
        fn with_clipboard(text: &str) -> Self {
            let mut host = FakeHost::default();
            host.clipboard.content = ClipContent::from_text(text);
            host
        }

        fn select(&mut self, text: &str) {
            self.selection = Some(ClipContent::from_text(text));
        }

        fn next_id(&self) -> i64 {
            self.clips.keys().next_back().copied().unwrap_or(0) + 1
        }

        /// The capture loop: what is on the clipboard is saved to the history as a new clip.
        fn capture(&mut self) -> i64 {
            let id = self.next_id();
            self.clips.insert(id, self.clipboard.content.clone());
            id
        }

        /// A clip that is in the history and in a buffer.
        fn fill(&mut self, buffer: usize, content: ClipContent) -> i64 {
            let id = self.next_id();
            self.clips.insert(id, content);
            self.links.insert(buffer, id);
            id
        }

        fn clipboard_text(&self) -> Option<&str> {
            self.clipboard.content.text()
        }
    }

    impl Host for FakeHost {
        fn now_ms(&mut self) -> u64 {
            self.now
        }

        fn save_clipboard(&mut self) -> HostResult<SavedClipboard> {
            if self.fail_save {
                return Err("the clipboard is busy".into());
            }
            self.saves += 1;
            Ok(self.clipboard.clone())
        }

        fn restore_clipboard(&mut self, saved: &SavedClipboard) -> HostResult<()> {
            if self.fail_restore {
                return Err("the clipboard is busy".into());
            }
            self.clipboard = saved.clone();
            self.wrote.push(Wrote::Restored(saved.clone()));
            Ok(())
        }

        fn write_clipboard(&mut self, content: &ClipContent) -> HostResult<()> {
            if self.fail_write {
                return Err("the clipboard is busy".into());
            }
            self.clipboard = SavedClipboard { content: content.clone(), privacy_markers: Vec::new() };
            self.wrote.push(Wrote::Clip(content.clone()));
            Ok(())
        }

        fn send_keystroke(&mut self, keystroke: BufferAction) -> HostResult<()> {
            if self.fail_keystroke {
                return Err("keystrokes are not allowed".into());
            }
            self.now = self.now.saturating_add(self.keystroke_takes);
            self.keystrokes.push(keystroke);
            match keystroke {
                BufferAction::Copy => {
                    if let Some(selection) = &self.selection {
                        self.clipboard = SavedClipboard { content: selection.clone(), privacy_markers: Vec::new() };
                    }
                }
                BufferAction::Cut => {
                    if let Some(selection) = self.selection.take() {
                        self.clipboard = SavedClipboard { content: selection, privacy_markers: Vec::new() };
                    }
                }
                BufferAction::Paste => self.pasted.push(self.clipboard.content.clone()),
            }
            Ok(())
        }

        fn shift_is_down(&mut self) -> bool {
            self.shift
        }

        fn buffer_clip(&mut self, buffer: usize) -> HostResult<Option<(i64, ClipContent)>> {
            if self.fail_read {
                return Err("the history is locked".into());
            }
            // As the join in the history: a link to a clip that is gone is no link.
            Ok(self.links.get(&buffer).and_then(|id| self.clips.get(id).map(|content| (*id, content.clone()))))
        }

        fn set_buffer_clip(&mut self, buffer: usize, clip_id: i64) -> HostResult<()> {
            if self.fail_link {
                return Err("the history is locked".into());
            }
            if !self.clips.contains_key(&clip_id) {
                return Err(format!("not found: clip {clip_id}"));
            }
            self.links.insert(buffer, clip_id);
            Ok(())
        }

        fn clip_pasted(&mut self, clip_id: i64) {
            self.marked_pasted.push(clip_id);
        }

        fn play_sound(&mut self) {
            self.sounds += 1;
        }
    }

    fn settings() -> CopyBufferSettings {
        CopyBufferSettings::default()
    }

    fn tiny_png() -> Vec<u8> {
        crate::model::tests::tiny_png()
    }

    // ---- copy and cut ------------------------------------------------------------------------

    #[test]
    fn a_copy_that_arrives_in_time_fills_the_buffer_and_puts_the_clipboard_back() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.select("selected in the app");
        let mut buffers = CopyBuffers::new();

        assert_eq!(buffers.start_copy(&mut host, 1, false), CopyStart::Waiting);
        assert!(buffers.copy_active());
        assert_eq!(host.keystrokes, vec![BufferAction::Copy]);
        assert_eq!(buffers.next_deadline(), Some(COPY_TIMEOUT_MS));
        // The app has copied; nothing has been restored yet.
        assert_eq!(host.clipboard_text(), Some("selected in the app"));
        assert!(host.wrote.is_empty());

        host.now = 400;
        let clip = host.capture();
        let end = buffers.clip_saved(&mut host, clip, &settings()).expect("a copy was waiting");
        assert_eq!(end, CopyEnd { buffer: 1, clip_id: clip, restore_error: None, link_error: None });
        assert_eq!(host.links.get(&1), Some(&clip));
        assert_eq!(host.clips[&clip].text(), Some("selected in the app"));
        assert_eq!(host.clipboard_text(), Some("on the clipboard"), "the normal clipboard is as it was");
        assert!(!buffers.copy_active());
        assert_eq!(buffers.next_deadline(), None);
        assert_eq!(host.sounds, 0);

        // Nothing is left to happen later.
        host.now = 10_000;
        assert_eq!(buffers.tick(&mut host), vec![]);
        assert_eq!(host.wrote.len(), 1);
    }

    #[test]
    fn a_copy_that_does_not_arrive_in_time_is_forgotten_and_the_clipboard_is_left_alone() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        let mut buffers = CopyBuffers::new();
        // Nothing is selected, so the keystroke copies nothing.
        assert_eq!(buffers.start_copy(&mut host, 0, false), CopyStart::Waiting);
        host.now = COPY_TIMEOUT_MS - 1;
        assert_eq!(buffers.tick(&mut host), vec![]);
        assert!(buffers.copy_active());
        host.now = COPY_TIMEOUT_MS;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::CopyTimedOut { buffer: 0 }]);
        assert!(!buffers.copy_active());
        assert!(host.wrote.is_empty(), "the clipboard was not written to");
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
        assert!(host.links.is_empty());

        // A copy made later is an ordinary copy.
        host.select("copied later");
        host.send_keystroke(BufferAction::Copy).unwrap();
        let clip = host.capture();
        assert_eq!(buffers.clip_saved(&mut host, clip, &settings()), None);
        assert_eq!(host.clipboard_text(), Some("copied later"));
        assert!(host.links.is_empty());
    }

    #[test]
    fn the_time_limit_is_one_and_a_half_seconds_from_when_the_keystroke_was_sent() {
        assert_eq!(COPY_TIMEOUT_MS, 1500);
        for (saved_at, in_time) in [(0, true), (1499, true), (1500, false), (1501, false), (u64::MAX, false)] {
            let mut host = FakeHost::with_clipboard("before");
            host.select("selection");
            let mut buffers = CopyBuffers::new();
            buffers.start_copy(&mut host, 2, false);
            host.now = saved_at;
            let clip = host.capture();
            // No tick in between: a clip that is saved too late must not count either way.
            let end = buffers.clip_saved(&mut host, clip, &settings());
            assert_eq!(end.is_some(), in_time, "saved after {saved_at} ms");
            assert_eq!(host.links.contains_key(&2), in_time, "saved after {saved_at} ms");
            assert_eq!(host.clipboard_text(), Some(if in_time { "before" } else { "selection" }), "saved after {saved_at} ms");
            assert!(!buffers.copy_active());
        }

        // The limit runs from the moment the keystroke has been sent, however long that took.
        let mut host = FakeHost::with_clipboard("before");
        host.select("selection");
        host.keystroke_takes = 900;
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 2, false);
        assert_eq!(buffers.next_deadline(), Some(900 + COPY_TIMEOUT_MS));
        host.now = 2000;
        let clip = host.capture();
        assert!(buffers.clip_saved(&mut host, clip, &settings()).is_some());
    }

    #[test]
    fn cut_sends_the_cut_keystroke_and_fills_the_buffer_the_same_way() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.select("cut out of the document");
        let mut buffers = CopyBuffers::new();
        assert_eq!(buffers.start_copy(&mut host, 4, true), CopyStart::Waiting);
        assert_eq!(host.keystrokes, vec![BufferAction::Cut]);
        assert_eq!(host.selection, None, "the app's selection is gone");
        host.now = 300;
        let clip = host.capture();
        buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        assert_eq!(host.links.get(&4), Some(&clip));
        assert_eq!(host.clips[&clip].text(), Some("cut out of the document"));
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
    }

    #[test]
    fn a_clip_saved_while_no_buffer_is_waiting_is_an_ordinary_copy() {
        let mut host = FakeHost::with_clipboard("just copied");
        let mut buffers = CopyBuffers::new();
        let clip = host.capture();
        assert_eq!(buffers.clip_saved(&mut host, clip, &settings()), None);
        assert!(host.wrote.is_empty());
        assert!(host.links.is_empty());
        assert_eq!(host.clipboard_text(), Some("just copied"));
    }

    #[test]
    fn only_the_first_clip_saved_goes_into_the_buffer() {
        let mut host = FakeHost::with_clipboard("before");
        host.select("first");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 0, false);
        let first = host.capture();
        assert!(buffers.clip_saved(&mut host, first, &settings()).is_some());
        // The next copy the user makes has nothing to do with the buffer.
        host.select("second");
        host.send_keystroke(BufferAction::Copy).unwrap();
        let second = host.capture();
        assert_eq!(buffers.clip_saved(&mut host, second, &settings()), None);
        assert_eq!(host.links.get(&0), Some(&first));
        assert_eq!(host.clipboard_text(), Some("second"));
    }

    #[test]
    fn copying_again_replaces_what_the_buffer_held() {
        let mut host = FakeHost::with_clipboard("before");
        let mut buffers = CopyBuffers::new();
        let mut last = 0;
        for text in ["one", "two"] {
            host.select(text);
            buffers.start_copy(&mut host, 3, false);
            last = host.capture();
            buffers.clip_saved(&mut host, last, &settings()).unwrap();
        }
        assert_eq!(host.links.len(), 1);
        assert_eq!(host.clips[&host.links[&3]].text(), Some("two"));
        assert_eq!(host.links[&3], last);
        assert_eq!(host.clipboard_text(), Some("before"));
    }

    #[test]
    fn a_second_copy_while_one_is_waiting_keeps_the_clipboard_remembered_first() {
        let mut host = FakeHost::with_clipboard("the user's clipboard");
        host.select("selection");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 0, false);
        // The app has already copied when the hot key of another buffer is pressed.
        assert_eq!(host.clipboard_text(), Some("selection"));
        host.now = 200;
        assert_eq!(buffers.start_copy(&mut host, 1, false), CopyStart::Waiting);
        assert_eq!(host.saves, 1, "the clipboard was not remembered a second time");
        assert_eq!(host.keystrokes, vec![BufferAction::Copy, BufferAction::Copy]);
        assert_eq!(buffers.next_deadline(), Some(200 + COPY_TIMEOUT_MS), "the time limit starts again");
        host.now = 500;
        let clip = host.capture();
        let end = buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        assert_eq!(end.buffer, 1, "the buffer asked for last gets the copy");
        assert_eq!(host.links.get(&0), None);
        assert_eq!(host.clipboard_text(), Some("the user's clipboard"));
    }

    #[test]
    fn a_copy_after_one_timed_out_remembers_the_clipboard_afresh() {
        let mut host = FakeHost::with_clipboard("old");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 0, false);
        // The first attempt is over, but its timer has not been looked at yet.
        host.now = 5000;
        host.clipboard.content = ClipContent::from_text("new");
        host.select("selection");
        assert_eq!(buffers.start_copy(&mut host, 0, false), CopyStart::Waiting);
        assert_eq!(host.saves, 2);
        let clip = host.capture();
        buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        assert_eq!(host.clipboard_text(), Some("new"));
    }

    #[test]
    fn nothing_is_sent_when_the_clipboard_cannot_be_remembered() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fail_save = true;
        host.select("selection");
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        assert!(matches!(buffers.start_copy(&mut host, 0, false), CopyStart::ClipboardNotSaved(_)));
        assert!(matches!(buffers.start_copy(&mut host, 0, true), CopyStart::ClipboardNotSaved(_)));
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Failed(_)));
        assert!(host.keystrokes.is_empty());
        assert!(host.wrote.is_empty());
        assert!(host.marked_pasted.is_empty());
        assert!(!buffers.copy_active());
        assert!(!buffers.paste_pending(), "the next paste is not held up");
        assert_eq!(buffers.next_deadline(), None);
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
    }

    #[test]
    fn a_copy_keystroke_that_cannot_be_sent_leaves_nothing_waiting() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fail_keystroke = true;
        let mut buffers = CopyBuffers::new();
        assert!(matches!(buffers.start_copy(&mut host, 0, false), CopyStart::KeystrokeNotSent(_)));
        assert!(!buffers.copy_active());
        assert_eq!(buffers.next_deadline(), None);
        assert!(host.wrote.is_empty());
        // A copy the user then makes by hand is an ordinary copy.
        host.clipboard.content = ClipContent::from_text("copied by hand");
        let clip = host.capture();
        assert_eq!(buffers.clip_saved(&mut host, clip, &settings()), None);
        assert!(host.links.is_empty());
    }

    #[test]
    fn a_second_copy_whose_keystroke_cannot_be_sent_leaves_the_first_one_waiting() {
        let mut host = FakeHost::with_clipboard("the user's clipboard");
        host.select("selection");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 0, false);
        host.now = 300;
        host.fail_keystroke = true;
        assert!(matches!(buffers.start_copy(&mut host, 1, true), CopyStart::KeystrokeNotSent(_)));
        // The first press still counts, for its own buffer and with its own time limit.
        assert!(buffers.copy_active());
        assert_eq!(buffers.next_deadline(), Some(COPY_TIMEOUT_MS));
        host.fail_keystroke = false;
        let clip = host.capture();
        let end = buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        assert_eq!(end.buffer, 0);
        assert_eq!(host.clipboard_text(), Some("the user's clipboard"));
    }

    #[test]
    fn what_was_remembered_is_never_printed() {
        // The clipboard is remembered whatever it holds, so nothing that can end up in a log
        // may show it.
        let secret = SavedClipboard {
            content: ClipContent::from_text("hunter2").with(formats::HTML, b"<b>hunter2</b>".to_vec()),
            privacy_markers: vec![ClipFormat { name: "org.nspasteboard.ConcealedType".into(), data: b"hunter2".to_vec() }],
        };
        // Only what kind of thing it is: neither the text nor its bytes.
        let printed = format!("{secret:?}");
        assert_eq!(printed, "SavedClipboard { formats: [\"html\", \"text\"], bytes: 21, privacy_markers: [\"org.nspasteboard.ConcealedType\"] }");
        let shows_it = |printed: String| printed.contains("hunter2") || printed.contains("104, 117, 110, 116, 101, 114, 50");
        assert!(shows_it(format!("{:?}", secret.content)), "the content printed as it is would show it");
        assert!(shows_it(format!("{:?}", secret.privacy_markers)), "and so would the markers");

        let mut host = FakeHost { clipboard: secret, ..Default::default() };
        host.select("selection");
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        assert!(buffers.paste_pending());
        assert!(!shows_it(format!("{buffers:?}")));
        // Put back, and then remembered again by a copy.
        host.now = 5000;
        buffers.tick(&mut host);
        assert_eq!(host.clipboard_text(), Some("hunter2"));
        buffers.start_copy(&mut host, 1, false);
        assert!(buffers.copy_active());
        assert!(!shows_it(format!("{buffers:?}")));
    }

    #[test]
    fn the_clipboard_is_put_back_even_when_the_clip_cannot_be_tied_to_the_buffer() {
        let with_sound = CopyBufferSettings { buffers: vec![CopyBufferItem { play_sound_on_copy: true, ..Default::default() }; 5], ..Default::default() };
        let mut host = FakeHost::with_clipboard("before");
        host.select("selection");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 0, false);
        let clip = host.capture();
        host.fail_link = true;
        let end = buffers.clip_saved(&mut host, clip, &with_sound).unwrap();
        assert!(end.link_error.is_some());
        assert_eq!(end.restore_error, None);
        assert_eq!(host.clipboard_text(), Some("before"));
        assert_eq!(host.sounds, 0, "no sound for a copy that did not reach the buffer");
        assert!(!buffers.copy_active());

        // And the other way round: the buffer is filled although the clipboard could not be written.
        let mut host = FakeHost::with_clipboard("before");
        host.select("selection");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 0, false);
        let clip = host.capture();
        host.fail_restore = true;
        let end = buffers.clip_saved(&mut host, clip, &with_sound).unwrap();
        assert!(end.restore_error.is_some());
        assert_eq!(end.link_error, None);
        assert_eq!(host.links.get(&0), Some(&clip));
        assert_eq!(host.sounds, 1);
    }

    #[test]
    fn a_clip_that_is_gone_by_the_time_it_is_tied_to_the_buffer_is_reported() {
        let mut host = FakeHost::with_clipboard("before");
        host.select("selection");
        let mut buffers = CopyBuffers::new();
        for missing in [0, -1, 77, i64::MIN, i64::MAX] {
            buffers.start_copy(&mut host, 0, false);
            let end = buffers.clip_saved(&mut host, missing, &settings()).unwrap();
            assert!(end.link_error.is_some(), "clip {missing}");
            assert!(host.links.is_empty());
            assert!(!buffers.copy_active());
        }
    }

    // ---- paste -------------------------------------------------------------------------------

    #[test]
    fn paste_puts_the_buffer_on_the_clipboard_sends_paste_and_restores_after_the_delay() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        let rich = ClipContent::from_text("in the buffer").with(formats::HTML, b"<b>in the buffer</b>".to_vec());
        let clip = host.fill(1, rich.clone());
        let mut buffers = CopyBuffers::new();

        assert_eq!(buffers.paste(&mut host, 1, &settings()), PasteStart::Pasted { clip_id: clip });
        assert_eq!(host.keystrokes, vec![BufferAction::Paste]);
        assert_eq!(host.pasted, vec![rich.clone()], "the app received the buffer's clip with every format");
        assert_eq!(host.marked_pasted, vec![clip]);
        assert!(buffers.paste_pending());
        assert_eq!(buffers.next_deadline(), Some(DEFAULT_RESTORE_DELAY_MS));
        assert_eq!(host.clipboard.content, rich, "still there for the app to read");

        host.now = DEFAULT_RESTORE_DELAY_MS - 1;
        assert_eq!(buffers.tick(&mut host), vec![]);
        assert_eq!(host.clipboard.content, rich);
        host.now = DEFAULT_RESTORE_DELAY_MS;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
        assert!(!buffers.paste_pending());
        assert_eq!(buffers.next_deadline(), None);
        // The order of everything that touched the clipboard.
        let before = SavedClipboard { content: ClipContent::from_text("on the clipboard"), privacy_markers: Vec::new() };
        assert_eq!(host.wrote, vec![Wrote::Clip(rich), Wrote::Restored(before)]);
        // Pasting does not change what the buffer holds.
        assert_eq!(host.links.get(&1), Some(&clip));
        assert!(!buffers.copy_active());
    }

    #[test]
    fn pasting_an_empty_buffer_does_nothing() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in another buffer"));
        let mut buffers = CopyBuffers::new();
        assert_eq!(buffers.paste(&mut host, 3, &settings()), PasteStart::Empty);
        assert!(host.keystrokes.is_empty());
        assert!(host.wrote.is_empty());
        assert_eq!(host.saves, 0, "the clipboard was not even read");
        assert!(!buffers.paste_pending());
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
        // The buffer that does hold something can be pasted straight after.
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Pasted { .. }));
    }

    #[test]
    fn a_buffer_whose_clip_was_deleted_pastes_nothing() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        let clip = host.fill(2, ClipContent::from_text("deleted since"));
        host.clips.remove(&clip);
        let mut buffers = CopyBuffers::new();
        assert_eq!(buffers.paste(&mut host, 2, &settings()), PasteStart::Empty);
        assert!(host.keystrokes.is_empty());
        assert!(host.wrote.is_empty());
        assert!(!buffers.paste_pending());
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
    }

    #[test]
    fn a_second_paste_too_soon_is_refused() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("buffer one"));
        host.fill(1, ClipContent::from_text("buffer two"));
        let mut buffers = CopyBuffers::new();
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Pasted { .. }));
        for (at, buffer) in [(0, 0), (1, 1), (749, 0), (749, 9)] {
            host.now = at;
            assert_eq!(buffers.paste(&mut host, buffer, &settings()), PasteStart::TooSoon, "buffer {buffer} at {at} ms");
        }
        assert_eq!(host.keystrokes, vec![BufferAction::Paste], "only one paste reached the app");
        assert_eq!(host.wrote.len(), 1);
        assert_eq!(host.saves, 1, "the buffer's clip was never remembered as the user's clipboard");

        // Once the delay is over the next paste goes through, even if nobody ran the timer in
        // between, and what it remembers is the user's clipboard.
        host.now = 750;
        assert!(matches!(buffers.paste(&mut host, 1, &settings()), PasteStart::Pasted { .. }));
        assert_eq!(host.pasted.iter().map(|c| c.text().unwrap().to_string()).collect::<Vec<_>>(), vec!["buffer one", "buffer two"]);
        host.now = 1500;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
    }

    #[test]
    fn a_refused_paste_does_not_put_off_the_restore() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        host.now = 500;
        assert_eq!(buffers.paste(&mut host, 0, &settings()), PasteStart::TooSoon);
        assert_eq!(buffers.next_deadline(), Some(DEFAULT_RESTORE_DELAY_MS));
        host.now = 750;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
    }

    #[test]
    fn shift_held_when_the_delay_ends_keeps_the_buffer_on_the_clipboard() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        host.shift = true;
        host.now = 750;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardKept]);
        assert_eq!(host.clipboard_text(), Some("in the buffer"));
        assert_eq!(host.wrote.len(), 1, "nothing was written after the buffer's clip");
        assert!(!buffers.paste_pending(), "the next paste is not held up");
        // It is not restored later either, once Shift is let go.
        host.shift = false;
        host.now = 5000;
        assert_eq!(buffers.tick(&mut host), vec![]);
        assert_eq!(host.clipboard_text(), Some("in the buffer"));

        // Shift pressed and let go again before the delay ends changes nothing.
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        host.shift = true;
        host.now = 300;
        assert_eq!(buffers.tick(&mut host), vec![]);
        host.shift = false;
        host.now = 750;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));
    }

    #[test]
    fn the_restore_delay_comes_from_the_options() {
        assert_eq!(DEFAULT_RESTORE_DELAY_MS, 750);
        for delay in [0, 1, 200, 5000] {
            let mut host = FakeHost::with_clipboard("on the clipboard");
            host.now = 1000;
            host.fill(0, ClipContent::from_text("in the buffer"));
            let mut buffers = CopyBuffers::new();
            let options = CopyBufferSettings { restore_delay_ms: delay, ..Default::default() };
            buffers.paste(&mut host, 0, &options);
            assert_eq!(buffers.next_deadline(), Some(1000 + delay));
            if delay > 0 {
                host.now = 1000 + delay - 1;
                assert_eq!(buffers.tick(&mut host), vec![], "{delay} ms");
            }
            host.now = 1000 + delay;
            assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored], "{delay} ms");
        }
        // The delay runs from the moment the keystroke has been sent.
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.keystroke_takes = 400;
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        assert_eq!(buffers.next_deadline(), Some(400 + 750));
    }

    #[test]
    fn a_paste_that_cannot_be_done_leaves_the_clipboard_as_it_was() {
        // The buffer's clip cannot be put on the clipboard.
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in the buffer"));
        host.fail_write = true;
        let mut buffers = CopyBuffers::new();
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Failed(_)));
        assert!(host.keystrokes.is_empty());
        assert!(host.marked_pasted.is_empty());
        assert!(!buffers.paste_pending());
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));

        // The keystroke cannot be sent: the buffer's clip does not stay on the clipboard.
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in the buffer"));
        host.fail_keystroke = true;
        let mut buffers = CopyBuffers::new();
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Failed(_)));
        assert!(host.pasted.is_empty());
        assert!(!buffers.paste_pending(), "the next paste is not held up");
        assert_eq!(buffers.next_deadline(), None);
        assert_eq!(host.clipboard_text(), Some("on the clipboard"));

        // The history cannot be read.
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in the buffer"));
        host.fail_read = true;
        let mut buffers = CopyBuffers::new();
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Failed(_)));
        assert!(host.wrote.is_empty());
        assert!(!buffers.paste_pending());
    }

    #[test]
    fn a_restore_that_fails_is_reported_and_does_not_hold_up_the_next_paste() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        host.fail_restore = true;
        host.now = 750;
        assert!(matches!(buffers.tick(&mut host)[..], [TimerEvent::RestoreFailed(_)]));
        assert!(!buffers.paste_pending());
        host.fail_restore = false;
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Pasted { .. }));
    }

    // ---- what is remembered and put back --------------------------------------------------------

    #[test]
    fn a_clipboard_that_held_an_image_or_files_comes_back_with_every_format() {
        let image = ClipContent::from_png(tiny_png()).with(formats::HTML, b"<img src=\"cat.png\">".to_vec());
        let files = ClipContent::from_files(&["/Users/alex/a.txt".into(), "/Users/alex/b c.pdf".into()])
            .with(formats::TEXT, b"/Users/alex/a.txt\n/Users/alex/b c.pdf".to_vec());
        let rich = ClipContent::from_text("rich")
            .with(formats::HTML, b"<i>rich</i>".to_vec())
            .with(formats::RTF, b"{\\rtf1 rich}".to_vec())
            .with(formats::PNG, tiny_png())
            .with(formats::FILES, b"/tmp/x".to_vec());
        for before in [image, files, rich] {
            // After a copy into a buffer.
            let mut host = FakeHost::default();
            host.clipboard.content = before.clone();
            host.select("selection");
            let mut buffers = CopyBuffers::new();
            buffers.start_copy(&mut host, 0, false);
            assert_ne!(host.clipboard.content, before);
            let clip = host.capture();
            buffers.clip_saved(&mut host, clip, &settings()).unwrap();
            assert_eq!(host.clipboard.content, before, "after a copy");
            assert_eq!(host.clipboard.content.format_names(), before.format_names());

            // And after pasting that buffer.
            assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Pasted { .. }));
            assert_eq!(host.clipboard_text(), Some("selection"));
            host.now += 750;
            assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
            assert_eq!(host.clipboard.content, before, "after a paste");
        }
    }

    #[test]
    fn an_image_in_a_buffer_is_pasted_as_an_image() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        let image = ClipContent::from_png(tiny_png());
        host.fill(0, image.clone());
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        assert_eq!(host.pasted, vec![image]);
    }

    #[test]
    fn an_empty_clipboard_is_put_back_empty() {
        // Copy: the copied text must not stay on a clipboard that was empty.
        let mut host = FakeHost::default();
        assert!(host.clipboard.content.is_empty());
        host.select("selection");
        let mut buffers = CopyBuffers::new();
        assert_eq!(buffers.start_copy(&mut host, 0, false), CopyStart::Waiting);
        let clip = host.capture();
        buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        assert_eq!(host.clipboard, SavedClipboard::default());
        assert_eq!(host.wrote, vec![Wrote::Restored(SavedClipboard::default())]);
        assert_eq!(host.links.get(&0), Some(&clip));

        // Paste: the same once the delay is over.
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Pasted { .. }));
        assert_eq!(host.pasted.len(), 1);
        host.now = 750;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
        assert_eq!(host.clipboard, SavedClipboard::default());
    }

    #[test]
    fn what_was_marked_private_is_put_back_with_its_marker() {
        let secret = SavedClipboard {
            content: ClipContent::from_text("correct horse battery staple"),
            privacy_markers: vec![ClipFormat { name: "org.nspasteboard.ConcealedType".into(), data: Vec::new() }],
        };
        let mut host = FakeHost { clipboard: secret.clone(), ..Default::default() };
        host.select("selection");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 0, false);
        let clip = host.capture();
        buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        assert_eq!(host.clipboard, secret);
        // The secret itself never went near the history.
        assert!(host.clips.values().all(|c| c.text() != secret.content.text()));

        buffers.paste(&mut host, 0, &settings());
        assert!(host.clipboard.privacy_markers.is_empty(), "the buffer's clip is not private");
        host.now = 750;
        buffers.tick(&mut host);
        assert_eq!(host.clipboard, secret);
    }

    // ---- copy and paste together ------------------------------------------------------------------

    #[test]
    fn a_copy_makes_a_waiting_paste_put_the_clipboard_back_first() {
        let mut host = FakeHost::with_clipboard("the user's clipboard");
        host.fill(0, ClipContent::from_text("in buffer one"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        assert_eq!(host.clipboard_text(), Some("in buffer one"));

        // 100 ms later, long before the delay is over, the Copy hot key of buffer two.
        host.now = 100;
        host.select("selection");
        assert_eq!(buffers.start_copy(&mut host, 1, false), CopyStart::Waiting);
        assert!(!buffers.paste_pending());
        assert!(matches!(host.wrote.last(), Some(Wrote::Restored(_))), "restored before the keystroke");
        let clip = host.capture();
        buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        assert_eq!(host.clipboard_text(), Some("the user's clipboard"), "not buffer one's clip");
        assert_eq!(host.clips[&host.links[&1]].text(), Some("selection"));

        // The paste's own timer has nothing left to do.
        host.now = 5000;
        assert_eq!(buffers.tick(&mut host), vec![]);
    }

    #[test]
    fn shift_held_at_that_moment_keeps_the_pasted_buffer_as_the_clipboard() {
        let mut host = FakeHost::with_clipboard("the user's clipboard");
        host.fill(0, ClipContent::from_text("in buffer one"));
        let mut buffers = CopyBuffers::new();
        buffers.paste(&mut host, 0, &settings());
        host.now = 100;
        host.shift = true;
        host.select("selection");
        buffers.start_copy(&mut host, 1, false);
        let clip = host.capture();
        buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        // The user chose to keep buffer one's clip: that is the clipboard that comes back.
        assert_eq!(host.clipboard_text(), Some("in buffer one"));
    }

    #[test]
    fn a_paste_while_a_copy_is_waiting_does_not_end_the_copy() {
        let mut host = FakeHost::with_clipboard("the user's clipboard");
        host.fill(0, ClipContent::from_text("in buffer one"));
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 1, false);
        host.now = 100;
        assert!(matches!(buffers.paste(&mut host, 0, &settings()), PasteStart::Pasted { .. }));
        assert!(buffers.copy_active());
        assert!(buffers.paste_pending());
        assert_eq!(buffers.next_deadline(), Some(850), "the earlier of the two timers");
        host.now = 850;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
        assert_eq!(buffers.next_deadline(), Some(COPY_TIMEOUT_MS));
        host.now = COPY_TIMEOUT_MS;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::CopyTimedOut { buffer: 1 }]);
        assert_eq!(buffers.next_deadline(), None);
        assert_eq!(host.clipboard_text(), Some("the user's clipboard"));
    }

    #[test]
    fn both_timers_due_at_once_are_both_run() {
        let mut host = FakeHost::with_clipboard("the user's clipboard");
        host.fill(0, ClipContent::from_text("in buffer one"));
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 1, false);
        buffers.paste(&mut host, 0, &settings());
        host.now = 60_000;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::CopyTimedOut { buffer: 1 }, TimerEvent::ClipboardRestored]);
        assert_eq!(buffers.tick(&mut host), vec![]);
    }

    #[test]
    fn copy_in_one_app_and_paste_in_another_leaves_the_clipboard_alone() {
        let mut host = FakeHost::with_clipboard("the user's clipboard");
        let mut buffers = CopyBuffers::new();
        // In the first app.
        host.select("an address");
        buffers.start_copy(&mut host, 1, false);
        host.now = 380;
        let clip = host.capture();
        buffers.clip_saved(&mut host, clip, &settings()).unwrap();
        // In the second app, a while later.
        host.now = 60_000;
        host.selection = None;
        assert_eq!(buffers.paste(&mut host, 1, &settings()), PasteStart::Pasted { clip_id: clip });
        assert_eq!(host.pasted[0].text(), Some("an address"));
        host.now += 750;
        buffers.tick(&mut host);
        assert_eq!(host.clipboard_text(), Some("the user's clipboard"));
        // The buffer can be pasted again and again.
        assert!(matches!(buffers.paste(&mut host, 1, &settings()), PasteStart::Pasted { .. }));
        assert_eq!(host.pasted.len(), 2);
    }

    // ---- limits and bad input -----------------------------------------------------------------------

    #[test]
    fn buffers_that_do_not_exist_are_refused() {
        assert_eq!(BUFFER_COUNT, 5);
        let mut host = FakeHost::with_clipboard("on the clipboard");
        for (buffer, id) in [(5usize, 1i64), (6, 2), (usize::MAX, 3)] {
            host.clips.insert(id, ClipContent::from_text("stray"));
            host.links.insert(buffer, id);
        }
        let mut buffers = CopyBuffers::new();
        for buffer in [5, 6, 10, usize::MAX] {
            assert_eq!(buffers.start_copy(&mut host, buffer, false), CopyStart::NoSuchBuffer);
            assert_eq!(buffers.start_copy(&mut host, buffer, true), CopyStart::NoSuchBuffer);
            assert_eq!(buffers.paste(&mut host, buffer, &settings()), PasteStart::NoSuchBuffer);
            assert!(put_clip(&mut host, buffer, 1, &settings()).is_err());
        }
        assert!(host.keystrokes.is_empty());
        assert!(host.wrote.is_empty());
        assert_eq!(host.saves, 0);
        assert!(!buffers.copy_active() && !buffers.paste_pending());
        // The last buffer there is works.
        host.select("selection");
        assert_eq!(buffers.start_copy(&mut host, BUFFER_COUNT - 1, false), CopyStart::Waiting);
    }

    #[test]
    fn times_near_the_end_of_the_clock_do_not_overflow() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.now = u64::MAX - 10;
        host.keystroke_takes = 100;
        host.select("selection");
        host.fill(0, ClipContent::from_text("in the buffer"));
        let mut buffers = CopyBuffers::new();
        assert_eq!(buffers.start_copy(&mut host, 1, false), CopyStart::Waiting);
        assert_eq!(buffers.next_deadline(), Some(u64::MAX));
        let mut buffers = CopyBuffers::new();
        let options = CopyBufferSettings { restore_delay_ms: u64::MAX, ..Default::default() };
        host.now = 5;
        assert!(matches!(buffers.paste(&mut host, 0, &options), PasteStart::Pasted { .. }));
        assert_eq!(buffers.next_deadline(), Some(u64::MAX));
        host.now = u64::MAX;
        assert_eq!(buffers.tick(&mut host), vec![TimerEvent::ClipboardRestored]);
    }

    #[test]
    fn sound_is_played_only_for_the_buffers_that_ask_for_it() {
        let mut options = settings();
        options.buffers[2].play_sound_on_copy = true;
        for (buffer, sounds) in [(0, 0), (2, 1), (4, 0)] {
            let mut host = FakeHost::with_clipboard("before");
            host.select("selection");
            let mut buffers = CopyBuffers::new();
            buffers.start_copy(&mut host, buffer, false);
            assert_eq!(host.sounds, 0, "not when the hot key is pressed");
            let clip = host.capture();
            buffers.clip_saved(&mut host, clip, &options).unwrap();
            assert_eq!(host.sounds, sounds, "buffer {buffer}");
            // Pasting is silent.
            buffers.paste(&mut host, buffer, &options);
            assert_eq!(host.sounds, sounds);
        }
        // A copy that never arrives makes no sound.
        let mut host = FakeHost::with_clipboard("before");
        let mut buffers = CopyBuffers::new();
        buffers.start_copy(&mut host, 2, false);
        host.now = 2000;
        buffers.tick(&mut host);
        assert_eq!(host.sounds, 0);
    }

    #[test]
    fn a_clip_of_the_history_can_be_put_in_a_buffer_directly() {
        let mut host = FakeHost::with_clipboard("on the clipboard");
        host.clips.insert(7, ClipContent::from_text("chosen in the list"));
        let mut options = settings();
        options.buffers[1].play_sound_on_copy = true;
        assert_eq!(put_clip(&mut host, 0, 7, &options), Ok(()));
        assert_eq!(host.sounds, 0);
        assert_eq!(put_clip(&mut host, 1, 7, &options), Ok(()));
        assert_eq!(host.sounds, 1);
        assert_eq!(host.links, BTreeMap::from([(0, 7), (1, 7)]));
        // Neither the clipboard nor the active app is involved.
        assert!(host.wrote.is_empty() && host.keystrokes.is_empty() && host.saves == 0);
        // A clip that does not exist is refused and makes no sound.
        assert!(put_clip(&mut host, 1, 8, &options).is_err());
        assert_eq!(host.sounds, 1);
        assert_eq!(host.links[&1], 7);
        // And it pastes like a buffer filled with the hot key.
        let mut buffers = CopyBuffers::new();
        assert_eq!(buffers.paste(&mut host, 0, &options), PasteStart::Pasted { clip_id: 7 });
        assert_eq!(host.pasted[0].text(), Some("chosen in the list"));
    }

    // ---- options ---------------------------------------------------------------------------------------

    #[test]
    fn the_options_are_those_of_the_copy_buffers_page() {
        let options = CopyBufferSettings::default();
        assert_eq!(options.buffers.len(), 5);
        assert!(options.buffers.iter().all(|b| *b == CopyBufferItem::default()));
        let unset = CopyBufferItem::default();
        assert!(unset.copy_hotkey.is_empty() && unset.paste_hotkey.is_empty() && unset.cut_hotkey.is_empty());
        assert!(!unset.play_sound_on_copy);
        assert_eq!(options.restore_delay_ms, 750);
        assert_eq!(BufferAction::ALL.map(BufferAction::label), ["Copy", "Paste", "Cut"]);
        assert_eq!(LIST_BUFFERS, 3);
    }

    #[test]
    fn every_hot_key_is_listed_in_page_order() {
        let mut options = CopyBufferSettings::default();
        options.buffers[0].copy_hotkey = "Ctrl+Alt+KeyC".into();
        options.buffers[0].cut_hotkey = "Ctrl+Alt+KeyX".into();
        options.buffers[4].paste_hotkey = "Ctrl+Alt+Digit5".into();
        let all: Vec<_> = options.hotkeys().map(|(buffer, action, hotkey)| (buffer, action, hotkey.as_str())).collect();
        assert_eq!(all.len(), 15);
        assert_eq!(all[0], (0, BufferAction::Copy, "Ctrl+Alt+KeyC"));
        assert_eq!(all[1], (0, BufferAction::Paste, ""));
        assert_eq!(all[2], (0, BufferAction::Cut, "Ctrl+Alt+KeyX"));
        assert_eq!(all[13], (4, BufferAction::Paste, "Ctrl+Alt+Digit5"));
        assert_eq!(all.iter().filter(|(_, _, hotkey)| !hotkey.is_empty()).count(), 3);
    }

    #[test]
    fn hand_edited_options_are_brought_into_shape() {
        // Too few buffers, too many, and a delay that would block pasting for days.
        let mut few = CopyBufferSettings { buffers: vec![CopyBufferItem { copy_hotkey: "F13".into(), ..Default::default() }], restore_delay_ms: u64::MAX };
        few.normalize();
        assert_eq!(few.buffers.len(), 5);
        assert_eq!(few.buffers[0].copy_hotkey, "F13");
        assert_eq!(few.buffers[1], CopyBufferItem::default());
        assert_eq!(few.restore_delay_ms, MAX_RESTORE_DELAY_MS);

        let mut many = CopyBufferSettings { buffers: vec![CopyBufferItem { play_sound_on_copy: true, ..Default::default() }; 40], restore_delay_ms: 0 };
        assert_eq!(many.hotkeys().count(), 15, "extra buffers are never used, whether the options were tidied or not");
        assert!(many.plays_sound(4));
        assert!(!many.plays_sound(5) && !many.plays_sound(usize::MAX));
        many.normalize();
        assert_eq!(many.buffers.len(), 5);
        assert_eq!(many.restore_delay_ms, 0);

        let mut none = CopyBufferSettings { buffers: Vec::new(), restore_delay_ms: 750 };
        assert_eq!(none.hotkeys().count(), 0);
        assert!(!none.plays_sound(0));
        none.normalize();
        assert_eq!(none, CopyBufferSettings::default());
    }

    #[test]
    fn settings_files_from_before_copy_buffers_still_load() {
        use crate::Settings;
        // A file written by an earlier version has no `copy_buffers` at all.
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7, "hotkey_activate": "Ctrl+Backquote"}"#).unwrap();
        assert_eq!(old.copy_buffers, CopyBufferSettings::default());
        assert_eq!(old.max_entries, 7);

        // A partial one is filled in and normalising completes the list of buffers.
        let mut partial: Settings =
            serde_json::from_str(r#"{"copy_buffers": {"buffers": [{"copy_hotkey": "Ctrl+Alt+KeyC"}, {"play_sound_on_copy": true, "future": 1}]}}"#).unwrap();
        partial.normalize();
        assert_eq!(partial.copy_buffers.buffers.len(), 5);
        assert_eq!(partial.copy_buffers.buffers[0].copy_hotkey, "Ctrl+Alt+KeyC");
        assert!(partial.copy_buffers.buffers[0].paste_hotkey.is_empty());
        assert!(partial.copy_buffers.buffers[1].play_sound_on_copy);
        assert_eq!(partial.copy_buffers.restore_delay_ms, 750);

        // What is saved loads again unchanged.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut settings = Settings::default();
        settings.copy_buffers.buffers[3] = CopyBufferItem {
            copy_hotkey: "Ctrl+Alt+Digit4".into(),
            paste_hotkey: "Alt+Digit4".into(),
            cut_hotkey: "Ctrl+Shift+Digit4".into(),
            play_sound_on_copy: true,
        };
        settings.copy_buffers.restore_delay_ms = 1200;
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"copy_buffers\""));

        // A delay out of range in the file is clamped on loading.
        std::fs::write(&path, r#"{"copy_buffers": {"restore_delay_ms": 99999999, "buffers": []}}"#).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded.copy_buffers.restore_delay_ms, MAX_RESTORE_DELAY_MS);
        assert_eq!(loaded.copy_buffers.buffers.len(), 5);
    }

    // ---- the history ----------------------------------------------------------------------------------

    #[cfg(feature = "store")]
    mod history {
        use crate::Error;
        use crate::copy_buffer::BUFFER_COUNT;
        use crate::model::ClipContent;
        use crate::store::{AddOptions, ListScope, StickyOp, Store};

        fn add(store: &mut Store, text: &str) -> i64 {
            store.add_clip(&ClipContent::from_text(text), &AddOptions::default()).unwrap().id()
        }

        fn rows(store: &Store) -> i64 {
            store.connection().query_row("SELECT COUNT(*) FROM copy_buffers", [], |r| r.get(0)).unwrap()
        }

        #[test]
        fn a_buffer_holds_one_clip_and_a_clip_can_be_in_several_buffers() {
            let mut store = Store::open_in_memory().unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![]);
            for buffer in 0..BUFFER_COUNT {
                assert_eq!(store.copy_buffer_clip(buffer).unwrap(), None);
            }
            let a = add(&mut store, "a");
            let b = add(&mut store, "b");
            store.set_copy_buffer(0, a).unwrap();
            store.set_copy_buffer(4, a).unwrap();
            store.set_copy_buffer(2, b).unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![(0, a), (2, b), (4, a)]);
            // Filling a buffer again replaces what it held.
            store.set_copy_buffer(0, b).unwrap();
            assert_eq!(store.copy_buffer_clip(0).unwrap(), Some(b));
            assert_eq!(store.copy_buffer_clip(1).unwrap(), None);
            assert_eq!(rows(&store), 3);
            // The clip itself is an ordinary clip of the history.
            assert_eq!(store.count().unwrap(), 2);
            assert_eq!(store.content(b).unwrap().text(), Some("b"));
        }

        #[test]
        fn buffers_and_clips_that_do_not_exist_are_refused() {
            let mut store = Store::open_in_memory().unwrap();
            let a = add(&mut store, "a");
            for buffer in [BUFFER_COUNT, BUFFER_COUNT + 1, 1 << 40, usize::MAX] {
                assert!(matches!(store.set_copy_buffer(buffer, a), Err(Error::Invalid(_))), "buffer {buffer}");
                assert!(matches!(store.copy_buffer_clip(buffer), Err(Error::Invalid(_))), "buffer {buffer}");
            }
            for clip in [0, -1, a + 1, i64::MIN, i64::MAX] {
                assert!(matches!(store.set_copy_buffer(0, clip), Err(Error::NotFound(_))), "clip {clip}");
            }
            assert_eq!(rows(&store), 0);
            // A refused clip does not empty a buffer that was filled.
            store.set_copy_buffer(0, a).unwrap();
            assert!(store.set_copy_buffer(0, a + 1).is_err());
            assert_eq!(store.copy_buffer_clip(0).unwrap(), Some(a));
        }

        #[test]
        fn a_deleted_clip_leaves_its_buffer_empty() {
            let mut store = Store::open_in_memory().unwrap();
            let a = add(&mut store, "a");
            let b = add(&mut store, "b");
            store.set_copy_buffer(0, a).unwrap();
            store.set_copy_buffer(1, a).unwrap();
            store.set_copy_buffer(2, b).unwrap();
            store.delete_clips(&[a]).unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![(2, b)]);
            assert_eq!(store.copy_buffer_clip(0).unwrap(), None);
            assert_eq!(rows(&store), 1, "nothing is left pointing at the deleted clip");
            // The buffer can be filled again.
            store.set_copy_buffer(0, b).unwrap();
            assert_eq!(store.copy_buffer_clip(0).unwrap(), Some(b));
        }

        #[test]
        fn an_auto_deleted_clip_leaves_its_buffer_empty() {
            // As in Ditto, being in a copy buffer does not protect a clip from auto-delete.
            let mut store = Store::open_in_memory().unwrap();
            let old = add(&mut store, "old");
            let kept = add(&mut store, "sticky");
            store.set_sticky(kept, StickyOp::Top, ListScope::Main).unwrap();
            for i in 0..5 {
                add(&mut store, &format!("newer {i}"));
            }
            store.set_copy_buffer(0, old).unwrap();
            store.set_copy_buffer(1, kept).unwrap();
            assert_eq!(store.enforce_retention(Some(3), None).unwrap(), 3);
            assert_eq!(store.copy_buffers().unwrap(), vec![(1, kept)]);
            assert_eq!(rows(&store), 1);

            // "Clear History" and expiry behave the same.
            let another = add(&mut store, "another");
            store.set_copy_buffer(3, another).unwrap();
            store.clear_history().unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![(1, kept)]);
            let aged = add(&mut store, "aged");
            store.set_copy_buffer(4, aged).unwrap();
            store.connection().execute("UPDATE clips SET last_used_at = 0 WHERE id = ?1", [aged]).unwrap();
            store.enforce_retention(None, Some(5)).unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![(1, kept)]);
            assert_eq!(rows(&store), 1);
        }

        #[test]
        fn a_buffer_follows_its_clip_when_the_clip_is_edited_or_moved() {
            let mut store = Store::open_in_memory().unwrap();
            let a = add(&mut store, "before");
            store.set_copy_buffer(0, a).unwrap();
            store.update_text(a, "after", 500).unwrap();
            let group = store.create_group("Work", None).unwrap();
            store.move_to_group(&[a], Some(group)).unwrap();
            assert_eq!(store.copy_buffer_clip(0).unwrap(), Some(a));
            assert_eq!(store.content(a).unwrap().text(), Some("after"));
            // Deleting the group with its clips empties the buffer.
            store.delete_group(group, true).unwrap();
            assert_eq!(store.copy_buffer_clip(0).unwrap(), None);
            assert_eq!(rows(&store), 0);
        }

        #[test]
        fn buffers_are_kept_when_the_history_is_closed_and_opened_again() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("history.db");
            let (a, b) = {
                let mut store = Store::open(&path).unwrap();
                let a = add(&mut store, "a");
                let b = add(&mut store, "b");
                store.set_copy_buffer(1, a).unwrap();
                store.set_copy_buffer(3, b).unwrap();
                (a, b)
            };
            for _ in 0..2 {
                let store = Store::open(&path).unwrap();
                assert_eq!(store.copy_buffers().unwrap(), vec![(1, a), (3, b)]);
            }
            // A backup carries the buffers with it.
            let backup = dir.path().join("backup.db");
            Store::open(&path).unwrap().backup_to(&backup).unwrap();
            assert_eq!(Store::open(&backup).unwrap().copy_buffers().unwrap(), vec![(1, a), (3, b)]);
        }

        #[test]
        fn a_history_made_before_copy_buffers_gets_the_table() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("history.db");
            let a = {
                let mut store = Store::open(&path).unwrap();
                let a = add(&mut store, "from an earlier version");
                // As an earlier version left it: no such table.
                store.connection().execute_batch("DROP TABLE copy_buffers").unwrap();
                a
            };
            let mut store = Store::open(&path).unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![]);
            store.set_copy_buffer(0, a).unwrap();
            assert_eq!(store.copy_buffer_clip(0).unwrap(), Some(a));
            assert_eq!(store.summary(a).unwrap().description, "from an earlier version");
        }

        #[test]
        fn an_earlier_version_can_still_use_the_history() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("history.db");
            let (a, b) = {
                let mut store = Store::open(&path).unwrap();
                let a = add(&mut store, "a");
                let b = add(&mut store, "b");
                store.set_copy_buffer(0, a).unwrap();
                store.set_copy_buffer(1, b).unwrap();
                (a, b)
            };
            {
                // What an earlier version does: the schema version it expects, its own tables
                // only, and deleting a clip with foreign keys on, as it opens the database.
                let conn = rusqlite::Connection::open(&path).unwrap();
                conn.pragma_update(None, "foreign_keys", true).unwrap();
                let version: String = conn.query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).unwrap();
                assert_eq!(version, "1");
                assert_eq!(conn.query_row("SELECT COUNT(*) FROM clips", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
                assert_eq!(conn.execute("DELETE FROM clips WHERE id IN (?1)", [a]).unwrap(), 1);
            }
            let store = Store::open(&path).unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![(1, b)]);
            assert_eq!(rows(&store), 1);
        }

        #[test]
        fn a_row_left_pointing_at_nothing_reads_as_an_empty_buffer() {
            // Some other tool deleted a clip without foreign keys, or wrote rows of its own.
            let mut store = Store::open_in_memory().unwrap();
            let a = add(&mut store, "a");
            store.set_copy_buffer(0, a).unwrap();
            {
                let conn = store.connection();
                conn.pragma_update(None, "foreign_keys", false).unwrap();
                conn.execute("DELETE FROM clips WHERE id = ?1", [a]).unwrap();
                conn.execute_batch("INSERT INTO copy_buffers (buffer, clip_id) VALUES (3, 999), (-4, 1), (70, 1)").unwrap();
                conn.pragma_update(None, "foreign_keys", true).unwrap();
            }
            assert_eq!(rows(&store), 4);
            assert_eq!(store.copy_buffers().unwrap(), vec![]);
            assert_eq!(store.copy_buffer_clip(0).unwrap(), None);
            assert_eq!(store.copy_buffer_clip(3).unwrap(), None);
            // Filling the buffer replaces the stale row.
            let b = add(&mut store, "b");
            store.set_copy_buffer(0, b).unwrap();
            store.set_copy_buffer(3, b).unwrap();
            assert_eq!(store.copy_buffers().unwrap(), vec![(0, b), (3, b)]);
            // Rows for buffers that do not exist are not buffers, even if their clip does.
            store.connection().execute("UPDATE copy_buffers SET clip_id = ?1 WHERE buffer IN (-4, 70)", [b]).unwrap();
            assert_eq!(rows(&store), 4);
            assert_eq!(store.copy_buffers().unwrap(), vec![(0, b), (3, b)]);
        }
    }
}
