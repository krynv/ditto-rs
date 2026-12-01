//! Writing a file of exported clips.
//!
//! It is written under a name of its own in the folder it is to be in, and takes its place there
//! when it is whole. Whatever goes wrong before that leaves the folder as it was: a file that was
//! there is still there, and no half of one is.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use rusqlite::{Connection, OpenFlags, params};

use crate::i18n::{Message, mark};
use crate::model::ClipContent;
use crate::{Error, Result};

use super::uri::sqlite_uri;
use super::{EXPORT_VERSION, FileFormat, Limits, convert, size_text};

/// `CClipIDs::CreateExportSqliteDB`, statement for statement.
const SCHEMA: &str = "\
CREATE TABLE Main(lID INTEGER PRIMARY KEY AUTOINCREMENT, lVersion INTEGER, mText TEXT);
CREATE TABLE Data(lID INTEGER PRIMARY KEY AUTOINCREMENT, lParentID INTEGER, strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB);
CREATE UNIQUE INDEX Main_ID on Main(lID ASC);
CREATE UNIQUE INDEX Data_ID on Data(lID ASC);
CREATE TRIGGER delete_data_trigger BEFORE DELETE ON Main FOR EACH ROW
BEGIN
DELETE FROM Data WHERE lParentID = old.lID;
END;
";

/// A file that is removed again unless it is kept.
struct Unfinished {
    path: PathBuf,
    kept: bool,
}

impl Unfinished {
    /// A new file in the folder of `target`, under a name nothing has.
    fn beside(target: &Path) -> io::Result<Unfinished> {
        let name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
        // Names may be no longer than 255 bytes: this one is part of the other.
        let start = crate::text::truncate_chars(&name, 40);
        let mut tries = 0;
        loop {
            let mut random = [0u8; 8];
            getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
            let path = target.with_file_name(format!(".{start}.{:016x}.tmp", u64::from_le_bytes(random)));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Unfinished { path, kept: false }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 10 => tries += 1,
                Err(e) => return Err(e),
            }
        }
    }

    /// Take the place of `target`. On every system this replaces what was there in one step.
    fn become_file(mut self, target: &Path) -> io::Result<()> {
        // On the disk before it has the name, so that a crash cannot leave the name with nothing.
        OpenOptions::new().write(true).open(&self.path).and_then(|file: File| file.sync_all())?;
        // A file that only its owner could read stays one that only its owner can read.
        if let Ok(earlier) = fs::metadata(target) {
            if let Err(e) = fs::set_permissions(&self.path, earlier.permissions()) {
                log::warn!("the permissions of {} could not be kept: {e}", target.display());
            }
        }
        fs::rename(&self.path, target)?;
        self.kept = true;
        Ok(())
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if !self.kept {
            if let Err(e) = fs::remove_file(&self.path) {
                log::warn!("could not remove {}: {e}", self.path.display());
            }
        }
    }
}

/// A file of exported clips that is being written. Dropped before [`Writer::finish`], it leaves
/// nothing behind.
pub struct Writer {
    // Closed before the file is removed: the fields are dropped in this order.
    conn: Connection,
    file: Unfinished,
    target: PathBuf,
    limits: Limits,
    clips: usize,
    /// The size of the clips, as they are in the file and as they are in the history.
    bytes: u64,
    stored: u64,
}

impl Writer {
    pub fn create(target: &Path) -> Result<Writer> {
        Writer::with_limits(target, Limits::default())
    }

    /// The limits are those of reading: a file that could not be imported again is not written.
    pub fn with_limits(target: &Path, limits: Limits) -> Result<Writer> {
        let failed = |e: &dyn std::fmt::Display| unwritable(target, e);
        // A link stays a link: the file it points to is the one that is replaced.
        let place = if target.is_symlink() { fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf()) } else { target.to_path_buf() };
        if let Ok(earlier) = fs::metadata(&place) {
            if earlier.is_dir() {
                return Err(unwritable(target, io::Error::from(io::ErrorKind::IsADirectory)));
            }
            // To replace a file takes no permission to write to it. Ditto is refused as well.
            if earlier.permissions().readonly() {
                return Err(unwritable(target, io::Error::from(io::ErrorKind::PermissionDenied)));
            }
        }
        let file = Unfinished::beside(&place).map_err(|e| failed(&e))?;
        // Nobody else knows the file, so it is not locked: some network folders cannot do that.
        let uri = sqlite_uri(&file.path, "mode=rw&nolock=1").map_err(|e| failed(&e))?;
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE;
        let conn = Connection::open_with_flags(uri, flags).map_err(|e| failed(&e))?;
        // Ditto's files have UTF-16 text (it opens them with sqlite3_open16). A journal would be
        // one more file in the folder, for a file that is thrown away if anything goes wrong.
        conn.execute_batch(
            "PRAGMA encoding = 'UTF-16le'; PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA temp_store = MEMORY; BEGIN;",
        )
        .and_then(|()| conn.execute_batch(SCHEMA))
        .map_err(|e| failed(&e))?;
        Ok(Writer { conn, file, target: place, limits, clips: 0, bytes: 0, stored: 0 })
    }

    /// Add a clip. One that has nothing Ditto would know what to do with is not added; the answer
    /// says whether this one was.
    pub fn add(&mut self, description: &str, content: &ClipContent) -> Result<bool> {
        self.stored = self.stored.saturating_add(content.total_size() as u64);
        if self.stored > self.limits.max_stored_bytes {
            return Err(too_much(self.limits.max_stored_bytes));
        }
        self.add_formats(description, &convert::to_file(content))
    }

    /// `CClip_ImportExport::ExportToSqliteDB`.
    pub(super) fn add_formats(&mut self, description: &str, formats: &[FileFormat]) -> Result<bool> {
        let formats: Vec<&FileFormat> = formats.iter().filter(|(name, data)| self.fits(name, data)).collect();
        if formats.is_empty() {
            return Ok(false);
        }
        self.clips += 1;
        if self.clips > self.limits.max_clips {
            return Err(Error::Message(Message::new(mark("too many clips are selected: up to {limit} can be exported at once")).with("limit", self.limits.max_clips)));
        }
        for (_, data) in &formats {
            self.bytes = self.bytes.saturating_add(data.len() as u64);
        }
        if self.bytes > self.limits.max_total_bytes {
            return Err(too_much(self.limits.max_total_bytes));
        }
        self.insert(description, &formats).map_err(|e| unwritable(&self.target, e))?;
        Ok(true)
    }

    /// Whether the format is one that can be read again.
    fn fits(&self, name: &str, data: &[u8]) -> bool {
        let fits = data.len() as u64 <= self.limits.for_format(name);
        if !fits {
            log::info!("not exporting {name}: {} bytes are too many", data.len());
        }
        fits && !data.is_empty()
    }

    fn insert(&self, description: &str, formats: &[&FileFormat]) -> std::result::Result<(), Box<dyn std::error::Error>> {
        self.conn.prepare_cached("INSERT INTO Main VALUES(NULL, ?1, ?2)")?.execute(params![EXPORT_VERSION, description])?;
        let id = self.conn.last_insert_rowid();
        let mut stmt = self.conn.prepare_cached("INSERT INTO Data VALUES(NULL, ?1, ?2, ?3, ?4)")?;
        for (name, data) in formats {
            // `compress`: zlib's usual level, with its header and checksum.
            let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
            packed.write_all(data)?;
            stmt.execute(params![id, name, data.len() as i64, packed.finish()?])?;
        }
        Ok(())
    }

    /// The clips are all there: give the file its name.
    pub fn finish(self) -> Result<()> {
        let Writer { conn, file, target, .. } = self;
        let failed = |e: &dyn std::fmt::Display| unwritable(&target, e);
        let written = conn.execute_batch("COMMIT").and_then(|()| {
            conn.flush_prepared_statement_cache();
            conn.close().map_err(|(_, e)| e)
        });
        written.map_err(|e| failed(&e))?;
        file.become_file(&target).map_err(|e| failed(&e))
    }
}

fn too_much(limit: u64) -> Error {
    Error::Message(Message::new(mark("the selected clips are more than can be exported at once ({limit})")).with("limit", size_text(limit)))
}

fn unwritable(path: &Path, why: impl std::fmt::Display) -> Error {
    Error::Message(Message::new(mark("{file} cannot be written: {error}")).with("file", path.display()).with("error", why))
}
