//! What Windows hands from program to program for a format: the bytes that Ditto stores and sends
//! for it, so the conversions are those of the network.

use ditto_core::custom_formats::{self, System};
use ditto_core::imaging::png_to_dib;
use ditto_core::model::formats;
use ditto_core::net::remote::to_hdrop;
use ditto_core::text::cf_html;

use super::lines;

/// The names of Windows' own formats here, and those of the registered ones.
pub const UNICODE_TEXT: &str = "CF_UNICODETEXT";
pub const DIB: &str = "CF_DIB";
pub const HDROP: &str = "CF_HDROP";
pub const HTML: &str = "HTML Format";
pub const RTF: &str = "Rich Text Format";
pub const PNG: &str = "PNG";

/// The formats offered and what each is made of. A program takes the first it knows: what says
/// more of a clip stands before what says less, and files come last.
pub fn offered(stored: &[String], files: bool) -> Vec<(String, String)> {
    let has = |name: &str| stored.iter().any(|format| format == name);
    let mut out: Vec<(String, String)> = stored.iter().filter(|name| custom_formats::is_custom(name) && custom_formats::check(System::Windows, name).is_ok()).map(|name| (name.clone(), name.clone())).collect();
    for (name, format) in [(RTF, formats::RTF), (HTML, formats::HTML), (UNICODE_TEXT, formats::TEXT), (PNG, formats::PNG), (DIB, formats::PNG)] {
        if has(format) {
            out.push((name.into(), format.into()));
        }
    }
    if files {
        out.push((HDROP.into(), formats::FILES.into()));
    }
    out
}

/// The bytes of a format that is offered, out of those that are stored.
pub fn payload(name: &str, data: Vec<u8>) -> Option<Vec<u8>> {
    let ended = |mut data: Vec<u8>| {
        data.push(0);
        data
    };
    match name {
        UNICODE_TEXT => Some(String::from_utf8_lossy(&data).encode_utf16().chain(std::iter::once(0)).flat_map(u16::to_le_bytes).collect()),
        HTML => Some(cf_html(&String::from_utf8_lossy(&data))),
        RTF => Some(ended(data)),
        DIB => png_to_dib(&data).ok(),
        HDROP => Some(lines(Some(data))).filter(|files| !files.is_empty()).map(|files| to_hdrop(&files)),
        _ => Some(data),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn what_says_more_is_offered_first() {
        let offered = |stored: &[&str], files: bool| offered(&names(stored), files).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(offered(&["html", "rtf", "text", "XML Spreadsheet"], true), ["XML Spreadsheet", "Rich Text Format", "HTML Format", "CF_UNICODETEXT", "CF_HDROP"]);
        assert_eq!(offered(&["png"], false), ["PNG", "CF_DIB"]);
        assert_eq!(offered(&["files", "text"], true), ["CF_UNICODETEXT", "CF_HDROP"]);
        assert!(offered(&["Ditto File Data", "remote_files", "Clipboard Viewer Ignore"], false).is_empty());
    }

    #[test]
    fn the_bytes_are_those_windows_expects() {
        assert_eq!(payload(UNICODE_TEXT, "a✓".into()), Some(vec![b'a', 0, 0x13, 0x27, 0, 0]));
        assert_eq!(payload(RTF, b"{\\rtf1 x}".to_vec()), Some(b"{\\rtf1 x}\0".to_vec()));
        assert_eq!(payload(PNG, vec![1, 2]), Some(vec![1, 2]));
        assert_eq!(payload("Csv", b"1,2".to_vec()), Some(b"1,2".to_vec()));
        assert_eq!(payload(HDROP, b"C:\\a\nC:\\b".to_vec()), Some(to_hdrop(&names(&["C:\\a", "C:\\b"]))));
        assert_eq!(payload(HDROP, Vec::new()), None);
        assert_eq!(payload(DIB, b"no picture".to_vec()), None);
        let html = String::from_utf8(payload(HTML, "<b>ä</b>".into()).unwrap()).unwrap();
        let at = |name: &str| html.split(name).nth(1).unwrap()[..10].parse::<usize>().unwrap();
        assert_eq!(&html[at("StartFragment:")..at("EndFragment:")], "<b>ä</b>");
        assert_eq!((at("EndHTML:"), html.ends_with('\0')), (html.len() - 1, true));
        assert!(html[at("StartHTML:")..].starts_with("<html>"));
    }

    #[test]
    fn a_picture_becomes_a_bitmap() {
        let png = include_bytes!("../../tests/fixtures/ocr-sample.png");
        let (width, height) = ditto_core::model::png_dimensions(png).unwrap();
        let dib = payload(DIB, png.to_vec()).unwrap();
        assert_eq!(dib.len(), 40 + (width as usize * 3).div_ceil(4) * 4 * height as usize);
        assert_eq!(dib[..4], 40u32.to_le_bytes());
        // It can be read as the bitmap it is.
        let back = ditto_core::imaging::dib_to_png(&dib).unwrap();
        assert_eq!(ditto_core::model::png_dimensions(&back), Some((width, height)));
    }
}
