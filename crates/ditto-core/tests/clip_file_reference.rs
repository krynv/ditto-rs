//! Exported clips against files made by Ditto's own code.
//!
//! The files in `tests/fixtures/dto` were written by a small harness that compiles Ditto's
//! `Clip_ImportExport.cpp`, `CppSQLite3.cpp`, its SQLite and the two export functions of
//! `ClipIds.cpp`, unchanged (the harness is in `tools/dto-reference`). Only Windows, MFC and the
//! rest of Ditto were stood in for.
//!
//! * `<name>.dto`: what Ditto's export writes.
//! * `<name>.import.txt`: what Ditto's import adds to the history when it reads that: each clip's
//!   description, and the name, size and CRC-32 of each of its formats.
//! * `<name>.clipboard.txt`: what Ditto puts on the clipboard for such a file.
//!
//! The other direction needs a Ditto source folder: `tools/dto-reference/check.sh` lets Ditto's
//! code read the files written by the test at the end.
#![cfg(feature = "store")]

use std::path::{Path, PathBuf};

use ditto_core::clip_file::{self, ExportedClip, ImportReport, Reader};
use ditto_core::model::{ClipContent, ClipKind, formats};
use ditto_core::net::formats::to_wire;
use ditto_core::transform;

const NAMES: [&str; 3] = ["one", "several", "large"];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dto").join(name)
}

fn text_of(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).unwrap()
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")
}

/// A format in the words of the harness.
fn told((name, data): &(String, Vec<u8>)) -> String {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    format!("format\t{name}\t{}\t{:08x}\n", data.len(), crc.sum())
}

/// A clip in the words of the harness.
fn clip_told(description: &str, formats: &[(String, Vec<u8>)]) -> String {
    format!("clip\t{}\n{}", escaped(description), formats.iter().map(told).collect::<String>())
}

#[test]
fn a_file_of_ditto_is_read_as_ditto_reads_it() {
    for name in NAMES {
        let clips: Vec<ExportedClip> = Reader::open(&fixture(&format!("{name}.dto"))).unwrap().collect();
        assert!(clips.iter().all(|clip| clip.problems.is_empty()), "{name}");
        let read: String = clips.iter().map(|clip| clip_told(&clip.description, &clip.formats)).collect();
        assert_eq!(read, text_of(&format!("{name}.import.txt")), "{name}");
    }
}

#[test]
fn a_file_of_ditto_is_imported() {
    let mut clips = Vec::new();
    let report = clip_file::import(Reader::open(&fixture("several.dto")).unwrap(), 500, |content, description| {
        clips.push((content.clone(), description.to_string()));
        Ok(())
    });
    assert_eq!((report.imported, report.failed), (7, 0), "{report:?}");
    // The last one to come ends up on top.
    clips.reverse();
    let told: Vec<(ClipKind, &str)> = clips.iter().map(|(content, description)| (content.kind(), description.as_str())).collect();
    assert_eq!(
        told,
        [
            (ClipKind::Text, "the top of the list"),
            (ClipKind::Image, "Image 19 × 7"),
            (ClipKind::Files, "C:\\a.txt\nC:\\dir\\b c.txt"),
            // It has nothing but a format of some program's own.
            (ClipKind::Other, "only for one program"),
            (ClipKind::Text, "ANSI and nothing else"),
            (ClipKind::Text, "no description"),
            (ClipKind::Text, "the bottom"),
        ]
    );
    assert_eq!(clips[3].0.format_names(), ["Some App Private Format"]);
    assert_eq!(clips[4].0.text(), Some("ANSI and nothing else: café"));
    assert_eq!(clips[6].0.text(), Some("the bottom\r\nof the list"));
    // The bitmap is the picture that was drawn: the blue of every pixel is its column.
    let picture = ditto_core::imaging::decode(clips[1].0.png().unwrap()).unwrap().to_rgb8();
    assert!(picture.enumerate_pixels().all(|(x, y, pixel)| pixel.0 == [200, (y * 8) as u8, (x * 8) as u8]));

    let mut one = None;
    let report = clip_file::import(Reader::open(&fixture("one.dto")).unwrap(), 500, |content, description| {
        one = Some((content.clone(), description.to_string()));
        Ok(())
    });
    assert_eq!(report, ImportReport { imported: 1, failed: 0, problems: vec![] });
    let (content, description) = one.unwrap();
    assert_eq!(description, "It's bold - é ✓ 😀\r\nand on two lines \\ with a backslash");
    assert_eq!(content.text(), Some("It's bold - é ✓ 😀"));
    assert_eq!(content.html(), Some("It's <b>bold</b> - é ✓ 😀"));
    assert_eq!(content.rtf(), Some("{\\rtf1\\ansi It's {\\b bold} - \\'e9}"));
}

#[test]
fn a_file_of_ditto_goes_to_the_clipboard_as_in_ditto() {
    // A single clip with all of its formats.
    for name in ["one", "large"] {
        let clip = Reader::open(&fixture(&format!("{name}.dto"))).unwrap().next().unwrap();
        let clipboard = text_of(&format!("{name}.clipboard.txt"));
        let told: String = clip.formats.iter().map(told).collect();
        assert!(clipboard.starts_with(&format!("clipboard\n{told}text\t")), "{clipboard}");
        let content = clip_file::clipboard_content(Reader::open(&fixture(&format!("{name}.dto"))).unwrap()).unwrap();
        assert_eq!(format!("text\t{}\n", escaped(content.text().unwrap())), clipboard[clipboard.find("text\t").unwrap()..]);
        assert!(content.rtf().is_some());
    }
    // Of several the text. Ditto puts together CF_TEXT and CF_UNICODETEXT each on its own, so a
    // clip that has only the former is missing from the text nearly every program takes. Here
    // there is one text, with all of them.
    let content = clip_file::clipboard_content(Reader::open(&fixture("several.dto")).unwrap()).unwrap();
    assert_eq!(content.format_names(), ["text"]);
    let nl = transform::LINE_ENDING;
    let text = content.text().unwrap().replace(&format!("ANSI and nothing else: café{nl}"), "");
    let dittos = format!("the bottom\r\nof the list{nl}no description{nl}the top of the list");
    assert_eq!(text, dittos);
    assert!(text_of("several.clipboard.txt").ends_with(&format!("text\t{}\n", escaped(&dittos.replace(nl, "\r\n").replace("\r\r\n", "\r\n")))));
}

/// Clips of every kind, as they are in the history.
fn clips() -> Vec<(String, ClipContent)> {
    let image = image::RgbaImage::from_fn(31, 17, |x, y| image::Rgba([x as u8 * 8, y as u8 * 8, 90, 255]));
    let png = ditto_core::imaging::encode_png(&image::DynamicImage::ImageRgba8(image)).unwrap();
    let long: String = (0..200_000u32).map(|i| char::from(b'!' + (i.wrapping_mul(2_654_435_761) >> 25) as u8 % 90)).collect();
    vec![
        ("It's \"plain\" - é ✓ 😀\r\nwith a \\ backslash".into(), ClipContent::from_text("It's \"plain\" - é ✓ 😀\r\nwith a \\ backslash\tand a tab")),
        (
            "Bold".into(),
            ClipContent::from_text("Bold é").with(formats::HTML, "<b>Bold</b> é".into()).with(formats::RTF, b"{\\rtf1\\ansi{\\b Bold} \\'e9}".to_vec()),
        ),
        ("Image 31 × 17".into(), ClipContent::from_png(png)),
        ("/Users/alex/Übersicht ✓.pdf\nC:\\a.txt".into(), ClipContent::from_files(&["/Users/alex/Übersicht ✓.pdf".into(), "C:\\a.txt".into()])),
        ("a long one".into(), ClipContent::from_text(long)),
        ("cells".into(), ClipContent::from_text("1\t2").with("XML Spreadsheet", b"<Workbook/>".to_vec())),
        ("application/x-tea".into(), ClipContent::new().with("application/x-tea", vec![0, 1, 2, 255])),
        (String::new(), ClipContent::from_text("no description")),
    ]
}

/// What Ditto should make of them: the formats it has on the clipboard for them, the last one
/// first. Worked out without the code that reads or writes the files.
fn as_ditto_sees(content: &ClipContent) -> Vec<(String, Vec<u8>)> {
    let mut formats = to_wire(content).formats;
    if !content.files().is_empty() {
        let mut hdrop = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];
        for file in content.files() {
            hdrop.extend(file.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        hdrop.extend([0, 0]);
        formats.retain(|(name, _)| name != "CF_HDROP");
        formats.push(("CF_HDROP".into(), hdrop));
    }
    formats.reverse();
    formats
}

fn write(file: &Path) -> String {
    let clips = clips();
    let ids: Vec<i64> = (0..clips.len() as i64).collect();
    let report = clip_file::export(file, &ids, |id| Ok(clips[id as usize].clone())).unwrap();
    assert_eq!((report.exported, report.skipped), (clips.len(), 0));
    clips.iter().rev().map(|(description, content)| clip_told(description, &as_ditto_sees(content))).collect()
}

#[test]
fn a_file_written_here_holds_what_ditto_would_have_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("clips.dto");
    let expected = write(&file);
    let read: String = Reader::open(&file).unwrap().map(|clip| clip_told(&clip.description, &clip.formats)).collect();
    assert_eq!(read, expected);
}

/// For `tools/dto-reference/check.sh`: a file for Ditto's code to read, and what it should find.
#[test]
#[ignore = "writes files for Ditto's own code to read: see tools/dto-reference/check.sh"]
fn write_a_file_for_dittos_code_to_read() {
    let out = PathBuf::from(std::env::var_os("DITTO_RS_DTO_REFERENCE_OUT").expect("DITTO_RS_DTO_REFERENCE_OUT names the folder"));
    std::fs::create_dir_all(&out).unwrap();
    let expected = write(&out.join("from-ditto-rs.dto"));
    std::fs::write(out.join("from-ditto-rs.expected.txt"), expected).unwrap();
}
