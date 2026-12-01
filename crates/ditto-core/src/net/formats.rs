//! A clip's formats as they travel: under Ditto's names, with the bytes Windows has on the
//! clipboard for them, which is what Ditto stores and sends.
//!
//! | Here   | On the wire                                                                    |
//! |--------|--------------------------------------------------------------------------------|
//! | `text` | `CF_UNICODETEXT`: UTF-16, little-endian, with a terminating NUL                |
//! | `html` | `HTML Format`: the fragment inside a CF_HTML document, UTF-8, with a NUL       |
//! | `rtf`  | `Rich Text Format`: the RTF bytes with a NUL                                   |
//! | `png`  | `PNG` (the file as it is) and `CF_DIB` (a 24-bit bitmap, for Windows programs  |
//! |        | that do not read PNG from the clipboard)                                       |
//! | `files`| `CF_HDROP`: the list of their paths. The files follow when the clip is pasted  |
//! |        | (see [`super::files`])                                                         |
//! | custom | the same name and the same bytes ([`crate::custom_formats`])                   |
//!
//! Receiving goes through the same conversion as importing a Ditto database
//! ([`ditto_import::convert_formats`]), so `CF_TEXT`, `CF_DIBV5` and the rest are understood
//! too. As in Ditto, a format nothing else is known of is kept under its name, whether or not
//! this computer saves it from its own copies.
//!
//! A list of files that arrives names files of the sender. It never becomes a `files` format
//! here, which would name files of this computer (see [`super::remote`]).

use crate::ditto_import::{self, ImportReport};
use crate::model::{ClipContent, ClipKind, formats, png_dimensions};
use crate::{Error, Result, imaging, text};

use super::remote::{self, MAX_FILES, MAX_HDROP_BYTES};
use super::session::WireFormat;

pub const CF_UNICODETEXT: &str = "CF_UNICODETEXT";
pub const HTML_FORMAT: &str = "HTML Format";
pub const RICH_TEXT_FORMAT: &str = "Rich Text Format";
pub const PNG: &str = "PNG";
pub const CF_DIB: &str = "CF_DIB";
pub const CF_DIBV5: &str = "CF_DIBV5";
pub use super::remote::{CF_HDROP, REMOTE_CF_HDROP};

/// The largest picture taken from the network or turned into a bitmap for it. A picture's
/// size in memory is known only once its header is read, and a few hundred bytes can claim
/// any size.
pub const MAX_IMAGE_PIXELS: u64 = 64_000_000;

/// A clip made ready to send.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outgoing {
    pub formats: Vec<WireFormat>,
    /// The clip has copied files that were left out: there are too many of them, or they are not
    /// on this computer.
    pub files_left_out: bool,
}

/// The formats Ditto would hold for this clip.
pub fn to_wire(content: &ClipContent) -> Outgoing {
    let mut out = Outgoing::default();
    if let Some(text) = content.text().filter(|t| !t.is_empty()) {
        out.formats.push((CF_UNICODETEXT.into(), utf16le(text)));
    }
    if let Some(html) = content.html().filter(|h| !h.is_empty()) {
        out.formats.push((HTML_FORMAT.into(), cf_html(html)));
    }
    if let Some(rtf) = content.get(formats::RTF).filter(|r| !r.is_empty()) {
        let mut bytes = rtf.to_vec();
        bytes.push(0);
        out.formats.push((RICH_TEXT_FORMAT.into(), bytes));
    }
    if let Some(png) = content.png().filter(|p| !p.is_empty()) {
        out.formats.push((PNG.into(), png.to_vec()));
        match png_to_dib(png) {
            Ok(dib) => out.formats.push((CF_DIB.into(), dib)),
            Err(e) => log::warn!("sending the image as PNG only: {e}"),
        }
    }
    out.formats.extend(crate::custom_formats::outgoing(content));
    let files = content.files();
    if !files.is_empty() && files.len() <= MAX_FILES {
        out.formats.push((CF_HDROP.into(), remote::to_hdrop(&files)));
        out.formats.retain(|(name, data)| name != CF_HDROP || data.len() <= MAX_HDROP_BYTES);
    }
    out.files_left_out = !content.listed_files().is_empty() && !out.formats.iter().any(|(name, _)| name == CF_HDROP);
    out
}

/// A clip as it came in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Incoming {
    pub content: ClipContent,
    /// The copied files the sender's clip stands for: paths on the sender's computer.
    pub files: Vec<String>,
    /// Formats that could not be used, for the log.
    pub problems: Vec<String>,
}

/// Turn what a Ditto (or a Ditto-RS) sent into a clip. The content is empty when nothing
/// usable was sent.
pub fn from_wire(mut wire: Vec<WireFormat>) -> Incoming {
    let mut incoming = Incoming::default();
    wire.retain(|(name, data)| match name.as_str() {
        CF_HDROP => {
            match remote::from_hdrop(data) {
                Some(files) => incoming.files = files,
                None => incoming.problems.push("the list of copied files is not one, or is too long".into()),
            }
            false
        }
        // Where the files are is found out here, never taken from the sender.
        REMOTE_CF_HDROP | remote::FORMAT => false,
        PNG => match png_dimensions(data) {
            Some((w, h)) if pixels_ok(w, h) => true,
            Some((w, h)) => {
                incoming.problems.push(format!("a PNG image of {w} × {h} pixels is too large"));
                false
            }
            None => {
                incoming.problems.push("the PNG format does not hold a PNG image".into());
                false
            }
        },
        CF_DIB | CF_DIBV5 => match dib_dimensions(data) {
            Some((w, h)) if !pixels_ok(w, h) => {
                incoming.problems.push(format!("a bitmap of {w} × {h} pixels is too large"));
                false
            }
            Some((w, h)) if !dib_has_its_pixels(data) => {
                incoming.problems.push(format!("a bitmap of {w} × {h} pixels arrived without all of its pixels"));
                false
            }
            Some(_) => true,
            None => {
                incoming.problems.push("the bitmap format does not hold a bitmap".into());
                false
            }
        },
        _ => true,
    });
    let mut report = ImportReport::default();
    incoming.content = ditto_import::convert_formats(&wire, &mut report);
    incoming.problems.extend(report.errors);
    incoming
}

/// The description of a received clip (`CServer::OnStart`): the one the sender gave it,
/// followed, if wanted, by "(COMPUTER)(address)" on a second line.
///
/// Ditto names a clip without text after its first format ("CF_DIB"); such a description,
/// and that of a picture, is replaced by the one this app would have made itself. So is the
/// one Ditto makes for copied files, because the list shows those in a way of its own.
pub fn received_description(
    sender_description: &str,
    wire_names: &[String],
    content: &ClipContent,
    sender: Option<(&str, &str)>,
    max_chars: usize,
) -> String {
    let from_type = wire_names.iter().any(|name| name == sender_description.trim());
    let made_for_files = || remote::is_ditto_description(sender_description) || content.listed_files().join("\n").starts_with(sender_description.trim_end());
    let own = sender_description.trim().is_empty() || from_type || match content.kind() {
        ClipKind::Image => true,
        ClipKind::Files => made_for_files(),
        _ => false,
    };
    let base = if own {
        content.description(max_chars)
    } else {
        text::truncate_chars(sender_description, max_chars.max(1)).to_string()
    };
    match sender {
        Some((computer_name, ip)) => format!("{base}\n({})({ip})", remote::shown(computer_name)),
        None => base,
    }
}

fn pixels_ok(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_IMAGE_PIXELS
}

fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect()
}

/// Wrap an HTML fragment as the Windows clipboard format "HTML Format" (CF_HTML).
pub fn cf_html(fragment: &str) -> Vec<u8> {
    const HEADER_LEN: usize = 105;
    let header = |start_html: usize, end_html: usize, start_fragment: usize, end_fragment: usize| {
        format!("Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n")
    };
    // A whole document is sent as it is; a fragment gets the smallest document around it.
    let is_document = fragment.as_bytes().windows(5).take(2048).any(|w| w.eq_ignore_ascii_case(b"<html"));
    let (before, after) = if is_document { ("", "") } else { ("<html><body>\r\n<!--StartFragment-->", "<!--EndFragment-->\r\n</body>\r\n</html>") };
    let start_fragment = HEADER_LEN + before.len();
    let end_fragment = start_fragment + fragment.len();
    let head = header(HEADER_LEN, end_fragment + after.len(), start_fragment, end_fragment);
    debug_assert_eq!(head.len(), HEADER_LEN);
    let mut out = Vec::with_capacity(end_fragment + after.len() + 1);
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(before.as_bytes());
    out.extend_from_slice(fragment.as_bytes());
    out.extend_from_slice(after.as_bytes());
    out.push(0);
    out
}

/// Width and height from the header of a `CF_DIB`/`CF_DIBV5` payload.
fn dib_dimensions(dib: &[u8]) -> Option<(u32, u32)> {
    let header_size = u32::from_le_bytes(dib.get(0..4)?.try_into().ok()?);
    if header_size == 12 {
        let width = u16::from_le_bytes(dib.get(4..6)?.try_into().ok()?);
        let height = u16::from_le_bytes(dib.get(6..8)?.try_into().ok()?);
        return Some((u32::from(width), u32::from(height)));
    }
    if !(40..=124).contains(&header_size) {
        return None;
    }
    let width = i32::from_le_bytes(dib.get(4..8)?.try_into().ok()?);
    // Negative for a bitmap stored top row first.
    let height = i32::from_le_bytes(dib.get(8..12)?.try_into().ok()?);
    if width <= 0 || height == 0 {
        return None;
    }
    Some((width as u32, height.unsigned_abs()))
}

/// Whether a bitmap that stores every pixel is as long as its header says. A header alone
/// can claim any size, and a decoder reserves the memory for it before it finds out that the
/// pixels are not there. Run-length encoded bitmaps cannot be judged this way and pass.
fn dib_has_its_pixels(dib: &[u8]) -> bool {
    let u16_at = |offset: usize| dib.get(offset..offset + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |offset: usize| dib.get(offset..offset + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (Some(header_size), Some((width, height))) = (u32_at(0), dib_dimensions(dib)) else { return false };
    let (bits, compression) = if header_size == 12 { (u16_at(10), Some(0)) } else { (u16_at(14), u32_at(16)) };
    let (Some(bits), Some(compression)) = (bits, compression) else { return false };
    // BI_RGB, BI_BITFIELDS and BI_ALPHABITFIELDS; rows are padded to four bytes.
    if !matches!(compression, 0 | 3 | 6) {
        return true;
    }
    let row = (u64::from(width) * u64::from(bits)).div_ceil(32) * 4;
    dib.len() as u64 >= u64::from(header_size).saturating_add(row.saturating_mul(u64::from(height)))
}

/// Convert a PNG to a Windows `CF_DIB`: a `BITMAPINFOHEADER` followed by 24-bit pixels,
/// bottom row first. Transparent areas become white, because a bitmap of this kind has no
/// transparency that programs agree on; the `PNG` format sent beside it keeps it.
pub fn png_to_dib(png: &[u8]) -> Result<Vec<u8>> {
    let (width, height) = png_dimensions(png).ok_or_else(|| Error::Invalid("not a PNG image".into()))?;
    if !pixels_ok(width, height) {
        return Err(Error::Invalid(format!("an image of {width} × {height} pixels is too large to send as a bitmap")));
    }
    let image = imaging::decode(png)?.to_rgba8();
    let (width, height) = image.dimensions();
    let row_len = (width as usize * 3).div_ceil(4) * 4;
    let pixel_bytes = row_len * height as usize;
    let mut dib = Vec::with_capacity(40 + pixel_bytes);
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(width as i32).to_le_bytes());
    dib.extend_from_slice(&(height as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    dib.extend_from_slice(&(pixel_bytes as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&[0u8; 16]); // resolution and palette: not used
    let row_bytes = width as usize * 4;
    for row in image.as_raw().chunks_exact(row_bytes.max(1)).rev() {
        for pixel in row.chunks_exact(4) {
            let alpha = u32::from(pixel[3]);
            let over_white = |channel: u8| ((u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            dib.extend_from_slice(&[over_white(pixel[2]), over_white(pixel[1]), over_white(pixel[0])]);
        }
        dib.resize(dib.len() + row_len - width as usize * 3, 0);
    }
    Ok(dib)
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, Rgba, RgbaImage};

    use super::*;

    fn png_of(image: RgbaImage) -> Vec<u8> {
        imaging::encode_png(&DynamicImage::ImageRgba8(image)).unwrap()
    }

    fn get<'a>(formats: &'a [WireFormat], name: &str) -> Option<&'a [u8]> {
        formats.iter().find(|(n, _)| n == name).map(|(_, data)| data.as_slice())
    }

    #[test]
    fn text_travels_as_utf_16_with_a_nul() {
        let out = to_wire(&ClipContent::from_text("Hé ✓ 😀"));
        assert_eq!(out.formats.len(), 1);
        let expected: Vec<u8> = "Hé ✓ 😀".encode_utf16().flat_map(u16::to_le_bytes).chain([0, 0]).collect();
        assert_eq!(get(&out.formats, CF_UNICODETEXT), Some(expected.as_slice()));
        assert_eq!(&expected[..4], &[b'H', 0, 0xe9, 0]);
        assert_eq!(from_wire(out.formats).content, ClipContent::from_text("Hé ✓ 😀"));
    }

    #[test]
    fn html_travels_as_cf_html() {
        let wrapped = cf_html("<b>Bold</b> é");
        let as_text = std::str::from_utf8(&wrapped[..wrapped.len() - 1]).unwrap();
        assert_eq!(wrapped.last(), Some(&0));
        assert!(as_text.starts_with("Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:0000000189\r\nStartFragment:0000000139\r\nEndFragment:0000000153\r\n<html><body>\r\n<!--StartFragment-->"));
        // The offsets count bytes and point where they say.
        assert_eq!(&as_text[139..153], "<b>Bold</b> é");
        assert_eq!(&as_text[105..189], "<html><body>\r\n<!--StartFragment--><b>Bold</b> é<!--EndFragment-->\r\n</body>\r\n</html>");
        assert_eq!(as_text.len(), 189);
        // The same bytes as the reference payload made for the Ditto-built fixtures.
        assert_eq!(text::strip_cf_html_header(as_text), "<b>Bold</b> é");
    }

    #[test]
    fn a_whole_html_document_is_not_wrapped_again() {
        let document = "<!DOCTYPE html><HTML><body><p>x</p></body></HTML>";
        let wrapped = cf_html(document);
        let as_text = std::str::from_utf8(&wrapped[..wrapped.len() - 1]).unwrap();
        assert_eq!(&as_text[105..], document);
        assert!(as_text.contains("StartHTML:0000000105\r\nEndHTML:0000000154\r\nStartFragment:0000000105\r\nEndFragment:0000000154"));
        assert_eq!(text::strip_cf_html_header(as_text), document);
    }

    #[test]
    fn rich_clips_keep_every_format_across_the_wire() {
        let clip = ClipContent::from_text("Bold é")
            .with(formats::HTML, "<b>Bold</b> é".as_bytes().to_vec())
            .with(formats::RTF, b"{\\rtf1\\ansi{\\b Bold} \\'e9}".to_vec());
        let out = to_wire(&clip);
        assert!(!out.files_left_out);
        let names: Vec<&str> = out.formats.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec![CF_UNICODETEXT, HTML_FORMAT, RICH_TEXT_FORMAT]);
        assert_eq!(get(&out.formats, RICH_TEXT_FORMAT), Some(b"{\\rtf1\\ansi{\\b Bold} \\'e9}\0".as_slice()));
        let back = from_wire(out.formats);
        assert_eq!(back.content, clip);
        assert!(back.problems.is_empty());
    }

    #[test]
    fn an_image_travels_as_png_and_as_a_bitmap() {
        let mut image = RgbaImage::from_pixel(3, 2, Rgba([10, 20, 30, 255]));
        image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        image.put_pixel(2, 1, Rgba([0, 0, 255, 255]));
        let png = png_of(image);
        let out = to_wire(&ClipContent::from_png(png.clone()));
        assert_eq!(out.formats.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), vec![PNG, CF_DIB]);
        assert_eq!(get(&out.formats, PNG), Some(png.as_slice()), "the PNG itself is not touched");

        let dib = get(&out.formats, CF_DIB).unwrap();
        // BITMAPINFOHEADER: 40 bytes, 3 × 2, one plane, 24 bits, not compressed.
        assert_eq!(&dib[0..4], &40u32.to_le_bytes());
        assert_eq!(&dib[4..8], &3i32.to_le_bytes());
        assert_eq!(&dib[8..12], &2i32.to_le_bytes());
        assert_eq!(&dib[12..16], &[1, 0, 24, 0]);
        assert_eq!(&dib[16..20], &[0; 4]);
        // Rows are padded to four bytes: 3 pixels × 3 bytes = 9, so 12 per row.
        assert_eq!(&dib[20..24], &24u32.to_le_bytes());
        assert_eq!(dib.len(), 40 + 24);
        // Bottom row first, each pixel blue-green-red.
        assert_eq!(&dib[40..52], &[30, 20, 10, 30, 20, 10, 255, 0, 0, 0, 0, 0]);
        assert_eq!(&dib[52..64], &[0, 0, 255, 30, 20, 10, 30, 20, 10, 0, 0, 0]);

        // A Ditto-RS receiver uses the PNG as it is.
        assert_eq!(from_wire(out.formats.clone()).content, ClipContent::from_png(png));
        // A sender that only has the bitmap (Ditto after a screenshot) gives the same picture.
        let from_bitmap = from_wire(vec![(CF_DIB.into(), dib.to_vec())]).content;
        let decoded = imaging::decode(from_bitmap.png().unwrap()).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (3, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 0).0, [10, 20, 30, 255]);
        assert_eq!(decoded.get_pixel(2, 1).0, [0, 0, 255, 255]);
    }

    #[test]
    fn transparency_becomes_white_in_the_bitmap() {
        let mut image = RgbaImage::from_pixel(2, 1, Rgba([0, 0, 0, 0]));
        image.put_pixel(1, 0, Rgba([200, 100, 0, 128]));
        let dib = png_to_dib(&png_of(image)).unwrap();
        // Fully transparent: white. Half transparent orange: half way to white.
        assert_eq!(&dib[40..43], &[255, 255, 255]);
        assert_eq!(&dib[43..46], &[127, 177, 227]);
    }

    #[test]
    fn copied_files_travel_as_the_list_of_their_paths() {
        let files = ClipContent::from_files(&["/Users/alex/report.pdf".into(), "/Users/alex/Grüße.txt".into()]);
        let out = to_wire(&files);
        assert!(!out.files_left_out);
        assert_eq!(out.formats.len(), 1);
        assert_eq!(get(&out.formats, CF_HDROP), Some(remote::to_hdrop(&files.files()).as_slice()));
        // With text beside the files, both go.
        let out = to_wire(&files.clone().with(formats::TEXT, b"report.pdf".to_vec()));
        assert_eq!(out.formats.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), vec![CF_UNICODETEXT, CF_HDROP]);
        let back = from_wire(out.formats);
        assert_eq!(back.files, files.files());
        assert_eq!(back.content, ClipContent::from_text("report.pdf"), "they are not files of this computer");

        // From Ditto: the list, and whatever else there is.
        let hdrop = vec![20u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, b'C', 0, b':', 0, b'\\', 0, b'a', 0, 0, 0, 0, 0];
        let only_files = from_wire(vec![(CF_HDROP.into(), hdrop.clone())]);
        assert_eq!(only_files.files, vec!["C:\\a"]);
        assert!(only_files.content.is_empty() && only_files.problems.is_empty());
        let mixed = from_wire(vec![(CF_HDROP.into(), hdrop), (CF_UNICODETEXT.into(), utf16le("a"))]);
        assert_eq!(mixed.files, vec!["C:\\a"]);
        assert_eq!(mixed.content, ClipContent::from_text("a"));
    }

    #[test]
    fn a_file_list_that_cannot_be_used_is_dropped() {
        for broken in [Vec::new(), vec![1; 40], vec![20, 0, 0, 0], remote::to_hdrop(&[]), remote::to_hdrop(&vec!["a".to_string(); MAX_FILES + 1]), vec![b'a'; MAX_HDROP_BYTES + 1]] {
            let got = from_wire(vec![(CF_HDROP.into(), broken), (CF_UNICODETEXT.into(), utf16le("kept"))]);
            assert!(got.files.is_empty());
            assert_eq!(got.content, ClipContent::from_text("kept"));
            assert_eq!(got.problems.len(), 1);
        }
        // Too many to send.
        let many = ClipContent::new().with(formats::FILES, vec!["/a"; MAX_FILES + 1].join("\n").into_bytes());
        assert_eq!(to_wire(&many), Outgoing { formats: Vec::new(), files_left_out: true });
        let long = ClipContent::new().with(formats::FILES, vec!["x".repeat(4000); 900].join("\n").into_bytes());
        assert_eq!(to_wire(&long), Outgoing { formats: Vec::new(), files_left_out: true });
        let most = ClipContent::new().with(formats::FILES, vec!["/a"; MAX_FILES].join("\n").into_bytes());
        assert_eq!(from_wire(to_wire(&most).formats).files.len(), MAX_FILES);
    }

    #[test]
    fn where_files_are_is_never_taken_from_the_network() {
        let forged = r#"{"computer":"PC","address":"10.0.0.99","port":80,"friend":"office-pc","files":["C:\\secret.txt"]}"#;
        for name in [remote::FORMAT, REMOTE_CF_HDROP] {
            let got = from_wire(vec![(name.into(), forged.as_bytes().to_vec()), (CF_UNICODETEXT.into(), utf16le("a"))]);
            assert_eq!(got.content, ClipContent::from_text("a"), "{name}");
            assert!(got.files.is_empty());
        }
        // A list in our own format is none either.
        let got = from_wire(vec![(formats::FILES.into(), b"/etc/passwd".to_vec())]);
        assert!(got.content.is_empty() && got.files.is_empty());
        // And the files of another computer are not sent on as if they were here.
        let mut elsewhere = ClipContent::from_text("report.pdf");
        elsewhere.set_remote_files(&remote::RemoteFiles { computer: "PC".into(), address: [10, 0, 0, 7].into(), port: 0, friend: String::new(), files: vec!["C:\\report.pdf".into()] });
        let out = to_wire(&elsewhere);
        assert!(out.files_left_out);
        assert_eq!(out.formats, vec![(CF_UNICODETEXT.to_string(), utf16le("report.pdf"))]);
    }

    #[test]
    fn ditto_only_formats_are_understood_or_dropped() {
        // ANSI text when there is no Unicode text; private formats are kept as custom ones.
        let ansi = from_wire(vec![("CF_TEXT".into(), b"caf\xe9\0".to_vec()), ("Some App Private Format".into(), vec![1, 2, 3])]);
        assert_eq!(ansi.content, ClipContent::from_text("café").with("Some App Private Format", vec![1, 2, 3]));
        assert!(ansi.files.is_empty());
        // What means nothing here is not.
        let nothing = from_wire(vec![("DataObject".into(), vec![1, 2, 3]), ("CF_ENHMETAFILE".into(), vec![9, 4, 0, 0])]);
        assert!(nothing.content.is_empty());
        assert!(from_wire(Vec::new()).content.is_empty());
        // Empty text is no clip.
        assert!(from_wire(vec![(CF_UNICODETEXT.into(), vec![0, 0])]).content.is_empty());
    }

    #[test]
    fn pictures_that_claim_an_absurd_size_are_dropped() {
        // A PNG header for 60,000 × 60,000 pixels, and one for nothing at all.
        let mut huge_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        huge_png.extend_from_slice(&60_000u32.to_be_bytes());
        huge_png.extend_from_slice(&60_000u32.to_be_bytes());
        huge_png.extend_from_slice(&[8, 6, 0, 0, 0]);
        let got = from_wire(vec![(PNG.into(), huge_png.clone()), (CF_UNICODETEXT.into(), utf16le("kept"))]);
        assert_eq!(got.content, ClipContent::from_text("kept"));
        assert_eq!(got.problems.len(), 1);
        assert!(from_wire(vec![(PNG.into(), b"not a png".to_vec())]).content.is_empty());

        // A bitmap header for 50,000 × 50,000 pixels with no pixels behind it.
        let mut huge_dib = Vec::new();
        huge_dib.extend_from_slice(&40u32.to_le_bytes());
        huge_dib.extend_from_slice(&50_000i32.to_le_bytes());
        huge_dib.extend_from_slice(&50_000i32.to_le_bytes());
        huge_dib.extend_from_slice(&[1, 0, 32, 0]);
        huge_dib.extend_from_slice(&[0; 24]);
        for name in [CF_DIB, CF_DIBV5] {
            let got = from_wire(vec![(name.into(), huge_dib.clone())]);
            assert!(got.content.is_empty());
            assert_eq!(got.problems.len(), 1, "{name}");
        }
        // Broken bitmaps of a believable size are refused here or by the decoder, without a panic.
        for dib in [Vec::new(), vec![40, 0, 0, 0], vec![0xff; 64], {
            let mut cut = huge_dib.clone();
            cut[4..12].copy_from_slice(&[4, 0, 0, 0, 4, 0, 0, 0]);
            cut
        }] {
            let got = from_wire(vec![(CF_DIB.into(), dib)]);
            assert!(got.content.is_empty());
            assert!(!got.problems.is_empty());
        }
        assert!(png_to_dib(&huge_png).is_err());
        assert!(png_to_dib(b"not a png").is_err());
    }

    #[test]
    fn a_bitmap_header_without_its_pixels_is_dropped_before_it_is_decoded() {
        // 8000 × 8000 at 32 bits is allowed, and would take 256 MB to decode. Forty bytes
        // cannot hold it.
        let header = |width: i32, height: i32, bits: u16, compression: u32| {
            let mut dib = Vec::new();
            dib.extend_from_slice(&40u32.to_le_bytes());
            dib.extend_from_slice(&width.to_le_bytes());
            dib.extend_from_slice(&height.to_le_bytes());
            dib.extend_from_slice(&1u16.to_le_bytes());
            dib.extend_from_slice(&bits.to_le_bytes());
            dib.extend_from_slice(&compression.to_le_bytes());
            dib.extend_from_slice(&[0; 20]);
            dib
        };
        let only_a_header = header(8000, 8000, 32, 0);
        assert!(!dib_has_its_pixels(&only_a_header));
        let got = from_wire(vec![(CF_DIB.into(), only_a_header), (CF_UNICODETEXT.into(), utf16le("kept"))]);
        assert_eq!(got.content, ClipContent::from_text("kept"));
        assert_eq!(got.problems, vec!["a bitmap of 8000 × 8000 pixels arrived without all of its pixels".to_string()]);

        // Rows are padded to four bytes: 3 × 2 pixels at 24 bits need 2 × 12 bytes.
        let mut whole = header(3, -2, 24, 0);
        whole.extend_from_slice(&[0x80; 23]);
        assert!(!dib_has_its_pixels(&whole), "one byte short");
        whole.push(0x80);
        assert!(dib_has_its_pixels(&whole));
        let got = from_wire(vec![(CF_DIB.into(), whole)]);
        assert_eq!(got.content.png().and_then(png_dimensions), Some((3, 2)), "{:?}", got.problems);
        // One bit per pixel: 33 pixels need 8 bytes a row.
        let mut mono = header(33, 1, 1, 0);
        mono.extend_from_slice(&[0; 8 + 7]);
        assert!(!dib_has_its_pixels(&mono[..mono.len() - 8]));
        assert!(dib_has_its_pixels(&mono));
        // A run-length encoded bitmap may be any length: the decoder has to judge it.
        assert!(dib_has_its_pixels(&header(8000, 8000, 8, 1)));
        // Not a bitmap at all.
        assert!(!dib_has_its_pixels(&[]));
        assert!(!dib_has_its_pixels(&[40, 0, 0, 0]));
    }

    #[test]
    fn bitmap_headers_are_read_in_every_flavour() {
        let mut v3 = vec![0u8; 40];
        v3[0] = 40;
        v3[4..8].copy_from_slice(&640i32.to_le_bytes());
        v3[8..12].copy_from_slice(&(-480i32).to_le_bytes());
        assert_eq!(dib_dimensions(&v3), Some((640, 480)), "a top-down bitmap has a negative height");
        let mut core = vec![0u8; 12];
        core[0] = 12;
        core[4..6].copy_from_slice(&320u16.to_le_bytes());
        core[6..8].copy_from_slice(&200u16.to_le_bytes());
        assert_eq!(dib_dimensions(&core), Some((320, 200)));
        assert_eq!(dib_dimensions(&[]), None);
        assert_eq!(dib_dimensions(&[40, 0, 0, 0, 1]), None);
        v3[0] = 13;
        assert_eq!(dib_dimensions(&v3), None);
        v3[0] = 40;
        v3[4..8].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(dib_dimensions(&v3), None);
    }

    #[test]
    fn a_received_clip_is_described_like_in_ditto() {
        let text = ClipContent::from_text("Hello from Ditto\nand a second line");
        let names = vec![CF_UNICODETEXT.to_string()];
        // The sender's description, then who sent it.
        assert_eq!(received_description("Hello from Ditto", &names, &text, Some(("OFFICE-PC", "192.168.1.23")), 500), "Hello from Ditto\n(OFFICE-PC)(192.168.1.23)");
        assert_eq!(received_description("A title I gave it", &names, &text, None, 500), "A title I gave it");
        // Whatever it calls itself, that is one line.
        assert_eq!(received_description("Hello", &names, &text, Some(("A)\nB\u{202e}", "10.0.0.7")), 500), "Hello\n(A)\u{fffd}B\u{fffd})(10.0.0.7)");
        // Nothing usable from the sender: our own description.
        assert_eq!(received_description("  ", &names, &text, None, 500), "Hello from Ditto\nand a second line");
        assert_eq!(received_description("A long title", &names, &text, None, 6), "A long");
        // Ditto calls a clip without text by its first format.
        let html = ClipContent::new().with(formats::HTML, b"<p>Only <i>HTML</i></p>".to_vec());
        assert_eq!(received_description("HTML Format", &[HTML_FORMAT.to_string()], &html, None, 500), "Only HTML");
        // Pictures are described by their size here, whatever the sender called them.
        let image = ClipContent::from_png(png_of(RgbaImage::from_pixel(2, 3, Rgba([1, 2, 3, 255]))));
        assert_eq!(received_description("CF_DIB", &[CF_DIB.to_string()], &image, Some(("PC", "10.0.0.7")), 500), "Image 2 × 3\n(PC)(10.0.0.7)");
        assert_eq!(received_description("holiday.png", &[PNG.to_string()], &image, None, 500), "Image 2 × 3");
        // Copied files by their paths, unless somebody gave the clip a title.
        let mut files = ClipContent::new();
        files.set_remote_files(&remote::RemoteFiles { computer: "PC".into(), address: [10, 0, 0, 7].into(), port: 0, friend: String::new(), files: vec!["C:\\a\\report.pdf".into(), "C:\\a\\b.txt".into()] });
        let names = vec![CF_HDROP.to_string()];
        for made in ["Copied Files - report.pdf - C:\\a\\report.pdf\nb.txt - C:\\a\\b.txt\n", "Copied File - cut short by the rec", "C:\\a\\report.pdf\nC:\\a\\b.txt", "C:\\a\\report.pdf\nC:\\", "CF_HDROP", ""] {
            assert_eq!(received_description(made, &names, &files, Some(("PC", "10.0.0.7")), 500), "C:\\a\\report.pdf\nC:\\a\\b.txt\n(PC)(10.0.0.7)", "{made:?}");
        }
        assert_eq!(received_description("The quarterly report", &names, &files, None, 500), "The quarterly report");
    }
}
