//! Where the history is (Ditto: "Database Path" of its General page), and "Backup Database" and
//! "Restore Database" (`BackupDB`, `RestoreDB` in DatabaseUtilities.cpp).
//!
//! Nothing here changes or removes a history that is there. What is written is written under a name
//! of its own, read back and compared, and only then gets the name it was meant to have, which no
//! file may have yet. A history that is moved stays where it was as well.
//!
//! A history in the app's own folder is kept in SQLite's WAL mode. At a place of the user's choice
//! it has a rollback journal, as Ditto's database has: it is then one file when nothing is being
//! written, which is what a folder on a network or one that is kept in step with other computers
//! needs.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Serialize;

use crate::ditto_import::{ImportOptions, import_ditto_db};
use crate::i18n::{Message, mark};
use crate::store::{SCHEMA_VERSION, Store, UNPROTECTED};
use crate::{Error, Result, now_ms};

/// What Ditto's backups end in, and ours.
pub const BACKUP_EXTENSION: &str = "zdb";

// ---- the path -----------------------------------------------------------------------------------

/// What was typed, without spaces around it and without the quotes that "Copy as path" on Windows
/// puts there.
fn plain(typed: &str) -> &str {
    let typed = typed.trim();
    typed.strip_prefix('"').and_then(|path| path.strip_suffix('"')).unwrap_or(typed).trim()
}

/// The path that is meant by what was typed, with the environment variables in it filled in (Ditto:
/// `ResolvePath`): `%NAME%` on Windows, `$NAME`, `${NAME}` and `~` elsewhere. One that does not
/// start at a root is in `folder`.
pub fn resolve(typed: &str, folder: &Path) -> PathBuf {
    folder.join(expand(plain(typed), cfg!(windows), &|name| std::env::var(name).ok()))
}

/// Whether there is a variable in it: the options then show what it comes to, as Ditto's do.
pub fn has_variables(typed: &str) -> bool {
    expand(plain(typed), cfg!(windows), &|name| std::env::var(name).ok()) != plain(typed)
}

fn expand(typed: &str, windows: bool, variable: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = typed;
    if windows {
        while let Some((before, after)) = rest.split_once('%') {
            out.push_str(before);
            match after.split_once('%').and_then(|(name, left)| Some((variable(name).filter(|_| !name.is_empty())?, left))) {
                Some((value, left)) => {
                    out.push_str(&value);
                    rest = left;
                }
                None => {
                    out.push('%');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        return out;
    }
    if rest == "~" || rest.starts_with("~/") {
        if let Some(home) = variable("HOME") {
            out.push_str(&home);
            rest = &rest[1..];
        }
    }
    while let Some((before, after)) = rest.split_once('$') {
        out.push_str(before);
        let braces = after.strip_prefix('{').and_then(|inner| inner.split_once('}'));
        let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after.len());
        let (name, left) = braces.unwrap_or((&after[..end], &after[end..]));
        match variable(name).filter(|_| !name.is_empty()) {
            Some(value) => {
                out.push_str(&value);
                rest = left;
            }
            None => {
                out.push('$');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// What is saved for a history at `path`: what was typed for it, or nothing for the place it has
/// anyway, which is another one after the folder of a portable copy has been moved.
pub fn to_save(typed: &str, path: &Path, own: &Path) -> String {
    if same_file(path, own) { String::new() } else { plain(typed).to_string() }
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The path in the settings file, read without the rest of the settings: whatever is wrong with
/// those, the history is where it was.
pub fn chosen_path(settings_file: &Path) -> Option<String> {
    let text = fs::read_to_string(settings_file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let path = value.get("viewer")?.get("database_path")?.as_str()?.trim();
    (!path.is_empty()).then(|| path.to_string())
}

// ---- what there is ------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    Missing,
    /// A history that can be opened.
    History,
    /// One that a newer version has made.
    Newer,
    /// Ditto's own database.
    Dittos,
    /// Anything else, a damaged history among it.
    Invalid,
}

/// What is there at a path (Ditto: `ValidDB`). Nothing is changed by looking.
pub fn look(path: &Path) -> Found {
    if !path.exists() {
        return Found::Missing;
    }
    if !path.is_file() {
        return Found::Invalid;
    }
    inspect(path).unwrap_or_else(|e| {
        log::info!("{} is no history: {e}", path.display());
        Found::Invalid
    })
}

fn read_only(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 COLLATE NOCASE)", [name], |r| r.get(0))
}

fn inspect(path: &Path) -> rusqlite::Result<Found> {
    let conn = read_only(path)?;
    if has_table(&conn, "Main")? && has_table(&conn, "Data")? && !has_table(&conn, "clips")? {
        return Ok(Found::Dittos);
    }
    if !(has_table(&conn, "clips")? && has_table(&conn, "clip_data")? && has_table(&conn, "groups")? && has_table(&conn, "meta")?) {
        return Ok(Found::Invalid);
    }
    let version: Option<String> = conn.query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).optional()?;
    match version.and_then(|v| v.parse::<i64>().ok()) {
        Some(v) if v > SCHEMA_VERSION => return Ok(Found::Newer),
        Some(_) => {}
        None => return Ok(Found::Invalid),
    }
    // What every version has had.
    conn.prepare(
        "SELECT id, created_at, last_used_at, description, kind, formats, hash, size_bytes, source_app, clip_order, group_id, group_order,
                sticky_order, group_sticky_order, never_auto_delete, quick_paste_text, hotkey, thumbnail FROM clips",
    )?;
    conn.prepare("SELECT clip_id, format, data FROM clip_data")?;
    conn.prepare("SELECT id, name, parent_id, created_at FROM groups")?;
    let sound: String = conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    Ok(if sound == "ok" { Found::History } else { Found::Invalid })
}

/// What SQLite keeps beside a database. Left over from another one they would be taken for its own.
fn companions(path: &Path) -> impl Iterator<Item = PathBuf> {
    let name = path.as_os_str().to_os_string();
    ["-journal", "-wal", "-shm"].into_iter().map(move |end| {
        let mut name = name.clone();
        name.push(end);
        PathBuf::from(name)
    })
}

/// What every file of SQLite's starts with.
const SQLITE: &[u8; 16] = b"SQLite format 3\0";

fn is_sqlite(path: &Path) -> bool {
    let mut start = [0u8; 16];
    File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok_and(|()| &start == SQLITE)
}

/// Whether it is one of the files that SQLite keeps beside a database that is there.
fn belongs_to_a_database(path: &Path) -> bool {
    let name = path.to_string_lossy();
    ["-journal", "-wal", "-shm"].into_iter().filter_map(|end| name.strip_suffix(end)).any(|database| Path::new(database).is_file())
}

/// A path at which a database can be made.
fn is_free(path: &Path) -> bool {
    !path.exists() && !path.is_symlink() && companions(path).all(|companion| !companion.exists())
}

/// A name in `folder` that no file has (Ditto: `Ditto.db`, `Ditto_1.db` and so on).
fn free_name(folder: &Path, title: &str) -> PathBuf {
    let mut path = folder.join(format!("{title}.db"));
    let mut number = 1;
    while !is_free(&path) {
        path = folder.join(format!("{title}_{number}.db"));
        number += 1;
    }
    path
}

// ---- files that are being written ---------------------------------------------------------------

/// A file of our own that goes again unless it is kept, and what SQLite has put beside it.
struct Part(PathBuf);

impl Part {
    /// An empty one in the folder of `target`.
    fn beside(target: &Path) -> io::Result<Part> {
        let name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
        // Names may be no longer than 255 bytes: this one is part of the other.
        let start = crate::text::truncate_chars(&name, 40);
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
        let path = target.with_file_name(format!(".{start}.{:016x}.part", u64::from_le_bytes(random)));
        OpenOptions::new().write(true).create_new(true).open(&path)?;
        Ok(Part(path))
    }

    /// On the disk, and not only on its way there.
    fn sync(&self) -> io::Result<()> {
        OpenOptions::new().write(true).open(&self.0)?.sync_all()
    }

    /// Give it a name that no file has.
    fn keep_as_new(self, target: &Path) -> io::Result<()> {
        // A link fails where there is a file. Not every disk has links.
        if fs::hard_link(&self.0, target).is_ok() {
            return Ok(());
        }
        if !is_free(target) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&self.0, target)
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        for path in std::iter::once(self.0.clone()).chain(companions(&self.0)) {
            let _ = fs::remove_file(path);
        }
    }
}

fn message(text: &'static str, path: &Path, error: impl std::fmt::Display) -> Error {
    Error::Message(Message::new(text).with("path", path.display()).with("error", error))
}

const CANNOT_WRITE: &str = mark("{path} could not be written: {error}");
const NO_HISTORY: &str = mark("{path} is not a database of Ditto-RS.");
const NOT_FREE: &str = mark("There is something at {path} already.");
const NOT_THE_SAME: &str = mark("What was written to {path} is not what was to be written. Nothing has been changed.");

fn make_folder(path: &Path) -> Result<()> {
    match path.parent() {
        Some(folder) => fs::create_dir_all(folder).map_err(|e| message(CANNOT_WRITE, path, e)),
        None => Ok(()),
    }
}

/// How much there is of everything, to compare a copy by.
fn totals(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    [
        "SELECT COUNT(*) FROM clips",
        "SELECT COALESCE(SUM(id % 1000003 + hash % 1000003), 0) FROM clips",
        "SELECT COUNT(*) FROM clip_data",
        "SELECT COALESCE(SUM(LENGTH(data)), 0) FROM clip_data",
        "SELECT COUNT(*) FROM groups",
        "SELECT COUNT(*) FROM meta",
        "SELECT COUNT(*) FROM copy_buffers",
    ]
    .into_iter()
    .map(|sql| conn.query_row(sql, [], |r| r.get(0)))
    .collect()
}

/// Whether the file at `path` is a whole copy of what `conn` has open.
fn is_copy_of(conn: &Connection, path: &Path) -> rusqlite::Result<bool> {
    let copy = read_only(path)?;
    let sound: String = copy.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))?;
    Ok(sound == "ok" && totals(&copy)? == totals(conn)?)
}

/// The whole of a database as one file, read back and compared.
fn vacuum_into(conn: &Connection, target: &Path) -> Result<Part> {
    let part = Part::beside(target).map_err(|e| message(CANNOT_WRITE, target, e))?;
    conn.execute("VACUUM INTO ?1", [part.0.to_string_lossy().into_owned()]).map_err(|e| message(CANNOT_WRITE, target, e))?;
    part.sync().map_err(|e| message(CANNOT_WRITE, target, e))?;
    if !is_copy_of(conn, &part.0).unwrap_or(false) {
        return Err(message(NOT_THE_SAME, target, ""));
    }
    Ok(part)
}

// ---- opening ------------------------------------------------------------------------------------

impl Store {
    /// The history at a place of the user's choice. It has to be there: a disk that is not
    /// connected is no reason to begin a new one.
    pub fn open_chosen(path: &Path) -> Result<Store> {
        Store::open_at(path, false)
    }

    fn open_at(path: &Path, new: bool) -> Result<Store> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        // Nothing is put into the database of another program.
        if !new && !has_table(&conn, "clips")? {
            return Err(message(NO_HISTORY, path, ""));
        }
        // Somebody else may have it open in the other mode: then that is the mode it stays in.
        let _ = conn.pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()));
        let journal: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        let store = Store::init_with_journal(conn, &journal)?;
        if !journal.eq_ignore_ascii_case("wal") {
            // Without a write-ahead log anything less can lose the database with the power.
            store.connection().pragma_update(None, "synchronous", "FULL")?;
        }
        Ok(store)
    }

    /// A new history without clips at a place where there is nothing yet (Ditto: `CreateDB`).
    pub fn create_chosen(path: &Path) -> Result<Store> {
        if !is_free(path) {
            return Err(message(NOT_FREE, path, ""));
        }
        make_folder(path)?;
        let part = Part::beside(path).map_err(|e| message(CANNOT_WRITE, path, e))?;
        drop(Store::open_at(&part.0, true)?);
        part.sync().and_then(|()| part.keep_as_new(path)).map_err(|e| message(CANNOT_WRITE, path, e))?;
        Store::open_chosen(path)
    }

    /// The same history once more, at a place where there is nothing yet. This one stays as it is.
    pub fn copy_to(&self, path: &Path) -> Result<()> {
        if !is_free(path) {
            return Err(message(NOT_FREE, path, ""));
        }
        make_folder(path)?;
        vacuum_into(self.connection(), path)?.keep_as_new(path).map_err(|e| message(CANNOT_WRITE, path, e))
    }

    /// How many clips the limits in the settings would delete with the next copy, by their number
    /// and by their age. It is asked before another history is taken over.
    pub fn beyond_limits(&self, max_entries: Option<u32>, expire_days: Option<u32>) -> Result<(i64, i64)> {
        let count = |sql: String, value: i64| self.connection().query_row(&sql, [value], |r| r.get(0));
        let by_number = match max_entries {
            Some(max) => count(format!("SELECT COUNT(*) FROM clips WHERE id IN (SELECT id FROM clips ORDER BY clip_order DESC LIMIT -1 OFFSET ?1) AND {UNPROTECTED}"), i64::from(max))?,
            None => 0,
        };
        let by_age = match expire_days.filter(|days| *days > 0) {
            Some(days) => count(format!("SELECT COUNT(*) FROM clips WHERE last_used_at < ?1 AND {UNPROTECTED}"), now_ms() - i64::from(days) * 86_400_000)?,
            None => 0,
        };
        Ok((by_number, by_age))
    }

    /// What stands in for a history that cannot be opened now: empty, and nothing can be put into it.
    pub fn stand_in() -> Result<Store> {
        let store = Store::open_in_memory()?;
        store.connection().pragma_update(None, "query_only", true)?;
        Ok(store)
    }
}

// ---- backups ------------------------------------------------------------------------------------

/// Ditto "Backup Database": the history in one file, packed with gzip as Ditto's `.zdb` files are.
/// A file that is there already is replaced, unless it is a database: the one in use can be chosen
/// in the file dialog by mistake, or one from before, be it damaged.
pub fn backup(store: &Store, target: &Path) -> Result<()> {
    let failed = |e: &dyn std::fmt::Display| message(CANNOT_WRITE, target, e);
    if is_sqlite(target) || belongs_to_a_database(target) {
        return Err(message(NOT_FREE, target, ""));
    }
    let whole = vacuum_into(store.connection(), target)?;
    let packed = Part::beside(target).map_err(|e| failed(&e))?;
    let pack = || -> io::Result<()> {
        let mut to = GzEncoder::new(OpenOptions::new().write(true).open(&packed.0)?, Compression::default());
        io::copy(&mut File::open(&whole.0)?, &mut to)?;
        to.finish()?.sync_all()
    };
    pack().map_err(|e| failed(&e))?;
    if !same_contents(MultiGzDecoder::new(File::open(&packed.0)?), File::open(&whole.0)?).unwrap_or(false) {
        return Err(message(NOT_THE_SAME, target, ""));
    }
    fs::rename(&packed.0, target).map_err(|e| failed(&e))
}

fn same_contents(a: impl Read, b: impl Read) -> io::Result<bool> {
    let (mut a, mut b) = (io::BufReader::new(a), io::BufReader::new(b));
    let (mut from_a, mut from_b) = (vec![0u8; 65536], vec![0u8; 65536]);
    loop {
        let read = a.read(&mut from_a)?;
        if read == 0 {
            return Ok(b.read(&mut from_b)? == 0);
        }
        if b.read_exact(&mut from_b[..read]).is_err() || from_a[..read] != from_b[..read] {
            return Ok(false);
        }
    }
}

const NO_BACKUP: &str = mark("{path} is not a backup of a database.");
const CANNOT_READ: &str = mark("{path} could not be read: {error}");
const NEWER: &str = mark("{path} was made by a newer version of Ditto-RS.");

/// The database that is in a backup, under a name of its own in the folder of `near`. One that is
/// not packed is read by SQLite, with what may still be in its log.
fn unpack(backup: &Path, near: &Path) -> Result<Part> {
    let unreadable = |e: &dyn std::fmt::Display| message(CANNOT_READ, backup, e);
    let mut start = [0u8; 16];
    let mut file = File::open(backup).map_err(|e| unreadable(&e))?;
    let read = file.read(&mut start).map_err(|e| unreadable(&e))?;
    let part = Part::beside(near).map_err(|e| message(CANNOT_WRITE, near, e))?;
    if start[..read].starts_with(&[0x1f, 0x8b]) {
        let mut to = OpenOptions::new().write(true).open(&part.0).map_err(|e| message(CANNOT_WRITE, near, e))?;
        let mut from = MultiGzDecoder::new(io::BufReader::new(File::open(backup).map_err(|e| unreadable(&e))?));
        io::copy(&mut from, &mut to).and_then(|_| to.flush()).map_err(|e| unreadable(&e))?;
    } else if &start == SQLITE {
        let conn = read_only(backup).map_err(|e| unreadable(&e))?;
        conn.execute("VACUUM INTO ?1", [part.0.to_string_lossy().into_owned()]).map_err(|e| unreadable(&e))?;
    } else {
        return Err(message(NO_BACKUP, backup, ""));
    }
    // It may have been in the other mode when it was packed, and then looking at it would leave
    // files beside it.
    let settle = || -> rusqlite::Result<()> {
        let conn = Connection::open_with_flags(&part.0, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()))
    };
    settle().map_err(|_| message(NO_BACKUP, backup, ""))?;
    part.sync().map_err(|e| message(CANNOT_WRITE, near, e))?;
    Ok(part)
}

/// What a restored history is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Restored {
    /// A file of its own, which no file was replaced by.
    pub path: PathBuf,
    pub clips: i64,
}

/// Ditto "Restore Database": unpack a backup, look whether it is a history, and put it into `folder`
/// under its own name or one like it. The history that is in use is not touched: it is the caller
/// who goes over to the other one. A backup that Ditto made is taken as well: its clips go into a
/// new history.
pub fn restore(backup: &Path, folder: &Path, description_chars: usize) -> Result<Restored> {
    let title = backup.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "history".into());
    fs::create_dir_all(folder).map_err(|e| message(CANNOT_WRITE, folder, e))?;
    let path = free_name(folder, &title);
    let unpacked = unpack(backup, &path)?;
    let whole = match look(&unpacked.0) {
        Found::History => unpacked,
        Found::Dittos => {
            let part = Part::beside(&path).map_err(|e| message(CANNOT_WRITE, &path, e))?;
            let mut store = Store::open_at(&part.0, true)?;
            let report = import_ditto_db(&unpacked.0, &mut store, &ImportOptions { description_chars, ..Default::default() })?;
            log::info!("restored a backup of Ditto's: {report:?}");
            drop(store);
            part.sync().map_err(|e| message(CANNOT_WRITE, &path, e))?;
            part
        }
        Found::Newer => return Err(message(NEWER, backup, "")),
        Found::Missing | Found::Invalid => return Err(message(NO_BACKUP, backup, "")),
    };
    let clips = read_only(&whole.0)?.query_row("SELECT COUNT(*) FROM clips", [], |r| r.get(0))?;
    whole.keep_as_new(&path).map_err(|e| message(CANNOT_WRITE, &path, e))?;
    Ok(Restored { path, clips })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClipContent;
    use crate::model::formats;
    use crate::store::{AddOptions, ListQuery};

    fn add(s: &mut Store, text: &str) -> i64 {
        s.add_clip(&ClipContent::from_text(text), &AddOptions::default()).unwrap().id()
    }

    fn texts(s: &Store) -> Vec<String> {
        s.list(&ListQuery { include_grouped: true, limit: 1000, ..Default::default() }).unwrap().items.into_iter().map(|c| c.description).collect()
    }

    fn journal(s: &Store) -> String {
        s.connection().pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap()
    }

    /// A history as it is in use: in the app's folder, with the last copies in the log only.
    fn history(dir: &Path) -> Store {
        let mut s = Store::open(&dir.join("history.db")).unwrap();
        let group = s.create_group("Work", None).unwrap();
        let a = add(&mut s, "first");
        s.add_clip(&ClipContent::from_text("rich").with(formats::HTML, b"<b>rich</b>".to_vec()), &AddOptions { group_id: Some(group), ..Default::default() }).unwrap();
        s.add_clip(&ClipContent::from_png(crate::model::tests::tiny_png()), &AddOptions::default()).unwrap();
        s.set_copy_buffer(1, a).unwrap();
        s
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn variables_are_filled_in_as_each_system_writes_them() {
        let var = |name: &str| match name.to_ascii_uppercase().as_str() {
            "APPDATA" => Some("C:\\Users\\me\\AppData\\Roaming".to_string()),
            "HOME" => Some("/Users/me".to_string()),
            "SYNC" => Some("/sync".to_string()),
            _ => None,
        };
        let windows = |s: &str| expand(s, true, &var);
        assert_eq!(windows("%APPDATA%\\Ditto\\Ditto.db"), "C:\\Users\\me\\AppData\\Roaming\\Ditto\\Ditto.db");
        assert_eq!(windows("x%appdata%y%SYNC%"), "xC:\\Users\\me\\AppData\\Roamingy/sync");
        for as_it_is in ["D:\\clips.db", "%NOBODY%\\a.db", "100%", "%%", "%", "", "$HOME/a.db", "~/a.db", "\\\\server\\c$\\a.db", "50% of %all"] {
            assert_eq!(windows(as_it_is), as_it_is);
        }
        assert_eq!(windows("5% %SYNC%"), "5% /sync", "a lone sign does not eat the next variable");
        let unix = |s: &str| expand(s, false, &var);
        assert_eq!(unix("~/clips.db"), "/Users/me/clips.db");
        assert_eq!(unix("~"), "/Users/me");
        assert_eq!(unix("$HOME/a.db"), "/Users/me/a.db");
        assert_eq!(unix("${SYNC}s/$SYNC.db"), "/syncs//sync.db");
        for as_it_is in ["/tmp/~/a.db", "~me/a.db", "/a$/b", "$NOBODY/a.db", "${NOBODY}/a", "${", "$", "%HOME%/a.db", "", "/tmp/a b.db"] {
            assert_eq!(unix(as_it_is), as_it_is);
        }
        // What does not start at a root is in the data folder.
        let folder = Path::new(if cfg!(windows) { "C:\\data" } else { "/data" });
        assert_eq!(resolve(" other.db ", folder), folder.join("other.db"));
        assert_eq!(resolve(" \"my other.db\" ", folder), folder.join("my other.db"));
        assert_eq!(to_save(" \"my other.db\" ", &folder.join("my other.db"), &folder.join("history.db")), "my other.db");
        let rooted = if cfg!(windows) { "D:\\x.db" } else { "/x.db" };
        assert_eq!(resolve(rooted, folder), Path::new(rooted));
        assert!(!has_variables(rooted) && has_variables(if cfg!(windows) { "%PATH%" } else { "$PATH" }));
    }

    #[test]
    fn the_path_is_found_whatever_is_wrong_with_the_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        assert_eq!(chosen_path(&file), None);
        for (text, path) in [
            (r#"{"max_entries": "what", "viewer": {"database_path": " /sync/clips.db ", "wrap_text": 7}}"#, Some("/sync/clips.db")),
            (r#"{"viewer": {"database_path": ""}}"#, None),
            (r#"{"viewer": {"database_path": 7}}"#, None),
            (r#"{"viewer": []}"#, None),
            ("{}", None),
            ("not json", None),
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(chosen_path(&file).as_deref(), path, "{text}");
        }
        // It is the one the settings have.
        let mut s = crate::Settings::default();
        s.viewer.database_path = "~/x.db".into();
        s.save(&file).unwrap();
        assert_eq!(chosen_path(&file).as_deref(), Some("~/x.db"));
        // The app's own place is none that has to be remembered.
        let own = dir.path().join("history.db");
        assert_eq!(to_save(" /sync/clips.db", Path::new("/sync/clips.db"), &own), "/sync/clips.db");
        assert_eq!(to_save("~/wherever/history.db", &own, &own), "");
        fs::write(&own, "").unwrap();
        assert_eq!(to_save("x", &dir.path().join(".").join("history.db"), &own), "", "by another way to the same file");
    }

    #[test]
    fn it_is_told_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        assert_eq!(look(&at("nothing.db")), Found::Missing);
        assert_eq!(look(dir.path()), Found::Invalid);
        fs::write(at("text.db"), "some text, which is no database at all, however long it may be").unwrap();
        fs::write(at("empty.db"), "").unwrap();
        assert_eq!((look(&at("text.db")), look(&at("empty.db"))), (Found::Invalid, Found::Invalid));
        Connection::open(at("other.db")).unwrap().execute_batch("CREATE TABLE clips(id INTEGER); CREATE TABLE notes(x)").unwrap();
        assert_eq!(look(&at("other.db")), Found::Invalid);
        let dittos = Connection::open(at("Ditto.db")).unwrap();
        dittos.execute_batch("CREATE TABLE Main(lID INTEGER, lDate INTEGER, mText TEXT); CREATE TABLE Data(lID INTEGER, lParentID INTEGER); CREATE TABLE Types(lID INTEGER)").unwrap();
        assert_eq!(look(&at("Ditto.db")), Found::Dittos);

        drop(Store::open(&at("ours.db")).unwrap());
        assert_eq!(look(&at("ours.db")), Found::History);
        // One that is open, with clips that are only in its log.
        let mut open = Store::open(&at("ours.db")).unwrap();
        add(&mut open, "in the log");
        assert_eq!(look(&at("ours.db")), Found::History);
        open.connection().execute("UPDATE meta SET value = '2' WHERE key = 'schema_version'", []).unwrap();
        assert_eq!(look(&at("ours.db")), Found::Newer);
        open.connection().execute("DELETE FROM meta", []).unwrap();
        assert_eq!(look(&at("ours.db")), Found::Invalid);
        drop(open);

        // From before pictures were read, without that column.
        Connection::open(at("old.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL); INSERT INTO meta VALUES('schema_version', '1');
                 CREATE TABLE groups(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, parent_id INTEGER, created_at INTEGER NOT NULL);
                 CREATE TABLE clips(id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL, description TEXT NOT NULL, kind TEXT NOT NULL,
                   formats TEXT NOT NULL, hash INTEGER NOT NULL, size_bytes INTEGER NOT NULL, source_app TEXT, clip_order REAL NOT NULL, group_id INTEGER, group_order REAL NOT NULL DEFAULT 0,
                   sticky_order REAL, group_sticky_order REAL, never_auto_delete INTEGER NOT NULL DEFAULT 0, quick_paste_text TEXT, hotkey TEXT, thumbnail BLOB);
                 CREATE TABLE clip_data(clip_id INTEGER NOT NULL, format TEXT NOT NULL, data BLOB NOT NULL, PRIMARY KEY(clip_id, format));
                 INSERT INTO clips VALUES(1, 1, 1, 'old', 'text', 'text', 1, 3, NULL, 1, NULL, 0, NULL, NULL, 0, NULL, NULL, NULL); INSERT INTO clip_data VALUES(1, 'text', x'6f6c64');",
            )
            .unwrap();
        assert_eq!(look(&at("old.db")), Found::History);
        assert_eq!(texts(&Store::open_chosen(&at("old.db")).unwrap()), ["old"]);

        // A damaged one.
        assert!(Store::open_chosen(&at("ours2.db")).is_err(), "it has to be there");
        let mut damaged = Store::create_chosen(&at("ours2.db")).unwrap();
        for i in 0..200 {
            add(&mut damaged, &format!("{i} {}", "x".repeat(300)));
        }
        drop(damaged);
        let mut bytes = fs::read(at("ours2.db")).unwrap();
        let (from, to) = (bytes.len() / 4, bytes.len() / 2);
        bytes[from..to].fill(0xA5);
        fs::write(at("ours2.db"), bytes).unwrap();
        assert_eq!(look(&at("ours2.db")), Found::Invalid);
    }

    #[test]
    fn a_copy_is_the_same_history_and_the_old_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let s = history(dir.path());
        let target = dir.path().join("sync folder").join("clips é.db");
        s.copy_to(&target).unwrap();
        assert_eq!(files(target.parent().unwrap()), ["clips é.db"], "one file, and nothing else is left");
        let copy = Store::open_chosen(&target).unwrap();
        assert_eq!(texts(&copy), texts(&s));
        assert_eq!(copy.groups().unwrap(), s.groups().unwrap());
        assert_eq!(copy.copy_buffers().unwrap(), s.copy_buffers().unwrap());
        for id in 1..=3 {
            assert_eq!((copy.content(id).unwrap(), copy.summary(id).unwrap(), copy.thumbnail(id).unwrap()), (s.content(id).unwrap(), s.summary(id).unwrap(), s.thumbnail(id).unwrap()));
        }
        assert_eq!((journal(&s).as_str(), journal(&copy).as_str()), ("wal", "delete"));
        // Each goes its own way from now on, and no number is given out twice.
        let mut copy = copy;
        assert_eq!(add(&mut copy, "only here"), 4);
        assert_eq!(texts(&s).len(), 3);
        drop(copy);
        assert_eq!(files(target.parent().unwrap()), ["clips é.db"], "one file when nobody has it open");
        assert_eq!(texts(&Store::open(&dir.path().join("history.db")).unwrap()).len(), 3);
    }

    #[test]
    fn nothing_that_is_there_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = history(dir.path());
        let at = |name: &str| dir.path().join(name);
        fs::write(at("letter.db"), "dear reader").unwrap();
        for e in [s.copy_to(&at("letter.db")).unwrap_err(), Store::create_chosen(&at("letter.db")).err().unwrap(), s.copy_to(dir.path()).unwrap_err()] {
            assert!(e.to_string().starts_with("There is something at "), "{e}");
        }
        assert_eq!(fs::read_to_string(at("letter.db")).unwrap(), "dear reader");
        // What another database has left would be taken for part of this one.
        for left in ["gone.db-journal", "gone.db-wal", "gone.db-shm"] {
            fs::write(at(left), "left over").unwrap();
            assert!(s.copy_to(&at("gone.db")).is_err() && Store::create_chosen(&at("gone.db")).is_err(), "{left}");
            fs::remove_file(at(left)).unwrap();
        }
        s.copy_to(&at("gone.db")).unwrap();
        // A folder that cannot be made, and a history that is not whole.
        assert!(s.copy_to(&at("letter.db").join("clips.db")).unwrap_err().to_string().contains("could not be written"));
        let before = files(dir.path());
        s.connection().execute("DROP TABLE copy_buffers", []).unwrap();
        let e = s.copy_to(&at("half.db")).unwrap_err();
        assert!(e.to_string().ends_with("Nothing has been changed."), "{e}");
        assert_eq!(files(dir.path()), before, "what was written is gone again");
        add(&mut s, "and this one goes on");
    }

    #[test]
    fn a_new_one_is_empty_and_complete() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new").join("clips.db");
        let mut s = Store::create_chosen(&path).unwrap();
        assert_eq!((s.count().unwrap(), journal(&s).as_str()), (0, "delete"));
        add(&mut s, "a");
        drop(s);
        assert_eq!((look(&path), files(path.parent().unwrap())), (Found::History, vec!["clips.db".to_string()]));
        // Opened by the program of an earlier version, or by the one in the app's own folder.
        assert_eq!(texts(&Store::open(&path).unwrap()), ["a"]);
        assert_eq!(texts(&Store::open_chosen(&path).unwrap()), ["a"]);
    }

    #[test]
    fn nothing_is_put_into_the_database_of_another_program() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.db");
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE notes(x); INSERT INTO notes VALUES('mine')").unwrap();
        let before = fs::read(&path).unwrap();
        assert!(Store::open_chosen(&path).err().unwrap().to_string().ends_with("is not a database of Ditto-RS."));
        // Nor is a history begun in a file that has come to be empty.
        let empty = dir.path().join("empty.db");
        fs::write(&empty, "").unwrap();
        assert!(Store::open_chosen(&empty).is_err());
        assert_eq!((fs::read(&path).unwrap(), fs::read(&empty).unwrap().len()), (before, 0));
        assert_eq!(files(dir.path()), ["empty.db", "notes.db"]);
    }

    #[test]
    fn it_is_known_what_the_limits_would_delete() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create_chosen(&dir.path().join("clips.db")).unwrap();
        for i in 0..10 {
            let id = add(&mut s, &format!("clip {i}"));
            // Three of them have not been used for a month. One of those is never deleted.
            if i < 3 {
                s.connection().execute("UPDATE clips SET last_used_at = ?1 WHERE id = ?2", [now_ms() - 30 * 86_400_000, id]).unwrap();
            }
            if i == 0 {
                s.set_never_auto_delete(id, true).unwrap();
            }
        }
        assert_eq!(s.beyond_limits(None, None).unwrap(), (0, 0));
        assert_eq!(s.beyond_limits(Some(10), Some(60)).unwrap(), (0, 0));
        assert_eq!(s.beyond_limits(Some(4), Some(5)).unwrap(), (5, 2));
        assert_eq!(s.beyond_limits(Some(0), Some(0)).unwrap(), (9, 0));
        assert_eq!(s.count().unwrap(), 10, "asking deletes nothing");
        // It is what is really deleted.
        assert_eq!(s.enforce_retention(Some(4), None).unwrap(), 5);
    }

    #[test]
    fn what_stands_in_takes_nothing() {
        let mut s = Store::stand_in().unwrap();
        assert_eq!(s.count().unwrap(), 0);
        assert!(s.add_clip(&ClipContent::from_text("lost?"), &AddOptions::default()).is_err());
        assert!(s.create_group("lost?", None).is_err() && s.mark_pasted(&[], true, false).is_err());
        assert!(s.stats().is_ok() && s.groups().unwrap().is_empty() && s.hotkey_clips().unwrap().is_empty());
    }

    #[test]
    fn a_backup_is_packed_and_can_be_restored() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = history(dir.path());
        let backups = dir.path().join("my backups");
        fs::create_dir(&backups).unwrap();
        let file = backups.join("Clips of today.zdb");
        backup(&s, &file).unwrap();
        assert_eq!(files(&backups), ["Clips of today.zdb"]);
        // As Ditto packs its database: gzip, with the whole of it inside.
        let mut inside = Vec::new();
        MultiGzDecoder::new(File::open(&file).unwrap()).read_to_end(&mut inside).unwrap();
        assert!(inside.starts_with(b"SQLite format 3\0"));
        assert!(fs::metadata(&file).unwrap().len() < inside.len() as u64);

        let was = texts(&s);
        add(&mut s, "copied since");
        let restored = restore(&file, dir.path(), 500).unwrap();
        assert_eq!(restored, Restored { path: dir.path().join("Clips of today.db"), clips: 3 });
        let back = Store::open_chosen(&restored.path).unwrap();
        assert_eq!(texts(&back), was);
        drop(back);
        assert_eq!(texts(&s).len(), 4, "the history that is in use has not been touched");
        // Again: beside the one there is.
        let again = restore(&file, dir.path(), 500).unwrap();
        assert_eq!(again.path, dir.path().join("Clips of today_1.db"));
        assert!(!files(dir.path()).iter().any(|f| f.ends_with(".part")), "{:?}", files(dir.path()));
        // Over an older backup of the same name, which the file dialog has asked about.
        backup(&s, &file).unwrap();
        assert_eq!(restore(&file, dir.path(), 500).unwrap().clips, 4);
        // A backup is never taken for the history in the app's folder, whatever it is called.
        let named = backups.join("history.zdb");
        backup(&s, &named).unwrap();
        assert_eq!(restore(&named, dir.path(), 500).unwrap().path, dir.path().join("history_1.db"));
    }

    #[test]
    fn a_backup_never_replaces_a_history() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = history(dir.path());
        let other = dir.path().join("older.db");
        s.copy_to(&other).unwrap();
        // Without its ending it is one all the same.
        let named = dir.path().join("older.zdb");
        s.copy_to(&named).unwrap();
        let damaged = dir.path().join("damaged.db");
        fs::write(&damaged, [&b"SQLite format 3\0"[..], &[7; 5000]].concat()).unwrap();
        for target in [dir.path().join("history.db"), other.clone(), named, damaged, dir.path().join("history.db-wal")] {
            assert!(target.exists(), "{}", target.display());
            let before = fs::read(&target).unwrap();
            let refused = backup(&s, &target).unwrap_err().to_string();
            assert!(refused.contains("already"), "{refused}");
            assert!(fs::read(&target).unwrap() == before, "{}", target.display());
        }
        add(&mut s, "and it goes on");
        assert_eq!((texts(&s).len(), texts(&Store::open_chosen(&other).unwrap()).len()), (4, 3));
        assert!(!files(dir.path()).iter().any(|f| f.ends_with(".part")), "{:?}", files(dir.path()));
        // Anything else that the file dialog has asked about is replaced.
        let letter = dir.path().join("letter.txt");
        fs::write(&letter, "dear reader").unwrap();
        backup(&s, &letter).unwrap();
        assert_eq!(restore(&letter, dir.path(), 500).unwrap().clips, 4);
    }

    #[test]
    fn the_backups_of_earlier_versions_can_be_restored() {
        let dir = tempfile::tempdir().unwrap();
        let s = history(dir.path());
        let plain = dir.path().join("backups").join("history-20260101-120000.db");
        fs::create_dir(plain.parent().unwrap()).unwrap();
        s.backup_to(&plain).unwrap();
        let restored = restore(&plain, dir.path(), 500).unwrap();
        assert_eq!(restored, Restored { path: dir.path().join("history-20260101-120000.db"), clips: 3 });
        // A copy of a file that is in use: what is in its log comes along, and it is left alone.
        let live = restore(&dir.path().join("history.db"), dir.path(), 500).unwrap();
        assert_eq!(live, Restored { path: dir.path().join("history_1.db"), clips: 3 });
        assert_eq!(texts(&Store::open_chosen(&live.path).unwrap()), texts(&s));
    }

    #[test]
    fn a_backup_that_ditto_made_becomes_a_history() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("Ditto.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE Main(lID INTEGER PRIMARY KEY AUTOINCREMENT, lDate INTEGER, mText TEXT, lShortCut INTEGER, lDontAutoDelete INTEGER, CRC INTEGER, bIsGroup INTEGER, lParentID INTEGER,
               QuickPasteText TEXT, clipOrder REAL, clipGroupOrder REAL, globalShortCut INTEGER, lastPasteDate INTEGER, stickyClipOrder REAL, stickyClipGroupOrder REAL, MoveToGroupShortCut INTEGER, GlobalMoveToGroupShortCut INTEGER);
             CREATE TABLE Data(lID INTEGER PRIMARY KEY AUTOINCREMENT, lParentID INTEGER, strClipBoardFormat TEXT, ooData BLOB);
             CREATE TABLE Types(lID INTEGER PRIMARY KEY AUTOINCREMENT, TypeText TEXT);
             INSERT INTO Main VALUES(1, 1700000000, 'from Ditto', 0, 0, 0, 0, -1, '', 1, 1, 0, 1700000000, -2147483647, -2147483647, 0, 0);
             INSERT INTO Data VALUES(1, 1, 'CF_UNICODETEXT', x'660072006f006d00200044006900740074006f000000');",
        )
        .unwrap();
        drop(conn);
        let zdb = dir.path().join("old.zdb");
        let mut to = GzEncoder::new(File::create(&zdb).unwrap(), Compression::default());
        to.write_all(&fs::read(&db).unwrap()).unwrap();
        to.finish().unwrap();
        let restored = restore(&zdb, dir.path(), 500).unwrap();
        assert_eq!(restored, Restored { path: dir.path().join("old.db"), clips: 1 });
        assert_eq!(texts(&Store::open_chosen(&restored.path).unwrap()), ["from Ditto"]);
    }

    #[test]
    fn what_is_no_backup_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let s = history(dir.path());
        let outside = tempfile::tempdir().unwrap();
        let at = |name: &str| outside.path().join(name);
        fs::write(at("letter.zdb"), "dear reader").unwrap();
        fs::write(at("empty.zdb"), "").unwrap();
        let pack = |name: &str, bytes: &[u8]| {
            let mut to = GzEncoder::new(File::create(at(name)).unwrap(), Compression::default());
            to.write_all(bytes).unwrap();
            to.finish().unwrap();
        };
        pack("packed letter.zdb", b"dear reader, this time packed");
        backup(&s, &at("whole.zdb")).unwrap();
        let whole = fs::read(at("whole.zdb")).unwrap();
        fs::write(at("half.zdb"), &whole[..whole.len() / 2]).unwrap();
        let mut damaged = whole.clone();
        let middle = damaged.len() / 2;
        damaged[middle] ^= 0xFF;
        fs::write(at("damaged.zdb"), damaged).unwrap();
        let newer = Store::create_chosen(&at("newer.db")).unwrap();
        newer.connection().execute("UPDATE meta SET value = '9' WHERE key = 'schema_version'", []).unwrap();
        drop(newer);

        let before = files(dir.path());
        for (name, reason) in [
            ("letter.zdb", "is not a backup"), ("empty.zdb", "is not a backup"), ("packed letter.zdb", "is not a backup"), ("half.zdb", "could not be read"),
            ("damaged.zdb", ""), ("newer.db", "newer version"), ("missing.zdb", "could not be read"),
        ] {
            let e = restore(&at(name), dir.path(), 500).unwrap_err();
            assert!(e.to_string().contains(reason), "{name}: {e}");
        }
        assert_eq!(files(dir.path()), before);
        assert_eq!(texts(&s).len(), 3);
        // A place that cannot be written to: what was there is still there.
        let no_folder = at("letter.zdb").join("x.zdb");
        assert!(backup(&s, &no_folder).is_err());
    }
}
