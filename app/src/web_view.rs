//! Every window of the app is begun here, so that each web view keeps its data where it belongs. A
//! portable copy keeps everything beside the program, as a portable Ditto does, its web views' data
//! as well. Elsewhere they keep it where Tauri puts it, as before.

use std::path::PathBuf;

use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder, Wry};

use crate::paths::Paths;
use crate::state::state;

/// The folder in a portable copy's data folder. Every web view shares it, as they share Tauri's own
/// place otherwise: one browser process serves them all.
const FOLDER: &str = "WebView";

/// A window. No window is begun anywhere else (a test below holds that).
pub fn window<'a>(app: &'a AppHandle, label: &str, url: WebviewUrl) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    let window = WebviewWindowBuilder::new(app, label, url);
    match data_folder(&state(app).paths) {
        Some(folder) => window.data_directory(folder),
        None => window,
    }
}

/// Where the web views keep their data, if not where Tauri puts it (`app_local_data_dir`, on Windows
/// and Linux). WKWebView (macOS) keeps its data under ~/Library whatever it is told, so it is told
/// nothing: Tauri would only make an empty folder.
fn data_folder(paths: &Paths) -> Option<PathBuf> {
    (paths.portable && !cfg!(target_os = "macos")).then(|| paths.data_dir.join(FOLDER))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn a_portable_copy_keeps_the_web_views_data_beside_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("Ditto-RS Data");
        let paths = |portable| Paths { db: data.join("history.db"), settings: data.join("settings.json"), data_dir: data.clone(), portable };
        assert_eq!(data_folder(&paths(false)), None, "Tauri's own place, as before");
        let portable = data_folder(&paths(true));
        if cfg!(target_os = "macos") {
            assert_eq!(portable, None);
        } else {
            assert_eq!(portable, Some(data.join("WebView")));
        }
    }

    /// A window begun anywhere else would keep its web view's data outside a portable copy.
    #[test]
    fn every_window_is_begun_here() {
        fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    found.push(path);
                }
            }
        }
        let mut files = Vec::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let here = Path::new(file!()).file_name().unwrap();
        // Tauri's ways of beginning a window or a web view.
        let begun = ["WebviewWindowBuilder::new(", "WebviewWindowBuilder::from_config(", "WebviewWindow::builder(", "WindowBuilder::new(", "WindowBuilder::from_config(", "Window::builder(", "WebviewBuilder::new(", "WebviewBuilder::from_config("];
        let mut elsewhere = Vec::new();
        for file in files.iter().filter(|file| file.file_name() != Some(here)) {
            let text = std::fs::read_to_string(file).unwrap();
            for (number, line) in text.lines().enumerate() {
                if begun.iter().any(|way| line.contains(way)) {
                    elsewhere.push(format!("{}:{}: {}", file.display(), number + 1, line.trim()));
                }
            }
        }
        assert!(files.len() > 20, "the sources were found");
        assert!(elsewhere.is_empty(), "windows begun without crate::web_view::window:\n{}", elsewhere.join("\n"));
    }
}
