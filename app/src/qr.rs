//! "View as QRCode" (Ditto: `CQPasteWnd::DoExportToQRCode`): a clip's text as a QR code for a
//! phone to scan, with the picture offered for copying and saving.
//!
//! The code is made by `ditto_core::qr`, on this computer. Ditto also has a "QRCode Url"
//! option that hands the text to a web page instead; that is deliberately not offered here.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ditto_core::model::ClipContent;
use ditto_core::qr::{self, QrCode};
use ditto_core::store::Store;
use ditto_platform::clipboard;
use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

use crate::state::state;

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// What the quick-paste window needs to show a code.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct QrView {
    /// The clip's description, to say which clip the code is of.
    description: String,
    /// The picture as a `data:` URL: a PNG, black on white, with its quiet zone.
    image: String,
    /// Modules along one side of the picture, quiet zone included. The window draws each of
    /// them a whole number of screen pixels wide.
    modules: u32,
}

/// The QR code of a clip. As in Ditto, only the clip's plain text counts: a picture or a list
/// of files has no code.
fn code_of(store: &Store, id: i64) -> CmdResult<QrCode> {
    let content = store.content(id).map_err(err)?;
    qr::clip_text(&content).and_then(qr::encode).map_err(|e| e.message().translated(&crate::i18n::now()))
}

/// The picture of a clip's code, 8 pixels to a module as in Ditto. Always the same bytes for
/// the same text, so what is copied or saved is what was shown.
fn picture_of(store: &Store, id: i64) -> CmdResult<Vec<u8>> {
    code_of(store, id)?.to_png(qr::SCALE).map_err(err)
}

fn view(store: &Store, id: i64) -> CmdResult<QrView> {
    let code = code_of(store, id)?;
    let png = code.to_png(qr::SCALE).map_err(err)?;
    Ok(QrView {
        description: store.summary(id).map_err(err)?.description,
        image: format!("data:image/png;base64,{}", B64.encode(png)),
        modules: code.picture_modules(),
    })
}

/// The picture as a clip of its own, to put on the clipboard.
fn picture_clip(store: &Store, id: i64) -> CmdResult<ClipContent> {
    picture_of(store, id).map(ClipContent::from_png)
}

/// The name suggested in the "Save Image…" dialog.
fn file_name(id: i64) -> String {
    format!("qr-code-{id}.png")
}

fn write_picture(path: &Path, png: &[u8]) -> CmdResult<String> {
    std::fs::write(path, png).map_err(err)?;
    Ok(path.display().to_string())
}

/// Ditto "View as QRCode".
#[tauri::command(rename_all = "snake_case")]
pub fn qr_code(app: AppHandle, id: i64) -> CmdResult<QrView> {
    view(&state(&app).store(), id)
}

/// "Copy Image": the picture goes on the clipboard. It is our own write, so it does not come
/// back as a new clip; the code can be made again from its text at any time.
#[tauri::command(rename_all = "snake_case")]
pub fn qr_copy_image(app: AppHandle, id: i64) -> CmdResult<()> {
    let picture = picture_clip(&state(&app).store(), id)?;
    clipboard::write(&picture).map_err(err)
}

/// "Save Image…": ask where, as "Save To File…" does, and write the PNG there.
#[tauri::command(rename_all = "snake_case")]
pub async fn qr_save_image(app: AppHandle, id: i64) -> CmdResult<Option<String>> {
    let png = picture_of(&state(&app).store(), id)?;
    let Some(path) = app.dialog().file().set_file_name(file_name(id)).add_filter(crate::i18n::translator(&app).t("PNG image"), &["png"]).blocking_save_file() else {
        return Ok(None);
    };
    let path = path.into_path().map_err(err)?;
    write_picture(&path, &png).map(Some)
}

#[cfg(test)]
mod tests {
    use ditto_core::formats;
    use ditto_core::model::{ClipKind, png_dimensions};
    use ditto_core::store::AddOptions;

    use super::*;

    const URL: &str = "https://github.com/sabrogden/Ditto";

    fn store_with(clips: &[ClipContent]) -> (Store, Vec<i64>) {
        let mut store = Store::open_in_memory().unwrap();
        let ids = clips.iter().map(|clip| store.add_clip(clip, &AddOptions::default()).unwrap().id()).collect();
        (store, ids)
    }

    /// A small PNG that is not a QR code.
    fn photo() -> Vec<u8> {
        include_bytes!("../../crates/ditto-platform/tests/fixtures/ocr-sample.png").to_vec()
    }

    /// The picture that `ditto_core::qr` makes for `text`. Its tests read these pictures back
    /// with a QR decoder; here it is enough that the app hands out exactly these bytes.
    fn picture(text: &str) -> Vec<u8> {
        qr::encode(text).unwrap().to_png(qr::SCALE).unwrap()
    }

    /// The PNG inside the `data:` URL that the window is given.
    fn shown_png(view: &QrView) -> Vec<u8> {
        let data = view.image.strip_prefix("data:image/png;base64,").expect("a PNG as a data URL");
        B64.decode(data).expect("base64")
    }

    #[test]
    fn a_text_clip_is_shown_as_the_qr_code_of_its_text() {
        let rich = ClipContent::from_text(URL).with(formats::HTML, b"<a href=\"#\">Ditto</a>".to_vec());
        let (store, ids) = store_with(&[rich, ClipContent::from_text("Ünïcödé ✓\r\nsecond line")]);

        let shown = view(&store, ids[0]).unwrap();
        assert_eq!(shown_png(&shown), picture(URL));
        assert_eq!(shown.description, URL);
        // Version 4: 33 modules and the quiet zone, drawn 8 pixels to a module.
        assert_eq!(shown.modules, 41);
        assert_eq!(png_dimensions(&shown_png(&shown)), Some((328, 328)));
        assert_eq!(code_of(&store, ids[0]).unwrap().version(), 4);

        // The whole text is in the code as it is, line ending and all; not its description.
        let shown = view(&store, ids[1]).unwrap();
        assert_eq!(shown_png(&shown), picture("Ünïcödé ✓\r\nsecond line"));
        assert_eq!(shown.description, "Ünïcödé ✓\r\nsecond line");
    }

    #[test]
    fn the_code_is_of_the_whole_text_however_short_the_description() {
        // The list shows the first 16 characters of this clip; the code holds all of it.
        let text = "A sentence that is a good deal longer than its description in the list.";
        let mut store = Store::open_in_memory().unwrap();
        let id = store.add_clip(&ClipContent::from_text(text), &AddOptions { description_chars: 16, ..Default::default() }).unwrap().id();
        let shown = view(&store, id).unwrap();
        assert_eq!(shown.description, "A sentence that ");
        assert_eq!(shown_png(&shown), picture(text));
    }

    #[test]
    fn the_view_has_the_fields_the_window_reads() {
        let (store, ids) = store_with(&[ClipContent::from_text("Ditto")]);
        let json = serde_json::to_value(view(&store, ids[0]).unwrap()).unwrap();
        let mut fields: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
        fields.sort_unstable();
        assert_eq!(fields, ["description", "image", "modules"]);
        assert_eq!(json["description"], "Ditto");
        assert_eq!(json["modules"], 29);
        assert!(json["image"].as_str().unwrap().starts_with("data:image/png;base64,iVBOR"));
    }

    #[test]
    fn clips_without_text_have_no_qr_code() {
        let files = ClipContent::from_files(&["/tmp/a.txt".into(), "/tmp/b.txt".into()]);
        let html_only = ClipContent::new().with(formats::HTML, b"<p>Hello</p>".to_vec());
        let (store, ids) = store_with(&[ClipContent::from_png(photo()), files, html_only]);
        for id in ids {
            let reason = Some("this clip has no text to show as a QR code".to_string());
            assert_eq!(view(&store, id).err(), reason);
            assert_eq!(picture_of(&store, id).err(), reason);
            assert_eq!(picture_clip(&store, id).err(), reason);
        }
    }

    #[test]
    fn text_that_is_too_long_is_refused_with_the_reason() {
        let (store, ids) = store_with(&[ClipContent::from_text("x".repeat(1273)), ClipContent::from_text("x".repeat(1274)), ClipContent::from_text("é".repeat(40_000))]);
        // The largest code there is: version 40, 177 modules and the quiet zone.
        assert_eq!(view(&store, ids[0]).unwrap().modules, 185);
        let reason = "the text is too long for a QR code: it takes 1,274 bytes and a code holds at most 1,273 (or 3,057 digits)";
        assert_eq!(view(&store, ids[1]), Err(reason.to_string()));
        assert_eq!(picture_of(&store, ids[1]), Err(reason.to_string()));
        assert!(view(&store, ids[2]).unwrap_err().contains("it takes 80,000 bytes"));
    }

    #[test]
    fn a_clip_that_is_gone_is_an_error() {
        let (mut store, ids) = store_with(&[ClipContent::from_text("here today")]);
        assert_eq!(view(&store, ids[0] + 1), Err(format!("not found: clip {}", ids[0] + 1)));
        store.delete_clips(&ids).unwrap();
        assert_eq!(view(&store, ids[0]), Err(format!("not found: clip {}", ids[0])));
        assert_eq!(picture_of(&store, ids[0]), Err(format!("not found: clip {}", ids[0])));
        assert_eq!(view(&store, -1), Err("not found: clip -1".to_string()));
    }

    #[test]
    fn the_copied_picture_is_the_one_shown() {
        let (store, ids) = store_with(&[ClipContent::from_text(URL)]);
        let copied = picture_clip(&store, ids[0]).unwrap();
        // A picture and nothing else: pasting it gives the code, not the text behind it.
        assert_eq!(copied.format_names(), ["png"]);
        assert_eq!(copied.kind(), ClipKind::Image);
        assert_eq!(copied.png(), Some(shown_png(&view(&store, ids[0]).unwrap()).as_slice()));
        // Making the picture leaves the history as it was.
        assert_eq!(store.count().unwrap(), 1);
    }

    #[test]
    fn the_saved_file_is_the_picture_shown() {
        let (store, ids) = store_with(&[ClipContent::from_text(URL)]);
        assert_eq!(file_name(ids[0]), format!("qr-code-{}.png", ids[0]));

        let folder = std::env::temp_dir().join(format!("ditto-rs-qr-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(file_name(ids[0]));
        let png = picture_of(&store, ids[0]).unwrap();
        assert_eq!(write_picture(&path, &png), Ok(path.display().to_string()));
        assert_eq!(std::fs::read(&path).unwrap(), shown_png(&view(&store, ids[0]).unwrap()));

        // A folder that is not there is reported, not created.
        let nowhere = folder.join("missing").join("code.png");
        assert!(write_picture(&nowhere, &png).is_err());
        assert!(!nowhere.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
