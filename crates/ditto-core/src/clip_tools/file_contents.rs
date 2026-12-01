//! Keeping copied files themselves in the history: Ditto's "Import File Contents From CF_HDROP"
//! (`CClip::AddFileDataToData`). A clip of copied files holds their paths only; with the contents
//! imported it can be pasted when the files are gone (`COleClipSource::SaveDittoFileDataToFile`).
//!
//! The contents are one more format of the clip, under Ditto's name for it. It is not one that
//! goes on the clipboard or to another computer (see [`crate::custom_formats`]).
//!
//! In Ditto such a format holds one file and a clip has one such format, so that of several files
//! only the last is kept. Here the format holds all of them ([`encode`]). Where Ditto's own data
//! comes in or goes out, in a file of exported clips say, there is one format for each file, which
//! is what Ditto takes back ([`from_ditto`], [`to_ditto`]).

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::i18n::{Message, mark};
use crate::model::ClipContent;
use crate::net::received::Folder;
use crate::script::md5::Md5;

/// The format (Ditto: `m_DittoFileData`).
pub const FORMAT: &str = "Ditto File Data";
/// What the description of such a clip starts with.
pub const DESCRIPTION: &str = "File Contents - ";
/// The most the files of one clip can hold together. They are in memory as a whole. (Ditto has no
/// limit but that of one file.)
pub const MAX_TOTAL_BYTES: u64 = 512 << 20;
/// The length of an MD5 as it is written (Ditto: `md5StringLength`).
const MD5_LEN: usize = 32;
/// How many bytes more than were stored Windows may hand over.
const ROUNDED_UP: usize = 16;

/// A file that is kept in the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFile {
    /// Where it was.
    pub path: String,
    /// Of its contents, as Ditto writes it.
    pub md5: String,
    pub data: Vec<u8>,
}

fn md5_of(data: &[u8]) -> String {
    let mut md5 = Md5::new();
    md5.update(data);
    md5.hex_upper()
}

impl KeptFile {
    pub fn new(path: &str, data: Vec<u8>) -> KeptFile {
        KeptFile { path: path.to_string(), md5: md5_of(&data), data }
    }

    /// Whether the contents are what they were when they were imported.
    fn is_whole(&self) -> bool {
        md5_of(&self.data).eq_ignore_ascii_case(&self.md5)
    }
}

// ---- how they are kept --------------------------------------------------------------------------

/// The files of a clip as its format holds them: of each the length of its path, the path, the
/// MD5, the length of the contents and the contents.
pub fn encode(files: &[KeptFile]) -> Vec<u8> {
    let mut out = Vec::with_capacity(files.iter().map(|file| 4 + file.path.len() + MD5_LEN + 8 + file.data.len()).sum());
    for file in files {
        out.extend_from_slice(&(file.path.len() as u32).to_le_bytes());
        out.extend_from_slice(file.path.as_bytes());
        out.extend_from_slice(file.md5.as_bytes());
        out.extend_from_slice(&(file.data.len() as u64).to_le_bytes());
        out.extend_from_slice(&file.data);
    }
    out
}

/// The files in a clip's format, as far as they can be read.
pub fn decode(bytes: &[u8]) -> Vec<KeptFile> {
    /// The first `len` bytes of what is left, which they are taken from.
    fn take<'a>(rest: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
        let (taken, after) = rest.split_at_checked(len)?;
        *rest = after;
        Some(taken)
    }
    fn next(rest: &mut &[u8]) -> Option<KeptFile> {
        let path_len = u32::from_le_bytes(take(rest, 4)?.try_into().ok()?);
        let path = String::from_utf8(take(rest, path_len as usize)?.to_vec()).ok()?;
        let md5 = String::from_utf8(take(rest, MD5_LEN)?.to_vec()).ok()?;
        let data_len = u64::from_le_bytes(take(rest, 8)?.try_into().ok()?);
        Some(KeptFile { path, md5, data: take(rest, usize::try_from(data_len).ok()?)?.to_vec() })
    }
    let mut rest = bytes;
    std::iter::from_fn(|| next(&mut rest)).collect()
}

/// One file as Ditto's format holds it: its path, its MD5 and its contents with a NUL between them.
pub fn to_ditto(file: &KeptFile) -> Vec<u8> {
    [file.path.as_bytes(), &[0], file.md5.as_bytes(), &[0], &file.data].concat()
}

/// The file in a format of Ditto's, if there is one.
pub fn from_ditto(bytes: &[u8]) -> Option<KeptFile> {
    let path_len = bytes.iter().position(|&byte| byte == 0).filter(|&len| len > 0)?;
    let rest = &bytes[path_len + 1..];
    let md5 = std::str::from_utf8(rest.get(..MD5_LEN)?).ok().filter(|md5| md5.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
    if rest.get(MD5_LEN) != Some(&0) {
        return None;
    }
    let mut data = rest[MD5_LEN + 1..].to_vec();
    // Windows may round the size of clipboard data up. The MD5 says where it ends.
    let ends_at = |len: usize| md5_of(&data[..len]).eq_ignore_ascii_case(md5);
    if let Some(len) = (data.len().saturating_sub(ROUNDED_UP)..=data.len()).rev().find(|&len| ends_at(len)) {
        data.truncate(len);
    }
    Some(KeptFile { path: String::from_utf8_lossy(&bytes[..path_len]).into_owned(), md5: md5.to_string(), data })
}

impl ClipContent {
    /// The files that are kept in the history with this clip.
    pub fn kept_files(&self) -> Vec<KeptFile> {
        self.get(FORMAT).map(decode).unwrap_or_default()
    }

    /// Keep these files with the clip, after those it has.
    pub fn add_kept_files(&mut self, files: &[KeptFile]) {
        if !files.is_empty() {
            let mut data = self.remove(FORMAT).unwrap_or_default();
            data.extend(encode(files));
            self.set(FORMAT, data);
        }
    }
}

/// Whether a copy is the one a clip was made of. Files that have been imported since do not count:
/// Ditto finds a clip again by the checksum it got when it was copied.
pub fn is_same_copy(mut stored: ClipContent, copy: &ClipContent) -> bool {
    if !copy.has(FORMAT) {
        stored.remove(FORMAT);
    }
    stored == *copy
}

// ---- importing ----------------------------------------------------------------------------------

/// A number of bytes for people.
fn size_text(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.0),
    }
}

fn too_large(path: &str, size: u64, max: u64) -> Message {
    Message::new(mark("File is too large: {file}, Size: {size}, Max Size: {max}")).with("file", path).with("size", size_text(size)).with("max", size_text(max))
}

/// What became of the files that were to be imported.
#[derive(Debug, Default)]
pub struct Contents {
    pub files: Vec<KeptFile>,
    /// What to tell the user of those that could not be.
    pub problems: Vec<Message>,
}

/// Read the files of a clip (Ditto: `CClip::AddFileDataToData`). Those of `max_size` bytes or more
/// are left out.
pub fn read(paths: &[String], max_size: u64) -> Contents {
    let mut contents = Contents::default();
    let mut room = MAX_TOTAL_BYTES;
    for path in paths {
        match read_one(path, max_size, room) {
            Ok(data) => {
                room -= data.len() as u64;
                log::info!("saving the contents of {path} in the history: {} bytes", data.len());
                contents.files.push(KeptFile::new(path, data));
            }
            Err(problem) => contents.problems.push(problem),
        }
    }
    if paths.is_empty() {
        contents.problems.push(Message::new(mark("No CF_HDROP formats to convert")));
    }
    contents
}

fn read_one(path: &str, max_size: u64, room: u64) -> Result<Vec<u8>, Message> {
    let failed = |e: io::Error| Message::new(mark("Error opening file: {file}, Error: {error}")).with("file", path).with("error", e);
    // A pipe or a device would never end, or never begin.
    let meta = std::fs::metadata(path).map_err(failed)?;
    if !meta.is_file() {
        return Err(failed(io::Error::from(if meta.is_dir() { io::ErrorKind::IsADirectory } else { io::ErrorKind::InvalidInput })));
    }
    if meta.len() >= max_size {
        return Err(too_large(path, meta.len(), max_size));
    }
    if meta.len() > room {
        return Err(too_large(path, meta.len(), room));
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    let limit = max_size.min(room + 1);
    File::open(path).and_then(|file| file.take(limit).read_to_end(&mut data)).map_err(failed)?;
    // It may have grown meanwhile.
    if data.len() as u64 >= limit { Err(too_large(path, data.len() as u64, limit)) } else { Ok(data) }
}

/// What a clip is called once these files of it are in the history.
pub fn description(files: &[KeptFile]) -> String {
    files.iter().fold(DESCRIPTION.to_string(), |text, file| text + &file.path + "\n")
}

// ---- pasting ------------------------------------------------------------------------------------

/// Write files that are kept in the history into a folder. One whose contents are not what they
/// were is left out (Ditto: `COleClipSource::SaveDittoFileDataToFile`).
pub fn write(folder: &mut Folder, files: &[KeptFile]) -> Vec<PathBuf> {
    for file in files {
        if !file.is_whole() {
            log::warn!("the contents of {} in the history are damaged", file.path);
            continue;
        }
        if let Err(e) = folder.create_file(&file.path).and_then(|mut made| made.write_all(&file.data)) {
            log::warn!("could not write the contents of {}: {e}", file.path);
        }
    }
    folder.files().to_vec()
}

/// Turn the files that are kept with a clip into files again, in a new folder inside `root`: they
/// take the place of those the clip was copied from. Returns the folder, if there is one.
pub fn put_back(content: &mut ClipContent, root: &Path) -> io::Result<Option<PathBuf>> {
    let files = content.kept_files();
    content.remove(FORMAT);
    if files.is_empty() {
        return Ok(None);
    }
    let mut folder = Folder::create(root)?;
    let paths: Vec<String> = write(&mut folder, &files).iter().map(|path| path.to_string_lossy().into_owned()).collect();
    if paths.is_empty() {
        return Ok(None);
    }
    content.set_files(&paths);
    Ok(Some(folder.keep().0))
}

#[cfg(feature = "store")]
mod history {
    use rusqlite::params;

    use super::{FORMAT, KeptFile, description};
    use crate::Result;
    use crate::store::Store;
    use crate::text;

    impl Store {
        /// Keep these files with a clip (Ditto: `ModifyDescription` and `AddToDataTable`). By what
        /// it is found again when the same files are copied stays as it was.
        pub fn keep_files(&mut self, id: i64, files: &[KeptFile], description_chars: usize) -> Result<()> {
            let mut content = self.content(id)?;
            content.add_kept_files(files);
            let title = description(files);
            let tx = self.connection().unchecked_transaction()?;
            tx.execute("INSERT OR REPLACE INTO clip_data (clip_id, format, data) VALUES (?1, ?2, ?3)", params![id, FORMAT, content.get(FORMAT).unwrap_or_default()])?;
            tx.execute(
                "UPDATE clips SET description = ?1, formats = ?2, size_bytes = ?3 WHERE id = ?4",
                params![text::truncate_chars(&title, description_chars), content.format_names().join(","), content.total_size() as i64, id],
            )?;
            tx.commit()?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom_formats;
    use crate::model::formats;

    fn file(path: &str, data: &[u8]) -> KeptFile {
        KeptFile::new(path, data.to_vec())
    }

    #[test]
    fn files_are_kept_as_they_were() {
        let files = [file("/tmp/grüße.txt", b"hello"), file("C:\\empty", b""), file("/tmp/zeros", &[0; 100])];
        let bytes = encode(&files);
        assert_eq!(decode(&bytes), files);
        assert_eq!(files[0].md5, "5D41402ABC4B2A76B9719D911017C592");
        // What is cut short is read as far as it goes, and what is no such thing not at all.
        assert_eq!(decode(&bytes[..bytes.len() - 1]), files[..2]);
        for damaged in [&b""[..], b"x", &[0xFF; 40], &[255, 255, 255, 255, 1]] {
            assert!(decode(damaged).is_empty(), "{damaged:?}");
        }
        let mut content = ClipContent::from_files(&["/tmp/a".into()]);
        assert!(content.kept_files().is_empty());
        content.add_kept_files(&files[..1]);
        content.add_kept_files(&files[1..]);
        assert_eq!(content.kept_files(), files);
        assert_eq!(content.kind(), crate::ClipKind::Files);
    }

    #[test]
    fn the_contents_never_leave_the_computer_or_reach_the_clipboard() {
        let mut content = ClipContent::from_files(&["/tmp/a".into()]);
        content.add_kept_files(&[file("/tmp/a", b"secret")]);
        assert!(!custom_formats::is_custom(FORMAT));
        assert_eq!(custom_formats::of(&content).count(), 0);
        for system in custom_formats::System::ALL {
            assert_eq!(custom_formats::writable(system, &content).count(), 0);
        }
        #[cfg(feature = "store")]
        {
            let sent = crate::net::formats::to_wire(&content);
            assert!(sent.formats.iter().all(|(name, data)| name != FORMAT && !data.windows(6).any(|part| part == b"secret")), "{:?}", sent.formats);
            // And none is taken from another computer.
            let got = crate::net::formats::from_wire(vec![("CF_UNICODETEXT".into(), vec![b'x', 0, 0, 0]), (FORMAT.into(), to_ditto(&file("/tmp/b", b"b")))]);
            assert_eq!(got.content, ClipContent::from_text("x"));
        }
    }

    #[test]
    fn ditto_takes_one_file_for_each_format() {
        let one = file("C:\\Users\\alex\\a.txt", b"one\0two");
        let bytes = to_ditto(&one);
        assert_eq!(bytes, [b"C:\\Users\\alex\\a.txt\0".as_slice(), one.md5.as_bytes(), b"\0one\0two"].concat());
        assert_eq!(from_ditto(&bytes), Some(one.clone()));
        assert_eq!(from_ditto(&to_ditto(&file("/tmp/empty", b""))), Some(file("/tmp/empty", b"")));
        // Windows may hand over a few bytes more than were stored.
        assert_eq!(from_ditto(&[bytes.clone(), vec![0; 5]].concat()), Some(one));
        for damaged in [&b""[..], b"\0", b"C:\\a", b"C:\\a\0", b"C:\\a\0not a hash\0x", b"\0D41D8CD98F00B204E9800998ECF8427E\0x", b"a\0D41D8CD98F00B204E9800998ECF8427Ex"] {
            assert_eq!(from_ditto(damaged), None, "{damaged:?}");
        }
        // Damaged contents are kept as they came, and left out when they are pasted.
        let other = [b"a\0".as_slice(), file("", b"x").md5.as_bytes(), b"\0changed"].concat();
        assert_eq!(from_ditto(&other).map(|file| (file.data.clone(), file.is_whole())), Some((b"changed".to_vec(), false)));
    }

    #[test]
    fn files_are_read_and_the_others_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        std::fs::write(path("small"), b"12345").unwrap();
        std::fs::write(path("large"), b"1234567890").unwrap();
        std::fs::create_dir(path("folder")).unwrap();
        let contents = read(&[path("small"), path("large"), path("folder"), path("gone")], 10);
        assert_eq!(contents.files, [file(&path("small"), b"12345")]);
        let problems: Vec<String> = contents.problems.iter().map(ToString::to_string).collect();
        assert_eq!(problems.len(), 3);
        assert_eq!(problems[0], format!("File is too large: {}, Size: 10 B, Max Size: 10 B", path("large")), "as in Ditto, the limit itself is too large");
        assert!(problems[1].starts_with(&format!("Error opening file: {}, Error: ", path("folder"))), "{}", problems[1]);
        assert!(problems[2].starts_with(&format!("Error opening file: {}, Error: ", path("gone"))), "{}", problems[2]);
        assert_eq!(description(&contents.files), format!("File Contents - {}\n", path("small")));
        assert_eq!(read(&[], 10).problems[0].to_string(), "No CF_HDROP formats to convert");
    }

    #[test]
    fn sizes_are_for_people() {
        for (bytes, text) in [(0, "0 B"), (1023, "1023 B"), (1536, "1.5 KB"), (64_000_000, "61.0 MB"), (3 << 30, "3.0 GB")] {
            assert_eq!(size_text(bytes), text);
        }
    }

    #[test]
    fn what_is_kept_is_written_back_under_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("DragFiles");
        let mut content = ClipContent::from_files(&["/gone/a.txt".into(), "/gone/b.txt".into()]);
        content.add_kept_files(&[file("/gone/a.txt", b"one"), file("/other/a.txt", b"two"), KeptFile { md5: "0".repeat(32), ..file("/gone/c.txt", b"three") }]);
        let folder = put_back(&mut content, &root).unwrap().expect("there are files");
        assert!(folder.starts_with(&root) && !content.has(FORMAT));
        let files = content.files();
        assert_eq!(files.iter().map(|path| path.rsplit(['/', '\\']).next().unwrap()).collect::<Vec<_>>(), ["a.txt", "a (2).txt"]);
        assert_eq!((std::fs::read(&files[0]).unwrap(), std::fs::read(&files[1]).unwrap()), (b"one".to_vec(), b"two".to_vec()));
        // A name is a name and not a way out of the folder.
        let mut content = ClipContent::new();
        content.add_kept_files(&[file("../../evil", b"x"), file("C:\\a\\..\\..", b"y")]);
        let folder = put_back(&mut content, &root).unwrap().unwrap();
        assert!(content.files().iter().all(|path| Path::new(path).parent() == Some(folder.as_path())), "{:?}", content.files());
        // Nothing that can be used: the clip stays what it is, and no folder is left behind.
        let before = std::fs::read_dir(&root).unwrap().count();
        let mut content = ClipContent::from_files(&["/tmp/x".into()]);
        content.add_kept_files(&[KeptFile { md5: "0".repeat(32), ..file("/tmp/x", b"x") }]);
        assert_eq!(put_back(&mut content, &root).unwrap(), None);
        assert_eq!((content, std::fs::read_dir(&root).unwrap().count()), (ClipContent::from_files(&["/tmp/x".into()]), before));
        let mut plain = ClipContent::from_text("x");
        assert_eq!(put_back(&mut plain, &root).unwrap(), None);
        assert_eq!(plain, ClipContent::from_text("x"));
    }

    #[test]
    fn imported_contents_do_not_make_another_clip_of_a_copy() {
        let copy = ClipContent::from_files(&["/tmp/a".into()]);
        let mut stored = copy.clone();
        stored.add_kept_files(&[file("/tmp/a", b"a")]);
        assert!(is_same_copy(stored.clone(), &copy) && is_same_copy(stored.clone(), &stored) && is_same_copy(copy.clone(), &copy));
        assert!(!is_same_copy(copy.clone(), &stored));
        assert!(!is_same_copy(stored, &ClipContent::from_files(&["/tmp/b".into()])));
        assert!(!is_same_copy(copy, &ClipContent::new().with(formats::TEXT, b"/tmp/a".to_vec())));
    }

    #[cfg(feature = "store")]
    mod history {
        use super::*;
        use crate::store::{AddOptions, AddOutcome, Store};

        #[test]
        fn a_clip_keeps_its_files_and_is_found_again_by_its_copy() {
            let mut store = Store::open_in_memory().unwrap();
            let copy = ClipContent::from_files(&["/tmp/a.txt".into(), "/tmp/b.txt".into()]);
            let id = store.add_clip(&copy, &AddOptions::default()).unwrap().id();
            let files = [file("/tmp/a.txt", b"one"), file("/tmp/b.txt", b"two")];
            store.keep_files(id, &files, 500).unwrap();
            let summary = store.summary(id).unwrap();
            assert_eq!(summary.description, "File Contents - /tmp/a.txt\n/tmp/b.txt\n");
            assert_eq!(summary.formats, [FORMAT, "files"]);
            assert_eq!(summary.size_bytes, store.content(id).unwrap().total_size() as i64);
            assert_eq!(store.content(id).unwrap().kept_files(), files);
            // As in Ditto, copying the same files again moves this clip to the top.
            store.add_clip(&ClipContent::from_text("later"), &AddOptions::default()).unwrap();
            assert_eq!(store.add_clip(&copy, &AddOptions::default()).unwrap(), AddOutcome::Duplicate(id));
            assert_eq!(store.content(id).unwrap().kept_files(), files);
            assert!(store.keep_files(4242, &files, 500).is_err());
        }

        #[test]
        fn they_go_through_a_file_of_exported_clips_and_back() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("clips.dto");
            let mut store = Store::open_in_memory().unwrap();
            let id = store.add_clip(&ClipContent::from_files(&["/tmp/a.txt".into(), "/tmp/b.txt".into()]), &AddOptions::default()).unwrap().id();
            let files = [file("/tmp/a.txt", b"one"), file("/tmp/b.txt", &[0; 5000]), file("/tmp/c.txt", b"")];
            store.keep_files(id, &files, 500).unwrap();
            crate::clip_file::export(&path, &[id], |id| Ok((store.summary(id)?.description, store.content(id)?))).unwrap();
            // As Ditto has them: one format for each file.
            let written: Vec<(String, Vec<u8>)> = crate::clip_file::Reader::open(&path).unwrap().next().unwrap().formats;
            let kept: Vec<KeptFile> = written.iter().filter(|(name, _)| name == FORMAT).filter_map(|(_, data)| from_ditto(data)).collect();
            assert_eq!(kept, files.iter().rev().cloned().collect::<Vec<_>>());

            let mut other = Store::open_in_memory().unwrap();
            let report = crate::clip_file::import(crate::clip_file::Reader::open(&path).unwrap(), 500, |content, title| {
                other.add_clip(content, &AddOptions { description: Some(title.into()), ..Default::default() }).map(|_| ())
            });
            assert_eq!((report.imported, report.failed), (1, 0));
            let there = other.clip_at(Default::default(), true, 0).unwrap().unwrap();
            assert_eq!(other.content(there).unwrap(), store.content(id).unwrap());
            assert_eq!(other.summary(there).unwrap().description, store.summary(id).unwrap().description);
        }

        #[test]
        fn those_of_a_ditto_database_are_taken_over() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Ditto.db");
            let db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE Main(lID INTEGER PRIMARY KEY AUTOINCREMENT, lDate INTEGER, mText TEXT, bIsGroup INTEGER, lParentID INTEGER);
                 CREATE TABLE Data(lID INTEGER PRIMARY KEY AUTOINCREMENT, lParentID INTEGER, strClipBoardFormat TEXT, ooData BLOB);",
            )
            .unwrap();
            db.execute("INSERT INTO Main VALUES(1, 1700000000, ?1, 0, -1)", ["File Contents - C:\\a.txt\n"]).unwrap();
            let data = |format: &str, data: &[u8]| db.execute("INSERT INTO Data(lParentID, strClipBoardFormat, ooData) VALUES (1, ?1, ?2)", rusqlite::params![format, data]).unwrap();
            data("CF_HDROP", &crate::net::remote::to_hdrop(&["C:\\a.txt".into()]));
            data(FORMAT, &to_ditto(&file("C:\\a.txt", b"contents")));
            drop(db);
            let mut store = Store::open_in_memory().unwrap();
            crate::ditto_import::import_ditto_db(&path, &mut store, &Default::default()).unwrap();
            let id = store.clip_at(Default::default(), true, 0).unwrap().unwrap();
            let content = store.content(id).unwrap();
            assert_eq!((content.files(), content.kept_files()), (vec!["C:\\a.txt".to_string()], vec![file("C:\\a.txt", b"contents")]));
            assert_eq!(store.summary(id).unwrap().description, "File Contents - C:\\a.txt\n");
        }
    }
}
