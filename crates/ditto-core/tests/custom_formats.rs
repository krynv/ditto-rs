//! Custom formats from end to end, without a clipboard: in the history and in a file an older
//! version can read, out of a Ditto database, over the network and back, and in the settings.
#![cfg(feature = "store")]

use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::AtomicUsize;

use ditto_core::custom_formats::{self, CustomFormats, MAX_FORMAT_BYTES, MAX_FORMATS, MAX_NAME_BYTES};
use ditto_core::ditto_import::{ImportOptions, import_ditto_db};
use ditto_core::net::formats as wire_formats;
use ditto_core::net::session::{self, Budget, Identity, Limits, OutgoingClip, Sender, WireFormat};
use ditto_core::script::{Limits as ScriptLimits, ScriptEnv, ScriptItem, Scripts, run_copy_scripts};
use ditto_core::store::{AddOptions, AddOutcome, ListQuery, Store};
use ditto_core::{ClipContent, ClipKind, Settings, formats, imaging};
use rusqlite::Connection;

const PASSWORD: &str = "correct horse battery";

/// Cells copied in a spreadsheet, as they are kept with two formats of the spreadsheet's own.
fn cells() -> ClipContent {
    ClipContent::from_text("1\t2").with(formats::HTML, b"<table><tr><td>1<td>2</table>".to_vec()).with("XML Spreadsheet", b"<Workbook/>".to_vec()).with("Biff12", vec![9, 8, 16, 0, 0, 0xff])
}

fn add(store: &mut Store, content: &ClipContent) -> i64 {
    store.add_clip(content, &AddOptions::default()).unwrap().id()
}

// ---- the history ------------------------------------------------------------------------------

#[test]
fn a_clip_keeps_its_custom_formats_byte_for_byte() {
    let mut store = Store::open_in_memory().unwrap();
    let id = add(&mut store, &cells());
    assert_eq!(store.content(id).unwrap(), cells());
    let summary = store.summary(id).unwrap();
    assert_eq!(summary.formats, ["Biff12", "XML Spreadsheet", "html", "text"]);
    assert_eq!((summary.kind, summary.description.as_str()), (ClipKind::Text, "1\t2"));
    // Every format counts: in the size of the clip and in that of the history.
    let bytes = 3 + 29 + 11 + 6;
    assert_eq!(summary.size_bytes, bytes);
    assert_eq!(store.stats().unwrap().data_bytes, bytes);

    // The same copy again is the same clip, and one that differs in a custom format is not.
    assert_eq!(store.add_clip(&cells(), &AddOptions::default()).unwrap(), AddOutcome::Duplicate(id));
    assert!(matches!(store.add_clip(&cells().with("Biff12", vec![1]), &AddOptions::default()).unwrap(), AddOutcome::Inserted(_)));
    assert!(matches!(store.add_clip(&ClipContent::from_text("1\t2"), &AddOptions::default()).unwrap(), AddOutcome::Inserted(_)));

    // Ditto's editor leaves the edited text alone.
    store.update_text(id, "3\t4", 500).unwrap();
    assert_eq!(store.content(id).unwrap(), ClipContent::from_text("3\t4"));
    assert_eq!(store.summary(id).unwrap().formats, ["text"]);
    // Deleting the clip leaves nothing of them behind.
    for clip in store.list(&ListQuery { limit: 10, ..Default::default() }).unwrap().items {
        store.delete_clips(&[clip.id]).unwrap();
    }
    let rows: i64 = store.connection().query_row("SELECT COUNT(*) FROM clip_data", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn a_custom_format_alone_makes_a_clip() {
    let mut store = Store::open_in_memory().unwrap();
    let id = add(&mut store, &ClipContent::new().with("com.adobe.pdf", b"%PDF-1.7".to_vec()));
    let summary = store.summary(id).unwrap();
    assert_eq!((summary.kind, summary.description.as_str(), summary.size_bytes), (ClipKind::Other, "com.adobe.pdf", 8));
    assert!(!summary.has_thumbnail);
    // As in Ditto, the text the copy also had on the clipboard can be what it is called by.
    let options = AddOptions { description: Some("Page 1".into()), ..AddOptions::default() };
    let described = store.add_clip(&ClipContent::new().with("com.adobe.pdf", b"%PDF-1.4".to_vec()), &options).unwrap().id();
    assert_eq!(store.summary(described).unwrap().description, "Page 1");
    // A format without any data is nothing to save.
    assert!(store.add_clip(&ClipContent::new().with("com.adobe.pdf", Vec::new()), &AddOptions::default()).is_err());
}

#[test]
fn the_history_stays_readable_by_version_0_3_0() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.db");
    {
        let mut store = Store::open(&path).unwrap();
        add(&mut store, &cells());
        add(&mut store, &ClipContent::new().with("com.adobe.pdf", b"%PDF".to_vec()));
    }
    // What 0.3.0 reads, by the statements it reads it with: the version it expects, and rows
    // like any other. Ditto's `Data.strClipBoardFormat` is `clip_data.format`.
    let db = Connection::open(&path).unwrap();
    let version: String = db.query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).unwrap();
    assert_eq!(version, "1");
    let stored: Vec<(String, Vec<u8>)> =
        db.prepare("SELECT format, data FROM clip_data WHERE clip_id = 1 ORDER BY format").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(stored[0], ("Biff12".to_string(), vec![9, 8, 16, 0, 0, 0xff]));
    assert_eq!(stored[1], ("XML Spreadsheet".to_string(), b"<Workbook/>".to_vec()));
    let (formats, kind, size): (String, String, i64) = db.query_row("SELECT formats, kind, size_bytes FROM clips WHERE id = 2", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!((formats.as_str(), kind.as_str(), size), ("com.adobe.pdf", "other", 4));
    // The list of a clip's formats is split at the commas, so no name has one.
    let formats: String = db.query_row("SELECT formats FROM clips WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(formats.split(',').collect::<Vec<_>>(), ["Biff12", "XML Spreadsheet", "html", "text"]);
}

// ---- a Ditto database ---------------------------------------------------------------------------

/// One format of a clip as Ditto has it: its name and the bytes of the clipboard.
type Data<'a> = (&'a str, Vec<u8>);

/// A database like Ditto's, with the clips' numbers, texts and formats.
fn ditto_db(path: &Path, clips: &[(i64, &str, &[Data<'_>])]) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE Main(lID INTEGER PRIMARY KEY AUTOINCREMENT, lDate INTEGER, mText TEXT, lShortCut INTEGER, lDontAutoDelete INTEGER, CRC INTEGER,
             bIsGroup INTEGER, lParentID INTEGER, QuickPasteText TEXT, clipOrder REAL, clipGroupOrder REAL, globalShortCut INTEGER, lastPasteDate INTEGER,
             stickyClipOrder REAL, stickyClipGroupOrder REAL, MoveToGroupShortCut INTEGER, GlobalMoveToGroupShortCut INTEGER);
         CREATE TABLE Data(lID INTEGER PRIMARY KEY AUTOINCREMENT, lParentID INTEGER, strClipBoardFormat TEXT, ooData BLOB);
         CREATE TABLE Types(lID INTEGER PRIMARY KEY AUTOINCREMENT, TypeText TEXT);",
    )
    .unwrap();
    for (id, text, formats) in clips {
        db.execute("INSERT INTO Main VALUES (?1, 1700000000, ?2, 0, 0, 0, 0, -1, '', ?1, 0, 0, 1700000000, -2147483647, -2147483647, 0, 0)", rusqlite::params![id, text]).unwrap();
        for (name, data) in *formats {
            db.execute("INSERT INTO Data (lParentID, strClipBoardFormat, ooData) VALUES (?1, ?2, ?3)", rusqlite::params![id, name, data]).unwrap();
        }
    }
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

#[test]
fn formats_added_in_ditto_come_over_with_its_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Ditto.db");
    let one = ("CF_UNICODETEXT", utf16("1\t2"));
    let cells = [one.clone(), ("Biff12", vec![1, 2, 3]), ("XML Spreadsheet", b"<Workbook/>\0".to_vec()), ("CF_LOCALE", vec![9, 8, 0, 0]), ("DataObject", vec![7; 8])];
    let alone = [("Biff12", vec![4, 5, 6])];
    let handles = [("DataObject", vec![1; 8]), ("Ole Private Data", vec![2; 40]), ("CF_ENHMETAFILE", vec![3; 4]), ("Clipboard Viewer Ignore", b"Ignore\0".to_vec())];
    let empty = [("Biff12", Vec::new())];
    ditto_db(&path, &[(1, "1\t2", &cells), (2, "Biff12", &alone), (3, "nothing of use", &handles), (4, "no data", &empty)]);
    let mut store = Store::open_in_memory().unwrap();
    let report = import_ditto_db(&path, &mut store, &ImportOptions::default()).unwrap();
    assert_eq!((report.clips_imported, report.unsupported_skipped, report.errors.len()), (2, 2, 0), "{report:?}");

    let clips = store.list(&ListQuery { limit: 10, ..Default::default() }).unwrap().items;
    assert_eq!(clips.iter().map(|clip| (clip.description.as_str(), clip.kind)).collect::<Vec<_>>(), [("Biff12", ClipKind::Other), ("1\t2", ClipKind::Text)]);
    let content = store.content(clips[1].id).unwrap();
    assert_eq!(content.format_names(), ["Biff12", "CF_LOCALE", "XML Spreadsheet", "text"]);
    assert_eq!(content.get("XML Spreadsheet"), Some(b"<Workbook/>\0".as_slice()), "the bytes are those of the clipboard");
    assert_eq!(store.content(clips[0].id).unwrap(), ClipContent::new().with("Biff12", vec![4, 5, 6]));
    // Again: nothing new.
    let again = import_ditto_db(&path, &mut store, &ImportOptions::default()).unwrap();
    assert_eq!((again.clips_imported, again.duplicates_skipped), (0, 2));
}

#[test]
fn a_hostile_database_cannot_bring_in_what_is_never_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Ditto.db");
    let long = "x".repeat(100_000);
    let names = ["", " ", "text", "HTML", "png", "a,b", "a\nb", "a\0b", "a\u{202e}b", "org.nspasteboard.ConcealedType", "X-KDE-PASSWORDMANAGERHINT", "org.dittors.self", "Ditto Remote CF_HDROP", "Ditto File Data", long.as_str()];
    let mut formats: Vec<Data<'_>> = vec![("CF_UNICODETEXT", utf16("kept"))];
    formats.extend(names.iter().map(|name| (*name, vec![1])));
    let many: Vec<String> = (0..500).map(|n| format!("format {n:03}")).collect();
    let mut crowd: Vec<Data<'_>> = vec![("CF_UNICODETEXT", utf16("many"))];
    crowd.extend(many.iter().map(|name| (name.as_str(), vec![1])));
    let large = [("CF_UNICODETEXT", utf16("large")), ("Biff12", vec![0; MAX_FORMAT_BYTES + 1])];
    ditto_db(&path, &[(1, "kept", &formats), (2, "many", &crowd), (3, "large", &large)]);
    let mut store = Store::open_in_memory().unwrap();
    let report = import_ditto_db(&path, &mut store, &ImportOptions::default()).unwrap();
    assert_eq!((report.clips_imported, report.errors.len()), (3, 0), "{report:?}");
    let contents: Vec<ClipContent> = [1, 2, 3].map(|id| store.content(id).unwrap()).into();
    assert_eq!(contents[0], ClipContent::from_text("kept"));
    assert_eq!(custom_formats::of(&contents[1]).count(), MAX_FORMATS);
    assert_eq!(contents[2], ClipContent::from_text("large"));
}

// ---- over the network -----------------------------------------------------------------------------

/// What one clip becomes on its way from one computer to another.
fn travel(wire: &[WireFormat]) -> wire_formats::Incoming {
    let mut pipe = Cursor::new(Vec::new());
    let identity = Identity { computer_name: "OFFICE-PC".into(), ip: "127.0.0.1".into(), respond_port: 0 };
    let mut sender = Sender::new(&mut pipe, PASSWORD, identity).unwrap().key_rounds(2);
    sender.send_clip(&OutgoingClip { description: "x", manual_send: true, formats: wire }).unwrap();
    sender.finish().unwrap();
    pipe.set_position(0);
    let received = session::receive(&mut pipe, &[PASSWORD.to_string()], &AtomicUsize::new(0), &Limits::default(), &Budget::new(usize::MAX)).unwrap();
    assert_eq!(received.clips.len(), 1);
    wire_formats::from_wire(received.clips.into_iter().next().unwrap().formats)
}

#[test]
fn custom_formats_travel_under_their_names_with_their_bytes() {
    let out = wire_formats::to_wire(&cells());
    let names: Vec<&str> = out.formats.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["CF_UNICODETEXT", "HTML Format", "Biff12", "XML Spreadsheet"], "after the formats every Ditto knows");
    assert_eq!(out.formats[2].1, [9, 8, 16, 0, 0, 0xff]);
    let back = travel(&out.formats);
    assert_eq!(back.content, cells());
    assert!(back.problems.is_empty() && back.files.is_empty());

    // Alone, from any system to any other: Ditto keeps what it is sent, whatever its own list says.
    for name in ["Biff12", "com.adobe.pdf", "image/svg+xml", "CF_DIF", "日本語"] {
        let alone = ClipContent::new().with(name, vec![1, 2, 3]);
        let back = travel(&wire_formats::to_wire(&alone).formats);
        assert_eq!(back.content, alone, "{name}");
        // Ditto calls a clip without text by its first format; so is it called here.
        let description = wire_formats::received_description(name, &[name.to_string()], &back.content, Some(("OFFICE-PC", "192.168.1.23")), 500);
        assert_eq!(description, format!("{name}\n(OFFICE-PC)(192.168.1.23)"));
    }
    // The longest name there can be fits into the record whole.
    let longest = "é".repeat(MAX_NAME_BYTES / 2);
    let alone = ClipContent::new().with(&longest, vec![1]);
    assert!(custom_formats::is_custom(&longest));
    assert_eq!(travel(&wire_formats::to_wire(&alone).formats).content, alone);
}

#[test]
fn a_clip_with_every_format_it_can_have_is_not_turned_away() {
    let picture = imaging::encode_png(&image::DynamicImage::new_rgb8(4, 3)).unwrap();
    let mut full = cells().with(formats::RTF, b"{\\rtf1 1 2}".to_vec()).with(formats::PNG, picture);
    for n in 0..60 {
        custom_formats::keep(&mut full, &format!("format {n:02}"), &[n]);
    }
    assert_eq!(custom_formats::of(&full).count(), MAX_FORMATS);
    let out = wire_formats::to_wire(&full);
    assert_eq!(out.formats.len(), 5 + MAX_FORMATS, "text, HTML, RTF, the picture twice and the custom ones");
    // Ditto adds a marker of its own beside a list of files, so there must be room for two more.
    assert!(out.formats.len() + 2 <= Limits::default().max_formats_per_clip);
    assert_eq!(travel(&out.formats).content, full);
}

#[test]
fn what_another_computer_sends_is_kept_within_limits() {
    let text: WireFormat = ("CF_UNICODETEXT".into(), utf16("kept"));
    for name in ["", "text", "png", "a,b", "a\tb", "a\u{2066}b", "Clipboard Viewer Ignore", "org.nspasteboard.ConcealedType", "x-kde-passwordManagerHint", "CanIncludeInClipboardHistory", "org.dittors.self", "Ditto Ping Format", "DataObject", "Ole Private Data", "CF_BITMAP"] {
        let got = wire_formats::from_wire(vec![text.clone(), (name.into(), vec![1, 2, 3])]);
        assert_eq!(got.content, ClipContent::from_text("kept"), "{name:?}");
        // Alone it makes no clip at all.
        assert!(wire_formats::from_wire(vec![(name.into(), vec![1, 2, 3])]).content.is_empty(), "{name:?}");
    }
    // As many as a connection lets through, and one that is larger than any is kept.
    let mut crowd = vec![text.clone()];
    crowd.extend((0..31).map(|n| (format!("format {n:02}"), vec![1])));
    assert_eq!(custom_formats::of(&travel(&crowd).content).count(), MAX_FORMATS);
    let got = wire_formats::from_wire(vec![text, ("Biff12".into(), vec![0; MAX_FORMAT_BYTES + 1])]);
    assert_eq!(got.content, ClipContent::from_text("kept"));
    // The last of two formats of one name counts, as it would on a clipboard.
    let twice = wire_formats::from_wire(vec![("Biff12".into(), vec![1]), ("Biff12".into(), vec![2])]);
    assert_eq!(twice.content, ClipContent::new().with("Biff12", vec![2]));
}

// ---- the settings and a whole flow ------------------------------------------------------------------

#[test]
fn the_list_is_kept_in_the_settings_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // A settings file from before there were any.
    std::fs::write(&path, r#"{"max_entries": 7, "capture": {"html": false}}"#).unwrap();
    let mut settings = Settings::load(&path);
    assert!(settings.custom_formats.is_empty() && !settings.capture.html);
    settings.custom_formats = CustomFormats { names: vec!["com.adobe.pdf".into(), "Biff12".into()] };
    settings.normalize();
    settings.save(&path).unwrap();
    assert_eq!(Settings::load(&path).custom_formats.names, ["Biff12", "com.adobe.pdf"]);
    // Edited by hand: what can never be added is not taken from the file either.
    std::fs::write(&path, r#"{"custom_formats": {"names": ["Biff12", "org.nspasteboard.ConcealedType", " Biff12 ", "text", "a,b", "DataObject", "Clipboard Viewer Ignore"]}}"#).unwrap();
    assert_eq!(Settings::load(&path).custom_formats.names, ["Biff12"]);
    // Of the wrong kind altogether: the file is put aside, as with any other setting.
    std::fs::write(&path, r#"{"custom_formats": {"names": "Biff12"}}"#).unwrap();
    assert_eq!(Settings::load(&path), Settings::default());
}

#[test]
fn a_copy_goes_through_the_scripts_into_the_history_and_out_again() {
    let mut settings = Settings::default();
    let script = "if (clip.FormatExists(\"XML Spreadsheet\") == 1) { clip.RemoveFormat(\"XML Spreadsheet\") }\nreturn clip.GetClipSize(\"Biff12\") > 100";
    settings.scripts = Scripts { on_copy: vec![ScriptItem { active: true, script: script.into(), ..ScriptItem::default() }], on_paste: vec![] };
    let mut store = Store::open_in_memory().unwrap();
    let mut save = |content: ClipContent| {
        let run = run_copy_scripts(&settings.scripts, content, &ScriptEnv::for_copy(Some("excel.exe"), None, vec![]), 500, &ScriptLimits::default());
        run.copy.map(|copy| copy.save(&mut store, &AddOptions::default()).unwrap().id())
    };
    let saved = save(cells()).expect("a small one is saved");
    assert_eq!(save(cells().with("Biff12", vec![0; 101])), None, "the script looked at its size");
    let content = store.content(saved).unwrap();
    assert_eq!(content.format_names(), ["Biff12", "html", "text"]);
    // What "Paste Plain Text Only" leaves has none of them, as in Ditto.
    assert_eq!(content.text_only(), Some(ClipContent::from_text("1\t2")));
}
