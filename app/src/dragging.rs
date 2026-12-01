//! Dragging clips out of the quick-paste window (Ditto: `CQPasteWnd::OnBegindrag` and
//! `CProcessPaste::DoDrag`). What is offered is in `ditto_core::clip_tools::drag`, and how a drag is
//! done on a system in `ditto_platform::drag`. This is what connects them to the history and the
//! window.
//!
//! The window says that a clip is dragged, and the drag is begun from here: not from within the
//! window's own event, because on Windows it goes on until it is over.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ditto_core::clip_tools::drag::{self, Offer};
use ditto_core::i18n::mark;
use ditto_core::model::{ClipContent, formats};
use ditto_core::net::received::Folder;
use ditto_core::net::remote;
use ditto_core::settings::Settings;
use ditto_platform::drag::{BUTTON_IS_UP, Drag, Source};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::clip_tools;
use crate::popup::{self, POPUP};
use crate::state::{emit_clips_changed, state};

/// Tells the window that a drag is over.
pub const EVENT_DRAG_ENDED: &str = "clips-drag-ended";

/// How long the pointer may be outside the window before it goes (Ditto: `TIMER_DRAG_HIDE_WINDOW`).
const LOOK_EVERY: Duration = Duration::from_millis(500);

const ELSEWHERE: &str = mark("Files that are on another computer cannot be dragged. They are fetched when the clip is pasted.");
const NOTHING: &str = mark("There is nothing in the selected clips that can be dragged.");

/// A drag is going on: the window stays, whatever has the focus.
static ON: AtomicBool = AtomicBool::new(false);

pub fn is_on() -> bool {
    ON.load(Ordering::SeqCst)
}

// ---- what is dragged -----------------------------------------------------------------------------

/// The clips of a drag, in the order of the list.
struct Clips {
    contents: Vec<ClipContent>,
    /// They are made into files when they are asked for, and are none themselves.
    make_files: bool,
    /// What is handed over, and the paths of the files. Both once they have been asked for.
    joined: Option<ClipContent>,
    files: Option<Vec<String>>,
}

/// How many files clips can be dropped as.
fn count_files(contents: &[ClipContent], stored: &[Vec<String>], offer: &Offer) -> usize {
    if offer.make_files {
        drag::count_files(stored)
    } else if offer.has_files() {
        // Each is what it is as a file, whether it is there or kept in the history.
        contents.iter().map(|content| Some(content.kept_files().len()).filter(|&kept| kept > 0).unwrap_or_else(|| content.files().len())).sum()
    } else {
        0
    }
}

impl Clips {
    /// What is offered of these clips, how many files that can be, and the clips. The error is
    /// what to tell the user.
    fn new(contents: Vec<ClipContent>, files_only: bool, file_drop: bool, text_is_text: bool) -> Result<(Offer, usize, Clips), &'static str> {
        let stored: Vec<Vec<String>> = contents.iter().map(|content| content.format_names().iter().map(|name| name.to_string()).collect()).collect();
        let offer = drag::offer(&stored, files_only, file_drop);
        let offer = if text_is_text { offer.text_is_text() } else { offer };
        if offer.is_empty() {
            let elsewhere = stored.iter().any(|names| names.iter().any(|name| name == remote::FORMAT));
            return Err(if elsewhere { ELSEWHERE } else { NOTHING });
        }
        let files = count_files(&contents, &stored, &offer);
        let clips = Clips { contents, make_files: offer.make_files, joined: None, files: None };
        Ok((offer, files, clips))
    }

    /// One format of what is dragged.
    fn data(&mut self, format: &str, settings: &Settings) -> Option<Vec<u8>> {
        let contents = &self.contents;
        let joined = self.joined.get_or_insert_with(|| drag::content(contents.clone(), settings));
        joined.get(format).map(<[u8]>::to_vec)
    }

    /// The files of the drag: those that the clips are, or those that are made of them inside `root`.
    fn files(&mut self, root: &Path, name: Option<&str>, number: &mut u32, settings: &Settings) -> &[String] {
        if self.files.is_none() {
            self.files = Some(if self.make_files { self.made(root, name, number) } else { self.listed(root, settings) });
        }
        self.files.as_deref().unwrap_or_default()
    }

    fn made(&self, root: &Path, name: Option<&str>, number: &mut u32) -> Vec<String> {
        match Folder::create(root) {
            Ok(mut folder) => {
                drag::make_files(&mut folder, &self.contents, name, number);
                folder.keep().1.iter().map(|path| path.to_string_lossy().into_owned()).collect()
            }
            Err(e) => {
                log::warn!("could not make a folder for the files of a drag: {e}");
                Vec::new()
            }
        }
    }

    fn listed(&mut self, root: &Path, settings: &Settings) -> Vec<String> {
        clip_tools::put_back(&mut self.contents, root);
        let lists = self.contents.iter().map(|content| ClipContent::from_files(&content.files())).collect();
        drag::content(lists, settings).files()
    }
}

// ---- the drag ----------------------------------------------------------------------------------------

struct Dragged {
    app: AppHandle,
    ids: Vec<i64>,
    from_group: bool,
    clips: Clips,
    looked: Instant,
    /// The window has gone, because the pointer had left it.
    hidden: bool,
}

/// Whether a point is inside a window, both as the window system counts.
fn is_inside(point: (f64, f64), position: (i32, i32), size: (u32, u32)) -> bool {
    let (x, y) = (point.0 - f64::from(position.0), point.1 - f64::from(position.1));
    x >= 0.0 && y >= 0.0 && x < f64::from(size.0) && y < f64::from(size.1)
}

/// Whether the pointer is over the window, or it is not known where it is.
fn pointer_is_inside(app: &AppHandle, window: &WebviewWindow) -> bool {
    match (app.cursor_position(), window.outer_position(), window.outer_size()) {
        (Ok(pointer), Ok(position), Ok(size)) => is_inside((pointer.x, pointer.y), (position.x, position.y), (size.width, size.height)),
        _ => true,
    }
}

impl Source for Dragged {
    fn data(&mut self, format: &str) -> Option<Vec<u8>> {
        let settings = state(&self.app).settings();
        if format != formats::FILES {
            return self.clips.data(format, &settings);
        }
        let root = clip_tools::root()?;
        let name = clip_tools::drag_name();
        let before = state(&self.app).store().drag_number().unwrap_or(1);
        let mut number = before;
        let files = self.clips.files(root, name.as_deref(), &mut number, &settings);
        let data = (!files.is_empty()).then(|| files.join("\n").into_bytes());
        if number != before {
            if let Err(e) = state(&self.app).store().set_drag_number(number) {
                log::warn!("could not remember the number of the next dragged file: {e}");
            }
        }
        data
    }

    fn moved(&mut self) {
        if self.hidden || self.looked.elapsed() < LOOK_EVERY || !can_hide() {
            return;
        }
        self.looked = Instant::now();
        let Some(window) = self.app.get_webview_window(POPUP) else { return };
        if !pointer_is_inside(&self.app, &window) {
            self.hidden = true;
            popup::hide(&self.app);
        }
    }

    fn ended(&mut self, dropped: bool) {
        log::debug!("the drag of the clips {:?} is over; dropped: {dropped}", self.ids);
        let st = state(&self.app);
        let settings = st.settings();
        if dropped {
            let marked = st.store().mark_pasted(&self.ids, settings.move_to_top_on_paste, self.from_group);
            if let Err(e) = marked {
                log::warn!("could not update the clips {:?}: {e}", self.ids);
            }
            emit_clips_changed(&self.app);
        }
        over(&self.app);
        if let Some(window) = self.app.get_webview_window(POPUP) {
            if settings.keep_open_on_blur {
                crate::window_look::bring_back(&self.app, &window);
            } else if !window.is_focused().unwrap_or(true) && !crate::viewer::has_the_focus(&self.app) {
                // It lost the focus while that did not count.
                popup::hide(&self.app);
            }
        }
    }
}

/// Whether the window can go while a clip is dragged out of it. Under Wayland that would end the
/// drag, because it is the window's.
fn can_hide() -> bool {
    !(cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()))
}

/// No drag is going on any more.
fn over(app: &AppHandle) {
    ON.store(false, Ordering::SeqCst);
    let _ = app.emit_to(POPUP, EVENT_DRAG_ENDED, ());
}

#[cfg(target_os = "macos")]
fn start(window: &WebviewWindow, drag: Drag) -> Result<(), String> {
    let handle = window.ns_window().map_err(|e| e.to_string())?;
    // SAFETY: the window is there.
    unsafe { ditto_platform::drag::start(handle, drag) }.map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
fn start(window: &WebviewWindow, drag: Drag) -> Result<(), String> {
    let handle = window.hwnd().map_err(|e| e.to_string())?;
    // SAFETY: the window is there.
    unsafe { ditto_platform::drag::start(handle.0, drag) }.map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
fn start(window: &WebviewWindow, drag: Drag) -> Result<(), String> {
    use gtk::glib::object::ObjectType;

    let handle = window.gtk_window().map_err(|e| e.to_string())?;
    // SAFETY: the window is there.
    unsafe { ditto_platform::drag::start(handle.as_ptr().cast(), drag) }.map_err(|e| e.to_string())
}

/// Begin the drag. On the main thread, where the mouse is.
fn begin(app: &AppHandle, offer: Offer, files: usize, dragged: Dragged) {
    let Some(window) = app.get_webview_window(POPUP).filter(|_| !ON.swap(true, Ordering::SeqCst)) else { return };
    log::debug!("dragging the clips {:?}: {offer:?}, as files: {files}", dragged.ids);
    if let Err(e) = start(&window, Drag { formats: offer.formats, files, source: Box::new(dragged) }) {
        over(app);
        if !e.ends_with(BUTTON_IS_UP) {
            log::warn!("could not drag the clips: {e}");
        }
    }
}

/// Clips are being dragged in the window: `ids` in the order of the list, `files_only` with Ctrl
/// held down, `from_group` out of the list of a group.
///
/// Async, so that the clips are read off the main thread. The drag is begun there.
#[tauri::command(rename_all = "snake_case")]
pub async fn drag_clips(app: AppHandle, ids: Vec<i64>, files_only: bool, from_group: bool) -> Result<(), String> {
    let st = state(&app);
    let settings = st.settings();
    let contents: Vec<ClipContent> = {
        let store = st.store();
        ids.iter().filter_map(|&id| store.content(id).ok()).collect()
    };
    let tr = crate::i18n::translator(&app);
    let file_drop = settings.clip_tools.file_drop_on_drag;
    let (offer, files, clips) = Clips::new(contents, files_only, file_drop, cfg!(target_os = "macos")).map_err(|why| tr.t(why).to_string())?;
    let dragged = Dragged { app: app.clone(), ids, from_group, clips, looked: Instant::now(), hidden: false };
    let handle = app.clone();
    app.run_on_main_thread(move || begin(&handle, offer, files, dragged)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use ditto_core::clip_tools::file_contents::KeptFile;

    use super::*;

    const PNG: &[u8] = b"\x89PNG not really";

    fn text(text: &str) -> ClipContent {
        ClipContent::from_text(text)
    }

    fn kept(names: &[&str]) -> ClipContent {
        let paths: Vec<String> = names.iter().map(|name| format!("/gone/{name}")).collect();
        let mut content = ClipContent::from_files(&paths);
        let files: Vec<KeptFile> = paths.iter().map(|path| KeptFile::new(path, path.as_bytes().to_vec())).collect();
        content.add_kept_files(&files);
        content
    }

    fn made(contents: Vec<ClipContent>, files_only: bool) -> (Offer, usize, Clips) {
        Clips::new(contents, files_only, true, false).unwrap()
    }

    /// The files of a drag, as their names and what is in them.
    fn files_of(clips: &mut Clips, root: &Path, name: Option<&str>, number: &mut u32) -> Vec<(String, Vec<u8>)> {
        let files = clips.files(root, name, number, &Settings::default());
        files.iter().map(|path| (Path::new(path).file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(path).unwrap_or_default())).collect()
    }

    #[test]
    fn a_format_is_handed_over_as_it_is() {
        let rich = text("hi").with(formats::HTML, b"<b>hi</b>".to_vec()).with("com.example.note", vec![1, 2]);
        let (offer, files, mut clips) = made(vec![rich], false);
        assert_eq!((offer.formats, files), (vec!["com.example.note".to_string(), "html".into(), "text".into()], 1));
        let settings = Settings::default();
        assert_eq!(clips.data("html", &settings), Some(b"<b>hi</b>".to_vec()));
        assert_eq!(clips.data("com.example.note", &settings), Some(vec![1, 2]));
        assert_eq!(clips.data("png", &settings), None);
        // Several are what a paste of them is.
        let (_, _, mut clips) = made(vec![text("new"), text("old")], false);
        let settings = Settings { multi_paste_separator: " ".into(), ..Default::default() };
        assert_eq!(clips.data("text", &settings), Some(b"old new".to_vec()));
    }

    #[test]
    fn a_mac_drops_text_as_text() {
        let on_a_mac = |contents: Vec<ClipContent>, files_only: bool| Clips::new(contents, files_only, true, true).map(|(offer, files, _)| (offer.formats, offer.make_files, files)).unwrap();
        assert_eq!(on_a_mac(vec![text("hi")], false), (vec!["text".to_string()], false, 0));
        assert_eq!(on_a_mac(vec![text("hi")], true), (vec![], true, 1));
        assert_eq!(on_a_mac(vec![ClipContent::from_png(PNG.to_vec())], false), (vec!["png".to_string()], true, 1));
        assert_eq!(on_a_mac(vec![ClipContent::from_files(&["/tmp/a".into()])], false), (vec!["files".to_string()], false, 1));
    }

    #[test]
    fn files_are_made_once_and_only_when_they_are_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(drag::FOLDER);
        let mut number = 4;
        let (offer, files, mut clips) = made(vec![text("one"), ClipContent::from_png(PNG.to_vec())], false);
        assert!(offer.make_files && !root.exists());
        assert_eq!(files, 2);
        let first = files_of(&mut clips, &root, None, &mut number);
        assert_eq!(first.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["text_4.txt", "image_5.png"]);
        assert_eq!((first[1].1.as_slice(), number), (PNG, 6));
        assert_eq!(files_of(&mut clips, &root, Some("again"), &mut number), first);
        assert_eq!((number, std::fs::read_dir(&root).unwrap().count()), (6, 1));
        // With Ctrl nothing but files, under a name that was given.
        let (offer, files, mut clips) = made(vec![text("one")], true);
        assert_eq!((offer.formats.len(), files), (0, 1));
        assert_eq!(files_of(&mut clips, &root, Some("notes"), &mut number)[0].0, "notes.txt");
        // Where no folder can be made there are no files.
        let (_, _, mut clips) = made(vec![text("one")], false);
        let file = dir.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(clips.files(&file, None, &mut number, &Settings::default()).is_empty());
    }

    #[test]
    fn files_are_dropped_as_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(drag::FOLDER);
        let mut number = 1;
        let list = ClipContent::from_files(&["/tmp/a".into(), "/tmp/b".into()]);
        let (offer, files, mut clips) = made(vec![list.clone()], false);
        assert_eq!((offer.make_files, files), (false, 2));
        let dropped = |clips: &mut Clips, number: &mut u32| clips.files(&root, None, number, &Settings::default()).to_vec();
        assert_eq!(dropped(&mut clips, &mut number), ["/tmp/a", "/tmp/b"]);
        assert_eq!((number, root.exists()), (1, false), "nothing was made");
        // Those of several clips together, in the order they would be pasted in.
        let (_, files, mut clips) = made(vec![ClipContent::from_files(&["/tmp/c".into()]), list], false);
        assert_eq!((files, dropped(&mut clips, &mut number)), (3, vec!["/tmp/a".to_string(), "/tmp/b".into(), "/tmp/c".into()]));
    }

    #[test]
    fn files_that_are_kept_in_the_history_are_there_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(drag::FOLDER);
        let mut number = 1;
        let (offer, files, mut clips) = made(vec![kept(&["a.txt", "b.txt"])], false);
        assert_eq!((offer.formats, offer.make_files, files), (vec!["files".to_string()], false, 2));
        let dropped = files_of(&mut clips, &root, Some("not for these"), &mut number);
        assert_eq!(dropped, [("a.txt".to_string(), b"/gone/a.txt".to_vec()), ("b.txt".to_string(), b"/gone/b.txt".to_vec())]);
        // Also together with files that are where they were.
        let (_, files, mut clips) = made(vec![kept(&["c.txt"]), ClipContent::from_files(&["/tmp/x".into()])], true);
        let names: Vec<String> = files_of(&mut clips, &root, None, &mut number).into_iter().map(|(name, _)| name).collect();
        assert_eq!((files, names, number), (2, vec!["x".to_string(), "c.txt".into()], 1));
    }

    #[test]
    fn what_cannot_be_dragged_is_said() {
        let elsewhere = || ClipContent::new().with(remote::FORMAT, b"OFFICE\n10.0.0.1\n/tmp/a".to_vec());
        let why = |contents: Vec<ClipContent>, files_only: bool| Clips::new(contents, files_only, true, false).map(|_| ()).unwrap_err();
        assert_eq!(why(vec![elsewhere()], false), ELSEWHERE);
        assert_eq!(why(vec![ClipContent::new().with("com.example.note", vec![1])], true), NOTHING);
        assert_eq!(why(Vec::new(), false), NOTHING);
        // Beside text only the text is dragged.
        assert_eq!(made(vec![text("x"), elsewhere()], false).0.formats, ["text"]);
    }

    #[test]
    fn the_window_goes_when_the_pointer_has_left_it() {
        let inside = |x: f64, y: f64| is_inside((x, y), (100, -50), (420, 520));
        assert!(inside(100.0, -50.0) && inside(519.9, 469.9) && inside(300.0, 0.0));
        assert!(!inside(99.9, 0.0) && !inside(520.0, 0.0) && !inside(300.0, -50.1) && !inside(300.0, 470.0));
    }
}
