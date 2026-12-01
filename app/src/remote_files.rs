//! Pasting copied files that are on another computer: they are fetched first, and the paste goes
//! on when they are here (Ditto: `COleClipSource::OnRenderGlobalData`, which fetches them when
//! the program that is pasted into asks for them, and `CFileTransferProgressDlg`).
//!
//! Who is asked, and for what, is in `network/files.rs`. This is the rest: a thread that fetches,
//! one at a time, a small window that says how far it has got, and what happens afterwards.
//! Closing the window ends the fetch, whatever it is waiting for. A fetch that is over within a
//! moment shows no window at all.

use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ditto_core::i18n::{Translator, mark};
use ditto_core::model::ClipContent;
use ditto_core::net::received::KEEP_FOR;
use ditto_core::net::remote::{FORMAT, RemoteFiles};
use ditto_platform::focus::{self, ForeignWindow};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Listener, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::network::{self, EVENT_NETWORK_MESSAGE, FetchError, Notice, Stage, Watch};
use crate::paste::{self, PasteRequest};
use crate::popup;
use crate::state::{EVENT_SETTINGS_CHANGED, state};

pub const WINDOW: &str = "transfer";
/// How far the fetch has got: a [`View`] for the window.
pub const EVENT_VIEW: &str = "remote-files-view";

/// Window size at 100 % "Interface size", in logical pixels (width, height).
const SIZE: (f64, f64) = (430.0, 170.0);
const MIN: (f64, f64) = (300.0, 170.0);
/// A fetch that takes longer than this gets a window.
const SHOW_AFTER: Duration = Duration::from_millis(400);
/// The window is told of progress at most this often.
const TELL_EVERY: Duration = Duration::from_millis(80);
/// Where the system does not say which window is in front, a paste that had to wait longer than
/// this for its files is left to the user.
const PASTE_WITHIN: Duration = Duration::from_secs(5);
/// How often old files are looked for (Ditto: every six hours).
const SWEEP_EVERY: Duration = Duration::from_secs(15 * 60);

const BUSY: &str = mark("Other files are still being copied. Wait until that is done or cancel it.");
const ON_CLIPBOARD: &str = mark("The files are on the clipboard. Paste them where you want them.");

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---- what the window shows --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    #[default]
    Connecting,
    Requesting,
    Copying,
    /// Over, with something to say.
    Over,
}

/// What the window shows. The words around it are the window's (ui/transfer.js).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct View {
    phase: Phase,
    computer: String,
    address: String,
    /// "Copying File 1 of 3"
    number: usize,
    count: usize,
    /// "Copying report.pdf"
    file: String,
    done: u64,
    size: u64,
    /// How it ended, in the language of the interface, when the user has to know.
    message: String,
    /// The message says what went wrong.
    failed: bool,
}

impl View {
    fn of(remote: &RemoteFiles) -> View {
        View { computer: remote.computer.clone(), address: remote.address.to_string(), ..View::default() }
    }

    fn advance(&mut self, stage: Stage<'_>) {
        match stage {
            Stage::Connecting => self.phase = Phase::Connecting,
            Stage::Requesting => self.phase = Phase::Requesting,
            Stage::Copying(progress) => {
                self.phase = Phase::Copying;
                (self.number, self.count) = (progress.number, progress.count);
                (self.done, self.size) = (progress.done, progress.size);
                if self.file != progress.name {
                    self.file = progress.name.to_string();
                }
            }
        }
    }
}

/// Where a fetch's window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    NotYet,
    Yes,
    /// The fetch is over: it is too late to open one.
    TooLate,
}

/// One fetch: all the files of one paste.
pub struct Job {
    started: Instant,
    cancelled: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
    view: Mutex<View>,
    told: Mutex<Option<Instant>>,
    shown: Mutex<Shown>,
    tell: Box<dyn Fn(&View) + Send + Sync>,
}

impl Job {
    fn new(tell: impl Fn(&View) + Send + Sync + 'static) -> Job {
        Job {
            started: Instant::now(),
            cancelled: AtomicBool::new(false),
            socket: Mutex::new(None),
            view: Mutex::new(View::default()),
            told: Mutex::new(None),
            shown: Mutex::new(Shown::NotYet),
            tell: Box::new(tell),
        }
    }

    /// End it, whatever it is waiting for.
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(socket) = lock(&self.socket).as_ref() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    fn show(&self, view: View) {
        // Cancelled, the window is gone or the next one's.
        if self.cancelled() {
            return;
        }
        *lock(&self.view) = view.clone();
        *lock(&self.told) = None;
        (self.tell)(&view);
    }

    /// Whether the window is to hear of this now: every change of phase and every file, and
    /// otherwise now and then.
    fn is_due(&self, changed: bool) -> bool {
        let mut told = lock(&self.told);
        let due = changed || told.is_none_or(|at| at.elapsed() >= TELL_EVERY);
        if due {
            *told = Some(Instant::now());
        }
        due
    }
}

impl Watch for Job {
    fn stage(&self, stage: Stage<'_>) {
        if self.cancelled() {
            return;
        }
        let (view, changed) = {
            let mut view = lock(&self.view);
            let before = (view.phase, view.number);
            view.advance(stage);
            (view.clone(), (view.phase, view.number) != before || view.done == view.size)
        };
        if self.is_due(changed) {
            (self.tell)(&view);
        }
    }

    fn connected(&self, stream: &TcpStream) {
        *lock(&self.socket) = stream.try_clone().ok();
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

// ---- which pastes need files ----------------------------------------------------------------------------

/// The clips of a paste whose files have to be fetched, by their place in it. None when the paste
/// is of text, or when it is of clips that are not all copied files: several clips are then
/// pasted as text, as ever.
fn to_fetch(contents: &[ClipContent], req: &PasteRequest) -> Vec<(usize, RemoteFiles)> {
    let guid = req.special == Some(ditto_core::copy_paste::SpecialPaste::NewGuid);
    if req.plain_text || req.transform.is_some() || req.combine_images.is_some() || guid {
        return Vec::new();
    }
    if contents.len() > 1 && contents.iter().any(|content| content.listed_files().is_empty()) {
        return Vec::new();
    }
    contents.iter().enumerate().filter_map(|(at, content)| Some((at, content.remote_files()?))).collect()
}

/// Whether the paste can still go where it was meant to: the window that was in front then still
/// is, or ours (the one that shows the fetch). Nobody wants files in what they are typing by now.
fn still_there(target: Option<&ForeignWindow>, front: Option<&ForeignWindow>, took: Duration) -> bool {
    match (target, front) {
        (Some(target), Some(front)) => front.handle == target.handle || front.is_own_process(),
        _ => took < PASTE_WITHIN,
    }
}

// ---- the app's side -----------------------------------------------------------------------------------------

/// The fetch that is going on, as app state. There is one at a time, as in Ditto.
#[derive(Default)]
pub struct Transfers {
    running: Mutex<Option<Arc<Job>>>,
    /// The one the window shows, which may be over.
    shown: Mutex<Option<Arc<Job>>>,
    /// A copy buffer's paste is waiting for its files.
    buffer_waits: AtomicBool,
}

fn holds(slot: &Mutex<Option<Arc<Job>>>, job: &Arc<Job>) -> bool {
    lock(slot).as_ref().is_some_and(|held| Arc::ptr_eq(held, job))
}

impl Transfers {
    /// Make this the fetch that is going on, unless there is one. One that was cancelled is none:
    /// it may still wait until a name has been looked up, but brings nothing any more.
    fn begin(&self, job: &Arc<Job>) -> bool {
        let mut running = lock(&self.running);
        if running.as_ref().is_some_and(|running| !running.cancelled()) {
            return false;
        }
        *running = Some(Arc::clone(job));
        *lock(&self.shown) = Some(Arc::clone(job));
        true
    }

    /// There is room for the next fetch. (It may have begun already, if this one was cancelled.)
    fn end(&self, job: &Arc<Job>) {
        if holds(&self.running, job) {
            *lock(&self.running) = None;
        }
    }

    /// Whether the window is this fetch's, and not that of one that began later.
    fn shows(&self, job: &Arc<Job>) -> bool {
        holds(&self.shown, job)
    }
}

pub fn init(app: &AppHandle) {
    app.manage(Transfers::default());
    // What the last run left behind.
    sweep(app, None);
    // "Interface size" zooms every window.
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| {
        if let Some(window) = handle.get_webview_window(WINDOW) {
            popup::apply_zoom(&window, popup::zoom_factor(&state(&handle).settings()));
        }
    });
    let handle = app.clone();
    let spawned = std::thread::Builder::new().name("received-files".into()).spawn(move || loop {
        std::thread::sleep(SWEEP_EVERY);
        sweep(&handle, Some(KEEP_FOR));
    });
    if let Err(e) = spawned {
        log::warn!("old received files are not removed: {e}");
    }
}

fn sweep(app: &AppHandle, older_than: Option<Duration>) {
    if let Ok(node) = network::node(app) {
        node.sweep_received(older_than);
    }
}

fn running(app: &AppHandle) -> Option<Arc<Job>> {
    app.try_state::<Transfers>().and_then(|transfers| lock(&transfers.running).clone())
}

/// Ditto-RS is closing: the fetch ends and received files go, as in Ditto (`ExitInstance`).
pub fn on_run_event(app: &AppHandle, event: &RunEvent) {
    if !matches!(event, RunEvent::Exit) {
        return;
    }
    if let Some(job) = running(app) {
        job.cancel();
    }
    sweep(app, None);
}

/// Start a fetch, unless there is one.
fn begin(app: &AppHandle) -> Result<Arc<Job>, String> {
    let tr = crate::i18n::translator(app);
    if let Some(refusal) = network::node(app)?.fetch_refusal() {
        return Err(refusal);
    }
    let Some(transfers) = app.try_state::<Transfers>() else { return Err(tr.t("Ditto-RS is closing.").into()) };
    let handle = app.clone();
    let job = Arc::new(Job::new(move |view| {
        let _ = handle.emit(EVENT_VIEW, view);
    }));
    if transfers.begin(&job) { Ok(job) } else { Err(tr.t(BUSY).into()) }
}

/// The fetch is over: there is room for the next one, and its window goes, unless there is
/// something to say. That stays until it is read; the next fetch may begin all the same.
fn end(app: &AppHandle, job: &Arc<Job>, word: Option<(String, bool)>) {
    let Some(transfers) = app.try_state::<Transfers>() else { return };
    if let Some((message, failed)) = word.filter(|_| !job.cancelled()) {
        let view = View { phase: Phase::Over, message, failed, ..lock(&job.view).clone() };
        job.show(view);
        show_window(app, job);
        *lock(&job.shown) = Shown::TooLate;
    } else {
        *lock(&job.shown) = Shown::TooLate;
        // Also one that an earlier fetch has left open.
        if transfers.shows(job) {
            close_window(app);
        }
    }
    transfers.end(job);
}

/// Fetch the files of these clips and put them in their place. Blocks until that is done.
fn fetch_all(app: &AppHandle, job: &Arc<Job>, wanted: &[(usize, RemoteFiles)], contents: &mut [ClipContent]) -> Result<usize, FetchError> {
    let node = network::node(app).map_err(FetchError::Failed)?;
    {
        let (app, job) = (app.clone(), Arc::clone(job));
        std::thread::spawn(move || {
            std::thread::sleep(SHOW_AFTER);
            show_window(&app, &job);
        });
    }
    let mut missing = 0;
    node.new_fetch();
    for (at, remote) in wanted {
        job.show(View::of(remote));
        let fetched = node.fetch_files(remote, job.as_ref())?;
        missing += fetched.missing;
        // As in Ditto, such a clip is pasted as its files and nothing else.
        contents[*at] = ClipContent::from_files(&fetched.files);
        node.fetched_for_clipboard(&contents[*at]);
    }
    Ok(missing)
}

/// What to tell the user about a fetch that ended like this, and whether that is a failure.
fn last_word(tr: &Translator, outcome: &Result<usize, FetchError>) -> Option<(String, bool)> {
    match outcome {
        Ok(0) | Err(FetchError::Cancelled) => None,
        Ok(missing) => Some((tr.tn("{count} file of the clip was left out: it is a folder or no longer there.", "{count} files of the clip were left out: they are folders or no longer there.", *missing as u64, &[]), false)),
        Err(FetchError::Failed(why)) => Some((why.clone(), true)),
    }
}

/// Whether a paste needs files of another computer. Then they are fetched in the background, the
/// paste goes on when they are here, and there is nothing more to do for now. An error means that
/// nothing was begun.
pub fn fetch_first(app: &AppHandle, req: &PasteRequest) -> Result<bool, String> {
    let st = state(app);
    let mut contents: Vec<ClipContent> = {
        let store = st.store();
        // Nearly every paste is none of this: that is seen without loading what is pasted.
        if !req.ids.iter().any(|&id| store.summary(id).is_ok_and(|clip| clip.formats.iter().any(|format| format == FORMAT))) {
            return Ok(false);
        }
        req.ids.iter().filter_map(|&id| store.content(id).ok()).collect()
    };
    let wanted = to_fetch(&contents, req);
    if wanted.is_empty() {
        return Ok(false);
    }
    let job = begin(app)?;
    // The window the files are pasted into, and it gets the focus back: this may take a while.
    let target = if req.from_popup { st.lock_previous_window().clone() } else { focus::foreground_window().filter(|front| !front.is_own_process()) };
    if req.from_popup {
        crate::window_look::pasted(app);
        let target = target.clone();
        let _ = app.run_on_main_thread(move || {
            let activated = target.as_ref().is_some_and(focus::activate);
            log::debug!("gave focus back to {:?} while files are fetched: {activated}", target.as_ref().map(|t| &t.app_name));
        });
    }
    let (app_, job_, req) = (app.clone(), Arc::clone(&job), req.clone());
    let spawned = std::thread::Builder::new().name("remote-files".into()).spawn(move || {
        let (app, job) = (app_, job_);
        let outcome = fetch_all(&app, &job, &wanted, &mut contents);
        let word = last_word(&crate::i18n::translator(&app), &outcome);
        if outcome.is_ok() && !job.cancelled() {
            go_on(&app, &job, &req, contents, target, word);
        } else {
            end(&app, &job, word);
        }
    });
    if let Err(e) = spawned {
        end(app, &job, None);
        return Err(e.to_string());
    }
    Ok(true)
}

/// The files are here: the paste goes on like any other. `word` is what there is to say besides.
fn go_on(app: &AppHandle, job: &Arc<Job>, req: &PasteRequest, contents: Vec<ClipContent>, target: Option<ForeignWindow>, word: Option<(String, bool)>) {
    let settings = state(app).settings();
    let tr = Translator::new(&settings.language);
    let written = paste::combine(contents, &settings, req).and_then(|content| paste::put_on_clipboard(app, &settings, req, content));
    if let Err(e) = written {
        end(app, job, Some((e, true)));
    } else if !req.send_paste.unwrap_or(settings.paste_after_selection) {
        end(app, job, word);
        let _ = app.emit(EVENT_NETWORK_MESSAGE, &Notice { text: tr.t("Copied to the clipboard").into(), error: false });
    } else if still_there(target.as_ref(), focus::foreground_window().as_ref(), job.started.elapsed()) {
        // The window goes first, so that its going does not move the focus once more.
        end(app, job, word);
        paste::send_paste_to(app, target, settings.paste_delay_ms);
    } else {
        let left = word.map(|(word, _)| format!(" {word}")).unwrap_or_default();
        end(app, job, Some((format!("{}{left}", tr.t(ON_CLIPBOARD)), false)));
    }
}

/// The clip of a copy buffer, with its files here: what a buffer's paste works with. Blocks until
/// they are, which must not be on the main thread.
pub fn with_files_here(app: &AppHandle, content: ClipContent) -> Result<ClipContent, String> {
    let wanted = to_fetch(std::slice::from_ref(&content), &PasteRequest::default());
    if wanted.is_empty() {
        return Ok(content);
    }
    let job = begin(app)?;
    let front = focus::foreground_window();
    let mut contents = [content];
    buffer_waits(app, true);
    let outcome = fetch_all(app, &job, &wanted, &mut contents);
    buffer_waits(app, false);
    let tr = crate::i18n::translator(app);
    let moved_on = outcome.is_ok() && !still_there(front.as_ref(), focus::foreground_window().as_ref(), job.started.elapsed());
    let word = if moved_on { Some((tr.t("The files were not pasted, because another window is in front now.").to_string(), true)) } else { last_word(&tr, &outcome) };
    end(app, &job, word);
    match outcome {
        Ok(_) if !moved_on && !job.cancelled() => {
            let [content] = contents;
            Ok(content)
        }
        Err(FetchError::Failed(why)) => Err(why),
        _ => Err("the files were not fetched".into()),
    }
}

fn buffer_waits(app: &AppHandle, waits: bool) {
    if let Some(transfers) = app.try_state::<Transfers>() {
        transfers.buffer_waits.store(waits, Ordering::SeqCst);
    }
}

/// Whether a copy buffer's paste is waiting for its files. The buffers do one thing after the
/// other: hot keys pressed meanwhile would all go off when it is done, a Cut among them, in
/// whichever window is in front by then. So they are passed over.
pub fn copy_buffers_wait(app: &AppHandle) -> bool {
    app.try_state::<Transfers>().is_some_and(|transfers| transfers.buffer_waits.load(Ordering::SeqCst))
}

// ---- the window ------------------------------------------------------------------------------------------------

/// Open the window, unless the fetch is over or the window is there. Not on the main thread:
/// creating a window there can deadlock on Windows.
fn show_window(app: &AppHandle, job: &Arc<Job>) {
    let mut shown = lock(&job.shown);
    if *shown != Shown::NotYet || job.cancelled() {
        return;
    }
    *shown = Shown::Yes;
    if let Some(window) = app.get_webview_window(WINDOW) {
        // Left open by an earlier fetch that had something to say: it is this one's now.
        let _ = window.emit(EVENT_VIEW, lock(&job.view).clone());
        return;
    }
    let zoom = popup::zoom_factor(&state(app).settings());
    let screen = app.primary_monitor().ok().flatten().as_ref().map(popup::screen_of).map(|(w, h)| (w, h - 40.0));
    let ((width, height), (min_width, min_height)) = popup::scaled_size(SIZE, MIN, zoom, screen);
    // On top, as Ditto's is, but the keyboard stays where the user is typing.
    let built = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("transfer.html".into()))
        .title("Ditto-RS")
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .maximizable(false)
        .always_on_top(true)
        .focused(false)
        .center()
        .build();
    match built {
        Ok(window) => {
            popup::apply_zoom(&window, zoom);
            let handle = app.clone();
            window.on_window_event(move |event| {
                if matches!(event, WindowEvent::CloseRequested { .. }) {
                    cancel_running(&handle);
                }
            });
        }
        // The fetch goes on without one.
        Err(e) => log::warn!("cannot open the window that shows how far a fetch has got: {e}"),
    }
}

fn close_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.destroy();
    }
}

/// Closing the window ends the fetch.
fn cancel_running(app: &AppHandle) {
    if let Some(job) = running(app) {
        job.cancel();
    }
}

/// What the window is to show when it opens.
#[tauri::command(rename_all = "snake_case")]
pub fn remote_files_view(app: AppHandle) -> Option<View> {
    let job = app.try_state::<Transfers>().and_then(|transfers| lock(&transfers.shown).clone());
    job.map(|job| lock(&job.view).clone())
}

/// "Cancel" in the window, and "Close" when it is over.
#[tauri::command(rename_all = "snake_case")]
pub fn remote_files_cancel(app: AppHandle) {
    cancel_running(&app);
    close_window(&app);
}

// ---- what the quick-paste window is told about a clip ------------------------------------------------------------

/// Where the files of a clip are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Origin {
    computer: String,
    address: String,
}

pub fn origin(content: &ClipContent) -> Option<Origin> {
    content.remote_files().map(|remote| Origin { computer: remote.computer, address: remote.address.to_string() })
}

#[cfg(test)]
mod tests {
    use ditto_core::net::files::Progress;
    use ditto_core::{Settings, TextTransform};

    use super::*;

    fn remote(files: &[&str]) -> RemoteFiles {
        RemoteFiles { computer: "OFFICE-PC".into(), address: [192, 168, 1, 23].into(), port: 0, friend: String::new(), files: files.iter().map(|f| f.to_string()).collect() }
    }

    fn elsewhere(files: &[&str]) -> ClipContent {
        let mut content = ClipContent::new();
        content.set_remote_files(&remote(files));
        content
    }

    #[test]
    fn only_a_paste_of_files_fetches_them() {
        let (a, b) = (elsewhere(&["C:\\a.txt"]), elsewhere(&["C:\\b.txt"]));
        let (here, text) = (ClipContent::from_files(&["/tmp/c.txt".into()]), ClipContent::from_text("text"));
        let plain = PasteRequest::default();
        let places = |contents: &[ClipContent], req: &PasteRequest| to_fetch(contents, req).iter().map(|(at, _)| *at).collect::<Vec<_>>();
        assert_eq!(to_fetch(std::slice::from_ref(&a), &plain), vec![(0, remote(&["C:\\a.txt"]))]);
        assert!(places(std::slice::from_ref(&here), &plain).is_empty());
        assert!(places(std::slice::from_ref(&text), &plain).is_empty());
        // Several: only when all of them are copied files, here or there.
        assert_eq!(places(&[a.clone(), here.clone(), b.clone()], &plain), vec![0, 2]);
        assert!(places(&[a.clone(), text], &plain).is_empty(), "they are pasted as text");
        assert!(places(&[here.clone(), here], &plain).is_empty());
        assert!(places(&[], &plain).is_empty());
        // Text of a clip of files is the list, and the list is here.
        assert!(places(std::slice::from_ref(&a), &PasteRequest { plain_text: true, ..Default::default() }).is_empty());
        assert!(places(std::slice::from_ref(&a), &PasteRequest { transform: Some(TextTransform::UpperCase), ..Default::default() }).is_empty());
        assert!(places(&[a.clone(), b], &PasteRequest { combine_images: Some(paste::Combine::Vertical), ..Default::default() }).is_empty());
        // A copy without a paste, a hot key, a paste script: files all the same.
        assert_eq!(places(std::slice::from_ref(&a), &PasteRequest { send_paste: Some(false), keep_order: true, ..Default::default() }), vec![0]);
        assert_eq!(places(std::slice::from_ref(&a), &PasteRequest { script: Some("guid".into()), ..Default::default() }), vec![0]);
    }

    #[test]
    fn fetched_files_are_pasted_like_any_copied_files() {
        let settings = Settings::default();
        let here = |files: &[&str]| ClipContent::from_files(&files.iter().map(|f| f.to_string()).collect::<Vec<_>>());
        // One clip: its files and nothing else.
        let one = paste::combine(vec![here(&["/data/ReceivedFiles/x/a.txt"])], &settings, &PasteRequest::default()).unwrap();
        assert_eq!(one, here(&["/data/ReceivedFiles/x/a.txt"]));
        // Several become one list, the oldest first, with those that were here already.
        let all = paste::combine(vec![here(&["/data/ReceivedFiles/x/b.txt"]), here(&["/tmp/a.txt"])], &settings, &PasteRequest::default()).unwrap();
        assert_eq!(all.files(), vec!["/tmp/a.txt", "/data/ReceivedFiles/x/b.txt"]);
        // As text, a clip is its list, wherever its files are.
        let listed = paste::combine(vec![elsewhere(&["C:\\a.txt", "C:\\b.txt"])], &settings, &PasteRequest { plain_text: true, ..Default::default() }).unwrap();
        assert_eq!(listed, ClipContent::from_text("C:\\a.txt\nC:\\b.txt"));
    }

    #[test]
    fn a_paste_goes_where_it_was_meant_to_or_nowhere() {
        let window = |handle: u64, pid: u32| ForeignWindow { handle, pid: Some(pid), app_name: None };
        let (target, other) = (window(7, 7), window(8, 8));
        let ours = window(9, std::process::id());
        let (soon, late) = (Duration::from_secs(1), Duration::from_secs(600));
        assert!(still_there(Some(&target), Some(&target), late));
        assert!(still_there(Some(&target), Some(&ours), late), "the user looked at the window that shows the fetch");
        assert!(!still_there(Some(&target), Some(&other), soon));
        // Not known: as for any other paste, if it did not take long.
        for (target, front) in [(None, None), (Some(&target), None), (None, Some(&other))] {
            assert!(still_there(target, front, soon) && !still_there(target, front, late));
        }
    }

    /// A job that keeps what it tells the window.
    fn job() -> (Arc<Job>, Arc<Mutex<Vec<View>>>) {
        let told = Arc::new(Mutex::new(Vec::new()));
        let keep = Arc::clone(&told);
        (Arc::new(Job::new(move |view| lock(&keep).push(view.clone()))), told)
    }

    #[test]
    fn the_window_is_told_how_far_it_has_got() {
        let (job, told) = job();
        job.show(View::of(&remote(&["C:\\a.txt", "C:\\b.txt"])));
        job.stage(Stage::Connecting);
        job.stage(Stage::Requesting);
        let copying = |number, name, done, size| Stage::Copying(Progress { number, count: 2, name, done, size });
        for done in 0..1000 {
            job.stage(copying(1, "a.txt", done, 1000));
        }
        job.stage(copying(1, "a.txt", 1000, 1000));
        job.stage(copying(2, "b.txt", 0, 500));
        let told = lock(&told).clone();
        assert!(told.len() < 60, "a window cannot use every step of a thousand: it was told {} times", told.len());
        assert_eq!((told[0].computer.as_str(), told[0].address.as_str(), told[0].phase), ("OFFICE-PC", "192.168.1.23", Phase::Connecting));
        assert!(told.iter().any(|view| view.phase == Phase::Requesting));
        let done = told.iter().find(|view| view.done == 1000).expect("the end of a file is told");
        assert_eq!((done.number, done.count, done.file.as_str(), done.size), (1, 2, "a.txt", 1000));
        let last = told.last().unwrap();
        assert_eq!((last.phase, last.number, last.file.as_str(), last.done, last.size), (Phase::Copying, 2, "b.txt", 0, 500));
        let json = serde_json::to_value(last).unwrap();
        assert_eq!((json["phase"].as_str(), json["number"].as_u64(), json["failed"].as_bool()), (Some("copying"), Some(2), Some(false)));
    }

    #[test]
    fn cancelling_ends_a_fetch_that_waits_for_the_other_computer() {
        use std::io::Read;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let _far_end = listener.accept().unwrap();
        // Every read of the app has a time-out (`Link`). Windows does not wake one that is waiting
        // already: there it ends with that. The window is closed at once, whatever is waited for.
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let (job, _) = job();
        job.connected(&stream);
        let waiting = std::thread::spawn(move || {
            let started = Instant::now();
            let mut stream = &stream;
            let read = stream.read(&mut [0u8; 16]);
            (read, started.elapsed())
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!job.cancelled());
        job.cancel();
        assert!(job.cancelled());
        let (read, took) = waiting.join().unwrap();
        assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn there_is_one_fetch_at_a_time_and_a_cancelled_one_is_none() {
        let transfers = Transfers::default();
        let ((first, told), (second, _), (third, _)) = (job(), job(), job());
        assert!(transfers.begin(&first) && transfers.shows(&first));
        assert!(!transfers.begin(&second), "one at a time");
        assert!(transfers.shows(&first) && !transfers.shows(&second));
        // Cancelled, it makes room at once, whatever it still waits for.
        first.cancel();
        assert!(transfers.begin(&second) && transfers.shows(&second));
        // What the first one does from then on changes nothing for the second.
        let before = lock(&told).len();
        first.stage(Stage::Requesting);
        first.show(View::of(&remote(&["C:\\a.txt"])));
        assert_eq!(lock(&told).len(), before, "the window is the second one's");
        assert!(!transfers.shows(&first));
        transfers.end(&first);
        assert!(!transfers.begin(&third), "the second is still going on");
        transfers.end(&second);
        assert!(transfers.begin(&third));
    }

    #[test]
    fn what_is_said_at_the_end() {
        let tr = Translator::new("en");
        assert_eq!(last_word(&tr, &Ok(0)), None);
        assert_eq!(last_word(&tr, &Err(FetchError::Cancelled)), None, "the user knows");
        assert_eq!(last_word(&tr, &Ok(1)), Some(("1 file of the clip was left out: it is a folder or no longer there.".into(), false)));
        assert_eq!(last_word(&tr, &Ok(3)), Some(("3 files of the clip were left out: they are folders or no longer there.".into(), false)));
        assert_eq!(last_word(&tr, &Err(FetchError::Failed("Error receiving files - x".into()))), Some(("Error receiving files - x".into(), true)));
    }

    #[test]
    fn the_quick_paste_window_learns_where_the_files_are() {
        let found = origin(&elsewhere(&["C:\\a.txt"])).unwrap();
        assert_eq!(serde_json::to_value(&found).unwrap(), serde_json::json!({ "computer": "OFFICE-PC", "address": "192.168.1.23" }));
        assert_eq!(origin(&ClipContent::from_files(&["/tmp/a".into()])), None);
        assert_eq!(origin(&ClipContent::from_text("x")), None);
    }
}
