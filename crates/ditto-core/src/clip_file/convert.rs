//! A clip's formats as they are in an exported file, and back: under Ditto's names, with the bytes
//! Windows has on the clipboard for them. That is how clips travel on the network too, so the
//! conversion is shared ([`crate::net::formats`]), and what it learns to carry is carried here
//! as well. Only the file list (`CF_HDROP`) is this module's own: Ditto exports the paths.

use crate::clip_tools::file_contents;
use crate::ditto_import::parse_hdrop;
use crate::model::{ClipContent, ClipKind};
use crate::net::formats::{self as wire, CF_DIB, CF_DIBV5, CF_HDROP, PNG};
use crate::net::remote::{self, REMOTE_CF_HDROP};
use crate::text;

use super::FileFormat;

/// Paths taken from one file list. (Each is a piece of memory of its own.)
const MAX_FILES: usize = 100_000;
/// Files that are kept with a clip and go into a file of exported clips with it: a clip that has
/// more formats than `Limits::max_formats_per_clip` could not be imported again.
const MAX_KEPT_FILES: usize = 48;
/// `sizeof(DROPFILES)`.
const DROPFILES_LEN: usize = 20;
/// How the description of a file clip starts when Ditto made it (`CClip::SetDescFromType`).
const DITTO_FILES: [&str; 2] = ["Copied File - ", "Copied Files - "];

pub(super) fn is_picture(name: &str) -> bool {
    matches!(name, PNG | CF_DIB | CF_DIBV5)
}

/// The formats Ditto would hold for this clip.
pub(super) fn to_file(content: &ClipContent) -> Vec<FileFormat> {
    let mut out = wire::to_wire(content).formats;
    let files = content.files();
    if !files.is_empty() && !out.iter().any(|(name, _)| name == CF_HDROP) {
        out.push((CF_HDROP.into(), hdrop(&files)));
    }
    out.extend(content.kept_files().iter().take(MAX_KEPT_FILES).map(|file| (file_contents::FORMAT.into(), file_contents::to_ditto(file))));
    out
}

/// The clip that a Ditto (or a Ditto-RS) exported, and what of it could not be used. The content
/// is empty when nothing could.
pub(super) fn from_file(mut formats: Vec<FileFormat>) -> (ClipContent, Vec<String>) {
    let mut files = Vec::new();
    let mut elsewhere = None;
    let mut kept = Vec::new();
    let mut problems = Vec::new();
    formats.retain_mut(|(name, data)| match name.as_str() {
        CF_HDROP => {
            match file_list(data) {
                Ok(paths) => files = paths,
                Err(problem) => problems.push(problem),
            }
            false
        }
        // Says that the files of the CF_HDROP are on another computer.
        REMOTE_CF_HDROP => {
            elsewhere = Some(std::mem::take(data));
            false
        }
        // A file that Ditto has been told to keep. They come last one first.
        file_contents::FORMAT => {
            kept.splice(0..0, file_contents::from_ditto(data));
            false
        }
        _ => true,
    });
    let incoming = wire::from_wire(formats);
    problems.extend(incoming.problems);
    let mut content = incoming.content;
    match elsewhere {
        Some(marker) => match remote::from_ditto_marker(&marker, files) {
            Some(files) => content.set_remote_files(&files),
            None => problems.push("the list of files on another computer cannot be used".into()),
        },
        None if !files.is_empty() => content.set_files(&files),
        None => {}
    }
    content.add_kept_files(&kept);
    (content, problems)
}

/// The description of an imported clip: the one in the file, unless Ditto made it up for a clip
/// without text. It names such a clip after its first format ("CF_DIB"), or lists the files by
/// name and path, where the list here shows the paths.
pub(super) fn description(given: &str, names: &[String], content: &ClipContent, max_chars: usize) -> String {
    // As far as Ditto reads it.
    let given = given.split('\0').next().unwrap_or_default();
    let from_type = names.iter().any(|name| name == given.trim());
    let from_files = content.kind() == ClipKind::Files && DITTO_FILES.iter().any(|start| given.starts_with(start));
    if given.trim().is_empty() || from_type || from_files {
        content.description(max_chars)
    } else {
        text::truncate_chars(given, max_chars.max(1)).to_string()
    }
}

/// A `DROPFILES` structure and the list of paths it stands for: UTF-16, each with a NUL, and one
/// more NUL at the end.
fn hdrop(files: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(DROPFILES_LEN as u32).to_le_bytes()); // pFiles: where the list starts
    out.extend_from_slice(&[0; 12]); // pt and fNC: where the files were dropped
    out.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for file in files {
        out.extend(file.encode_utf16().flat_map(u16::to_le_bytes));
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// The paths of a `CF_HDROP`.
fn file_list(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() < DROPFILES_LEN {
        return Err("the CF_HDROP format does not hold a file list".into());
    }
    let offset = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let wide = bytes[16..20] != [0; 4];
    let list = bytes.get(offset..).unwrap_or_default();
    // Every path but the last needs its NUL. Counted before anything is made of them.
    let ends = if wide { list.chunks_exact(2).filter(|unit| *unit == [0, 0]).count() } else { list.iter().filter(|b| **b == 0).count() };
    if ends > MAX_FILES {
        return Err(format!("a file list with more than {MAX_FILES} entries is too long"));
    }
    let files = parse_hdrop(bytes);
    if files.is_empty() { Err("the CF_HDROP format does not hold a file list".into()) } else { Ok(files) }
}
