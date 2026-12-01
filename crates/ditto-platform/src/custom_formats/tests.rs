//! What is read and written of custom formats, against a pretend clipboard. Nothing here opens
//! the real one.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use clipboard_rs::common::RustImage;
use ditto_core::ClipKind;
use ditto_core::custom_formats::{MAX_FORMAT_BYTES, MAX_FORMATS, MAX_LINUX_FORMAT_BYTES, Refusal, check, is_mark};
use ditto_core::model::formats::{FILES, HTML, PNG, TEXT};
use ditto_core::settings::Settings;

use super::*;
use crate::clipboard::PRIVACY_MARKERS;

const PDF: &str = "com.adobe.pdf";
const SVG: &str = "com.example.svg";

/// What is on the pretend clipboard.
#[derive(Debug, Clone, Default)]
struct Copy {
    formats: Vec<(String, Vec<u8>)>,
    text: Option<String>,
}

impl Copy {
    fn with(mut self, name: &str, data: impl Into<Vec<u8>>) -> Copy {
        self.formats.push((name.into(), data.into()));
        self
    }

    fn text(mut self, text: &str) -> Copy {
        self.text = Some(text.into());
        self.with("public.utf8-plain-text", text)
    }
}

/// A pretend clipboard, shared with the test so that it can look and change things meanwhile.
#[derive(Debug, Default)]
struct State {
    copy: Copy,
    stamp: u64,
    /// Everything that was asked of it, in order.
    asked: Vec<String>,
    /// Copies that take its place: each once that many formats more have been read.
    coming: VecDeque<(usize, Copy)>,
    no_stamp: bool,
    no_names: bool,
    /// Formats that are listed but cannot be read.
    unreadable: Vec<String>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<State>>);

impl Fake {
    fn new(copy: Copy) -> Fake {
        Fake(Rc::new(RefCell::new(State { copy, stamp: 7, ..State::default() })))
    }

    fn replace(&self, copy: Copy) {
        let mut state = self.0.borrow_mut();
        state.copy = copy;
        state.stamp += 1;
    }

    /// `copy` takes the place of this one once `after` more formats have been read.
    fn then(self, after: usize, copy: Copy) -> Fake {
        self.0.borrow_mut().coming.push_back((after, copy));
        self
    }

    fn asked(&self) -> Vec<String> {
        self.0.borrow().asked.clone()
    }

    /// The formats whose contents were read.
    fn contents_read(&self) -> Vec<String> {
        self.asked().iter().filter_map(|asked| asked.strip_prefix("read ").map(str::to_string)).collect()
    }
}

impl FormatSource for Fake {
    fn stamp(&mut self) -> Result<u64> {
        let mut state = self.0.borrow_mut();
        state.asked.push("stamp".into());
        if state.no_stamp { Err(err("no stamp")) } else { Ok(state.stamp) }
    }

    fn names(&mut self) -> Result<Vec<String>> {
        let mut state = self.0.borrow_mut();
        state.asked.push("names".into());
        if state.no_names { Err(err("no names")) } else { Ok(state.copy.formats.iter().map(|(name, _)| name.clone()).collect()) }
    }

    fn read(&mut self, name: &str, limit: usize) -> Result<Found> {
        let mut state = self.0.borrow_mut();
        state.asked.push(format!("read {name}"));
        let found = if state.unreadable.iter().any(|broken| broken == name) {
            Err(err("cannot be read"))
        } else {
            Ok(match state.copy.formats.iter().find(|(known, _)| known == name) {
                None => Found::Nothing,
                Some((_, data)) if data.len() > limit => Found::TooLarge(data.len() as u64),
                Some((_, data)) => Found::Data(data.clone()),
            })
        };
        if let Some((left, _)) = state.coming.front_mut() {
            *left = left.saturating_sub(1);
            if *left == 0 {
                let (_, copy) = state.coming.pop_front().unwrap();
                state.copy = copy;
                state.stamp += 1;
            }
        }
        found
    }

    fn text(&mut self) -> Option<String> {
        let mut state = self.0.borrow_mut();
        state.asked.push("text".into());
        state.copy.text.clone()
    }
}

fn list(names: &[&str]) -> CustomFormats {
    CustomFormats { names: names.iter().map(|name| name.to_string()).collect() }
}

fn text_outcome(text: &str) -> ReadOutcome {
    ReadOutcome::Content(ClipContent::from_text(text))
}

/// Read a copy as on macOS, where `rest` is what the tick boxes make of it.
fn read_with(fake: &Fake, names: &[&str], options: &ReadOptions, rest: ReadOutcome) -> Copied {
    read_on(System::MacOs, &mut fake.clone(), &list(names), options, || Ok(rest)).unwrap()
}

fn content_of(copied: &Copied) -> &ClipContent {
    match &copied.outcome {
        ReadOutcome::Content(content) => content,
        other => panic!("no content: {other:?}"),
    }
}

fn no_text() -> ReadOptions {
    ReadOptions { text: false, ..ReadOptions::default() }
}

// ---- reading --------------------------------------------------------------------------------

#[test]
fn without_a_list_nothing_at_all_is_asked_of_the_clipboard() {
    let fake = Fake::new(Copy::default().text("hello").with(PDF, "%PDF"));
    for rest in [text_outcome("hello"), ReadOutcome::Empty, ReadOutcome::OwnWrite, ReadOutcome::Concealed, ReadOutcome::TooLarge(9)] {
        assert_eq!(read_with(&fake, &[], &ReadOptions::default(), rest.clone()), Copied::plain(rest));
    }
    assert!(fake.asked().is_empty(), "{:?}", fake.asked());
}

#[test]
fn the_formats_of_the_list_are_saved_beside_the_others_and_nothing_else_is_read() {
    let fake = Fake::new(Copy::default().text("hello").with("com.example.other", "not asked for").with(PDF, "%PDF").with(SVG, "<svg/>"));
    let copied = read_with(&fake, &[PDF, SVG, "com.example.missing"], &ReadOptions::default(), text_outcome("hello"));
    assert_eq!(content_of(&copied), &ClipContent::from_text("hello").with(PDF, b"%PDF".to_vec()).with(SVG, b"<svg/>".to_vec()));
    assert_eq!(copied.description, None, "it is called by its text");
    assert_eq!(fake.contents_read(), [PDF, SVG], "in the order of the list");
    // A copy that has none of them is not read at all.
    let fake = Fake::new(Copy::default().text("hello").with("com.example.other", "x"));
    assert_eq!(read_with(&fake, &[PDF], &ReadOptions::default(), text_outcome("hello")), Copied::plain(text_outcome("hello")));
    assert!(fake.contents_read().is_empty());
}

#[test]
fn a_custom_format_alone_makes_a_clip_as_in_ditto() {
    let fake = Fake::new(Copy::default().with(SVG, "<svg/>").with(PDF, "%PDF"));
    let copied = read_with(&fake, &[PDF, SVG], &ReadOptions::default(), ReadOutcome::Empty);
    let content = content_of(&copied);
    assert_eq!((content.kind(), content.description(500).as_str(), content.total_size()), (ClipKind::Other, PDF, 10));
    assert_eq!(copied.description, None);
    assert!(!fake.asked().contains(&"text".to_string()), "with text ticked there is no text that was not read");
    // Formats that are not in the list make none.
    let fake = Fake::new(Copy::default().with("com.example.other", "x"));
    assert_eq!(read_with(&fake, &[PDF], &ReadOptions::default(), ReadOutcome::Empty), Copied::plain(ReadOutcome::Empty));
    // Neither does one without data (Ditto: "Data length is 0 for type").
    let fake = Fake::new(Copy::default().with(PDF, ""));
    assert_eq!(read_with(&fake, &[PDF], &ReadOptions::default(), ReadOutcome::Empty), Copied::plain(ReadOutcome::Empty));
}

#[test]
fn a_clip_without_its_text_is_called_by_the_text_the_copy_had_as_in_ditto() {
    let fake = Fake::new(Copy::default().text("Page 1").with(PDF, "%PDF"));
    let copied = read_with(&fake, &[PDF], &no_text(), ReadOutcome::Empty);
    assert_eq!(content_of(&copied), &ClipContent::new().with(PDF, b"%PDF".to_vec()), "the text itself is not saved");
    assert_eq!(copied.description.as_deref(), Some("Page 1"));
    // Where something the tick boxes save was copied too, that is what it is called by.
    let copied = read_with(&fake, &[PDF], &no_text(), ReadOutcome::Content(ClipContent::new().with(HTML, b"<p>Page 1".to_vec())));
    assert_eq!(copied.description, None);
    // Without text, or with blank text, it goes by the name of its format.
    for copy in [Copy::default().with(PDF, "%PDF"), Copy::default().text(" \n").with(PDF, "%PDF")] {
        assert_eq!(read_with(&Fake::new(copy), &[PDF], &no_text(), ReadOutcome::Empty).description, None);
    }
    // The text of a copy that is not saved is not asked for.
    let fake = Fake::new(Copy::default().text("hello"));
    assert_eq!(read_with(&fake, &[PDF], &no_text(), ReadOutcome::Empty), Copied::plain(ReadOutcome::Empty));
    assert!(!fake.asked().contains(&"text".to_string()));
}

#[test]
fn what_the_tick_boxes_turned_away_is_turned_away() {
    for rest in [ReadOutcome::OwnWrite, ReadOutcome::Concealed, ReadOutcome::TooLarge(1 << 30)] {
        let fake = Fake::new(Copy::default().with(PDF, "%PDF"));
        assert_eq!(read_with(&fake, &[PDF], &ReadOptions::default(), rest.clone()), Copied::plain(rest));
        assert!(fake.contents_read().is_empty());
    }
    // An error is passed on.
    let failed = read_on(System::MacOs, &mut Fake::new(Copy::default()), &list(&[PDF]), &ReadOptions::default(), || Err(err("busy")));
    assert!(failed.is_err());
}

// ---- secrets --------------------------------------------------------------------------------

#[test]
fn a_marked_copy_is_not_read_whatever_the_list_and_the_options_say() {
    for mark in PRIVACY_MARKERS {
        for spelling in [mark.to_string(), mark.to_uppercase()] {
            for respect_privacy_markers in [true, false] {
                let options = ReadOptions { respect_privacy_markers, ..no_text() };
                let fake = Fake::new(Copy::default().text("hunter2").with(&spelling, "1").with(PDF, "a secret"));
                // Everything there is, the mark among it, has got into the list somehow.
                let names = [PDF, spelling.as_str(), "public.utf8-plain-text"];
                let copied = read_with(&fake, &names, &options, ReadOutcome::Empty);
                assert_eq!(copied, Copied::plain(ReadOutcome::Empty), "{spelling}");
                assert!(fake.contents_read().is_empty(), "{spelling}: {:?}", fake.contents_read());
                assert!(!fake.asked().contains(&"text".to_string()), "{spelling}");
                // Beside what the tick boxes saved (the option is off) nothing is added either.
                let copied = read_with(&fake, &names, &options, text_outcome("hunter2"));
                assert_eq!(copied, Copied::plain(text_outcome("hunter2")), "{spelling}");
            }
        }
    }
}

#[test]
fn the_mark_of_the_windows_clipboard_history_counts_by_its_value() {
    let read = |value: &[u8]| {
        let fake = Fake::new(Copy::default().with(HISTORY_MARK, value).with("Biff12", "cells"));
        read_on(System::Windows, &mut fake.clone(), &list(&["Biff12"]), &ReadOptions::default(), || Ok(ReadOutcome::Empty)).unwrap().outcome
    };
    let saved = ReadOutcome::Content(ClipContent::new().with("Biff12", b"cells".to_vec()));
    assert_eq!(read(&[1, 0, 0, 0]), saved);
    assert_eq!(read(&[0, 1, 0, 0]), saved);
    // 0 keeps the copy out, and so does a value that is none.
    for value in [[0, 0, 0, 0].as_slice(), &[], &[1], &[1, 0, 0], &[0; 8], &[1; 100]] {
        assert_eq!(read(value), ReadOutcome::Empty, "{value:?}");
    }
    let fake = Fake::new(Copy::default().with(HISTORY_MARK, vec![1, 0, 0, 0]).with("Biff12", "cells"));
    fake.0.borrow_mut().unreadable.push(HISTORY_MARK.into());
    let copied = read_on(System::Windows, &mut fake.clone(), &list(&["Biff12"]), &ReadOptions::default(), || Ok(ReadOutcome::Empty)).unwrap();
    assert_eq!(copied, Copied::plain(ReadOutcome::Empty));
    // The other one is about other computers.
    let fake = Fake::new(Copy::default().with(CLOUD_MARK, vec![0, 0, 0, 0]).with("Biff12", "cells"));
    let copied = read_on(System::Windows, &mut fake.clone(), &list(&["Biff12"]), &ReadOptions::default(), || Ok(ReadOutcome::Empty)).unwrap();
    assert_eq!(copied.outcome, saved);
}

#[test]
fn a_secret_copied_while_an_earlier_copy_is_read_is_not_read_with_it() {
    let secret = || Copy::default().text("hunter2").with("org.nspasteboard.ConcealedType", "1").with(PDF, "a secret");
    let harmless = || Copy::default().text("hello").with(PDF, "%PDF").with(SVG, "<svg/>");
    // It comes after the tick boxes have read theirs: its marks are seen.
    let fake = Fake::new(harmless());
    let copied = read_on(System::MacOs, &mut fake.clone(), &list(&[PDF, SVG]), &ReadOptions::default(), || {
        fake.replace(secret());
        Ok(text_outcome("hello"))
    });
    assert_eq!(copied.unwrap(), Copied::plain(text_outcome("hello")));
    assert!(fake.contents_read().is_empty());
    // It comes between one format and the next, or after the last: what was read is dropped.
    for after in [1, 2] {
        let fake = Fake::new(harmless()).then(after, secret());
        let copied = read_with(&fake, &[PDF, SVG], &ReadOptions::default(), text_outcome("hello"));
        assert_eq!(copied, Copied::plain(text_outcome("hello")), "after {after}");
    }
    // It comes while the clip is given its name: the name is not that of the secret.
    struct Late(Fake, Copy);
    impl FormatSource for Late {
        fn stamp(&mut self) -> Result<u64> {
            self.0.stamp()
        }
        fn names(&mut self) -> Result<Vec<String>> {
            self.0.names()
        }
        fn read(&mut self, name: &str, limit: usize) -> Result<Found> {
            self.0.read(name, limit)
        }
        fn text(&mut self) -> Option<String> {
            self.0.replace(self.1.clone());
            self.0.text()
        }
    }
    let mut late = Late(Fake::new(harmless()), secret());
    let copied = read_on(System::MacOs, &mut late, &list(&[PDF]), &no_text(), || Ok(ReadOutcome::Empty)).unwrap();
    assert_eq!((content_of(&copied).format_names(), copied.description.clone()), (vec![PDF.to_string()], None));
}

#[test]
fn the_parts_of_two_copies_are_never_mixed() {
    let second = || Copy::default().text("second").with(PDF, "second");
    let fake = Fake::new(Copy::default().text("first").with(PDF, "first"));
    let copied = read_on(System::MacOs, &mut fake.clone(), &list(&[PDF]), &ReadOptions::default(), || {
        fake.replace(second());
        Ok(text_outcome("first"))
    });
    assert_eq!(copied.unwrap(), Copied::plain(text_outcome("first")), "the second copy has its own turn");
    // Where the system cannot say whether it is still the same copy, nothing is taken for granted.
    let fake = Fake::new(Copy::default().text("first").with(PDF, "first"));
    fake.0.borrow_mut().no_stamp = true;
    assert_eq!(read_with(&fake, &[PDF], &ReadOptions::default(), text_outcome("first")), Copied::plain(text_outcome("first")));
}

#[test]
fn what_ditto_rs_put_there_itself_is_not_saved_again() {
    let own = || Copy::default().text("hello").with(PDF, "%PDF").with(SELF_MARKER, "1");
    let fake = Fake::new(own());
    assert_eq!(read_with(&fake, &[PDF], &ReadOptions::default(), ReadOutcome::Empty), Copied::plain(ReadOutcome::Empty));
    assert!(fake.contents_read().is_empty());
    // Unless it is asked for.
    let options = ReadOptions { include_own_writes: true, ..ReadOptions::default() };
    assert_eq!(content_of(&read_with(&Fake::new(own()), &[PDF], &options, ReadOutcome::Empty)).format_names(), [PDF]);
}

#[test]
fn every_mark_the_clipboard_code_knows_can_never_be_added() {
    let marks = PRIVACY_MARKERS.iter().copied().chain([HISTORY_MARK, CLOUD_MARK]);
    for mark in marks {
        assert!(is_mark(mark), "{mark} is missing in ditto_core::custom_formats");
        for system in System::ALL {
            assert_eq!(check(system, mark), Err(Refusal::Mark(mark.into())), "{system:?}");
        }
    }
    for system in System::ALL {
        assert!(matches!(check(system, SELF_MARKER), Err(Refusal::Internal(_))), "{system:?}");
    }
}

// ---- limits and trouble -----------------------------------------------------------------------

#[test]
fn a_format_larger_than_the_users_limit_keeps_the_whole_copy_out_as_in_ditto() {
    let options = ReadOptions { max_bytes: 10, ..ReadOptions::default() };
    let copy = |size: usize| Fake::new(Copy::default().text("hello").with(PDF, vec![b'x'; size]));
    assert_eq!(read_with(&copy(11), &[PDF], &options, text_outcome("hello")), Copied::plain(ReadOutcome::TooLarge(11)));
    // All formats together count as well, as they do without custom ones.
    assert_eq!(read_with(&copy(6), &[PDF], &options, text_outcome("hello")), Copied::plain(ReadOutcome::TooLarge(11)));
    assert_eq!(content_of(&read_with(&copy(5), &[PDF], &options, text_outcome("hello"))).total_size(), 10);
    // A format that is larger than any and larger than the user's limit.
    let large = copy(MAX_FORMAT_BYTES + 1);
    assert_eq!(read_with(&large, &[PDF], &options, text_outcome("hello")), Copied::plain(ReadOutcome::TooLarge(MAX_FORMAT_BYTES as u64 + 1)));
    // Formats that are not in the list do not count.
    assert_eq!(read_with(&copy(1000), &[SVG], &options, text_outcome("hello")), Copied::plain(text_outcome("hello")));
}

#[test]
fn a_format_larger_than_any_is_left_out_and_the_rest_is_saved() {
    let fake = Fake::new(Copy::default().text("hello").with(PDF, vec![0; MAX_FORMAT_BYTES + 1]).with(SVG, "<svg/>"));
    let copied = read_with(&fake, &[PDF, SVG], &ReadOptions::default(), text_outcome("hello"));
    assert_eq!(content_of(&copied).format_names(), [SVG, TEXT]);
    // One of just that size is saved, and on Linux none that could not be put back under X11.
    let fake = Fake::new(Copy::default().with("image/tiff", vec![0; MAX_LINUX_FORMAT_BYTES + 1]).with("image/bmp", vec![0; MAX_LINUX_FORMAT_BYTES]));
    let copied = read_on(System::Linux, &mut fake.clone(), &list(&["image/bmp", "image/tiff"]), &ReadOptions::default(), || Ok(ReadOutcome::Empty)).unwrap();
    assert_eq!(content_of(&copied).format_names(), ["image/bmp"]);
}

#[test]
fn all_custom_formats_of_a_copy_together_have_a_limit_too() {
    let mut copy = Copy::default().text("hello");
    for n in 0..4 {
        copy = copy.with(&format!("com.example.n{n}"), vec![0; MAX_FORMAT_BYTES - n]);
    }
    let fake = Fake::new(copy.with("com.example.small", "small"));
    let names = ["com.example.n0", "com.example.n1", "com.example.n2", "com.example.n3", "com.example.small"];
    let copied = read_with(&fake, &names, &ReadOptions::default(), text_outcome("hello"));
    assert_eq!(content_of(&copied).format_names(), ["com.example.n0", "com.example.n1", TEXT], "there is one byte left for the others");
    assert!(content_of(&copied).total_size() <= MAX_TOTAL_BYTES + 5);
}

#[test]
fn a_list_without_end_reads_no_more_than_a_clip_can_have() {
    let names: Vec<String> = (0..500).map(|n| format!("com.example.n{n}")).collect();
    let mut copy = Copy::default();
    for name in &names {
        copy = copy.with(name, "x");
    }
    let fake = Fake::new(copy);
    let copied = read_on(System::MacOs, &mut fake.clone(), &CustomFormats { names }, &ReadOptions::default(), || Ok(ReadOutcome::Empty)).unwrap();
    assert_eq!(content_of(&copied).formats().len(), MAX_FORMATS);
    assert_eq!(fake.contents_read().len(), MAX_FORMATS);
}

#[test]
fn trouble_with_the_clipboard_loses_nothing_the_tick_boxes_read() {
    // The names cannot be listed.
    let fake = Fake::new(Copy::default().text("hello").with(PDF, "%PDF"));
    fake.0.borrow_mut().no_names = true;
    assert_eq!(read_with(&fake, &[PDF], &ReadOptions::default(), text_outcome("hello")), Copied::plain(text_outcome("hello")));
    // One format cannot be read.
    let fake = Fake::new(Copy::default().text("hello").with(PDF, "%PDF").with(SVG, "<svg/>"));
    fake.0.borrow_mut().unreadable.push(PDF.into());
    let copied = read_with(&fake, &[PDF, SVG], &ReadOptions::default(), text_outcome("hello"));
    assert_eq!(content_of(&copied).format_names(), [SVG, TEXT]);
    // A source that hands over more than it was asked for is not believed.
    struct Greedy(Fake);
    impl FormatSource for Greedy {
        fn stamp(&mut self) -> Result<u64> {
            Ok(1)
        }
        fn names(&mut self) -> Result<Vec<String>> {
            self.0.names()
        }
        fn read(&mut self, _: &str, limit: usize) -> Result<Found> {
            Ok(Found::Data(vec![0; limit + 1]))
        }
        fn text(&mut self) -> Option<String> {
            None
        }
    }
    let mut greedy = Greedy(Fake::new(Copy::default().with(PDF, "%PDF")));
    let copied = read_on(System::MacOs, &mut greedy, &list(&[PDF]), &ReadOptions::default(), || Ok(text_outcome("hello"))).unwrap();
    assert_eq!(copied, Copied::plain(text_outcome("hello")));
}

#[test]
fn a_format_that_has_no_data_yet_is_asked_for_twice_as_in_ditto() {
    struct Slow(Fake, usize);
    impl FormatSource for Slow {
        fn stamp(&mut self) -> Result<u64> {
            self.0.stamp()
        }
        fn names(&mut self) -> Result<Vec<String>> {
            self.0.names()
        }
        fn read(&mut self, name: &str, limit: usize) -> Result<Found> {
            let found = self.0.read(name, limit);
            if self.1 > 0 {
                self.1 -= 1;
                return Ok(Found::Nothing);
            }
            found
        }
        fn text(&mut self) -> Option<String> {
            None
        }
    }
    for (late, saved) in [(0, true), (1, true), (2, false)] {
        let mut slow = Slow(Fake::new(Copy::default().with(PDF, "%PDF")), late);
        let copied = read_on(System::MacOs, &mut slow, &list(&[PDF]), &ReadOptions::default(), || Ok(text_outcome("hello"))).unwrap();
        assert_eq!(content_of(&copied).has(PDF), saved, "{late}");
        assert_eq!(slow.0.contents_read().len(), late.min(1) + 1, "and no more often");
    }
}

#[test]
fn on_windows_a_format_is_saved_under_the_name_it_is_registered_by() {
    let fake = Fake::new(Copy::default().with("Biff12", "cells").with("CF_DIF", "TABLE").with("DataObject", "pointers"));
    let copied = read_on(System::Windows, &mut fake.clone(), &list(&["biff12", "CF_DIF", "DataObject"]), &ReadOptions::default(), || Ok(text_outcome("1"))).unwrap();
    assert_eq!(content_of(&copied).format_names(), ["Biff12", "CF_DIF", TEXT]);
    assert_eq!(fake.contents_read(), ["Biff12", "CF_DIF"]);
    // On Linux "DELETE" is no format but a request, and is never made.
    let fake = Fake::new(Copy::default().with("DELETE", "x").with("TARGETS", "x").with("image/svg+xml", "<svg/>"));
    let copied = read_on(System::Linux, &mut fake.clone(), &list(&["DELETE", "TARGETS", "image/svg+xml"]), &ReadOptions::default(), || Ok(text_outcome("1"))).unwrap();
    assert_eq!(content_of(&copied).format_names(), ["image/svg+xml", TEXT]);
    assert_eq!(fake.contents_read(), ["image/svg+xml"]);
}

#[test]
fn the_options_of_the_tick_boxes_are_those_of_the_settings() {
    // With everything switched off a custom format is still saved, as in Ditto a list with that
    // one format alone would save it.
    let mut settings = Settings::default();
    (settings.capture.text, settings.capture.html, settings.capture.rtf, settings.capture.images, settings.capture.files) = (false, false, false, false, false);
    settings.custom_formats = list(&[PDF]);
    let options = ReadOptions::from_settings(&settings);
    let fake = Fake::new(Copy::default().text("Page 1").with(PDF, "%PDF"));
    let copied = read_on(System::MacOs, &mut fake.clone(), &settings.custom_formats, &options, || Ok(ReadOutcome::Empty)).unwrap();
    assert_eq!((content_of(&copied).format_names(), copied.description.as_deref()), (vec![PDF.to_string()], Some("Page 1")));
}

// ---- remembering the clipboard (copy buffers) ---------------------------------------------------

fn saved(text: &str) -> SavedClipboard {
    SavedClipboard { content: ClipContent::from_text(text), privacy_markers: Vec::new() }
}

#[test]
fn a_remembered_clipboard_has_the_custom_formats_too() {
    let fake = Fake::new(Copy::default().text("hello").with(PDF, "%PDF").with("com.example.other", "x"));
    let remembered = save_on(System::MacOs, &mut fake.clone(), &list(&[PDF]), || Ok(saved("hello"))).unwrap();
    assert_eq!(remembered.content, ClipContent::from_text("hello").with(PDF, b"%PDF".to_vec()));
    assert_eq!(fake.contents_read(), [PDF]);
    // What was secret comes back as well, with its marks; it is only held in memory.
    let mark = ClipFormat { name: "org.nspasteboard.ConcealedType".into(), data: Vec::new() };
    let secret = SavedClipboard { privacy_markers: vec![mark.clone()], ..saved("hunter2") };
    let fake = Fake::new(Copy::default().text("hunter2").with(PDF, "%PDF").with(&mark.name, ""));
    let remembered = save_on(System::MacOs, &mut fake.clone(), &list(&[PDF, &mark.name]), || Ok(secret)).unwrap();
    assert_eq!(remembered.content.format_names(), [PDF, TEXT]);
    assert_eq!(remembered.privacy_markers, [mark]);
    // The user's own limit is for the history, not for this.
    let fake = Fake::new(Copy::default().with(PDF, vec![1; 100_000]));
    let remembered = save_on(System::MacOs, &mut fake.clone(), &list(&[PDF]), || Ok(SavedClipboard::default())).unwrap();
    assert_eq!(remembered.content.total_size(), 100_000);
}

#[test]
fn a_remembered_clipboard_is_that_of_one_moment() {
    let fake = Fake::new(Copy::default().text("first").with(PDF, "first"));
    let remembered = save_on(System::MacOs, &mut fake.clone(), &list(&[PDF]), || {
        fake.replace(Copy::default().text("second").with(PDF, "second"));
        Ok(saved("first"))
    });
    assert_eq!(remembered.unwrap(), saved("first"));
    let fake = Fake::new(Copy::default().text("first").with(PDF, "first"));
    fake.0.borrow_mut().no_names = true;
    assert_eq!(save_on(System::MacOs, &mut fake.clone(), &list(&[PDF]), || Ok(saved("first"))).unwrap(), saved("first"));
    assert!(save_on(System::MacOs, &mut Fake::new(Copy::default()), &list(&[PDF]), || Err(err("busy"))).is_err());
    let fake = Fake::new(Copy::default().with(PDF, "x"));
    assert_eq!(save_on(System::MacOs, &mut fake.clone(), &list(&[]), || Ok(saved("first"))).unwrap(), saved("first"));
    assert!(fake.contents_read().is_empty());
}

// ---- writing ----------------------------------------------------------------------------------

/// What a clipboard item is.
fn describe(items: &[ClipboardContent]) -> Vec<String> {
    items
        .iter()
        .map(|item| match item {
            ClipboardContent::Text(text) => format!("text {text}"),
            ClipboardContent::Html(html) => format!("html {html}"),
            ClipboardContent::Rtf(rtf) => format!("rtf {rtf}"),
            ClipboardContent::Image(image) => format!("image {:?}", image.get_size()),
            ClipboardContent::Files(files) => format!("files {}", files.join("|")),
            ClipboardContent::Other(name, data) => format!("{name} ({} bytes)", data.len()),
        })
        .collect()
}

/// The items `clipboard::write` makes of a clip's other formats.
fn items(content: &ClipContent) -> Vec<ClipboardContent> {
    let mut items: Vec<ClipboardContent> = content.text().map(|text| ClipboardContent::Text(text.into())).into_iter().collect();
    items.push(ClipboardContent::Other(SELF_MARKER.into(), b"1".to_vec()));
    items
}

#[test]
fn a_clips_custom_formats_are_pasted_with_the_rest() {
    let content = ClipContent::from_text("1\t2").with(PDF, b"%PDF".to_vec()).with("image/svg+xml", b"<svg/>".to_vec()).with("Biff12", vec![1, 2, 3]).with("CF_DIF", vec![4]);
    let mark = format!("{SELF_MARKER} (1 bytes)");
    let on = |system| {
        let plan = plan(system, items(&content), &content);
        (describe(&plan.items), plan.afterwards.iter().map(|format| format!("{} ({} bytes)", format.name, format.data.len())).collect::<Vec<_>>())
    };
    assert_eq!(on(System::MacOs), (vec!["text 1\t2".into(), mark.clone(), format!("{PDF} (4 bytes)")], vec![]));
    assert_eq!(on(System::Linux), (vec!["text 1\t2".into(), mark.clone(), "image/svg+xml (6 bytes)".into()], vec![]));
    // On Windows they follow, our own mark with them.
    let afterwards = vec!["Biff12 (3 bytes)".into(), "CF_DIF (1 bytes)".into(), format!("{PDF} (4 bytes)"), "image/svg+xml (6 bytes)".into(), mark.clone()];
    assert_eq!(on(System::Windows), (vec!["text 1\t2".into(), mark], afterwards));
}

#[test]
fn a_clip_without_custom_formats_is_written_as_it_always_was() {
    for content in [ClipContent::from_text("plain"), ClipContent::from_files(&["/tmp/a".into()]), ClipContent::new().with(HTML, b"<b>".to_vec()), ClipContent::new().with(PNG, b"png".to_vec())] {
        for system in System::ALL {
            let before = describe(&items(&content));
            let plan = plan(system, items(&content), &content);
            assert_eq!(describe(&plan.items), before);
            assert!(plan.afterwards.is_empty(), "{system:?}: nothing is added, so the clipboard is opened once as before");
        }
        assert!(!any(&content), "{:?}", content.format_names());
    }
}

#[test]
fn marks_and_formats_of_other_systems_are_never_written() {
    // As a hostile computer might have sent them, and past every check there is on the way in.
    let mut content = ClipContent::from_text("x").with(FILES, b"/tmp/a".to_vec());
    for name in PRIVACY_MARKERS.iter().copied().chain([HISTORY_MARK, CLOUD_MARK, "Ditto Remote CF_HDROP", "Ditto Ping Format", "DataObject", "Ole Private Data", "a,b", "bad\u{0}name", ""]) {
        content.set(name, vec![1]);
    }
    for system in System::ALL {
        let plan = plan(system, items(&content), &content);
        assert_eq!(describe(&plan.items), describe(&items(&content)), "{system:?}");
        assert!(plan.afterwards.is_empty(), "{system:?}");
    }
    assert!(!any(&content));
}

#[test]
fn names_of_exactly_fifty_two_characters_do_not_go_through_the_library_on_windows() {
    // clipboard-rs would panic on them there: it cannot register a name of that length.
    let name = "x".repeat(52);
    let content = ClipContent::new().with(&name, vec![1]);
    let plan = plan(System::Windows, items(&content), &content);
    assert_eq!(describe(&plan.items), [format!("{SELF_MARKER} (1 bytes)")]);
    assert_eq!(plan.afterwards[0].name, name);
}

#[test]
fn a_stamp_tells_copies_apart_by_their_formats_and_their_owner() {
    let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let one = stamp_of(1, &names(&["a", "b"]));
    assert_eq!(one, stamp_of(1, &names(&["a", "b"])));
    for other in [stamp_of(2, &names(&["a", "b"])), stamp_of(1, &names(&["a"])), stamp_of(1, &names(&["ab"])), stamp_of(1, &names(&["a", "b", ""])), stamp_of(1, &[])] {
        assert_ne!(one, other);
    }
}
