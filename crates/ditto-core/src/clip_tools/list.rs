//! What is remembered about the list of clips from one time to the next. Ditto keeps it among its
//! options; here it is in the history, beside the clips and groups it is about.

use rusqlite::{OptionalExtension, params};

use super::{add_past_search, usable_past_searches};
use crate::Result;
use crate::store::{ListScope, Store};

/// Ditto: `LastGroupToggle`.
const LAST_GROUP: &str = "last_group_toggle";
/// Ditto: `PastSearchXml`.
const PAST_SEARCHES: &str = "past_searches";
/// Ditto: `DragId`.
const DRAG_NUMBER: &str = "drag_number";

impl Store {
    fn kept(&self, key: &str) -> Result<Option<String>> {
        Ok(self.connection().query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| row.get(0)).optional()?)
    }

    fn keep(&self, key: &str, value: &str) -> Result<()> {
        self.connection().execute("INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
        Ok(())
    }

    /// Where "Toggle Last Group Toggle" leads: out of a group to the main list, and from there back
    /// into that group (Ditto: `CQPasteWnd::OnToggleLastGroupToggle`). Nowhere if there is no such
    /// group, or not any more.
    pub fn toggle_last_group(&mut self, here: ListScope) -> Result<Option<ListScope>> {
        if let ListScope::Group(id) = here {
            self.keep(LAST_GROUP, &id.to_string())?;
            return Ok(Some(ListScope::Main));
        }
        let last: Option<i64> = self.kept(LAST_GROUP)?.and_then(|id| id.parse().ok());
        let found = last.map(|id| self.connection().query_row("SELECT id FROM groups WHERE id = ?1", [id], |row| row.get(0)).optional()).transpose()?;
        Ok(found.flatten().map(ListScope::Group))
    }

    /// Where a clip is in a list, counted from its top, if it is in it (Ditto: the rank that
    /// `CQPasteWnd::OnMenuGoToEntry` asks for). The order is that of [`Store::list`].
    pub fn position(&self, id: i64, scope: ListScope, include_grouped: bool) -> Result<Option<usize>> {
        let (order, within, group) = match scope {
            ListScope::Main if include_grouped => ("sticky_order DESC, clip_order DESC", "?2 IS NULL", None),
            ListScope::Main => ("sticky_order DESC, clip_order DESC", "?2 IS NULL AND group_id IS NULL", None),
            ListScope::Group(group) => ("group_sticky_order DESC, group_order DESC", "group_id = ?2", Some(group)),
        };
        let sql = format!("SELECT at FROM (SELECT id, ROW_NUMBER() OVER (ORDER BY {order}) - 1 AS at FROM clips WHERE {within}) WHERE id = ?1");
        let at: Option<i64> = self.connection().query_row(&sql, params![id, group], |row| row.get(0)).optional()?;
        Ok(at.and_then(|at| usize::try_from(at).ok()))
    }

    /// The past searches, the last one at the end.
    pub fn past_searches(&self) -> Result<Vec<String>> {
        let kept = self.kept(PAST_SEARCHES)?.and_then(|list| serde_json::from_str(&list).ok());
        Ok(usable_past_searches(kept.unwrap_or_default()))
    }

    /// Remember a search. Returns them all.
    pub fn remember_search(&mut self, text: &str) -> Result<Vec<String>> {
        let mut searches = self.past_searches()?;
        let before = searches.clone();
        add_past_search(&mut searches, text);
        if searches != before {
            self.keep(PAST_SEARCHES, &serde_json::to_string(&searches)?)?;
        }
        Ok(searches)
    }

    /// Ditto's "Clear List".
    pub fn forget_searches(&mut self) -> Result<()> {
        self.keep(PAST_SEARCHES, "[]")
    }

    /// The number of the next file that is made for a drag.
    pub fn drag_number(&self) -> Result<u32> {
        Ok(self.kept(DRAG_NUMBER)?.and_then(|number| number.parse().ok()).filter(|&number| number > 0).unwrap_or(1))
    }

    pub fn set_drag_number(&mut self, number: u32) -> Result<()> {
        self.keep(DRAG_NUMBER, &number.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClipContent;
    use crate::search::{CompiledSearch, SearchMode, SearchSpec};
    use crate::store::{AddOptions, ListQuery, StickyOp};

    #[test]
    fn a_clip_is_found_where_the_list_has_it() {
        let mut s = store();
        let work = s.create_group("Work", None).unwrap();
        let ids: Vec<i64> = (0..6).map(|i| s.add_clip(&ClipContent::from_text(format!("clip {i}")), &AddOptions::default()).unwrap().id()).collect();
        s.move_to_group(&[ids[1], ids[4]], Some(work)).unwrap();
        s.set_sticky(ids[2], StickyOp::Top, ListScope::Main).unwrap();
        s.set_sticky(ids[5], StickyOp::Last, ListScope::Main).unwrap();
        s.set_sticky(ids[1], StickyOp::Top, ListScope::Group(work)).unwrap();
        for (scope, include_grouped) in [(ListScope::Main, false), (ListScope::Main, true), (ListScope::Group(work), false)] {
            let listed: Vec<i64> = s.list(&ListQuery { scope, include_grouped, limit: 50, ..Default::default() }).unwrap().items.iter().map(|c| c.id).collect();
            for &id in &ids {
                assert_eq!(s.position(id, scope, include_grouped).unwrap(), listed.iter().position(|&other| other == id), "{id} in {scope:?}");
            }
        }
        assert_eq!(s.position(99, ListScope::Main, true).unwrap(), None);
        assert_eq!(s.position(ids[0], ListScope::Group(99), true).unwrap(), None);
    }

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn the_last_group_is_left_and_entered_again() {
        let mut s = store();
        assert_eq!(s.toggle_last_group(ListScope::Main).unwrap(), None, "there has been none");
        let (work, other) = (s.create_group("Work", None).unwrap(), s.create_group("Other", None).unwrap());
        assert_eq!(s.toggle_last_group(ListScope::Group(work)).unwrap(), Some(ListScope::Main));
        assert_eq!(s.toggle_last_group(ListScope::Main).unwrap(), Some(ListScope::Group(work)));
        assert_eq!(s.toggle_last_group(ListScope::Group(other)).unwrap(), Some(ListScope::Main));
        assert_eq!(s.toggle_last_group(ListScope::Main).unwrap(), Some(ListScope::Group(other)));
        s.delete_group(other, false).unwrap();
        assert_eq!(s.toggle_last_group(ListScope::Main).unwrap(), None);
    }

    #[test]
    fn past_searches_are_kept() {
        let mut s = store();
        assert!(s.past_searches().unwrap().is_empty());
        s.remember_search("one").unwrap();
        assert_eq!(s.remember_search("two").unwrap(), ["one", "two"]);
        assert_eq!(s.remember_search("").unwrap(), ["one", "two"]);
        assert_eq!(s.remember_search("one").unwrap(), ["two", "one"]);
        assert_eq!(s.past_searches().unwrap(), ["two", "one"]);
        s.forget_searches().unwrap();
        assert!(s.past_searches().unwrap().is_empty());
        for damaged in ["", "x", "{}", "[1]", "null"] {
            s.keep(PAST_SEARCHES, damaged).unwrap();
            assert!(s.past_searches().unwrap().is_empty(), "{damaged}");
        }
    }

    #[test]
    fn the_files_of_drags_are_numbered_on() {
        let mut s = store();
        assert_eq!(s.drag_number().unwrap(), 1);
        s.set_drag_number(12).unwrap();
        assert_eq!(s.drag_number().unwrap(), 12);
        for damaged in ["", "x", "0", "-3"] {
            s.keep(DRAG_NUMBER, damaged).unwrap();
            assert_eq!(s.drag_number().unwrap(), 1, "{damaged}");
        }
    }

    #[test]
    fn starred_clips_are_those_that_are_never_deleted_of_every_group() {
        let mut s = store();
        let ids: Vec<i64> = ["alpha", "beta", "gamma", "delta"].iter().map(|t| s.add_clip(&ClipContent::from_text(*t), &AddOptions::default()).unwrap().id()).collect();
        let group = s.create_group("Work", None).unwrap();
        s.move_to_group(&[ids[1], ids[2]], Some(group)).unwrap();
        for id in [ids[0], ids[1], ids[3]] {
            s.set_never_auto_delete(id, true).unwrap();
        }
        let listed = |s: &Store, q: &ListQuery<'_>| -> Vec<i64> { s.list(q).unwrap().items.iter().map(|clip| clip.id).collect() };
        let starred = ListQuery { starred: true, limit: 10, ..Default::default() };
        assert_eq!(listed(&s, &starred), [ids[3], ids[1], ids[0]]);
        // Whichever list is open, and whether or not the main list shows what is in groups.
        assert_eq!(listed(&s, &ListQuery { scope: ListScope::Group(group), include_grouped: true, ..starred }), [ids[3], ids[1], ids[0]]);
        // Sticky clips of the main list are on top there too.
        s.set_sticky(ids[0], StickyOp::Top, ListScope::Main).unwrap();
        assert_eq!(listed(&s, &starred), [ids[0], ids[3], ids[1]]);
        assert_eq!(listed(&s, &ListQuery { offset: 1, limit: 1, ..starred }), [ids[3]]);
        // A search looks among them.
        let search = CompiledSearch::compile(&SearchSpec { query: "ta".into(), mode: SearchMode::Contains, ..Default::default() }).unwrap().unwrap();
        assert_eq!(listed(&s, &ListQuery { search: Some(&search), ..starred }), [ids[3], ids[1]]);
    }
}
