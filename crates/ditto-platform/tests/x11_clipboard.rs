//! The clipboard of a real X server: what other programs copy and what they are given.
//!
//! These tests overwrite the clipboard of the display they run on, so they run only where that
//! is a display of their own, and only when they are asked for:
//!
//! ```sh
//! DITTO_RS_X11_TESTS=1 xvfb-run -a cargo test -p ditto-platform --test x11_clipboard -- --ignored --test-threads=1
//! ```
#![cfg(not(any(target_os = "macos", target_os = "windows")))]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{JoinHandle, sleep};
use std::time::{Duration, Instant};

use ditto_core::custom_formats::CustomFormats;
use ditto_core::model::{ClipContent, formats};
use ditto_platform::clipboard::{self, ReadOptions, ReadOutcome};
use ditto_platform::custom_formats;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Another program, with its own connection to the X server.
struct Program {
    conn: RustConnection,
    window: Window,
}

impl Program {
    fn start() -> Program {
        assert_eq!(std::env::var("DITTO_RS_X11_TESTS").as_deref(), Ok("1"), "only on a display of its own: see the top of this file");
        let (conn, screen) = x11rb::connect(None).expect("the X server takes another connection");
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id().unwrap();
        let aux = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, x11rb::COPY_FROM_PARENT, &aux)
            .unwrap()
            .check()
            .unwrap();
        Program { conn, window }
    }

    fn atom(&self, name: &str) -> Atom {
        self.conn.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    /// Paste: what the clipboard's owner answers to a request for one format.
    fn paste(&self, format: &str) -> Option<Vec<u8>> {
        let (clipboard, target, property) = (self.atom("CLIPBOARD"), self.atom(format), self.atom("TEST_PROPERTY"));
        self.conn.convert_selection(self.window, clipboard, target, property, x11rb::CURRENT_TIME).unwrap().check().unwrap();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            match self.conn.poll_for_event().unwrap() {
                Some(Event::SelectionNotify(event)) if event.target == target => {
                    if event.property == x11rb::NONE {
                        return None;
                    }
                    let reply = self.conn.get_property(true, self.window, property, AtomEnum::ANY, 0, u32::MAX / 4).unwrap().reply().unwrap();
                    return Some(reply.value);
                }
                Some(_) => {}
                None => sleep(Duration::from_millis(1)),
            }
        }
        None
    }

    fn formats(&self) -> Vec<String> {
        let list = self.paste("TARGETS").unwrap_or_default();
        let atoms = list.chunks_exact(4).map(|bytes| Atom::from_ne_bytes(bytes.try_into().unwrap()));
        atoms.map(|atom| String::from_utf8(self.conn.get_atom_name(atom).unwrap().reply().unwrap().name).unwrap()).collect()
    }

    /// Copy: own the clipboard and answer to requests until the copy is dropped.
    fn copy(self, offer: &[(&str, &[u8])], manner: Manner) -> Copied {
        let offer: Vec<(Atom, Vec<u8>)> = offer.iter().map(|(name, data)| (self.atom(name), data.to_vec())).collect();
        let (clipboard, targets) = (self.atom("CLIPBOARD"), self.atom("TARGETS"));
        self.conn.set_selection_owner(self.window, clipboard, x11rb::CURRENT_TIME).unwrap().check().unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let stop = done.clone();
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match self.conn.poll_for_event().unwrap() {
                    Some(Event::SelectionRequest(request)) => self.answer(&request, targets, &offer, manner),
                    Some(_) => {}
                    None => sleep(Duration::from_millis(1)),
                }
            }
        });
        Copied { done, thread: Some(thread) }
    }

    fn answer(&self, request: &SelectionRequestEvent, targets: Atom, offer: &[(Atom, Vec<u8>)], manner: Manner) {
        if manner == Manner::Slow {
            sleep(Duration::from_millis(700));
        }
        let mut property = request.property;
        if request.target == targets {
            if manner == Manner::CutShort {
                self.conn.change_property8(PropMode::REPLACE, request.requestor, property, AtomEnum::ATOM, &[1, 2, 3]).unwrap();
            } else {
                let atoms: Vec<Atom> = std::iter::once(targets).chain(offer.iter().map(|(atom, _)| *atom)).collect();
                self.conn.change_property32(PropMode::REPLACE, request.requestor, property, AtomEnum::ATOM, &atoms).unwrap();
            }
        } else if let Some((atom, data)) = offer.iter().find(|(atom, _)| *atom == request.target) {
            self.conn.change_property8(PropMode::REPLACE, request.requestor, property, *atom, data).unwrap();
        } else {
            property = x11rb::NONE;
        }
        let event = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
        };
        self.conn.send_event(false, request.requestor, EventMask::NO_EVENT, event).unwrap();
        self.conn.flush().unwrap();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manner {
    Good,
    /// Answers after the library has stopped waiting.
    Slow,
    /// Answers with a list of formats that breaks off in the middle of one.
    CutShort,
}

struct Copied {
    done: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Copied {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read() -> ReadOutcome {
    clipboard::read(&ReadOptions::default()).unwrap_or(ReadOutcome::Empty)
}

fn threads_and_files() -> (usize, usize) {
    (std::fs::read_dir("/proc/self/task").unwrap().count(), std::fs::read_dir("/proc/self/fd").unwrap().count())
}

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x38, 0x91, 0x62, 0xf4,
    0x1f, 0x00, 0x05, 0xb4, 0x02, 0x5e, 0x1f, 0x3a, 0xfb, 0xcb, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[test]
#[ignore = "needs an X server of its own"]
fn what_is_put_on_the_clipboard_arrives_in_another_program() {
    let program = Program::start();
    let content = ClipContent::from_text("tea & 紅茶").with(formats::HTML, b"<b>tea</b>".to_vec()).with("application/x-tea", vec![0, 1, 2, 255]);
    clipboard::write(&content).unwrap();
    let offered = program.formats();
    for name in ["UTF8_STRING", "text/html", "application/x-tea", clipboard::SELF_MARKER] {
        assert!(offered.iter().any(|format| format == name), "{name} is not among {offered:?}");
    }
    assert_eq!(program.paste("UTF8_STRING").as_deref(), Some("tea & 紅茶".as_bytes()));
    assert_eq!(program.paste("text/html").as_deref(), Some(&b"<b>tea</b>"[..]));
    assert_eq!(program.paste("application/x-tea").as_deref(), Some(&[0, 1, 2, 255][..]));
    // Our own copy is not taken for a new one.
    assert_eq!(read(), ReadOutcome::OwnWrite);

    clipboard::write(&ClipContent::new().with(formats::PNG, PNG.to_vec())).unwrap();
    assert!(program.paste("image/png").is_some_and(|png| png.starts_with(&PNG[..8])));
    assert!(program.paste("UTF8_STRING").is_none_or(|text| text.is_empty()), "nothing is left of the copy before");
}

#[test]
#[ignore = "needs an X server of its own"]
fn what_another_program_copies_is_read() {
    let list = CustomFormats { names: vec!["application/x-tea".into()] };
    let copied = Program::start().copy(&[("UTF8_STRING", "tea".as_bytes()), ("text/html", b"<i>tea</i>"), ("application/x-tea", &[7, 0, 9])], Manner::Good);
    let expected = ClipContent::from_text("tea").with(formats::HTML, b"<i>tea</i>".to_vec());
    assert_eq!(read(), ReadOutcome::Content(expected.clone()));

    let options = ReadOptions::default();
    let with_custom = custom_formats::read(&mut custom_formats::open().unwrap(), &list, &options, || clipboard::read(&options)).unwrap();
    assert_eq!(with_custom.outcome, ReadOutcome::Content(expected.with("application/x-tea", vec![7, 0, 9])));
    assert!(custom_formats::names().unwrap().contains(&"application/x-tea".to_string()));
    drop(copied);

    // Its window is gone and with it the copy.
    assert_eq!(read(), ReadOutcome::Empty);
}

#[test]
#[ignore = "needs an X server of its own"]
fn what_a_password_manager_copies_is_not_read() {
    let list = CustomFormats { names: vec!["application/x-tea".into()] };
    for mark in ["x-kde-passwordManagerHint", "X-KDE-PasswordManagerHint", "org.nspasteboard.ConcealedType"] {
        let _copied = Program::start().copy(&[("UTF8_STRING", b"correct horse"), (mark, b"secret"), ("application/x-tea", b"tea")], Manner::Good);
        let options = ReadOptions::default();
        let outcome = custom_formats::read(&mut custom_formats::open().unwrap(), &list, &options, || clipboard::read(&options)).unwrap().outcome;
        assert_eq!(outcome, ReadOutcome::Concealed, "{mark}");
    }
}

#[test]
#[ignore = "needs an X server of its own"]
fn hundreds_of_copies_leave_nothing_open() {
    clipboard::write(&ClipContent::from_text("first")).unwrap();
    read();
    let before = threads_and_files();
    let own = ReadOptions { include_own_writes: true, ..ReadOptions::default() };
    for n in 0..150 {
        let content = ClipContent::from_text(format!("copy {n}"));
        clipboard::write(&content).unwrap();
        assert_eq!(clipboard::read(&own).unwrap(), ReadOutcome::Content(content), "copy {n}");
    }
    assert_eq!(threads_and_files(), before, "threads and open files before and after");
    // And there is still room for other programs.
    assert_eq!(Program::start().paste("UTF8_STRING").as_deref(), Some(&b"copy 149"[..]));
}

#[test]
#[ignore = "needs an X server of its own"]
fn a_copy_taken_over_in_between_does_not_empty_the_next_one() {
    let reader = Program::start();
    for n in 0..30 {
        clipboard::write(&ClipContent::from_text("mine")).unwrap();
        let other = Program::start().copy(&[("UTF8_STRING", b"theirs")], Manner::Good);
        let text = format!("mine again {n}");
        clipboard::write(&ClipContent::from_text(&text)).unwrap();
        assert_eq!(reader.paste("UTF8_STRING").as_deref(), Some(text.as_bytes()));
        drop(other);
        assert_eq!(reader.paste("UTF8_STRING").as_deref(), Some(text.as_bytes()));
    }
}

#[test]
#[ignore = "needs an X server of its own"]
fn a_program_that_answers_badly_harms_nobody() {
    let cut_short = Program::start().copy(&[("UTF8_STRING", b"tea")], Manner::CutShort);
    let _ = read();
    let _ = custom_formats::names();
    drop(cut_short);
    // A late answer is not taken for the one to a later question.
    let slow = Program::start().copy(&[("UTF8_STRING", b"too late"), ("text/html", b"<b>too late</b>")], Manner::Slow);
    let _ = read();
    drop(slow);
    for n in 0..5 {
        let text = format!("in time {n}");
        let _good = Program::start().copy(&[("UTF8_STRING", text.as_bytes())], Manner::Good);
        assert_eq!(read(), ReadOutcome::Content(ClipContent::from_text(&text)));
    }
}

#[test]
#[ignore = "needs an X server of its own"]
fn the_clipboard_is_put_back_as_it_was() {
    let reader = Program::start();
    let copied = Program::start().copy(&[("UTF8_STRING", b"theirs"), ("text/html", b"<b>theirs</b>")], Manner::Good);
    let saved = clipboard::save().unwrap();
    drop(copied);
    clipboard::write(&ClipContent::from_text("borrowed")).unwrap();
    assert_eq!(reader.paste("UTF8_STRING").as_deref(), Some(&b"borrowed"[..]));
    clipboard::restore(&saved).unwrap();
    assert_eq!(reader.paste("UTF8_STRING").as_deref(), Some(&b"theirs"[..]));
    assert_eq!(reader.paste("text/html").as_deref(), Some(&b"<b>theirs</b>"[..]));
}

#[test]
#[ignore = "needs an X server of its own"]
fn the_picture_beside_a_text_can_be_left_out() {
    let png: &[u8] = include_bytes!("fixtures/ocr-sample.png");
    let formats = |images_beside_text| match clipboard::read(&ReadOptions { images_beside_text, ..ReadOptions::default() }) {
        Ok(ReadOutcome::Content(content)) => content.format_names(),
        other => panic!("{other:?}"),
    };
    {
        let _cells = Program::start().copy(&[("UTF8_STRING", b"1\t2"), ("image/png", png)], Manner::Good);
        assert_eq!(formats(true), ["png", "text"]);
        assert_eq!(formats(false), ["text"]);
    }
    let _picture = Program::start().copy(&[("image/png", png)], Manner::Good);
    assert_eq!(formats(false), ["png"], "without a text it is the copy itself");
}

#[test]
#[ignore = "needs an X server of its own"]
fn a_new_copy_is_noticed() {
    let noticed = Arc::new(AtomicUsize::new(0));
    let count = noticed.clone();
    let _watcher = clipboard::watch(move || {
        count.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    for n in 1..4 {
        sleep(Duration::from_millis(100));
        let before = noticed.load(Ordering::SeqCst);
        let _copied = Program::start().copy(&[("UTF8_STRING", format!("copy {n}").as_bytes())], Manner::Good);
        let start = Instant::now();
        while noticed.load(Ordering::SeqCst) == before && start.elapsed() < Duration::from_secs(3) {
            sleep(Duration::from_millis(5));
        }
        assert!(noticed.load(Ordering::SeqCst) > before, "copy {n} was not noticed");
    }
}
