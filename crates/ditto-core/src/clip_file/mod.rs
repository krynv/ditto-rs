//! Exported clips: the `.dto` files of Ditto's "Export Clip(s)" and "Import Clip(s)"
//! (Clip_ImportExport.cpp and `CClipIDs::Export`).
//!
//! Such a file is an SQLite database with UTF-16 text (`CClipIDs::CreateExportSqliteDB`):
//!
//! ```sql
//! CREATE TABLE Main(lID INTEGER PRIMARY KEY AUTOINCREMENT, lVersion INTEGER, mText TEXT);
//! CREATE TABLE Data(lID INTEGER PRIMARY KEY AUTOINCREMENT, lParentID INTEGER,
//!   strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB);
//! ```
//!
//! `Main` has a row for each clip: the version of the format, which is 1, and the description.
//! `Data` has a row for each clipboard format of a clip: the name Ditto has for it, the size of
//! its bytes and the bytes, compressed with zlib. They are the ones Windows has on the clipboard,
//! so the conversion is the one clips go through on the network ([`crate::net::formats`]), with
//! the file lists that are left out there and the files that are kept with a clip
//! ([`crate::clip_tools::file_contents`]).
//!
//! Nothing else is in the file. An imported clip therefore has no group, hot key, quick paste
//! text or sticky setting, and its date is that of the import, in Ditto as here.
//!
//! The clips are in the file as they were in the list, the top one first. They are imported from
//! the last to the first and each becomes the top of the list, which puts them back in order.

use std::path::Path;

use crate::i18n::{Message, mark};
use crate::model::{ClipContent, png_dimensions};
use crate::{Error, Result, formats, text, transform};

mod convert;
mod read;
#[cfg(test)]
mod tests;
mod uri;
mod write;

pub use read::{ExportedClip, Reader, is_export};
pub use write::Writer;

/// One clipboard format under Ditto's name for it, with the bytes Ditto keeps for it.
pub type FileFormat = (String, Vec<u8>);

/// What the files end in.
pub const EXTENSION: &str = "dto";
/// `CURRENT_EXPORT_VERSION`.
pub const EXPORT_VERSION: i64 = 1;
/// Problems kept for the log.
const MAX_PROBLEMS: usize = 20;

/// Whether the file is one of exported clips by its name (see [`is_export`] for what is in it).
pub fn has_name_of_export(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

/// What a file may hold. Ditto has no limits. A file that goes beyond one of those for the whole
/// file is refused before anything of it is saved; a format or a clip that is too large is left
/// out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub max_file_bytes: u64,
    pub max_clips: usize,
    /// Formats of all clips together.
    pub max_formats: usize,
    pub max_formats_per_clip: usize,
    /// One format, uncompressed. It takes several times as much memory while it is converted, and
    /// next to nothing in the file if it is made for that. Pictures may be larger: an 8K screenshot
    /// is 127 MB.
    pub max_format_bytes: u64,
    pub max_picture_bytes: u64,
    /// One clip, uncompressed. It is in memory as a whole.
    pub max_clip_bytes: u64,
    /// The whole file, uncompressed. It is never in memory as a whole.
    pub max_total_bytes: u64,
    /// What an import adds to the history. Most of what is in a file are uncompressed pictures,
    /// which are saved as PNG.
    pub max_stored_bytes: u64,
    /// Pixels of all pictures together. A picture of any size compresses to next to nothing, and
    /// each one is decoded to draw its thumbnail.
    pub max_pixels: u64,
    /// Steps SQLite may take (instructions of its virtual machine) to list what is in the file.
    pub max_steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // Any file that keeps to the other limits is smaller than this.
            max_file_bytes: 5 << 30,
            max_clips: 10_000,
            max_formats: 100_000,
            max_formats_per_clip: 64,
            max_format_bytes: 32 << 20,
            max_picture_bytes: 128 << 20,
            max_clip_bytes: 256 << 20,
            max_total_bytes: 4 << 30,
            max_stored_bytes: 1 << 30,
            max_pixels: 4_000_000_000,
            max_steps: 20_000_000,
        }
    }
}

impl Limits {
    /// How large the format `name` may be.
    fn for_format(&self, name: &str) -> u64 {
        if convert::is_picture(name) { self.max_picture_bytes } else { self.max_format_bytes }
    }
}

/// What became of the clips of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Saved to the history, or found in it and moved to the top.
    pub imported: usize,
    pub failed: usize,
    /// Why clips and formats were left out, for the log.
    pub problems: Vec<String>,
}

impl ImportReport {
    fn problem(&mut self, what: String) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(what);
        }
    }
}

/// Ditto's `ImportFromSqliteDB` to the history: every clip of the file, the last one first, is
/// handed to `save` with its description. `save` is expected to make it the top of the list, or
/// to move it there if the history has it already (`CClip::AddToDB`).
///
/// Nothing is held while a clip is read and converted, which can take a moment, so `save` can
/// lock the history for as long as it takes to save one clip.
pub fn import(clips: Reader, description_chars: usize, mut save: impl FnMut(&ClipContent, &str) -> Result<()>) -> ImportReport {
    let mut report = ImportReport::default();
    let (total, limits) = (clips.len(), clips.limits().clone());
    let (mut pixels, mut stored) = (0u64, 0u64);
    for (index, clip) in clips.enumerate() {
        let left = total - index;
        let names: Vec<String> = clip.formats.iter().map(|(name, _)| name.clone()).collect();
        let (content, problems) = convert::from_file(clip.formats);
        for problem in clip.problems.into_iter().chain(problems) {
            report.problem(problem);
        }
        if content.is_empty() {
            let names = names.join(", ");
            report.problem(format!("a clip has no format that can be used here: {:?}", text::truncate_chars(&names, 200)));
            report.failed += 1;
            continue;
        }
        if let Some((width, height)) = content.png().and_then(png_dimensions) {
            pixels = pixels.saturating_add(u64::from(width) * u64::from(height));
        }
        stored = stored.saturating_add(content.total_size() as u64);
        if pixels > limits.max_pixels || stored > limits.max_stored_bytes {
            report.problem("the file holds more than can be imported at once: the rest was left out".into());
            report.failed += left;
            break;
        }
        let description = convert::description(&clip.description, &names, &content, description_chars);
        match save(&content, &description) {
            Ok(()) => report.imported += 1,
            Err(e) => {
                // The history cannot take it (the disk is full, say), so it will not take the rest.
                report.problem(format!("could not save a clip: {e}"));
                report.failed += left;
                break;
            }
        }
    }
    report
}

/// Ditto's `ImportFromSqliteDB` to the clipboard, for a file named on the command line: the clip
/// with every format it has if there is one in the file. Of several clips the text is put
/// together, one per line, and nothing else (`PlaceCF_TEXT_AND_CF_UNICODETEXT_OnClipboard`).
pub fn clipboard_content(clips: Reader) -> Result<ClipContent> {
    let nothing = || Error::Message(Message::new(mark("nothing in the file can be used here")));
    let limit = clips.limits().max_format_bytes;
    let one = clips.len() == 1;
    let mut text = String::new();
    for clip in clips {
        let (content, problems) = convert::from_file(clip.formats);
        for problem in clip.problems.iter().chain(&problems) {
            log::info!("exported clip: {problem}");
        }
        if one {
            return if content.is_empty() { Err(nothing()) } else { Ok(content) };
        }
        let Some(more) = content.text().filter(|t| !t.is_empty()) else { continue };
        if (text.len() + more.len()) as u64 > limit {
            return Err(Error::Message(Message::new(mark("the text of the clips is too long for the clipboard"))));
        }
        if !text.is_empty() {
            text.push_str(transform::LINE_ENDING);
        }
        text.push_str(more);
    }
    if text.is_empty() {
        return Err(if one { nothing() } else { Error::Message(Message::new(mark("the clips in the file have no text to put on the clipboard"))) });
    }
    Ok(ClipContent::new().with(formats::TEXT, text.into_bytes()))
}

/// What became of the clips that were to be exported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportReport {
    pub exported: usize,
    /// Clips that are gone or have nothing Ditto would know what to do with.
    pub skipped: usize,
}

/// Ditto's `CClipIDs::Export`: write the clips `ids`, in that order, to the file `path`. `load`
/// hands out a clip's description and content, or an error if the clip is gone.
///
/// The file is written beside `path` under another name and takes its place when it is whole, so
/// that a file that was there stays until then. With nothing to export it is left alone.
pub fn export(path: &Path, ids: &[i64], mut load: impl FnMut(i64) -> Result<(String, ClipContent)>) -> Result<ExportReport> {
    let mut report = ExportReport::default();
    let mut writer = Writer::create(path)?;
    for &id in ids {
        let written = match load(id) {
            Ok((description, content)) => writer.add(&description, &content)?,
            Err(e) => {
                log::info!("not exporting clip {id}: {e}");
                false
            }
        };
        if written {
            report.exported += 1;
        } else {
            report.skipped += 1;
        }
    }
    if report.exported == 0 {
        return Err(Error::Message(Message::new(mark("the selected clips have nothing that can be exported"))));
    }
    writer.finish()?;
    Ok(report)
}

/// A number of bytes for people: "2 GB".
fn size_text(bytes: u64) -> String {
    let units = [("GB", 30), ("MB", 20), ("KB", 10)];
    match units.iter().find(|(_, shift)| bytes >> shift > 0) {
        Some((unit, shift)) => format!("{} {unit}", bytes >> shift),
        None => format!("{bytes} B"),
    }
}
