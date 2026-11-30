//! "View as QRCode" from end to end: a clip is kept in the history, its text is made into a QR
//! code, the picture is saved as a file, and a QR decoder reads the text back out of that file.
#![cfg(feature = "store")]

use ditto_core::model::{formats, png_dimensions};
use ditto_core::qr::{self, QrError};
use ditto_core::store::{AddOptions, Store};
use ditto_core::{ClipContent, imaging};

/// What a scanner reads in a picture.
fn scan(png: &[u8]) -> String {
    let picture = imaging::decode(png).expect("a picture").to_luma8();
    let (width, height) = picture.dimensions();
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, |x, y| picture.get_pixel(x as u32, y as u32).0[0]);
    let grids = prepared.detect_grids();
    assert_eq!(grids.len(), 1, "one QR code is found in the picture");
    grids[0].decode().expect("the code in the picture can be read").1
}

/// The picture shown for the clip `id`, as the app makes it.
fn picture_of(store: &Store, id: i64) -> Result<Vec<u8>, QrError> {
    let content = store.content(id).expect("the clip is in the history");
    let code = qr::encode(qr::clip_text(&content)?)?;
    Ok(code.to_png(qr::SCALE).expect("a PNG"))
}

fn add(store: &mut Store, clip: ClipContent) -> i64 {
    store.add_clip(&clip, &AddOptions::default()).unwrap().id()
}

#[test]
fn clips_in_the_history_read_back_from_their_saved_qr_codes() {
    let mut store = Store::open_in_memory().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let texts = [
        "https://github.com/sabrogden/Ditto",
        "Best regards,\r\nAlex Morgan\r\n",
        "日本語のテキスト and Ünïcödé ✓ 😀",
        "    indented, with a trailing space ",
        "+44 20 7946 0958",
        "4471220800000000",
    ];
    for text in texts {
        // Copied from a browser, say: the same text as HTML and RTF comes with it.
        let copied = ClipContent::from_text(text).with(formats::HTML, format!("<p>{text}</p>").into_bytes()).with(formats::RTF, b"{\\rtf1 rich}".to_vec());
        let id = add(&mut store, copied);
        let png = picture_of(&store, id).unwrap();

        let file = folder.path().join(format!("qr-code-{id}.png"));
        std::fs::write(&file, &png).unwrap();
        let saved = std::fs::read(&file).unwrap();
        assert_eq!(scan(&saved), text, "the text of clip {id}, every byte of it");
        // Black on white with the quiet zone in the picture: 8 pixels a module, 4 modules round it.
        let (width, height) = png_dimensions(&saved).unwrap();
        assert_eq!(width, height);
        assert_eq!(width % qr::SCALE, 0);
        let pixels = imaging::decode(&saved).unwrap().to_luma8();
        assert!(pixels.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255));
        let margin = qr::QUIET_ZONE * qr::SCALE;
        assert!(pixels.enumerate_pixels().filter(|(x, y, _)| *x < margin || *y < margin || *x >= width - margin || *y >= height - margin).all(|(_, _, p)| p.0[0] == 255));
        // The same again the next time it is asked for.
        assert_eq!(picture_of(&store, id).unwrap(), png);
    }
}

#[test]
fn an_edited_clip_gets_the_code_of_its_new_text() {
    let mut store = Store::open_in_memory().unwrap();
    let id = add(&mut store, ClipContent::from_text("meet at 3 pm").with(formats::HTML, b"<b>meet at 3 pm</b>".to_vec()));
    let before = picture_of(&store, id).unwrap();
    assert_eq!(scan(&before), "meet at 3 pm");
    store.update_text(id, "meet at 4 pm, room 4B", 500).unwrap();
    let after = picture_of(&store, id).unwrap();
    assert_ne!(after, before);
    assert_eq!(scan(&after), "meet at 4 pm, room 4B");
}

#[test]
fn clips_that_cannot_be_shown_say_why() {
    let mut store = Store::open_in_memory().unwrap();
    let dot = imaging::encode_png(&image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(3, 2, image::Luma([0])))).unwrap();
    let picture = add(&mut store, ClipContent::from_png(dot));
    let files = add(&mut store, ClipContent::from_files(&["/tmp/report.pdf".into()]));
    let html = add(&mut store, ClipContent::new().with(formats::HTML, b"<p>only HTML</p>".to_vec()));
    for id in [picture, files, html] {
        assert_eq!(picture_of(&store, id), Err(QrError::NoText), "clip {id}");
    }
    // A file list that came with the names as text is text like any other.
    let listed = add(&mut store, ClipContent::from_files(&["/tmp/a.txt".into()]).with(formats::TEXT, b"/tmp/a.txt".to_vec()));
    assert_eq!(scan(&picture_of(&store, listed).unwrap()), "/tmp/a.txt");

    // The longest text that fits, and one byte more.
    let most = "Ditto-RS ".repeat(142)[..qr::MAX_BYTES].to_string();
    let fits = add(&mut store, ClipContent::from_text(most.clone()));
    assert_eq!(scan(&picture_of(&store, fits).unwrap()), most);
    let too_long = add(&mut store, ClipContent::from_text(format!("{most}!")));
    assert_eq!(picture_of(&store, too_long), Err(QrError::TooLong { bytes: qr::MAX_BYTES + 1 }));
    assert_eq!(
        picture_of(&store, too_long).unwrap_err().to_string(),
        "the text is too long for a QR code: it takes 1,274 bytes and a code holds at most 1,273 (or 3,057 digits)"
    );
}
