//! Custom formats between whole computers ("Send To", "Send All Copies"): as in Ditto they go
//! along under their names, and the receiver keeps them whatever its own list says.

use super::*;

const PDF: &str = "com.adobe.pdf";

fn cells() -> ClipContent {
    ClipContent::from_text("1\t2").with("XML Spreadsheet", b"<Workbook/>".to_vec()).with("Biff12", vec![9, 8, 16, 0, 0, 0xff])
}

fn pdf() -> ClipContent {
    ClipContent::new().with(PDF, b"%PDF-1.7 \x00\xff".to_vec())
}

#[test]
fn custom_formats_cross_with_a_clip_and_alone() {
    let mac = Computer::new("mac-mini");
    let pc = Computer::with("OFFICE-PC", tuning(), |net| net.put_on_clipboard = "127.0.0.1".into());
    let ids = vec![mac.add(&cells()), mac.add(&pdf())];
    mac.node.send_to(ids, &pc.address()).unwrap();
    let got = pc.wait_for_clips(2);
    assert_eq!(got[1], ("1\t2\n(MAC-MINI)(127.0.0.1)".to_string(), cells()));
    assert_eq!(got[0], (format!("{PDF}\n(MAC-MINI)(127.0.0.1)"), pdf()), "called by its format, as in Ditto");
    assert_eq!(mac.wait_for_notice(|n| n.text.starts_with("Sent")), Notice { text: format!("Sent 2 clips to {}", pc.address()), error: false });
    assert!(pc.wait_for_notice(|n| n.text.starts_with("Received")).text.contains(PDF));
    // What is listed for the clipboard goes there whole.
    wait_until("the clip is on the clipboard", || pc.clipboard() == vec![pdf()]);
}

#[test]
fn every_copy_is_sent_with_its_custom_formats() {
    let receiver = Computer::new("receiver");
    let sender = Computer::with("sender", tuning(), |net| net.friends = vec![receiver.friend(true)]);
    assert!(sender.copy(&cells()));
    assert!(sender.copy(&pdf()));
    let got = receiver.wait_for_clips(2);
    assert_eq!((&got[1].1, &got[0].1), (&cells(), &pdf()));
}

#[test]
fn a_custom_format_put_on_the_clipboard_for_a_friend_is_not_sent_on() {
    // Two computers that send each other everything and put it on their clipboards. Should the
    // mark on what Ditto-RS writes get lost, the copy comes back and must not be passed on.
    let left = Computer::with("left", tuning(), |net| net.put_on_clipboard = "*".into());
    let right = Computer::with("right", tuning(), |net| {
        net.put_on_clipboard = "*".into();
        net.friends = vec![left.friend(true)];
    });
    let id = left.add(&pdf());
    left.node.send_to(vec![id], &right.address()).unwrap();
    wait_until("it is on the right clipboard", || right.clipboard() == vec![pdf()]);
    assert!(!right.copy(&pdf()), "that is the clip from the left");
    // Another one of the same name is a copy of its own.
    let other = ClipContent::new().with(PDF, b"%PDF-1.4".to_vec());
    assert!(right.copy(&other));
    wait_until("it arrived on the left", || left.received() == 1);
    assert_eq!(left.clips()[0].1, other);
}

#[test]
fn what_must_not_be_kept_is_not_taken_from_the_network() {
    let here = Computer::new("here");
    let identity = || Identity { computer_name: "ELSEWHERE".into(), ip: "127.0.0.1".into(), respond_port: 0 };
    let marks: Vec<WireFormat> = ["org.nspasteboard.ConcealedType", "Clipboard Viewer Ignore", "org.dittors.self", "DataObject", "a,b", "text", "png\n"].map(|name| (name.to_string(), vec![1])).into();
    let mut kept = marks.clone();
    kept.push(("Biff12".into(), vec![1, 2, 3]));
    let mut crowd: Vec<WireFormat> = (0..32).map(|n| (format!("format {n:02}"), vec![n])).collect();
    crowd.truncate(here_limit());
    for formats in [&marks, &kept, &crowd] {
        let stream = raw_connection(&here);
        let mut sender = Sender::new(&stream, PASSWORD, identity()).unwrap().key_rounds(2);
        sender.send_clip(&OutgoingClip { description: "x", manual_send: false, formats }).unwrap();
        sender.finish().unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        read_until_closed(&stream);
    }
    let got = here.wait_for_clips(2);
    let contents: Vec<&ClipContent> = got.iter().map(|(_, content)| content).collect();
    assert!(contents.contains(&&ClipContent::new().with("Biff12", vec![1, 2, 3])), "{contents:?}");
    assert!(contents.iter().any(|content| content.formats().len() == ditto_core::custom_formats::MAX_FORMATS), "as many as a clip can have");
}

/// The most formats a connection lets through for one clip.
fn here_limit() -> usize {
    Limits::default().max_formats_per_clip
}

/// For `tools/net-reference/check.sh`, which runs every test of that name: custom formats in
/// both directions between this app and Ditto's own socket code.
#[test]
#[ignore = "needs the harness built by tools/net-reference/build.sh"]
fn custom_clips_cross_between_this_app_and_dittos_own_socket_code() {
    let harness = std::env::var_os("DITTO_RS_NET_REFERENCE_HARNESS").expect("set DITTO_RS_NET_REFERENCE_HARNESS to the harness built by tools/net-reference/build.sh");
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ditto-core/tests/fixtures/net");
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let real = Tuning { key_rounds: crypto::STD_KEY_ROUNDS, ..tuning() };
    let here = Computer::with("mac-mini", real, |net| net.password = "LetMeIn".into());

    // Ditto sends two formats its user has added to Supported Types, with text and alone.
    let mut ditto = std::process::Command::new(&harness);
    ditto.args(["net-send", &here.port().to_string(), "LetMeIn", "23443", "DESKTOP-ABC1234", "10.0.0.7"]);
    ditto.args(["clip", "Hello from Ditto", "1", "fmt", "CF_UNICODETEXT"]).arg(fixtures.join("text.data"));
    ditto.args(["fmt", "Biff12"]).arg(fixtures.join("image_dib.data"));
    ditto.args(["clip", "XML Spreadsheet", "1", "fmt", "XML Spreadsheet"]).arg(fixtures.join("bold_html.data"));
    let sent = ditto.output().expect("the harness could not be started");
    assert!(sent.status.success(), "{}", String::from_utf8_lossy(&sent.stderr));
    let got = here.wait_for_clips(2);
    let data = |file: &str| std::fs::read(fixtures.join(file)).unwrap();
    assert_eq!(got[1].1, ClipContent::from_text("Hello from Ditto\r\nGrüße, 你好 ✓").with("Biff12", data("image_dib.data")));
    assert_eq!(got[0], ("XML Spreadsheet\n(DESKTOP-ABC1234)(127.0.0.1)".to_string(), ClipContent::new().with("XML Spreadsheet", data("bold_html.data"))));

    // And keeps, byte for byte and under its name, every one the app sends.
    let clips = [cells(), pdf(), ClipContent::new().with("image/svg+xml", b"<svg/>".to_vec()).with("日本語", vec![0, 1, 2])];
    let ids: Vec<i64> = clips.iter().map(|clip| here.add(clip)).collect();
    let (mut ditto, port, mut says) = ditto_receiver(&harness, "LetMeIn");
    here.node.send_to(ids.clone(), &format!("127.0.0.1:{port}")).unwrap();
    let mut kept = String::new();
    says.read_to_string(&mut kept).unwrap();
    assert!(ditto.wait().unwrap().success(), "{kept}");
    let mut expected = String::new();
    for (&id, clip) in ids.iter().zip(&clips) {
        let description = lock(&here.host.store).summary(id).unwrap().description;
        expected += &format!("clip desc={} computer=MAC-MINI ip=127.0.0.1 manual=1 respondPort={}\n", hex(description.as_bytes()), wire::respond_port(here.port(), port) as i16);
        for (format, data) in wire_formats::to_wire(clip).formats {
            expected += &format!("format name={format} size={} sha256={}\n", data.len(), hex(&Sha256::digest(&data)));
        }
    }
    assert_eq!(kept, expected + "kept 3\n");
    assert!(kept.contains("format name=Biff12 size=6 ") && kept.contains("format name=com.adobe.pdf ") && kept.contains("format name=日本語 size=3 "), "{kept}");
}
