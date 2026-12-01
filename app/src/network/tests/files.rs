//! Copied files between whole computers, over 127.0.0.1. Every computer has a data folder of its
//! own that is gone after the test. All of them have the address 127.0.0.1, so who is named and
//! who is not is tried with friends that are somewhere else.

use ditto_core::model::ClipKind;
use ditto_core::net::files::{Progress, asks_for_encryption};
use ditto_core::net::received;
use ditto_core::net::remote::{from_hdrop, to_hdrop};
use ditto_core::net::sent::{SentClip, list_hash};

use super::*;
use crate::network::files::Fetched;

/// Files on a computer: a folder that is gone after the test, and their paths.
struct Files {
    dir: tempfile::TempDir,
    paths: Vec<String>,
}

impl Files {
    fn new(files: &[(&str, &[u8])]) -> Files {
        let dir = tempfile::tempdir().unwrap();
        let paths = files
            .iter()
            .map(|(name, bytes)| {
                let path = dir.path().join(name);
                std::fs::write(&path, bytes).unwrap();
                path.to_str().unwrap().to_string()
            })
            .collect();
        Files { dir, paths }
    }

    fn clip(&self) -> ClipContent {
        ClipContent::from_files(&self.paths)
    }
}

/// Whoever waits for a fetch: notes what it is told, and cancels when it was told to.
#[derive(Default)]
struct Watcher {
    told: Mutex<Vec<String>>,
    cancel: AtomicBool,
    cancel_at: Option<&'static str>,
    socket: Mutex<Option<TcpStream>>,
}

impl Watcher {
    fn cancelling_at(stage: &'static str) -> Watcher {
        Watcher { cancel_at: Some(stage), ..Watcher::default() }
    }

    fn told(&self) -> Vec<String> {
        lock(&self.told).clone()
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(socket) = lock(&self.socket).as_ref() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

impl Watch for Watcher {
    fn stage(&self, stage: Stage<'_>) {
        let text = match stage {
            Stage::Connecting => "connecting".to_string(),
            Stage::Requesting => "requesting".to_string(),
            Stage::Copying(Progress { number, count, name, done, size }) => format!("file {number} of {count}: {name} {done}/{size}"),
        };
        if self.cancel_at.is_some_and(|at| text.starts_with(at)) {
            self.cancel();
        }
        lock(&self.told).push(text);
    }
    fn connected(&self, stream: &TcpStream) {
        *lock(&self.socket) = stream.try_clone().ok();
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// A computer whose friend the others are: they all are at this address.
fn befriended(name: &str) -> Computer {
    with_friend(name, tuning())
}

fn with_friend(name: &str, tuning: Tuning) -> Computer {
    Computer::with(name, tuning, |net| net.friends = vec![Friend { address: "127.0.0.1".into(), description: String::new(), send_all: false }])
}

impl Computer {
    /// Its newest clip, as files of another computer.
    fn newest_remote(&self) -> RemoteFiles {
        self.clips()[0].1.remote_files().expect("a clip of remote files")
    }

    fn fetch(&self, remote: &RemoteFiles) -> Result<Fetched, FetchError> {
        self.node.fetch_files(remote, &Watcher::default())
    }

    /// Fetch, and read what has come: name and contents.
    fn fetch_contents(&self, remote: &RemoteFiles) -> Vec<(String, Vec<u8>)> {
        let fetched = self.fetch(remote).unwrap();
        fetched.files.iter().map(|path| (Path::new(path).file_name().unwrap().to_str().unwrap().to_string(), std::fs::read(path).unwrap())).collect()
    }

    /// Why a fetch brought nothing.
    fn refusal(&self, remote: &RemoteFiles) -> String {
        match self.fetch(remote) {
            Err(FetchError::Failed(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    fn received_folder(&self) -> PathBuf {
        self.host.dir.path().join(received::FOLDER)
    }

    /// How many fetches have left their files here.
    fn fetches_kept(&self) -> usize {
        std::fs::read_dir(self.received_folder()).map_or(0, |entries| entries.count())
    }

    /// Send the clip of `files` to another computer, and wait until it is there.
    fn send_files(&self, files: &Files, to: &Computer) -> i64 {
        let before = to.clips().len();
        let id = self.add(&files.clip());
        self.node.send_to(vec![id], &to.address()).unwrap();
        to.wait_for_clips(before + 1);
        self.wait_for_notice(|n| n.text.starts_with("Sent to"));
        id
    }
}

fn record_with(info: SendInfo) -> Vec<u8> {
    record(&info)
}

/// What a Ditto that pastes a clip of files sends to the computer they are on.
fn ditto_request(files: &[String]) -> Vec<u8> {
    let hdrop = crypto::encrypt(&to_hdrop(files), PASSWORD, 2).unwrap();
    let mut announce = SendInfo { description: "CF_HDROP".into(), parameter1: hdrop.len() as i32, ..SendInfo::new(SendType::DataStart) };
    let mut bytes = record(&SendInfo::new(SendType::Start));
    bytes.extend(record(&announce));
    bytes.extend(hdrop);
    announce.kind = SendType::DataEnd;
    bytes.extend(record(&announce));
    bytes.extend(record(&SendInfo::new(SendType::End)));
    bytes.extend(record(&SendInfo::new(SendType::RequestFiles)));
    bytes
}

fn read_record(stream: &mut TcpStream) -> SendInfo {
    let mut message = [0u8; 508];
    stream.read_exact(&mut message).unwrap();
    SendInfo::decode(&crypto::decrypt(&message, PASSWORD).unwrap()).unwrap()
}

/// Ask a computer for files the way a Ditto does. Returns what it answers: the paths and contents.
fn ask_as_ditto(computer: &Computer, files: &[String]) -> Vec<(String, Vec<u8>)> {
    let mut ditto = raw_connection(computer);
    ditto.write_all(&ditto_request(files)).unwrap();
    let mut got = Vec::new();
    loop {
        let info = read_record(&mut ditto);
        match info.kind {
            SendType::Start => {}
            SendType::DataStart => {
                assert!(!asks_for_encryption(&info));
                let mut bytes = vec![0u8; info.parameter1 as usize];
                ditto.read_exact(&mut bytes).unwrap();
                got.push((info.description, bytes));
                assert_eq!(read_record(&mut ditto).kind, SendType::DataEnd);
            }
            SendType::End => break,
            other => panic!("{other:?}"),
        }
    }
    ditto.write_all(&record(&SendInfo::new(SendType::Exit))).unwrap();
    assert!(read_until_closed(&ditto).is_empty());
    got
}

/// A clip of files as a Ditto sends it.
fn ditto_file_clip(files: &[String], description: &str) -> Vec<u8> {
    let hdrop = crypto::encrypt(&to_hdrop(files), PASSWORD, 2).unwrap();
    let mut announce = SendInfo { description: "CF_HDROP".into(), parameter1: hdrop.len() as i32, ..SendInfo::new(SendType::DataStart) };
    let start = SendInfo { description: description.into(), computer_name: "OFFICE-PC".into(), ip: "10.9.8.7".into(), manual_send: true, respond_port: 23444, ..SendInfo::new(SendType::Start) };
    let mut bytes = record(&start);
    bytes.extend(record(&announce));
    bytes.extend(hdrop);
    announce.kind = SendType::DataEnd;
    bytes.extend(record(&announce));
    bytes.extend(record_with(SendInfo { kind: SendType::End, ..start }));
    bytes.extend(record(&SendInfo::new(SendType::Exit)));
    bytes
}

/// A computer that lets a connection in and then does with it what it is told to.
fn impostor(act: impl FnOnce(TcpStream) + Send + 'static) -> (u16, JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        act(stream);
    });
    (port, thread)
}

fn remote_at(port: u16, files: &[&str]) -> RemoteFiles {
    RemoteFiles { computer: "OFFICE-PC".into(), address: Ipv4Addr::LOCALHOST, port, friend: String::new(), files: files.iter().map(|f| f.to_string()).collect() }
}

// ---- there and back -------------------------------------------------------------------------------------

#[test]
fn copied_files_cross_between_two_computers() {
    let mac = befriended("mac-mini.local");
    let pc = befriended("OFFICE-PC");
    let large: Vec<u8> = (0..700_000u32).map(|n| (n * 7 % 251) as u8).collect();
    let files = Files::new(&[("report.pdf", b"%PDF"), ("Grüße ✓.txt", "Grüße".as_bytes()), ("empty", b""), ("large.bin", &large)]);
    mac.send_files(&files, &pc);

    // What has come is a list, and nothing but a list.
    let (description, content) = pc.clips().remove(0);
    assert_eq!(content.kind(), ClipKind::Files);
    assert_eq!(content.format_names(), vec!["remote_files"]);
    assert!(content.files().is_empty(), "they are not files of this computer");
    assert_eq!(description, format!("{}\n(MAC-MINI)(127.0.0.1)", files.clip().description(500)));
    let remote = content.remote_files().unwrap();
    assert_eq!(remote, RemoteFiles { computer: "MAC-MINI".into(), address: Ipv4Addr::LOCALHOST, port: mac.port(), friend: "127.0.0.1".into(), files: files.paths.clone() });
    let told = pc.wait_for_notice(|n| n.text.starts_with("Received remote clip"));
    assert!(!told.error);
    // Nothing is fetched before it is asked for.
    grace();
    assert_eq!(pc.fetches_kept(), 0);
    assert!(!pc.received_folder().exists());

    let watcher = Watcher::default();
    let fetched = pc.node.fetch_files(&remote, &watcher).unwrap();
    assert_eq!(fetched.missing, 0);
    let names: Vec<&str> = fetched.files.iter().map(|path| Path::new(path).file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, vec!["report.pdf", "Grüße ✓.txt", "empty", "large.bin"]);
    for (path, original) in fetched.files.iter().zip(&files.paths) {
        assert!(Path::new(path).starts_with(pc.received_folder()), "{path}");
        assert_eq!(std::fs::read(path).unwrap(), std::fs::read(original).unwrap());
        let (here, there) = (std::fs::metadata(path).unwrap().modified().unwrap(), std::fs::metadata(original).unwrap().modified().unwrap());
        assert!(here.duration_since(there).unwrap_or_else(|e| e.duration()) < Duration::from_secs(2));
    }
    let told = watcher.told();
    assert_eq!(told[..3], ["connecting", "requesting", "file 1 of 4: report.pdf 0/4"]);
    assert_eq!(told.last().unwrap(), "file 4 of 4: large.bin 700000/700000");
    // Fetched as often as it is pasted, each time into a folder of its own.
    assert_ne!(pc.fetch(&remote).unwrap().files, fetched.files);
    assert_eq!(pc.fetches_kept(), 2);
    assert_eq!((mac.clips().len(), pc.clips().len()), (1, 1), "asking for files leaves no clip anywhere");
}

#[test]
fn the_same_files_cross_with_dittos_own_number_of_key_rounds() {
    let real = Tuning { key_rounds: crypto::STD_KEY_ROUNDS, ..tuning() };
    let sender = with_friend("sender", real.clone());
    let receiver = with_friend("receiver", real);
    let files = Files::new(&[("a.txt", b"A"), ("b.txt", b"BB")]);
    sender.send_files(&files, &receiver);
    assert_eq!(receiver.fetch_contents(&receiver.newest_remote()), vec![("a.txt".to_string(), b"A".to_vec()), ("b.txt".to_string(), b"BB".to_vec())]);
}

#[test]
fn a_clip_with_text_and_files_keeps_both() {
    let sender = befriended("sender");
    let receiver = befriended("receiver");
    let files = Files::new(&[("a.txt", b"A")]);
    let id = sender.add(&files.clip().with(formats::TEXT, b"a.txt".to_vec()));
    sender.node.send_to(vec![id], &receiver.address()).unwrap();
    let content = receiver.wait_for_clips(1).remove(0).1;
    assert_eq!(content.text(), Some("a.txt"));
    assert_eq!(receiver.fetch_contents(&content.remote_files().unwrap()).len(), 1);
}

#[test]
fn files_that_are_gone_are_missing_and_the_rest_comes() {
    let sender = befriended("sender");
    let receiver = befriended("receiver");
    let files = Files::new(&[("a.txt", b"A"), ("b.txt", b"B"), ("c.txt", b"C")]);
    sender.send_files(&files, &receiver);
    std::fs::remove_file(&files.paths[1]).unwrap();
    let fetched = receiver.fetch(&receiver.newest_remote()).unwrap();
    assert_eq!((fetched.files.len(), fetched.missing), (2, 1));
    // All of them gone: that is an error, and nothing is left behind.
    std::fs::remove_file(&files.paths[0]).unwrap();
    std::fs::remove_file(&files.paths[2]).unwrap();
    let kept = receiver.fetches_kept();
    assert_eq!(receiver.refusal(&receiver.newest_remote()), "Error receiving files - the other computer sent no files: they are folders or no longer there");
    assert_eq!(receiver.fetches_kept(), kept);
}

#[test]
fn every_copy_of_files_goes_to_the_friends_marked_send_all_copies() {
    let friend = befriended("friend");
    let me = Computer::with("me", tuning(), |net| net.friends = vec![friend.friend(true)]);
    let files = Files::new(&[("a.txt", b"A")]);
    assert!(me.copy(&files.clip()));
    friend.wait_for_clips(1);
    assert_eq!(friend.fetch_contents(&friend.newest_remote()), vec![("a.txt".to_string(), b"A".to_vec())]);
    assert!(me.notices().is_empty() && friend.notices().is_empty());
    // What cannot be sent is skipped without a word: folders, and everything while nobody could
    // come and fetch it.
    assert!(me.copy(&ClipContent::from_files(&[files.dir.path().to_str().unwrap().into()])));
    me.configure(|net| net.receive = false);
    let others = Files::new(&[("b.txt", b"B")]);
    assert!(me.copy(&others.clip()));
    assert!(me.copy(&ClipContent::from_text("after the files")));
    friend.wait_for_clips(2);
    assert_eq!(friend.clips()[0].1, ClipContent::from_text("after the files"));
    assert!(me.notices().is_empty(), "{:?}", me.notices());
}

#[test]
fn fetched_files_that_come_back_as_a_copy_are_not_sent_on() {
    // They are put on the clipboard in a way the watcher skips. Should that be lost, "Send All
    // Copies" must not send them on.
    let sender = befriended("sender");
    let receiver = Computer::with("receiver", tuning(), |net| net.friends = vec![sender.friend(true)]);
    let files = Files::new(&[("a.txt", b"A")]);
    sender.send_files(&files, &receiver);
    let fetched = ClipContent::from_files(&receiver.fetch(&receiver.newest_remote()).unwrap().files);
    receiver.node.fetched_for_clipboard(&fetched);
    assert!(!receiver.copy(&fetched));
    grace();
    assert_eq!(sender.received(), 0);
}

// ---- with a Ditto -------------------------------------------------------------------------------------------

#[test]
fn a_file_clip_from_ditto_is_kept_as_a_list_of_its_files() {
    let here = befriended("here");
    let mut ditto = raw_connection(&here);
    let files = vec!["C:\\Users\\alex\\report.pdf".to_string(), "C:\\Users\\alex\\b.txt".to_string()];
    ditto.write_all(&ditto_file_clip(&files, "Copied Files - report.pdf - C:\\Users\\alex\\report.pdf\nb.txt - C:\\Users\\alex\\b.txt\n")).unwrap();
    assert!(read_until_closed(&ditto).is_empty(), "the receiver answers nothing");
    let (description, content) = here.wait_for_clips(1).remove(0);
    assert_eq!(description, "C:\\Users\\alex\\report.pdf\nC:\\Users\\alex\\b.txt\n(OFFICE-PC)(127.0.0.1)");
    // Where it came from is the address of the connection, not the one the sender claims.
    assert_eq!(content.remote_files(), Some(RemoteFiles { computer: "OFFICE-PC".into(), address: Ipv4Addr::LOCALHOST, port: 23444, friend: "127.0.0.1".into(), files }));
    assert_eq!(here.received(), 1);
}

#[test]
fn a_list_that_is_none_leaves_no_clip() {
    let here = befriended("here");
    for hdrop in [vec![1u8; 40], to_hdrop(&[]), vec![0xff; 600]] {
        let hdrop = crypto::encrypt(&hdrop, PASSWORD, 2).unwrap();
        let announce = SendInfo { description: "CF_HDROP".into(), parameter1: hdrop.len() as i32, ..SendInfo::new(SendType::DataStart) };
        let end = record_with(SendInfo { kind: SendType::DataEnd, ..announce.clone() });
        let mut ditto = raw_connection(&here);
        let bytes = [record(&SendInfo::new(SendType::Start)), record(&announce), hdrop, end, record(&SendInfo::new(SendType::End)), record(&SendInfo::new(SendType::Exit))].concat();
        ditto.write_all(&bytes).unwrap();
        assert!(read_until_closed(&ditto).is_empty());
    }
    wait_until("the connections are over", || here.open_connections() == 0);
    assert!(here.clips().is_empty() && here.notices().is_empty());
}

#[test]
fn a_ditto_gets_the_files_of_a_clip_that_was_sent_to_it() {
    let here = befriended("here");
    // A Ditto takes the clip: whoever listens there.
    let ditto = befriended("OFFICE-PC");
    let files = Files::new(&[("report.pdf", b"%PDF"), ("b.txt", b"B")]);
    let id = here.send_files(&files, &ditto);
    // What it shows of the clip is in its own words.
    let sent = here.node.prepare(id).unwrap();
    assert_eq!(sent.description, format!("Copied Files - report.pdf - {}\nb.txt - {}\n", files.paths[0], files.paths[1]));
    let hdrop = &sent.formats.iter().find(|(name, _)| name == "CF_HDROP").unwrap().1;
    assert_eq!(from_hdrop(hdrop), Some(files.paths.clone()));

    // It is pasted there: Ditto sends the list back and asks for the files.
    let got = ask_as_ditto(&here, &files.paths);
    assert_eq!(got, vec![(files.paths[0].clone(), b"%PDF".to_vec()), (files.paths[1].clone(), b"B".to_vec())]);
    // Windows rounds the size of clipboard data up, so its list may be longer than ours was.
    let mut rounded = to_hdrop(&files.paths);
    rounded.extend_from_slice(&[0x5a; 11]);
    assert_eq!(from_hdrop(&rounded), Some(files.paths.clone()));
    assert_eq!(here.clips().len(), 1, "the request leaves no clip");
    wait_until("the connection is over", || here.open_connections() == 0);
    assert_eq!(here.node.serving.load(Ordering::SeqCst), 0);
}

// ---- who gets which files -------------------------------------------------------------------------------------

#[test]
fn nobody_gets_a_file_by_naming_it() {
    let here = befriended("here");
    let friend = befriended("friend");
    let files = Files::new(&[("a.txt", b"A"), ("secret.txt", b"secret")]);
    let [a, secret] = [files.paths[0].clone(), files.paths[1].clone()];
    // "secret.txt" was copied here, and it is in the history. It was sent to nobody.
    let only_a = Files { dir: tempfile::tempdir().unwrap(), paths: vec![a.clone()] };
    here.add(&ClipContent::from_files(std::slice::from_ref(&secret)));
    here.send_files(&only_a, &friend);

    assert_eq!(ask_as_ditto(&here, std::slice::from_ref(&a)).len(), 1);
    let folder = files.dir.path().to_str().unwrap();
    for list in [
        vec![secret.clone()],
        vec![a.clone(), secret.clone()],
        vec![secret.clone(), a.clone()],
        vec![a.clone(), a.clone()],
        vec!["/etc/passwd".into()],
        vec!["C:\\Windows\\win.ini".into()],
        vec![format!("{folder}/../{}/a.txt", Path::new(folder).file_name().unwrap().to_str().unwrap())],
        vec![format!("{folder}/./a.txt")],
        vec![format!("{a} ")],
        vec![a.to_uppercase()],
        vec![here.host.dir.path().join(sent::FILE).to_str().unwrap().into()],
    ] {
        assert!(ask_as_ditto(&here, &list).is_empty(), "{list:?} was handed out");
    }
    assert!(here.notices().iter().all(|n| !n.error));
}

#[test]
fn a_clip_that_came_from_outside_gives_no_claim_to_files_here() {
    // The attack: send a clip that names a file of the other computer, then ask for "its" files.
    let here = befriended("here");
    let files = Files::new(&[("id_ed25519", b"the key")]);
    let mut attacker = raw_connection(&here);
    attacker.write_all(&ditto_file_clip(&files.paths, "Copied File - id_ed25519")).unwrap();
    assert!(read_until_closed(&attacker).is_empty());
    here.wait_for_clips(1);
    assert!(ask_as_ditto(&here, &files.paths).is_empty());
    // Nor can the user be made to pass it on: it is not a clip of files that are here.
    let other = befriended("other");
    let id = lock(&here.host.store).list(&ListQuery { limit: 1, ..Default::default() }).unwrap().items[0].id;
    here.node.send_to(vec![id], &other.address()).unwrap();
    let told = here.wait_for_notice(|n| n.error);
    assert_eq!(told.text, "These files are on another computer. They can only be sent from there.");
    assert!(ask_as_ditto(&here, &files.paths).is_empty());
    grace();
    assert!(other.clips().is_empty());
    // And pasting it here asks the computer it came from, which is not this one.
    assert!(here.clips()[0].1.files().is_empty());
}

#[test]
fn deleting_the_clip_ends_it() {
    let here = befriended("here");
    let friend = befriended("friend");
    let files = Files::new(&[("a.txt", b"A")]);
    let id = here.send_files(&files, &friend);
    assert_eq!(ask_as_ditto(&here, &files.paths).len(), 1);
    lock(&here.host.store).delete_clips(&[id]).unwrap();
    assert!(ask_as_ditto(&here, &files.paths).is_empty());
    // The same files copied again are another clip, which was sent to nobody.
    here.add(&files.clip());
    assert!(ask_as_ditto(&here, &files.paths).is_empty());
    assert!(friend.refusal(&friend.newest_remote()).starts_with("Error receiving files - the other computer sent no files"));
}

#[test]
fn a_computer_that_is_no_longer_named_gets_nothing() {
    let here = befriended("here");
    let friend = befriended("friend");
    here.configure(|net| net.friends = vec![friend.friend(false)]);
    let files = Files::new(&[("a.txt", b"A")]);
    here.send_files(&files, &friend);
    assert_eq!(ask_as_ditto(&here, &files.paths).len(), 1);
    here.configure(|net| net.friends.clear());
    assert!(ask_as_ditto(&here, &files.paths).is_empty());

    // Sent once to a name that was typed for the occasion: that computer gets these files, as
    // long as the clip is there. It is on no list that it could be taken off.
    let others = Files::new(&[("b.txt", b"B")]);
    let id = here.send_files(&others, &friend);
    assert_eq!(ask_as_ditto(&here, &others.paths).len(), 1);
    assert!(ask_as_ditto(&here, &files.paths).is_empty(), "and no others");
    lock(&here.host.store).delete_clips(&[id]).unwrap();
    assert!(ask_as_ditto(&here, &others.paths).is_empty());
}

#[test]
fn only_the_computer_a_clip_was_sent_to_gets_its_files() {
    let here = befriended("here");
    let files = Files::new(&[("a.txt", b"A")]);
    let id = here.add(&files.clip());
    let net = || here.host.settings().network;
    let sent_to = |to: &str, address: [u8; 4]| SentClip { clip: id, list: list_hash(&files.paths), to: to.into(), address: address.into(), once: false };
    let (peer, other) = (Ipv4Addr::new(192, 168, 1, 23), Ipv4Addr::new(192, 168, 1, 99));
    here.configure(|net| net.friends = ["office-pc", "192.168.1.99", "laptop:5000"].iter().map(|a| Friend { address: a.to_string(), ..Friend::default() }).collect());

    lock(&here.node.sent).add(sent_to("office-pc", [192, 168, 1, 23]));
    let may_have = |peer: Ipv4Addr| here.node.may_have(peer, &files.paths, &net()).map(drop);
    assert_eq!(may_have(peer), Ok(()));
    assert_eq!(may_have(other), Err("they were sent to another computer"));
    // It has another address today, under the same name.
    let moved = Ipv4Addr::new(192, 168, 1, 40);
    assert!(may_have(moved).is_err());
    lock(&here.host.names).push(("office-pc".into(), moved));
    assert_eq!(may_have(moved), Ok(()));
    // Another name that leads to an address is another computer.
    lock(&here.host.names).push(("laptop".into(), other));
    assert!(may_have(other).is_err());
    lock(&here.node.sent).add(sent_to("laptop:5000", [10, 0, 0, 1]));
    assert_eq!(may_have(other), Ok(()));
    // Not without the settings that the network side needs.
    here.configure(|net| net.receive = false);
    assert_eq!(may_have(peer), Err("receiving is off"));
    here.configure(|net| {
        net.receive = true;
        net.password.clear();
    });
    assert!(may_have(peer).is_err());
    here.configure(|net| net.password = PASSWORD.into());
    assert_eq!(may_have(peer), Ok(()));
    // The clip is another one by now: it is compared with what it holds today.
    lock(&here.host.store).replace_content(id, &ClipContent::from_text("no files"), 500).unwrap();
    assert_eq!(may_have(peer), Err("the clip is no longer in the history"));
    assert_eq!(here.node.may_have(peer, &[], &net()).map(drop), Err("no clip with these files was sent to anybody"));
}

#[test]
fn what_was_sent_to_whom_outlasts_a_restart() {
    let here = befriended("here");
    let friend = befriended("friend");
    let files = Files::new(&[("a.txt", b"A")]);
    here.send_files(&files, &friend);
    here.configure(|net| net.receive = false);
    let again = Computer { host: here.host.clone(), node: Node::new(here.host.clone(), tuning()) };
    again.configure(|net| net.receive = true);
    assert_eq!(ask_as_ditto(&again, &files.paths).len(), 1);
    // Without the note, nobody gets anything.
    std::fs::remove_file(here.host.dir.path().join(sent::FILE)).unwrap();
    let forgetful = Computer { host: here.host.clone(), node: Node::new(here.host.clone(), tuning()) };
    forgetful.node.apply_settings();
    assert!(ask_as_ditto(&forgetful, &files.paths).is_empty());
}

#[test]
fn what_cannot_be_had_any_more_is_forgotten() {
    let here = befriended("here");
    let friend = befriended("friend");
    here.configure(|net| net.friends = vec![friend.friend(false)]);
    let files = Files::new(&[("a.txt", b"A"), ("b.txt", b"B")]);
    let one = |at: usize| Files { dir: tempfile::tempdir().unwrap(), paths: vec![files.paths[at].clone()] };
    let first = here.send_files(&one(0), &friend);
    lock(&here.host.store).delete_clips(&[first]).unwrap();
    here.send_files(&one(1), &friend);
    let known: Vec<String> = lock(&here.node.sent).clips().iter().map(|sent| sent.list.clone()).collect();
    assert_eq!(known, vec![list_hash(&files.paths[1..])], "the clip that was deleted need not be remembered");
    // A clip without files is not remembered at all.
    let text = here.add(&ClipContent::from_text("text"));
    here.node.send_to(vec![text], &friend.address()).unwrap();
    friend.wait_for_clips(3);
    assert_eq!(lock(&here.node.sent).clips().len(), 1);
}

#[test]
fn only_so_many_get_files_at_once() {
    let here = with_friend("here", Tuning { max_serving: 1, ..tuning() });
    let friend = befriended("friend");
    // Far more than fits into the buffers between the two: the first one is kept waiting.
    let files = Files::new(&[("large.bin", &vec![7u8; 24 << 20])]);
    here.send_files(&files, &friend);
    let mut slow = raw_connection(&here);
    slow.write_all(&ditto_request(&files.paths)).unwrap();
    assert_eq!(read_record(&mut slow).kind, SendType::Start);
    wait_until("the first is being served", || here.node.serving.load(Ordering::SeqCst) == 1);
    assert!(ask_as_ditto(&here, &files.paths).is_empty(), "the second gets none");
    drop(slow);
    wait_until("the place is free", || here.node.serving.load(Ordering::SeqCst) == 0);
    assert_eq!(ask_as_ditto(&here, &files.paths)[0].1.len(), 24 << 20);
}

#[test]
fn switching_receiving_off_ends_what_is_being_sent() {
    let here = befriended("here");
    let friend = befriended("friend");
    let files = Files::new(&[("large.bin", &vec![7u8; 24 << 20])]);
    here.send_files(&files, &friend);
    let mut slow = raw_connection(&here);
    slow.write_all(&ditto_request(&files.paths)).unwrap();
    assert_eq!(read_record(&mut slow).kind, SendType::Start);
    here.configure(|net| net.receive = false);
    assert!(read_until_closed(&slow).len() < 24 << 20, "the connection is closed in the middle of the file");
    wait_until("nothing is being sent", || here.node.serving.load(Ordering::SeqCst) == 0);
    // And the other end is told why it got nothing.
    let error = friend.refusal(&friend.newest_remote());
    assert!(error.starts_with("Error Opening Connection to HERE (127.0.0.1) - "), "{error}");
}

#[test]
fn what_ends_a_grant_also_ends_what_is_being_sent() {
    type Change = fn(&Computer, i64);
    let changes: [(&str, Change); 3] = [
        ("the clip is deleted", |here, id| lock(&here.host.store).delete_clips(&[id]).map(drop).unwrap()),
        ("the computer is taken off the list", |here, _| here.configure(|net| net.friends.clear())),
        ("nothing is changed", |_, _| ()),
    ];
    let size = 24 << 20;
    for (what, change) in changes {
        let here = befriended("here");
        let friend = befriended("friend");
        here.configure(|net| net.friends = vec![friend.friend(false)]);
        let files = Files::new(&[("large.bin", &vec![7u8; size])]);
        let id = here.send_files(&files, &friend);
        let mut slow = raw_connection(&here);
        slow.write_all(&ditto_request(&files.paths)).unwrap();
        assert_eq!(read_record(&mut slow).kind, SendType::Start);
        // It is looked now and then, not at every piece.
        std::thread::sleep(Duration::from_millis(400));
        change(&here, id);
        if what == "nothing is changed" {
            slow.write_all(&record(&SendInfo::new(SendType::Exit))).unwrap();
            assert!(read_until_closed(&slow).len() > size);
        } else {
            assert!(read_until_closed(&slow).len() < size, "{what}, and the file was sent all the same");
        }
        wait_until("nothing is being sent", || here.node.serving.load(Ordering::SeqCst) == 0);
    }
}

// ---- sending ------------------------------------------------------------------------------------------------------

#[test]
fn files_are_only_sent_when_they_can_be_fetched() {
    let here = befriended("here");
    let other = befriended("other");
    let files = Files::new(&[("a.txt", b"A")]);
    let clip = here.add(&files.clip());
    let text = here.add(&ClipContent::from_text("and some text"));

    // Nobody could come and fetch them.
    here.configure(|net| net.receive = false);
    here.node.send_to(vec![clip], &other.address()).unwrap();
    let why = "Copied files are only exchanged while receiving clips is switched on in Options - Friends.";
    assert_eq!(here.wait_for_notice(|n| n.error), Notice { text: why.into(), error: true });
    // Among other clips they are left out, and the user is told.
    here.node.send_to(vec![clip, text], &other.address()).unwrap();
    let told = here.wait_for_notice(|n| !n.error);
    assert_eq!(told.text, format!("Sent to {} - {why}", other.address()));
    assert_eq!(other.wait_for_clips(1)[0].1, ClipContent::from_text("and some text"));
    assert!(lock(&here.node.sent).clips().is_empty());

    // Only folders, or files that are gone.
    here.configure(|net| net.receive = true);
    for paths in [vec![files.dir.path().to_str().unwrap().to_string()], vec!["/no/such/file".to_string(), "C:\\no\\such\\file".to_string()]] {
        lock(&here.host.notices).clear();
        let id = here.add(&ClipContent::from_files(&paths));
        here.node.send_to(vec![id], &other.address()).unwrap();
        assert_eq!(here.wait_for_notice(|n| n.error).text, "Folders and files that are no longer there cannot be sent.");
    }
    // More than anybody would take.
    lock(&here.host.notices).clear();
    let many: Vec<String> = (0..1001).map(|n| format!("{}/{n}", files.dir.path().display())).collect();
    let id = here.add(&ClipContent::from_files(&many));
    here.node.send_to(vec![id], &other.address()).unwrap();
    assert_eq!(here.wait_for_notice(|n| n.error).text, "At most 1000 copied files can be sent at once.");
    // A clip with text as well is sent as text.
    lock(&here.host.notices).clear();
    let both = here.add(&ClipContent::from_files(&[files.dir.path().to_str().unwrap().into()]).with(formats::TEXT, b"a folder".to_vec()));
    here.node.send_to(vec![both], &other.address()).unwrap();
    assert!(here.wait_for_notice(|n| !n.error).text.ends_with("Folders and files that are no longer there cannot be sent."));
    assert_eq!(other.wait_for_clips(2)[0].1, ClipContent::from_text("a folder"));
}

// ---- fetching -----------------------------------------------------------------------------------------------------

#[test]
fn files_are_only_fetched_from_computers_the_user_has_named() {
    let sender = befriended("sender");
    let receiver = Computer::new("receiver");
    let files = Files::new(&[("a.txt", b"A")]);
    sender.send_files(&files, &receiver);
    let remote = receiver.newest_remote();
    assert_eq!(remote.friend, "", "nobody the user has named");
    let refused = "SENDER (127.0.0.1) is not one of your friends. Add it in Options - Friends to copy files from it.";
    for friends in [vec![], vec!["192.168.1.2"], vec!["sender"], vec!["127.0.0.2"]] {
        receiver.configure(|net| net.friends = friends.iter().map(|a| Friend { address: a.to_string(), ..Friend::default() }).collect());
        assert_eq!(receiver.refusal(&remote), refused, "{friends:?}");
    }
    assert!(!receiver.received_folder().exists());
    // It is enough to add it afterwards, under whatever it is called here.
    lock(&receiver.host.names).push(("the-sender".into(), Ipv4Addr::LOCALHOST));
    receiver.configure(|net| net.custom_friends = vec![ditto_core::net::CustomFriend { name: "127.0.0.1".into(), description: String::new() }]);
    assert_eq!(receiver.fetch_contents(&remote).len(), 1);
    receiver.configure(|net| {
        net.custom_friends.clear();
        net.friends = vec![Friend { address: "the-sender".into(), ..Friend::default() }];
    });
    // Known by its name: the name would be connected to. (Not here, where nobody answers to it.)
    let named = "the-sender".to_string();
    assert_eq!(receiver.node.whom_to_ask(&receiver.host.settings().network, &remote), Ok((named.clone(), named, sender.port())));
    receiver.configure(|net| net.request_files_using_ip = true);
    assert_eq!(receiver.fetch_contents(&remote).len(), 1, "by its address, which the name confirms");
}

#[test]
fn which_computer_is_asked_is_the_users_choice() {
    let here = Computer::new("here");
    let friend = |address: &str| Friend { address: address.into(), ..Friend::default() };
    here.configure(|net| net.friends = vec![friend("office-pc"), friend("laptop:5000"), friend("10.0.0.7")]);
    lock(&here.host.names).extend([("office-pc".to_string(), Ipv4Addr::new(192, 168, 1, 40)), ("laptop".to_string(), Ipv4Addr::new(192, 168, 1, 23))]);
    let net = |by_ip: bool| NetworkSettings { request_files_using_ip: by_ip, port: 23443, ..here.host.settings().network };
    let remote = |friend: &str, address: [u8; 4], port: u16| RemoteFiles { computer: "OFFICE-PC".into(), address: address.into(), port, friend: friend.into(), files: vec!["a".into()] };
    let asked = |by_ip: bool, remote: &RemoteFiles| {
        let (named, host, port) = here.node.whom_to_ask(&net(by_ip), remote).map_err(|why| why.to_string())?;
        assert!(net(by_ip).names(&named), "{named}");
        Ok::<_, String>((host, port))
    };

    // "Request using Host Name": the computer it was when the clip came, as the user calls it.
    assert_eq!(asked(false, &remote("office-pc", [192, 168, 1, 23], 0)), Ok(("office-pc".into(), 23443)));
    assert_eq!(asked(false, &remote("OFFICE-PC", [192, 168, 1, 23], 5555)), Ok(("OFFICE-PC".into(), 5555)), "on the port it came with");
    // Nobody in particular then: whoever has the address now.
    assert_eq!(asked(false, &remote("", [192, 168, 1, 23], 0)), Ok(("laptop".into(), 5000)), "or on the one the user typed");
    assert_eq!(asked(false, &remote("", [10, 0, 0, 7], 0)), Ok(("10.0.0.7".into(), 23443)));
    // Taken off the list since: as if it had never been on it.
    assert!(asked(false, &remote("old-pc", [192, 168, 1, 99], 0)).unwrap_err().contains("is not one of your friends"));
    assert_eq!(asked(false, &remote("old-pc", [10, 0, 0, 7], 0)), Ok(("10.0.0.7".into(), 23443)));
    // What the sender calls itself decides nothing: "OFFICE-PC" is a friend, and this is not it.
    assert!(asked(false, &remote("", [192, 168, 1, 99], 0)).is_err());

    // "Request using IP Address": the address it came from, while that is still the same computer's.
    assert_eq!(asked(true, &remote("laptop:5000", [192, 168, 1, 23], 0)), Ok(("192.168.1.23".into(), 5000)));
    assert_eq!(asked(true, &remote("10.0.0.7", [10, 0, 0, 7], 1234)), Ok(("10.0.0.7".into(), 1234)));
    let moved = asked(true, &remote("office-pc", [192, 168, 1, 23], 0)).unwrap_err();
    assert_eq!(moved, "OFFICE-PC is no longer at the address 192.168.1.23. “Request using Host Name” in Options - Friends finds it by its name.");
}

#[test]
fn nothing_is_fetched_unless_receiving_is_on_and_there_is_a_password() {
    let sender = befriended("sender");
    let receiver = befriended("receiver");
    let files = Files::new(&[("a.txt", b"A")]);
    sender.send_files(&files, &receiver);
    let remote = receiver.newest_remote();
    assert_eq!(receiver.node.fetch_refusal(), None);
    receiver.configure(|net| net.receive = false);
    let why = "Copied files are only exchanged while receiving clips is switched on in Options - Friends.";
    assert_eq!((receiver.refusal(&remote).as_str(), receiver.node.fetch_refusal().as_deref()), (why, Some(why)));
    receiver.configure(|net| {
        net.receive = true;
        net.password.clear();
    });
    assert_eq!((receiver.refusal(&remote).as_str(), receiver.node.fetch_refusal().as_deref()), (NO_PASSWORD, Some(NO_PASSWORD)));
    assert!(!receiver.received_folder().exists());
    wait_until("the sender was not connected to", || sender.open_connections() == 0);
    receiver.configure(|net| net.password = PASSWORD.into());
    assert_eq!(receiver.fetch_contents(&remote).len(), 1);
}

#[test]
fn another_password_is_found_out() {
    let sender = befriended("sender");
    let receiver = befriended("receiver");
    let files = Files::new(&[("a.txt", b"A")]);
    sender.send_files(&files, &receiver);
    let remote = receiver.newest_remote();
    receiver.configure(|net| net.password = "another".into());
    let error = receiver.refusal(&remote);
    assert_eq!(error, "Error receiving files - the other computer closed the connection. Check that both use the same network password");
    assert_eq!(receiver.fetches_kept(), 0);
    // The sender takes it, but answers with a password that is not known here.
    sender.configure(|net| {
        net.extra_passwords = "another".into();
    });
    let error = receiver.refusal(&remote);
    assert_eq!(error, "Error receiving files - the network password does not match or the data was damaged on the way");
    receiver.configure(|net| net.extra_passwords = PASSWORD.into());
    assert_eq!(receiver.fetch_contents(&remote).len(), 1);
}

#[test]
fn files_are_not_fetched_when_a_clip_is_put_on_the_clipboard_for_a_friend() {
    let sender = befriended("sender");
    let receiver = with_friend("receiver", tuning());
    receiver.configure(|net| net.put_on_clipboard = "SENDER".into());
    let files = Files::new(&[("a.txt", b"A")]);
    let id = sender.add(&files.clip().with(formats::TEXT, b"a.txt".to_vec()));
    sender.node.send_to(vec![id], &receiver.address()).unwrap();
    receiver.wait_for_clips(1);
    let told = receiver.wait_for_notice(|n| n.text.starts_with("SENDER"));
    assert_eq!(told, Notice { text: "SENDER has sent copied files. They are fetched when you paste the clip.".into(), error: false });
    grace();
    assert!(receiver.clipboard().is_empty(), "neither the list nor the text: as in Ditto, such a clip is its files");
    assert_eq!(receiver.fetches_kept(), 0);
}

#[test]
fn the_free_space_and_the_limits_are_respected() {
    let sender = befriended("sender");
    let small = FileLimits { max_file_bytes: 1000, max_total_bytes: 1500, keep_free: 10_000 };
    let receiver = with_friend("receiver", Tuning { file_limits: small, ..tuning() });
    let files = Files::new(&[("a.bin", &[7; 1000]), ("b.bin", &[7; 501])]);
    sender.send_files(&files, &receiver);
    let remote = receiver.newest_remote();
    assert_eq!(receiver.refusal(&remote), "Error receiving files - the files are too large to be copied over the network");
    std::fs::write(&files.paths[1], [7; 500]).unwrap();
    *lock(&receiver.host.free_space) = Some(10_999);
    assert_eq!(receiver.refusal(&remote), "Error receiving files - there is not enough free space for the files");
    assert_eq!(receiver.fetches_kept(), 0, "what had come is gone again");
    *lock(&receiver.host.free_space) = Some(11_000);
    assert_eq!(receiver.fetch_contents(&remote).len(), 2);
}

#[test]
fn a_fetch_can_be_cancelled_at_any_moment() {
    let sender = befriended("sender");
    let receiver = befriended("receiver");
    let files = Files::new(&[("a.txt", b"A"), ("large.bin", &vec![7u8; 8 << 20])]);
    sender.send_files(&files, &receiver);
    let remote = receiver.newest_remote();
    for stage in ["connecting", "requesting", "file 1", "file 2 of 2: large.bin 0/", "file 2 of 2: large.bin 1"] {
        let watcher = Watcher::cancelling_at(stage);
        assert_eq!(receiver.node.fetch_files(&remote, &watcher), Err(FetchError::Cancelled), "at {stage}");
        assert_eq!(receiver.fetches_kept(), 0, "at {stage}");
    }
    wait_until("the sender has noticed", || sender.open_connections() == 0);
    assert_eq!(sender.node.serving.load(Ordering::SeqCst), 0);
    assert_eq!(receiver.fetch_contents(&remote).len(), 2);
}

#[test]
fn a_computer_that_goes_quiet_can_be_left() {
    // It lets the connection in and then says nothing.
    let (port, thread) = impostor(|stream| {
        let _ = read_until_closed(&stream);
    });
    let here = befriended("here");
    let watcher = Arc::new(Watcher::default());
    let (node, waiting) = (Arc::clone(&here.node), Arc::clone(&watcher));
    let started = Instant::now();
    let fetch = std::thread::spawn(move || node.fetch_files(&remote_at(port, &["/tmp/a"]), waiting.as_ref()));
    wait_until("it waits for the answer", || watcher.told().iter().any(|told| told == "requesting"));
    std::thread::sleep(Duration::from_millis(50));
    watcher.cancel();
    assert_eq!(fetch.join().unwrap(), Err(FetchError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(4), "not when the time-out is over: {:?}", started.elapsed());
    thread.join().unwrap();
    assert_eq!(here.fetches_kept(), 0);
}

#[test]
fn a_fetch_has_a_time_out_and_a_time_limit() {
    let quick = Tuning { io_timeout: Duration::from_millis(300), ..tuning() };
    let here = with_friend("here", quick.clone());
    let (port, thread) = impostor(|stream| {
        let _ = read_until_closed(&stream);
    });
    let started = Instant::now();
    assert_eq!(here.refusal(&remote_at(port, &["/tmp/a"])), "Error receiving files - the other computer did not answer in time");
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    thread.join().unwrap();

    // Bytes keep coming, each in time: the limit ends it all the same.
    let here = with_friend("here", Tuning { io_timeout: Duration::from_secs(2), file_timeout: Duration::from_millis(700), ..quick });
    let (port, thread) = impostor(|mut stream| {
        let mut answer = record(&SendInfo { parameter1: 1, ..SendInfo::new(SendType::Start) });
        answer.extend(record(&SendInfo { description: "/tmp/a".into(), parameter1: 1 << 20, ..SendInfo::new(SendType::DataStart) }));
        let _ = stream.write_all(&answer);
        for _ in 0..200 {
            if stream.write_all(b"x").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let started = Instant::now();
    assert_eq!(here.refusal(&remote_at(port, &["/tmp/a"])), "Error receiving files - the other computer did not answer in time");
    assert!(started.elapsed() >= Duration::from_millis(600) && started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    thread.join().unwrap();
    assert_eq!(here.fetches_kept(), 0);
}

#[test]
fn a_computer_that_sends_something_else_is_left() {
    let here = befriended("here");
    let evil = |path: &str, size: i32| {
        let mut bytes = record(&SendInfo { parameter1: 1, ..SendInfo::new(SendType::Start) });
        bytes.extend(record(&SendInfo { description: path.into(), parameter1: size, ..SendInfo::new(SendType::DataStart) }));
        bytes.extend(vec![b'x'; 4096]);
        bytes
    };
    let answers: Vec<(&str, Vec<u8>)> = vec![
        ("a file nobody asked for", evil("../../../../outside.txt", 4)),
        ("another name", evil("/tmp/a.txt.exe", 4)),
        ("a size that cannot be", evil("/tmp/a.txt", -1)),
        ("noise", (0..5000u32).map(|n| (n * 31 % 251) as u8).collect()),
        ("nothing at all", Vec::new()),
        ("half a record", record(&SendInfo::new(SendType::Start))[..200].to_vec()),
        ("a goodbye", record(&SendInfo::new(SendType::Exit))),
    ];
    for (what, bytes) in answers {
        let (port, thread) = impostor(move |mut stream| {
            let _ = stream.write_all(&bytes);
            let _ = stream.shutdown(Shutdown::Write);
            let _ = read_until_closed(&stream);
        });
        let error = here.refusal(&remote_at(port, &["/tmp/a.txt"]));
        assert!(error.starts_with("Error receiving files - "), "{what}: {error}");
        thread.join().unwrap();
        assert_eq!(here.fetches_kept(), 0, "{what}");
    }
    // Nothing of it is anywhere but in the data folder.
    let mut inside: Vec<_> = std::fs::read_dir(here.host.dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    inside.sort();
    assert_eq!(inside, vec![received::FOLDER]);
    // Nobody there.
    let error = here.refusal(&remote_at(unused_port(), &["/tmp/a.txt"]));
    assert!(error.starts_with("Error Opening Connection to OFFICE-PC (127.0.0.1) - "), "{error}");
}

#[test]
fn switching_receiving_off_ends_a_fetch() {
    let here = befriended("here");
    let (port, thread) = impostor(|mut stream| {
        let mut answer = record(&SendInfo { parameter1: 1, ..SendInfo::new(SendType::Start) });
        answer.extend(record(&SendInfo { description: "/tmp/a".into(), parameter1: i32::MAX, ..SendInfo::new(SendType::DataStart) }));
        let _ = stream.write_all(&answer);
        while stream.write_all(&[7; 70_000]).is_ok() {
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let watcher = Arc::new(Watcher::default());
    let (node, waiting) = (Arc::clone(&here.node), Arc::clone(&watcher));
    let fetch = std::thread::spawn(move || node.fetch_files(&remote_at(port, &["/tmp/a"]), waiting.as_ref()));
    wait_until("the file arrives", || watcher.told().len() > 4);
    here.configure(|net| net.receive = false);
    let why = "Copied files are only exchanged while receiving clips is switched on in Options - Friends.";
    assert_eq!(fetch.join().unwrap(), Err(FetchError::Failed(why.into())));
    thread.join().unwrap();
    assert_eq!(here.fetches_kept(), 0);
}

#[test]
fn taking_the_friend_off_the_list_ends_a_fetch() {
    let here = befriended("here");
    let (port, thread) = impostor(|mut stream| {
        let mut answer = record(&SendInfo { parameter1: 1, ..SendInfo::new(SendType::Start) });
        answer.extend(record(&SendInfo { description: "/tmp/a".into(), parameter1: i32::MAX, ..SendInfo::new(SendType::DataStart) }));
        let _ = stream.write_all(&answer);
        while stream.write_all(&[7; 70_000]).is_ok() {
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let watcher = Arc::new(Watcher::default());
    let (node, waiting) = (Arc::clone(&here.node), Arc::clone(&watcher));
    let fetch = std::thread::spawn(move || node.fetch_files(&remote_at(port, &["/tmp/a"]), waiting.as_ref()));
    wait_until("the file arrives", || watcher.told().len() > 4);
    // However late it is by the clock, what is arriving is not cleared away.
    here.node.sweep_received(Some(Duration::ZERO));
    assert_eq!(here.fetches_kept(), 1);
    here.configure(|net| net.friends.clear());
    let why = "OFFICE-PC (127.0.0.1) is not one of your friends. Add it in Options - Friends to copy files from it.";
    assert_eq!(fetch.join().unwrap(), Err(FetchError::Failed(why.into())));
    thread.join().unwrap();
    assert_eq!(here.fetches_kept(), 0);
}

// ---- how long they are kept -----------------------------------------------------------------------------------------

#[test]
fn received_files_are_kept_for_an_hour_and_the_last_ones_for_longer() {
    let sender = befriended("sender");
    let receiver = befriended("receiver");
    let files = Files::new(&[("a.txt", b"A")]);
    sender.send_files(&files, &receiver);
    let remote = receiver.newest_remote();
    receiver.node.new_fetch();
    let first = receiver.fetch(&remote).unwrap().files.remove(0);
    receiver.node.new_fetch();
    let last = receiver.fetch(&remote).unwrap().files.remove(0);
    // Within the hour nothing goes.
    receiver.node.sweep_received(Some(received::KEEP_FOR));
    assert!(Path::new(&first).exists() && Path::new(&last).exists());
    // After it, all but the ones that were fetched last, which may still be on the clipboard.
    receiver.node.sweep_received(Some(Duration::ZERO));
    assert!(!Path::new(&first).exists() && Path::new(&last).exists());
    // Another paste: those are no longer the last.
    receiver.node.new_fetch();
    receiver.node.sweep_received(Some(Duration::ZERO));
    assert!(!Path::new(&last).exists());
    // When Ditto-RS ends, or starts, all of them.
    let one_more = receiver.fetch(&remote).unwrap().files.remove(0);
    receiver.node.sweep_received(None);
    assert!(!Path::new(&one_more).exists());
    assert_eq!(receiver.fetches_kept(), 0);
}

#[cfg(unix)]
#[test]
fn a_folder_that_is_a_link_is_not_written_to() {
    let sender = befriended("sender");
    let receiver = befriended("receiver");
    let files = Files::new(&[("a.txt", b"A")]);
    sender.send_files(&files, &receiver);
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), receiver.received_folder()).unwrap();
    let error = receiver.refusal(&receiver.newest_remote());
    assert!(error.starts_with("Error receiving files - ") && error.ends_with("is not a folder"), "{error}");
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}

// ---- with Ditto's own code ------------------------------------------------------------------------------------------

/// What `harness files-request` says of the files it got: name, SHA-256 and time stamp.
fn files_got(said: &str) -> Vec<(String, String, u64)> {
    let text = |hex: &str| String::from_utf8((0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect()).unwrap();
    said.lines()
        .filter_map(|line| line.strip_prefix("file "))
        .map(|line| {
            let parts: Vec<&str> = line.split(' ').collect();
            (text(parts[0]).rsplit('/').next().unwrap().to_string(), parts[1].to_string(), parts[2].parse().unwrap())
        })
        .collect()
}

/// For `tools/net-reference/check.sh`: files are copied in both directions over 127.0.0.1 between
/// this app and Ditto's own file code. The harness named by `DITTO_RS_NET_REFERENCE_HARNESS` is
/// built from Ditto's `FileSend.cpp`, `FileRecieve.cpp`, `Md5.cpp` and socket classes as they
/// are; what `Client.cpp` and `Server.cpp` do around those is written out in
/// `tools/net-reference/harness_files.cpp`.
#[test]
#[ignore = "needs the harness built by tools/net-reference/build.sh"]
fn files_cross_between_this_app_and_dittos_own_file_code() {
    use std::process::{Command, Stdio};
    let harness = std::env::var_os("DITTO_RS_NET_REFERENCE_HARNESS").expect("set DITTO_RS_NET_REFERENCE_HARNESS to the harness built by tools/net-reference/build.sh");
    let real = Tuning { key_rounds: crypto::STD_KEY_ROUNDS, ..tuning() };
    let hash = |bytes: &[u8]| Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let seconds = |path: &str| std::fs::metadata(path).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();

    let large: Vec<u8> = (0..1_500_000u32).map(|n| (n * 7 % 251) as u8).collect();
    let exact = vec![5u8; 2 * 65_536];
    let mut files = Files::new(&[("report.pdf", b"%PDF"), ("Grüße ✓ 😀.txt", "Grüße".as_bytes()), ("empty", b""), ("large.bin", &large), ("two chunks", &exact)]);
    for (n, path) in files.paths.iter().enumerate() {
        let when = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + n as u64 * 86_400);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
    }
    // A path that is too long for the record: Ditto cuts it before its end.
    let mut deep = files.dir.path().to_path_buf();
    while deep.to_str().unwrap().len() < 238 {
        let room = 238 - deep.to_str().unwrap().len();
        deep.push("d".repeat(room.min(60)));
    }
    std::fs::create_dir_all(&deep).unwrap();
    let long = deep.join("a long name.txt").to_str().unwrap().to_string();
    std::fs::write(&long, b"long").unwrap();
    assert!((250..260).contains(&long.len()), "{}", long.len());
    files.paths.push(long);
    let sent: Vec<(String, String, u64)> =
        files.paths.iter().map(|path| (Path::new(path).file_name().unwrap().to_str().unwrap().to_string(), hash(&std::fs::read(path).unwrap()), seconds(path))).collect();
    // What is left out: a folder, and a file that is gone.
    files.paths.insert(2, files.dir.path().to_str().unwrap().to_string());
    files.paths.push(files.dir.path().join("gone.txt").to_str().unwrap().to_string());

    // -- A clip that was sent from here is pasted in Ditto.
    let here = with_friend("here", real.clone());
    let ditto = with_friend("OFFICE-PC", real);
    here.send_files(&files, &ditto);
    let hdrop = files.dir.path().join("list.hdrop");
    let ask = |password: &str, list: &[String], more: &[&str]| {
        std::fs::write(&hdrop, to_hdrop(list)).unwrap();
        let into = tempfile::tempdir().unwrap();
        let said = Command::new(&harness).args(["files-request", &here.port().to_string(), password]).arg(&hdrop).arg(into.path()).args(more).output().expect("the harness could not be started");
        (String::from_utf8(said.stdout).unwrap(), into)
    };
    let (said, _into) = ask(PASSWORD, &files.paths, &[]);
    assert!(said.starts_with("result 1\n"), "{said}");
    assert_eq!(files_got(&said), sent);
    // A Ditto that was told not to check the MD5.
    let (said, _into) = ask(PASSWORD, &files.paths, &["nomd5"]);
    assert_eq!(files_got(&said), sent);
    // It gets nothing else, and nothing without the password.
    for (password, list) in [(PASSWORD, &files.paths[..1]), (PASSWORD, &["/etc/hosts".to_string()]), ("NotThePassword", &files.paths[..])] {
        let (said, into) = ask(password, list, &[]);
        assert!(said == "result 0\n" || (password != PASSWORD && said == "Error sending data request.\n"), "{said}");
        assert_eq!(std::fs::read_dir(into.path()).unwrap().count(), 0);
    }
    wait_until("the connections are over", || here.open_connections() == 0);
    // Names Windows cannot store, and the same name twice, arrive under others.
    if cfg!(unix) {
        let odd = Files::new(&[("what?.txt", b"1"), ("aux.c", b"2"), ("same.txt", b"3")]);
        std::fs::create_dir(odd.dir.path().join("sub")).unwrap();
        let again = odd.dir.path().join("sub/same.txt").to_str().unwrap().to_string();
        std::fs::write(&again, b"4").unwrap();
        let odd = Files { paths: odd.paths.iter().cloned().chain([again]).collect(), dir: odd.dir };
        here.send_files(&odd, &ditto);
        let (said, _into) = ask(PASSWORD, &odd.paths, &[]);
        let names: Vec<String> = files_got(&said).into_iter().map(|(name, ..)| name).collect();
        assert_eq!(names, vec!["what_.txt", "_aux.c", "same.txt", "same (2).txt"]);
        assert_eq!(files_got(&said)[3].1, hash(b"4"));
    }

    // -- A clip that was sent from Ditto is pasted here.
    let serve = |passwords: &str, more: &[&str]| {
        use std::io::BufRead;
        let mut ditto = Command::new(&harness).args(["files-serve", passwords]).args(more).stdout(Stdio::piped()).spawn().expect("the harness could not be started");
        let mut says = io::BufReader::new(ditto.stdout.take().unwrap());
        let mut line = String::new();
        says.read_line(&mut line).unwrap();
        let port: u16 = line.trim().strip_prefix("listening ").unwrap_or_else(|| panic!("the harness said {line:?}")).parse().unwrap();
        (ditto, port, says)
    };
    let remote = |port: u16| RemoteFiles { files: files.paths.clone(), ..remote_at(port, &[]) };
    for more in [&[][..], &["nomd5"]] {
        let (mut ditto, port, mut says) = serve(PASSWORD, more);
        let fetched = here.fetch(&remote(port)).unwrap();
        let got: Vec<(String, String, u64)> =
            fetched.files.iter().map(|path| (Path::new(path).file_name().unwrap().to_str().unwrap().to_string(), hash(&std::fs::read(path).unwrap()), seconds(path))).collect();
        assert_eq!(got, sent);
        assert_eq!(fetched.missing, 2, "the folder and the file that is gone");
        let mut said = String::new();
        says.read_to_string(&mut said).unwrap();
        assert!(ditto.wait().unwrap().success());
        assert_eq!(said, "SendClientFiles 1\nEXIT\n", "Ditto's server was told goodbye");
    }
    // Ditto has this computer's password among its receive passwords, and this one has Ditto's.
    here.configure(|net| net.extra_passwords = "Dittos own".into());
    let (mut ditto, port, _says) = serve(&format!("Dittos own,{PASSWORD}"), &[]);
    assert_eq!(here.fetch(&remote(port)).unwrap().files.len(), sent.len());
    ditto.wait().unwrap();
    // Neither knows the other's.
    here.configure(|net| net.extra_passwords.clear());
    let (mut ditto, port, _says) = serve("NotThePassword", &[]);
    assert!(here.refusal(&remote(port)).starts_with("Error receiving files - "));
    ditto.wait().unwrap();
    // Nothing that is there.
    let (mut ditto, port, _says) = serve(PASSWORD, &[]);
    let nothing = RemoteFiles { files: vec![files.paths[2].clone()], ..remote_at(port, &[]) };
    assert_eq!(here.refusal(&nothing), "Error receiving files - the other computer sent no files: they are folders or no longer there");
    ditto.wait().unwrap();
}
