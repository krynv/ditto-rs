//! Whole computers talking to each other: every test starts its nodes on 127.0.0.1, on ports
//! the system picks, each with a history in memory and a pretend clipboard. Nothing here
//! touches the real clipboard or leaves this machine.

use std::sync::RwLock;

use ditto_core::formats;
use ditto_core::net::Friend;
use ditto_core::net::wire::{SendInfo, SendType};
use ditto_core::store::ListQuery;
use sha2::{Digest, Sha256};

use super::*;

const PASSWORD: &str = "correct horse battery";
/// What a Ditto client writes for three clips; made with Ditto's own code (see
/// `crates/ditto-core/tests/net_reference.rs`).
const DITTO_STREAM: &[u8] = include_bytes!("../../../crates/ditto-core/tests/fixtures/net/session_three_clips.stream");

/// The app as far as the node can tell: a history in memory and a pretend clipboard.
struct TestHost {
    name: String,
    settings: RwLock<Settings>,
    store: Mutex<Store>,
    clipboard: Mutex<Vec<ClipContent>>,
    clipboard_broken: AtomicBool,
    notices: Mutex<Vec<Notice>>,
    status_changes: AtomicUsize,
}

impl Host for TestHost {
    fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }
    fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }
    fn write_clipboard(&self, content: &ClipContent) -> Result<(), String> {
        if self.clipboard_broken.load(Ordering::SeqCst) {
            return Err("the clipboard is busy".into());
        }
        lock(&self.clipboard).push(content.clone());
        Ok(())
    }
    fn host_name(&self) -> String {
        self.name.clone()
    }
    fn clips_changed(&self) {}
    fn notify(&self, notice: Notice) {
        lock(&self.notices).push(notice);
    }
    fn status_changed(&self) {
        self.status_changes.fetch_add(1, Ordering::SeqCst);
    }
}

/// Quick time-outs and few key rounds. The throttle is off because every test computer has
/// the address 127.0.0.1; it has tests of its own.
fn tuning() -> Tuning {
    Tuning {
        connect_timeout: Duration::from_secs(3),
        io_timeout: Duration::from_secs(5),
        session_timeout: Duration::from_secs(20),
        goodbye_timeout: Duration::from_secs(5),
        key_rounds: 2,
        accept_poll: Duration::from_millis(5),
        throttle: false,
        ..Tuning::default()
    }
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < Duration::from_secs(20), "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Long enough for something that should not happen to have happened.
fn grace() {
    std::thread::sleep(Duration::from_millis(400));
}

/// One computer running Ditto-RS.
struct Computer {
    host: Arc<TestHost>,
    node: Arc<Node>,
}

impl Computer {
    /// Receiving is on, with [`PASSWORD`].
    fn new(name: &str) -> Computer {
        Computer::with(name, tuning(), |_| {})
    }

    fn with(name: &str, tuning: Tuning, configure: impl FnOnce(&mut NetworkSettings)) -> Computer {
        let mut settings = Settings::default();
        settings.network.receive = true;
        settings.network.bind_address = "127.0.0.1".into();
        settings.network.port = 0;
        settings.network.password = PASSWORD.into();
        configure(&mut settings.network);
        let host = Arc::new(TestHost {
            name: name.into(),
            settings: RwLock::new(settings),
            store: Mutex::new(Store::open_in_memory().unwrap()),
            clipboard: Mutex::new(Vec::new()),
            clipboard_broken: AtomicBool::new(false),
            notices: Mutex::new(Vec::new()),
            status_changes: AtomicUsize::new(0),
        });
        let node = Node::new(host.clone(), tuning);
        node.apply_settings();
        Computer { host, node }
    }

    /// Change the settings, as saving the options does.
    fn configure(&self, change: impl FnOnce(&mut NetworkSettings)) {
        change(&mut self.host.settings.write().unwrap().network);
        self.node.apply_settings();
    }

    fn port(&self) -> u16 {
        self.node.status().port.expect("not listening")
    }

    fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port())
    }

    fn friend(&self, send_all: bool) -> Friend {
        Friend { address: self.address(), description: String::new(), send_all }
    }

    /// Put a clip in the history without anything else happening.
    fn add(&self, content: &ClipContent) -> i64 {
        lock(&self.host.store).add_clip(content, &AddOptions::default()).unwrap().id()
    }

    /// Copy something on this computer: the clipboard watcher saves it and tells the node.
    /// Returns whether the copy was queued for "Send All Copies".
    fn copy(&self, content: &ClipContent) -> bool {
        let id = self.add(content);
        self.node.clip_captured(id)
    }

    /// The history, newest first: description and content.
    fn clips(&self) -> Vec<(String, ClipContent)> {
        let store = lock(&self.host.store);
        let page = store.list(&ListQuery { include_grouped: true, limit: 1000, ..Default::default() }).unwrap();
        page.items.iter().map(|c| (c.description.clone(), store.content(c.id).unwrap())).collect()
    }

    fn wait_for_clips(&self, count: usize) -> Vec<(String, ClipContent)> {
        wait_until(&format!("{} has {count} clip(s)", self.host.name), || lock(&self.host.store).count().unwrap() as usize >= count);
        let clips = self.clips();
        assert_eq!(clips.len(), count);
        clips
    }

    fn notices(&self) -> Vec<Notice> {
        lock(&self.host.notices).clone()
    }

    fn wait_for_notice(&self, wanted: impl Fn(&Notice) -> bool) -> Notice {
        wait_until(&format!("{} is told", self.host.name), || self.notices().iter().any(&wanted));
        self.notices().into_iter().find(|n| wanted(n)).unwrap()
    }

    fn clipboard(&self) -> Vec<ClipContent> {
        lock(&self.host.clipboard).clone()
    }

    fn sent(&self) -> u64 {
        self.node.status().clips_sent
    }

    fn received(&self) -> u64 {
        self.node.status().clips_received
    }

    fn open_connections(&self) -> usize {
        lock(&self.node.listening).as_ref().map_or(0, |l| lock(&l.connections.open).len())
    }
}

/// A small PNG; different sizes give different images.
fn png(side: u32) -> Vec<u8> {
    let sample = include_bytes!("../../../crates/ditto-platform/tests/fixtures/ocr-sample.png");
    ditto_core::imaging::thumbnail_png(sample, side, side).unwrap()
}

fn rich_clip() -> ClipContent {
    ClipContent::from_text("Bold é").with(formats::HTML, "<b>Bold</b> é".as_bytes().to_vec()).with(formats::RTF, b"{\\rtf1\\ansi{\\b Bold} \\'e9}".to_vec())
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// A plain socket to a computer, for sending it things no Ditto would send.
fn raw_connection(to: &Computer) -> TcpStream {
    let stream = TcpStream::connect_timeout(&local(to.port()), Duration::from_secs(5)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    stream.set_write_timeout(Some(Duration::from_secs(15))).unwrap();
    stream
}

/// Read until the other side closes the connection, politely or not. Panics if it is still
/// open when the read time-out of the socket runs out.
fn read_until_closed(mut stream: &TcpStream) -> Vec<u8> {
    let mut all = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return all,
            Ok(n) => all.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => panic!("the connection was left open"),
            Err(_) => return all,
        }
    }
}

fn is_port_open(port: u16) -> bool {
    TcpStream::connect_timeout(&local(port), Duration::from_secs(2)).is_ok()
}

/// A port nothing listens on: taken from the system and given back.
fn unused_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port()
}

fn record(info: &SendInfo) -> Vec<u8> {
    crypto::encrypt(&info.encode(), PASSWORD, 2).unwrap()
}

// ---- sending and receiving ----------------------------------------------------------------------

#[test]
fn text_html_rtf_and_image_clips_cross_between_two_computers() {
    let mac = Computer::new("mac-mini.local");
    let pc = Computer::new("OFFICE-PC");
    let text = ClipContent::from_text("Hello from the Mac\nsecond line");
    let rich = rich_clip();
    let image = ClipContent::from_png(png(48));
    let ids = vec![mac.add(&text), mac.add(&rich), mac.add(&image)];

    mac.node.send_to(ids, &pc.address()).unwrap();
    let got = pc.wait_for_clips(3);
    // Saved in the order they were sent, so the last one is on top.
    assert_eq!(got[2], ("Hello from the Mac\nsecond line\n(MAC-MINI)(127.0.0.1)".to_string(), text));
    assert_eq!(got[1], ("Bold é\n(MAC-MINI)(127.0.0.1)".to_string(), rich));
    assert_eq!(got[0].1, image, "the picture arrives bit for bit");
    assert!(got[0].0.starts_with("Image 48 × ") && got[0].0.ends_with("\n(MAC-MINI)(127.0.0.1)"), "{}", got[0].0);

    let told = mac.wait_for_notice(|n| n.text.starts_with("Sent"));
    assert_eq!(told, Notice { text: format!("Sent 3 clips to {}", pc.address()), error: false });
    // Sent by hand, so the receiver says so (Ditto: for the last clip of the connection).
    let told = pc.wait_for_notice(|n| n.text.starts_with("Received"));
    assert!(told.text.starts_with("Received remote clip - Image 48 × ") && told.text.ends_with("(MAC-MINI)(127.0.0.1)"), "{}", told.text);
    assert!(!told.error);
    assert_eq!((mac.sent(), mac.received(), pc.sent(), pc.received()), (3, 0, 0, 3));
    assert!(pc.clipboard().is_empty(), "the sender is not on the clipboard list");
    assert_eq!(mac.clips().len(), 3, "nothing came back");
}

#[test]
fn the_same_clips_cross_with_dittos_own_number_of_key_rounds() {
    // Everything else here uses two key rounds to be quick; this is the real thing.
    let real = Tuning { key_rounds: crypto::STD_KEY_ROUNDS, ..tuning() };
    let sender = Computer::with("sender", real.clone(), |_| {});
    let receiver = Computer::with("receiver", real, |_| {});
    let ids = vec![sender.add(&rich_clip()), sender.add(&ClipContent::from_png(png(40)))];
    sender.node.send_to(ids, &receiver.address()).unwrap();
    let got = receiver.wait_for_clips(2);
    assert_eq!(got[1].1, rich_clip());
    assert_eq!(got[0].1, ClipContent::from_png(png(40)));
}

#[test]
fn a_stream_made_by_dittos_own_code_arrives_over_a_socket() {
    let here = Computer::with("here", tuning(), |net| net.password = "LetMeIn".into());
    let mut ditto = raw_connection(&here);
    ditto.write_all(DITTO_STREAM).unwrap();
    ditto.shutdown(Shutdown::Write).unwrap();
    assert!(read_until_closed(&ditto).is_empty(), "the receiver answers nothing");

    let got = here.wait_for_clips(3);
    assert_eq!(got[2], ("Bold é\n(DESKTOP-ABC1234)(127.0.0.1)".to_string(), rich_clip()));
    assert_eq!(got[1].0, "Image 2 × 2\n(DESKTOP-ABC1234)(127.0.0.1)");
    assert!(got[1].1.png().is_some());
    assert_eq!(got[0], ("Hello from Ditto\n(DESKTOP-ABC1234)(127.0.0.1)".to_string(), ClipContent::from_text("Hello from Ditto\r\nGrüße, 你好 ✓")));
    // "Send all copies" on the Ditto side: nothing is announced here.
    grace();
    assert!(here.notices().is_empty(), "{:?}", here.notices());
    assert_eq!(here.received(), 3);
}

#[test]
fn an_extra_receive_password_lets_a_friend_in() {
    let sender = Computer::with("sender", tuning(), |net| net.password = "the sender's own".into());
    let receiver = Computer::with("receiver", tuning(), |net| net.extra_passwords = "one more, the sender's own".into());
    let id = sender.add(&ClipContent::from_text("let me in"));
    sender.node.send_to(vec![id], &receiver.address()).unwrap();
    assert_eq!(receiver.wait_for_clips(1)[0].1, ClipContent::from_text("let me in"));
}

#[test]
fn a_sender_with_another_password_is_turned_away_and_finds_out() {
    let sender = Computer::with("sender", tuning(), |net| net.password = "not the same".into());
    let receiver = Computer::new("receiver");
    let id = sender.add(&ClipContent::from_text("secret"));
    sender.node.send_to(vec![id], &receiver.address()).unwrap();
    let told = sender.wait_for_notice(|n| n.error);
    assert!(told.text.starts_with(&format!("Error sending data to {} - ", receiver.address())), "{}", told.text);
    assert!(told.text.contains("same network password"), "{}", told.text);
    grace();
    assert!(receiver.clips().is_empty());
    assert_eq!((sender.sent(), receiver.received()), (0, 0));
    assert!(receiver.notices().is_empty());
}

#[test]
fn nothing_is_sent_or_received_without_a_password() {
    let other = Computer::new("other");
    let unset = Computer::with("unset", tuning(), |net| {
        net.password.clear();
        net.friends = vec![other.friend(true)];
    });
    // Receiving is ticked, but there is no password: the port stays closed.
    let status = unset.node.status();
    assert!(!status.listening && status.port.is_none() && status.problem);
    assert_eq!(status.status, "Not listening: enter a network password first.");
    assert!(lock(&unset.node.listening).is_none());
    // Extra receive passwords alone do not open it either.
    unset.configure(|net| net.extra_passwords = "others".into());
    assert!(!unset.node.status().listening);

    let id = unset.add(&ClipContent::from_text("stays here"));
    assert_eq!(unset.node.send_to(vec![id], &other.address()), Err(NO_PASSWORD.to_string()));
    assert!(!unset.copy(&ClipContent::from_text("copied without a password")), "send all copies must not queue anything");
    grace();
    assert!(other.clips().is_empty());

    // With a password it listens and sends.
    unset.configure(|net| net.password = PASSWORD.into());
    assert!(unset.node.status().listening);
    assert!(unset.copy(&ClipContent::from_text("copied with a password")));
    assert_eq!(other.wait_for_clips(1)[0].1, ClipContent::from_text("copied with a password"));
}

#[test]
fn copied_files_are_not_sent() {
    let sender = Computer::new("sender");
    let receiver = Computer::new("receiver");
    let files = sender.add(&ClipContent::from_files(&["/Users/alex/report.pdf".into()]));
    sender.node.send_to(vec![files], &receiver.address()).unwrap();
    assert_eq!(sender.wait_for_notice(|n| n.error), Notice { text: "Copied files cannot be sent yet.".into(), error: true });

    // Among other clips, a file clip is left out and the user is told.
    let text = sender.add(&ClipContent::from_text("and some text"));
    sender.node.send_to(vec![files, text], &receiver.address()).unwrap();
    let told = sender.wait_for_notice(|n| !n.error);
    assert_eq!(told.text, format!("Sent to {} - copied files were left out, they cannot be sent yet", receiver.address()));
    assert_eq!(receiver.wait_for_clips(1)[0].1, ClipContent::from_text("and some text"));

    // "Send all copies" skips them without a word.
    sender.configure(|net| net.friends = vec![receiver.friend(true)]);
    assert!(sender.copy(&ClipContent::from_files(&["/tmp/b.txt".into()])));
    assert!(sender.copy(&ClipContent::from_text("after the files")));
    receiver.wait_for_clips(2);
    assert_eq!(sender.notices().len(), 2);
}

#[test]
fn a_clip_that_is_gone_or_an_address_that_is_wrong_is_refused() {
    let sender = Computer::new("sender");
    assert!(sender.node.send_to(Vec::new(), "127.0.0.1").is_err());
    for bad in ["", "two words", "::1", "pc:0", "pc:port"] {
        assert!(sender.node.send_to(vec![1], bad).is_err(), "{bad:?}");
    }
    // A clip deleted in the meantime.
    let receiver = Computer::new("receiver");
    sender.node.send_to(vec![12345], &receiver.address()).unwrap();
    assert_eq!(sender.wait_for_notice(|n| n.error).text, "The clip is no longer in the history.");
}

#[test]
fn a_friend_that_cannot_be_reached_is_reported() {
    let sender = Computer::new("sender");
    let nowhere = format!("127.0.0.1:{}", unused_port());
    let id = sender.add(&ClipContent::from_text("to nobody"));
    sender.node.send_to(vec![id], &nowhere).unwrap();
    let told = sender.wait_for_notice(|n| n.error);
    assert!(told.text.starts_with(&format!("Error sending data to {nowhere} - could not open a connection (")), "{}", told.text);

    // "Send all copies": Ditto shows the failure once, until the friend has been reached again.
    sender.configure(|net| net.friends = vec![Friend { address: nowhere.clone(), description: String::new(), send_all: true }]);
    let shown = || sender.notices().iter().filter(|n| n.text.starts_with(&format!("Error opening connection to {nowhere} - "))).count();
    let failures = || lock(&sender.node.unreachable).first().map_or(0, |(_, failures)| *failures);
    assert!(sender.copy(&ClipContent::from_text("first")));
    wait_until("the first attempt has failed", || failures() == 1);
    assert_eq!(shown(), 1);
    assert!(sender.copy(&ClipContent::from_text("second")));
    wait_until("the second attempt has failed", || failures() == 2);
    assert_eq!(shown(), 1, "{:?}", sender.notices());

    // Once a friend is reached the slate is clean: a later failure is shown again.
    let friend = Computer::new("friend");
    sender.configure(|net| net.friends = vec![friend.friend(true)]);
    assert!(sender.copy(&ClipContent::from_text("third")));
    friend.wait_for_clips(1);
    sender.configure(|net| net.friends = vec![Friend { address: nowhere.clone(), description: String::new(), send_all: true }]);
    assert!(sender.copy(&ClipContent::from_text("fourth")));
    wait_until("the failure is shown again", || shown() == 2);
}

// ---- send all copies ------------------------------------------------------------------------------

#[test]
fn every_copy_goes_to_the_friends_marked_send_all_copies() {
    let all = Computer::new("gets-all");
    let some = Computer::new("only-by-hand");
    let me = Computer::with("me", tuning(), |net| net.friends = vec![all.friend(true), some.friend(false)]);

    assert!(me.copy(&ClipContent::from_text("first copy")));
    all.wait_for_clips(1);
    assert!(me.copy(&rich_clip()));
    all.wait_for_clips(2);
    assert!(me.copy(&ClipContent::from_png(png(40))));
    let got = all.wait_for_clips(3);
    assert_eq!(got[2].1, ClipContent::from_text("first copy"));
    assert_eq!(got[1].1, rich_clip());
    assert_eq!(got[0].1, ClipContent::from_png(png(40)));
    wait_until("the sender has counted them", || me.sent() == 3);

    grace();
    assert!(some.clips().is_empty(), "a friend without the tick only gets what is sent by hand");
    assert!(all.notices().is_empty(), "automatic sends are not announced: {:?}", all.notices());
    assert!(me.notices().is_empty(), "{:?}", me.notices());
    // Copying the same thing again sends it again, as in Ditto. There it moves to the top.
    assert!(me.copy(&ClipContent::from_text("first copy")));
    wait_until("the repeat arrived", || all.received() == 4);
    assert_eq!(all.clips()[0].1, ClipContent::from_text("first copy"));
    assert_eq!(all.clips().len(), 3);
}

#[test]
fn copies_made_in_quick_succession_all_arrive_in_order() {
    let friend = Computer::new("friend");
    let me = Computer::with("me", tuning(), |net| net.friends = vec![friend.friend(true)]);
    for n in 0..25 {
        assert!(me.copy(&ClipContent::from_text(format!("copy number {n}"))));
    }
    let got = friend.wait_for_clips(25);
    assert_eq!(got[0].1, ClipContent::from_text("copy number 24"));
    assert_eq!(got[24].1, ClipContent::from_text("copy number 0"));
}

#[test]
fn the_friends_list_stops_at_fifteen() {
    let listed = Computer::new("listed");
    let sixteenth = Computer::new("sixteenth");
    let mut friends: Vec<Friend> = (0..MAX_FRIENDS).map(|_| listed.friend(true)).collect();
    friends.push(sixteenth.friend(true));
    // Straight into the settings, past the tidying a saved file gets.
    let me = Computer::with("me", tuning(), |net| net.friends = friends.clone());
    assert!(me.copy(&ClipContent::from_text("to all fifteen")));
    wait_until("all fifteen rows were sent to", || listed.received() == MAX_FRIENDS as u64);
    grace();
    assert!(sixteenth.clips().is_empty(), "a sixteenth row is never sent to");
    assert_eq!(listed.clips().len(), 1, "fifteen times the same clip is still one clip");
    assert_eq!(me.sent(), MAX_FRIENDS as u64);

    // And settings with more rows lose them when they are loaded or saved.
    let mut settings = Settings::default();
    settings.network.friends = friends;
    settings.normalize();
    assert_eq!(settings.network.friends.len(), MAX_FRIENDS);
}

// ---- no loops -------------------------------------------------------------------------------------

#[test]
fn a_clip_from_a_friend_is_not_sent_on() {
    let left = Computer::new("left");
    let right = Computer::new("right");
    // Each sends the other everything it copies.
    left.configure(|net| net.friends = vec![right.friend(true)]);
    right.configure(|net| net.friends = vec![left.friend(true)]);

    assert!(left.copy(&ClipContent::from_text("copied on the left")));
    right.wait_for_clips(1);
    grace();
    assert_eq!((left.sent(), left.received(), right.sent(), right.received()), (1, 0, 0, 1), "the clip must not come back");
    assert_eq!(left.clips().len(), 1);

    // The other direction works the same way, so it is not that nothing is sent at all.
    assert!(right.copy(&ClipContent::from_text("copied on the right")));
    left.wait_for_clips(2);
    grace();
    assert_eq!((left.sent(), left.received(), right.sent(), right.received()), (1, 1, 1, 1));
    assert_eq!(right.clips().len(), 2);
}

#[test]
fn a_clip_put_on_the_clipboard_for_a_friend_is_not_sent_on() {
    let left = Computer::new("left");
    let right = Computer::with("right", tuning(), |net| net.put_on_clipboard = "LEFT".into());
    left.configure(|net| net.friends = vec![right.friend(true)]);
    right.configure(|net| net.friends = vec![left.friend(true)]);

    let text = ClipContent::from_text("line one\nline two");
    assert!(left.copy(&text));
    right.wait_for_clips(1);
    wait_until("it is on the clipboard", || right.clipboard() == vec![text.clone()]);

    // The clipboard write is marked as our own, so the watcher normally skips it. Should the
    // mark get lost, the watcher saves it as a copy made here. It must stay here: exactly as
    // it was, with Windows line ends, or as formatted text of the same words.
    assert!(!right.copy(&text));
    assert!(!right.copy(&ClipContent::from_text("line one\r\nline two\r\n")));
    assert!(!right.copy(&text.clone().with(formats::HTML, b"<p>line one<br>line two</p>".to_vec())));
    // The same for a picture, which the clipboard hands back encoded differently.
    let picture = ClipContent::from_png(png(40));
    let same_size_other_bytes = ClipContent::from_png(ditto_core::imaging::thumbnail_png(&png(80), 40, 40).unwrap());
    assert_ne!(picture, same_size_other_bytes);
    assert!(left.copy(&picture));
    // The clip from the left, its two look-alikes from above, and now the picture.
    right.wait_for_clips(4);
    wait_until("the picture is on the clipboard", || right.clipboard().len() == 2);
    assert!(!right.copy(&same_size_other_bytes));
    grace();
    assert_eq!((right.sent(), left.received()), (0, 0));

    // Something else copied on the right is sent as usual.
    assert!(right.copy(&ClipContent::from_text("written on the right")));
    wait_until("it arrived on the left", || left.received() == 1);
    assert_eq!(left.clips()[0].1, ClipContent::from_text("written on the right"));
}

#[test]
fn a_clip_put_on_the_clipboard_is_only_remembered_for_a_while() {
    let quick = Tuning { echo_window: Duration::from_millis(300), ..tuning() };
    let left = Computer::new("left");
    let right = Computer::with("right", quick, |net| net.put_on_clipboard = "LEFT".into());
    left.configure(|net| net.friends = vec![right.friend(true)]);
    right.configure(|net| net.friends = vec![left.friend(true)]);
    let text = ClipContent::from_text("copied on the left");
    assert!(left.copy(&text));
    wait_until("it is on the clipboard", || right.clipboard().len() == 1);
    assert!(!right.copy(&text));
    // Later the user copies the same words on the right: that is a copy like any other.
    std::thread::sleep(Duration::from_millis(400));
    assert!(right.copy(&text));
    wait_until("it arrived on the left", || left.received() == 1);
}

#[test]
fn only_listed_senders_reach_the_clipboard() {
    let sender = Computer::new("build-server");
    let by_name = Computer::with("by-name", tuning(), |net| net.put_on_clipboard = "other-pc, BUILD-*".into());
    let by_address = Computer::with("by-address", tuning(), |net| net.put_on_clipboard = "127.0.0.?".into());
    let unlisted = Computer::with("unlisted", tuning(), |net| net.put_on_clipboard = "192.168.*, SOMEONE-ELSE".into());
    let one = sender.add(&ClipContent::from_text("first"));
    let two = sender.add(&ClipContent::from_text("second"));
    for receiver in [&by_name, &by_address, &unlisted] {
        sender.node.send_to(vec![one, two], &receiver.address()).unwrap();
        receiver.wait_for_clips(2);
    }
    // As in Ditto, the last clip of a connection is the one that goes on the clipboard.
    wait_until("the clipboards are filled", || by_name.clipboard().len() == 1 && by_address.clipboard().len() == 1);
    assert_eq!(by_name.clipboard(), vec![ClipContent::from_text("second")]);
    assert_eq!(by_address.clipboard(), vec![ClipContent::from_text("second")]);
    grace();
    assert!(unlisted.clipboard().is_empty());

    // A clipboard that cannot be written is reported; the clip is in the history anyway.
    by_name.host.clipboard_broken.store(true, Ordering::SeqCst);
    let three = sender.add(&ClipContent::from_text("third"));
    sender.node.send_to(vec![three], &by_name.address()).unwrap();
    by_name.wait_for_clips(3);
    let told = by_name.wait_for_notice(|n| n.error);
    assert_eq!(told.text, "A clip from BUILD-SERVER could not be put on the clipboard - the clipboard is busy");
}

#[test]
fn the_sender_can_be_left_out_of_the_description_and_the_message_switched_off() {
    let sender = Computer::new("sender");
    let plain = Computer::with("plain", tuning(), |net| {
        net.append_sender_to_description = false;
        net.show_received_message = false;
    });
    let id = sender.add(&ClipContent::from_text("just the text"));
    sender.node.send_to(vec![id], &plain.address()).unwrap();
    assert_eq!(plain.wait_for_clips(1)[0].0, "just the text");
    sender.wait_for_notice(|n| n.text.starts_with("Sent to"));
    grace();
    assert!(plain.notices().is_empty(), "{:?}", plain.notices());
}

// ---- options of the Friends page ------------------------------------------------------------------

#[test]
fn receiving_off_means_the_port_is_closed() {
    let quiet = Computer::with("quiet", tuning(), |net| net.receive = false);
    let status = quiet.node.status();
    assert!(!status.listening && status.port.is_none() && !status.problem);
    assert_eq!(status.status, "Not receiving clips. This computer is not listening on the network.");
    assert!(lock(&quiet.node.listening).is_none(), "no socket exists while receiving is off");

    quiet.configure(|net| net.receive = true);
    let port = quiet.port();
    assert!(is_port_open(port));
    assert_eq!(quiet.node.status().status, format!("Listening on port {port} at 127.0.0.1"));

    // A connection that is open when receiving is switched off is closed with the port.
    let open = raw_connection(&quiet);
    wait_until("the connection is being served", || quiet.open_connections() >= 1);
    quiet.configure(|net| net.receive = false);
    assert!(!is_port_open(port), "the port must be closed as soon as the settings are applied");
    assert!(read_until_closed(&open).is_empty());
    assert!(!quiet.node.status().listening);
    assert!(lock(&quiet.node.listening).is_none());
    assert_eq!(quiet.host.status_changes.load(Ordering::SeqCst), 2, "the options window is told about each change");

    // Sending still works with receiving off.
    let other = Computer::new("other");
    let id = quiet.add(&ClipContent::from_text("one way"));
    quiet.node.send_to(vec![id], &other.address()).unwrap();
    other.wait_for_clips(1);
}

#[test]
fn the_listener_follows_the_settings() {
    let here = Computer::new("here");
    let first = here.port();
    // Saving settings that leave the listener as it is does not restart it.
    here.configure(|net| net.log_send_receive = true);
    here.configure(|net| net.put_on_clipboard = "*".into());
    here.configure(|net| net.password = "another password".into());
    assert_eq!(here.port(), first);
    assert_eq!(here.host.status_changes.load(Ordering::SeqCst), 1);

    // Another port: the old one closes, the new one opens.
    let second = unused_port();
    here.configure(|net| net.port = second);
    assert_eq!(here.port(), second);
    assert!(is_port_open(second) && !is_port_open(first));

    // An address that is none: nothing listens, and the status says why.
    here.configure(|net| net.bind_address = "not-an-address".into());
    let status = here.node.status();
    assert!(!status.listening && status.problem);
    assert!(status.status.starts_with("Not listening: “not-an-address” is not an IPv4 address"), "{}", status.status);
    assert!(!is_port_open(second));

    // Dropping the node closes the port too. Not always at once: the thread that serves the
    // connection just made to see whether the port is open holds the node until it is done.
    // Binding tells without another connection.
    here.configure(|net| net.bind_address = "127.0.0.1".into());
    assert!(is_port_open(second));
    drop(here);
    wait_until("the port is closed", || TcpListener::bind(local(second)).is_ok());
}

#[test]
fn a_port_that_is_taken_is_reported() {
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let here = Computer::with("here", tuning(), |net| net.port = port);
    let status = here.node.status();
    assert!(!status.listening && status.problem);
    assert!(status.status.starts_with(&format!("Cannot listen on port {port}: ")), "{}", status.status);
    // Once the port is free, applying the settings again gets it.
    drop(taken);
    here.node.apply_settings();
    assert_eq!(here.node.status().port, Some(port));
}

#[test]
fn the_status_names_this_computer_as_ditto_would() {
    let here = Computer::new("Alexs-MacBook-Pro.local");
    let status = here.node.status();
    assert_eq!(status.computer_name, "ALEXS-MACBOOK-P");
    assert_eq!(status.host_name, "Alexs-MacBook-Pro.local");
    assert_eq!((status.max_friends, status.max_custom_friends, status.default_port), (15, 99, 23443));
    assert!(status.listening && !status.problem);
    assert_eq!(serde_json::to_value(&status).unwrap()["status"], format!("Listening on port {} at 127.0.0.1", here.port()));
}

// ---- hostile and broken senders -------------------------------------------------------------------

#[test]
fn hostile_bytes_do_not_disturb_the_listener() {
    let here = Computer::new("here");
    let mut state = 0x1234_5678_9abc_def1u64;
    let mut noise = |len: usize| -> Vec<u8> {
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect()
    };
    // A record whose header is in order (its hash needs no key) and asks for four thousand
    // million key rounds.
    let mut greedy = vec![0u8; 508];
    greedy[32..40].copy_from_slice(&[0xFE, 0x5A, 0x9C, 0x13, 0xDA, 0x62, 0x35, 0xBF]);
    greedy[136..140].copy_from_slice(&u32::MAX.to_le_bytes());
    let hash = Sha256::digest(&greedy[32..140]);
    greedy[..32].copy_from_slice(&hash);
    // The same with an acceptable round count: costs one key derivation, then fails.
    let mut plausible = greedy.clone();
    plausible[136..140].copy_from_slice(&crypto::STD_KEY_ROUNDS.to_le_bytes());
    let hash = Sha256::digest(&plausible[32..140]);
    plausible[..32].copy_from_slice(&hash);
    // Senders that have the password: one announces more data than is allowed, one announces
    // a lot and then sends hardly any, one never stops starting clips.
    let mut oversized = record(&SendInfo::new(SendType::Start));
    oversized.extend(record(&SendInfo { description: "PNG".into(), parameter1: i32::MAX, ..SendInfo::new(SendType::DataStart) }));
    oversized.extend(noise(5000));
    let mut negative = record(&SendInfo::new(SendType::Start));
    negative.extend(record(&SendInfo { description: "PNG".into(), parameter1: -5, ..SendInfo::new(SendType::DataStart) }));
    let mut unfinished = record(&SendInfo::new(SendType::Start));
    unfinished.extend(record(&SendInfo { description: "PNG".into(), parameter1: 100 << 20, ..SendInfo::new(SendType::DataStart) }));
    unfinished.extend(noise(3000));
    let endless: Vec<u8> = record(&SendInfo::new(SendType::Start)).repeat(40);

    let attacks: Vec<(&str, Vec<u8>)> = vec![
        ("one byte", noise(1)),
        ("almost a record", noise(507)),
        ("a record of noise", noise(508)),
        ("a record of noise and a byte", noise(509)),
        ("a lot of noise", noise(20_000)),
        ("a huge round count", greedy),
        ("a forged header", plausible),
        ("too much data announced", oversized),
        ("a negative size", negative),
        ("data announced and not sent", unfinished),
        ("clips without end", endless),
        ("zeros", vec![0u8; 508]),
        ("ones", vec![0xffu8; 4096]),
    ];
    for (name, bytes) in &attacks {
        let started = Instant::now();
        let mut attacker = raw_connection(&here);
        // The listener may hang up while this is still being written.
        let _ = attacker.write_all(bytes);
        let _ = attacker.shutdown(Shutdown::Write);
        assert!(read_until_closed(&attacker).is_empty(), "{name}: got an answer");
        assert!(started.elapsed() < Duration::from_secs(10), "{name}: kept the listener busy for {:?}", started.elapsed());
    }
    wait_until("every connection is over", || here.open_connections() == 0);
    assert!(here.clips().is_empty());
    assert_eq!(here.node.budget.used(), 0, "the memory taken for the attacks was given back");
    assert!(here.notices().is_empty(), "{:?}", here.notices());

    // It still works.
    let friend = Computer::new("friend");
    let id = friend.add(&ClipContent::from_text("still there?"));
    friend.node.send_to(vec![id], &here.address()).unwrap();
    here.wait_for_clips(1);
}

#[test]
fn a_sender_that_goes_quiet_is_dropped_after_the_time_out() {
    let impatient = Tuning { io_timeout: Duration::from_millis(300), ..tuning() };
    let here = Computer::with("here", impatient, |_| {});
    // Says nothing at all.
    let started = Instant::now();
    let silent = raw_connection(&here);
    assert!(read_until_closed(&silent).is_empty());
    assert!(started.elapsed() >= Duration::from_millis(250), "hung up before the time-out: {:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    // Starts a clip and stops in the middle of it.
    let started = Instant::now();
    let mut stalled = raw_connection(&here);
    stalled.write_all(&record(&SendInfo::new(SendType::Start))).unwrap();
    stalled.write_all(&record(&SendInfo::new(SendType::End))[..100]).unwrap();
    assert!(read_until_closed(&stalled).is_empty());
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    wait_until("both connections are over", || here.open_connections() == 0);
    assert!(here.clips().is_empty());
}

#[test]
fn a_sender_that_trickles_bytes_is_cut_off_at_the_time_limit() {
    // Every byte arrives well within the time-out for one read; the connection as a whole
    // still may not take longer than its limit.
    let limited = Tuning { io_timeout: Duration::from_millis(500), session_timeout: Duration::from_millis(900), ..tuning() };
    let here = Computer::with("here", limited, |_| {});
    let started = Instant::now();
    let mut slow = raw_connection(&here);
    let bytes = record(&SendInfo::new(SendType::Start));
    let mut cut_off = false;
    for byte in bytes.iter().take(200) {
        if slow.write_all(&[*byte]).is_err() {
            cut_off = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        if here.open_connections() == 0 && started.elapsed() > Duration::from_millis(500) {
            cut_off = true;
            break;
        }
    }
    assert!(cut_off, "the connection was served for {:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(6), "{:?}", started.elapsed());
}

#[test]
fn only_so_many_connections_are_served_at_once() {
    let small = Tuning { max_connections: 2, ..tuning() };
    let here = Computer::with("here", small, |_| {});
    let first = raw_connection(&here);
    let second = raw_connection(&here);
    wait_until("both are being served", || here.open_connections() == 2);
    // The third is closed straight away, the first two stay.
    let started = Instant::now();
    let third = raw_connection(&here);
    assert!(read_until_closed(&third).is_empty());
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert_eq!(here.open_connections(), 2);

    // A real sender is turned away while they are there, and finds out.
    let friend = Computer::new("friend");
    let id = friend.add(&ClipContent::from_text("is there room?"));
    friend.node.send_to(vec![id], &here.address()).unwrap();
    friend.wait_for_notice(|n| n.error && n.text.starts_with("Error sending data to"));
    assert!(here.clips().is_empty());

    // When one leaves there is room again.
    drop(first);
    wait_until("a place is free", || here.open_connections() == 1);
    friend.node.send_to(vec![id], &here.address()).unwrap();
    here.wait_for_clips(1);
    drop(second);
}

#[test]
fn a_sender_that_fails_the_password_has_to_wait() {
    let strict = Tuning { throttle: true, ..tuning() };
    let here = Computer::with("here", strict, |_| {});
    let stranger = Computer::with("stranger", tuning(), |net| net.password = "a guess".into());
    let id = stranger.add(&ClipContent::from_text("guessing"));
    stranger.node.send_to(vec![id], &here.address()).unwrap();
    stranger.wait_for_notice(|n| n.error);
    wait_until("the failure is noted", || lock(&here.node.throttle).entries.len() == 1);
    {
        let throttle = lock(&here.node.throttle);
        assert_eq!((throttle.entries[0].ip, throttle.entries[0].failures), (IpAddr::V4(Ipv4Addr::LOCALHOST), 1));
        assert!(throttle.entries[0].blocked_until > throttle.entries[0].last_failure);
    }

    // While it waits, even the right password is not looked at: the connection is closed
    // unread. (The wait is stretched here so that a slow machine cannot outlast it.)
    lock(&here.node.throttle).entries[0].blocked_until = Instant::now() + Duration::from_secs(600);
    let friend = Computer::new("friend");
    let good = friend.add(&ClipContent::from_text("from a friend at the same address"));
    friend.node.send_to(vec![good], &here.address()).unwrap();
    friend.wait_for_notice(|n| n.error && n.text.starts_with("Error sending data to"));
    assert!(here.clips().is_empty());
    assert_eq!(here.open_connections(), 0);

    // When the wait is over it is let in again, and forgiven.
    lock(&here.node.throttle).entries[0].blocked_until = Instant::now();
    friend.node.send_to(vec![good], &here.address()).unwrap();
    here.wait_for_clips(1);
    assert!(lock(&here.node.throttle).entries.is_empty(), "a sender that got in is forgiven");
}

#[test]
fn a_request_for_files_is_answered_and_nothing_is_kept() {
    let here = Computer::new("here");
    let mut ditto = raw_connection(&here);
    // What Ditto sends when a file clip that came from here is pasted there: the clip
    // again, then the request.
    let hdrop = crypto::encrypt(&[1u8; 40], PASSWORD, 2).unwrap();
    let mut announce = SendInfo { description: "CF_HDROP".into(), parameter1: hdrop.len() as i32, ..SendInfo::new(SendType::DataStart) };
    let mut bytes = record(&SendInfo::new(SendType::Start));
    bytes.extend(record(&announce));
    bytes.extend(hdrop);
    announce.kind = SendType::DataEnd;
    bytes.extend(record(&announce));
    bytes.extend(record(&SendInfo::new(SendType::End)));
    bytes.extend(record(&SendInfo::new(SendType::RequestFiles)));
    ditto.write_all(&bytes).unwrap();
    // The answer is one record: END, with no files before it.
    let mut answer = [0u8; 508];
    ditto.read_exact(&mut answer).unwrap();
    let answer = SendInfo::decode(&crypto::decrypt(&answer, PASSWORD).unwrap()).unwrap();
    assert_eq!((answer.kind, answer.parameter1), (SendType::End, 0));
    ditto.write_all(&record(&SendInfo::new(SendType::Exit))).unwrap();
    assert!(read_until_closed(&ditto).is_empty());
    wait_until("the connection is over", || here.open_connections() == 0);
    assert!(here.clips().is_empty());
    assert!(here.notices().is_empty());
}

#[test]
fn a_file_clip_from_ditto_is_reported_and_not_kept() {
    let here = Computer::new("here");
    let mut ditto = raw_connection(&here);
    let hdrop = crypto::encrypt(&[1u8; 40], PASSWORD, 2).unwrap();
    let mut announce = SendInfo { description: "CF_HDROP".into(), parameter1: hdrop.len() as i32, ..SendInfo::new(SendType::DataStart) };
    let start = SendInfo { description: "Copied File - report.pdf".into(), computer_name: "OFFICE-PC".into(), manual_send: true, ..SendInfo::new(SendType::Start) };
    let mut bytes = record(&start);
    bytes.extend(record(&announce));
    bytes.extend(hdrop);
    announce.kind = SendType::DataEnd;
    bytes.extend(record(&announce));
    bytes.extend(record(&SendInfo { kind: SendType::End, ..start }));
    bytes.extend(record(&SendInfo::new(SendType::Exit)));
    ditto.write_all(&bytes).unwrap();
    assert!(read_until_closed(&ditto).is_empty());
    let told = here.wait_for_notice(|_| true);
    assert_eq!(told, Notice { text: "OFFICE-PC sent copied files. Receiving files is not supported yet.".into(), error: false });
    assert!(here.clips().is_empty());
    assert_eq!(here.received(), 0);
}

// ---- the parts on their own -----------------------------------------------------------------------

#[test]
fn failed_senders_wait_longer_each_time_and_are_forgotten() {
    let ip = |last: u8| IpAddr::V4(Ipv4Addr::new(192, 168, 1, last));
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut throttle = Throttle::default();
    assert!(!throttle.is_blocked(ip(1), at(0)));
    // 1 s after the first failure, 2 s after the second, 4 s after the third.
    throttle.failed(ip(1), at(0));
    assert!(throttle.is_blocked(ip(1), at(1)) && throttle.is_blocked(ip(1), at(999)) && !throttle.is_blocked(ip(1), at(1000)));
    assert!(!throttle.is_blocked(ip(2), at(1)), "other senders are not affected");
    throttle.failed(ip(1), at(1000));
    assert!(throttle.is_blocked(ip(1), at(2999)) && !throttle.is_blocked(ip(1), at(3000)));
    throttle.failed(ip(1), at(3000));
    assert!(throttle.is_blocked(ip(1), at(6999)) && !throttle.is_blocked(ip(1), at(7000)));
    // Never longer than a minute, however often it fails.
    for _ in 0..100 {
        throttle.failed(ip(1), at(10_000));
    }
    assert!(throttle.is_blocked(ip(1), at(69_999)) && !throttle.is_blocked(ip(1), at(70_000)));
    assert_eq!(Throttle::wait_after(u32::MAX), THROTTLE_LONGEST_WAIT);
    assert_eq!(Throttle::wait_after(1), THROTTLE_FIRST_WAIT);
    // Getting in clears the record.
    throttle.succeeded(ip(1));
    assert!(throttle.entries.is_empty());
    // Ten minutes without a failure and it starts from the beginning.
    throttle.failed(ip(3), at(0));
    throttle.failed(ip(3), at(100));
    assert!(!throttle.is_blocked(ip(3), at(100 + 600_000)));
    assert!(throttle.entries.is_empty());
    // The list cannot grow without bound: the oldest failure makes room.
    for n in 0..200u32 {
        throttle.failed(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + n)), at(u64::from(n)));
    }
    assert_eq!(throttle.entries.len(), THROTTLE_MAX_ADDRESSES);
    assert!(throttle.is_blocked(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + 199)), at(200)));
    assert!(!throttle.is_blocked(IpAddr::V4(Ipv4Addr::from(0x0a00_0000)), at(200)));
}

#[test]
fn a_clip_is_recognised_after_a_trip_through_the_clipboard() {
    let text = Echo::of(&ClipContent::from_text("some words\nand more"));
    assert_eq!(text, Echo::of(&ClipContent::from_text("some words\r\nand more\r\n")));
    assert_eq!(text, Echo::of(&ClipContent::from_text("  some words\nand more ")));
    assert_ne!(text, Echo::of(&ClipContent::from_text("some other words")));
    assert!(text.is_recognisable());
    // A picture by its size, as long as there is no text to go by.
    let picture = Echo::of(&ClipContent::from_png(png(40)));
    assert_eq!(picture, Echo::of(&ClipContent::from_png(ditto_core::imaging::thumbnail_png(&png(80), 40, 40).unwrap())));
    assert_ne!(picture, Echo::of(&ClipContent::from_png(png(48))));
    assert_ne!(picture, text);
    assert!(picture.is_recognisable());
    // Nothing to go by: never taken for a clip from a friend.
    assert!(!Echo::of(&ClipContent::from_text("   ")).is_recognisable());
    assert!(!Echo::of(&ClipContent::new()).is_recognisable());
}

#[test]
fn a_link_gives_up_at_its_time_out_and_at_its_deadline() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut far_end = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (stream, _) = listener.accept().unwrap();

    // Nothing arrives: the read ends after the time-out.
    let short = Tuning { io_timeout: Duration::from_millis(150), session_timeout: Duration::from_secs(60), ..tuning() };
    let mut link = Link::new(&stream, &short);
    let started = Instant::now();
    let mut buf = [0u8; 16];
    assert!(matches!(NetError::from(link.read(&mut buf).unwrap_err()), NetError::TimedOut));
    assert!(started.elapsed() >= Duration::from_millis(100) && started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());

    // Bytes keep arriving, each in time: the deadline ends it all the same.
    let limited = Tuning { io_timeout: Duration::from_millis(400), session_timeout: Duration::from_millis(600), ..tuning() };
    let mut link = Link::new(&stream, &limited);
    let started = Instant::now();
    let feeder = std::thread::spawn(move || {
        for _ in 0..40 {
            if far_end.write_all(b"x").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let outcome = loop {
        match link.read(&mut buf) {
            Ok(0) => break "closed",
            Ok(_) => {}
            Err(e) => break if matches!(NetError::from(e), NetError::TimedOut) { "timed out" } else { "failed" },
        }
    };
    assert_eq!(outcome, "timed out");
    assert!(started.elapsed() >= Duration::from_millis(550) && started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert!(link.write(b"y").is_err(), "nothing is written after the deadline either");
    drop(stream);
    feeder.join().unwrap();
}

// ---- with Ditto's own code ----------------------------------------------------------------------

/// A receiver made of Ditto's own code (`harness net-recv`): the program while it runs, the
/// port it listens on and what it has still to say.
fn ditto_receiver(harness: &std::ffi::OsStr, passwords: &str) -> (std::process::Child, u16, io::BufReader<std::process::ChildStdout>) {
    use std::io::BufRead;
    let mut ditto = std::process::Command::new(harness).args(["net-recv", passwords]).stdout(std::process::Stdio::piped()).spawn().expect("the harness could not be started");
    let mut says = io::BufReader::new(ditto.stdout.take().unwrap());
    let mut line = String::new();
    says.read_line(&mut line).unwrap();
    let port = line.trim().strip_prefix("listening ").unwrap_or_else(|| panic!("the harness said {line:?}")).parse().unwrap();
    (ditto, port, says)
}

/// For `tools/net-reference/check.sh`: clips cross in both directions over 127.0.0.1 between
/// this app's listener and sender and Ditto's own socket code. The harness named by
/// `DITTO_RS_NET_REFERENCE_HARNESS` is built from Ditto's `SendSocket.cpp`, `RecieveSocket.cpp`
/// and encryption as they are; what `Client.cpp` and `Server.cpp` do around those is written
/// out in `tools/net-reference/harness_net.cpp`.
#[test]
#[ignore = "needs the harness built by tools/net-reference/build.sh"]
fn clips_cross_between_this_app_and_dittos_own_socket_code() {
    let harness = std::env::var_os("DITTO_RS_NET_REFERENCE_HARNESS").expect("set DITTO_RS_NET_REFERENCE_HARNESS to the harness built by tools/net-reference/build.sh");
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ditto-core/tests/fixtures/net");
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    // Ditto's number of key rounds and the password it starts out with.
    let real = Tuning { key_rounds: crypto::STD_KEY_ROUNDS, ..tuning() };
    let name = "Alexs-MacBook-Pro.local";
    let here = Computer::with(name, real, |net| net.password = "LetMeIn".into());

    // Ditto sends, by hand ("Send To"), the clips of the reference connection.
    let ditto_sends = |password: &str| {
        let mut ditto = std::process::Command::new(&harness);
        ditto.args(["net-send", &here.port().to_string(), password, "23443", "DESKTOP-ABC1234", "10.0.0.7"]);
        ditto.args(["clip", "Bold é", "1"]);
        for (format, file) in [("CF_TEXT", "bold_ansi.data"), ("Rich Text Format", "bold_rtf.data"), ("CF_UNICODETEXT", "bold_text.data"), ("HTML Format", "bold_html.data")] {
            ditto.args(["fmt", format]).arg(fixtures.join(file));
        }
        ditto.args(["clip", "CF_DIB", "1", "fmt", "CF_DIB"]).arg(fixtures.join("image_dib.data"));
        ditto.args(["clip", "Hello from Ditto", "1", "fmt", "CF_UNICODETEXT"]).arg(fixtures.join("text.data"));
        ditto.output().expect("the harness could not be started")
    };
    let sent = ditto_sends("LetMeIn");
    assert!(sent.status.success(), "{}", String::from_utf8_lossy(&sent.stderr));
    let got = here.wait_for_clips(3);
    assert_eq!(got[2], ("Bold é\n(DESKTOP-ABC1234)(127.0.0.1)".to_string(), rich_clip()));
    assert_eq!(got[1].0, "Image 2 × 2\n(DESKTOP-ABC1234)(127.0.0.1)");
    assert!(got[1].1.png().is_some());
    assert_eq!(got[0], ("Hello from Ditto\n(DESKTOP-ABC1234)(127.0.0.1)".to_string(), ClipContent::from_text("Hello from Ditto\r\nGrüße, 你好 ✓")));
    let told = here.wait_for_notice(|n| n.text.starts_with("Received remote clip"));
    assert!(told.text.starts_with("Received remote clip - Hello from Ditto") && !told.error, "{told:?}");

    // With another password nothing is taken, whatever Ditto's sender makes of it.
    ditto_sends("NotThePassword");
    grace();
    assert_eq!((here.clips().len(), here.received()), (3, 3));

    // The app sends by hand to a Ditto that has the password among its receive passwords.
    let clips = [rich_clip(), ClipContent::from_png(png(48)), ClipContent::from_text("Hello from Ditto-RS\nand a second line")];
    let ids: Vec<i64> = clips.iter().map(|clip| here.add(clip)).collect();
    let (mut ditto, port, mut says) = ditto_receiver(&harness, "AnotherPassword,LetMeIn");
    let mut expected = String::new();
    for (&id, clip) in ids.iter().zip(&clips) {
        let description = lock(&here.host.store).summary(id).unwrap().description;
        expected += &format!("clip desc={} computer={} ip=127.0.0.1 manual=1 respondPort={}\n", hex(description.as_bytes()), wire::computer_name(name), wire::respond_port(0, port));
        for (format, data) in wire_formats::to_wire(clip).formats {
            expected += &format!("format name={format} size={} sha256={}\n", data.len(), hex(&Sha256::digest(&data)));
        }
    }
    expected += "kept 3\n";
    here.node.send_to(ids.clone(), &format!("127.0.0.1:{port}")).unwrap();
    let mut kept = String::new();
    says.read_to_string(&mut kept).unwrap();
    assert!(ditto.wait().unwrap().success(), "{kept}");
    assert_eq!(kept, expected);
    here.wait_for_notice(|n| n.text == format!("Sent 3 clips to 127.0.0.1:{port}"));

    // A Ditto with another password keeps nothing, and the app finds out.
    let (mut ditto, port, mut says) = ditto_receiver(&harness, "AnotherPassword");
    here.node.send_to(ids, &format!("127.0.0.1:{port}")).unwrap();
    let mut kept = String::new();
    says.read_to_string(&mut kept).unwrap();
    assert!(!ditto.wait().unwrap().success(), "{kept}");
    assert!(kept.ends_with("kept nothing\n"), "{kept}");
    let told = here.wait_for_notice(|n| n.error);
    assert!(told.text.starts_with(&format!("Error sending data to 127.0.0.1:{port} - ")), "{}", told.text);
}
