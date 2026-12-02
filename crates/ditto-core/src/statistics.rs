//! What Ditto's Stats page (Options → Stats) reads from the history and does to it: what is saved,
//! "Remove All" and the trip odometer.
//!
//! The trip odometer counts copies and pastes since it was last reset. The history counts them
//! beside the copies and pastes of all time (`store::bump_counter`), in its table `meta`, and starts
//! with the first one after a reset.

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::store::Store;
use crate::{Result, now_ms};

const COPIES: &str = "trip_copies";
const PASTES: &str = "trip_pastes";
const SINCE: &str = "trip_since";

/// What is saved, counted as Ditto's Stats page counts it (`COptionsStats::OnInitDialog`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Saved {
    /// "Saved Copies": the rows of Ditto's `Main`, which holds the groups as well as the clips.
    pub copies: i64,
    /// "Saved Copy Data": the rows of its `Data`, one for each format a clip is kept in.
    pub copy_data: i64,
}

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

    pub fn saved(&self) -> Result<Saved> {
        let count = |table: &str| -> Result<i64> { Ok(self.connection().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?) };
        Ok(Saved { copies: count("clips")? + count("groups")?, copy_data: count("clip_data")? })
    }

    /// Ditto's "Remove All" (`DeleteAllIDs`): every clip and every group. What belongs to them goes
    /// with them: their data, the copy buffers that hold them and the hot keys of the groups. What
    /// has been counted stays and so do the past searches.
    ///
    /// Ditto's history gives the room back as rows go (`auto_vacuum`), so its file is small again at
    /// once; this one does so when it is compacted, which is done here.
    pub fn remove_all(&mut self) -> Result<()> {
        let tx = self.connection().unchecked_transaction()?;
        // The data first, as in Ditto: the clips and groups are then quick to go.
        tx.execute_batch("DELETE FROM clip_data; DELETE FROM clips; DELETE FROM groups;")?;
        tx.commit()?;
        if let Err(e) = self.compact() {
            log::warn!("the history could not be compacted after Remove All: {e}");
        }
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

    #[test]
    fn what_is_saved_is_counted_as_ditto_counts_it() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.saved().unwrap(), Saved::default());
        let a = copy(&mut s, "a", true);
        s.add_clip(&ClipContent::from_text("b").with(crate::formats::HTML, b"<b>b</b>".to_vec()), &AddOptions::default()).unwrap();
        let work = s.create_group("work", None).unwrap();
        s.create_group("old", Some(work)).unwrap();
        s.move_to_group(&[a], Some(work)).unwrap();
        // Two clips and two groups, which are rows of one table in Ditto; three formats of the clips.
        assert_eq!(s.saved().unwrap(), Saved { copies: 4, copy_data: 3 });
    }

    #[test]
    fn remove_all_leaves_no_clip_no_group_and_nothing_that_points_at_them() {
        use crate::hotkey_extras::GroupHotkeys;
        use crate::store::{ListScope, StickyOp};

        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("history.db")).unwrap();
        let big = "x".repeat(200_000);
        for n in 0..20 {
            copy(&mut s, &format!("{n} {big}"), true);
        }
        let kept = copy(&mut s, "never auto delete", true);
        s.set_never_auto_delete(kept, true).unwrap();
        let sticky = copy(&mut s, "sticky", true);
        s.set_sticky(sticky, StickyOp::Top, ListScope::Main).unwrap();
        let keyed = copy(&mut s, "hot key", true);
        s.set_clip_hotkey(keyed, Some("Ctrl+Alt+K"), true).unwrap();
        let work = s.create_group("work", None).unwrap();
        let inner = s.create_group("inner", Some(work)).unwrap();
        let grouped = copy(&mut s, "grouped", true);
        s.move_to_group(&[grouped], Some(inner)).unwrap();
        s.set_group_hotkeys(work, &GroupHotkeys { hotkey: Some("Ctrl+Alt+W".into()), move_hotkey: Some("Ctrl+Alt+M".into()), ..Default::default() }).unwrap();
        s.set_copy_buffer(0, keyed).unwrap();
        s.mark_pasted(&[keyed], false, false).unwrap();
        s.toggle_last_group(ListScope::Group(work)).unwrap();
        s.remember_search("hot").unwrap();
        let (counted, trip, big_file) = (s.stats().unwrap(), s.trip().unwrap(), s.stats().unwrap().db_bytes);

        s.remove_all().unwrap();
        assert_eq!(s.saved().unwrap(), Saved::default());
        assert_eq!((s.count().unwrap(), s.groups().unwrap().len()), (0, 0));
        assert!(s.stored_hotkeys().unwrap().is_empty() && s.copy_buffers().unwrap().is_empty());
        let rows = |table: &str| s.connection().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((rows("copy_buffers"), rows("group_hotkeys")), (0, 0), "nothing is left that points at a clip or a group");
        assert_eq!(s.toggle_last_group(ListScope::Main).unwrap(), None, "the last group is gone too");
        // What was counted stays and so do the past searches, as in Ditto.
        let after = s.stats().unwrap();
        assert_eq!((after.total_copies, after.total_pastes, after.since), (counted.total_copies, counted.total_pastes, counted.since));
        assert_eq!((s.trip().unwrap(), s.past_searches().unwrap()), (trip, vec!["hot".to_string()]));
        // The room the clips had is given back, as Ditto's history does.
        assert!(after.db_bytes < big_file / 10, "{} of {big_file} bytes", after.db_bytes);
        // A clip that comes now has a number none had before, so nothing that was known of those can
        // be taken for it.
        assert!(copy(&mut s, "new", true) > grouped);
        assert_eq!(s.saved().unwrap(), Saved { copies: 1, copy_data: 1 });
    }

    #[test]
    fn remove_all_of_nothing_is_nothing() {
        let mut s = Store::open_in_memory().unwrap();
        s.remove_all().unwrap();
        assert_eq!(s.saved().unwrap(), Saved::default());
    }
}
