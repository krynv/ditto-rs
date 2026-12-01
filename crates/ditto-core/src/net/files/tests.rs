//! Both ends of a file transfer, in memory: what one end writes is handed to the other as it is.

use std::cell::Cell;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::net::received::FOLDER;
use crate::net::remote;
use crate::net::session::{self, Budget, FileKeeper, Limits, Received};

const ROUNDS: u32 = 2;
const PASSWORD: &str = "open sesame";

/// Names and contents.
type NamedFiles = Vec<(String, Vec<u8>)>;

/// A connection in memory: what the peer wrote is read, what is written is collected.
struct Pipe {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Pipe {
    fn new(input: Vec<u8>) -> Pipe {
        Pipe { input: Cursor::new(input), output: Vec::new() }
    }
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn record(info: &SendInfo) -> Vec<u8> {
    crypto::encrypt(&info.encode(), PASSWORD, ROUNDS).unwrap()
}

fn mark(kind: SendType) -> Vec<u8> {
    record(&SendInfo::new(kind))
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// A file as Ditto's `CFileSend::SendFile` sends it.
fn file(path: &str, bytes: &[u8]) -> Vec<u8> {
    file_with(path, bytes, &md5(bytes), to_filetime(Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))))
}

fn file_with(path: &str, bytes: &[u8], md5: &str, (low, high): (i32, i32)) -> Vec<u8> {
    let info = SendInfo { description: path.into(), parameter1: bytes.len() as i32, ..SendInfo::new(SendType::DataStart) };
    let mut out = record(&info);
    out.extend_from_slice(bytes);
    out.extend(record(&SendInfo { kind: SendType::DataEnd, parameter1: low, parameter2: high, md5: md5.into(), ..info }));
    out
}

fn md5(bytes: &[u8]) -> String {
    let mut md5 = Md5::new();
    md5.update(bytes);
    md5.hex_upper()
}

/// Everything a Ditto sends in answer to a request: these files.
fn answer(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = record(&SendInfo { parameter1: files.len() as i32, ..SendInfo::new(SendType::Start) });
    for (path, bytes) in files {
        out.extend(file(path, bytes));
    }
    out.extend(record(&SendInfo { parameter1: files.len() as i32, ..SendInfo::new(SendType::End) }));
    out
}

/// Where files are fetched to: a folder that is gone after the test.
struct Place {
    dir: tempfile::TempDir,
    limits: FileLimits,
    passwords: Vec<String>,
    free: Option<u64>,
    /// Cancel once this many calls of the watcher have been answered.
    cancel_after: usize,
    watched: Vec<(usize, usize, String, u64, u64)>,
}

impl Place {
    fn new() -> Place {
        Place { dir: tempfile::tempdir().unwrap(), limits: FileLimits::default(), passwords: strings(&[PASSWORD]), free: None, cancel_after: usize::MAX, watched: Vec::new() }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join(FOLDER)
    }

    /// Fetch `files` from a computer that answers with `bytes`: the names and contents of the
    /// files that have come, and what was written to that computer.
    fn fetch_all(&mut self, files: &[&str], bytes: Vec<u8>) -> (Result<NamedFiles, NetError>, Vec<u8>) {
        let files = strings(files);
        let mut pipe = Pipe::new(bytes);
        let mut folder = Folder::create(&self.root()).unwrap();
        let request = Request { files: &files, password: PASSWORD, passwords: &self.passwords, rounds: ROUNDS, limits: &self.limits };
        let (free, cancel_after, watched) = (self.free, self.cancel_after, &mut self.watched);
        let outcome = fetch(&mut pipe, &request, &mut folder, &|| free, &mut |p| {
            watched.push((p.number, p.count, p.name.to_string(), p.done, p.size));
            watched.len() <= cancel_after
        });
        let got = outcome.map(|complete| {
            let files: NamedFiles = folder.files().iter().map(|path| (path.file_name().unwrap().to_str().unwrap().to_string(), fs::read(path).unwrap())).collect();
            assert_eq!(files.len(), complete);
            files
        });
        (got, pipe.output)
    }

    fn fetch(&mut self, files: &[&str], bytes: Vec<u8>) -> Result<NamedFiles, NetError> {
        let got = self.fetch_all(files, bytes).0;
        // Whatever happened, nothing was put anywhere but in the folder of this fetch, which is
        // gone again by now.
        assert_eq!(fs::read_dir(self.dir.path()).unwrap().count(), 1, "something next to the folder for received files");
        assert_eq!(fs::read_dir(self.root()).unwrap().count(), 0, "something was left behind");
        got
    }
}

fn got(list: &[(&str, &[u8])]) -> NamedFiles {
    list.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())).collect()
}

/// What is asked for, to have a look at the bytes: the answer is a lone `END`.
fn request_for(files: &[&str]) -> Vec<u8> {
    Place::new().fetch_all(files, record(&SendInfo { parameter1: 0, ..SendInfo::new(SendType::End) })).1
}

/// Reads records and data one after the other.
struct Reader<'a> {
    rest: &'a [u8],
}

impl Reader<'_> {
    fn bytes(&mut self, len: usize) -> Vec<u8> {
        let (bytes, rest) = self.rest.split_at(len);
        self.rest = rest;
        bytes.to_vec()
    }

    fn info(&mut self) -> SendInfo {
        SendInfo::decode(&crypto::decrypt(&self.bytes(ENCRYPTED_SEND_INFO_LEN), PASSWORD).unwrap()).unwrap()
    }
}

/// A computer that gives whoever asks the files of this list, and of no other.
struct Keeper {
    files: Vec<String>,
    asked: Vec<Vec<String>>,
    sent: Vec<Sent>,
    /// How many times more it says that it goes on.
    patience: usize,
}

impl FileKeeper for Keeper {
    fn grant(&mut self, requested: &[String]) -> Vec<String> {
        self.asked.push(requested.to_vec());
        if requested == self.files { self.files.clone() } else { Vec::new() }
    }
    fn goes_on(&mut self) -> bool {
        let goes_on = self.patience > 0;
        self.patience = self.patience.saturating_sub(1);
        goes_on
    }
    fn sent(&mut self, sent: Sent) {
        self.sent.push(sent);
    }
}

/// What a computer that keeps `files` answers to `bytes`.
fn serve(files: &[String], bytes: Vec<u8>) -> (Result<Received, NetError>, Keeper, Vec<u8>) {
    serve_while(usize::MAX, files, bytes)
}

/// The same, of one that goes back on it after being asked this many times whether it goes on.
fn serve_while(patience: usize, files: &[String], bytes: Vec<u8>) -> (Result<Received, NetError>, Keeper, Vec<u8>) {
    let mut pipe = Pipe::new(bytes);
    let mut keeper = Keeper { files: files.to_vec(), asked: Vec::new(), sent: Vec::new(), patience };
    let outcome = session::receive_with(&mut pipe, &strings(&[PASSWORD]), &AtomicUsize::new(0), &Limits::default(), &Budget::new(usize::MAX), &mut keeper, ROUNDS);
    (outcome, keeper, pipe.output)
}

/// A request as a Ditto client makes it: without the mark of a Ditto-RS.
fn ditto_request(files: &[String]) -> Vec<u8> {
    let hdrop = crypto::encrypt(&to_hdrop(files), PASSWORD, ROUNDS).unwrap();
    let mut info = SendInfo { description: CF_HDROP.into(), parameter1: hdrop.len() as i32, ..SendInfo::new(SendType::DataStart) };
    let mut out = mark(SendType::Start);
    out.extend(record(&info));
    out.extend(hdrop);
    info.kind = SendType::DataEnd;
    out.extend(record(&info));
    out.extend(mark(SendType::End));
    out.extend(mark(SendType::RequestFiles));
    out
}

fn ditto_request_and_exit(files: &[String]) -> Vec<u8> {
    let mut out = ditto_request(files);
    out.extend(mark(SendType::Exit));
    out
}

/// Files to send: their paths, in a folder that is gone after the test.
fn local_files(files: &[(&str, &[u8])]) -> (tempfile::TempDir, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let paths = files
        .iter()
        .map(|(name, bytes)| {
            let path = dir.path().join(name);
            fs::write(&path, bytes).unwrap();
            path.to_str().unwrap().to_string()
        })
        .collect();
    (dir, paths)
}

fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

// ---- the request ------------------------------------------------------------------------------------

#[test]
fn the_request_is_the_one_a_ditto_client_makes() {
    let files = strings(&["C:\\Users\\alex\\report.pdf", "C:\\Users\\alex\\Grüße.txt"]);
    let bytes = request_for(&["C:\\Users\\alex\\report.pdf", "C:\\Users\\alex\\Grüße.txt"]);
    let mut reader = Reader { rest: &bytes };
    // `CClient::RequestCopiedFiles`: a START that says nothing about the sender.
    assert_eq!(reader.info(), SendInfo::new(SendType::Start));
    let list = crypto::encrypted_len(to_hdrop(&files).len());
    let format = SendInfo { description: "CF_HDROP".into(), parameter1: list as i32, ..SendInfo::new(SendType::DataStart) };
    assert_eq!(reader.info(), format);
    assert_eq!(remote::from_hdrop(&crypto::decrypt(&reader.bytes(list), PASSWORD).unwrap()), Some(files));
    assert_eq!(reader.info(), SendInfo { kind: SendType::DataEnd, ..format });
    assert_eq!(reader.info(), SendInfo::new(SendType::End));
    // The one difference: the mark, in bytes that are zero in everything a Ditto sends.
    let request = reader.info();
    assert!(asks_for_encryption(&request));
    assert_eq!(SendInfo { extra: [0; 15], ..request }, SendInfo::new(SendType::RequestFiles));
    // The answer had no files in it: the connection was simply closed.
    assert!(reader.rest.is_empty());
}

#[test]
fn a_fetch_ends_with_exit() {
    let mut place = Place::new();
    let (outcome, written) = place.fetch_all(&["/tmp/a.txt"], answer(&[("/tmp/a.txt", b"A")]));
    assert_eq!(outcome.unwrap(), got(&[("a.txt", b"A")]));
    let mut reader = Reader { rest: &written[written.len() - ENCRYPTED_SEND_INFO_LEN..] };
    assert_eq!(reader.info(), SendInfo::new(SendType::Exit));
}

#[test]
fn nothing_is_asked_for_without_a_password() {
    let mut place = Place::new();
    let mut folder = Folder::create(&place.root()).unwrap();
    let files = strings(&["/tmp/a"]);
    let mut pipe = Pipe::new(answer(&[("/tmp/a", b"A")]));
    let request = Request { files: &files, password: "", passwords: &strings(&[""]), rounds: ROUNDS, limits: &place.limits };
    assert!(matches!(fetch(&mut pipe, &request, &mut folder, &|| None, &mut |_| true), Err(NetError::NoPassword)));
    assert!(pipe.output.is_empty());
    drop(folder);
    // The answer has to be encrypted with a password we know.
    place.passwords = strings(&["another"]);
    assert!(matches!(place.fetch(&["/tmp/a"], answer(&[("/tmp/a", b"A")])), Err(NetError::WrongPassword)));
    place.passwords = strings(&["another", PASSWORD]);
    assert_eq!(place.fetch(&["/tmp/a"], answer(&[("/tmp/a", b"A")])).unwrap(), got(&[("a", b"A")]));
}

// ---- fetching from a Ditto -------------------------------------------------------------------------

#[test]
fn files_from_a_ditto_arrive() {
    let large = noise(300_000, 7);
    let mut place = Place::new();
    let files = ["C:\\Users\\alex\\report.pdf", "C:\\Users\\alex\\Grüße ✓.txt", "D:\\empty", "\\\\server\\share\\large.bin"];
    let bytes = answer(&[(files[0], b"%PDF"), (files[1], "Grüße".as_bytes()), (files[2], b""), (files[3], &large)]);
    let all = place.fetch(&files, bytes).unwrap();
    assert_eq!(all, got(&[("report.pdf", b"%PDF"), ("Grüße ✓.txt", "Grüße".as_bytes()), ("empty", b""), ("large.bin", &large)]));
    // "Copying File 1 of 4", and how far each has got: at the start, then after every 64 KiB.
    assert_eq!(place.watched[0], (1, 4, "report.pdf".to_string(), 0, 4));
    assert_eq!(place.watched[1], (1, 4, "report.pdf".to_string(), 4, 4));
    let of_large: Vec<u64> = place.watched.iter().filter(|w| w.0 == 4).map(|w| w.3).collect();
    assert_eq!(of_large, vec![0, 65_536, 131_072, 196_608, 262_144, 300_000]);
    assert!(place.watched.iter().all(|w| w.1 == 4));
}

#[test]
fn files_the_other_computer_leaves_out_are_missing_and_no_error() {
    let mut place = Place::new();
    // The second is a folder there, say. The count Ditto announces is of those it means to send.
    let all = place.fetch(&["C:\\a.txt", "C:\\folder", "C:\\c.txt"], answer(&[("C:\\a.txt", b"A"), ("C:\\c.txt", b"C")])).unwrap();
    assert_eq!(all, got(&[("a.txt", b"A"), ("c.txt", b"C")]));
    // Nothing at all is one.
    assert!(matches!(place.fetch(&["C:\\folder"], record(&SendInfo { parameter1: 0, ..SendInfo::new(SendType::End) })), Err(NetError::NoFiles)));
    assert!(matches!(place.fetch(&["C:\\folder"], answer(&[])), Err(NetError::NoFiles)));
}

#[test]
fn files_of_the_same_name_do_not_replace_each_other() {
    let mut place = Place::new();
    let files = ["C:\\a\\x.txt", "C:\\b\\x.txt", "C:\\c\\X.TXT"];
    let all = place.fetch(&files, answer(&[(files[0], b"1"), (files[1], b"2"), (files[2], b"3")])).unwrap();
    assert_eq!(all, got(&[("x.txt", b"1"), ("x (2).txt", b"2"), ("X (3).TXT", b"3")]));
}

#[test]
fn time_stamps_are_kept() {
    let when = UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700);
    let dir = tempfile::tempdir().unwrap();
    let mut folder = Folder::create(&dir.path().join(FOLDER)).unwrap();
    let files = strings(&["C:\\a.txt", "C:\\b.txt"]);
    let mut bytes = record(&SendInfo { parameter1: 2, ..SendInfo::new(SendType::Start) });
    bytes.extend(file_with("C:\\a.txt", b"A", &md5(b"A"), to_filetime(Some(when))));
    // A time no file system keeps is let go, not an error.
    bytes.extend(file_with("C:\\b.txt", b"B", &md5(b"B"), (-2, i32::MAX)));
    bytes.extend(mark(SendType::End));
    let request = Request { files: &files, password: PASSWORD, passwords: &strings(&[PASSWORD]), rounds: ROUNDS, limits: &FileLimits::default() };
    assert_eq!(fetch(&mut Pipe::new(bytes), &request, &mut folder, &|| None, &mut |_| true).unwrap(), 2);
    let written = fs::metadata(&folder.files()[0]).unwrap().modified().unwrap();
    let off = written.duration_since(when).unwrap_or_else(|e| e.duration());
    assert!(off < Duration::from_secs(2), "{off:?}");
    assert_eq!(fs::read(&folder.files()[1]).unwrap(), b"B");
}

#[test]
fn a_damaged_file_is_noticed() {
    let mut place = Place::new();
    let with_md5 = |md5: &str| {
        let mut bytes = record(&SendInfo { parameter1: 1, ..SendInfo::new(SendType::Start) });
        bytes.extend(file_with("C:\\a.txt", b"contents", md5, (1, 1)));
        bytes.extend(mark(SendType::End));
        bytes
    };
    let right = md5(b"contents");
    assert!(place.fetch(&["C:\\a.txt"], with_md5(&right)).is_ok());
    assert!(place.fetch(&["C:\\a.txt"], with_md5(&right.to_lowercase())).is_ok());
    for wrong in [md5(b"other contents"), "0".repeat(32), right[..31].to_string(), "x".into()] {
        assert!(matches!(place.fetch(&["C:\\a.txt"], with_md5(&wrong)), Err(NetError::Damaged)), "{wrong}");
    }
    // A Ditto that was told not to calculate it sends the MD5 of nothing; one from before there
    // was one sends none.
    assert!(place.fetch(&["C:\\a.txt"], with_md5("D41D8CD98F00B204E9800998ECF8427E")).is_ok());
    assert!(place.fetch(&["C:\\a.txt"], with_md5("")).is_ok());
    // One bit changed on the way, in the part of the stream that nothing else protects.
    let mut damaged = answer(&[("C:\\a.txt", b"contents")]);
    damaged[2 * ENCRYPTED_SEND_INFO_LEN + 3] ^= 1;
    assert!(matches!(place.fetch(&["C:\\a.txt"], damaged), Err(NetError::Damaged)));
}

// ---- computers that do not play by the rules ----------------------------------------------------------

#[test]
fn only_what_was_asked_for_is_taken() {
    let mut place = Place::new();
    for sent in ["C:\\evil.exe", "..\\..\\evil.exe", "/etc/passwd", "a.txt", "", "C:\\A.TXT", "C:\\a.txt.exe", "C:\\a.txt\\", "C:/a.txt", "x".repeat(249).as_str()] {
        assert!(matches!(place.fetch(&["C:\\a.txt", "C:\\b.txt"], answer(&[(sent, b"x")])), Err(NetError::Protocol(_))), "{sent:?} was taken");
    }
    // Asked for once, sent twice.
    assert!(matches!(place.fetch(&["C:\\a.txt", "C:\\b.txt"], answer(&[("C:\\a.txt", b"1"), ("C:\\a.txt", b"2")])), Err(NetError::Protocol(_))));
    // A good file does not make up for a bad one after it.
    assert!(place.fetch(&["C:\\a.txt"], answer(&[("C:\\a.txt", b"1"), ("C:\\evil.exe", b"2")])).is_err());
}

#[test]
fn a_list_of_wicked_names_cannot_reach_outside_the_folder() {
    // The list itself came from the other computer: it may name anything.
    let wicked = [
        "../../../../outside.txt", "..\\..\\outside.txt", "/outside.txt", "C:\\..\\..\\outside.txt", "..", "/", "C:", "con", "C:\\aux.txt", "/tmp/nul", "a:b", "/tmp/a\0b", "/tmp/new\nline",
        "\u{202e}txt.exe", "~/.bashrc", "$HOME/x", "%TEMP%\\x", "/tmp/a/../../../x", "\\\\?\\C:\\x", "\\\\.\\PhysicalDrive0", "/dev/null", "-rf",
    ];
    for path in wicked {
        let mut place = Place::new();
        // Windows ends a path at a NUL, and so does the record.
        let sent = path.split('\0').next().unwrap();
        match place.fetch(&[path], answer(&[(sent, b"data")])) {
            Ok(files) => {
                assert_eq!(files.len(), 1, "{path:?}");
                assert_eq!(files[0].1, b"data", "{path:?}");
                assert!(!files[0].0.contains(['/', '\\', ':']) && files[0].0 != "..", "{path:?} was stored as {:?}", files[0].0);
            }
            // What cannot be said in a record cannot be recognised in one.
            Err(e) => assert!(matches!(e, NetError::Protocol(_)), "{path:?}: {e}"),
        }
    }
    // All of them at once.
    let list: Vec<&str> = wicked.iter().copied().filter(|path| !path.contains('\0')).collect();
    let files: Vec<(&str, &[u8])> = list.iter().map(|path| (*path, b"x".as_slice())).collect();
    assert_eq!(Place::new().fetch(&list, answer(&files)).unwrap().len(), list.len());
}

#[test]
fn sizes_are_limited() {
    let mut place = Place::new();
    place.limits = FileLimits { max_file_bytes: 100, max_total_bytes: 150, keep_free: 1000 };
    let hundred = [7u8; 100];
    assert!(place.fetch(&["C:\\a"], answer(&[("C:\\a", &hundred)])).is_ok());
    assert!(matches!(place.fetch(&["C:\\a"], answer(&[("C:\\a", &[7; 101])])), Err(NetError::FilesTooLarge)));
    assert!(matches!(place.fetch(&["C:\\a", "C:\\b"], answer(&[("C:\\a", &hundred), ("C:\\b", &[7; 51])])), Err(NetError::FilesTooLarge)));
    assert!(place.fetch(&["C:\\a", "C:\\b"], answer(&[("C:\\a", &hundred), ("C:\\b", &[7; 50])])).is_ok());
    // A size is announced, and that is enough: not a byte of it is waited for.
    for size in [101, i32::MAX, i32::MIN, -1] {
        let announce = record(&SendInfo { description: "C:\\a".into(), parameter1: size, ..SendInfo::new(SendType::DataStart) });
        assert!(matches!(place.fetch(&["C:\\a"], announce), Err(NetError::FilesTooLarge)), "{size}");
    }
    // With the limits the app has, the largest size there is only fails when nothing follows.
    let mut place = Place::new();
    let announce = record(&SendInfo { description: "C:\\a".into(), parameter1: -1, ..SendInfo::new(SendType::DataStart) });
    assert!(matches!(place.fetch(&["C:\\a"], announce), Err(NetError::Closed)));
    assert_eq!(FileLimits::default().max_file_bytes, 4_294_967_295);
}

#[test]
fn the_free_space_is_respected() {
    let mut place = Place::new();
    place.limits.keep_free = 1000;
    place.free = Some(1099);
    assert!(matches!(place.fetch(&["C:\\a"], answer(&[("C:\\a", &[7; 100])])), Err(NetError::NoSpace)));
    place.free = Some(1100);
    assert!(place.fetch(&["C:\\a"], answer(&[("C:\\a", &[7; 100])])).is_ok());
    place.free = Some(0);
    assert!(matches!(place.fetch(&["C:\\a"], answer(&[("C:\\a", b"")])), Err(NetError::NoSpace)));
    // Looked at again before every file.
    let free = Cell::new(1200u64);
    let files = strings(&["C:\\a", "C:\\b"]);
    let mut folder = Folder::create(&place.root()).unwrap();
    let request = Request { files: &files, password: PASSWORD, passwords: &place.passwords, rounds: ROUNDS, limits: &place.limits };
    let mut pipe = Pipe::new(answer(&[("C:\\a", &[7; 100]), ("C:\\b", &[7; 101])]));
    let outcome = fetch(&mut pipe, &request, &mut folder, &|| Some(free.get()), &mut |p| {
        free.set(1200 - p.done.min(100));
        true
    });
    assert!(matches!(outcome, Err(NetError::NoSpace)), "{outcome:?}");
    // Not known: what does not fit shows when it is written.
    assert!(matches!(storage(io::ErrorKind::StorageFull.into()), NetError::NoSpace));
    assert!(matches!(storage(io::ErrorKind::PermissionDenied.into()), NetError::Storage(_)));
    assert!(matches!(storage(io::ErrorKind::TimedOut.into()), NetError::Storage(_)), "never taken for something the network did");
}

#[test]
fn an_answer_that_breaks_off_leaves_nothing_behind() {
    let whole = answer(&[("C:\\a.txt", b"some text"), ("C:\\b.txt", b"more text")]);
    let mut place = Place::new();
    for len in (0..whole.len()).step_by(37).chain([whole.len() - 1]) {
        assert!(matches!(place.fetch(&["C:\\a.txt", "C:\\b.txt"], whole[..len].to_vec()), Err(NetError::Closed)), "{len} bytes were enough");
    }
    assert!(place.fetch(&["C:\\a.txt", "C:\\b.txt"], whole).is_ok());
}

#[test]
fn records_out_of_place_end_the_fetch() {
    let mut place = Place::new();
    let start = record(&SendInfo { parameter1: 2, ..SendInfo::new(SendType::Start) });
    let announce = |size: i32| record(&SendInfo { description: "C:\\a".into(), parameter1: size, ..SendInfo::new(SendType::DataStart) });
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("the end of a file that never began", [start.clone(), mark(SendType::DataEnd), mark(SendType::End)].concat()),
        ("a file in the middle of another", [start.clone(), announce(0), announce(0), mark(SendType::End)].concat()),
        ("the end before the end of a file", [start.clone(), announce(0), mark(SendType::End)].concat()),
        ("a goodbye", [start.clone(), mark(SendType::Exit)].concat()),
        ("a request", [start.clone(), mark(SendType::RequestFiles)].concat()),
        ("the type Ditto never sends", [start.clone(), mark(SendType::Data)].concat()),
        ("starts without end", start.repeat(50)),
    ];
    for (what, bytes) in cases {
        assert!(matches!(place.fetch(&["C:\\a", "C:\\b"], bytes), Err(NetError::Protocol(_))), "{what}");
    }
    // Counts that make no sense are only shown, so they are brought into range.
    for count in [i32::MIN, -1, 0, i32::MAX] {
        place.watched.clear();
        let mut bytes = record(&SendInfo { parameter1: count, ..SendInfo::new(SendType::Start) });
        bytes.extend(file("C:\\a", b"A"));
        bytes.extend(mark(SendType::End));
        assert!(place.fetch(&["C:\\a", "C:\\b"], bytes).is_ok());
        assert!(place.watched.iter().all(|w| w.0 == 1 && (1..=2).contains(&w.1)), "{count}: {:?}", place.watched);
    }
}

#[test]
fn noise_never_panics_or_gets_through() {
    let mut place = Place::new();
    for round in 0..200u64 {
        let bytes = noise((round * 13 % 2000) as usize, round + 1);
        assert!(place.fetch(&["C:\\a.txt"], bytes).is_err(), "noise {round} was accepted");
    }
    // A good answer with one byte changed anywhere.
    let good = answer(&[("C:\\a.txt", b"some text")]);
    for position in (0..good.len()).step_by(11) {
        let mut damaged = good.clone();
        damaged[position] ^= 0x20;
        assert!(place.fetch(&["C:\\a.txt"], damaged).is_err(), "damage at {position} went unnoticed");
    }
    // Records that decrypt, with noise in them.
    for round in 0..300u64 {
        let mut plain = noise(360, round + 999);
        plain[..4].copy_from_slice(&360i32.to_le_bytes());
        plain[4..8].copy_from_slice(&((round % 8) as i32).to_le_bytes());
        let mut bytes = crypto::encrypt(&plain, PASSWORD, ROUNDS).unwrap();
        bytes.extend(noise(700, round));
        assert!(place.fetch(&["C:\\a.txt"], bytes).is_err(), "record {round} was accepted");
    }
}

#[test]
fn a_fetch_can_be_cancelled() {
    let mut place = Place::new();
    let large = noise(400_000, 3);
    for after in [0, 1, 2, 5] {
        place.watched.clear();
        place.cancel_after = after;
        assert!(matches!(place.fetch(&["C:\\a"], answer(&[("C:\\a", &large)])), Err(NetError::Cancelled)), "after {after}");
        assert_eq!(place.watched.len(), after + 1, "nothing more is read once it is cancelled");
    }
}

// ---- sending --------------------------------------------------------------------------------------------

#[test]
fn files_are_sent_to_a_ditto_as_ditto_sends_them() {
    let large = noise(150_000, 11);
    let (_dir, files) = local_files(&[("report.pdf", b"%PDF"), ("empty", b""), ("large.bin", &large)]);
    let when = UNIX_EPOCH + Duration::new(1_700_000_000, 0);
    File::options().write(true).open(&files[0]).unwrap().set_modified(when).unwrap();

    let (outcome, keeper, written) = serve(&files, ditto_request_and_exit(&files));
    let received = outcome.unwrap();
    assert!(received.files_requested && received.clips.is_empty(), "Ditto forgets the clip that named the files");
    assert_eq!(keeper.asked, vec![files.clone()]);
    assert_eq!(keeper.sent, vec![Sent { files: 3, bytes: 150_004 }]);

    let mut reader = Reader { rest: &written };
    assert_eq!(reader.info(), SendInfo { parameter1: 3, ..SendInfo::new(SendType::Start) });
    for (path, bytes) in files.iter().zip([b"%PDF".as_slice(), b"", &large]) {
        let info = SendInfo { description: path.clone(), parameter1: bytes.len() as i32, ..SendInfo::new(SendType::DataStart) };
        assert_eq!(reader.info(), info);
        assert_eq!(reader.bytes(bytes.len()), bytes, "the bytes as they are");
        let end = reader.info();
        assert_eq!(end, SendInfo { kind: SendType::DataEnd, parameter1: end.parameter1, parameter2: end.parameter2, md5: md5(bytes), ..info });
        if path == &files[0] {
            // The FILETIME of 2023-11-14 22:13:20 UTC.
            let ticks = u64::from(end.parameter2 as u32) << 32 | u64::from(end.parameter1 as u32);
            assert_eq!(ticks, 133_444_736_000_000_000);
        }
    }
    assert_eq!(reader.info(), SendInfo { parameter1: 3, ..SendInfo::new(SendType::End) });
    assert!(reader.rest.is_empty());
}

#[test]
fn what_is_no_file_is_left_out() {
    let (dir, mut files) = local_files(&[("a.txt", b"A"), ("b.txt", b"B")]);
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    files.insert(1, folder.to_str().unwrap().into());
    files.push(dir.path().join("gone.txt").to_str().unwrap().into());
    files.push("relative.txt".into());
    files.push("C:\\no\\such\\file.txt".into());
    let (outcome, keeper, written) = serve(&files, ditto_request_and_exit(&files));
    assert!(outcome.is_ok());
    assert_eq!(keeper.sent, vec![Sent { files: 2, bytes: 2 }]);
    assert_eq!(Reader { rest: &written }.info().parameter1, 2, "the number of files that follow");
    let mut place = Place::new();
    let wanted: Vec<&str> = files.iter().map(String::as_str).collect();
    assert_eq!(place.fetch(&wanted, written).unwrap(), got(&[("a.txt", b"A"), ("b.txt", b"B")]));

    // Nothing left: a lone END that says so.
    let folders = vec![folder.to_str().unwrap().to_string()];
    let (outcome, keeper, written) = serve(&folders, ditto_request_and_exit(&folders));
    assert!(outcome.is_ok());
    assert_eq!(keeper.sent, vec![Sent::default()]);
    let mut reader = Reader { rest: &written };
    assert_eq!(reader.info(), SendInfo { parameter1: 0, ..SendInfo::new(SendType::End) });
    assert!(reader.rest.is_empty());
}

#[cfg(unix)]
#[test]
fn a_pipe_or_a_device_is_not_waited_for() {
    let (dir, _) = local_files(&[]);
    let fifo = dir.path().join("fifo");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());
    for path in [fifo.to_str().unwrap(), "/dev/zero", "/dev/null", "/dev/random"] {
        assert_eq!(sendable_size(path), None, "{path}");
        let files = strings(&[path]);
        let started = std::time::Instant::now();
        let (outcome, keeper, _) = serve(&files, ditto_request_and_exit(&files));
        assert!(outcome.is_ok() && keeper.sent == vec![Sent::default()], "{path}");
        assert!(started.elapsed() < Duration::from_secs(5), "{path}");
    }
    // A link the user copied stands for the file behind it, as it does on Windows.
    let target = dir.path().join("target.txt");
    fs::write(&target, b"behind the link").unwrap();
    let link = dir.path().join("link.txt");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(sendable_size(link.to_str().unwrap()), Some(15));
}

#[test]
fn a_file_that_gets_shorter_while_it_is_sent_ends_the_connection() {
    let (_dir, files) = local_files(&[("a.txt", b"0123456789")]);
    // More was announced than there is: the stream cannot be kept in step.
    let outcome = send_bytes(&mut Vec::new(), File::open(&files[0]).unwrap(), 11, None, &mut || true);
    assert!(matches!(outcome, Err(NetError::Storage(_))), "{outcome:?}");
    // One that gets longer is sent as long as was announced.
    let mut written = Vec::new();
    assert_eq!(send_bytes(&mut written, File::open(&files[0]).unwrap(), 4, None, &mut || true).unwrap(), md5(b"0123"));
    assert_eq!(written, b"0123");
}

#[test]
fn files_are_sent_under_names_a_ditto_can_store() {
    let long = format!("/Users/alex/{}/report.pdf", "x".repeat(300));
    let files = strings(&["C:\\Users\\alex\\report.pdf", "/Users/alex/notes.txt", "/Users/alex/what?.txt", "/Users/alex/aux.c", "/Users/alex/dot.", "/Users/b/notes.txt", &long, "/Users/alex/a:b", "/Users/alex/Grüße.txt"]);
    assert_eq!(
        announced(&files),
        // The path as it is, unless Ditto could not store a file of that name, would overwrite
        // another one with it, or would not get to see the name at all.
        strings(&["C:\\Users\\alex\\report.pdf", "/Users/alex/notes.txt", "what_.txt", "_aux.c", "dot", "notes (2).txt", "report (2).pdf", "a_b", "/Users/alex/Grüße.txt"])
    );
    // They fit the record, whatever they are.
    let many: Vec<String> = (0..50).map(|n| format!("/{}/{}é{n}.txt", "d".repeat(n * 7), "ü".repeat(n * 5))).collect();
    for (file, announced) in many.iter().zip(announced(&many)) {
        assert_eq!(cut_by_ditto(&announced), announced, "{file}");
    }
}

#[test]
fn a_path_that_ditto_cuts_is_recognised() {
    let dir = format!("C:\\{}", "d".repeat(240));
    let files: Vec<String> = ["report.pdf", "é1.txt", "é2.txt"].iter().map(|name| format!("{dir}\\{name}")).collect();
    let (announced, names) = (announced(&files), names(&files));
    let found = |sent: &str, had: &[bool]| recognise(sent, &files, &announced, &names, had);
    // 3 + 240 + 1 bytes before the name; Ditto sends 249 in all.
    let cut = cut_by_ditto(&files[0]);
    assert_eq!(cut, format!("{dir}\\repor"));
    assert_eq!(found(&cut, &[false; 3]), Some((0, "report.pdf".into())), "the name it has in the list, in full");
    assert_eq!(found(&cut, &[true, false, false]), None, "asked for once");
    // The other two are cut to the same text, but for their fourth letter from the start.
    assert_eq!(cut_by_ditto(&files[1]), format!("{dir}\\é1.t"));
    assert_eq!(found(&format!("{dir}\\é2.t"), &[false; 3]), Some((2, "é2.txt".into())));
    // A folder so deep that all its files look the same on the way: the name is nobody's.
    let deep: Vec<String> = ["one.txt", "two.txt"].iter().map(|name| format!("C:\\{}\\{name}", "d".repeat(300))).collect();
    let cut = cut_by_ditto(&deep[0]);
    let found = recognise(&cut, &deep, &super::announced(&deep), &super::names(&deep), &[false; 2]);
    assert_eq!(found, Some((0, cut.clone())));
    // The same path twice in the list is the same file twice.
    let twice = strings(&["C:\\a.txt", "C:\\a.txt"]);
    let (announced, names) = (super::announced(&twice), super::names(&twice));
    assert_eq!(recognise("C:\\a.txt", &twice, &announced, &names, &[false; 2]), Some((0, "a.txt".into())));
    assert_eq!(recognise("C:\\a.txt", &twice, &announced, &names, &[true, false]), Some((1, "a (2).txt".into())));
    assert_eq!(recognise("a (2).txt", &twice, &announced, &names, &[true, false]), Some((1, "a (2).txt".into())));
}

#[test]
fn nobody_gets_a_file_that_is_not_granted() {
    let (_dir, files) = local_files(&[("a.txt", b"A"), ("secret.txt", b"S")]);
    let secret = vec![files[1].clone()];
    let granted = vec![files[0].clone()];
    // The peer names a path: it is compared, and nothing else happens with it.
    for requested in [&secret, &files, &vec![files[0].to_uppercase()], &strings(&["/etc/passwd"])] {
        let (outcome, keeper, written) = serve(&granted, ditto_request_and_exit(requested));
        assert!(outcome.is_ok());
        assert_eq!(keeper.asked, vec![requested.clone()]);
        let mut reader = Reader { rest: &written };
        assert_eq!(reader.info(), SendInfo { parameter1: 0, ..SendInfo::new(SendType::End) });
        assert!(reader.rest.is_empty(), "nothing but a lone END for {requested:?}");
    }
    // A request without a list, or with something else in its place, is not even passed on.
    for bytes in [
        [mark(SendType::RequestFiles), mark(SendType::Exit)].concat(),
        [mark(SendType::Start), mark(SendType::End), mark(SendType::RequestFiles), mark(SendType::Exit)].concat(),
        {
            let junk = crypto::encrypt(&[1u8; 40], PASSWORD, ROUNDS).unwrap();
            let mut info = SendInfo { description: CF_HDROP.into(), parameter1: junk.len() as i32, ..SendInfo::new(SendType::DataStart) };
            let mut out = [mark(SendType::Start), record(&info), junk].concat();
            info.kind = SendType::DataEnd;
            out.extend([record(&info), mark(SendType::End), mark(SendType::RequestFiles), mark(SendType::Exit)].concat());
            out
        },
    ] {
        let (outcome, keeper, written) = serve(&granted, bytes);
        assert!(outcome.is_ok() && keeper.asked.is_empty());
        assert_eq!(Reader { rest: &written }.info(), SendInfo { parameter1: 0, ..SendInfo::new(SendType::End) });
    }
    // A list whose clip was never ended is not there yet (Ditto looks in the clips it has).
    let mut unfinished = ditto_request(&granted);
    let end = ENCRYPTED_SEND_INFO_LEN;
    unfinished.drain(unfinished.len() - 2 * end..unfinished.len() - end);
    unfinished.extend(mark(SendType::Exit));
    let (outcome, keeper, _) = serve(&granted, unfinished);
    assert!(outcome.is_ok() && keeper.asked.is_empty());
    // Without a keeper there is nobody to grant anything.
    let mut pipe = Pipe::new(ditto_request_and_exit(&files));
    let received = session::receive(&mut pipe, &strings(&["", PASSWORD]), &AtomicUsize::new(0), &Limits::default(), &Budget::new(usize::MAX)).unwrap();
    assert!(received.files_requested && received.clips.is_empty());
    assert_eq!(pipe.output.len(), ENCRYPTED_SEND_INFO_LEN);
}

#[test]
fn a_connection_can_bring_clips_and_ask_for_files() {
    // As Ditto's server: a request forgets the clips before it, what comes after is kept.
    let (_dir, files) = local_files(&[("a.txt", b"A")]);
    let mut bytes = ditto_request(&files);
    bytes.extend(ditto_request(&files));
    bytes.extend([mark(SendType::Start), mark(SendType::End), mark(SendType::Exit)].concat());
    let (outcome, keeper, _) = serve(&files, bytes);
    assert_eq!(outcome.unwrap().clips.len(), 1);
    assert_eq!(keeper.sent, vec![Sent { files: 1, bytes: 1 }; 2]);
}

#[test]
fn what_was_granted_can_be_taken_back_while_it_is_sent() {
    let large = noise(3 * CHUNK + 1, 13);
    let (_dir, files) = local_files(&[("a.txt", b"A"), ("large.bin", &large), ("c.txt", b"C")]);
    // Asked before each file and each of its pieces: 2 for the first, 5 for the second, 2 for the last.
    for patience in 0..9 {
        let (outcome, keeper, written) = serve_while(patience, &files, ditto_request_and_exit(&files));
        assert!(matches!(outcome, Err(NetError::Cancelled)), "{patience}");
        assert!(keeper.sent.is_empty(), "{patience}");
        // Nothing is sent after the "no": the pieces before it, and no end.
        let sent = written.windows(64).any(|w| w == &large[3 * CHUNK - 64..3 * CHUNK]);
        assert_eq!(sent, patience >= 6, "{patience}");
        let mut place = Place::new();
        let wanted: Vec<&str> = files.iter().map(String::as_str).collect();
        assert!(matches!(place.fetch(&wanted, written), Err(NetError::Closed)), "what came is thrown away ({patience})");
    }
    let (outcome, keeper, _) = serve_while(9, &files, ditto_request_and_exit(&files));
    assert!(outcome.is_ok() && keeper.sent.len() == 1);
}

#[test]
fn one_connection_cannot_ask_for_ever() {
    let (_dir, files) = local_files(&[("a.txt", b"A")]);
    let asking = |times: usize| [ditto_request(&files).repeat(times), mark(SendType::Exit)].concat();
    let (outcome, keeper, _) = serve(&files, asking(8));
    assert!(outcome.unwrap().files_requested);
    assert_eq!(keeper.asked.len(), 8);
    let (outcome, keeper, _) = serve(&files, asking(9));
    assert!(matches!(outcome, Err(NetError::Protocol(_))));
    assert_eq!(keeper.asked.len(), 8);
    // Also when nothing is asked for each time.
    let (outcome, keeper, _) = serve(&files, mark(SendType::RequestFiles).repeat(9));
    assert!(matches!(outcome, Err(NetError::Protocol(_))) && keeper.asked.is_empty());
}

// ---- between two Ditto-RS ----------------------------------------------------------------------------------

#[test]
fn between_two_ditto_rs_the_files_are_encrypted() {
    let secret = b"a secret that is easy to find in a stream of bytes".repeat(3);
    // Around the size of a piece, where the arithmetic is.
    let (one, two, three) = (noise(ENCRYPTED_CHUNK, 5), noise(ENCRYPTED_CHUNK + 1, 6), noise(2 * ENCRYPTED_CHUNK - 1, 7));
    let (_dir, files) = local_files(&[("secret.txt", &secret), ("empty", b""), ("one", &one), ("two", &two), ("three", &three)]);
    let wanted: Vec<&str> = files.iter().map(String::as_str).collect();

    let request = request_for(&wanted);
    let (outcome, keeper, written) = serve(&files, [request, mark(SendType::Exit)].concat());
    assert!(outcome.is_ok());
    assert_eq!(keeper.sent.len(), 1);
    assert!(!written.windows(20).any(|w| w == &secret[..20]), "the file can be read on the way");
    assert!(!written.windows(20).any(|w| w == &one[..20]));
    let mut place = Place::new();
    let all = place.fetch(&wanted, written.clone()).unwrap();
    assert_eq!(all, got(&[("secret.txt", &secret), ("empty", b""), ("one", &one), ("two", &two), ("three", &three)]));

    // The same for a Ditto, which does not know the mark: as they are.
    let (_, _, plain) = serve(&files, ditto_request_and_exit(&files));
    assert!(plain.windows(20).any(|w| w == &secret[..20]));
    let mut reader = Reader { rest: &plain };
    assert_eq!(reader.info().extra, [0; 15]);
    assert_eq!(reader.info().extra, [0; 15]);

    // Damage is noticed wherever it is, and a piece cannot be left out or swapped for another.
    let first_piece = 2 * ENCRYPTED_SEND_INFO_LEN;
    let mut damaged = written.clone();
    damaged[first_piece + 200] ^= 1;
    assert!(matches!(place.fetch(&wanted, damaged), Err(NetError::WrongPassword)));
    let piece = crypto::encrypted_len(secret.len());
    let mut other = written.clone();
    other.splice(first_piece..first_piece + piece, crypto::encrypt(&vec![b'x'; secret.len()], PASSWORD, ROUNDS).unwrap());
    assert!(matches!(place.fetch(&wanted, other), Err(NetError::Damaged)));
    let mut shorter = written;
    shorter.splice(first_piece..first_piece + piece, crypto::encrypt(&vec![b'x'; secret.len() - 1], PASSWORD, ROUNDS).unwrap());
    assert!(place.fetch(&wanted, shorter).is_err());
}

#[test]
fn the_mark_is_the_only_thing_that_is_looked_at() {
    let plain = SendInfo::new(SendType::RequestFiles);
    assert!(!asks_for_encryption(&plain));
    let with_mark = marked(plain.clone(), true);
    assert!(asks_for_encryption(&with_mark) && !asks_for_encryption(&marked(plain.clone(), false)));
    // It survives the record, and leaves every other member as it was.
    let bytes = with_mark.encode();
    assert_eq!(&bytes[layout::EXTRA..layout::EXTRA + 8], b"RS-enc1\0");
    let mut without = bytes;
    without[layout::EXTRA..layout::EXTRA + layout::EXTRA_LEN].fill(0);
    assert_eq!(without, plain.encode());
    assert_eq!(SendInfo::decode(&bytes).unwrap(), with_mark);
    for other in [*b"RS-enc2\0\0\0\0\0\0\0\0", *b"rs-enc1\0\0\0\0\0\0\0\0", [0xff; 15]] {
        assert!(!asks_for_encryption(&SendInfo { extra: other, ..plain.clone() }));
    }
}

#[test]
fn an_announced_file_that_is_not_encrypted_is_not_read_as_if_it_were() {
    // The mark in the record decides, for each file.
    let mut place = Place::new();
    let mut bytes = record(&SendInfo { parameter1: 2, ..SendInfo::new(SendType::Start) });
    bytes.extend(file("C:\\a.txt", b"as it is"));
    let body = crypto::encrypt(b"encrypted", PASSWORD, ROUNDS).unwrap();
    let info = SendInfo { description: "C:\\b.txt".into(), parameter1: 9, ..SendInfo::new(SendType::DataStart) };
    bytes.extend(record(&marked(info.clone(), true)));
    bytes.extend(body);
    bytes.extend(record(&SendInfo { kind: SendType::DataEnd, parameter1: 1, parameter2: 1, md5: md5(b"encrypted"), ..info }));
    bytes.extend(mark(SendType::End));
    assert_eq!(place.fetch(&["C:\\a.txt", "C:\\b.txt"], bytes).unwrap(), got(&[("a.txt", b"as it is"), ("b.txt", b"encrypted")]));
}

// ---- times -----------------------------------------------------------------------------------------------

#[test]
fn file_times_are_windows_file_times() {
    let at = |secs: u64, nanos: u32| UNIX_EPOCH + Duration::new(secs, nanos);
    for time in [at(0, 0), at(1, 100), at(1_700_000_000, 123_456_700), at(4_102_444_800, 0), UNIX_EPOCH - Duration::from_secs(86_400 * 365 * 100)] {
        let (low, high) = to_filetime(Some(time));
        // The epoch of Unix has a low half that is not zero, as almost every time has.
        assert_eq!(from_filetime(low, high), Some(time), "{time:?}");
    }
    assert_eq!(to_filetime(Some(UNIX_EPOCH)), ((FILETIME_1970 as u32) as i32, (FILETIME_1970 >> 32) as i32));
    assert_eq!(to_filetime(None), (0, 0));
    // Before Windows counts: there is no such time. (On Windows it cannot even be said.)
    if let Some(early) = UNIX_EPOCH.checked_sub(Duration::from_secs(86_400 * 366 * 400)) {
        assert_eq!(to_filetime(Some(early)), (0, 0));
    }
    // "Info.m_lParameter1 != 0 && Info.m_lParameter2 != 0"
    for (low, high) in [(0, 0), (0, 5), (5, 0), (-1, -1)] {
        assert_eq!(from_filetime(low, high), None);
    }
    // The largest there are do not overflow.
    for (low, high) in [(i32::MAX, i32::MAX), (i32::MIN, i32::MIN), (-1, i32::MAX), (1, 1), (-2, -1)] {
        let _ = from_filetime(low, high);
    }
}
