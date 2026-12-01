//! Reading a file of exported clips.
//!
//! Such a file can come from anywhere, and an SQLite file can hold more than data: triggers,
//! views and virtual tables in the place of tables, columns that are worked out when they are
//! read, statistics SQLite looks at on its own, damage made to measure. A journal beside it can
//! make SQLite change the file, and others. Nothing of it may run here, so:
//!
//! * the file is opened read-only and as `immutable`: SQLite takes no lock, does not look at what
//!   lies beside the file and writes nothing;
//! * triggers, views, attached files and trust in what the schema says are switched off, and
//!   SQLite's own limits are set low ([`harden`]);
//! * what the database holds is looked at before anything in it is asked for: `Main` and `Data`
//!   have to be ordinary tables without computed columns ([`check_tables`]);
//! * only the few fixed statements below are run, without the indexes of the file, and an
//!   authoriser refuses whatever they do not need ([`authorised`]);
//! * the steps SQLite may take are counted, for a file that is made to keep it going;
//! * the rows are counted and their sizes added up before anything is unpacked;
//! * the data is read piece by piece and unpacked as it is read, up to the size the file states
//!   and no further. The checksum zlib puts behind it has to be right.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use flate2::read::ZlibDecoder;
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};

use crate::i18n::{Message, mark};
use crate::{Error, Result};

use super::uri::sqlite_uri;
use super::{EXPORT_VERSION, FileFormat, Limits, size_text};

/// The first bytes of every SQLite file.
const MAGIC: &[u8; 16] = b"SQLite format 3\0";
/// The tables and the columns of them that are read.
const TABLES: [(&str, &[&str]); 2] = [
    ("Main", &["lID", "lVersion", "mText"]),
    ("Data", &["lID", "lParentID", "strClipBoardFormat", "lOriginalSize", "ooData"]),
];
/// Names SQLite has for the row number, unless the table has a column of that name.
const ROW_NUMBER: [&str; 3] = ["rowid", "oid", "_rowid_"];
/// The longest description taken from the file and the longest name of a format, in bytes.
/// (Windows allows names of 255 characters, of which UTF-8 may need three bytes for each.)
const MAX_TEXT_BYTES: i64 = 1 << 20;
const MAX_NAME_BYTES: i64 = 255 * 3;
/// The steps of SQLite are counted in lots of this many.
const STEPS: i32 = 1000;
/// How much larger than what it holds a compressed format can be (zlib's `compressBound`).
const PACKED_SLACK: u64 = 1 << 20;

/// One clip of an exported file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportedClip {
    /// `mText`.
    pub description: String,
    pub formats: Vec<FileFormat>,
    /// What could not be read, for the log.
    pub problems: Vec<String>,
}

/// A row of `Main`, with the rows of `Data` that belong to it.
struct ClipRow {
    row: i64,
    id: i64,
    version: i64,
    formats: Vec<FormatRow>,
}

struct FormatRow {
    row: i64,
    id: i64,
    name: String,
    size: u64,
    packed: u64,
}

/// An open file. Iterating over it gives the clips in the order Ditto imports them: the last one
/// first, the formats of each likewise (`ORDER BY lID DESC`).
pub struct Reader {
    conn: Connection,
    limits: Limits,
    /// In the order of the file: taken from the end.
    clips: Vec<ClipRow>,
}

impl Reader {
    /// Open the file and look at what is in it. Nothing is unpacked yet.
    pub fn open(path: &Path) -> Result<Reader> {
        Reader::with_limits(path, Limits::default())
    }

    pub fn with_limits(path: &Path, limits: Limits) -> Result<Reader> {
        let conn = open(path, &limits)?;
        let clips = list(&conn, path, &limits)?;
        Ok(Reader { conn, limits, clips })
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// How many clips are left.
    pub fn len(&self) -> usize {
        self.clips.len()
    }

    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }

    fn read(&self, clip: ClipRow) -> ExportedClip {
        let mut out = ExportedClip::default();
        if clip.version != EXPORT_VERSION {
            out.problems.push(format!("a clip is in version {} of the format, which is not known", clip.version));
            return out;
        }
        if clip.formats.len() > self.limits.max_formats_per_clip {
            out.problems.push(format!("a clip with {} formats has too many", clip.formats.len()));
            return out;
        }
        out.description = self.description(clip.row);
        let mut room = self.limits.max_clip_bytes;
        for format in clip.formats {
            match self.unpack(&format, room) {
                Ok(data) => {
                    room -= data.len() as u64;
                    out.formats.push((format.name, data));
                }
                Err(problem) => out.problems.push(format!("the format {:?} was left out: {problem}", format.name)),
            }
        }
        out
    }

    fn description(&self, row: i64) -> String {
        let found = self
            .conn
            .query_row("SELECT mText FROM main.Main NOT INDEXED WHERE rowid = ?1 AND octet_length(mText) <= ?2", [row, MAX_TEXT_BYTES], |r| Ok(text(r, 0)))
            .optional();
        match found {
            Ok(text) => text.unwrap_or_default(),
            Err(e) => {
                log::info!("exported clip: the description cannot be read: {e}");
                String::new()
            }
        }
    }

    /// The data of a format, of which there is `room` for.
    fn unpack(&self, format: &FormatRow, room: u64) -> std::result::Result<Vec<u8>, String> {
        let limit = self.limits.for_format(&format.name);
        if format.name.is_empty() || format.size == 0 {
            return Err("it has no name or no data".into());
        }
        if format.size > limit || format.packed > limit.saturating_add(PACKED_SLACK) {
            return Err(format!("it is larger than {}", size_text(limit)));
        }
        if format.size > room {
            return Err("there is too much data in the clip".into());
        }
        let blob = self.conn.blob_open("main", "Data", "ooData", format.row, true).map_err(|e| e.to_string())?;
        // A value says how long it is in two places. This one is what is read.
        if u64::try_from(blob.size()).unwrap_or(u64::MAX) > limit.saturating_add(PACKED_SLACK) {
            return Err(format!("it is larger than {}", size_text(limit)));
        }
        // Room for a usual text or picture at once. What packs better than that grows on the way.
        let size = usize::try_from(format.size).map_err(|e| e.to_string())?;
        let mut data = Vec::with_capacity(size.min(format.packed.saturating_mul(8) as usize));
        ZlibDecoder::new(blob).take(format.size + 1).read_to_end(&mut data).map_err(|e| format!("it is damaged ({e})"))?;
        // Ditto unpacks into a buffer of the stated size: less is taken as it is, more is an error.
        if data.len() > size {
            return Err("it is larger than the file says".into());
        }
        Ok(data)
    }
}

impl Iterator for Reader {
    type Item = ExportedClip;

    fn next(&mut self) -> Option<ExportedClip> {
        let clip = self.clips.pop()?;
        Some(self.read(clip))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.clips.len(), Some(self.clips.len()))
    }
}

/// Whether the file is one of exported clips. Nothing in it is read but its list of tables.
pub fn is_export(path: &Path) -> bool {
    open(path, &Limits::default()).is_ok()
}

fn not_exported(path: &Path) -> Error {
    Error::Message(Message::new(mark("{file} is not a file of exported clips")).with("file", path.display()))
}

fn unreadable(path: &Path, why: impl std::fmt::Display) -> Error {
    Error::Message(Message::new(mark("{file} cannot be read: {error}")).with("file", path.display()).with("error", why))
}

/// What SQLite has to say, without the statement it says it about.
fn damaged(path: &Path, e: rusqlite::Error) -> Error {
    match e {
        rusqlite::Error::SqliteFailure(_, Some(why)) | rusqlite::Error::SqlInputError { msg: why, .. } => unreadable(path, why),
        other => unreadable(path, other),
    }
}

fn too_many(path: &Path, limits: &Limits) -> Error {
    Error::Message(Message::new(mark("{file} holds too many clips: up to {limit} can be imported at once")).with("file", path.display()).with("limit", limits.max_clips))
}

fn open(path: &Path, limits: &Limits) -> Result<Connection> {
    // Looked at without opening it, which for some kinds of file waits for somebody to write.
    let about = std::fs::metadata(path).map_err(|e| unreadable(path, e))?;
    if !about.is_file() {
        return Err(not_exported(path));
    }
    if about.len() > limits.max_file_bytes {
        return Err(Error::Message(
            Message::new(mark("{file} is too large: a file of up to {limit} can be imported")).with("file", path.display()).with("limit", size_text(limits.max_file_bytes)),
        ));
    }
    let mut start = Vec::new();
    std::fs::File::open(path).and_then(|file| file.take(MAGIC.len() as u64).read_to_end(&mut start)).map_err(|e| unreadable(path, e))?;
    if start != MAGIC {
        return Err(not_exported(path));
    }
    let uri = sqlite_uri(path, "mode=ro&immutable=1").map_err(|e| unreadable(path, e))?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE;
    let mut conn = Connection::open_with_flags(uri, flags).map_err(|e| damaged(path, e))?;
    harden(&mut conn, limits).map_err(|e| damaged(path, e))?;
    if !check_tables(&conn).map_err(|e| damaged(path, e))? {
        return Err(not_exported(path));
    }
    Ok(conn)
}

/// Switch off whatever is not needed to read two tables
/// (https://www.sqlite.org/security.html, "Untrusted SQLite Database Files").
fn harden(conn: &mut Connection, limits: &Limits) -> rusqlite::Result<()> {
    // First, so that it counts from the first statement on: that one makes SQLite read the schema.
    let (mut steps, max_steps) = (0u64, limits.max_steps);
    conn.progress_handler(
        STEPS,
        Some(move || {
            steps += STEPS as u64;
            steps > max_steps
        }),
    )?;
    for (option, on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_CREATE, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_WRITE, false),
    ] {
        conn.set_db_config(option, on)?;
    }
    for (limit, value) in [
        // Of what is read in one piece: a text, or a row of the schema. The data is not.
        (Limit::SQLITE_LIMIT_LENGTH, 4 << 20),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, 64 << 10),
        (Limit::SQLITE_LIMIT_COLUMN, 100),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, 50),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 3),
        (Limit::SQLITE_LIMIT_VDBE_OP, 10_000),
        (Limit::SQLITE_LIMIT_FUNCTION_ARG, 16),
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 50),
        (Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 16),
        (Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 1),
        (Limit::SQLITE_LIMIT_WORKER_THREADS, 0),
        (Limit::SQLITE_LIMIT_PARSER_DEPTH, 100),
        // Tables, indexes and triggers. Ditto's files have six.
        (Limit::SQLITE_LIMIT_SCHEMA, 100),
        (Limit::SQLITE_LIMIT_TRIGGER_STEPS, 100),
    ] {
        conn.set_limit(limit, value)?;
    }
    for (name, value) in [("cell_size_check", "ON"), ("mmap_size", "0"), ("temp_store", "MEMORY"), ("query_only", "ON")] {
        // Some of them answer with the new value.
        conn.pragma_update_and_check(None, name, value, |_| Ok(())).optional()?;
    }
    conn.authorizer(Some(|context: AuthContext<'_>| if authorised(&context) { Authorization::Allow } else { Authorization::Deny }))
}

/// What the statements of this file need, and nothing else. Asked for every table, column and
/// function of a statement before it is run.
fn authorised(context: &AuthContext<'_>) -> bool {
    // Nothing on behalf of a view or a trigger, and only in the file itself.
    if context.accessor.is_some() || !matches!(context.database_name, None | Some("main")) {
        return false;
    }
    match context.action {
        AuthAction::Select => true,
        AuthAction::Function { function_name } => function_name == "octet_length",
        AuthAction::Pragma { pragma_name, .. } => pragma_name == "table_xinfo",
        AuthAction::Read { table_name, column_name } => {
            let schema = matches!(table_name, "sqlite_master" | "sqlite_schema");
            // The second when nothing but the row number is asked for.
            let row_number = matches!(column_name, "ROWID" | "");
            schema
                || TABLES.iter().any(|(table, columns)| {
                    table.eq_ignore_ascii_case(table_name) && (row_number || columns.iter().any(|column| column.eq_ignore_ascii_case(column_name)))
                })
        }
        _ => false,
    }
}

/// Whether the file has the two tables with the columns that are read, as ordinary tables. The
/// list of what the database holds comes first: to ask about a view or a virtual table by name
/// is to let it do something.
fn check_tables(conn: &Connection) -> rusqlite::Result<bool> {
    let mut found = [false; TABLES.len()];
    let mut stmt = conn.prepare("SELECT type, name, rootpage, sql FROM main.sqlite_schema")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name = text(row, 1);
        let Some(index) = TABLES.iter().position(|(table, _)| table.eq_ignore_ascii_case(&name)) else { continue };
        let ordinary = text(row, 0) == "table"
            && integer(row, 2) > 1
            && text(row, 3).get(..13).is_some_and(|start| start.eq_ignore_ascii_case("CREATE TABLE "));
        if !ordinary || found[index] {
            return Ok(false);
        }
        found[index] = true;
    }
    if found.contains(&false) {
        return Ok(false);
    }
    for (table, needed) in TABLES {
        // 0: an ordinary column. The others are computed, or belong to a virtual table.
        let mut stmt = conn.prepare(&format!("PRAGMA main.table_xinfo({table})"))?;
        let columns: Vec<(String, i64)> = stmt.query_map([], |r| Ok((text(r, 1), integer(r, 6))))?.collect::<rusqlite::Result<_>>()?;
        let has = |column: &str| columns.iter().any(|(name, _)| name.eq_ignore_ascii_case(column));
        if columns.iter().any(|(_, hidden)| *hidden != 0) || ROW_NUMBER.iter().any(|name| has(name)) || !needed.iter().all(|name| has(name)) {
            return Ok(false);
        }
        // A table can be made WITHOUT ROWID, and then it has no numbers for its rows.
        if conn.prepare(&format!("SELECT rowid FROM main.{table} NOT INDEXED")).is_err() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The clips and their formats, in the order of the file.
fn list(conn: &Connection, path: &Path, limits: &Limits) -> Result<Vec<ClipRow>> {
    let failed = |e: rusqlite::Error| damaged(path, e);

    let mut clips = Vec::new();
    let mut stmt = conn.prepare("SELECT rowid, lID, lVersion FROM main.Main NOT INDEXED LIMIT ?1").map_err(failed)?;
    let mut rows = stmt.query([limits.max_clips as i64 + 1]).map_err(failed)?;
    while let Some(row) = rows.next().map_err(failed)? {
        clips.push(ClipRow { row: integer(row, 0), id: integer(row, 1), version: integer(row, 2), formats: Vec::new() });
    }
    if clips.len() > limits.max_clips {
        return Err(too_many(path, limits));
    }
    clips.sort_by_key(|clip| clip.id);
    let places: HashMap<i64, usize> = clips.iter().enumerate().map(|(place, clip)| (clip.id, place)).collect();

    let mut stmt = conn
        .prepare(
            "SELECT rowid, lID, lParentID, lOriginalSize, octet_length(ooData),
                    CASE WHEN octet_length(strClipBoardFormat) <= ?1 THEN strClipBoardFormat END
             FROM main.Data NOT INDEXED LIMIT ?2",
        )
        .map_err(failed)?;
    let mut rows = stmt.query([MAX_NAME_BYTES, limits.max_formats as i64 + 1]).map_err(failed)?;
    let (mut count, mut total) = (0usize, 0u64);
    while let Some(row) = rows.next().map_err(failed)? {
        count += 1;
        if count > limits.max_formats {
            return Err(too_many(path, limits));
        }
        // Data of a clip that is not in the file is nobody's, in Ditto as well.
        let Some(&place) = places.get(&integer(row, 2)) else { continue };
        let name = text(row, 5);
        let format = FormatRow {
            row: integer(row, 0),
            id: integer(row, 1),
            size: u64::try_from(integer(row, 3)).unwrap_or(0),
            packed: u64::try_from(integer(row, 4)).unwrap_or(0),
            name: name.split('\0').next().unwrap_or_default().to_string(),
        };
        // What is too large is left out, so it does not count.
        if format.size <= limits.for_format(&format.name) {
            total = total.saturating_add(format.size);
        }
        clips[place].formats.push(format);
    }
    if total > limits.max_total_bytes {
        return Err(Error::Message(
            Message::new(mark("{file} holds more than can be imported at once ({limit})")).with("file", path.display()).with("limit", size_text(limits.max_total_bytes)),
        ));
    }
    for clip in &mut clips {
        clip.formats.sort_by_key(|format| std::cmp::Reverse(format.id));
    }
    Ok(clips)
}

/// A value as text, whatever SQLite has it as.
fn text(row: &Row<'_>, index: usize) -> String {
    match row.get_ref(index) {
        Ok(ValueRef::Text(text) | ValueRef::Blob(text)) => String::from_utf8_lossy(text).into_owned(),
        Ok(ValueRef::Integer(number)) => number.to_string(),
        Ok(ValueRef::Real(number)) => number.to_string(),
        Ok(ValueRef::Null) | Err(_) => String::new(),
    }
}

/// A value as a number, as SQLite would give it: 0 for what is not one.
fn integer(row: &Row<'_>, index: usize) -> i64 {
    match row.get_ref(index) {
        Ok(ValueRef::Integer(number)) => number,
        Ok(ValueRef::Real(number)) => number as i64,
        Ok(ValueRef::Text(text)) => std::str::from_utf8(text).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0),
        Ok(ValueRef::Blob(_) | ValueRef::Null) | Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with more in it than is asked for, opened the way files are opened here.
    fn opened(dir: &Path) -> Connection {
        let path = dir.join("clips.dto");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE Main(lID INTEGER PRIMARY KEY, lVersion INTEGER, mText TEXT, more TEXT);
                 CREATE TABLE Data(lID INTEGER PRIMARY KEY, lParentID INTEGER, strClipBoardFormat TEXT, lOriginalSize INTEGER, ooData BLOB);
                 CREATE TABLE other(x);
                 CREATE VIEW v AS SELECT mText FROM Main;
                 CREATE VIRTUAL TABLE f USING fts5(x);
                 INSERT INTO Main VALUES(1, 1, 'one', 'more')",
            )
            .unwrap();
        open(&path, &Limits::default()).unwrap()
    }

    #[test]
    fn statements_that_are_not_needed_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let conn = opened(dir.path());
        for allowed in [
            "SELECT rowid, lID, lVersion, mText FROM main.Main NOT INDEXED",
            "SELECT octet_length(ooData) FROM Data",
            "SELECT name, sql FROM sqlite_schema",
            "PRAGMA table_xinfo(Main)",
        ] {
            assert!(conn.prepare(allowed).is_ok(), "{allowed}");
        }
        for refused in [
            "SELECT more FROM Main",
            "SELECT * FROM Main",
            "SELECT x FROM other",
            "SELECT mText FROM v",
            "SELECT x FROM f",
            "SELECT randomblob(10)",
            "SELECT length(mText) FROM Main",
            "SELECT count(*) FROM Main",
            "SELECT load_extension('evil')",
            "SELECT * FROM pragma_table_list",
            "SELECT * FROM json_each('[1]')",
            "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x FROM n",
            "PRAGMA table_list",
            "PRAGMA writable_schema = ON",
            "PRAGMA journal_mode = DELETE",
            "PRAGMA integrity_check",
            "ATTACH ':memory:' AS more",
            "INSERT INTO Main VALUES(2, 1, 'two', '')",
            "UPDATE Main SET mText = 'two'",
            "DELETE FROM Main",
            "CREATE TEMP TABLE t(x)",
            "CREATE TEMP VIEW w AS SELECT 1",
            "ANALYZE",
            "REINDEX",
            "BEGIN",
        ] {
            assert!(conn.prepare(refused).is_err(), "{refused}");
        }
        // Found out when it runs.
        let copy = dir.path().join("copy.dto");
        assert!(conn.execute("VACUUM INTO ?1", [copy.to_str().unwrap()]).is_err());
        assert!(!copy.exists());
    }

    #[test]
    fn what_is_not_needed_is_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        let conn = opened(dir.path());
        assert!(conn.db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE).unwrap());
        for off in [
            DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA,
            DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER,
            DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW,
            DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_CREATE,
            DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_WRITE,
            DbConfig::SQLITE_DBCONFIG_WRITABLE_SCHEMA,
        ] {
            assert!(!conn.db_config(off).unwrap(), "{off:?}");
        }
        assert_eq!(conn.limit(Limit::SQLITE_LIMIT_ATTACHED).unwrap(), 0);
        assert_eq!(conn.limit(Limit::SQLITE_LIMIT_SCHEMA).unwrap(), 100);
        assert!(conn.is_readonly(rusqlite::MAIN_DB).unwrap());
    }

    /// More than one thing keeps a view from being worked out: here the look at the list of
    /// tables is left out.
    #[test]
    fn a_view_is_refused_by_sqlite_as_well() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clips.dto");
        Connection::open(&path).unwrap().execute_batch("CREATE VIEW Main AS SELECT 1 AS lID, 1 AS lVersion, 'x' AS mText").unwrap();
        let mut conn = Connection::open(&path).unwrap();
        assert!(conn.prepare("SELECT lID FROM Main").is_ok());
        harden(&mut conn, &Limits::default()).unwrap();
        assert!(conn.prepare("SELECT lID FROM Main").is_err());
        assert!(!check_tables(&conn).unwrap());
    }
}
