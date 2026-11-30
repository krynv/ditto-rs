//! Clip compare with an external diff program (Ditto: `CClipCompare`, behind the "Compare" menu).
//!
//! Ditto compares two clips by saving the text of each to a file and starting a diff program
//! with the two files: the one named in its options, or the first of a list of well-known
//! Windows programs that it finds installed, or else the WinMerge download page. Ditto-RS
//! compares in its own window by default ([`crate::diff`]), which needs nothing installed on
//! any system. A diff program named in the options ([`CompareSettings::diff_app`]) is used
//! instead, the way Ditto uses it; that is what this module does:
//!
//! * the text that is compared ([`text_of`]: Ditto compares text formats only),
//! * the two files ([`write_file`]: `ditto_compare_<clip id>.txt`, UTF-8 or UTF-16) and their
//!   removal ([`remove_files`]),
//! * the program and its arguments ([`DiffCommand`]): the two paths, after `--diff` for
//!   Visual Studio Code and `/S=C` for Total Commander as in `CClipCompare::GetComparePath`.
//!
//! The program is started directly with the two paths as separate arguments. No shell is
//! involved, and the text of a clip only ever goes into a file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::i18n::{Message, mark};
use crate::model::ClipContent;
use crate::{Error, Result};

/// How two clips are compared: the `compare` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompareSettings {
    /// "Diff application path" (Ditto `DiffApp`, empty by default): the program that is given
    /// the two clips as files. Empty: compare in Ditto-RS's own window. (Ditto, having no
    /// window of its own, then looks for a diff program in the usual Windows folders.)
    pub diff_app: String,
    /// "Diff save compare files as utf8" (Ditto `PreferUtf8ForCompare` = TRUE). Off: the files
    /// are UTF-16 with a byte order mark, which some Windows programs read more reliably.
    pub save_as_utf8: bool,
}

impl Default for CompareSettings {
    fn default() -> Self {
        Self { diff_app: String::new(), save_as_utf8: true }
    }
}

impl CompareSettings {
    /// Tidy the path: no spaces around it, and no quotes (a path copied on Windows with
    /// "Copy as path" comes with them).
    pub fn normalize(&mut self) {
        let path = self.diff_app.trim();
        let path = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(path).trim();
        if path != self.diff_app {
            self.diff_app = path.to_string();
        }
    }

    /// Whether clips are compared in Ditto-RS's own window.
    pub fn built_in(&self) -> bool {
        self.diff_app.trim().is_empty()
    }
}

/// The text of a clip that can be compared. Like Ditto, which compares `CF_UNICODETEXT` and
/// `CF_TEXT` only: not the text that could be made of HTML, RTF, a list of files or a picture.
pub fn text_of(content: &ClipContent) -> Option<&str> {
    content.text().filter(|text| !text.is_empty())
}

// ---- the files ------------------------------------------------------------------------------

/// The folder the files are written to, inside the app's data folder (Ditto: `ClipCompare`
/// under the temporary folder, or beside the program when portable).
pub const FOLDER: &str = "ClipCompare";

/// Files of earlier comparisons are removed once they are this old (Ditto: an hour, too).
pub const KEEP_FILES_FOR: Duration = Duration::from_secs(3600);

/// Ditto: `ditto_compare_<clip id>.txt`.
pub fn file_name(id: i64) -> String {
    format!("ditto_compare_{id}.txt")
}

fn is_compare_file(name: &str) -> bool {
    let id = name.strip_prefix("ditto_compare_").and_then(|rest| rest.strip_suffix(".txt")).unwrap_or("");
    let digits = id.strip_prefix('-').unwrap_or(id);
    !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())
}

/// The bytes of a compare file (Ditto `CClip::WriteTextToFile`): the text as UTF-8 with no
/// byte order mark, or as little-endian UTF-16 after one (FF FE).
pub fn encode(text: &str, utf8: bool) -> Vec<u8> {
    if utf8 {
        return text.as_bytes().to_vec();
    }
    let mut out = Vec::with_capacity(2 + text.len() * 2);
    out.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// Save the text of clip `id` in `dir` for the diff program. A file left there for the same
/// clip is replaced, as in Ditto.
pub fn write_file(dir: &Path, id: i64, text: &str, utf8: bool) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(file_name(id));
    std::fs::write(&path, encode(text, utf8))?;
    Ok(path)
}

/// Remove the compare files in `dir` that were last written more than `older_than` ago, or all
/// of them (Ditto `DeleteDittoTempFiles`). Only files named like a compare file are touched,
/// and nothing is followed out of the folder. Returns how many were removed.
pub fn remove_files(dir: &Path, older_than: Option<Duration>) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let now = SystemTime::now();
    let mut removed = 0;
    for entry in entries.flatten() {
        if !entry.file_name().to_str().is_some_and(is_compare_file) {
            continue;
        }
        // The file itself, not what a link of that name points to.
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
        if !meta.is_file() {
            continue;
        }
        let old_enough = match older_than {
            None => true,
            // A file from the future (the clock was set back) is kept.
            Some(age) => meta.modified().ok().and_then(|written| now.duration_since(written).ok()).is_some_and(|since| since > age),
        };
        if old_enough && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

// ---- the program ----------------------------------------------------------------------------

/// What is started to compare two files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffCommand {
    pub program: OsString,
    pub args: Vec<OsString>,
}

/// The name a program goes by: the last part of its path in lower case, without `.exe` and
/// the like.
fn program_name(program: &str) -> String {
    let name = program.trim_end_matches(['/', '\\']);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
    for extension in [".exe", ".cmd", ".bat", ".app"] {
        if let Some(stem) = name.strip_suffix(extension) {
            return stem.to_string();
        }
    }
    name
}

/// The parameter some programs need in front of the two files (Ditto
/// `CClipCompare::GetComparePath`): `/S=C` for Total Commander, `--diff` for Visual Studio
/// Code. Ditto looks for `totalcmd.exe`, `totalcmd64.exe` and `code.exe` in the path; here the
/// program's own name decides, with the names Visual Studio Code has on macOS and Linux.
pub fn extra_parameter(program: &str) -> Option<&'static str> {
    match program_name(program).as_str() {
        "totalcmd" | "totalcmd64" => Some("/S=C"),
        "code" | "code-insiders" | "code - insiders" | "code-oss" | "codium" | "vscodium" | "visual studio code" | "visual studio code - insiders" => Some("--diff"),
        _ => None,
    }
}

impl DiffCommand {
    /// The command that compares `left` with `right` in `program` on this system.
    pub fn new(program: &str, left: &Path, right: &Path) -> Self {
        let mac_app = cfg!(target_os = "macos") && program.trim_end_matches('/').to_lowercase().ends_with(".app") && Path::new(program).is_dir();
        Self::build(program, left, right, mac_app)
    }

    /// `mac_app`: `program` is a macOS application (a `.app` folder), which cannot be run as it
    /// is. It is started through the system's `open`, which hands the arguments on to it.
    fn build(program: &str, left: &Path, right: &Path, mac_app: bool) -> Self {
        let mut args: Vec<OsString> = Vec::new();
        if mac_app {
            args.extend(["-n", "-a", program, "--args"].map(OsString::from));
        }
        args.extend(extra_parameter(program).map(OsString::from));
        args.push(left.into());
        args.push(right.into());
        Self { program: if mac_app { "/usr/bin/open".into() } else { program.into() }, args }
    }

    /// Start the program. It gets the two paths as they are, each as one argument, with no
    /// shell in between. The program is not waited for.
    pub fn spawn(&self) -> std::io::Result<Child> {
        Command::new(&self.program).args(&self.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
    }
}

/// A comparison handed to the diff program.
#[derive(Debug)]
pub struct Started {
    /// The running program. Wait for it at some point, so that it does not linger as a
    /// defunct process once it has ended.
    pub child: Child,
    pub command: DiffCommand,
    pub left: PathBuf,
    pub right: PathBuf,
}

/// Ditto `CClipCompare::Compare`: save the texts of the two clips (id, text) in `dir` and
/// start the diff program of `settings` with the two files. Files of earlier comparisons
/// older than [`KEEP_FILES_FOR`] are removed first.
pub fn start(settings: &CompareSettings, dir: &Path, left: (i64, &str), right: (i64, &str)) -> Result<Started> {
    let program = settings.diff_app.trim();
    if program.is_empty() {
        return Err(Error::Invalid(mark("no diff application is set").into()));
    }
    remove_files(dir, Some(KEEP_FILES_FOR));
    let save = |(id, text): (i64, &str)| {
        write_file(dir, id, text, settings.save_as_utf8).map_err(|e| Error::Message(Message::new(mark("Could not save the clip for the diff application in {folder}: {error}")).with("folder", dir.display()).with("error", e)))
    };
    let (left, right) = (save(left)?, save(right)?);
    let command = DiffCommand::new(program, &left, &right);
    let child = command.spawn().map_err(|e| Error::Message(Message::new(mark("Could not start the diff application {program}: {error}")).with("program", program).with("error", e)))?;
    Ok(Started { child, command, left, right })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats;

    #[test]
    fn the_built_in_window_is_the_default() {
        let s = CompareSettings::default();
        assert!(s.built_in());
        assert!(s.save_as_utf8, "Ditto: PreferUtf8ForCompare is TRUE");
        assert_eq!(s.diff_app, "", "Ditto: DiffApp is empty");
        assert!(!CompareSettings { diff_app: "meld".into(), ..Default::default() }.built_in());
        assert!(CompareSettings { diff_app: "   ".into(), ..Default::default() }.built_in());
    }

    #[test]
    fn the_path_is_tidied() {
        for (given, kept) in [
            ("", ""),
            ("   ", ""),
            ("  /usr/bin/meld \n", "/usr/bin/meld"),
            ("\"C:\\Program Files\\WinMerge\\WinMergeU.exe\"", "C:\\Program Files\\WinMerge\\WinMergeU.exe"),
            (" \" /Applications/Beyond Compare.app \" ", "/Applications/Beyond Compare.app"),
            ("\"", "\""),
            ("\"\"", ""),
            ("\"half quoted", "\"half quoted"),
            ("C:\\Tools\\My \"Diff\".exe", "C:\\Tools\\My \"Diff\".exe"),
        ] {
            let mut s = CompareSettings { diff_app: given.into(), save_as_utf8: false };
            s.normalize();
            assert_eq!(s.diff_app, kept, "{given:?}");
            assert!(!s.save_as_utf8);
        }
    }

    #[test]
    fn settings_files_without_the_options_still_load() {
        assert_eq!(serde_json::from_str::<CompareSettings>("{}").unwrap(), CompareSettings::default());
        let only_path: CompareSettings = serde_json::from_str(r#"{"diff_app": "/usr/bin/meld", "something_new": 1}"#).unwrap();
        assert_eq!(only_path, CompareSettings { diff_app: "/usr/bin/meld".into(), save_as_utf8: true });
        let both = CompareSettings { diff_app: "C:\\x y\\d.exe".into(), save_as_utf8: false };
        assert_eq!(serde_json::from_str::<CompareSettings>(&serde_json::to_string(&both).unwrap()).unwrap(), both);
    }

    #[test]
    fn only_text_is_compared() {
        assert_eq!(text_of(&ClipContent::from_text("hello")), Some("hello"));
        assert_eq!(text_of(&ClipContent::from_text(" ")), Some(" "), "white space is text");
        assert_eq!(text_of(&ClipContent::from_text("")), None);
        assert_eq!(text_of(&ClipContent::from_png(crate::model::tests::tiny_png())), None);
        assert_eq!(text_of(&ClipContent::from_files(&["/tmp/a.txt".into()])), None);
        // Ditto does not make text of HTML or RTF for a comparison.
        let rich = ClipContent::new().with(formats::HTML, b"<b>bold</b>".to_vec()).with(formats::RTF, b"{\\rtf1 bold}".to_vec());
        assert_eq!(text_of(&rich), None);
        assert_eq!(text_of(&rich.with(formats::TEXT, b"bold".to_vec())), Some("bold"));
        // Text that is not valid UTF-8 is no text.
        assert_eq!(text_of(&ClipContent::new().with(formats::TEXT, vec![0xff, 0xfe, 0x00])), None);
    }

    #[test]
    fn files_are_named_after_the_clip() {
        assert_eq!(file_name(42), "ditto_compare_42.txt");
        for (name, ours) in [
            ("ditto_compare_42.txt", true),
            ("ditto_compare_0.txt", true),
            ("ditto_compare_-7.txt", true),
            ("ditto_compare_.txt", false),
            ("ditto_compare_-.txt", false),
            ("ditto_compare_4x.txt", false),
            ("ditto_compare_42.txt.bak", false),
            ("my ditto_compare_42.txt", false),
            ("history.db", false),
            ("", false),
        ] {
            assert_eq!(is_compare_file(name), ours, "{name:?}");
        }
        assert!(is_compare_file(&file_name(i64::MAX)) && is_compare_file(&file_name(i64::MIN)));
    }

    #[test]
    fn files_are_utf_8_or_utf_16_with_a_byte_order_mark() {
        let text = "Tea £3\r\nnaïve 👍";
        assert_eq!(encode(text, true), text.as_bytes(), "UTF-8 as it is, with no byte order mark");
        let wide = encode(text, false);
        assert_eq!(wide[..2], [0xFF, 0xFE]);
        assert_eq!(wide[2..8], [b'T', 0, b'e', 0, b'a', 0]);
        let units: Vec<u16> = wide[2..].chunks(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        assert_eq!(String::from_utf16(&units).unwrap(), text, "the emoji is a surrogate pair, the line break is kept");
        assert_eq!(units.len(), text.chars().count() + 1);
        assert_eq!(encode("", true), b"");
        assert_eq!(encode("", false), [0xFF, 0xFE]);
    }

    #[test]
    fn files_are_written_replaced_and_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("data folder").join(FOLDER);
        assert_eq!(remove_files(&dir, None), 0, "no folder yet");

        let left = write_file(&dir, 7, "left text\n", true).unwrap();
        let right = write_file(&dir, 8, "right", false).unwrap();
        assert_eq!(left, dir.join("ditto_compare_7.txt"));
        assert_eq!(std::fs::read(&left).unwrap(), b"left text\n");
        assert_eq!(std::fs::read(&right).unwrap(), [0xFF, 0xFE, b'r', 0, b'i', 0, b'g', 0, b'h', 0, b't', 0]);
        // The same clip again replaces its file.
        assert_eq!(write_file(&dir, 7, "edited", true).unwrap(), left);
        assert_eq!(std::fs::read(&left).unwrap(), b"edited");

        // Things in the folder that are not compare files are left alone.
        let stranger = dir.join("notes.txt");
        std::fs::write(&stranger, "keep me").unwrap();
        let folder = dir.join("ditto_compare_9.txt");
        std::fs::create_dir(&folder).unwrap();

        // Nothing is old enough yet.
        assert_eq!(remove_files(&dir, Some(KEEP_FILES_FOR)), 0);
        // One file was written two hours ago.
        let two_hours_ago = SystemTime::now() - Duration::from_secs(7200);
        std::fs::File::options().write(true).open(&left).unwrap().set_modified(two_hours_ago).unwrap();
        assert_eq!(remove_files(&dir, Some(KEEP_FILES_FOR)), 1);
        assert!(!left.exists() && right.exists());
        // A file dated in the future is not "old".
        std::fs::File::options().write(true).open(&right).unwrap().set_modified(SystemTime::now() + Duration::from_secs(7200)).unwrap();
        assert_eq!(remove_files(&dir, Some(KEEP_FILES_FOR)), 0);

        assert_eq!(remove_files(&dir, None), 1);
        assert!(!right.exists());
        assert!(stranger.exists() && folder.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_folder_is_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let outside = tmp.path().join("precious.txt");
        std::fs::write(&outside, "do not delete").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("ditto_compare_1.txt")).unwrap();
        assert_eq!(remove_files(&dir, None), 0);
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "do not delete");
    }

    #[test]
    fn known_programs_get_their_parameter() {
        for (program, parameter) in [
            // Ditto's own list.
            ("C:\\Program Files\\totalcmd\\TOTALCMD64.EXE", Some("/S=C")),
            ("c:\\totalcmd\\totalcmd.exe", Some("/S=C")),
            ("C:\\Users\\alex\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe", Some("--diff")),
            ("C:\\Program Files\\Beyond Compare 5\\BCompare.exe", None),
            ("C:\\Program Files (x86)\\WinMerge\\WinMergeU.exe", None),
            ("C:\\Program Files\\Araxis\\Araxis Merge\\compare.exe", None),
            ("C:\\Program Files\\Perforce\\p4merge.exe", None),
            // The same programs elsewhere.
            ("/usr/local/bin/code", Some("--diff")),
            ("code", Some("--diff")),
            ("/usr/bin/codium", Some("--diff")),
            ("C:\\Program Files\\Microsoft VS Code\\bin\\code.cmd", Some("--diff")),
            ("/Applications/Visual Studio Code.app", Some("--diff")),
            ("/Applications/Visual Studio Code.app/", Some("--diff")),
            ("/usr/bin/meld", None),
            ("/usr/bin/opendiff", None),
            // A folder or another program that merely has "code" in its name.
            ("/opt/code/bin/kdiff3", None),
            ("C:\\Tools\\barcode.exe", None),
            ("", None),
        ] {
            assert_eq!(extra_parameter(program), parameter, "{program:?}");
        }
    }

    #[test]
    fn the_program_gets_the_two_files_as_two_arguments() {
        let left = Path::new("/data folder/ClipCompare/ditto_compare_1.txt");
        let right = Path::new("/data folder/ClipCompare/ditto_compare_2.txt");
        let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();

        let plain = DiffCommand::build("/opt/My Tools/diff tool", left, right, false);
        assert_eq!(plain.program, "/opt/My Tools/diff tool");
        assert_eq!(plain.args, args(&["/data folder/ClipCompare/ditto_compare_1.txt", "/data folder/ClipCompare/ditto_compare_2.txt"]));

        let code = DiffCommand::build("/usr/local/bin/code", left, right, false);
        assert_eq!(code.args, args(&["--diff", "/data folder/ClipCompare/ditto_compare_1.txt", "/data folder/ClipCompare/ditto_compare_2.txt"]));
        let commander = DiffCommand::build("c:\\totalcmd\\totalcmd64.exe", left, right, false);
        assert_eq!(commander.args[0], "/S=C");
        assert_eq!(commander.args.len(), 3);

        // Nothing in a path is treated as more than part of that path.
        let odd = Path::new("/tmp/a b/$(reboot); `x` & \"q\" 'r' *.txt");
        let quoted = DiffCommand::build("tool --flag", odd, odd, false);
        assert_eq!(quoted.program, "tool --flag", "the whole setting is the program, as in Ditto");
        assert_eq!(quoted.args, vec![OsString::from(odd), OsString::from(odd)]);

        // A macOS application is started through `open`, which passes the arguments on.
        let app = DiffCommand::build("/Applications/Visual Studio Code.app", left, right, true);
        assert_eq!(app.program, "/usr/bin/open");
        assert_eq!(
            app.args,
            args(&["-n", "-a", "/Applications/Visual Studio Code.app", "--args", "--diff", "/data folder/ClipCompare/ditto_compare_1.txt", "/data folder/ClipCompare/ditto_compare_2.txt"])
        );
        // On this system: a path that is not an application folder is run as it is.
        assert_eq!(DiffCommand::new("/no/such/Thing.app", left, right).program, "/no/such/Thing.app");
        assert_eq!(DiffCommand::new("meld", left, right), DiffCommand::build("meld", left, right, false));
    }

    #[test]
    fn a_program_that_cannot_be_started_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(FOLDER);
        let missing = tmp.path().join("no such program");
        let settings = CompareSettings { diff_app: missing.display().to_string(), ..Default::default() };
        let error = start(&settings, &dir, (1, "one"), (2, "two")).unwrap_err().to_string();
        assert!(error.starts_with(&format!("Could not start the diff application {}: ", missing.display())), "{error}");
        // The files were written before the program was tried, as in Ditto.
        assert_eq!(std::fs::read(dir.join("ditto_compare_1.txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(dir.join("ditto_compare_2.txt")).unwrap(), b"two");

        // Without a program there is nothing to start (the app compares in its window then).
        assert!(start(&CompareSettings::default(), &dir, (1, "one"), (2, "two")).is_err());
        // A folder that cannot be made: said in so many words, no panic.
        let blocked = tmp.path().join("a file");
        std::fs::write(&blocked, "").unwrap();
        let error = start(&settings, &blocked.join(FOLDER), (1, "one"), (2, "two")).unwrap_err().to_string();
        assert!(error.starts_with("Could not save the clip for the diff application in "), "{error}");
        // A program name with a NUL in it cannot be started either.
        let nul = CompareSettings { diff_app: "bad\0name".into(), ..Default::default() };
        assert!(start(&nul, &dir, (1, "one"), (2, "two")).is_err());
    }
}
