//! Clip compare (Ditto: the "Compare" menu, `CQPasteWnd::DoClipCompare` and `CClipCompare`).
//!
//! Ditto saves the text of the two clips to files and starts an external diff program with
//! them; with none installed it opens the WinMerge download page. Here two clips are compared
//! in a window of the app's own by default (`ui/compare.html`, drawn from `ditto_core::diff`),
//! so it works on every system with nothing installed. When a diff application is set in the
//! options, the clips are handed to it the way Ditto does (`ditto_core::compare`).

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use ditto_core::compare as external;
use ditto_core::diff::{self, Comparison};
use ditto_core::i18n::Translator;
use ditto_core::model::ClipSummary;
use ditto_core::store::Store;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Listener, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

use crate::popup;
use crate::state::{EVENT_SETTINGS_CHANGED, state};

pub const WINDOW: &str = "compare";
/// Tells the compare window that other clips are to be compared.
pub const EVENT_COMPARE_CHANGED: &str = "compare-changed";

/// Window size at 100 % "Interface size", in logical pixels (width, height).
const SIZE: (f64, f64) = (980.0, 680.0);
const MIN: (f64, f64) = (420.0, 300.0);

type CmdResult<T> = Result<T, String>;

/// What the compare window shows.
#[derive(Default)]
pub struct CompareState {
    /// The clips being compared: (left, right).
    clips: Mutex<Option<(i64, i64)>>,
    /// The size of the window, while there is one.
    layout: Mutex<Option<Layout>>,
    /// Held while the window is opened, so that two comparisons asked for at the same moment
    /// do not both try to create it.
    opening: Mutex<()>,
}

/// The size of the compare window. As for the quick-paste window, the size at 100 % is what
/// is remembered, so that making the interface larger and smaller again brings back the
/// window there was, even when the screen was too small for it in between.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    /// How much the window is zoomed ("Interface size").
    zoom: f64,
    /// Its size at 100 %, in logical pixels.
    base: (f64, f64),
    /// The size it was last given. A window found at another size was resized by hand.
    shown: (f64, f64),
}

impl Layout {
    /// A new window at `zoom` on a screen of `screen` logical pixels. Returns its size and its
    /// smallest size as well.
    fn new(zoom: f64, screen: Option<(f64, f64)>) -> (Layout, (f64, f64), (f64, f64)) {
        let (shown, min) = popup::scaled_size(SIZE, MIN, zoom, screen);
        (Layout { zoom, base: SIZE, shown }, shown, min)
    }

    /// "Interface size" is now `zoom`, and the window is `actual` large: the size and the
    /// smallest size it gets. `None` when the interface size is what it was.
    fn rescale(&mut self, zoom: f64, actual: Option<(f64, f64)>, screen: Option<(f64, f64)>) -> Option<((f64, f64), (f64, f64))> {
        if (zoom - self.zoom).abs() < 0.001 {
            return None;
        }
        if let Some(actual) = actual.filter(|a| (a.0 - self.shown.0).abs() > 1.5 || (a.1 - self.shown.1).abs() > 1.5) {
            self.base = (actual.0 / self.zoom, actual.1 / self.zoom);
        }
        let (shown, min) = popup::scaled_size(self.base, MIN, zoom, screen);
        (self.zoom, self.shown) = (zoom, shown);
        Some((shown, min))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn files_dir(app: &AppHandle) -> PathBuf {
    state(app).paths.data_dir.join(external::FOLDER)
}

pub fn init(app: &AppHandle) {
    app.manage(CompareState::default());
    // Files written for a diff program during the last run (Ditto removes them when it exits).
    let removed = external::remove_files(&files_dir(app), None);
    if removed > 0 {
        log::debug!("removed {removed} compare file(s) of the last run");
    }
    // "Interface size" zooms every window, and the language is that of every window: the
    // compare window follows both while it is open.
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| {
        follow_zoom(&handle);
        retitle(&handle);
    });
}

/// The title of the compare window in the language of the options. (What the window shows
/// follows the language by itself: compare.js.)
fn retitle(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.set_title(crate::i18n::translator(app).t("Ditto-RS Compare"));
    }
}

/// The clip `id` for a comparison, as the `side` ("left" or "right") clip: its summary and its
/// text, or what to tell the user, in the user's language. Like Ditto, only text is compared.
fn text_clip(tr: &Translator, store: &Store, id: i64, side: &str) -> CmdResult<(ClipSummary, String)> {
    // A sentence of its own for each side, so that each can be translated as a whole.
    let left = side == "left";
    let gone = |_| tr.t(if left { "The left clip no longer exists." } else { "The right clip no longer exists." }).to_string();
    let summary = store.summary(id).map_err(gone)?;
    let content = store.content(id).map_err(gone)?;
    match external::text_of(&content) {
        Some(text) => Ok((summary, text.to_string())),
        None => {
            let title = summary.description.lines().find(|line| !line.trim().is_empty()).unwrap_or("").trim();
            let title = ditto_core::text::truncate_chars(title, 40);
            Err(tr.t_with(
                if left { "Only text can be compared: the left clip (“{title}”) has no text." } else { "Only text can be compared: the right clip (“{title}”) has no text." },
                &[("title", &title)],
            ))
        }
    }
}

/// Where a comparison went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    /// The compare window.
    Window,
    /// The diff application of the options.
    Program,
}

/// Ditto "Compare": compare the text of clip `left_id` with that of clip `right_id`.
///
/// Async, so that it runs off the main thread: creating a window from the main thread can
/// deadlock on Windows.
#[tauri::command(rename_all = "snake_case")]
pub async fn compare_clips(app: AppHandle, left_id: i64, right_id: i64) -> CmdResult<Shown> {
    let st = state(&app);
    let settings = st.settings();
    let tr = Translator::new(&settings.language);
    let ((_, left), (_, right)) = {
        let store = st.store();
        (text_clip(&tr, &store, left_id, "left")?, text_clip(&tr, &store, right_id, "right")?)
    };
    let shown = if settings.compare.built_in() {
        *lock(&app.state::<CompareState>().clips) = Some((left_id, right_id));
        open_window(&app)?;
        Shown::Window
    } else {
        let started = external::start(&settings.compare, &files_dir(&app), (left_id, &left), (right_id, &right)).map_err(|e| e.translated(&crate::i18n::now()))?;
        log::info!("comparing clips {left_id} and {right_id} with {:?} {:?}", started.command.program, started.command.args);
        // Wait for the program in the background, or it stays behind as a defunct process
        // when it ends.
        let mut child = started.child;
        let waiting = std::thread::Builder::new().name("diff-program".into()).spawn(move || {
            let _ = child.wait();
        });
        if let Err(e) = waiting {
            log::warn!("could not wait for the diff application: {e}");
        }
        Shown::Program
    };
    // Ditto hides the quick-paste window for a comparison, unless it is kept open.
    if !settings.keep_open_on_blur {
        popup::hide(&app);
    }
    Ok(shown)
}

fn open_window(app: &AppHandle) -> CmdResult<()> {
    let compare = app.state::<CompareState>();
    let _opening = lock(&compare.opening);
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        // It is showing an earlier comparison: have it fetch this one.
        let _ = app.emit(EVENT_COMPARE_CHANGED, ());
        return Ok(());
    }
    let zoom = popup::zoom_factor(&state(app).settings());
    // Larger at a larger interface size, but never larger than the screen (less its title bar).
    let screen = app.primary_monitor().ok().flatten().as_ref().map(popup::screen_of).map(|(w, h)| (w, h - 40.0));
    let (layout, (width, height), (min_width, min_height)) = Layout::new(zoom, screen);
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("compare.html".into()))
        .title(crate::i18n::translator(app).t("Ditto-RS Compare"))
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .center()
        .focused(true)
        .build()
        .map_err(|e| crate::i18n::translator(app).t_with("Could not open the compare window: {error}", &[("error", &e)]))?;
    popup::apply_zoom(&window, zoom);
    *lock(&compare.layout) = Some(layout);
    let _ = window.set_focus();
    Ok(())
}

/// The options were saved or "Interface size" was changed: zoom the compare window like the
/// other windows and resize it to match, so that a larger interface shows as much as before
/// (what `popup::zoom_changed` does for the quick-paste and options windows).
fn follow_zoom(app: &AppHandle) {
    let Some(window) = app.get_webview_window(WINDOW) else { return };
    let zoom = popup::zoom_factor(&state(app).settings());
    let monitor = window.current_monitor().ok().flatten();
    let inner = popup::logical_inner_size(&window);
    // The title bar and borders around the page, which do not zoom.
    let frame = match (inner, window.outer_size(), window.scale_factor()) {
        (Some(inner), Ok(outer), Ok(scale)) => {
            let outer = outer.to_logical::<f64>(scale);
            (outer.width - inner.0, outer.height - inner.1)
        }
        _ => (0.0, 0.0),
    };
    let screen = monitor.as_ref().map(popup::screen_of).map(|(w, h)| (w - frame.0, h - frame.1));
    let rescaled = lock(&app.state::<CompareState>().layout).as_mut().and_then(|layout| layout.rescale(zoom, inner, screen));
    let Some((size, min)) = rescaled else { return };
    popup::apply_zoom(&window, zoom);
    let _ = window.set_min_size(Some(LogicalSize::new(min.0, min.1)));
    let _ = window.set_size(LogicalSize::new(size.0, size.1));
    if let Some(monitor) = &monitor {
        popup::keep_on_screen(&window, monitor, (size.0 + frame.0, size.1 + frame.1));
    }
}

/// What the compare window draws: the two clips and how their texts differ.
#[derive(Debug, Serialize)]
pub struct CompareView {
    left: ClipSummary,
    right: ClipSummary,
    diff: Comparison,
}

fn view(store: impl FnOnce() -> CmdResult<((ClipSummary, String), (ClipSummary, String))>) -> CmdResult<CompareView> {
    // The history is only locked while the two texts are fetched, not during the comparison.
    let ((left, left_text), (right, right_text)) = store()?;
    Ok(CompareView { left, right, diff: diff::compare(&left_text, &right_text) })
}

/// The comparison the compare window is to show. Async: comparing two long clips takes a
/// moment, which must not hold up the main thread.
#[tauri::command(rename_all = "snake_case")]
pub async fn compare_result(app: AppHandle) -> CmdResult<CompareView> {
    let tr = crate::i18n::translator(&app);
    let Some((left_id, right_id)) = *lock(&app.state::<CompareState>().clips) else {
        return Err(tr.t("No clips have been chosen to compare.").into());
    };
    view(|| {
        let st = state(&app);
        let store = st.store();
        Ok((text_clip(&tr, &store, left_id, "left")?, text_clip(&tr, &store, right_id, "right")?))
    })
}

/// Esc in the compare window.
#[tauri::command(rename_all = "snake_case")]
pub fn compare_close(app: AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.close();
    }
}

/// The "Browse…" button beside "Diff application path" in the options (Ditto: the "..."
/// button, a file dialog titled "Diff Application").
#[tauri::command(rename_all = "snake_case")]
pub async fn compare_pick_diff_app(app: AppHandle) -> CmdResult<Option<String>> {
    let tr = crate::i18n::translator(&app);
    let mut dialog = app.dialog().file().set_title(tr.t("Diff Application"));
    if cfg!(windows) {
        dialog = dialog.add_filter(tr.t("Diff Applications"), &["exe"]);
    }
    let Some(path) = dialog.blocking_pick_file() else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

#[cfg(test)]
mod tests {
    use ditto_core::store::AddOptions;
    use ditto_core::{ClipContent, formats};

    use super::*;

    fn add(store: &mut Store, content: ClipContent) -> i64 {
        store.add_clip(&content, &AddOptions::default()).unwrap().id()
    }

    #[test]
    fn only_clips_with_text_can_be_compared() {
        let tr = Translator::new("en");
        let mut store = Store::open_in_memory().unwrap();
        let text = add(&mut store, ClipContent::from_text("some text\nmore"));
        let picture = add(&mut store, ClipContent::from_png(vec![0x89, b'P', b'N', b'G', 1, 2, 3]));
        let files = add(&mut store, ClipContent::from_files(&["/Users/alex/Documents/A very long file name that goes on and on.pdf".into()]));
        let html_only = add(&mut store, ClipContent::new().with(formats::HTML, b"<p>Rich <b>text</b></p>".to_vec()));

        let (summary, body) = text_clip(&tr, &store, text, "left").unwrap();
        assert_eq!((summary.id, body.as_str()), (text, "some text\nmore"));

        assert_eq!(text_clip(&tr, &store, picture, "right").unwrap_err(), "Only text can be compared: the right clip (“Image”) has no text.");
        assert_eq!(
            text_clip(&tr, &store, files, "left").unwrap_err(),
            "Only text can be compared: the left clip (“/Users/alex/Documents/A very long file n”) has no text."
        );
        // Ditto compares the text formats only, not text made of HTML.
        assert_eq!(text_clip(&tr, &store, html_only, "left").unwrap_err(), "Only text can be compared: the left clip (“Rich text”) has no text.");
        assert_eq!(text_clip(&tr, &store, 4242, "right").unwrap_err(), "The right clip no longer exists.");
        store.delete_clips(&[text]).unwrap();
        assert_eq!(text_clip(&tr, &store, text, "left").unwrap_err(), "The left clip no longer exists.");
    }

    #[test]
    fn the_window_keeps_its_size_through_changes_of_the_interface_size() {
        let screen = Some((1512.0, 904.0));
        let (mut layout, size, min) = Layout::new(1.0, screen);
        assert_eq!((size, min), ((980.0, 680.0), (420.0, 300.0)));
        // Larger: scaled with the interface, but never beyond the screen.
        assert_eq!(layout.rescale(2.0, Some(size), screen), Some(((1512.0, 904.0), (840.0, 600.0))));
        assert_eq!(layout.rescale(2.0, Some((1512.0, 904.0)), screen), None, "the same interface size again");
        assert_eq!(layout.rescale(3.0, Some((1512.0, 904.0)), screen), Some(((1512.0, 904.0), (1260.0, 900.0))));
        // Back to 100 %: the window there was, not the cut-down one scaled back.
        assert_eq!(layout.rescale(1.0, Some((1512.0, 904.0)), screen), Some(((980.0, 680.0), (420.0, 300.0))));
        assert_eq!(layout.rescale(0.75, Some((980.0, 680.0)), screen), Some(((735.0, 510.0), (315.0, 225.0))));
        // Resized by hand at 75 % to 600 × 450, which is 800 × 600 at 100 %.
        assert_eq!(layout.rescale(1.5, Some((600.0, 450.0)), screen), Some(((1200.0, 900.0), (630.0, 450.0))));
        assert_eq!(layout.base, (800.0, 600.0));
        // Rounding by the window system is not a resize, and neither is a size that cannot be read.
        assert_eq!(layout.rescale(1.0, Some((1201.0, 899.0)), screen), Some(((800.0, 600.0), (420.0, 300.0))));
        assert_eq!(layout.rescale(1.25, None, screen), Some(((1000.0, 750.0), (525.0, 375.0))));
        assert_eq!(layout, Layout { zoom: 1.25, base: (800.0, 600.0), shown: (1000.0, 750.0) });

        // Opened at 300 % on a small screen: as large as the screen allows.
        let (layout, size, min) = Layout::new(3.0, Some((1280.0, 680.0)));
        assert_eq!((size, min, layout.base), ((1280.0, 680.0), (1260.0, 680.0), (980.0, 680.0)));
        // No screen to ask about: nothing is cut down.
        assert_eq!(Layout::new(2.0, None).1, (1960.0, 1360.0));
    }

    #[test]
    fn the_window_gets_both_clips_and_their_differences() {
        let tr = Translator::new("en");
        let mut store = Store::open_in_memory().unwrap();
        let left = add(&mut store, ClipContent::from_text("one\ntwo\nthree\n"));
        let right = add(&mut store, ClipContent::from_text("one\n2\nthree\n"));
        let shown = view(|| Ok((text_clip(&tr, &store, left, "left")?, text_clip(&tr, &store, right, "right")?))).unwrap();
        assert_eq!((shown.left.id, shown.right.id), (left, right));
        assert_eq!((shown.diff.summary.changed, shown.diff.summary.unchanged), (1, 2));
        let json = serde_json::to_value(&shown).unwrap();
        assert_eq!(json["left"]["description"], "one\ntwo\nthree\n");
        assert_eq!(json["diff"]["blocks"][1]["kind"], "change");
        assert_eq!(json["diff"]["summary"]["differences"], 1);

        // A clip that lost its text meanwhile: the reason reaches the window.
        let picture = add(&mut store, ClipContent::from_png(vec![0x89, b'P', b'N', b'G', 1, 2, 3]));
        let error = view(|| Ok((text_clip(&tr, &store, left, "left")?, text_clip(&tr, &store, picture, "right")?))).unwrap_err();
        assert!(error.starts_with("Only text can be compared: the right clip"), "{error}");
        assert_eq!(serde_json::to_string(&[Shown::Window, Shown::Program]).unwrap(), r#"["window","program"]"#);
    }
}
