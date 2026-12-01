//! Custom clipboard formats on the system's clipboard: listing them, reading them for the
//! history and putting them back (Ditto: `CAddType::AddCurrentClipboardTypes`,
//! `CClip::LoadFromClipboard` and `COleClipSource::PutFormatOnClipboard`). Which formats those
//! are, and what a name can be, is in [`ditto_core::custom_formats`].
//!
//! Everything that is decided is decided against [`FormatSource`], a small view of a clipboard,
//! so that it is tested with a fake: no test comes near the real one. The real one is each
//! system's own:
//!
//! * **Windows**: the Win32 clipboard itself. A format's size is known before it is copied.
//! * **macOS**: the pasteboard itself. Of several items the first that has the type is read.
//! * **Linux**: the clipboard library in use. Its limits are in `linux.rs`.
//!
//! # Secrets
//!
//! A copy that carries a mark of [`clipboard::PRIVACY_MARKERS`] is not saved, and none of its
//! custom formats is read: not for being in the list, and not with "Skip copies that password
//! managers mark as secret" switched off either. The marks are looked for by this module itself
//! and the clipboard is looked at again when everything has been read, because a password may
//! be copied while an earlier copy is being read.

use std::fmt;
use std::time::Duration;

use clipboard_rs::ClipboardContent;
use ditto_core::copy_buffer::SavedClipboard;
use ditto_core::custom_formats::{self as formats, CustomFormats, MAX_TOTAL_BYTES, System};
use ditto_core::model::{self, ClipContent, ClipFormat};

use crate::clipboard::{self, ReadOptions, ReadOutcome, SELF_MARKER};
use crate::{PlatformError, Result, clipboard_context};

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod native;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod native;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[path = "linux.rs"]
mod native;

/// How often a format is asked for that is there but has no data yet, and how long is waited in
/// between (Ditto: "Tried to get data for type").
const TRIES: u32 = 2;
const PAUSE: Duration = Duration::from_millis(5);

/// The mark that tells by its value, a DWORD, whether a copy may be kept: 0 says it may not.
const HISTORY_MARK: &str = "CanIncludeInClipboardHistory";
/// The mark that concerns other computers only.
const CLOUD_MARK: &str = "CanUploadToCloudClipboard";

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn err(e: impl fmt::Display) -> PlatformError {
    PlatformError::Clipboard(e.to_string())
}

// ---- a clipboard ------------------------------------------------------------------------------

/// What there is of one format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// More than was asked for: this many bytes.
    TooLarge(u64),
    Data(Vec<u8>),
}

/// A clipboard, as far as custom formats are concerned.
pub trait FormatSource {
    /// A number that is another one once another copy is on the clipboard.
    fn stamp(&mut self) -> Result<u64>;
    /// The names of the formats there are. None of them is read for this.
    fn names(&mut self) -> Result<Vec<String>>;
    /// The bytes of one format, if there are no more than `limit`.
    fn read(&mut self, name: &str, limit: usize) -> Result<Found>;
    /// The text of the copy, whether or not text is saved.
    fn text(&mut self) -> Option<String>;
}

/// The system's clipboard.
pub fn open() -> Result<impl FormatSource> {
    native::Native::open()
}

/// The names of the formats on the clipboard now (Ditto: "Current Clipboard Types"). Only the
/// names are asked for: no format is read.
pub fn names() -> Result<Vec<String>> {
    match open()?.names() {
        // X11 and Wayland report a clipboard with nothing on it as an error.
        Err(e) if System::CURRENT == System::Linux => {
            log::debug!("the formats on the clipboard could not be listed: {e}");
            Ok(Vec::new())
        }
        names => names,
    }
}

/// For [`FormatSource::text`]: the text as [`clipboard::read`] reads it, never that of a copy
/// marked as secret.
fn clipboard_text() -> Option<String> {
    let only_text = ReadOptions { text: true, html: false, rtf: false, images: false, files: false, max_bytes: 0, respect_privacy_markers: true, include_own_writes: false };
    match clipboard::read(&only_text) {
        Ok(ReadOutcome::Content(content)) => content.text().map(str::to_string),
        _ => None,
    }
}

/// A stamp for systems that have no number for it: made of the names and of `seed`.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn stamp_of(seed: u64, names: &[String]) -> u64 {
    let mut hash = ditto_core::hash::Fnv64::new();
    hash.write(&seed.to_le_bytes());
    for name in names {
        hash.write(name.as_bytes());
        hash.write(&[0]);
    }
    hash.finish()
}

// ---- reading ----------------------------------------------------------------------------------

/// A copy as it was read for the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub outcome: ReadOutcome,
    /// What the clip is called if not by its own formats. Ditto calls a copy by its text even
    /// where text is not saved: only then is this set.
    pub description: Option<String>,
}

impl Copied {
    fn plain(outcome: ReadOutcome) -> Copied {
        Copied { outcome, description: None }
    }
}

/// Read a copy for the history: what `read_rest` reads of it ([`clipboard::read`]) and, beside
/// that, the custom formats of `list`. As in Ditto one of them alone makes a clip, and one
/// larger than the user's limit keeps the whole copy from being saved.
pub fn read(source: &mut dyn FormatSource, list: &CustomFormats, options: &ReadOptions, read_rest: impl FnOnce() -> Result<ReadOutcome>) -> Result<Copied> {
    read_on(System::CURRENT, source, list, options, read_rest)
}

fn read_on(system: System, source: &mut dyn FormatSource, list: &CustomFormats, options: &ReadOptions, read_rest: impl FnOnce() -> Result<ReadOutcome>) -> Result<Copied> {
    if list.is_empty() {
        return Ok(Copied::plain(read_rest()?));
    }
    let stamp = source.stamp().ok();
    let mut content = match read_rest()? {
        ReadOutcome::Content(content) => content,
        ReadOutcome::Empty => ClipContent::new(),
        // Ditto-RS's own copy, a secret or one that is too large: nothing more is read of it.
        other => return Ok(Copied::plain(other)),
    };
    let alone = content.is_empty();
    let found = match gather(system, source, list, options, stamp) {
        Ok(found) => found,
        Err(Unread::TooLarge(size)) => return Ok(Copied::plain(ReadOutcome::TooLarge(size))),
        Err(Unread::Failed(e)) => {
            log::warn!("could not read the custom formats of a copy: {e}");
            Vec::new()
        }
    };
    let text = if alone && !found.is_empty() && !options.text { text_of(source, stamp) } else { None };
    for format in found {
        content.set(&format.name, format.data);
    }
    if content.is_empty() {
        return Ok(Copied::plain(ReadOutcome::Empty));
    }
    if exceeds(options, content.total_size()) {
        return Ok(Copied::plain(ReadOutcome::TooLarge(content.total_size() as u64)));
    }
    Ok(Copied { outcome: ReadOutcome::Content(content), description: text })
}

/// The text of a copy whose text is not saved, to call the clip by. Only if it is still the
/// same copy.
fn text_of(source: &mut dyn FormatSource, stamp: Option<u64>) -> Option<String> {
    let text = source.text().filter(|text| !text.trim().is_empty())?;
    is_still(source, stamp).then_some(text)
}

/// The user's limit ("Skip copies larger than").
fn exceeds(options: &ReadOptions, size: usize) -> bool {
    options.max_bytes > 0 && size as u64 > options.max_bytes
}

/// Whether the copy with this stamp is still the one on the clipboard. Without a stamp there is
/// no telling.
fn is_still(source: &mut dyn FormatSource, stamp: Option<u64>) -> bool {
    stamp.is_some() && source.stamp().ok() == stamp
}

enum Unread {
    /// A format is larger than the user's limit.
    TooLarge(u64),
    Failed(PlatformError),
}

/// Whether a copy carries a mark that keeps it out of clipboard programs.
fn is_marked(source: &mut dyn FormatSource, names: &[String]) -> bool {
    names.iter().filter(|name| formats::is_mark(name) && !name.eq_ignore_ascii_case(CLOUD_MARK)).any(|name| {
        if !name.eq_ignore_ascii_case(HISTORY_MARK) {
            return true;
        }
        // Only a value that can be read and is not 0 lets the copy be kept.
        !matches!(source.read(name, 64), Ok(Found::Data(value)) if value.len() >= 4 && value[..4] != [0; 4])
    })
}

/// The custom formats of the copy `stamp` belongs to. They are dropped when another copy has
/// taken its place by the time they are read: that one has its own turn.
fn gather(system: System, source: &mut dyn FormatSource, list: &CustomFormats, options: &ReadOptions, stamp: Option<u64>) -> std::result::Result<Vec<ClipFormat>, Unread> {
    let names = source.names().map_err(Unread::Failed)?;
    let own = !options.include_own_writes && names.iter().any(|name| name == SELF_MARKER);
    if own || is_marked(source, &names) {
        return Ok(Vec::new());
    }
    let found = read_listed(system, source, list, &names, options)?;
    if !found.is_empty() && !is_still(source, stamp) {
        log::debug!("another copy came in while the custom formats were read: they are dropped");
        return Ok(Vec::new());
    }
    Ok(found)
}

/// Read the formats of the list that are on the clipboard, within the limits of a clip.
fn read_listed(system: System, source: &mut dyn FormatSource, list: &CustomFormats, names: &[String], options: &ReadOptions) -> std::result::Result<Vec<ClipFormat>, Unread> {
    let mut found: Vec<ClipFormat> = Vec::new();
    let mut room = MAX_TOTAL_BYTES;
    for name in list.wanted(system, names) {
        let limit = system.max_format_bytes().min(room);
        match read_patiently(source, &name, limit) {
            Ok(Found::Data(data)) if exceeds(options, data.len()) => return Err(Unread::TooLarge(data.len() as u64)),
            Ok(Found::TooLarge(size)) if options.max_bytes > 0 && size > options.max_bytes => return Err(Unread::TooLarge(size)),
            Ok(Found::Data(data)) if !data.is_empty() && data.len() <= limit => {
                room -= data.len();
                found.push(ClipFormat { name, data });
            }
            Ok(Found::TooLarge(size)) => log::info!("not saving the format {name:?} of a copy: {size} bytes are more than a clip can have of it ({limit})"),
            // Ditto: "Data length is 0 for type".
            Ok(_) => log::debug!("the format {name:?} of a copy has no data"),
            Err(e) => log::debug!("the format {name:?} of a copy could not be read: {e}"),
        }
    }
    Ok(found)
}

fn read_patiently(source: &mut dyn FormatSource, name: &str, limit: usize) -> Result<Found> {
    for _ in 1..TRIES {
        match source.read(name, limit) {
            Ok(Found::Nothing) => std::thread::sleep(PAUSE),
            found => return found,
        }
    }
    source.read(name, limit)
}

/// Remember the clipboard so that it can be put back (Ditto: `CClipboardSaveRestore::Save`,
/// which keeps every format): what `save_rest` saves ([`clipboard::save`]) and the custom
/// formats of `list`. This is only held in memory, so what was marked as secret is remembered
/// like the rest, marks and all.
pub fn save(source: &mut dyn FormatSource, list: &CustomFormats, save_rest: impl FnOnce() -> Result<SavedClipboard>) -> Result<SavedClipboard> {
    save_on(System::CURRENT, source, list, save_rest)
}

fn save_on(system: System, source: &mut dyn FormatSource, list: &CustomFormats, save_rest: impl FnOnce() -> Result<SavedClipboard>) -> Result<SavedClipboard> {
    let stamp = source.stamp().ok();
    let mut saved = save_rest()?;
    if list.is_empty() {
        return Ok(saved);
    }
    let everything = ReadOptions { max_bytes: 0, ..ReadOptions::default() };
    let found = match source.names() {
        Ok(names) => read_listed(system, source, list, &names, &everything).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    if is_still(source, stamp) {
        for format in found {
            saved.content.set(&format.name, format.data);
        }
    }
    Ok(saved)
}

// ---- writing ----------------------------------------------------------------------------------

/// Whether the clipboard can hold any of a clip's custom formats.
pub(crate) fn any(content: &ClipContent) -> bool {
    formats::writable(System::CURRENT, content).next().is_some()
}

/// How a clip's custom formats get on the clipboard: what goes there in one with everything
/// else, and what is added once that is done.
struct Plan {
    items: Vec<ClipboardContent>,
    afterwards: Vec<ClipFormat>,
}

/// On Windows they are added afterwards, for three reasons: clipboard-rs closes the clipboard
/// when it has set a picture, so that nothing after it arrives; it does not know Windows' own
/// formats (`CF_DIF`); and a name of exactly 52 characters makes it panic. Our mark goes with
/// them if it is among `items`, because after a picture it has not arrived either.
fn plan(system: System, mut items: Vec<ClipboardContent>, content: &ClipContent) -> Plan {
    let formats = formats::writable(system, content);
    let mut afterwards = Vec::new();
    if system == System::Windows {
        afterwards.extend(formats.cloned());
        if !afterwards.is_empty() && items.iter().any(|item| matches!(item, ClipboardContent::Other(name, _) if name == SELF_MARKER)) {
            afterwards.push(ClipFormat { name: SELF_MARKER.into(), data: b"1".to_vec() });
        }
    } else {
        items.extend(formats.map(|format| ClipboardContent::Other(format.name.clone(), format.data.clone())));
    }
    Plan { items, afterwards }
}

/// Put what `make` makes on the clipboard, and with it the custom formats of `content`, the
/// clip it is made of.
pub(crate) fn set(mut make: impl FnMut() -> Vec<ClipboardContent>, content: &ClipContent) -> Result<()> {
    let mut afterwards = Vec::new();
    clipboard_context::write(|| {
        let plan = plan(System::CURRENT, make(), content);
        afterwards = plan.afterwards;
        plan.items
    })?;
    if afterwards.is_empty() {
        return Ok(());
    }
    match native::add(&afterwards) {
        // The rest of the clip is on the clipboard and can be pasted.
        Err(e) if model::formats::ALL.iter().any(|name| content.get(name).is_some_and(|data| !data.is_empty())) => {
            log::warn!("the custom formats of a clip could not be put on the clipboard: {e}");
            Ok(())
        }
        result => result,
    }
}

#[cfg(test)]
mod tests;
