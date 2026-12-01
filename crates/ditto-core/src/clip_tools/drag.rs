//! Dragging clips out of the window (Ditto: `CQPasteWnd::OnBegindrag` and `COleClipSource`): which
//! formats are offered, what each of them holds, and the files that are made of clips that are
//! none, for a program that only takes files.
//!
//! Nothing here knows of a mouse or a window: that is `ditto_platform::drag`.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::clip_tools::file_contents;
use crate::custom_formats;
use crate::model::{ClipContent, formats};
use crate::net::received::{Folder, clean_name};
use crate::settings::Settings;
use crate::{multi_paste, transform};

/// The folder for the files that are made for a drag, inside the app's data folder (Ditto:
/// `PATH_DRAG_FILES`).
pub const FOLDER: &str = "DragFiles";
/// How long a name given with "Set Drag File Name" counts (Ditto: `GetTempDragFileName`).
pub const NAME_COUNTS_FOR: Duration = Duration::from_secs(2 * 60);
/// What several clips have in common can only be joined in these formats (Ditto: `CClipIDs::Render`).
const JOINED: [&str; 4] = [formats::TEXT, formats::HTML, formats::RTF, formats::FILES];

// ---- what is offered --------------------------------------------------------------------------

/// What a drag offers to the program it is dropped on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Offer {
    /// The formats, by the names they are stored under.
    pub formats: Vec<String>,
    /// Files are offered although the clips are none. They are made when they are asked for.
    pub make_files: bool,
}

impl Offer {
    /// Whether there is anything to drop.
    pub fn is_empty(&self) -> bool {
        self.formats.is_empty() && !self.make_files
    }

    /// Whether it can be dropped as a file.
    pub fn has_files(&self) -> bool {
        self.make_files || self.formats.iter().any(|f| f == formats::FILES)
    }

    /// Text is dropped as text, unless only files are dragged. On Windows a program takes what it
    /// can make most of. On a Mac the system's own text fields take a file rather than a text that
    /// is offered with it, and what was dragged there would be an attachment.
    pub fn text_is_text(mut self) -> Offer {
        let has_text = self.formats.iter().any(|f| [formats::TEXT, formats::HTML, formats::RTF].contains(&f.as_str()));
        self.make_files &= !has_text;
        self
    }
}

/// The formats of a clip that can be handed to another program.
fn types_of(stored: &[String]) -> Vec<String> {
    let mut types: Vec<String> = stored.iter().filter(|name| formats::ALL.contains(&name.as_str()) || custom_formats::is_custom(name)).cloned().collect();
    // Files that are kept in the history are files.
    if stored.iter().any(|name| name == file_contents::FORMAT) && !types.iter().any(|name| name == formats::FILES) {
        types.push(formats::FILES.into());
    }
    types
}

/// The formats that all of the clips have, or else those of the first (Ditto: `CClipIDs::GetTypes`).
fn types(clips: &[Vec<String>]) -> Vec<String> {
    let clips: Vec<Vec<String>> = clips.iter().map(|stored| types_of(stored)).collect();
    let Some((first, rest)) = clips.split_first() else { return Vec::new() };
    if rest.is_empty() {
        return first.clone();
    }
    let common: Vec<String> = first.iter().filter(|name| rest.iter().all(|clip| clip.contains(name))).cloned().collect();
    let mut types = if common.is_empty() { first.clone() } else { common };
    types.retain(|name| JOINED.contains(&name.as_str()));
    types
}

/// What a drag of these clips offers (Ditto: `COleClipSource::DoDelayRender`). `clips` are the
/// formats each of them is stored with, `files_only` is a drag with Ctrl held down and `file_drop`
/// the option "Add file drop when dragging clips".
pub fn offer(clips: &[Vec<String>], files_only: bool, file_drop: bool) -> Offer {
    let mut formats = types(clips);
    let are_files = formats.iter().any(|name| name == formats::FILES);
    if files_only {
        formats.retain(|name| name == formats::FILES);
    }
    let can_be_files = clips.iter().any(|stored| stored.iter().any(|name| name == formats::TEXT || name == formats::PNG));
    Offer { formats, make_files: !are_files && can_be_files && (files_only || file_drop) }
}

// ---- what is handed over ----------------------------------------------------------------------

/// What is handed over of these clips, in the order of the list: of one clip its own formats, of
/// several what a paste of them is.
pub fn content(mut clips: Vec<ClipContent>, settings: &Settings) -> ClipContent {
    if clips.len() == 1 {
        return clips.remove(0);
    }
    if settings.multi_paste_reverse {
        clips.reverse();
    }
    multi_paste::join(&clips, &transform::expand_separator(&settings.multi_paste_separator))
}

// ---- files that are made ------------------------------------------------------------------------

/// Text as it is in a file: as Ditto writes it on Windows, and as text files are elsewhere.
fn text_file(text: &str, utf16: bool) -> Vec<u8> {
    if !utf16 {
        return text.as_bytes().to_vec();
    }
    let mut out = vec![0xFF, 0xFE];
    out.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    out
}

/// The file a clip becomes: what it is called unless it is given a name, what it ends in, and what
/// is in it (Ditto: `COleClipSource::ConvertToFileDrop`). None if it is neither text nor a picture.
pub fn file_of(clip: &ClipContent) -> Option<(&'static str, &'static str, Vec<u8>)> {
    if let Some(text) = clip.text() {
        return Some(("text", "txt", text_file(text, cfg!(windows))));
    }
    clip.png().map(|png| ("image", "png", png.to_vec()))
}

/// How many files these clips become.
pub fn count_files(clips: &[Vec<String>]) -> usize {
    clips.iter().filter(|stored| stored.iter().any(|name| name == formats::TEXT || name == formats::PNG)).count()
}

/// Make the files of a drag, one for each clip that can be one. Without a `name` they are called
/// "text_7.txt" and "image_8.png" after `number`, which goes on from one drag to the next.
pub fn make_files(folder: &mut Folder, clips: &[ClipContent], name: Option<&str>, number: &mut u32) -> Vec<PathBuf> {
    // What was typed is a name, not a path.
    let name = name.map(|name| clean_name(&name.replace(['/', '\\', ':'], "_")));
    for clip in clips {
        let Some((kind, ending, data)) = file_of(clip) else { continue };
        let file = match &name {
            // Of several files the second and later ones are numbered: in Ditto each would replace
            // the one before.
            Some(name) => format!("{name}.{ending}"),
            None => {
                let file = format!("{kind}_{number}.{ending}");
                *number = number.wrapping_add(1).max(1);
                file
            }
        };
        if let Err(e) = folder.create_file(&file).and_then(|mut made| made.write_all(&data)) {
            log::warn!("could not write {file} for a drag: {e}");
        }
    }
    folder.files().to_vec()
}

/// The name given with "Set Drag File Name", which counts for two minutes (Ditto:
/// `SetTempDragFileName`, `GetTempDragFileName`).
#[derive(Debug, Default)]
pub struct DragName {
    name: String,
    given: Option<Instant>,
}

impl DragName {
    pub fn set(&mut self, name: &str, now: Instant) {
        self.name = name.trim().to_string();
        self.given = Some(now);
    }

    pub fn get(&self, now: Instant) -> Option<&str> {
        let counts = self.given.is_some_and(|given| now.saturating_duration_since(given) < NAME_COUNTS_FOR);
        Some(self.name.as_str()).filter(|name| counts && !name.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn one_clip_is_offered_in_its_formats() {
        let rich = [names(&["html", "rtf", "text", "com.example.note"])];
        assert_eq!(offer(&rich, false, true), Offer { formats: names(&["html", "rtf", "text", "com.example.note"]), make_files: true });
        assert_eq!(offer(&rich, false, false), Offer { formats: names(&["html", "rtf", "text", "com.example.note"]), make_files: false });
        // With Ctrl only as files, whatever the option says.
        for file_drop in [true, false] {
            assert_eq!(offer(&rich, true, file_drop), Offer { formats: vec![], make_files: true });
        }
        // Files are files: nothing is made of them.
        let files = [names(&["files", "text"])];
        assert_eq!(offer(&files, false, true), Offer { formats: names(&["files", "text"]), make_files: false });
        assert_eq!(offer(&files, true, true), Offer { formats: names(&["files"]), make_files: false });
        let picture = [names(&["png"])];
        assert_eq!(offer(&picture, false, true), Offer { formats: names(&["png"]), make_files: true });
    }

    #[test]
    fn where_files_go_before_text_no_file_is_offered_beside_it() {
        for text in [names(&["text"]), names(&["html", "text"]), names(&["png", "rtf"])] {
            let text = [text];
            assert!(!offer(&text, false, true).text_is_text().make_files);
            // Asked for with Ctrl it is, and so it is of what is no text.
            assert!(offer(&text, true, true).text_is_text().make_files);
        }
        for other in [names(&["png"]), names(&["png", "com.example.note"])] {
            assert!(offer(&[other], false, true).text_is_text().make_files);
        }
        let picture = names(&["png"]);
        assert!(offer(&[picture.clone(), picture], false, true).text_is_text().make_files);
        // Files stay files, whatever else they are.
        let files = offer(&[names(&["files", "text"])], false, true);
        assert_eq!(files.clone().text_is_text(), files);
    }

    #[test]
    fn what_cannot_be_dropped_is_not_offered() {
        // Files on another computer, and the marks of clipboard programs.
        let elsewhere = [names(&["remote_files"])];
        assert!(offer(&elsewhere, false, true).is_empty() && offer(&elsewhere, true, true).is_empty());
        let own = [names(&["com.example.note"])];
        assert_eq!(offer(&own, false, true), Offer { formats: names(&["com.example.note"]), make_files: false });
        assert!(offer(&own, true, true).is_empty(), "nothing a file could be made of");
        assert!(offer(&[], false, true).is_empty());
        // Files that are kept in the history are files, also when their paths are gone.
        assert_eq!(offer(&[names(&["Ditto File Data"])], false, true), Offer { formats: names(&["files"]), make_files: false });
        assert!(offer(&[names(&["Ditto File Data", "files"])], true, false).has_files());
    }

    #[test]
    fn several_clips_are_offered_in_what_they_have_in_common() {
        let rich = names(&["html", "rtf", "text"]);
        let plain = names(&["text"]);
        assert_eq!(offer(&[rich.clone(), plain.clone()], false, false).formats, names(&["text"]));
        assert_eq!(offer(&[rich.clone(), rich.clone()], false, false).formats, names(&["html", "rtf", "text"]));
        // Nothing in common: what the first one is.
        let files = names(&["files"]);
        assert_eq!(offer(&[files.clone(), plain.clone()], false, true), Offer { formats: files.clone(), make_files: false });
        assert_eq!(offer(&[plain.clone(), files], false, true), Offer { formats: plain, make_files: true });
        // Pictures cannot be joined, but each can be a file.
        let picture = names(&["png"]);
        assert_eq!(offer(&[picture.clone(), picture.clone()], false, true), Offer { formats: vec![], make_files: true });
        assert_eq!(count_files(&[picture, rich, names(&["com.example.note"])]), 2);
    }

    #[test]
    fn several_clips_are_handed_over_as_they_would_be_pasted() {
        let settings = Settings { multi_paste_separator: ", ".into(), ..Default::default() };
        let clips = || vec![ClipContent::from_text("newest"), ClipContent::from_text("older")];
        assert_eq!(content(clips(), &settings).text(), Some("older, newest"));
        assert_eq!(content(clips(), &Settings { multi_paste_reverse: false, ..settings.clone() }).text(), Some("newest, older"));
        let rich = ClipContent::from_text("x").with(formats::HTML, b"<b>x</b>".to_vec());
        assert_eq!(content(vec![rich.clone()], &settings), rich);
    }

    #[test]
    fn text_in_a_file_is_what_the_system_expects() {
        assert_eq!(text_file("aä", false), "aä".as_bytes());
        assert_eq!(text_file("aä", true), [0xFF, 0xFE, b'a', 0, 0xE4, 0]);
    }

    #[test]
    fn the_files_of_a_drag_are_numbered_on() {
        let root = tempfile::tempdir().unwrap();
        let mut number = 7;
        let clips = [ClipContent::from_text("one"), ClipContent::from_png(vec![1, 2, 3]), ClipContent::new(), ClipContent::from_text("two")];
        let made = |name: Option<&str>, number: &mut u32| {
            let mut folder = Folder::create(&root.path().join(FOLDER)).unwrap();
            make_files(&mut folder, &clips, name, number);
            folder.keep().1.iter().map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(path).unwrap())).collect::<Vec<_>>()
        };
        let files = made(None, &mut number);
        assert_eq!(files.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["text_7.txt", "image_8.png", "text_9.txt"]);
        assert_eq!((files[0].1.clone(), files[1].1.clone()), (text_file("one", cfg!(windows)), vec![1, 2, 3]));
        assert_eq!(number, 10);
        // With a name of their own they are called by that, and the number stays.
        let names: Vec<String> = made(Some("notes"), &mut number).into_iter().map(|(name, _)| name).collect();
        assert_eq!((names, number), (vec!["notes.txt".to_string(), "notes.png".into(), "notes (2).txt".into()], 10));
        // A name is a name and not a way out of the folder.
        for (name, file) in [("../../etc/passwd", ".._.._etc_passwd.txt"), ("1/2", "1_2.txt"), ("C:\\x", "C__x.txt"), ("..", "file.txt"), (" ", "file.txt"), ("notes.md", "notes.md.txt")] {
            assert_eq!(made(Some(name), &mut number)[0].0, file, "{name:?}");
        }
    }

    #[test]
    fn a_name_counts_for_two_minutes() {
        let mut given = DragName::default();
        let now = Instant::now();
        assert_eq!(given.get(now), None);
        given.set("  report ", now);
        assert_eq!(given.get(now), Some("report"));
        assert_eq!(given.get(now + Duration::from_secs(119)), Some("report"));
        assert_eq!(given.get(now + Duration::from_secs(120)), None);
        given.set("", now);
        assert_eq!(given.get(now), None);
    }
}
