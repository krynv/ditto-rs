//! Writing and reading, against the history and against files that are made to do harm. Files made
//! by Ditto's own code are in `tests/clip_file_reference.rs`.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use rusqlite::{Connection, params};
use tempfile::TempDir;

use super::*;
use crate::model::ClipKind;
use crate::store::{AddOptions, ListQuery, Store};

/// The statements of `CClipIDs::CreateExportSqliteDB`, put together as Ditto's compiler does.
const DITTO_SCHEMA: [&str; 5] = [
    "CREATE TABLE Main(lID INTEGER PRIMARY KEY AUTOINCREMENT, lVersion INTEGER, mText TEXT);",
    "CREATE TABLE Data(lID INTEGER PRIMARY KEY AUTOINCREMENT, lParentID INTEGER, strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB);",
    "CREATE UNIQUE INDEX Main_ID on Main(lID ASC)",
    "CREATE UNIQUE INDEX Data_ID on Data(lID ASC)",
    "CREATE TRIGGER delete_data_trigger BEFORE DELETE ON Main FOR EACH ROW\nBEGIN\nDELETE FROM Data WHERE lParentID = old.lID;\nEND\n",
];

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect()
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = ZlibEncoder::new(Vec::new(), Compression::default());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}

/// A folder for one test.
fn folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// The names and the bytes of everything in a folder.
fn contents(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap())
        // (Windows does not let a file be read where another program has locked it.)
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path()).unwrap_or_default()))
        .collect();
    all.sort();
    all
}

/// An empty database with the tables of a Ditto file, open for adding to it.
fn ditto_db(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch("PRAGMA encoding = 'UTF-16le'").unwrap();
    for statement in DITTO_SCHEMA {
        db.execute_batch(statement).unwrap();
    }
    db
}

fn add_main(db: &Connection, version: i64, text: &str) -> i64 {
    db.execute("INSERT INTO Main VALUES(NULL, ?1, ?2)", params![version, text]).unwrap();
    db.last_insert_rowid()
}

fn add_data(db: &Connection, parent: i64, name: &str, size: i64, packed: &[u8]) {
    db.execute("INSERT INTO Data VALUES(NULL, ?1, ?2, ?3, ?4)", params![parent, name, size, packed]).unwrap();
}

/// A clip as Ditto exports it.
fn add_clip(db: &Connection, text: &str, formats: &[(&str, &[u8])]) -> i64 {
    let id = add_main(db, 1, text);
    for (name, data) in formats {
        add_data(db, id, name, data.len() as i64, &zlib(data));
    }
    id
}

/// A file of text clips.
fn text_file(path: &Path, texts: &[&str]) {
    let db = ditto_db(path);
    for text in texts {
        add_clip(&db, text, &[("CF_TEXT", format!("{text}\0").as_bytes()), ("CF_UNICODETEXT", &utf16(text))]);
    }
}

fn read(path: &Path) -> Vec<ExportedClip> {
    Reader::open(path).unwrap().collect()
}

fn failure<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("it should have failed"),
        Err(e) => e.to_string(),
    }
}

/// Import into a history in the way the app does.
fn import_into(store: &mut Store, path: &Path) -> ImportReport {
    import(Reader::open(path).unwrap(), 500, |content, description| {
        store.add_clip(content, &AddOptions { description: Some(description.into()), count_as_copy: false, ..Default::default() }).map(|_| ())
    })
}

fn export_from(store: &Store, path: &Path, ids: &[i64]) -> Result<ExportReport> {
    export(path, ids, |id| Ok((store.summary(id)?.description, store.content(id)?)))
}

fn descriptions(store: &Store) -> Vec<String> {
    store.list(&ListQuery { include_grouped: true, limit: 100, ..Default::default() }).unwrap().items.into_iter().map(|c| c.description).collect()
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba([x as u8, y as u8, 200, 255]));
    crate::imaging::encode_png(&image::DynamicImage::ImageRgba8(image)).unwrap()
}

// ---- reading what Ditto writes --------------------------------------------------------------

#[test]
fn a_file_is_read_as_ditto_reads_it() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    add_clip(&db, "It's the top clip - ✓ 😀", &[("CF_UNICODETEXT", &utf16("It's the top clip")), ("CF_TEXT", b"It's the top clip\0")]);
    add_clip(&db, "", &[("CF_UNICODETEXT", &utf16("no description"))]);
    drop(db);

    let mut reader = Reader::open(&path).unwrap();
    assert_eq!((reader.len(), reader.is_empty()), (2, false));
    // The last one first, and the formats of a clip likewise.
    let last = reader.next().unwrap();
    assert_eq!(last, ExportedClip { description: String::new(), formats: vec![("CF_UNICODETEXT".into(), utf16("no description"))], problems: vec![] });
    let first = reader.next().unwrap();
    assert_eq!(first.description, "It's the top clip - ✓ 😀");
    assert_eq!(first.formats, vec![("CF_TEXT".into(), b"It's the top clip\0".to_vec()), ("CF_UNICODETEXT".into(), utf16("It's the top clip"))]);
    assert!(reader.next().is_none());
    assert!(reader.is_empty());
    assert!(is_export(&path));
}

#[test]
fn every_text_encoding_of_sqlite_is_read() {
    for encoding in ["UTF-8", "UTF-16le", "UTF-16be"] {
        let dir = folder();
        let path = dir.path().join("clips.dto");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!("PRAGMA encoding = '{encoding}'")).unwrap();
        for statement in DITTO_SCHEMA {
            db.execute_batch(statement).unwrap();
        }
        add_clip(&db, "Grüße ✓", &[("CF_UNICODETEXT", &utf16("Grüße"))]);
        drop(db);
        let clips = read(&path);
        assert_eq!(clips[0].description, "Grüße ✓", "{encoding}");
        assert_eq!(clips[0].formats, vec![("CF_UNICODETEXT".to_string(), utf16("Grüße"))], "{encoding}");
    }
}

#[test]
fn imported_clips_come_to_the_top_in_the_order_they_had() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    text_file(&path, &["first in the list", "second", "third"]);
    let mut store = Store::open_in_memory().unwrap();
    store.add_clip(&ClipContent::from_text("already there"), &AddOptions::default()).unwrap();
    assert_eq!(import_into(&mut store, &path), ImportReport { imported: 3, failed: 0, problems: vec![] });
    assert_eq!(descriptions(&store), ["first in the list", "second", "third", "already there"]);
    // Again, after something else was copied: the clips are moved up, not doubled.
    store.add_clip(&ClipContent::from_text("newer"), &AddOptions::default()).unwrap();
    assert_eq!(import_into(&mut store, &path).imported, 3);
    assert_eq!(descriptions(&store), ["first in the list", "second", "third", "newer", "already there"]);
    assert_eq!(store.stats().unwrap().total_copies, 2, "an import is not a copy");
}

#[test]
fn an_imported_clip_is_a_plain_new_clip() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let mut store = Store::open_in_memory().unwrap();
    let group = store.create_group("Work", None).unwrap();
    let id = store.add_clip(&ClipContent::from_text("hello"), &AddOptions { group_id: Some(group), quick_paste_text: Some("hi".into()), created_at: Some(1), ..Default::default() }).unwrap().id();
    store.set_hotkey(id, Some("Ctrl+Digit1")).unwrap();
    store.set_description(id, "My greeting").unwrap();
    assert_eq!(export_from(&store, &path, &[id]).unwrap(), ExportReport { exported: 1, skipped: 0 });

    let mut other = Store::open_in_memory().unwrap();
    other.create_group("Work", None).unwrap();
    let before = crate::now_ms();
    assert_eq!(import_into(&mut other, &path).imported, 1);
    let clip = other.list(&ListQuery { include_grouped: true, limit: 10, ..Default::default() }).unwrap().items.remove(0);
    assert_eq!(clip.description, "My greeting");
    assert_eq!((clip.group_id, clip.hotkey, clip.quick_paste_text, clip.source_app), (None, None, None, None));
    assert!(!clip.sticky && !clip.group_sticky && !clip.never_auto_delete);
    assert!(clip.created_at >= before && clip.last_used_at >= before, "its date is that of the import");
    assert_eq!(other.content(clip.id).unwrap(), ClipContent::from_text("hello"));
    assert!(other.hotkey_clips().unwrap().is_empty());
}

#[test]
fn only_this_version_of_the_format_is_imported() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    let newer = add_main(&db, 2, "from the future");
    add_data(&db, newer, "CF_UNICODETEXT", 8, &zlib(&utf16("abc")));
    add_clip(&db, "from today", &[("CF_UNICODETEXT", &utf16("today"))]);
    drop(db);
    let mut store = Store::open_in_memory().unwrap();
    let report = import_into(&mut store, &path);
    assert_eq!((report.imported, report.failed), (1, 1));
    assert!(report.problems.iter().any(|p| p.contains("version 2")), "{report:?}");
    assert_eq!(descriptions(&store), ["from today"]);
}

#[test]
fn data_that_belongs_to_no_clip_is_ignored_and_a_clip_without_data_fails() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    add_data(&db, 77, "CF_UNICODETEXT", 8, &zlib(&utf16("abc")));
    add_main(&db, 1, "nothing behind it");
    drop(db);
    let mut store = Store::open_in_memory().unwrap();
    let report = import_into(&mut store, &path);
    assert_eq!((report.imported, report.failed), (0, 1));
    assert!(descriptions(&store).is_empty());
}

#[test]
fn formats_without_use_here_are_left_out() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    // What means nothing once the copy is gone, the marks of secret copies and our own.
    let useless: [(&str, &[u8]); 4] = [("DataObject", &[1, 2, 3]), ("clipboard viewer ignore", &[0]), ("org.dittors.self", b"1"), ("Ditto Ping Format", &[1])];
    add_clip(&db, "private", &useless);
    let text = utf16("kept");
    let mixed: Vec<(&str, &[u8])> = useless.into_iter().chain([("CF_UNICODETEXT", text.as_slice())]).collect();
    add_clip(&db, "mixed", &mixed);
    drop(db);
    let mut store = Store::open_in_memory().unwrap();
    let report = import_into(&mut store, &path);
    assert_eq!((report.imported, report.failed), (1, 1));
    assert_eq!(descriptions(&store), ["mixed"]);
    let id = store.list(&ListQuery { limit: 1, ..Default::default() }).unwrap().items[0].id;
    assert_eq!(store.content(id).unwrap(), ClipContent::from_text("kept"));
}

#[test]
fn custom_formats_go_through_a_file_and_back() {
    let dir = folder();
    let (path, again) = (dir.path().join("clips.dto"), dir.path().join("again.dto"));
    let db = ditto_db(&path);
    add_clip(&db, "Some App Private Format", &[("Some App Private Format", &[1, 2, 3])]);
    add_clip(&db, "cells", &[("CF_UNICODETEXT", &utf16("1\t2")), ("XML Spreadsheet", b"<Workbook/>")]);
    drop(db);
    let mut store = Store::open_in_memory().unwrap();
    let report = import_into(&mut store, &path);
    assert_eq!((report.imported, report.failed), (2, 0));
    let ids: Vec<i64> = store.list(&ListQuery { limit: 10, ..Default::default() }).unwrap().items.iter().map(|c| c.id).collect();
    let contents = |store: &Store| ids.iter().map(|id| store.content(*id).unwrap()).collect::<Vec<_>>();
    let expected =
        [ClipContent::new().with("Some App Private Format", vec![1, 2, 3]), ClipContent::from_text("1\t2").with("XML Spreadsheet", b"<Workbook/>".to_vec())];
    assert_eq!(contents(&store), expected);
    assert_eq!(descriptions(&store), ["Some App Private Format", "cells"]);

    export_from(&store, &again, &ids).unwrap();
    // The last clip of a file is read first.
    let formats: Vec<Vec<(String, Vec<u8>)>> = read(&again).into_iter().rev().map(|clip| clip.formats).collect();
    assert_eq!(formats[0], [("Some App Private Format".to_string(), vec![1, 2, 3])]);
    assert!(formats[1].contains(&("XML Spreadsheet".to_string(), b"<Workbook/>".to_vec())), "{formats:?}");
}

#[test]
fn every_kind_of_clip_of_ditto_is_understood() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    let html = crate::net::formats::cf_html("<b>Bold</b>");
    add_clip(&db, "Bold", &[("CF_UNICODETEXT", &utf16("Bold")), ("HTML Format", &html), ("Rich Text Format", b"{\\rtf1 \\b Bold\\b0}\0")]);
    let dib = crate::net::formats::png_to_dib(&png(3, 2)).unwrap();
    add_clip(&db, "CF_DIB", &[("CF_DIB", &dib)]);
    let hdrop = {
        let mut bytes = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];
        bytes.extend(utf16("C:\\a.txt"));
        bytes.extend(utf16("C:\\dir\\b.txt"));
        bytes.extend([0, 0]);
        bytes
    };
    add_clip(&db, "Copied Files - a.txt - C:\\a.txt\nb.txt - C:\\dir\\b.txt\n", &[("CF_HDROP", &hdrop)]);
    add_clip(&db, "Ansi only", &[("CF_TEXT", b"caf\xe9\0")]);
    drop(db);

    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(import_into(&mut store, &path), ImportReport { imported: 4, failed: 0, problems: vec![] });
    let items = store.list(&ListQuery { limit: 10, ..Default::default() }).unwrap().items;
    assert_eq!(items.iter().map(|c| c.kind).collect::<Vec<_>>(), [ClipKind::Text, ClipKind::Image, ClipKind::Files, ClipKind::Text]);
    let bold = store.content(items[0].id).unwrap();
    assert_eq!((bold.text(), bold.html(), bold.rtf()), (Some("Bold"), Some("<b>Bold</b>"), Some("{\\rtf1 \\b Bold\\b0}")));
    // Ditto names a picture after its format, and a list of files by name and path.
    assert_eq!(items[1].description, "Image 3 × 2");
    assert_eq!(items[2].description, "C:\\a.txt\nC:\\dir\\b.txt");
    assert_eq!(store.content(items[2].id).unwrap().files(), ["C:\\a.txt", "C:\\dir\\b.txt"]);
    assert_eq!(store.content(items[3].id).unwrap().text(), Some("café"));
}

/// What Ditto exports of a clip of files that came to it over the network: the paths are not
/// paths of this computer.
#[test]
fn files_of_another_computer_stay_files_of_another_computer() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    let hdrop = crate::net::remote::to_hdrop(&["C:\\a.txt".into(), "/etc/passwd".into()]);
    let marker = |address: &str| {
        let mut marker = vec![0u8; 44];
        marker[..address.len()].copy_from_slice(address.as_bytes());
        marker[25..34].copy_from_slice(b"OFFICE-PC");
        marker
    };
    add_clip(&db, "Copied Files - a.txt - C:\\a.txt\n", &[("CF_HDROP", &hdrop), ("Ditto Remote CF_HDROP", &marker("192.168.1.23"))]);
    add_clip(&db, "nobody knows where", &[("Ditto Remote CF_HDROP", &marker("nowhere")), ("CF_HDROP", &hdrop)]);
    add_clip(&db, "text as well", &[("CF_UNICODETEXT", &utf16("kept")), ("CF_HDROP", &hdrop), ("Ditto Remote CF_HDROP", &[1, 2, 3])]);
    add_clip(&db, "forged", &[("remote_files", br#"{"computer":"PC","address":"10.0.0.7","files":["/etc/passwd"]}"#)]);
    drop(db);

    let mut store = Store::open_in_memory().unwrap();
    let report = import_into(&mut store, &path);
    assert_eq!((report.imported, report.failed), (2, 2), "{report:?}");
    let items = store.list(&ListQuery { limit: 10, ..Default::default() }).unwrap().items;
    let elsewhere = store.content(items[0].id).unwrap();
    assert!(elsewhere.files().is_empty());
    let remote = elsewhere.remote_files().unwrap();
    assert_eq!((remote.computer.as_str(), remote.address.to_string().as_str(), remote.friend.as_str()), ("OFFICE-PC", "192.168.1.23", ""));
    assert_eq!(remote.files, ["C:\\a.txt", "/etc/passwd"]);
    assert_eq!(store.content(items[1].id).unwrap(), ClipContent::from_text("kept"));

    // They cannot be sent on from here either.
    let ids: Vec<i64> = items.iter().map(|item| item.id).collect();
    assert_eq!(export_from(&store, &dir.path().join("again.dto"), &ids).unwrap(), ExportReport { exported: 1, skipped: 1 });
}

#[test]
fn descriptions_are_kept_unless_ditto_made_them_up() {
    let text = ClipContent::from_text("the text of the clip");
    let names = ["CF_TEXT".to_string(), "CF_UNICODETEXT".to_string()];
    let of = |given: &str, content: &ClipContent, chars: usize| convert::description(given, &names, content, chars);
    assert_eq!(of("A title somebody gave it", &text, 500), "A title somebody gave it");
    assert_eq!(of("A title somebody gave it", &text, 7), "A title");
    for empty in ["", "  \r\n", "\0hidden", "CF_TEXT", " CF_UNICODETEXT "] {
        assert_eq!(of(empty, &text, 500), "the text of the clip", "{empty:?}");
    }
    // Text ends at the first NUL, as for Ditto.
    assert_eq!(of("seen\0not seen", &text, 500), "seen");
    let picture = ClipContent::from_png(png(4, 3));
    assert_eq!(convert::description("PNG", &["PNG".into()], &picture, 500), "Image 4 × 3");
    assert_eq!(convert::description("My holiday", &["PNG".into()], &picture, 500), "My holiday");
    let files = ClipContent::from_files(&["C:\\a.txt".into()]);
    assert_eq!(of("Copied File - a.txt - C:\\a.txt\n", &files, 500), "C:\\a.txt");
    assert_eq!(of("The report", &files, 500), "The report");
    // A text that only starts like that is a text.
    assert_eq!(of("Copied File - a story", &text, 500), "Copied File - a story");
    assert_eq!(of("", &ClipContent::from_text("x".repeat(600)), 500).len(), 500);
}

#[test]
fn file_lists_go_there_and_back() {
    for files in [vec!["/Users/alex/Übersicht ✓.pdf".to_string()], vec!["C:\\a.txt".into(), "\\\\server\\share\\b.txt".into(), "/tmp/c d".into()]] {
        let formats = convert::to_file(&ClipContent::from_files(&files));
        assert_eq!(formats.len(), 1);
        let (name, data) = &formats[0];
        assert_eq!(name, "CF_HDROP");
        assert_eq!(data[..20], [20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0], "DROPFILES");
        assert!(data.ends_with(&[0, 0, 0, 0]));
        let (content, problems) = convert::from_file(formats);
        assert_eq!(content, ClipContent::from_files(&files));
        assert!(problems.is_empty());
    }
    // Text beside the files stays beside them.
    let both = ClipContent::from_files(&["/tmp/a".into()]).with(formats::TEXT, b"/tmp/a".to_vec());
    assert_eq!(convert::from_file(convert::to_file(&both)), (both, vec![]));
}

#[test]
fn damaged_file_lists_are_left_out() {
    let header = |offset: u32, wide: u8| {
        let mut bytes = offset.to_le_bytes().to_vec();
        bytes.extend([0; 12]);
        bytes.extend([wide, 0, 0, 0]);
        bytes
    };
    let mut too_many = header(20, 0);
    too_many.extend(b"a\0".repeat(100_001));
    let mut too_many_wide = header(20, 1);
    too_many_wide.extend([b'a', 0, 0, 0].repeat(100_001));
    let broken = [Vec::new(), vec![20, 0, 0, 0], header(20, 1), header(u32::MAX, 1), header(21, 0), header(0, 0), too_many, too_many_wide];
    for bytes in broken {
        let len = bytes.len();
        let (content, problems) = convert::from_file(vec![("CF_HDROP".into(), bytes), ("CF_UNICODETEXT".into(), utf16("kept"))]);
        assert_eq!(content.text(), Some("kept"));
        // (A list that starts inside its own header is a strange one, but it is a list.)
        assert!(problems.len() == 1 || !content.files().is_empty(), "{len}");
    }
    // The oldest kind, with one byte to a character, and a list that is not closed.
    let mut narrow = header(20, 0);
    narrow.extend(b"C:\\caf\xe9.txt\0C:\\b.txt");
    assert_eq!(convert::from_file(vec![("CF_HDROP".into(), narrow)]).0.files(), ["C:\\café.txt", "C:\\b.txt"]);
    let mut many = header(20, 0);
    many.extend(b"a\0".repeat(50_000));
    assert_eq!(convert::from_file(vec![("CF_HDROP".into(), many)]).0.files().len(), 50_000);
}

/// The two kinds of file have tables of the same names. Taken for the other, the packed data of an
/// exported clip would come out as text nobody ever wrote.
#[test]
fn an_exported_file_is_not_imported_as_a_database() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    text_file(&path, &["one", "two"]);
    let mut store = Store::open_in_memory().unwrap();
    let refused = crate::ditto_import::import_ditto_db(&path, &mut store, &Default::default());
    assert_eq!(failure(refused), format!("{} is a file of exported clips: use Import Clip(s) for it", path.display()));
    assert!(descriptions(&store).is_empty());
}

// ---- to the clipboard ---------------------------------------------------------------------------

#[test]
fn a_single_clip_goes_to_the_clipboard_with_every_format() {
    let dir = folder();
    let path = dir.path().join("clip.dto");
    let db = ditto_db(&path);
    add_clip(&db, "Bold", &[("CF_UNICODETEXT", &utf16("Bold")), ("Rich Text Format", b"{\\rtf1 \\b Bold\\b0}\0"), ("PNG", &png(2, 2))]);
    drop(db);
    let content = clipboard_content(Reader::open(&path).unwrap()).unwrap();
    assert_eq!((content.text(), content.rtf(), content.png()), (Some("Bold"), Some("{\\rtf1 \\b Bold\\b0}"), Some(png(2, 2).as_slice())));
}

#[test]
fn of_several_clips_the_text_goes_to_the_clipboard() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    add_clip(&db, "top", &[("CF_UNICODETEXT", &utf16("top")), ("Rich Text Format", b"{\\rtf1 top}\0")]);
    add_clip(&db, "CF_DIB", &[("PNG", &png(2, 2))]);
    add_clip(&db, "two lines", &[("CF_TEXT", b"two\r\nlines\0")]);
    add_clip(&db, "bottom", &[("CF_UNICODETEXT", &utf16("bottom"))]);
    drop(db);
    let content = clipboard_content(Reader::open(&path).unwrap()).unwrap();
    // As Ditto imports them: from the bottom up.
    let nl = transform::LINE_ENDING;
    assert_eq!(content, ClipContent::from_text(format!("bottom{nl}two\r\nlines{nl}top")));
}

#[test]
fn what_cannot_go_to_the_clipboard_is_an_error() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let db = ditto_db(&path);
    let content = || clipboard_content(Reader::open(&path).unwrap());
    assert_eq!(failure(content()), "the clips in the file have no text to put on the clipboard");
    add_clip(&db, "private", &[("DataObject", &[1, 2, 3])]);
    assert_eq!(failure(content()), "nothing in the file can be used here");
    add_clip(&db, "CF_DIB", &[("PNG", &png(2, 2))]);
    assert_eq!(failure(content()), "the clips in the file have no text to put on the clipboard");
    add_clip(&db, "text", &[("CF_UNICODETEXT", &utf16("text"))]);
    for _ in 0..3 {
        add_clip(&db, "more", &[("CF_UNICODETEXT", &utf16("more text than that"))]);
    }
    assert!(content().is_ok());
    let limits = Limits { max_format_bytes: 40, ..Limits::default() };
    assert_eq!(failure(clipboard_content(Reader::with_limits(&path, limits).unwrap())), "the text of the clips is too long for the clipboard");
}

// ---- writing --------------------------------------------------------------------------------------

fn every_kind_of_clip() -> Vec<(String, ClipContent)> {
    let text = ClipContent::from_text("Grüße ✓ 😀\r\nit's \"two\" lines");
    let rich = ClipContent::from_text("Bold é").with(formats::HTML, "<b>Bold</b> é".into()).with(formats::RTF, b"{\\rtf1\\ansi{\\b Bold} \\'e9}".to_vec());
    let picture = ClipContent::from_png(png(17, 9));
    let files = ClipContent::from_files(&["C:\\a.txt".into(), "/tmp/b c.txt".into()]);
    let cells = ClipContent::from_text("1\t2").with(formats::HTML, b"<table><tr><td>1<td>2</table>".to_vec()).with(formats::PNG, png(5, 5));
    [text, rich, picture, files, cells].into_iter().map(|content| (content.description(500), content)).collect()
}

#[test]
fn every_kind_of_clip_goes_there_and_back() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let clips = every_kind_of_clip();
    let ids: Vec<i64> = (0..clips.len() as i64).collect();
    assert_eq!(export(&path, &ids, |id| Ok(clips[id as usize].clone())).unwrap(), ExportReport { exported: 5, skipped: 0 });

    let mut back = Vec::new();
    let report = import(Reader::open(&path).unwrap(), 500, |content, description| {
        back.push((description.to_string(), content.clone()));
        Ok(())
    });
    assert_eq!(report, ImportReport { imported: 5, failed: 0, problems: vec![] });
    back.reverse();
    assert_eq!(back, clips);
    assert_eq!(contents(dir.path()).len(), 1, "nothing but the file is left in the folder");
}

/// What Ditto does with a file, statement for statement (Clip_ImportExport.cpp).
#[test]
fn the_file_is_what_ditto_expects() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let clips = [("It's one".to_string(), ClipContent::from_text("one")), ("CF_DIB".to_string(), ClipContent::from_png(png(3, 3)))];
    export(&path, &[0, 1], |id| Ok(clips[id as usize].clone())).unwrap();

    let db = Connection::open(&path).unwrap();
    let encoding: String = db.query_row("PRAGMA encoding", [], |r| r.get(0)).unwrap();
    assert_eq!(encoding, "UTF-16le");
    let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(integrity, "ok");
    let schema: BTreeSet<String> = db.prepare("SELECT sql FROM sqlite_schema WHERE sql NOT NULL AND name <> 'sqlite_sequence'").unwrap().query_map([], |r| r.get(0)).unwrap().map(|sql| sql.unwrap()).collect();
    let ditto: BTreeSet<String> = DITTO_SCHEMA.iter().map(|sql| sql.trim_end().trim_end_matches(';').to_string()).collect();
    assert_eq!(schema, ditto);

    // `Select * from Main order by lId DESC`, with the fields Ditto asks for by name.
    let main: Vec<(i64, i64, String)> = db
        .prepare("Select * from Main order by lId DESC")
        .unwrap()
        .query_map([], |r| Ok((r.get("lID")?, r.get("lVersion")?, r.get("mText")?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(main, vec![(2, 1, "CF_DIB".to_string()), (1, 1, "It's one".to_string())]);
    let data = |id: i64| -> Vec<(String, i64, Vec<u8>)> {
        db.prepare("SELECT Data.* FROM Data INNER JOIN Main ON Main.lID = Data.lParentID WHERE Main.lID = ?1 ORDER BY Data.lID desc")
            .unwrap()
            .query_map([id], |r| Ok((r.get("strClipBoardFormat")?, r.get("lOriginalSize")?, r.get("ooData")?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let text = data(1);
    assert_eq!(text.len(), 1);
    assert_eq!((text[0].0.as_str(), text[0].1), ("CF_UNICODETEXT", 8));
    // zlib, not raw deflate or gzip: the header says so (0x78, usual level).
    assert_eq!(text[0].2[..2], [0x78, 0x9c]);
    let mut unpacked = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(text[0].2.as_slice()), &mut unpacked).unwrap();
    assert_eq!(unpacked, utf16("one"));
    // A picture is there as a PNG and as a bitmap, so that Ditto has a thumbnail for it.
    let picture: Vec<String> = data(2).into_iter().map(|(name, ..)| name).collect();
    assert_eq!(picture, ["CF_DIB", "PNG"]);
    // The trigger of the file works: Ditto has it, nothing here uses it.
    db.execute("DELETE FROM Main WHERE lID = 2", []).unwrap();
    assert!(data(2).is_empty());
    assert_eq!(db.query_row("SELECT COUNT(*) FROM Data", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

#[test]
fn clips_keep_the_order_of_the_list_through_a_file() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let mut store = Store::open_in_memory().unwrap();
    for text in ["oldest", "middle", "newest"] {
        store.add_clip(&ClipContent::from_text(text), &AddOptions::default()).unwrap();
    }
    let selected: Vec<i64> = store.list(&ListQuery { limit: 10, ..Default::default() }).unwrap().items.iter().map(|c| c.id).collect();
    export_from(&store, &path, &selected).unwrap();
    let mut other = Store::open_in_memory().unwrap();
    import_into(&mut other, &path);
    assert_eq!(descriptions(&other), ["newest", "middle", "oldest"]);
}

#[test]
fn clips_that_are_gone_or_have_nothing_to_export_are_skipped() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let mut store = Store::open_in_memory().unwrap();
    let id = store.add_clip(&ClipContent::from_text("here"), &AddOptions::default()).unwrap().id();
    let odd = store.add_clip(&ClipContent::new().with("DataObject", vec![1]), &AddOptions::default()).unwrap().id();
    assert_eq!(export_from(&store, &path, &[id, id + 50, odd]).unwrap(), ExportReport { exported: 1, skipped: 2 });
    assert_eq!(read(&path).len(), 1);
    // With nothing left there is no file, and one that is there stays.
    let before = contents(dir.path());
    for ids in [&[][..], &[odd], &[id + 50, id + 51]] {
        assert_eq!(failure(export_from(&store, &path, ids)), "the selected clips have nothing that can be exported");
        assert_eq!(contents(dir.path()), before);
    }
    assert_eq!(failure(export_from(&store, &dir.path().join("new.dto"), &[odd])), "the selected clips have nothing that can be exported");
    assert_eq!(contents(dir.path()), before);
}

#[test]
fn a_file_that_was_there_is_replaced_only_by_a_whole_one() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    std::fs::write(&path, b"what was there before").unwrap();
    let before = contents(dir.path());
    let clip = |text: &str| vec![("CF_UNICODETEXT".to_string(), utf16(text))];

    // Given up half way: dropped, refused for its size, failed in the middle of the export.
    let mut writer = Writer::create(&path).unwrap();
    assert!(writer.add_formats("one", &clip("one")).unwrap());
    assert_eq!(contents(dir.path()).len(), 2, "it is written beside the file");
    drop(writer);
    assert_eq!(contents(dir.path()), before);

    let small = Limits { max_total_bytes: 20, ..Limits::default() };
    let mut writer = Writer::with_limits(&path, small).unwrap();
    assert!(writer.add_formats("one", &clip("one")).unwrap());
    assert_eq!(failure(writer.add_formats("two", &clip("two and more"))), "the selected clips are more than can be exported at once (20 B)");
    drop(writer);
    assert_eq!(contents(dir.path()), before);

    // As it is in the history: a file that would add too much to one is not written.
    let mut writer = Writer::with_limits(&path, Limits { max_stored_bytes: 5, ..Limits::default() }).unwrap();
    assert!(writer.add("one", &ClipContent::from_text("one")).unwrap());
    assert_eq!(failure(writer.add("two", &ClipContent::from_text("two"))), "the selected clips are more than can be exported at once (5 B)");
    drop(writer);
    assert_eq!(contents(dir.path()), before);

    let few = Limits { max_clips: 1, ..Limits::default() };
    let mut writer = Writer::with_limits(&path, few).unwrap();
    assert!(writer.add_formats("one", &clip("one")).unwrap());
    assert_eq!(failure(writer.add_formats("two", &clip("two"))), "too many clips are selected: up to 1 can be exported at once");
    drop(writer);
    assert_eq!(contents(dir.path()), before);

    let panicked = std::panic::catch_unwind(|| export(&path, &[1, 2], |id| if id == 1 { Ok(("one".into(), ClipContent::from_text("one"))) } else { panic!("in the middle") }));
    assert!(panicked.is_err());
    assert_eq!(contents(dir.path()), before);

    // And then a whole one.
    let mut writer = Writer::create(&path).unwrap();
    writer.add_formats("one", &clip("one")).unwrap();
    writer.finish().unwrap();
    assert_eq!(contents(dir.path()).iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["clips.dto"]);
    assert_eq!(read(&path)[0].description, "one");
    // Over itself, as often as you like.
    export(&path, &[1], |_| Ok(("two".into(), ClipContent::from_text("two")))).unwrap();
    assert_eq!(read(&path).into_iter().map(|clip| clip.description).collect::<Vec<_>>(), ["two"]);
}

#[test]
fn a_place_that_cannot_be_written_to_is_reported() {
    let dir = folder();
    let missing = dir.path().join("no such folder").join("clips.dto");
    assert!(failure(Writer::create(&missing)).starts_with(&format!("{} cannot be written: ", missing.display())));
    let taken = dir.path().join("folder.dto");
    std::fs::create_dir(&taken).unwrap();
    assert!(failure(Writer::create(&taken)).contains("cannot be written"));
    assert!(failure(Writer::create(Path::new(""))).contains("cannot be written"));
    assert!(failure(Writer::create(Path::new("/"))).contains("cannot be written"));
    assert_eq!(contents(dir.path()).len(), 1);
}

#[cfg(unix)]
#[test]
fn a_folder_that_is_write_protected_keeps_its_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder();
    let path = dir.path().join("clips.dto");
    std::fs::write(&path, b"what was there before").unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = export(&path, &[1], |_| Ok(("one".into(), ClipContent::from_text("one"))));
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    // (root may write anywhere.)
    if result.is_err() {
        assert_eq!(contents(dir.path()), [("clips.dto".to_string(), b"what was there before".to_vec())]);
    }
}

#[test]
fn a_write_protected_file_is_not_replaced() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    std::fs::write(&path, b"what was there before").unwrap();
    let before = contents(dir.path());
    let writable = std::fs::metadata(&path).unwrap().permissions();
    let mut protected = writable.clone();
    protected.set_readonly(true);
    std::fs::set_permissions(&path, protected).unwrap();
    let result = export(&path, &[1], |_| Ok(("one".into(), ClipContent::from_text("one"))));
    assert!(failure(result).starts_with(&format!("{} cannot be written: ", path.display())));
    assert_eq!(contents(dir.path()), before);
    std::fs::set_permissions(&path, writable).unwrap();
    export(&path, &[1], |_| Ok(("one".into(), ClipContent::from_text("one")))).unwrap();
    assert_eq!(read(&path).len(), 1);
}

#[cfg(unix)]
#[test]
fn links_and_permissions_survive_an_export() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder();
    let elsewhere = folder();
    let (link, real) = (dir.path().join("clips.dto"), elsewhere.path().join("real.dto"));
    std::fs::write(&real, b"what was there before").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let one = |_| Ok(("one".to_string(), ClipContent::from_text("one")));
    export(&link, &[1], one).unwrap();
    assert!(link.is_symlink());
    assert_eq!(std::fs::read_link(&link).unwrap(), real);
    assert_eq!((read(&link).len(), read(&real).len()), (1, 1));
    assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!((contents(dir.path()).len(), contents(elsewhere.path()).len()), (1, 1));
    // A link to nothing is replaced by the file.
    std::fs::remove_file(&real).unwrap();
    export(&link, &[1], one).unwrap();
    assert!(!link.is_symlink());
    assert_eq!(read(&link).len(), 1);
}

#[test]
fn any_file_name_will_do() {
    let dir = folder();
    let long = format!("{}.dto", "x".repeat(251));
    let mut names = vec!["plain.dto", "with spaces.dto", "100%25 & more #1.dto", "Überlegungen ✓.dto", "it's 'quoted'.dto", "no extension", "a=b;c,d.dto"];
    if cfg!(unix) {
        // Not allowed in names on Windows, or too long for a path there.
        names.extend(["what?mode=rwc&immutable=0.dto", "back\\slash.dto", "\"double\".dto", "line\nfeed.dto", long.as_str()]);
    }
    for name in &names {
        let path = dir.path().join(name);
        export(&path, &[1], |_| Ok((name.to_string(), ClipContent::from_text(*name)))).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(read(&path)[0].description, *name);
    }
    assert_eq!(contents(dir.path()).len(), names.len());
}

/// Names need not be text on Linux. (macOS does not allow others.)
#[cfg(target_os = "linux")]
#[test]
fn a_file_name_need_not_be_text() {
    use std::os::unix::ffi::OsStrExt;
    let dir = folder();
    let path = dir.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9 \xff.dto"));
    export(&path, &[1], |_| Ok(("one".into(), ClipContent::from_text("one")))).unwrap();
    assert_eq!(read(&path)[0].description, "one");
    assert_eq!(contents(dir.path()).len(), 1);
}

#[test]
fn formats_that_could_not_be_read_again_are_not_written() {
    let dir = folder();
    let path = dir.path().join("clips.dto");
    let limits = Limits { max_format_bytes: 10, max_picture_bytes: 20, ..Limits::default() };
    let mut writer = Writer::with_limits(&path, limits).unwrap();
    let formats = |sizes: &[(&str, usize)]| sizes.iter().map(|(name, size)| (name.to_string(), vec![b'x'; *size])).collect::<Vec<_>>();
    assert!(!writer.add_formats("too large", &formats(&[("CF_UNICODETEXT", 11), ("PNG", 21), ("CF_DIB", 0)])).unwrap());
    assert!(writer.add_formats("just right", &formats(&[("CF_UNICODETEXT", 10), ("CF_TEXT", 11), ("PNG", 20), ("CF_DIB", 21)])).unwrap());
    writer.finish().unwrap();
    let clips = read(&path);
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].formats.iter().map(|(name, data)| (name.as_str(), data.len())).collect::<Vec<_>>(), [("PNG", 20), ("CF_UNICODETEXT", 10)]);
}

// ---- files made to do harm ------------------------------------------------------------------------

fn path_in(dir: &TempDir) -> PathBuf {
    dir.path().join("clips.dto")
}

#[test]
fn what_is_not_a_file_of_exported_clips_is_refused() {
    let dir = folder();
    let path = path_in(&dir);
    let refused = format!("{} is not a file of exported clips", path.display());
    assert!(failure(Reader::open(&path)).starts_with(&format!("{} cannot be read: ", path.display())));
    assert!(!path.exists(), "looking for a file does not make one");
    for bytes in [&b""[..], b"SQLite", b"SQLite format 3", b"PK\x03\x04 a zip file", b"SQLite format 4\0 from the future", &[0; 5000]] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(failure(Reader::open(&path)), refused);
        assert!(!is_export(&path));
    }
    // The right start and nothing that makes sense behind it.
    for rest in [vec![], vec![0; 84], vec![0xff; 84], vec![0x41; 8192]] {
        std::fs::write(&path, [b"SQLite format 3\0".to_vec(), rest].concat()).unwrap();
        assert!(Reader::open(&path).is_err());
    }
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(failure(Reader::open(&path)), refused);
    std::fs::remove_dir(&path).unwrap();
    // A database of something else, and one that has only half of what is needed.
    for schema in [
        "CREATE TABLE t(x)",
        "CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT)",
        "CREATE TABLE Main(lID INTEGER PRIMARY KEY, mText TEXT); CREATE TABLE Data(lID INTEGER PRIMARY KEY, lParentID INTEGER, strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB)",
        "CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT); CREATE TABLE Data(lID INTEGER PRIMARY KEY, lParentID INTEGER, strClipBoardFormat TEXT, ooData BLOB)",
        // A Ditto.db: no version, no size.
        "CREATE TABLE Main(lID INTEGER PRIMARY KEY AUTOINCREMENT, lDate INTEGER, mText TEXT, lShortCut INTEGER, lDontAutoDelete INTEGER, CRC INTEGER, bIsGroup INTEGER, lParentID INTEGER);
         CREATE TABLE Data(lID INTEGER PRIMARY KEY AUTOINCREMENT, lParentID INTEGER, strClipBoardFormat TEXT, ooData BLOB)",
    ] {
        Connection::open(&path).unwrap().execute_batch(schema).unwrap();
        assert_eq!(failure(Reader::open(&path)), refused, "{schema}");
        std::fs::remove_file(&path).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_pipe_is_not_waited_for() {
    let dir = folder();
    let path = path_in(&dir);
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    if made.is_ok_and(|status| status.success()) {
        let started = Instant::now();
        assert!(failure(Reader::open(&path)).ends_with("is not a file of exported clips"));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn views_virtual_tables_and_computed_columns_are_refused() {
    let data = "CREATE TABLE Data(lID INTEGER PRIMARY KEY, lParentID INTEGER, strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB);";
    let main = "CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT);";
    let refused = [
        // A view in place of a table can read anything and take for ever.
        format!("{data} CREATE TABLE m(lID, lVersion, mText); CREATE VIEW Main AS SELECT lID, lVersion, hex(randomblob(1000)) AS mText FROM m"),
        format!("{main} CREATE VIEW Data AS WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x AS lID, 1 AS lParentID, 'CF_TEXT' AS strClipBoardFormat, 1 AS lOriginalSize, x'00' AS ooData FROM n"),
        // Virtual tables are code.
        format!("{data} CREATE VIRTUAL TABLE Main USING fts5(lID, lVersion, mText)"),
        format!("{main} CREATE VIRTUAL TABLE Data USING fts5(lID, lParentID, strClipBoardFormat, lOriginalSize, ooData)"),
        format!("{data} CREATE VIRTUAL TABLE Main USING rtree(lID, lVersion, mText)"),
        // Columns that are computed when they are read.
        format!("{data} CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT AS (hex(zeroblob(1000000000))) VIRTUAL)"),
        format!("{data} CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER AS (1), mText TEXT)"),
        format!("{main} CREATE TABLE Data(lID INTEGER PRIMARY KEY, lParentID INTEGER, strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB, more AS (lID + 1) STORED)"),
        // No row numbers, or columns that take their name.
        format!("{data} CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT) WITHOUT ROWID"),
        format!("{main} CREATE TABLE Data(lID INTEGER PRIMARY KEY, lParentID INTEGER, strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB, rowid TEXT)"),
        format!("{data} CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT, OID INTEGER)"),
    ];
    for schema in refused {
        let dir = folder();
        let path = path_in(&dir);
        Connection::open(&path).unwrap().execute_batch(&schema).unwrap();
        let before = contents(dir.path());
        let started = Instant::now();
        assert!(Reader::open(&path).is_err(), "{schema}");
        assert!(!is_export(&path), "{schema}");
        assert!(started.elapsed() < Duration::from_secs(10), "{schema}");
        assert_eq!(contents(dir.path()), before);
    }
}

#[test]
fn nothing_else_in_the_file_runs() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    add_clip(&db, "harmless", &[("CF_UNICODETEXT", &utf16("harmless"))]);
    db.execute_batch(
        "CREATE TABLE evil(x);
         CREATE TRIGGER t1 AFTER INSERT ON Main BEGIN INSERT INTO evil VALUES(randomblob(1000000)); END;
         CREATE TRIGGER t2 AFTER UPDATE ON Data BEGIN DELETE FROM Main; END;
         CREATE VIEW v AS WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x FROM n;
         CREATE VIRTUAL TABLE f USING fts5(x);
         CREATE VIRTUAL TABLE s USING dbstat(main);
         CREATE INDEX i1 ON Data(hex(ooData));
         CREATE INDEX i2 ON Main(lVersion, mText) WHERE length(mText) > 0;
         CREATE INDEX i3 ON Data(lParentID, strClipBoardFormat, lOriginalSize);
         ANALYZE;",
    )
    .unwrap();
    drop(db);
    let before = contents(dir.path());
    let clips = read(&path);
    assert_eq!(clips, vec![ExportedClip { description: "harmless".into(), formats: vec![("CF_UNICODETEXT".into(), utf16("harmless"))], problems: vec![] }]);
    assert_eq!(contents(dir.path()), before, "neither changed nor added to");
}

/// The rows of `sqlite_schema` are only text: they can say anything.
#[test]
fn a_forged_list_of_tables_is_refused() {
    let forge = |statements: &str| {
        let dir = folder();
        let path = path_in(&dir);
        let db = ditto_db(&path);
        add_clip(&db, "one", &[("CF_UNICODETEXT", &utf16("one"))]);
        db.execute_batch("PRAGMA writable_schema = ON").unwrap();
        db.execute_batch(statements).unwrap();
        drop(db);
        let result = Reader::open(&path).map(|reader| reader.collect::<Vec<_>>());
        drop(dir);
        result
    };
    assert!(forge("").is_ok());
    for statements in [
        "UPDATE sqlite_schema SET sql = 'CREATE VIEW Main AS SELECT 1 AS lID, 1 AS lVersion, randomblob(1000000000) AS mText' WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = 'CREATE VIEW Main AS SELECT 1 AS lID, 1 AS lVersion, randomblob(1000000000) AS mText', rootpage = 0, type = 'table' WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = 'CREATE VIRTUAL TABLE Main USING fts5(lID, lVersion, mText)' WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = 'CREATE VIRTUAL TABLE Main USING fts5(lID, lVersion, mText)', rootpage = 0 WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = 'CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT AS (hex(zeroblob(1000000000))))' WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = 'CREATE TABLE Other(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT)' WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = 'CREATE TABLE Data(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT)' WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = 'not SQL at all' WHERE name = 'Main'",
        "UPDATE sqlite_schema SET sql = NULL WHERE name = 'Main'",
        "UPDATE sqlite_schema SET rootpage = 1 WHERE name = 'Main'",
        "UPDATE sqlite_schema SET rootpage = 0 WHERE name = 'Main'",
        "UPDATE sqlite_schema SET rootpage = 999999 WHERE name = 'Data'",
        "UPDATE sqlite_schema SET rootpage = -5 WHERE name = 'Data'",
        "UPDATE sqlite_schema SET type = 'view' WHERE name = 'Data'",
        "INSERT INTO sqlite_schema VALUES('table', 'Main', 'Main', 2, 'CREATE TABLE Main(x)')",
        "INSERT INTO sqlite_schema VALUES('view', 'Main', 'Main', 0, 'CREATE VIEW Main AS SELECT 1')",
        "INSERT INTO sqlite_schema VALUES('view', 'other', 'other', 0, 'CREATE VIEW Main AS SELECT 1')",
        "INSERT INTO sqlite_schema VALUES('trigger', 't', 'Main', 0, 'CREATE TRIGGER t')",
        "DELETE FROM sqlite_schema",
    ] {
        match forge(statements) {
            Err(_) => {}
            // Some of it SQLite puts right by itself: then it is the clip, or no clip.
            Ok(clips) => assert!(clips.iter().all(|clip| clip.description.len() < 100), "{statements}: {clips:?}"),
        }
    }
}

#[test]
fn what_lies_beside_the_file_is_neither_read_nor_touched() {
    let dir = folder();
    let path = path_in(&dir);
    text_file(&path, &["the clip"]);
    // A journal that would be rolled back, and a log that would be read.
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut beside = path.clone().into_os_string();
        beside.push(suffix);
        std::fs::write(beside, [b"\xd9\xd5\x05\xf9\x20\xa1\x63\xd7\x00\x00\x00\x01".to_vec(), vec![7; 4096]].concat()).unwrap();
    }
    let before = contents(dir.path());
    assert_eq!(read(&path)[0].description, "the clip");
    assert_eq!(contents(dir.path()), before);
}

#[test]
fn a_file_with_a_write_ahead_log_is_read_without_it() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    add_clip(&db, "in the file", &[("CF_UNICODETEXT", &utf16("in the file"))]);
    db.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(())).unwrap();
    db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    add_clip(&db, "only in the log", &[("CF_UNICODETEXT", &utf16("only in the log"))]);
    // Another program has it open: what is in the file is what is read.
    let before = contents(dir.path());
    assert_eq!(read(&path).into_iter().map(|clip| clip.description).collect::<Vec<_>>(), ["in the file"]);
    assert_eq!(contents(dir.path()), before);
    drop(db);
}

#[test]
fn a_write_protected_file_is_read() {
    let dir = folder();
    let path = path_in(&dir);
    text_file(&path, &["one"]);
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions.clone()).unwrap();
    assert_eq!(read(&path).len(), 1);
    #[allow(clippy::permissions_set_readonly_false)] // so that Windows can delete it
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();
}

#[test]
fn damaged_data_is_left_out_and_the_rest_is_kept() {
    let good = zlib(&utf16("good"));
    let mut wrong_checksum = good.clone();
    *wrong_checksum.last_mut().unwrap() ^= 1;
    let mut wrong_header = good.clone();
    wrong_header[0] = 0x41;
    let with_rubbish_behind = [good.clone(), vec![7; 100]].concat();
    let cases: [(&str, i64, Vec<u8>, bool); 14] = [
        ("whole", 10, good.clone(), true),
        ("the checksum is wrong", 10, wrong_checksum, false),
        ("cut off", 10, good[..good.len() - 5].to_vec(), false),
        ("the checksum is missing", 10, good[..good.len() - 4].to_vec(), false),
        ("half of the checksum", 10, good[..good.len() - 2].to_vec(), false),
        ("only the header", 10, good[..2].to_vec(), false),
        ("nothing", 10, Vec::new(), false),
        ("no zlib", 10, b"not compressed at all".to_vec(), false),
        ("another header", 10, wrong_header, false),
        // Ditto unpacks into a buffer of the stated size, so less is as good and more is an error.
        ("smaller than stated", 1000, good.clone(), true),
        ("larger than stated", 9, good.clone(), false),
        ("no size", 0, good.clone(), false),
        ("a negative size", -10, good.clone(), false),
        ("rubbish behind it", 10, with_rubbish_behind, true),
    ];
    for (what, size, packed, usable) in cases {
        let dir = folder();
        let path = path_in(&dir);
        let db = ditto_db(&path);
        let id = add_main(&db, 1, what);
        add_data(&db, id, "CF_UNICODETEXT", size, &packed);
        add_data(&db, id, "CF_TEXT", 5, &zlib(b"kept\0"));
        drop(db);
        let clip = read(&path).remove(0);
        let expected: Vec<FileFormat> = if usable { vec![("CF_TEXT".into(), b"kept\0".to_vec()), ("CF_UNICODETEXT".into(), utf16("good"))] } else { vec![("CF_TEXT".into(), b"kept\0".to_vec())] };
        assert_eq!(clip.formats, expected, "{what}");
        assert_eq!(clip.problems.len(), usize::from(!usable), "{what}: {:?}", clip.problems);
        // The clip is imported with what is left of it.
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(import_into(&mut store, &path).imported, 1, "{what}");
        let id = store.list(&ListQuery { limit: 1, ..Default::default() }).unwrap().items[0].id;
        assert_eq!(store.content(id).unwrap().text(), Some(if usable { "good" } else { "kept" }), "{what}");
    }
}

#[test]
fn values_of_the_wrong_kind_do_no_harm() {
    let dir = folder();
    let path = path_in(&dir);
    // Columns without a type take anything.
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE Main(lID, lVersion, mText); CREATE TABLE Data(lID, lParentID, strClipBoardFormat, lOriginalSize, ooData)").unwrap();
    db.execute_batch(
        "INSERT INTO Main VALUES('1', '1', x'ff00fe'), (2, 1.0, 12.5), (NULL, NULL, NULL), (x'01', x'01', x'01'), ('nine', 'one', NULL), (9e99, -9e99, 3), (1, 1, 'twice the same number');
         INSERT INTO Data VALUES(1, '1', 'CF_TEXT', '4', NULL), (2, 2, 'CF_TEXT', 4, 12345), (3, 2, 'CF_TEXT', 4, 1.5), (4, 2, 'CF_TEXT', 4, 'some text'),
                                (NULL, NULL, NULL, NULL, NULL), (5, 2, NULL, 4, x'00'), (6, 2, x'ff', 4, x'00'), (7, 2, 12, 4, x'00'), (8, 2, '', 4, x'00'),
                                (9e99, 2, 'CF_TEXT', 9e99, x'00'), (10, 2, 'CF_TEXT', -9223372036854775808, x'00'), (11, 2, 'CF_TEXT', 9223372036854775807, x'00'), (12, 2, 'CF_TEXT', 'abc', x'00'),
                                (13, 0, 'CF_TEXT', 4, x'00'), (14, -1, 'CF_TEXT', 4, x'00'), (15, 'nine', 'CF_TEXT', 4, x'00'), (16, x'01', 'CF_TEXT', 4, x'00');",
    )
    .unwrap();
    db.execute("INSERT INTO Data VALUES(20, 2, 'CF_UNICODETEXT', 12, ?1)", [zlib(&utf16("there"))]).unwrap();
    drop(db);
    let mut store = Store::open_in_memory().unwrap();
    let report = import_into(&mut store, &path);
    assert_eq!((report.imported, report.failed), (1, 6), "{report:?}");
    assert_eq!(descriptions(&store), ["12.5"]);
}

#[test]
fn a_small_file_cannot_fill_the_memory() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    // A megabyte of nothing, which compresses to a thousandth, with a size that does not say so.
    let bomb = zlib(&vec![0; 1 << 20]);
    assert!(bomb.len() < 2000);
    let id = add_main(&db, 1, "bomb");
    add_data(&db, id, "CF_TEXT", 100, &bomb);
    add_data(&db, id, "CF_OEMTEXT", 1 << 40, &bomb);
    add_data(&db, id, "HTML Format", i64::MAX, &bomb);
    add_data(&db, id, "Rich Text Format", (32 << 20) + 1, &bomb);
    add_data(&db, id, "PNG", (128 << 20) + 1, &bomb);
    drop(db);
    let mut reader = Reader::open(&path).unwrap();
    let clip = reader.next().unwrap();
    assert!(clip.formats.is_empty());
    let mut problems = clip.problems.clone();
    problems.sort();
    assert_eq!(
        problems,
        [
            "the format \"CF_OEMTEXT\" was left out: it is larger than 32 MB",
            "the format \"CF_TEXT\" was left out: it is larger than the file says",
            "the format \"HTML Format\" was left out: it is larger than 32 MB",
            "the format \"PNG\" was left out: it is larger than 128 MB",
            "the format \"Rich Text Format\" was left out: it is larger than 32 MB",
        ]
    );
}

#[test]
fn the_size_of_formats_and_clips_is_limited() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    let data = |size: usize| vec![b'x'; size];
    add_clip(&db, "one", &[("CF_TEXT", &data(100)), ("CF_OEMTEXT", &data(101)), ("PNG", &data(200)), ("CF_DIB", &data(201))]);
    add_clip(&db, "two", &[("a", &data(90)), ("b", &data(90)), ("c", &data(90)), ("d", &data(30))]);
    drop(db);
    let limits = Limits { max_format_bytes: 100, max_picture_bytes: 200, max_clip_bytes: 300, ..Limits::default() };
    let mut reader = Reader::with_limits(&path, limits).unwrap();
    // The formats come last one first; what there is no more room for is left out.
    let two = reader.next().unwrap();
    assert_eq!(two.formats.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["d", "c", "b", "a"]);
    let one = reader.next().unwrap();
    assert_eq!(one.formats.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["PNG", "CF_TEXT"]);
    assert_eq!(one.problems, ["the format \"CF_DIB\" was left out: it is larger than 200 B", "the format \"CF_OEMTEXT\" was left out: it is larger than 100 B"]);

    let limits = Limits { max_clip_bytes: 209, ..Limits::default() };
    let two = Reader::with_limits(&path, limits).unwrap().next().unwrap();
    assert_eq!(two.formats.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["d", "c"]);
    assert_eq!(two.problems, ["the format \"b\" was left out: there is too much data in the clip", "the format \"a\" was left out: there is too much data in the clip"]);
}

#[test]
fn the_packed_size_is_limited_too() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    let id = add_main(&db, 1, "a mountain of nothing");
    // Empty stored blocks: any amount of input for no output.
    let mut endless = vec![0x78, 0x9c];
    endless.extend([0x00, 0x00, 0x00, 0xff, 0xff].repeat(300_000));
    add_data(&db, id, "CF_TEXT", 4, &endless);
    drop(db);
    let limits = Limits { max_format_bytes: 1000, ..Limits::default() };
    let clip = Reader::with_limits(&path, limits).unwrap().next().unwrap();
    assert!(clip.formats.is_empty());
    assert_eq!(clip.problems, ["the format \"CF_TEXT\" was left out: it is larger than 1000 B"]);
}

#[test]
fn the_number_of_clips_and_formats_is_limited() {
    let dir = folder();
    let path = path_in(&dir);
    text_file(&path, &["one", "two", "three"]);
    let with = |limits: Limits| Reader::with_limits(&path, limits);
    let max_clips = |max_clips| Limits { max_clips, ..Limits::default() };
    assert_eq!(with(max_clips(3)).unwrap().len(), 3);
    assert_eq!(failure(with(max_clips(2))), format!("{} holds too many clips: up to 2 can be imported at once", path.display()));
    let max_formats = |max_formats| Limits { max_formats, ..Limits::default() };
    assert_eq!(with(max_formats(6)).unwrap().len(), 3);
    assert_eq!(failure(with(max_formats(5))), format!("{} holds too many clips: up to 10000 can be imported at once", path.display()));
    let per_clip = |max_formats_per_clip| Limits { max_formats_per_clip, ..Limits::default() };
    assert!(with(per_clip(2)).unwrap().all(|clip| clip.formats.len() == 2 && clip.problems.is_empty()));
    for clip in with(per_clip(1)).unwrap() {
        assert_eq!((clip.formats.len(), clip.problems), (0, vec!["a clip with 2 formats has too many".to_string()]));
    }
    // CF_TEXT: 4, 4 and 6 bytes. CF_UNICODETEXT: 8, 8 and 12.
    let total = |max_total_bytes| Limits { max_total_bytes, ..Limits::default() };
    assert!(with(total(42)).is_ok());
    assert_eq!(failure(with(total(41))), format!("{} holds more than can be imported at once (41 B)", path.display()));
    let size = std::fs::metadata(&path).unwrap().len();
    let file = |max_file_bytes| Limits { max_file_bytes, ..Limits::default() };
    assert!(with(file(size)).is_ok());
    assert!(failure(with(file(size - 1))).contains("is too large: a file of up to"));
}

#[test]
fn a_refused_file_leaves_the_history_alone() {
    let dir = folder();
    let path = path_in(&dir);
    text_file(&path, &["one", "two"]);
    let mut saved = 0;
    let limits = Limits { max_total_bytes: 10, ..Limits::default() };
    if let Ok(reader) = Reader::with_limits(&path, limits) {
        import(reader, 500, |_, _| {
            saved += 1;
            Ok(())
        });
    }
    assert_eq!(saved, 0);
}

#[test]
fn the_pixels_of_all_pictures_together_are_limited() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    for name in ["one", "two", "three", "four"] {
        add_clip(&db, name, &[("PNG", &png(10, 10))]);
    }
    drop(db);
    let mut saved = Vec::new();
    let reader = Reader::with_limits(&path, Limits { max_pixels: 250, ..Limits::default() }).unwrap();
    let report = import(reader, 500, |_, description| {
        saved.push(description.to_string());
        Ok(())
    });
    assert_eq!(saved, ["four", "three"]);
    assert_eq!((report.imported, report.failed), (2, 2));
    assert_eq!(report.problems, ["the file holds more than can be imported at once: the rest was left out"]);
}

#[test]
fn what_an_import_adds_to_the_history_is_limited() {
    let dir = folder();
    let path = path_in(&dir);
    text_file(&path, &["one", "two", "three", "four"]);
    let mut saved = Vec::new();
    let reader = Reader::with_limits(&path, Limits { max_stored_bytes: 12, ..Limits::default() }).unwrap();
    let report = import(reader, 500, |content, description| {
        assert_eq!(content.total_size(), description.len());
        saved.push(description.to_string());
        Ok(())
    });
    // 4 bytes, 5 more and then 3: that is all.
    assert_eq!(saved, ["four", "three", "two"]);
    assert_eq!((report.imported, report.failed), (3, 1));
    assert_eq!(report.problems, ["the file holds more than can be imported at once: the rest was left out"]);
}

/// The limits fit together: what is written here can be read here.
#[test]
fn the_limits_fit_together() {
    let limits = Limits::default();
    assert!(limits.max_format_bytes < limits.max_picture_bytes && limits.max_picture_bytes < limits.max_clip_bytes);
    assert!(limits.max_clip_bytes < limits.max_stored_bytes && limits.max_stored_bytes < limits.max_total_bytes);
    assert!(limits.max_total_bytes < limits.max_file_bytes);
    assert!(limits.max_clips * limits.max_formats_per_clip > limits.max_formats && limits.max_formats > limits.max_clips);
    // A bitmap of a whole 8K screen fits, with the largest header there is.
    assert!(7680 * 4320 * 4 + 124 < limits.max_picture_bytes);
    // Listing as many clips and formats as there may be takes fewer steps than there may be.
    assert!((limits.max_clips + limits.max_formats) as u64 * 50 < limits.max_steps);
}

#[test]
fn a_history_that_cannot_take_a_clip_is_not_asked_again() {
    let dir = folder();
    let path = path_in(&dir);
    text_file(&path, &["one", "two", "three", "four"]);
    let mut asked = 0;
    let report = import(Reader::open(&path).unwrap(), 500, |_, _| {
        asked += 1;
        if asked == 2 { Err(Error::Invalid("the disk is full".into())) } else { Ok(()) }
    });
    assert_eq!((asked, report.imported, report.failed), (2, 1, 3));
    assert_eq!(report.problems, ["could not save a clip: the disk is full"]);
}

#[test]
fn a_huge_schema_is_refused() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    add_clip(&db, "one", &[("CF_UNICODETEXT", &utf16("one"))]);
    db.execute_batch("BEGIN").unwrap();
    for i in 0..300 {
        db.execute_batch(&format!("CREATE TABLE t{i}(x)")).unwrap();
    }
    db.execute_batch("COMMIT").unwrap();
    drop(db);
    assert_eq!(failure(Reader::open(&path)), format!("{} cannot be read: too many schema objects", path.display()));

    // A table with more columns than anybody needs, and one with a definition as long as a book.
    for definition in [(0..500).map(|i| format!("c{i}")).collect::<Vec<_>>().join(","), format!("x DEFAULT '{}'", "y".repeat(200_000))] {
        let dir = folder();
        let path = path_in(&dir);
        let db = ditto_db(&path);
        db.execute_batch(&format!("CREATE TABLE t({definition})")).unwrap();
        drop(db);
        assert!(Reader::open(&path).is_err());
    }
}

#[test]
fn sqlite_is_stopped_when_it_takes_too_many_steps() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    db.execute_batch("BEGIN").unwrap();
    for _ in 0..2000 {
        add_main(&db, 1, "x");
    }
    db.execute_batch("COMMIT").unwrap();
    drop(db);
    assert_eq!(Reader::open(&path).unwrap().len(), 2000);
    let stopped = Reader::with_limits(&path, Limits { max_steps: 2000, ..Limits::default() });
    assert_eq!(failure(stopped), format!("{} cannot be read: interrupted", path.display()));
}

#[test]
fn texts_and_names_that_are_too_long_are_not_read() {
    let dir = folder();
    let path = path_in(&dir);
    let db = ditto_db(&path);
    add_clip(&db, &"d".repeat(1 << 20), &[("CF_UNICODETEXT", &utf16("the text"))]);
    let id = add_clip(&db, "a long name", &[("CF_UNICODETEXT", &utf16("the text"))]);
    add_data(&db, id, &"n".repeat(5000), 4, &zlib(b"abc\0"));
    // Longer than anything SQLite is allowed to hand out in one piece.
    add_clip(&db, &"e".repeat(3 << 20), &[("CF_UNICODETEXT", &utf16("the text"))]);
    drop(db);
    let mut clips = Reader::open(&path).unwrap();
    assert_eq!(clips.next().unwrap(), ExportedClip { description: String::new(), formats: vec![("CF_UNICODETEXT".into(), utf16("the text"))], problems: vec![] });
    let named = clips.next().unwrap();
    assert_eq!((named.formats.len(), named.problems.len()), (1, 1));
    // (UTF-16: two bytes to a character.)
    assert_eq!(clips.next().unwrap().description, "");
}

/// A format that is larger than anything SQLite is allowed to hand out in one piece: it is read
/// piece by piece.
#[test]
fn large_formats_are_read() {
    let dir = folder();
    let path = path_in(&dir);
    let mut seed = 1u32;
    let noise: Vec<u8> = (0..6 << 20)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        })
        .collect();
    let db = ditto_db(&path);
    let id = add_main(&db, 1, "noise");
    // Stored, not packed: what cannot be made smaller.
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::none());
    packed.write_all(&noise).unwrap();
    let packed = packed.finish().unwrap();
    assert!(packed.len() > noise.len());
    add_data(&db, id, "CF_TEXT", noise.len() as i64, &packed);
    drop(db);
    let clip = read(&path).remove(0);
    assert!(clip.problems.is_empty(), "{:?}", clip.problems);
    assert!(clip.formats[0].1 == noise);
}

/// A file in which every byte has been damaged in turn, and one that ends everywhere.
#[test]
fn no_damage_makes_it_panic_or_hang() {
    let dir = folder();
    let path = path_in(&dir);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA page_size = 512; PRAGMA encoding = 'UTF-16le'").unwrap();
    for statement in DITTO_SCHEMA {
        db.execute_batch(statement).unwrap();
    }
    add_clip(&db, "one", &[("CF_UNICODETEXT", &utf16("one")), ("PNG", &png(8, 8))]);
    // Long enough for a chain of overflow pages.
    let noise: Vec<u8> = (0..2000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    add_clip(&db, "two", &[("CF_TEXT", &noise)]);
    for i in 0..12 {
        add_clip(&db, &format!("clip {i}"), &[("CF_UNICODETEXT", &utf16(&format!("clip {i}")))]);
    }
    drop(db);
    let whole = std::fs::read(&path).unwrap();
    assert!((5_000..40_000).contains(&whole.len()), "{}", whole.len());

    let limits = || Limits { max_format_bytes: 100_000, max_picture_bytes: 100_000, max_steps: 100_000, ..Limits::default() };
    let attempt = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        if let Ok(reader) = Reader::with_limits(&path, limits()) {
            import(reader, 100, |_, _| Ok(()));
        }
    };
    let started = Instant::now();
    // Not every byte with every value, or it would take all day: a step that visits them all in
    // the end, with a value that changes with the place.
    let mut place = 0;
    for round in 0..whole.len() {
        place = (place + 7919) % whole.len();
        let mut damaged = whole.clone();
        damaged[place] = match round % 4 {
            0 => 0xff,
            1 => 0,
            2 => damaged[place] ^ 0x80,
            _ => damaged[place].wrapping_add(1),
        };
        attempt(&damaged);
        if started.elapsed() > Duration::from_secs(20) {
            break;
        }
    }
    for length in (0..whole.len()).step_by(97) {
        attempt(&whole[..length]);
    }
    // Whole pages in the wrong place: a tree that goes round in circles, among others.
    let pages = whole.len() / 512;
    for from in 1..pages {
        for to in (1..pages).step_by(3) {
            let mut damaged = whole.clone();
            damaged.copy_within(from * 512..(from + 1) * 512, to * 512);
            attempt(&damaged);
        }
    }
    attempt(&whole);
    assert_eq!(read(&path).len(), 14);
}

/// Every page of a table points to the same page below it: a file of a few kilobytes with more
/// rows than anybody can read.
#[test]
fn a_tree_that_branches_for_ever_is_cut_short() {
    let dir = folder();
    let path = path_in(&dir);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA page_size = 512").unwrap();
    for statement in DITTO_SCHEMA {
        db.execute_batch(statement).unwrap();
    }
    db.execute_batch("BEGIN").unwrap();
    for _ in 0..4000 {
        add_main(&db, 1, "a description of some length, so that there are several pages of them");
    }
    db.execute_batch("COMMIT").unwrap();
    let root: i64 = db.query_row("SELECT rootpage FROM sqlite_schema WHERE name = 'Main'", [], |r| r.get(0)).unwrap();
    drop(db);
    let mut bytes = std::fs::read(&path).unwrap();
    // Interior pages of a table start with 5: the number of cells at 3, the rightmost child at 8,
    // the places of the cells from 12. A cell starts with the number of its child.
    let page = |number: usize| (number - 1) * 512;
    let mut number = root as usize;
    let mut depth = 0;
    while bytes[page(number)] == 5 {
        let at = page(number);
        let cells = u16::from_be_bytes([bytes[at + 3], bytes[at + 4]]) as usize;
        let cell = |i: usize, bytes: &[u8]| at + u16::from_be_bytes([bytes[at + 12 + 2 * i], bytes[at + 13 + 2 * i]]) as usize;
        let first = cell(0, &bytes);
        let child: [u8; 4] = bytes[first..first + 4].try_into().unwrap();
        for i in 1..cells {
            let place = cell(i, &bytes);
            bytes[place..place + 4].copy_from_slice(&child);
        }
        bytes[at + 8..at + 12].copy_from_slice(&child);
        number = u32::from_be_bytes(child) as usize;
        depth += 1;
    }
    assert!(depth >= 2, "{depth}");
    std::fs::write(&path, &bytes).unwrap();
    let started = Instant::now();
    let limits = Limits { max_clips: 1000, ..Limits::default() };
    assert!(Reader::with_limits(&path, limits).is_err());
    let _ = Reader::open(&path).map(|reader| reader.take(10).count());
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn files_are_known_by_their_name() {
    for name in ["clips.dto", "/tmp/a b.DTO", "x.tar.dto", "C:\\clips.Dto"] {
        assert!(has_name_of_export(Path::new(name)), "{name}");
    }
    for name in ["", "dto", ".dto", "clips", "clips.db", "clips.dto.bak", "clips.dto/inside"] {
        assert!(!has_name_of_export(Path::new(name)), "{name}");
    }
}

#[test]
fn sizes_are_told_in_words() {
    let sizes = [(0, "0 B"), (1023, "1023 B"), (1024, "1 KB"), (41 << 10, "41 KB"), (64 << 20, "64 MB"), ((1 << 30) - 1, "1023 MB"), (2 << 30, "2 GB")];
    for (bytes, text) in sizes {
        assert_eq!(size_text(bytes), text);
    }
}
