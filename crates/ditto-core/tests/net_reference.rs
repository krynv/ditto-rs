//! The network code against bytes made by Ditto's own code.
//!
//! The files in `tests/fixtures/net` were written by a small harness that compiles, unchanged,
//! Ditto's `EncryptDecrypt/Encryption.cpp`, `rijndael.cpp`, `sha2.cpp` and `MemUtil.cpp` and
//! the `CSendInfo` class of `src/ServerDefines.h` (the harness is in `tools/net-reference`).
//! Only the Windows headers and the source of random numbers were stood in for: the random
//! bytes of every message are chosen by the harness and written down, so the same message
//! can be made again here.
//!
//! * `<name>.plain` / `<name>.enc`: data and what `CEncryption::Encrypt` made of it, with the
//!   password and random bytes listed in `messages.txt`. The `info_*` ones are `CSendInfo`
//!   objects as `Client.cpp` fills them.
//! * `session_*.stream`: everything a Ditto client writes to the socket over one connection,
//!   in the order `CClient::SendItem`, `SendClipFormat` and `CloseConnection` write it. The
//!   n-th encrypted message (from 0) uses the random bytes `(n * 131 + i * 29 + 7) % 251`.
//!   `session_*.txt` is what the receiving side of the harness, which follows
//!   `CServer::RunThread`, kept of it.
//! * `files_answer.stream`: what `CFileSend` (`FileSend.cpp`, with Ditto's own `Md5.cpp`) writes
//!   when it is asked for files; `files_question.stream`: what a client writes to ask for the
//!   files listed in `files_list.data` (`CClient::RequestCopiedFiles`).
//!
//! Both directions are covered: what Ditto encrypted is decrypted here, and what is encrypted
//! here with the same random bytes is the same, byte for byte, as what Ditto made, so Ditto
//! reads it. With a Ditto source folder at hand, `tools/net-reference/check.sh` goes further:
//! it makes these files again and compares them, lets Ditto's code read what is encrypted
//! here with fresh random bytes, and lets the app exchange clips and files with Ditto's own code
//! (`SendSocket.cpp`, `RecieveSocket.cpp`, `FileSend.cpp`, `FileRecieve.cpp`) over 127.0.0.1.

use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, UNIX_EPOCH};

use ditto_core::net::crypto::{self, STD_KEY_ROUNDS, Seeds};
use ditto_core::net::files::{self, FileLimits, Request};
use ditto_core::net::received::{self, Folder};
use ditto_core::net::remote;
use ditto_core::net::session::{self, Budget, Identity, Limits, OutgoingClip, ReceivedClip, Sender, WireFormat};
use ditto_core::net::wire::{self, SendInfo, SendType};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/net/", $name)).as_slice()
    };
}

/// Every single message: name, the data, what Ditto encrypted it to.
const MESSAGES: &[(&str, &[u8], &[u8])] = &[
    ("unicode_text", fixture!("unicode_text.plain"), fixture!("unicode_text.enc")),
    ("one_byte", fixture!("one_byte.plain"), fixture!("one_byte.enc")),
    ("fifteen_bytes", fixture!("fifteen_bytes.plain"), fixture!("fifteen_bytes.enc")),
    ("one_block", fixture!("one_block.plain"), fixture!("one_block.enc")),
    ("two_blocks_and_one", fixture!("two_blocks_and_one.plain"), fixture!("two_blocks_and_one.enc")),
    ("four_kilobytes", fixture!("four_kilobytes.plain"), fixture!("four_kilobytes.enc")),
    ("info_start", fixture!("info_start.plain"), fixture!("info_start.enc")),
    ("info_start_long", fixture!("info_start_long.plain"), fixture!("info_start_long.enc")),
    ("info_data_start", fixture!("info_data_start.plain"), fixture!("info_data_start.enc")),
    ("info_exit", fixture!("info_exit.plain"), fixture!("info_exit.enc")),
];

const TEXT: &[u8] = fixture!("text.data");
const BOLD_TEXT: &[u8] = fixture!("bold_text.data");
const BOLD_ANSI: &[u8] = fixture!("bold_ansi.data");
const BOLD_HTML: &[u8] = fixture!("bold_html.data");
const BOLD_RTF: &[u8] = fixture!("bold_rtf.data");
const IMAGE_DIB: &[u8] = fixture!("image_dib.data");

/// Password and random bytes of a message, from `messages.txt`.
fn recipe(name: &str) -> (String, Seeds) {
    let line = include_str!("fixtures/net/messages.txt")
        .lines()
        .find(|line| line.split('\t').next() == Some(name))
        .unwrap_or_else(|| panic!("{name} is not in messages.txt"));
    let fields: Vec<&str> = line.split('\t').collect();
    assert_eq!(fields.len(), 3, "{line}");
    let hex = fields[2];
    assert_eq!(hex.len(), 128);
    let mut random = [0u8; 64];
    for (i, byte) in random.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap();
    }
    (fields[1].to_string(), Seeds::from_bytes(&random))
}

/// The random bytes the harness gives the n-th encrypted message of a connection.
fn connection_seeds() -> impl FnMut() -> Result<Seeds, ditto_core::net::NetError> + Send + 'static {
    let mut message = 0usize;
    move || {
        let mut random = [0u8; 64];
        for (i, byte) in random.iter_mut().enumerate() {
            *byte = ((message * 131 + i * 29 + 7) % 251) as u8;
        }
        message += 1;
        Ok(Seeds::from_bytes(&random))
    }
}

fn receive(stream: &[u8], passwords: &[&str]) -> Vec<ReceivedClip> {
    let passwords: Vec<String> = passwords.iter().map(|p| p.to_string()).collect();
    let mut pipe = Cursor::new(stream.to_vec());
    session::receive(&mut pipe, &passwords, &AtomicUsize::new(0), &Limits::default(), &Budget::new(usize::MAX)).unwrap().clips
}

fn format(name: &str, data: &[u8]) -> WireFormat {
    (name.to_string(), data.to_vec())
}

#[test]
fn every_message_is_listed() {
    let listed = include_str!("fixtures/net/messages.txt").lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).count();
    assert_eq!(listed, MESSAGES.len());
}

#[test]
fn what_dittos_code_encrypted_is_decrypted() {
    for (name, plain, encrypted) in MESSAGES {
        let (password, _) = recipe(name);
        assert_eq!(crypto::decrypt(encrypted, &password).unwrap(), *plain, "{name}");
        assert!(crypto::decrypt(encrypted, "not the password").is_err(), "{name}");
    }
}

#[test]
fn encryption_gives_the_bytes_dittos_code_gives() {
    for (name, plain, encrypted) in MESSAGES {
        let (password, seeds) = recipe(name);
        let ours = crypto::encrypt_with(plain, &password, STD_KEY_ROUNDS, &seeds).unwrap();
        assert!(ours == *encrypted, "{name}: the message differs from the one Ditto's code made");
    }
}

#[test]
fn records_filled_by_ditto_are_read() {
    let start = SendInfo::decode(fixture!("info_start.plain")).unwrap();
    assert_eq!(
        start,
        SendInfo {
            ip: "192.168.1.23".into(),
            computer_name: "OFFICE-PC".into(),
            description: "Hello from Ditto".into(),
            manual_send: true,
            ..SendInfo::new(SendType::Start)
        }
    );
    assert_eq!((start.version, start.parameter1, start.parameter2, start.respond_port), (1, -1, -1, 0));

    // A description longer than the member: Ditto's strncpy cut it inside the two bytes of
    // "é", and the half character is not read.
    let long = SendInfo::decode(fixture!("info_start_long.plain")).unwrap();
    assert_eq!(long.description, "x".repeat(248));
    assert_eq!(long.computer_name, "DESKTOP-ABC1234");
    assert_eq!(long.ip, "10.0.0.7");
    assert!(!long.manual_send);
    assert_eq!(long.respond_port, 23444, "sent because the sender's own port is not the default");

    let data_start = SendInfo::decode(fixture!("info_data_start.plain")).unwrap();
    assert_eq!(data_start.kind, SendType::DataStart);
    assert_eq!(data_start.description, "CF_UNICODETEXT");
    assert_eq!(data_start.parameter1 as usize, fixture!("unicode_text.enc").len());
    assert_eq!(data_start.parameter2, -1);

    assert_eq!(SendInfo::decode(fixture!("info_exit.plain")).unwrap(), SendInfo::new(SendType::Exit));
}

#[test]
fn records_are_filled_byte_for_byte_like_dittos() {
    let start = SendInfo {
        ip: "192.168.1.23".into(),
        computer_name: "OFFICE-PC".into(),
        description: "Hello from Ditto".into(),
        manual_send: true,
        respond_port: wire::respond_port(23443, 23443),
        ..SendInfo::new(SendType::Start)
    };
    assert_eq!(start.encode().as_slice(), fixture!("info_start.plain"));

    let data_start = SendInfo { description: "CF_UNICODETEXT".into(), parameter1: 204, ..SendInfo::new(SendType::DataStart) };
    assert_eq!(data_start.encode().as_slice(), fixture!("info_data_start.plain"));
    assert_eq!(SendInfo::new(SendType::Exit).encode().as_slice(), fixture!("info_exit.plain"));

    // The one place where the bytes differ on purpose: text too long for its member is cut
    // before a character, where Ditto cuts through it.
    let long = SendInfo {
        ip: "10.0.0.7".into(),
        computer_name: "DESKTOP-ABC1234".into(),
        description: format!("{}é and the rest is cut off", "x".repeat(248)),
        respond_port: wire::respond_port(23444, 23443),
        ..SendInfo::new(SendType::Start)
    };
    let (ours, dittos) = (long.encode(), fixture!("info_start_long.plain"));
    let different: Vec<usize> = (0..360).filter(|&i| ours[i] != dittos[i]).collect();
    assert_eq!(different, vec![wire::layout::DESCRIPTION + 248]);
    assert_eq!((ours[296], dittos[296]), (0, 0xc3));
}

#[test]
fn a_connection_from_a_ditto_client_is_received() {
    let clips = receive(fixture!("session_text.stream"), &["LetMeIn"]);
    assert_eq!(
        clips,
        vec![ReceivedClip {
            description: "Hello from Ditto".into(),
            computer_name: "OFFICE-PC".into(),
            claimed_ip: "192.168.1.23".into(),
            manual_send: true,
            respond_port: 0,
            formats: vec![format("CF_UNICODETEXT", TEXT)],
        }]
    );
    // Also when the sender's password is one of our extra receive passwords.
    assert_eq!(receive(fixture!("session_text.stream"), &["ours", "another", "LetMeIn"]).len(), 1);
}

#[test]
fn three_clips_over_one_connection_from_a_ditto_client_are_received() {
    let clips = receive(fixture!("session_three_clips.stream"), &["LetMeIn"]);
    assert_eq!(clips.len(), 3);
    for clip in &clips {
        assert_eq!((clip.computer_name.as_str(), clip.claimed_ip.as_str(), clip.manual_send, clip.respond_port), ("DESKTOP-ABC1234", "10.0.0.7", false, 23444));
    }
    assert_eq!(clips[0].description, "Bold é");
    assert_eq!(
        clips[0].formats,
        vec![format("CF_TEXT", BOLD_ANSI), format("Rich Text Format", BOLD_RTF), format("CF_UNICODETEXT", BOLD_TEXT), format("HTML Format", BOLD_HTML)]
    );
    assert_eq!(clips[1].description, "CF_DIB");
    assert_eq!(clips[1].formats, vec![format("CF_DIB", IMAGE_DIB)]);
    // Ditto does not send a format without data.
    assert_eq!(clips[2].formats, vec![format("CF_UNICODETEXT", TEXT)]);
}

#[test]
fn what_is_sent_is_byte_for_byte_what_a_ditto_client_sends() {
    let identity = Identity { computer_name: "OFFICE-PC".into(), ip: "192.168.1.23".into(), respond_port: wire::respond_port(23443, 23443) };
    let mut sender = Sender::new(Vec::new(), "LetMeIn", identity).unwrap().seeds_from(connection_seeds());
    let formats = [format("CF_UNICODETEXT", TEXT)];
    assert_eq!(sender.send_clip(&OutgoingClip { description: "Hello from Ditto", manual_send: true, formats: &formats }).unwrap(), 1);
    let ours = sender.finish().unwrap();
    assert!(ours == fixture!("session_text.stream"), "the connection differs from the one made with Ditto's code");

    let identity = Identity { computer_name: "DESKTOP-ABC1234".into(), ip: "10.0.0.7".into(), respond_port: wire::respond_port(23444, 23443) };
    let mut sender = Sender::new(Vec::new(), "LetMeIn", identity).unwrap().seeds_from(connection_seeds());
    let bold = [format("CF_TEXT", BOLD_ANSI), format("Rich Text Format", BOLD_RTF), format("CF_UNICODETEXT", BOLD_TEXT), format("HTML Format", BOLD_HTML)];
    let image = [format("CF_DIB", IMAGE_DIB)];
    let with_empty = [format("Some Empty Format", &[]), format("CF_UNICODETEXT", TEXT)];
    assert_eq!(sender.send_clip(&OutgoingClip { description: "Bold é", manual_send: false, formats: &bold }).unwrap(), 4);
    assert_eq!(sender.send_clip(&OutgoingClip { description: "CF_DIB", manual_send: false, formats: &image }).unwrap(), 1);
    assert_eq!(sender.send_clip(&OutgoingClip { description: "Hello from Ditto", manual_send: false, formats: &with_empty }).unwrap(), 1);
    let ours = sender.finish().unwrap();
    assert!(ours == fixture!("session_three_clips.stream"), "the connection differs from the one made with Ditto's code");
}

// ---- copied files --------------------------------------------------------------------------------

/// A connection in memory: what the peer wrote is read, what is written is collected.
struct Pipe {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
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

/// A stream as its records, and after each `DATA_START` the bytes it announces.
fn taken_apart(mut stream: &[u8]) -> Vec<(SendInfo, Vec<u8>)> {
    let mut parts = Vec::new();
    while !stream.is_empty() {
        let (record, rest) = stream.split_at(wire::ENCRYPTED_SEND_INFO_LEN);
        let info = SendInfo::decode(&crypto::decrypt(record, "LetMeIn").unwrap()).unwrap();
        let (data, rest) = rest.split_at(if info.kind == SendType::DataStart { info.parameter1 as usize } else { 0 });
        parts.push((info, data.to_vec()));
        stream = rest;
    }
    parts
}

/// Ask a computer that answers with `answer` for these files: what came, and what it was sent.
fn fetch(list: &[&str], answer: &[u8], folder: &mut Folder) -> (Result<usize, ditto_core::net::NetError>, Vec<u8>) {
    let list: Vec<String> = list.iter().map(|file| file.to_string()).collect();
    let mut pipe = Pipe { input: Cursor::new(answer.to_vec()), output: Vec::new() };
    let request = Request { files: &list, password: "LetMeIn", passwords: &["LetMeIn".to_string()], rounds: STD_KEY_ROUNDS, limits: &FileLimits::default() };
    (files::fetch(&mut pipe, &request, folder, &|| None, &mut |_| true), pipe.output)
}

/// The bytes of the files in `files_answer.stream`, as `make_fixtures.py` made them.
fn reference_files() -> [(&'static str, Vec<u8>); 3] {
    [("report.pdf", b"%PDF-1.7 a report".to_vec()), ("empty.txt", Vec::new()), ("chunks.bin", (0..70_000u32).map(|i| (i * 7 % 251) as u8).collect())]
}

#[test]
fn files_sent_by_dittos_own_code_are_received() {
    let dir = tempfile::tempdir().unwrap();
    let mut folder = Folder::create(&dir.path().join(received::FOLDER)).unwrap();
    let (came, _) = fetch(&["report.pdf", "folder", "empty.txt", "gone.txt", "chunks.bin"], fixture!("files_answer.stream"), &mut folder);
    assert_eq!(came.unwrap(), 3, "a folder and a file that is not there are left out");
    for (path, (name, bytes)) in folder.files().iter().zip(reference_files()) {
        assert_eq!(path.file_name().unwrap(), name);
        assert!(std::fs::read(path).unwrap() == bytes, "{name}");
        // Its MD5 was checked; this is its time stamp.
        assert_eq!(std::fs::metadata(path).unwrap().modified().unwrap(), UNIX_EPOCH + Duration::from_secs(1_700_000_000), "{name}");
    }
}

#[test]
fn files_are_sent_record_for_record_like_dittos() {
    let dittos = taken_apart(fixture!("files_answer.stream"));
    let dir = tempfile::tempdir().unwrap();
    let mut list: Vec<String> = Vec::new();
    for (name, bytes) in reference_files() {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
        list.push(path.to_str().unwrap().to_string());
    }
    let mut stream = Vec::new();
    files::send(&mut stream, "LetMeIn", STD_KEY_ROUNDS, &list, false, &mut || true).unwrap();
    let mut ours = taken_apart(&stream);
    // Ditto was given names without a folder.
    for (info, _) in &mut ours {
        info.description = info.description.rsplit(['/', '\\']).next().unwrap().to_string();
    }
    // It counts everything that is not a folder, the file that is not there with them.
    assert_eq!((dittos[0].0.parameter1, ours[0].0.parameter1), (4, 3));
    for (info, _) in &mut ours {
        if matches!(info.kind, SendType::Start | SendType::End) {
            info.parameter1 = 4;
        }
    }
    assert!(ours == dittos, "the records or the bytes differ from those of Ditto's code");
}

/// Grants what it is asked for, and notes it.
struct Asked(Vec<Vec<String>>);

impl session::FileKeeper for Asked {
    fn grant(&mut self, requested: &[String]) -> Vec<String> {
        self.0.push(requested.to_vec());
        requested.to_vec()
    }
}

#[test]
fn a_request_made_by_a_ditto_client_is_understood() {
    let mut bytes = fixture!("files_question.stream").to_vec();
    bytes.extend(crypto::encrypt(&SendInfo::new(SendType::Exit).encode(), "LetMeIn", STD_KEY_ROUNDS).unwrap());
    let mut pipe = Pipe { input: Cursor::new(bytes), output: Vec::new() };
    let mut asked = Asked(Vec::new());
    let got = session::receive_with(&mut pipe, &["LetMeIn".to_string()], &AtomicUsize::new(0), &Limits::default(), &Budget::new(usize::MAX), &mut asked, STD_KEY_ROUNDS).unwrap();
    assert!(got.files_requested && got.clips.is_empty());
    assert_eq!(asked.0, vec![vec!["/Users/alex/report.pdf".to_string(), "/Users/alex/Grüße ✓.txt".to_string()]]);
    // Neither file is there: the answer is a lone END.
    assert_eq!(taken_apart(&pipe.output), vec![(SendInfo { parameter1: 0, ..SendInfo::new(SendType::End) }, Vec::new())]);
}

#[test]
fn files_are_asked_for_record_for_record_like_a_ditto_client_does() {
    let dir = tempfile::tempdir().unwrap();
    let mut folder = Folder::create(&dir.path().join(received::FOLDER)).unwrap();
    let list = ["/Users/alex/report.pdf", "/Users/alex/Grüße ✓.txt"];
    assert_eq!(remote::to_hdrop(&list.map(String::from)), fixture!("files_list.data"));
    let (_, written) = fetch(&list, &[], &mut folder);
    // The list is a message of its own, with random bytes of its own.
    let readable = |stream: &[u8]| -> Vec<(SendInfo, Vec<u8>)> {
        let parts = taken_apart(stream).into_iter();
        parts.map(|(info, data)| (info, if data.is_empty() { data } else { crypto::decrypt(&data, "LetMeIn").unwrap() })).collect()
    };
    let (mut ours, dittos) = (readable(&written), readable(fixture!("files_question.stream")));
    assert_eq!(dittos.len(), 5);
    // The one difference: a mark in bytes that are zero in everything Ditto sends, and that it
    // does not look at. It says that this is a Ditto-RS, which takes files encrypted.
    let (request, _) = ours.last_mut().unwrap();
    assert!(files::asks_for_encryption(request));
    request.extra = [0; 15];
    assert!(dittos.iter().all(|(info, _)| info.extra == [0; 15]));
    assert_eq!(ours, dittos);
}

#[test]
fn the_reference_receiver_kept_what_was_sent() {
    // What the harness, following CServer::RunThread, made of its own streams: the same clips
    // and formats this code reads from them (sizes here, contents in the tests above).
    let report = include_str!("fixtures/net/session_three_clips.txt");
    let kept: Vec<&str> = report.lines().collect();
    assert_eq!(kept.iter().filter(|l| l.starts_with("clip ")).count(), 3);
    assert_eq!(kept.last(), Some(&"kept 3"));
    let clips = receive(fixture!("session_three_clips.stream"), &["LetMeIn"]);
    let ours: Vec<String> = clips.iter().flat_map(|c| c.formats.iter().map(|(name, data)| format!("format name={name} size={}", data.len()))).collect();
    let theirs: Vec<String> = kept.iter().filter(|l| l.starts_with("format ")).map(|l| l.split(" sha256=").next().unwrap().to_string()).collect();
    assert_eq!(ours, theirs);
}

#[cfg(feature = "store")]
mod conversion {
    use ditto_core::formats;
    use ditto_core::imaging;
    use ditto_core::model::ClipContent;
    use ditto_core::net::formats::{from_wire, received_description, to_wire};

    use super::*;

    #[test]
    fn clips_from_ditto_become_clips_here() {
        let clips = receive(fixture!("session_three_clips.stream"), &["LetMeIn"]);

        let bold = from_wire(clips[0].formats.clone());
        assert!(bold.problems.is_empty(), "{:?}", bold.problems);
        assert_eq!(
            bold.content,
            ClipContent::from_text("Bold é").with(formats::HTML, "<b>Bold</b> é".as_bytes().to_vec()).with(formats::RTF, b"{\\rtf1\\ansi{\\b Bold} \\'e9}".to_vec())
        );
        let names: Vec<String> = clips[0].formats.iter().map(|(n, _)| n.clone()).collect();
        assert_eq!(
            received_description(&clips[0].description, &names, &bold.content, Some((&clips[0].computer_name, "10.0.0.7")), 500),
            "Bold é\n(DESKTOP-ABC1234)(10.0.0.7)"
        );

        // The bitmap: red and white above blue and green.
        let image = from_wire(clips[1].formats.clone());
        let pixels = imaging::decode(image.content.png().unwrap()).unwrap().to_rgb8();
        assert_eq!(pixels.dimensions(), (2, 2));
        assert_eq!([pixels.get_pixel(0, 0).0, pixels.get_pixel(1, 0).0], [[255, 0, 0], [255, 255, 255]]);
        assert_eq!([pixels.get_pixel(0, 1).0, pixels.get_pixel(1, 1).0], [[0, 0, 255], [0, 255, 0]]);
        assert_eq!(received_description(&clips[1].description, &["CF_DIB".to_string()], &image.content, None, 500), "Image 2 × 2");

        let text = from_wire(clips[2].formats.clone());
        assert_eq!(text.content, ClipContent::from_text("Hello from Ditto\r\nGrüße, 你好 ✓"));
    }

    #[test]
    fn our_formats_are_the_bytes_ditto_holds_for_the_same_clip() {
        let bold = ClipContent::from_text("Bold é").with(formats::HTML, "<b>Bold</b> é".as_bytes().to_vec()).with(formats::RTF, b"{\\rtf1\\ansi{\\b Bold} \\'e9}".to_vec());
        let ours = to_wire(&bold).formats;
        assert_eq!(ours, vec![format("CF_UNICODETEXT", BOLD_TEXT), format("HTML Format", BOLD_HTML), format("Rich Text Format", BOLD_RTF)]);
        assert_eq!(to_wire(&ClipContent::from_text("Hello from Ditto\r\nGrüße, 你好 ✓")).formats, vec![format("CF_UNICODETEXT", TEXT)]);
    }

    /// The other direction with fresh random bytes, for `tools/net-reference/check.sh`: every
    /// message, and a connection of clips as the app sends them, are written to the folder
    /// named by `DITTO_RS_NET_REFERENCE_OUT`, where the harness built from Ditto's code reads
    /// them. `session_app.rust.expected.txt` is what its receiving side has to report.
    #[test]
    #[ignore = "writes files for tools/net-reference/check.sh"]
    fn write_messages_for_dittos_code_to_read() {
        use sha2::{Digest, Sha256};
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let dir = std::path::PathBuf::from(std::env::var_os("DITTO_RS_NET_REFERENCE_OUT").expect("set DITTO_RS_NET_REFERENCE_OUT to a folder to write to"));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, plain, _) in MESSAGES {
            let (password, _) = recipe(name);
            std::fs::write(dir.join(format!("{name}.rust.enc")), crypto::encrypt(plain, &password, STD_KEY_ROUNDS).unwrap()).unwrap();
        }

        let clips = [
            ("Bold é", true, ClipContent::from_text("Bold é").with(formats::HTML, "<b>Bold</b> é".as_bytes().to_vec()).with(formats::RTF, b"{\\rtf1\\ansi{\\b Bold} \\'e9}".to_vec())),
            ("Image 2 × 2", true, ClipContent::from_png(imaging::dib_to_png(IMAGE_DIB).unwrap())),
            ("Hello from Ditto-RS\nand a second line", false, ClipContent::from_text("Hello from Ditto-RS\nand a second line")),
        ];
        let identity = Identity { computer_name: wire::computer_name("Alexs-MacBook-Pro.local"), ip: "192.168.1.42".into(), respond_port: wire::respond_port(23443, 23443) };
        let mut sender = Sender::new(Vec::new(), "LetMeIn", identity).unwrap();
        let mut expected = String::new();
        for (description, manual_send, content) in &clips {
            let formats = to_wire(content).formats;
            sender.send_clip(&OutgoingClip { description, manual_send: *manual_send, formats: &formats }).unwrap();
            expected += &format!("clip desc={} computer=ALEXS-MACBOOK-P ip=192.168.1.42 manual={} respondPort=0\n", hex(description.as_bytes()), u8::from(*manual_send));
            for (name, data) in &formats {
                expected += &format!("format name={name} size={} sha256={}\n", data.len(), hex(&Sha256::digest(data)));
            }
        }
        expected += "kept 3\n";
        std::fs::write(dir.join("session_app.rust.stream"), sender.finish().unwrap()).unwrap();
        std::fs::write(dir.join("session_app.rust.expected.txt"), expected).unwrap();
    }
}
