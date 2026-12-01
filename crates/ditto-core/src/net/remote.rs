//! A clip of files that were copied on another computer (Ditto: "Remote Files").
//!
//! As in Ditto, a clip of copied files travels as the list of their paths (`CF_HDROP`) and
//! nothing more. The computer that receives it notes beside the list where it came from, and
//! fetches the files themselves from there when the clip is pasted (see [`super::files`]).
//!
//! Ditto keeps the list as the clip's `CF_HDROP` and the note as a second format, "Ditto Remote
//! CF_HDROP". Here both are one format of their own, [`FORMAT`], and such a clip has no file list
//! of the usual kind ([`formats::FILES`](crate::formats::FILES)). So nothing that handles copied
//! files can take paths named by another computer for files of this one: they are never put on
//! the clipboard as they are, never handed to another computer, and an older Ditto-RS that opens
//! the same history shows the clip and has nothing to paste of it.

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use super::wire::layout;
use crate::model::{ClipContent, formats};

/// The format of a clip that holds a [`RemoteFiles`], as JSON. It is only ever made here: a
/// format of this name that arrives from the network or the clipboard is not one.
pub const FORMAT: &str = "remote_files";

/// The Windows format that lists copied files.
pub const CF_HDROP: &str = "CF_HDROP";
/// The marker Ditto's receiver adds beside a `CF_HDROP` that came over the network.
pub const REMOTE_CF_HDROP: &str = "Ditto Remote CF_HDROP";

/// The most files one clip may list, to be sent or received. (Ditto has no limit.)
pub const MAX_FILES: usize = 1000;
/// The largest `CF_HDROP` that is looked at: a thousand paths of a thousand characters.
pub const MAX_HDROP_BYTES: usize = 2 << 20;

/// `sizeof(DROPFILES)`: where the list starts (4 bytes), a point (8), `fNC` (4), `fWide` (4).
const DROPFILES_LEN: usize = 20;
/// `sizeof(CDittoCF_HDROP)` (ServerDefines.h): `m_cIP[25]`, `m_cComputerName[16]`, a byte of
/// padding and `respondPort`.
const DITTO_MARKER_LEN: usize = 44;

/// The files of a clip that came from another computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFiles {
    /// What the sender calls itself. Only ever shown: nothing is decided by it.
    pub computer: String,
    /// Where the connection came from that brought the clip (Ditto: `UseIPFromAccept`).
    pub address: Ipv4Addr,
    /// The sender's own port when it is not the usual one, otherwise 0.
    #[serde(default)]
    pub port: u16,
    /// Which of the computers the user has named this was when the clip arrived: its address as
    /// the user typed it. Empty when it was none of them.
    #[serde(default)]
    pub friend: String,
    /// The paths exactly as the sender has them: they are what it is asked for.
    pub files: Vec<String>,
}

impl RemoteFiles {
    /// Whether the list is one this program would have made.
    fn is_sound(&self) -> bool {
        !self.files.is_empty() && self.files.len() <= MAX_FILES && self.files.iter().all(|file| !file.is_empty())
    }

    /// The paths for showing, a line each. Whatever could break a line or turn the direction of
    /// the text is replaced: the other computer chose these words.
    pub fn lines(&self) -> Vec<String> {
        self.files.iter().map(|file| shown(file)).collect()
    }
}

/// A piece of text from another computer as one harmless line.
pub fn shown(text: &str) -> String {
    text.chars().map(|c| if c.is_control() || is_invisible(c) { '\u{fffd}' } else { c }).collect()
}

/// Characters that show nothing and change how the text around them is read: directions, line
/// and paragraph separators, a zero-width space. (Joiners stay: names are written with them.)
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}' | '\u{2066}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

impl ClipContent {
    /// The files of another computer that this clip stands for, if it does.
    pub fn remote_files(&self) -> Option<RemoteFiles> {
        serde_json::from_slice::<RemoteFiles>(self.get(FORMAT)?).ok().filter(RemoteFiles::is_sound)
    }

    /// Make this a clip of files of another computer. The list takes the place of a list of
    /// local files. Without any files nothing is changed.
    pub fn set_remote_files(&mut self, remote: &RemoteFiles) {
        if !remote.is_sound() {
            return;
        }
        if let Ok(json) = serde_json::to_vec(remote) {
            self.remove(formats::FILES);
            self.set(FORMAT, json);
        }
    }
}

// ---- CF_HDROP --------------------------------------------------------------------------------

/// A `CF_HDROP`: a `DROPFILES` and the paths in UTF-16, each with a NUL, then one more NUL
/// (Ditto: `CFileRecieve::CreateCF_HDROPBuffer`).
pub fn to_hdrop(files: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DROPFILES_LEN + 2 * files.iter().map(|file| file.len() + 1).sum::<usize>() + 2);
    out.extend_from_slice(&(DROPFILES_LEN as u32).to_le_bytes()); // pFiles
    out.extend_from_slice(&[0; 12]); // pt, fNC
    out.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for file in files {
        out.extend(file.encode_utf16().filter(|&unit| unit != 0).chain(std::iter::once(0)).flat_map(u16::to_le_bytes));
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// The paths in a `CF_HDROP`, or nothing if it is not one that can be used: cut short, without
/// files, too large, or with more than [`MAX_FILES`] files. What follows the end of the list is
/// not looked at (Windows rounds the size of clipboard data up).
pub fn from_hdrop(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.len() > MAX_HDROP_BYTES {
        return None;
    }
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (start, wide) = (u32_at(0)? as usize, u32_at(16)? != 0);
    let mut rest = bytes.get(start..).filter(|_| start >= DROPFILES_LEN)?;
    let mut files = Vec::new();
    loop {
        let (file, after) = if wide {
            let end = rest.chunks_exact(2).position(|unit| unit == [0, 0])?;
            let units: Vec<u16> = rest[..end * 2].chunks_exact(2).map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect();
            (String::from_utf16_lossy(&units), &rest[(end + 1) * 2..])
        } else {
            let end = rest.iter().position(|&byte| byte == 0)?;
            (crate::text::decode_cp1252(&rest[..end]), &rest[end + 1..])
        };
        if file.is_empty() {
            return (!files.is_empty()).then_some(files);
        }
        if files.len() >= MAX_FILES {
            return None;
        }
        files.push(file);
        rest = after;
    }
}

// ---- Ditto's record of where the files are ------------------------------------------------------

/// What Ditto notes beside a `CF_HDROP` that came over the network: `CDittoCF_HDROP`, the data of
/// its "Ditto Remote CF_HDROP" format. Only read from a Ditto database that is imported, where
/// Ditto itself made it; one that arrives over the network is not looked at.
pub fn from_ditto_marker(bytes: &[u8], files: Vec<String>) -> Option<RemoteFiles> {
    let record = bytes.get(..DITTO_MARKER_LEN)?;
    let text = |field: &[u8]| String::from_utf8_lossy(&field[..field.iter().position(|&b| b == 0).unwrap_or(field.len())]).into_owned();
    let remote = RemoteFiles {
        computer: shown(&text(&record[25..25 + layout::COMPUTER_NAME_LEN])),
        address: text(&record[..25]).trim().parse().ok()?,
        port: u16::from_le_bytes([record[42], record[43]]),
        friend: String::new(),
        files,
    };
    remote.is_sound().then_some(remote)
}

// ---- how Ditto describes a clip of files ----------------------------------------------------------

/// How many files Ditto names in the description of a clip.
const DESCRIBED_FILES: usize = 5;

/// Ditto's description of a clip of copied files (`CClip::SetDescFromType`): the name and the
/// path of the first five. It is what a Ditto that gets the clip shows in its list.
pub fn ditto_description(files: &[String]) -> String {
    let described = &files[..files.len().min(DESCRIBED_FILES)];
    let mut out = String::from(if described.len() > 1 { "Copied Files - " } else { "Copied File - " });
    for file in described {
        out.push_str(last_part(file));
        out.push_str(" - ");
        out.push_str(file);
        out.push('\n');
    }
    out
}

/// Whether a description is one Ditto makes for copied files, and not a title somebody gave.
pub fn is_ditto_description(text: &str) -> bool {
    text.starts_with("Copied File - ") || text.starts_with("Copied Files - ")
}

/// The name at the end of a path of whichever system.
pub(crate) fn last_part(path: &str) -> &str {
    let path = path.trim_end_matches(['/', '\\']);
    let separators: &[char] = if path.starts_with('/') { &['/'] } else { &['/', '\\'] };
    path.rsplit(separators).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClipKind;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn remote(files: &[&str]) -> RemoteFiles {
        RemoteFiles { computer: "OFFICE-PC".into(), address: Ipv4Addr::new(192, 168, 1, 23), port: 23444, friend: "office-pc".into(), files: strings(files) }
    }

    fn clip(files: &[&str]) -> ClipContent {
        let mut content = ClipContent::new();
        content.set_remote_files(&remote(files));
        content
    }

    #[test]
    fn a_clip_of_remote_files_says_where_they_are() {
        let content = clip(&["C:\\Users\\alex\\report.pdf", "C:\\Users\\alex\\Grüße ✓.txt"]);
        assert_eq!(content.remote_files(), Some(remote(&["C:\\Users\\alex\\report.pdf", "C:\\Users\\alex\\Grüße ✓.txt"])));
        assert_eq!(content.kind(), ClipKind::Files);
        assert_eq!(content.description(500), "C:\\Users\\alex\\report.pdf\nC:\\Users\\alex\\Grüße ✓.txt");
        assert_eq!(content.description(8), "C:\\Users");
        assert_eq!(content.plain_text().as_deref(), Some("C:\\Users\\alex\\report.pdf\nC:\\Users\\alex\\Grüße ✓.txt"));
        assert_eq!(content.format_names(), vec!["remote_files"]);
    }

    #[test]
    fn remote_files_are_never_taken_for_files_of_this_computer() {
        // Whatever the other computer lists, the clip has no local file.
        let mut content = ClipContent::from_files(&["/Users/me/.ssh/id_ed25519".into()]);
        content.set_remote_files(&remote(&["/Users/me/.ssh/id_ed25519"]));
        assert!(content.files().is_empty());
        assert!(!content.has(formats::FILES));
        // And a clip of local files has no remote ones.
        assert_eq!(ClipContent::from_files(&["/Users/me/a.txt".into()]).remote_files(), None);
    }

    #[test]
    fn a_note_that_was_not_made_here_is_not_one() {
        let with = |json: &str| ClipContent::new().with(FORMAT, json.as_bytes().to_vec()).remote_files();
        assert!(with(r#"{"computer":"PC","address":"10.0.0.7","files":["a"]}"#).is_some(), "the port and the friend may be missing");
        for broken in [
            "",
            "{}",
            "[]",
            "not json",
            r#"{"computer":"PC","address":"10.0.0.7","files":[]}"#,
            r#"{"computer":"PC","address":"10.0.0.7","files":[""]}"#,
            r#"{"computer":"PC","address":"fe80::1","files":["a"]}"#,
            r#"{"computer":"PC","address":"office-pc","files":["a"]}"#,
            r#"{"computer":"PC","address":"10.0.0.7","port":70000,"files":["a"]}"#,
            r#"{"address":"10.0.0.7","files":["a"]}"#,
        ] {
            assert_eq!(with(broken), None, "{broken}");
        }
        assert_eq!(ClipContent::new().with(FORMAT, vec![0xff; 40]).remote_files(), None);
        let many = serde_json::to_vec(&remote(&vec!["a"; MAX_FILES + 1])).unwrap();
        assert_eq!(ClipContent::new().with(FORMAT, many).remote_files(), None);
        // Nothing to list, nothing set.
        assert!(clip(&[]).is_empty());
        assert!(clip(&vec!["a"; MAX_FILES + 1]).is_empty());
        // A clip that only has a broken note is described like any clip with an unknown format.
        let broken = ClipContent::new().with(FORMAT, b"x".to_vec());
        assert_eq!((broken.kind(), broken.plain_text()), (ClipKind::Other, None));
    }

    #[test]
    fn a_path_cannot_break_out_of_its_line() {
        let content = clip(&["/tmp/a\nCopied from your bank", "/tmp/b\u{202e}gpj.exe", "/tmp/c\u{2028}d", "/tmp/e\tf\u{7f}", "/tmp/👩\u{200d}🔬"]);
        assert_eq!(
            content.description(500),
            "/tmp/a\u{fffd}Copied from your bank\n/tmp/b\u{fffd}gpj.exe\n/tmp/c\u{fffd}d\n/tmp/e\u{fffd}f\u{fffd}\n/tmp/👩\u{200d}🔬"
        );
        // What is asked for is the path as it came.
        assert_eq!(content.remote_files().unwrap().files[0], "/tmp/a\nCopied from your bank");
    }

    #[test]
    fn other_formats_of_the_clip_stay() {
        let mut content = ClipContent::from_text("report.pdf");
        content.set_remote_files(&remote(&["C:\\report.pdf"]));
        assert_eq!(content.text(), Some("report.pdf"));
        assert_eq!(content.plain_text().as_deref(), Some("report.pdf"));
        assert_eq!(content.kind(), ClipKind::Files, "files go first, as in a clip of local files");
        assert_eq!(content.description(500), "C:\\report.pdf");
    }

    #[test]
    fn file_lists_travel_as_windows_has_them() {
        let files = strings(&["C:\\Users\\alex\\report.pdf", "/Users/alex/Grüße ✓ 😀.txt"]);
        let hdrop = to_hdrop(&files);
        // DROPFILES: pFiles = 20, pt = (0, 0), fNC = 0, fWide = 1.
        assert_eq!(&hdrop[..20], &[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(&hdrop[20..26], &[b'C', 0, b':', 0, b'\\', 0]);
        let units: usize = files.iter().map(|f| f.encode_utf16().count() + 1).sum::<usize>() + 1;
        assert_eq!(hdrop.len(), 20 + units * 2, "as CreateCF_HDROPBuffer sizes it");
        assert_eq!(&hdrop[hdrop.len() - 4..], &[0, 0, 0, 0]);
        assert_eq!(from_hdrop(&hdrop), Some(files.clone()));
        // Windows rounds the size of clipboard data up: what comes after the list is not read.
        let mut rounded = hdrop.clone();
        rounded.extend_from_slice(&[0xab; 13]);
        assert_eq!(from_hdrop(&rounded), Some(files.clone()));
        // A NUL in a path would end it: it is left out.
        assert_eq!(from_hdrop(&to_hdrop(&strings(&["/tmp/a\0b"]))), Some(strings(&["/tmp/ab"])));
        // The list may start further on, and be in the ANSI code page.
        let mut ansi = vec![24, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9, 9, 9, 9];
        ansi.extend_from_slice(b"C:\\caf\xe9.txt\0D:\\b\0\0");
        assert_eq!(from_hdrop(&ansi), Some(strings(&["C:\\café.txt", "D:\\b"])));
    }

    #[test]
    fn what_is_no_file_list_is_refused_without_panicking() {
        let good = to_hdrop(&strings(&["C:\\a.txt", "C:\\b.txt"]));
        // Cut anywhere before its end, it is no list.
        for len in 0..good.len() {
            assert_eq!(from_hdrop(&good[..len]), None, "{len} bytes");
        }
        assert_eq!(from_hdrop(&to_hdrop(&[])), None, "a list without files");
        // A list that starts outside the data, or inside its own header.
        for start in [0u32, 1, 19, good.len() as u32 + 1, u32::MAX] {
            let mut moved = good.clone();
            moved[..4].copy_from_slice(&start.to_le_bytes());
            assert_eq!(from_hdrop(&moved), None, "a list at {start}");
        }
        // As many paths as fit, of one letter each: refused at the limit, not collected.
        let many = to_hdrop(&vec!["a".to_string(); MAX_FILES + 1]);
        assert_eq!(from_hdrop(&many), None);
        assert_eq!(from_hdrop(&to_hdrop(&vec!["a".to_string(); MAX_FILES])).unwrap().len(), MAX_FILES);
        assert_eq!(from_hdrop(&vec![b'a'; MAX_HDROP_BYTES + 1]), None);
        // Noise of every length.
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        for len in 0..600usize {
            let noise: Vec<u8> = (0..len)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state as u8
                })
                .collect();
            let _ = from_hdrop(&noise);
            let mut headed = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, (len % 2) as u8, 0, 0, 0];
            headed.extend_from_slice(&noise);
            let _ = from_hdrop(&headed);
        }
    }

    #[test]
    fn dittos_own_note_is_read_from_its_database() {
        // As `CServer::AddRemoteCF_HDROPFormat` fills a `CDittoCF_HDROP`.
        let mut marker = [0u8; 44];
        marker[..12].copy_from_slice(b"192.168.1.23");
        marker[25..34].copy_from_slice(b"OFFICE-PC");
        marker[42..44].copy_from_slice(&23444u16.to_le_bytes());
        let got = from_ditto_marker(&marker, strings(&["C:\\a.txt"])).unwrap();
        assert_eq!(got, RemoteFiles { friend: String::new(), ..remote(&["C:\\a.txt"]) });
        // Rounded up by Windows.
        assert_eq!(from_ditto_marker(&[&marker[..], &[0; 4]].concat(), strings(&["C:\\a.txt"])), Some(got));
        assert_eq!(from_ditto_marker(&marker[..43], strings(&["C:\\a.txt"])), None);
        assert_eq!(from_ditto_marker(&marker, Vec::new()), None);
        marker[..12].copy_from_slice(b"not-an-addr\0");
        assert_eq!(from_ditto_marker(&marker, strings(&["C:\\a.txt"])), None);
        assert_eq!(from_ditto_marker(&[0xff; 44], strings(&["C:\\a.txt"])), None);
    }

    #[test]
    fn files_are_described_as_ditto_describes_them() {
        assert_eq!(ditto_description(&strings(&["C:\\Users\\alex\\report.pdf"])), "Copied File - report.pdf - C:\\Users\\alex\\report.pdf\n");
        assert_eq!(
            ditto_description(&strings(&["/home/alex/a.txt", "/home/alex/b c.txt"])),
            "Copied Files - a.txt - /home/alex/a.txt\nb c.txt - /home/alex/b c.txt\n"
        );
        // No more than five are named.
        let many: Vec<String> = (0..9).map(|n| format!("/tmp/{n}")).collect();
        assert_eq!(ditto_description(&many).lines().count(), 5);
        assert!(ditto_description(&many).ends_with("4 - /tmp/4\n"));
        for text in [ditto_description(&many), ditto_description(&strings(&["a"]))] {
            assert!(is_ditto_description(&text), "{text}");
        }
        assert!(!is_ditto_description("Holiday pictures") && !is_ditto_description("copied file - a") && !is_ditto_description(""));
        // The name at the end of a path.
        for (path, name) in [("C:\\a\\b.txt", "b.txt"), ("/a/b.txt", "b.txt"), ("C:/a/b.txt", "b.txt"), ("/a/back\\slash.txt", "back\\slash.txt"), ("/a/dir/", "dir"), ("C:\\dir\\", "dir"), ("name", "name"), ("/", ""), ("", "")] {
            assert_eq!(last_part(path), name, "{path:?}");
        }
    }
}
