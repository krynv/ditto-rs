//! The trip odometer (Ditto: Options → Stats, "Trip Odometer"): copies and pastes since it was last
//! reset. The history counts them beside the copies and pastes of all time (`store::bump_counter`),
//! in its table `meta`, and starts with the first one after a reset.

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::store::Store;
use crate::{Result, now_ms};

const COPIES: &str = "trip_copies";
const PASTES: &str = "trip_pastes";
const SINCE: &str = "trip_since";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Trip {
    pub copies: i64,
    pub pastes: i64,
    /// When the first of them was, in milliseconds since the Unix epoch. `None`: there has been none.
    pub since: Option<i64>,
}

/// Count what `key` counts for all time as well (Ditto: `SetTripCopyCount`, `SetTripPasteCount`).
pub(crate) fn bump_trip(conn: &Connection, key: &str) -> Result<()> {
    let trip = match key {
        "total_copies" => COPIES,
        "total_pastes" => PASTES,
        _ => return Ok(()),
    };
    conn.execute("INSERT OR IGNORE INTO meta(key, value) VALUES (?1, ?2)", [SINCE, &now_ms().to_string()])?;
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, '1')
         ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT)",
        [trip],
    )?;
    Ok(())
}

impl Store {
    pub fn trip(&self) -> Result<Trip> {
        let read = |key: &str| -> Result<Option<i64>> {
            let value = self.connection().query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get::<_, String>(0)).optional()?;
            Ok(value.and_then(|v| v.parse().ok()))
        };
        Ok(Trip { copies: read(COPIES)?.unwrap_or(0), pastes: read(PASTES)?.unwrap_or(0), since: read(SINCE)? })
    }

    /// Ditto: the "Reset" button.
    pub fn reset_trip(&mut self) -> Result<()> {
        self.connection().execute("DELETE FROM meta WHERE key IN (?1, ?2, ?3)", [COPIES, PASTES, SINCE])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClipContent;
    use crate::store::AddOptions;

    fn copy(s: &mut Store, text: &str, counts: bool) -> i64 {
        s.add_clip(&ClipContent::from_text(text), &AddOptions { count_as_copy: counts, ..Default::default() }).unwrap().id()
    }

    #[test]
    fn it_counts_beside_the_odometer_and_can_be_reset() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.trip().unwrap(), Trip::default(), "nothing has been counted, and nothing has begun");
        let before = now_ms();
        let a = copy(&mut s, "a", true);
        copy(&mut s, "b", true);
        // The same again is a copy as well, and one that is not to be counted is none.
        copy(&mut s, "a", true);
        copy(&mut s, "imported", false);
        s.mark_pasted(&[a], true, false).unwrap();
        let trip = s.trip().unwrap();
        assert_eq!((trip.copies, trip.pastes), (3, 1));
        assert!(trip.since.is_some_and(|since| (before..=now_ms()).contains(&since)));
        let all = s.stats().unwrap();
        assert_eq!((all.total_copies, all.total_pastes), (3, 1));

        s.reset_trip().unwrap();
        assert_eq!(s.trip().unwrap(), Trip::default());
        assert_eq!(s.stats().unwrap().total_copies, 3, "that of all time goes on");
        // The first thing that happens begins it again, a paste as well.
        s.mark_pasted(&[a], true, false).unwrap();
        let trip = s.trip().unwrap();
        assert_eq!((trip.copies, trip.pastes, trip.since.is_some()), (0, 1, true));
    }

    #[test]
    fn it_begins_where_an_earlier_version_had_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.db");
        {
            let mut s = Store::open(&path).unwrap();
            copy(&mut s, "a", true);
            s.connection().execute("DELETE FROM meta WHERE key LIKE 'trip%'", []).unwrap();
        }
        let mut s = Store::open(&path).unwrap();
        assert_eq!((s.trip().unwrap(), s.stats().unwrap().total_copies), (Trip::default(), 1));
        copy(&mut s, "b", true);
        assert_eq!((s.trip().unwrap().copies, s.stats().unwrap().total_copies), (1, 2));
        // What is not a number counts as none.
        s.connection().execute("UPDATE meta SET value = 'x' WHERE key = 'trip_since'", []).unwrap();
        assert_eq!(s.trip().unwrap().since, None);
    }
}
