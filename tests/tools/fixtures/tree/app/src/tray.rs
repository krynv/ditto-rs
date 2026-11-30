//! A tray menu in the style of app/src/tray.rs, for the tests of tools/i18n_extract.py.
//! A comment may hold "a string".

use ditto_core::i18n::{self, Translator, mark};

const TRAY_ID: &str = "main";
const NOT_INSTALLED: &str = "Install Tesseract to search the text in images: \
                             the tesseract-ocr package.";

pub fn create(app: &AppHandle, tr: &Translator, state: &str) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", tr.t("Show Quick Paste"), true, None::<&str>)?;
    let options = MenuItem::with_id(app, "options", "Options…", true, None::<&str>)?;
    log::warn!("not for people: {}", 1);
    let tip = tr.t_with("Ditto-RS ({state})", &[("state", &state)]);
    let raw = r#"a "raw" string"#;
    let quote = '"';
    let lifetime: &'static str = "Exit";
    /* a block comment "with a string" /* nested "again" */ still a comment "here" */
    let problem = format!("{label}: could not register {} ({e:?})", accelerator);
    let several = tr.tn("{count} clip", "{count} clips", 3, &[]);
    let later = mark("Marked in Rust");
    let path = i18n::mark("Marked by its path");
    Ok(())
}

fn elsewhere() -> &'static str {
    "Not in a listed function"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        let tr = Translator::new("en");
        assert_eq!(tr.t("Only in a test"), "Only in a test");
    }
}
