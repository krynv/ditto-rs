//! Custom formats on Windows: formats registered with `RegisterClipboardFormat`, and those of
//! Windows' own that hold data. With clipboard-win, which clipboard-rs uses here too.

use clipboard_win::{Clipboard, EnumFormats, get_owner, raw};
use ditto_core::custom_formats::{windows_format_id, windows_format_name};
use ditto_core::model::ClipFormat;

use super::{FormatSource, Found, clipboard_text, err, stamp_of};
use crate::Result;

/// How often the clipboard is asked for, five milliseconds apart, while another program has it
/// open. Everything that watches the clipboard opens it when it has changed.
const ATTEMPTS: usize = 40;
/// More formats than any program offers. There are no more names than that to look through.
const MAX_NAMES: usize = 1000;

/// Open the clipboard. It is closed when what this returns goes.
fn open() -> Result<Clipboard> {
    Clipboard::new_attempts(ATTEMPTS).map_err(err)
}

/// Ditto's `GetFormatName`. Formats without a name (those of one program, drawing handles) have
/// none to be known by.
fn name_of(format: u32) -> Option<String> {
    windows_format_name(format).map(str::to_string).or_else(|| raw::format_name_big(format))
}

/// Ditto's `GetFormatID`: Windows' own format of that name, or the one registered under it.
fn id_of(name: &str) -> Result<u32> {
    if let Some(format) = windows_format_id(name) {
        return Ok(format);
    }
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // `register_format` cannot register a name of exactly 52 characters.
    // SAFETY: the name ends with a NUL and lives until the call returns.
    let format = unsafe { raw::register_raw_format(&wide) };
    format.map(|format| format.get()).ok_or_else(|| err(std::io::Error::last_os_error()))
}

pub struct Native;

impl Native {
    pub fn open() -> Result<Native> {
        Ok(Native)
    }
}

impl FormatSource for Native {
    /// Windows has a number for this (`GetClipboardSequenceNumber`), but it also changes when a
    /// program hands over data it had promised: each time such a format is read.
    fn stamp(&mut self) -> Result<u64> {
        let owner = get_owner().map_or(0, |owner| owner.as_ptr() as usize as u64);
        Ok(stamp_of(owner, &self.names()?))
    }

    /// Only the numbers of the formats are gone through.
    fn names(&mut self) -> Result<Vec<String>> {
        let _open = open()?;
        Ok(EnumFormats::new().take(MAX_NAMES).filter_map(name_of).collect())
    }

    /// Formats that are no global memory are refused by their names
    /// (`ditto_core::custom_formats`), so there is none here.
    fn read(&mut self, name: &str, limit: usize) -> Result<Found> {
        let format = id_of(name)?;
        let _open = open()?;
        // Looked at before it is copied.
        let Some(size) = raw::size(format) else { return Ok(Found::Nothing) };
        if size.get() > limit {
            return Ok(Found::TooLarge(size.get() as u64));
        }
        let mut data = Vec::new();
        raw::get_vec(format, &mut data).map_err(err)?;
        Ok(Found::Data(data))
    }

    fn text(&mut self) -> Option<String> {
        clipboard_text()
    }
}

/// Add formats to what clipboard-rs has just put on the clipboard (Ditto: `CacheGlobalData` for
/// each of a clip's formats). What cannot be added is left out; it is an error when nothing can.
pub fn add(formats: &[ClipFormat]) -> Result<()> {
    let _open = open()?;
    // clipboard-rs writes without a window, so what it wrote belongs to none. Anything else has
    // come in since and is another program's copy, which nothing must be added to.
    if get_owner().is_some() {
        return Err(err("another program has put something on the clipboard meanwhile"));
    }
    let mut added = 0;
    let mut problem = None;
    for format in formats {
        match id_of(&format.name).and_then(|id| raw::set_without_clear(id, &format.data).map_err(err)) {
            Ok(()) => added += 1,
            Err(e) => {
                log::warn!("the format {:?} could not be put on the clipboard: {e}", format.name);
                problem = Some(e);
            }
        }
    }
    match problem {
        Some(e) if added == 0 => Err(e),
        _ => Ok(()),
    }
}
