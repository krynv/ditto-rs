//! The folder for the files fetched from other computers (Ditto: `PATH_REMOTE_FILES`, the
//! "ReceivedFiles" folder).
//!
//! Every fetch gets a new folder of its own inside it, with a name made here. A file's name is
//! the only thing the other computer has a say in, and only after [`clean_name`]; a file is
//! always a new one, so nothing is overwritten and nothing is written through a link.
//!
//! Ditto deletes received files when it exits, and while it runs those that have not been used
//! for an hour (`DeleteDittoTempFiles`); here they are kept as long ([`sweep`]). (Ditto puts the
//! files of a computer in one folder named after its address, where a file replaces an earlier
//! one of the same name, and its clean-up does not look inside these folders.)

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::remote::{is_invisible, last_part};

/// The name of the folder, inside the app's data folder.
pub const FOLDER: &str = "ReceivedFiles";
/// Received files that are older than this are deleted, unless they were the last to be fetched.
pub const KEEP_FOR: Duration = Duration::from_secs(3600);

/// The longest name a received file gets, in bytes of UTF-8 (every system takes 255 units of one
/// kind or another). Room is left for a number, and on Windows for the path around it.
pub const MAX_NAME_BYTES: usize = 150;
/// The longest extension that is kept when a name has to be cut.
const MAX_EXTENSION_BYTES: usize = 20;

// ---- names --------------------------------------------------------------------------------------

/// The name a file from another computer gets here: the last part of its path, without anything
/// that could mean something else than a name on this or another system.
///
/// Gone are separators, drive letters, "." and "..", control characters, the characters Windows
/// forbids, characters that turn the direction of the text ("gpj.exe" read backwards), dots and
/// spaces at the end (Windows drops them) and the names of Windows devices. What is too long is
/// cut before its extension. There is always a name left.
pub fn clean_name(path: &str) -> String {
    let name = last_part(path);
    // A name after a drive letter without a separator ("C:report.pdf").
    let name = match name.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() && !path.starts_with('/') => &name[2..],
        _ => name,
    };
    let replaced: String = name.chars().filter(|&c| !is_invisible(c)).map(|c| if is_forbidden(c) { '_' } else { c }).collect();
    let name = replaced.trim().trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let mut name = shorten(name, MAX_NAME_BYTES);
    if name.is_empty() {
        name = "file".into();
    }
    if is_device(&name) {
        name.insert(0, '_');
    }
    name
}

/// What Windows does not allow in a name (Ditto: `InvalidChars_Windows`), and control characters.
fn is_forbidden(c: char) -> bool {
    c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{fffe}' | '\u{ffff}')
}

/// Whether Windows takes the name for a device, whatever its extension ("aux.txt").
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$") {
        return true;
    }
    let mut number = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).unwrap_or_default().chars();
    matches!((number.next(), number.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
}

/// A name and its extension, the dot with it. A name that starts with its only dot has none.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= MAX_EXTENSION_BYTES => name.split_at(dot),
        _ => (name, ""),
    }
}

fn cut(text: &str, max: usize) -> &str {
    let mut len = text.len().min(max);
    while !text.is_char_boundary(len) {
        len -= 1;
    }
    &text[..len]
}

/// At most `max` bytes of a name, with its extension.
fn shorten(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_string();
    }
    let (stem, extension) = split_extension(name);
    let stem = cut(stem, max - extension.len()).trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    format!("{stem}{extension}").trim_end_matches(|c: char| c == '.' || c.is_whitespace()).to_string()
}

/// The name for the `number`-th file that is called `name`: "report.pdf", "report (2).pdf".
pub fn numbered(name: &str, number: usize) -> String {
    if number <= 1 {
        return name.to_string();
    }
    let (stem, extension) = split_extension(name);
    format!("{stem} ({number}){extension}")
}

/// The names of the files of one clip: [`clean_name`], and none of them twice. Upper and lower
/// case count as the same, as they do on Windows and macOS.
pub fn names(files: &[String]) -> Vec<String> {
    let mut taken = std::collections::HashSet::new();
    let mut next = std::collections::HashMap::new();
    files
        .iter()
        .map(|file| {
            let name = clean_name(file);
            let number = next.entry(name.to_lowercase()).or_insert(1);
            loop {
                let candidate = numbered(&name, *number);
                *number += 1;
                if taken.insert(candidate.to_lowercase()) {
                    return candidate;
                }
            }
        })
        .collect()
}

// ---- folders --------------------------------------------------------------------------------------

/// A new folder for the files of one fetch. Unless it is kept ([`Folder::keep`]) it goes when
/// this is dropped, with whatever is in it.
#[derive(Debug)]
pub struct Folder {
    path: PathBuf,
    files: Vec<PathBuf>,
    kept: bool,
}

fn not_a_folder(path: &Path) -> io::Error {
    io::Error::other(format!("{} is not a folder", path.display()))
}

/// Create a folder that only this user can look into.
fn create_private(path: &Path) -> io::Result<()> {
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    builder.create(path)
}

/// Whether there is a real folder here: not a link to one, and nothing else.
fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// Make sure that the folder for received files is there and is a folder.
fn prepare(root: &Path) -> io::Result<()> {
    match create_private(root) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    if !is_real_folder(root) {
        return Err(not_a_folder(root));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// The name of a fetch's folder: when it was made, and a random number.
fn folder_name() -> io::Result<String> {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_secs()).unwrap_or(0);
    Ok(format!("{now:012}-{:016x}", u64::from_le_bytes(random)))
}

/// Whether a name is one that [`folder_name`] makes. Nothing else is ever deleted.
fn is_folder_name(name: &str) -> bool {
    name.len() == 29 && name.bytes().enumerate().all(|(at, c)| match at {
        0..=11 => c.is_ascii_digit(),
        12 => c == b'-',
        _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
    })
}

impl Folder {
    /// Make a new folder inside `root`, the folder for received files (which is made if it is
    /// not there). The folder around `root` has to exist.
    pub fn create(root: &Path) -> io::Result<Folder> {
        prepare(root)?;
        let path = root.join(folder_name()?);
        // Fails if there is anything of that name.
        create_private(&path)?;
        Ok(Folder { path, files: Vec::new(), kept: false })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Create a new, empty file. `name` is cleaned again, and numbered if it is taken.
    pub fn create_file(&mut self, name: &str) -> io::Result<File> {
        let name = clean_name(name);
        for number in 1..=10_000 {
            let path = self.path.join(numbered(&name, number));
            // `create_new`: never an existing file, and never through a link.
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) if file.metadata()?.is_file() => {
                    self.files.push(path);
                    return Ok(file);
                }
                Ok(_) => return Err(io::Error::other(format!("{} is not a file", path.display()))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// The files that were created, in order.
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    /// Keep the folder and its files.
    pub fn keep(mut self) -> (PathBuf, Vec<PathBuf>) {
        self.kept = true;
        (std::mem::take(&mut self.path), std::mem::take(&mut self.files))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Removes a link rather than what it points to, like everything in std that deletes.
        if !self.kept {
            if let Err(e) = fs::remove_dir_all(&self.path) {
                log::warn!("could not remove {}: {e}", self.path.display());
            }
        }
    }
}

/// Delete the folders of earlier fetches: those last written more than `older_than` ago, or all
/// of them, except the ones to `keep`. Only folders that were made by [`Folder::create`] are
/// touched, and a link is never followed. Returns how many are gone.
pub fn sweep(root: &Path, older_than: Option<Duration>, keep: &[PathBuf]) -> usize {
    if !is_real_folder(root) {
        return 0;
    }
    let Ok(entries) = fs::read_dir(root) else { return 0 };
    let now = SystemTime::now();
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_name().to_str().is_some_and(is_folder_name) || keep.contains(&path) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if !meta.is_dir() {
            continue;
        }
        let old_enough = match older_than {
            None => true,
            // A folder from the future (the clock was set back) is kept until the next start.
            Some(age) => meta.modified().ok().and_then(|written| now.duration_since(written).ok()).is_some_and(|since| since > age),
        };
        if old_enough && fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_name_is_only_the_end_of_a_path() {
        for (path, name) in [
            ("C:\\Users\\alex\\report.pdf", "report.pdf"),
            ("C:/Users/alex/report.pdf", "report.pdf"),
            ("\\\\server\\share\\report.pdf", "report.pdf"),
            ("\\\\?\\C:\\deep\\report.pdf", "report.pdf"),
            ("/Users/alex/report.pdf", "report.pdf"),
            ("/Users/alex/Grüße ✓ 😀.txt", "Grüße ✓ 😀.txt"),
            ("report.pdf", "report.pdf"),
            ("C:report.pdf", "report.pdf"),
            ("..\\..\\report.pdf", "report.pdf"),
            ("../../report.pdf", "report.pdf"),
            ("/etc/../../report.pdf", "report.pdf"),
            // On a Mac or under Linux these are names, not paths.
            ("/Users/alex/back\\slash.txt", "back_slash.txt"),
            ("/Users/alex/..\\..\\evil.txt", ".._.._evil.txt"),
            ("/Users/alex/a:b.txt", "a_b.txt"),
            ("/Users/alex/c:\\evil.txt", "c__evil.txt"),
            // A stream of another file.
            ("C:\\a\\report.pdf:hidden.exe", "report.pdf_hidden.exe"),
            ("C:\\a\\report.pdf::$DATA", "report.pdf__$DATA"),
        ] {
            assert_eq!(clean_name(path), name, "{path:?}");
        }
    }

    #[test]
    fn whatever_is_asked_for_there_is_a_harmless_name() {
        for (path, name) in [
            ("", "file"),
            (".", "file"),
            ("..", "file"),
            ("...", "file"),
            ("/", "file"),
            ("\\", "file"),
            ("C:", "file"),
            ("C:\\", "file"),
            ("/tmp/..", "file"),
            ("C:\\dir\\..", "file"),
            (" . . ", "file"),
            ("/tmp/\u{0}", "_"),
            ("/tmp/a\0b", "a_b"),
            ("/tmp/a\nb\r\t.txt", "a_b__.txt"),
            ("/tmp/<a>\"b\"|c?*.txt", "_a__b__c__.txt"),
            ("/tmp/\u{1b}[31mred", "_[31mred"),
            ("/tmp/\u{7f}\u{9b}x", "__x"),
            // Dots and spaces at the ends, which Windows drops (so "a.txt." would be "a.txt").
            ("/tmp/a.txt.", "a.txt"),
            ("/tmp/a.txt . . ", "a.txt"),
            ("/tmp/  a.txt", "a.txt"),
            ("/tmp/a\u{a0}", "a"),
            // Text that runs the other way, to make a program look like a picture.
            ("/tmp/picture\u{202e}gpj.exe", "picturegpj.exe"),
            ("/tmp/\u{2066}a\u{2069}\u{200f}.txt", "a.txt"),
            ("/tmp/a\u{200b}\u{feff}b", "ab"),
            ("/tmp/line\u{2028}break", "linebreak"),
            // Joiners belong to the writing.
            ("/tmp/👩\u{200d}🔬.txt", "👩\u{200d}🔬.txt"),
            // Names that start with a dot are names.
            ("/home/alex/.bashrc", ".bashrc"),
            ("/home/alex/..config", "..config"),
            ("/home/alex/-rf", "-rf"),
        ] {
            assert_eq!(clean_name(path), name, "{path:?}");
        }
    }

    #[test]
    fn the_names_of_windows_devices_are_changed() {
        for name in ["CON", "con", "Con.txt", "PRN", "AUX.tar.gz", "nul", "NUL .txt", "CONIN$", "conout$.x", "CLOCK$", "COM0", "com1.log", "COM9", "LPT1", "lpt5.txt", "COM¹", "lpt².x", "COM³.txt", "nul.", "aux  "] {
            let cleaned = clean_name(&format!("/tmp/{name}"));
            assert!(cleaned.starts_with('_') && !is_device(&cleaned), "{name} became {cleaned}");
        }
        for name in ["console.txt", "com.txt", "COM10.txt", "lpt.txt", "nullable", "auxiliary.txt", "COMA", "my con.txt", "COM¹1"] {
            assert_eq!(clean_name(&format!("C:\\{name}")), name);
        }
    }

    #[test]
    fn a_long_name_is_cut_before_its_extension() {
        let long = clean_name(&format!("/tmp/{}.pdf", "x".repeat(5000)));
        assert_eq!(long, format!("{}.pdf", "x".repeat(146)));
        assert_eq!(long.len(), MAX_NAME_BYTES);
        // Letters of more than one byte are not cut in two.
        let wide = clean_name(&format!("/tmp/{}.txt", "ü".repeat(500)));
        assert!(wide.len() <= MAX_NAME_BYTES && wide.ends_with("ü.txt"), "{wide}");
        let wide = clean_name(&"😀".repeat(300));
        assert!(wide.len() <= MAX_NAME_BYTES && wide.chars().all(|c| c == '😀'));
        // What looks like an extension and is none.
        let odd = clean_name(&format!("a.{}", "b".repeat(5000)));
        assert!(odd.len() <= MAX_NAME_BYTES && odd.starts_with("a.bbb"));
        // Nothing is left to end in a dot or a space.
        let spaced = clean_name(&format!("{}{}end.txt", "a".repeat(140), " ".repeat(40)));
        assert_eq!(spaced, format!("{}.txt", "a".repeat(140)));
        let dots = clean_name(&format!("{}{}", "a".repeat(140), ".".repeat(40)));
        assert_eq!(dots, "a".repeat(140));
        assert_eq!(clean_name(&format!("{}.txt", "ab".repeat(73))).len(), 150);
    }

    #[test]
    fn no_name_survives_that_could_leave_the_folder() {
        // Everything that can be put together from the pieces of paths.
        let pieces = ["..", ".", "/", "\\", ":", "C:", "con", "nul", "a", " ", "\0", "~", "\u{202e}", "%2e%2e%2f", "\u{2215}", "\u{ff0f}", "é"];
        let mut paths = vec![String::new()];
        for _ in 0..3 {
            paths = paths.iter().flat_map(|path| pieces.iter().map(move |piece| format!("{path}{piece}"))).collect();
        }
        let root = Path::new("folder");
        for path in &paths {
            let name = clean_name(path);
            assert!(!name.is_empty() && name.len() <= MAX_NAME_BYTES + 1, "{path:?} became {name:?}");
            assert!(!name.contains(['/', '\\', ':', '\0']) && name != "." && name != "..", "{path:?} became {name:?}");
            assert_eq!(root.join(&name).parent(), Some(root), "{path:?} became {name:?}");
            assert_eq!(Path::new(&name).components().count(), 1, "{path:?} became {name:?}");
            assert_eq!(clean_name(&name), name, "a clean name stays as it is ({path:?})");
        }
    }

    #[test]
    fn the_files_of_a_clip_all_have_names_of_their_own() {
        let list = |files: &[&str]| names(&files.iter().map(|f| f.to_string()).collect::<Vec<_>>());
        assert_eq!(list(&["/a/x.txt", "/b/x.txt", "/c/X.TXT", "/d/y"]), vec!["x.txt", "x (2).txt", "X (3).TXT", "y"]);
        assert_eq!(list(&["/a/x (2).txt", "/a/x.txt", "/b/x.txt"]), vec!["x (2).txt", "x.txt", "x (3).txt"]);
        assert_eq!(list(&["/a/.env", "/b/.env"]), vec![".env", ".env (2)"]);
        assert_eq!(list(&["", "", ""]), vec!["file", "file (2)", "file (3)"]);
        assert_eq!(list(&["/a/README", "/b/readme"]), vec!["README", "readme (2)"]);
        assert!(list(&[]).is_empty());
        // Many of the same name are numbered without starting over each time.
        let many = names(&vec!["/a/x.txt".to_string(); 1000]);
        assert_eq!(many[999], "x (1000).txt");
    }

    fn root() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(FOLDER);
        (dir, root)
    }

    #[test]
    fn every_fetch_has_a_folder_of_its_own() {
        let (_dir, root) = root();
        let mut first = Folder::create(&root).unwrap();
        let second = Folder::create(&root).unwrap();
        assert_ne!(first.path(), second.path());
        for folder in [&first, &second] {
            assert_eq!(folder.path().parent(), Some(root.as_path()));
            assert!(is_folder_name(folder.path().file_name().unwrap().to_str().unwrap()), "{:?}", folder.path());
        }
        first.create_file("a.txt").unwrap().write_all(b"one").unwrap();
        // The same name again, in any case, is another file.
        first.create_file("a.txt").unwrap().write_all(b"two").unwrap();
        first.create_file("C:\\elsewhere\\a.txt").unwrap().write_all(b"three").unwrap();
        let names: Vec<&str> = first.files().iter().map(|f| f.file_name().unwrap().to_str().unwrap()).collect();
        assert_eq!(names, vec!["a.txt", "a (2).txt", "a (3).txt"]);
        assert_eq!(fs::read(&first.files()[0]).unwrap(), b"one");
        assert!(first.files().iter().all(|file| file.parent() == Some(first.path())));

        // Dropped, a folder goes with its files; kept, it stays.
        let gone = second.path().to_path_buf();
        drop(second);
        assert!(!gone.exists());
        let (path, files) = first.keep();
        assert_eq!(files.len(), 3);
        assert!(path.is_dir() && files.iter().all(|file| file.is_file()));
    }

    #[test]
    fn a_file_never_lands_outside_its_folder() {
        let (dir, root) = root();
        let mut folder = Folder::create(&root).unwrap();
        let outside = dir.path().join("outside.txt");
        for name in ["../outside.txt", "..\\..\\outside.txt", "/outside.txt", outside.to_str().unwrap(), "sub/dir/outside.txt", "..", ".", ""] {
            drop(folder.create_file(name).unwrap());
        }
        assert!(!outside.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "nothing but the folder for received files");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 8);
        assert!(folder.files().iter().all(|file| file.parent() == Some(folder.path())));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (dir, root) = root();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("precious.txt"), b"precious").unwrap();

        // The folder for received files is a link to somewhere else: nothing is put there.
        symlink(&elsewhere, &root).unwrap();
        assert!(Folder::create(&root).is_err());
        assert_eq!(sweep(&root, None, &[]), 0);
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);
        fs::remove_file(&root).unwrap();
        // Or a file.
        fs::write(&root, b"").unwrap();
        assert!(Folder::create(&root).is_err());
        fs::remove_file(&root).unwrap();

        let mut folder = Folder::create(&root).unwrap();
        assert_eq!(fs::symlink_metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::symlink_metadata(folder.path()).unwrap().permissions().mode() & 0o777, 0o700);
        // A link in the fetch's own folder, to a file and to nothing yet: the file that arrives
        // is another one.
        symlink(elsewhere.join("precious.txt"), folder.path().join("a.txt")).unwrap();
        symlink(elsewhere.join("not-there.txt"), folder.path().join("b.txt")).unwrap();
        folder.create_file("a.txt").unwrap().write_all(b"overwritten?").unwrap();
        folder.create_file("b.txt").unwrap().write_all(b"created?").unwrap();
        assert_eq!(fs::read(elsewhere.join("precious.txt")).unwrap(), b"precious");
        assert!(!elsewhere.join("not-there.txt").exists());
        assert!(folder.files()[0].ends_with("a (2).txt") && folder.files()[1].ends_with("b (2).txt"));

        // A link that looks like the folder of a fetch is left alone, and so is what it points
        // to; links inside a folder go, their targets stay.
        let link = root.join(folder_name().unwrap());
        symlink(&elsewhere, &link).unwrap();
        symlink(&elsewhere, folder.path().join("dir")).unwrap();
        let path = folder.keep().0;
        assert_eq!(sweep(&root, None, &[]), 1);
        assert!(!path.exists() && link.exists());
        assert_eq!(fs::read(elsewhere.join("precious.txt")).unwrap(), b"precious");

        // Dropping a folder that was swapped for a link does not empty what it points to.
        let folder = Folder::create(&root).unwrap();
        fs::remove_dir(folder.path()).unwrap();
        symlink(&elsewhere, folder.path()).unwrap();
        drop(folder);
        assert_eq!(fs::read(elsewhere.join("precious.txt")).unwrap(), b"precious");

        // A folder that others could look into is closed to them.
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        drop(Folder::create(&root).unwrap());
        assert_eq!(fs::symlink_metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn old_folders_are_removed_and_nothing_else() {
        let (_dir, root) = root();
        assert_eq!(sweep(&root, None, &[]), 0, "there is no folder yet");
        let keep = |name: &str| {
            let mut folder = Folder::create(&root).unwrap();
            folder.create_file(name).unwrap();
            folder.keep().0
        };
        let (old, last) = (keep("old.txt"), keep("last.txt"));
        // Things the user put there.
        fs::write(root.join("notes.txt"), b"mine").unwrap();
        fs::create_dir(root.join("my folder")).unwrap();
        fs::write(root.join("000000000001-0123456789abcdef"), b"a file with the name of a folder").unwrap();

        assert_eq!(sweep(&root, Some(Duration::from_secs(3600)), &[]), 0, "both are new");
        assert_eq!(sweep(&root, Some(Duration::ZERO), std::slice::from_ref(&last)), 1);
        assert!(!old.exists() && last.exists());
        assert_eq!(sweep(&root, None, &[]), 1);
        assert!(!last.exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 3, "what was not made here is left alone");
    }

    #[test]
    fn folders_are_told_by_their_names() {
        assert!(is_folder_name(&folder_name().unwrap()));
        assert!(is_folder_name("001764541234-0123456789abcdef"));
        for name in ["", "001764541234-0123456789abcde", "001764541234-0123456789abcdef0", "00176454123x-0123456789abcdef", "001764541234_0123456789abcdef", "001764541234-0123456789ABCDEF", "001764541234-0123456789abcdeg", "..", "my folder", "ééééééééééééééé"] {
            assert!(!is_folder_name(name), "{name}");
        }
    }
}
