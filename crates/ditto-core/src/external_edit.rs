//! Editing a clip in a program of its own (Ditto: `CCP_MainApp::EditItems` and `CClipEditThread`):
//! the clip is written to a file, a program is started with that file, and whenever it saves the
//! file, what is in it is saved to the clip.
//!
//! What decides and converts is here; the program is started by `ditto_platform::programs` and the
//! files are looked at by the app's `external_edit.rs`. Nothing leaves the computer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::model::{ClipContent, formats, png_dimensions};
use crate::rich::Rich;
use crate::settings::Settings;
use crate::store::{AddOptions, AddOutcome, DuplicatePolicy, Store};
use crate::viewer::ViewerSettings;
use crate::{Result, compare, imaging, text};

/// The folder of the files, inside the app's data folder (Ditto: `EditClips` under the temporary
/// folder, or beside the program when portable).
pub const FOLDER: &str = "EditClips";
/// Ditto keeps the files for a week, in case an editor still has one open.
pub const KEEP_FILES_FOR: Duration = Duration::from_secs(7 * 86_400);
/// How many clips are edited at once. The rest of a selection is left alone.
pub const MAX_CLIPS: usize = 20;

const EDIT: &str = "EditClip_";
const NEW: &str = "NewClip_";

/// What a clip is edited as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Rtf,
    Picture,
}

impl Kind {
    fn extension(self) -> &'static str {
        match self {
            Kind::Text => "txt",
            Kind::Rtf => "rtf",
            Kind::Picture => "png",
        }
    }
}

/// What a clip is edited as, in Ditto's order: its RTF unless only its text is wanted, its text, its
/// picture. A new clip (`None`) is a text.
pub fn kind_of(content: Option<&ClipContent>, text_only: bool) -> Option<Kind> {
    let Some(content) = content else { return Some(Kind::Text) };
    if !text_only && content.rtf().is_some() {
        Some(Kind::Rtf)
    } else if content.text().is_some() {
        Some(Kind::Text)
    } else if content.png().is_some() {
        Some(Kind::Picture)
    } else {
        None
    }
}

/// What a clip is edited with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editor<'a> {
    /// The editor of Ditto-RS.
    Own,
    /// The program the system has for such a file.
    System,
    Program(&'a str),
}

pub fn editor_for(kind: Kind, settings: &ViewerSettings) -> Editor<'_> {
    let (program, without) = match kind {
        Kind::Text => (&settings.text_editor, Editor::Own),
        Kind::Rtf => (&settings.rtf_editor, Editor::Own),
        Kind::Picture => (&settings.image_editor, Editor::System),
    };
    if program.trim().is_empty() { without } else { Editor::Program(program.trim()) }
}

// ---- the files ------------------------------------------------------------------------------

/// The file a clip is edited in: `EditClip_12.txt`.
pub fn file_of(folder: &Path, id: i64, kind: Kind) -> PathBuf {
    folder.join(format!("{EDIT}{id}.{}", kind.extension()))
}

/// A file for a new clip: `NewClip_1.txt`, or the next one that is not there.
pub fn new_file(folder: &Path) -> PathBuf {
    let name = |n: u32| folder.join(format!("{NEW}{n}.{}", Kind::Text.extension()));
    (1..1_000_000).map(name).find(|path| !path.exists()).unwrap_or_else(|| name(1))
}

/// The clip that a file is for, by its name.
fn clip_of(name: &str) -> Option<i64> {
    let digits = name.strip_prefix(EDIT)?.split('.').next()?;
    digits.parse().ok().filter(|id| *id > 0)
}

fn is_ours(name: &str) -> bool {
    let number = |rest: &str| rest.split_once('.').is_some_and(|(digits, _)| !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit()));
    name.strip_prefix(EDIT).or_else(|| name.strip_prefix(NEW)).is_some_and(number)
}

/// Remove the files that were last written more than `older_than` ago. Only files named like ours
/// are touched, and nothing is followed out of the folder. Returns how many were removed.
pub fn remove_files(folder: &Path, older_than: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    let now = SystemTime::now();
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(is_ours))
        .filter(|entry| {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { return false };
            let age = meta.modified().ok().and_then(|written| now.duration_since(written).ok());
            meta.is_file() && age.is_some_and(|age| age > older_than) && std::fs::remove_file(entry.path()).is_ok()
        })
        .count()
}

/// What is written to the file (Ditto: `WriteTextToFile`, `WriteImageToFile`). A text is UTF-16 with
/// its mark on Windows, as Ditto's is, and UTF-8 elsewhere, where that is what editors expect.
pub fn to_file(content: Option<&ClipContent>, kind: Kind) -> Vec<u8> {
    let text = |text: &str| compare::encode(text, !cfg!(windows));
    match (content, kind) {
        (None, _) => text(""),
        (Some(c), Kind::Text) => text(c.text().unwrap_or_default()),
        (Some(c), Kind::Rtf) => c.rtf().unwrap_or_default().as_bytes().to_vec(),
        (Some(c), Kind::Picture) => c.png().unwrap_or_default().to_vec(),
    }
}

fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| unit([pair[0], pair[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            // Not every editor saves what it was given.
            std::str::from_utf8(bytes).map(str::to_string).unwrap_or_else(|_| text::decode_cp1252(bytes))
        }
    }
}

/// What a file that was saved makes of the clip (Ditto: `CClipEditThread::SaveToClip`): of a text
/// its text alone, of RTF the RTF and its text, of a picture the picture.
pub fn from_file(bytes: &[u8], extension: &str) -> Result<ClipContent> {
    match extension.to_ascii_lowercase().as_str() {
        "png" | "bmp" => {
            let image = imaging::decode(bytes)?;
            // A picture that is a PNG already is kept as the editor wrote it.
            let png = if png_dimensions(bytes).is_some() { bytes.to_vec() } else { imaging::encode_png(&image)? };
            Ok(ClipContent::from_png(png))
        }
        "rtf" => {
            let rtf = decode_text(bytes);
            let text = Rich::from_rtf(&rtf).to_text();
            Ok(ClipContent::from_text(text).with(formats::RTF, rtf.into_bytes()))
        }
        _ => Ok(ClipContent::from_text(decode_text(bytes))),
    }
}

/// Whether a clip says what the file says: there is nothing to save then, and its other formats
/// would be lost for it. (Ditto saves it all the same.)
fn says_the_same(clip: &ClipContent, file: &ClipContent) -> bool {
    match file.formats().iter().find(|f| f.name != formats::TEXT) {
        Some(rtf_or_picture) => clip.get(&rtf_or_picture.name) == Some(rtf_or_picture.data.as_slice()),
        None => clip.text() == file.text(),
    }
}

/// Save what was edited to the clip, or to a new one. Returns the clip if anything was saved, and
/// whether it is a new one.
pub fn save(store: &mut Store, id: Option<i64>, file: &ClipContent, settings: &Settings) -> Result<Option<(i64, bool)>> {
    let chars = settings.description_chars as usize;
    let Some(id) = id else {
        if file.text().is_some_and(str::is_empty) || file.is_empty() {
            return Ok(None);
        }
        let options = AddOptions { duplicates: DuplicatePolicy::Allow, description_chars: chars, count_as_copy: false, ..Default::default() };
        return Ok(match store.add_clip(file, &options)? {
            AddOutcome::Inserted(id) => Some((id, true)),
            // The clip on top says it already. It is not the one that is being edited.
            AddOutcome::Duplicate(_) => None,
        });
    };
    let before = store.content(id)?;
    if says_the_same(&before, file) {
        return Ok(None);
    }
    // A picture has no text to be called by: one that was given a name keeps it.
    let named = file.png().is_some() && store.summary(id)?.description != before.description(chars);
    store.replace_content_as(id, file, chars, settings.viewer.update_description && !named)?;
    Ok(Some((id, false)))
}

// ---- the files that are being edited --------------------------------------------------------

/// What tells one state of a file from another.
pub type Stamp = (SystemTime, u64);

/// A clip, and when it was made: the same number means another clip in another history.
pub type Clip = (i64, i64);

#[derive(Debug)]
struct Watched {
    /// `None`: a new clip that has not been saved yet.
    clip: Option<Clip>,
    /// When it was opened. `None`: before this program was started.
    opened: Option<Instant>,
    known: Option<Stamp>,
    changed: Option<Instant>,
}

/// The files that are being edited, and which of them have been saved (Ditto:
/// `CClipEditThread::OnFileChanged` and `OnTimeOut`).
#[derive(Debug, Default)]
pub struct Watch {
    files: HashMap<String, Watched>,
}

impl Watch {
    /// A file that is about to be written and opened in an editor.
    pub fn open(&mut self, name: &str, clip: Option<Clip>, now: Instant) {
        self.files.insert(name.to_string(), Watched { clip, opened: Some(now), known: None, changed: None });
    }

    /// The files that are left from before: an editor may still have one open. Those for new clips
    /// are not known any more, as in Ditto. `clip` finds a clip by its number.
    pub fn open_again(&mut self, folder: &Path, clip: impl Fn(i64) -> Option<Clip>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let Some(clip) = clip_of(&name).filter(|_| is_ours(&name)).and_then(&clip) else { continue };
            let known = stamp_of(&entry.path());
            self.files.insert(name, Watched { clip: Some(clip), opened: None, known, changed: None });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Old files have been removed.
    pub fn drop_missing(&mut self, there: impl Fn(&str) -> bool) {
        self.files.retain(|name, _| there(name));
    }

    /// Another history has been opened: what is being edited is not in it.
    pub fn forget(&mut self) {
        self.files.clear();
    }

    /// A new clip has been saved, and the file is that clip's from now on.
    pub fn is_now(&mut self, name: &str, clip: Clip) {
        if let Some(file) = self.files.get_mut(name) {
            file.clip = Some(clip);
        }
    }

    /// Look at the files. Returns those that have been saved: changed, and then not again for
    /// `after_save`. What changes within `after_load` of being opened is the opening.
    pub fn look(&mut self, now: Instant, after_load: Duration, after_save: Duration, stamp: impl Fn(&str) -> Option<Stamp>) -> Vec<(String, Option<Clip>)> {
        let mut saved = Vec::new();
        for (name, file) in &mut self.files {
            // Gone for now: many an editor writes a new file and puts it in the place of this one.
            if let Some(found) = stamp(name).filter(|found| file.known != Some(*found)) {
                file.known = Some(found);
                if file.opened.is_none_or(|at| now.duration_since(at) >= after_load) {
                    file.changed = Some(now);
                }
            }
            if file.changed.is_some_and(|at| now.duration_since(at) >= after_save) {
                file.changed = None;
                saved.push((name.clone(), file.clip));
            }
        }
        saved.sort();
        saved
    }
}

/// The state of a file, or nothing while there is none.
pub fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok().filter(|meta| meta.is_file())?;
    Some((meta.modified().ok()?, meta.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rich() -> ClipContent {
        ClipContent::from_text("bold").with(formats::RTF, b"{\\rtf1 {\\b bold}}".to_vec()).with(formats::HTML, b"<b>bold</b>".to_vec())
    }

    fn png() -> Vec<u8> {
        crate::model::tests::tiny_png()
    }

    fn other_png() -> Vec<u8> {
        imaging::encode_png(&image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(5, 4, image::Rgba([0, 0, 255, 255])))).unwrap()
    }

    #[test]
    fn a_clip_is_edited_as_ditto_edits_it() {
        use Kind::*;
        let html = ClipContent::new().with(formats::HTML, b"<b>x</b>".to_vec());
        assert_eq!(kind_of(Some(&rich()), false), Some(Rtf));
        assert_eq!(kind_of(Some(&rich()), true), Some(Text), "only the text, with Shift held down");
        assert_eq!(kind_of(Some(&ClipContent::from_text("x")), false), Some(Text));
        assert_eq!(kind_of(Some(&ClipContent::from_png(png())), false), Some(Picture));
        assert_eq!(kind_of(Some(&ClipContent::from_png(png()).with(formats::TEXT, b"x".to_vec())), false), Some(Text));
        assert_eq!(kind_of(Some(&ClipContent::from_files(&["/a".into()])), false), None);
        assert_eq!(kind_of(Some(&html), false), None);
        assert_eq!(kind_of(None, true), Some(Text), "a new clip");

        // Without a program text is for the editor of Ditto-RS, and a picture for the system's.
        let mut s = ViewerSettings::default();
        assert_eq!([Text, Rtf, Picture].map(|k| editor_for(k, &s)), [Editor::Own, Editor::Own, Editor::System]);
        s.text_editor = " /usr/bin/vim ".into();
        s.image_editor = "gimp".into();
        assert_eq!([Text, Rtf, Picture].map(|k| editor_for(k, &s)), [Editor::Program("/usr/bin/vim"), Editor::Own, Editor::Program("gimp")]);
    }

    #[test]
    fn the_files_have_dittos_names() {
        let dir = tempfile::tempdir().unwrap();
        let name = |p: PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name(file_of(dir.path(), 12, Kind::Text)), "EditClip_12.txt");
        assert_eq!(name(file_of(dir.path(), 12, Kind::Rtf)), "EditClip_12.rtf");
        assert_eq!(name(file_of(dir.path(), 7, Kind::Picture)), "EditClip_7.png");
        assert_eq!(name(new_file(dir.path())), "NewClip_1.txt");
        std::fs::write(new_file(dir.path()), "").unwrap();
        std::fs::write(new_file(dir.path()), "").unwrap();
        assert_eq!(name(new_file(dir.path())), "NewClip_3.txt");
        assert_eq!([clip_of("EditClip_12.txt"), clip_of("EditClip_7.png")], [Some(12), Some(7)]);
        for other in ["EditClip_.txt", "EditClip_x.txt", "EditClip_-3.txt", "NewClip_1.txt", "Notes.txt", "EditClip", "xEditClip_1.txt"] {
            assert_eq!(clip_of(other), None, "{other}");
        }
    }

    #[test]
    fn only_old_files_of_ours_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let put = |name: &str, days: u64| {
            let path = dir.path().join(name);
            std::fs::write(&path, "x").unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
        };
        for (name, days) in [("EditClip_1.txt", 8), ("NewClip_2.txt", 30), ("EditClip_3.rtf", 6), ("EditClip_4.png", 0), ("My thesis.txt", 400), ("EditClip_x.txt", 400), ("EditClip_5", 400)] {
            put(name, days);
        }
        std::fs::create_dir(dir.path().join("EditClip_9.txt")).unwrap();
        assert_eq!(remove_files(dir.path(), KEEP_FILES_FOR), 2);
        let mut left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["EditClip_3.rtf", "EditClip_4.png", "EditClip_5", "EditClip_9.txt", "EditClip_x.txt", "My thesis.txt"]);
        assert_eq!(remove_files(&dir.path().join("no such folder"), KEEP_FILES_FOR), 0);
    }

    #[test]
    fn what_is_written_is_read_again() {
        let text = ClipContent::from_text("héllo €\r\nsecond line\n");
        assert_eq!(from_file(&to_file(Some(&text), Kind::Text), "txt").unwrap(), text);
        let saved = from_file(&to_file(Some(&rich()), Kind::Rtf), "RTF").unwrap();
        assert_eq!((saved.rtf(), saved.text(), saved.html()), (Some("{\\rtf1 {\\b bold}}"), Some("bold"), None));
        let picture = ClipContent::from_png(png());
        assert_eq!(from_file(&to_file(Some(&picture), Kind::Picture), "png").unwrap(), picture);
        let nothing = to_file(None, Kind::Text);
        assert_eq!(nothing, if cfg!(windows) { vec![0xFF, 0xFE] } else { vec![] });
        assert_eq!(from_file(&nothing, "txt").unwrap().text(), Some(""));
    }

    #[test]
    fn editors_save_text_in_many_ways() {
        let read = |bytes: &[u8]| from_file(bytes, "txt").unwrap().text().unwrap().to_string();
        assert_eq!(read("plain €".as_bytes()), "plain €");
        assert_eq!(read(b"\xEF\xBB\xBFmarked"), "marked");
        assert_eq!(read(b"\xFF\xFEh\0\xE9\0"), "hé");
        assert_eq!(read(b"\xFE\xFF\0h\0\xE9"), "hé");
        assert_eq!(read(b"\xFF\xFEh\0x"), "h", "half a character at its end");
        assert_eq!(read(b"caf\xE9 \x80"), "café €", "as the Notepad of old does");
        // A picture from a program that only knows bitmaps is a PNG afterwards.
        let mut bmp = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(3, 2, image::Rgb([1, 2, 3]))).write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp).unwrap();
        for extension in ["bmp", "png"] {
            let clip = from_file(&bmp, extension).unwrap();
            assert_eq!(clip.png().and_then(png_dimensions), Some((3, 2)));
        }
        for broken in [&b""[..], b"not a picture", &png()[..30]] {
            assert!(from_file(broken, "png").is_err());
        }
    }

    fn store_with(content: ClipContent) -> (Store, i64) {
        let mut s = Store::open_in_memory().unwrap();
        let id = s.add_clip(&content, &AddOptions::default()).unwrap().id();
        (s, id)
    }

    #[test]
    fn what_was_saved_becomes_the_clip() {
        let settings = Settings::default();
        let (mut s, id) = store_with(rich());
        assert_eq!(save(&mut s, Some(id), &ClipContent::from_text("plain"), &settings).unwrap(), Some((id, false)));
        assert_eq!(s.content(id).unwrap(), ClipContent::from_text("plain"), "its other formats would not match any more");
        assert_eq!(s.summary(id).unwrap().description, "plain");
        let italic = from_file(b"{\\rtf1 {\\i italic}}", "rtf").unwrap();
        assert_eq!(save(&mut s, Some(id), &italic, &settings).unwrap(), Some((id, false)));
        assert_eq!(s.content(id).unwrap(), italic);
        // The name it was given stays if the option says so.
        s.set_description(id, "My clip").unwrap();
        let mut keep = settings.clone();
        keep.viewer.update_description = false;
        save(&mut s, Some(id), &ClipContent::from_text("new"), &keep).unwrap();
        assert_eq!((s.summary(id).unwrap().description.as_str(), s.content(id).unwrap().text()), ("My clip", Some("new")));
        save(&mut s, Some(id), &ClipContent::from_text("newer"), &settings).unwrap();
        assert_eq!(s.summary(id).unwrap().description, "newer");
        // A clip that has been deleted meanwhile does not come back.
        s.delete_clips(&[id]).unwrap();
        assert!(save(&mut s, Some(id), &ClipContent::from_text("x"), &settings).is_err());
        assert_eq!(s.count().unwrap(), 0);
    }

    #[test]
    fn saving_what_was_not_changed_loses_nothing() {
        let settings = Settings::default();
        let (mut s, id) = store_with(rich());
        s.set_description(id, "My clip").unwrap();
        for file in [ClipContent::from_text("bold"), from_file(b"{\\rtf1 {\\b bold}}", "rtf").unwrap()] {
            assert_eq!(save(&mut s, Some(id), &file, &settings).unwrap(), None);
        }
        assert_eq!((s.content(id).unwrap(), s.summary(id).unwrap().description.as_str()), (rich(), "My clip"));
        let (mut s, id) = store_with(ClipContent::from_png(png()).with(formats::HTML, b"<img>".to_vec()));
        assert_eq!(save(&mut s, Some(id), &ClipContent::from_png(png()), &settings).unwrap(), None);
        assert!(s.content(id).unwrap().html().is_some());
    }

    #[test]
    fn a_picture_keeps_a_name_it_was_given() {
        let settings = Settings::default();
        let (mut s, id) = store_with(ClipContent::from_png(png()));
        let edited = ClipContent::from_png(other_png());
        assert_eq!(save(&mut s, Some(id), &edited, &settings).unwrap(), Some((id, false)));
        assert_eq!(s.summary(id).unwrap().description, "Image 5 × 4", "its size is all it was called by");
        assert!(s.thumbnail(id).unwrap().is_some());
        s.set_description(id, "The logo").unwrap();
        save(&mut s, Some(id), &ClipContent::from_png(png()), &settings).unwrap();
        assert_eq!(s.summary(id).unwrap().description, "The logo");
    }

    #[test]
    fn a_new_clip_is_there_once_there_is_something_in_it() {
        let settings = Settings::default();
        let (mut s, old) = store_with(ClipContent::from_text("there before"));
        assert_eq!(save(&mut s, None, &ClipContent::from_text(""), &settings).unwrap(), None);
        // The same as the clip on top: that one must not be what is being edited from now on.
        assert_eq!(save(&mut s, None, &ClipContent::from_text("there before"), &settings).unwrap(), None);
        let (id, new) = save(&mut s, None, &ClipContent::from_text("a first line"), &settings).unwrap().unwrap();
        assert!(new && id != old);
        assert_eq!(save(&mut s, Some(id), &ClipContent::from_text("a first line\nand a second"), &settings).unwrap(), Some((id, false)));
        assert_eq!((s.count().unwrap(), s.stats().unwrap().total_copies), (2, 1), "nobody copied it");
    }

    #[test]
    fn a_file_has_been_saved_once_it_has_not_changed_for_a_while() {
        let (load, save) = (Duration::from_secs(3), Duration::from_secs(3));
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let stamp = |n: u64| (SystemTime::UNIX_EPOCH + Duration::from_secs(n), n);
        let mut w = Watch::default();
        let look = |w: &mut Watch, ms: u64, n: Option<u64>| w.look(at(ms), load, save, |_| n.map(stamp)).into_iter().map(|(name, clip)| format!("{name} {clip:?}")).collect::<Vec<_>>();
        assert!(w.is_empty());
        w.open("EditClip_5.txt", Some((5, 100)), at(0));
        // It is written, and the editor does something of its own to it.
        assert!(look(&mut w, 0, None).is_empty());
        assert!(look(&mut w, 100, Some(1)).is_empty());
        assert!(look(&mut w, 2_900, Some(2)).is_empty());
        assert!(look(&mut w, 60_000, Some(2)).is_empty(), "that was not the user");
        // Saved twice within a moment, the second time by putting another file in its place.
        assert!(look(&mut w, 61_000, Some(3)).is_empty());
        assert!(look(&mut w, 63_000, None).is_empty());
        assert!(look(&mut w, 63_500, Some(4)).is_empty());
        assert!(look(&mut w, 66_000, Some(4)).is_empty());
        assert_eq!(look(&mut w, 66_500, Some(4)), ["EditClip_5.txt Some((5, 100))"]);
        assert!(look(&mut w, 70_000, Some(4)).is_empty(), "once");
        // And again later, and while it is gone at the moment it would be read.
        assert!(look(&mut w, 80_000, Some(5)).is_empty());
        assert_eq!(look(&mut w, 83_000, Some(5)).len(), 1);
        // Opened again: what is written then is no change of the user's.
        w.open("EditClip_5.txt", Some((5, 100)), at(90_000));
        assert!(look(&mut w, 90_100, Some(6)).is_empty());
        assert!(look(&mut w, 99_000, Some(6)).is_empty());
        w.forget();
        assert!(look(&mut w, 100_000, Some(7)).is_empty() && look(&mut w, 110_000, Some(7)).is_empty() && w.is_empty());
    }

    #[test]
    fn a_new_clip_goes_on_being_that_clip() {
        let now = Instant::now();
        let later = |s: u64| now + Duration::from_secs(s);
        let stamp = |n: u64| Some((SystemTime::UNIX_EPOCH + Duration::from_secs(n), n));
        let mut w = Watch::default();
        w.open("NewClip_1.txt", None, now);
        let none = Duration::ZERO;
        assert_eq!(w.look(later(5), none, none, |_| stamp(1)), vec![("NewClip_1.txt".to_string(), None)]);
        w.is_now("NewClip_1.txt", (9, 1234));
        assert_eq!(w.look(later(6), none, none, |_| stamp(2)), vec![("NewClip_1.txt".to_string(), Some((9, 1234)))]);
        w.is_now("NewClip_2.txt", (10, 1));
        assert_eq!(w.look(later(7), none, none, |_| stamp(2)), vec![]);
        w.drop_missing(|name| name == "NewClip_1.txt");
        assert!(!w.is_empty());
        w.drop_missing(|_| false);
        assert!(w.is_empty());
    }

    #[test]
    fn an_editor_that_is_still_open_from_before_can_save() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["EditClip_5.txt", "EditClip_6.txt", "NewClip_1.txt", "Notes.txt"] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let mut w = Watch::default();
        // Clip 6 is gone.
        w.open_again(dir.path(), |id| (id == 5).then_some((5, 77)));
        let (none, now) = (Duration::ZERO, Instant::now());
        let stamp = |name: &str| stamp_of(&dir.path().join(name));
        assert_eq!(w.look(now, Duration::from_secs(3), none, stamp), vec![], "as it was found");
        std::fs::write(dir.path().join("EditClip_5.txt"), "saved now").unwrap();
        assert_eq!(w.look(now, Duration::from_secs(3), none, stamp), vec![("EditClip_5.txt".to_string(), Some((5, 77)))]);
        for name in ["EditClip_6.txt", "NewClip_1.txt", "Notes.txt"] {
            std::fs::write(dir.path().join(name), "saved as well").unwrap();
        }
        assert_eq!(w.look(now, none, none, stamp), vec![]);
        assert_eq!(stamp_of(&dir.path().join("nothing")), None);
        assert_eq!(stamp_of(dir.path()), None);
    }
}
