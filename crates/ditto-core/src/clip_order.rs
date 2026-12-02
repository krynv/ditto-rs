//! "Reset Clip Order" (Ditto: the button of that name in its Advanced options,
//! `CAdvGeneral::OnBnClickedButtonCopyScripts2`). Every move to the top, up, down or to the end
//! gives a clip a new order number, so over time the numbers grow, leave gaps and go below zero.
//! This numbers the clips 1 to n again in the order they are in, so nothing that is shown moves.

use rusqlite::params;

use crate::Result;
use crate::store::Store;

impl Store {
    /// Number the clips of the main list (`None`, Ditto's "-No Group-": every clip, those in
    /// groups too) or of one group 1 to n, the top of the list being n (Ditto: `ROW_NUMBER() OVER
    /// (ORDER BY clipOrder ASC)`; `clipGroupOrder` for the clips of a group). The order of the
    /// sticky clips is a number of its own and stays as it is. So does the order of the clips of
    /// other groups. Returns how many clips were numbered.
    pub fn reset_clip_order(&mut self, group: Option<i64>) -> Result<usize> {
        // Clips with the same number are listed in the order they were saved in: the one saved
        // first is the higher of them. They keep that place.
        let numbered = match group {
            None => self.connection().execute(
                "UPDATE clips SET clip_order = ranked.place
                 FROM (SELECT id, ROW_NUMBER() OVER (ORDER BY clip_order, id DESC) AS place FROM clips) AS ranked
                 WHERE clips.id = ranked.id",
                [],
            )?,
            Some(group) => self.connection().execute(
                "UPDATE clips SET group_order = ranked.place
                 FROM (SELECT id, ROW_NUMBER() OVER (ORDER BY group_order, id DESC) AS place FROM clips WHERE group_id = ?1) AS ranked
                 WHERE clips.id = ranked.id",
                params![group],
            )?,
        };
        Ok(numbered)
    }
}

#[cfg(test)]
mod tests {
    use crate::model::ClipContent;
    use crate::store::{AddOptions, ListQuery, ListScope, OrderOp, StickyOp, Store};

    fn add(s: &mut Store, text: &str) -> i64 {
        s.add_clip(&ClipContent::from_text(text), &AddOptions::default()).unwrap().id()
    }

    /// A list as the quick-paste window reads it.
    fn shown(s: &Store, scope: ListScope, include_grouped: bool) -> Vec<i64> {
        s.list(&ListQuery { scope, include_grouped, limit: 1000, ..Default::default() }).unwrap().items.iter().map(|c| c.id).collect()
    }

    /// Every list there is to see: the main list with and without the clips in groups, each group
    /// and the starred clips.
    fn everything_shown(s: &Store) -> Vec<Vec<i64>> {
        let mut lists = vec![shown(s, ListScope::Main, true), shown(s, ListScope::Main, false)];
        lists.extend(s.groups().unwrap().iter().map(|g| shown(s, ListScope::Group(g.id), false)));
        lists.push(s.list(&ListQuery { starred: true, limit: 1000, ..Default::default() }).unwrap().items.iter().map(|c| c.id).collect());
        lists
    }

    /// A column of every clip, by id.
    fn column(s: &Store, name: &str) -> Vec<(i64, Option<f64>)> {
        let mut stmt = s.connection().prepare(&format!("SELECT id, {name} FROM clips ORDER BY id")).unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    /// The clips of a list from the top down with their numbers in `name`.
    fn numbers(s: &Store, ids: &[i64], name: &str) -> Vec<f64> {
        let all = column(s, name);
        ids.iter().map(|id| all.iter().find(|(i, _)| i == id).and_then(|(_, n)| *n).unwrap()).collect()
    }

    /// A history whose numbers have been moved about: to the top and the end, up and down, sticky,
    /// into groups and out. One clip is "never auto delete".
    fn used_history() -> (Store, i64, i64) {
        let mut s = Store::open_in_memory().unwrap();
        let ids: Vec<i64> = (0..8).map(|i| add(&mut s, &format!("clip {i}"))).collect();
        let (work, home) = (s.create_group("Work", None).unwrap(), s.create_group("Home", None).unwrap());
        s.move_to_group(&[ids[1], ids[2], ids[3]], Some(work)).unwrap();
        s.move_to_group(&[ids[4]], Some(home)).unwrap();
        s.move_clip(ids[0], OrderOp::Last, ListScope::Main, false).unwrap();
        s.move_clip(ids[5], OrderOp::Top, ListScope::Main, true).unwrap();
        s.move_clip(ids[6], OrderOp::Down, ListScope::Main, true).unwrap();
        s.move_clip(ids[1], OrderOp::Top, ListScope::Group(work), false).unwrap();
        s.move_clip(ids[3], OrderOp::Last, ListScope::Group(work), false).unwrap();
        s.set_sticky(ids[7], StickyOp::Last, ListScope::Main).unwrap();
        s.set_sticky(ids[0], StickyOp::Top, ListScope::Main).unwrap();
        s.set_sticky(ids[2], StickyOp::Top, ListScope::Group(work)).unwrap();
        s.set_never_auto_delete(ids[6], true).unwrap();
        (s, work, home)
    }

    #[test]
    fn the_main_list_is_numbered_from_1_without_anything_moving() {
        let (mut s, _, _) = used_history();
        let before = everything_shown(&s);
        let (sticky, group_orders, group_sticky) = (column(&s, "sticky_order"), column(&s, "group_order"), column(&s, "group_sticky_order"));

        assert_eq!(s.reset_clip_order(None).unwrap(), 8, "every clip, those in groups too");
        assert_eq!(everything_shown(&s), before);
        // From the bottom of the whole list up: 1 to 8, whether they are sticky or not.
        let mut all = column(&s, "clip_order").into_iter().map(|(_, n)| n.unwrap()).collect::<Vec<_>>();
        all.sort_by(f64::total_cmp);
        assert_eq!(all, (1..=8).map(f64::from).collect::<Vec<_>>());
        let main = shown(&s, ListScope::Main, true);
        let unstuck: Vec<i64> = main.iter().copied().filter(|id| !s.summary(*id).unwrap().sticky).collect();
        let numbers_of_unstuck = numbers(&s, &unstuck, "clip_order");
        assert!(numbers_of_unstuck.windows(2).all(|w| w[0] > w[1]), "{numbers_of_unstuck:?}");
        // Nothing else is touched: sticky clips, the groups' own order.
        assert_eq!((column(&s, "sticky_order"), column(&s, "group_order"), column(&s, "group_sticky_order")), (sticky, group_orders, group_sticky));
    }

    #[test]
    fn a_group_is_numbered_from_1_and_the_rest_is_left_alone() {
        let (mut s, work, home) = used_history();
        let before = everything_shown(&s);
        let (clip_orders, sticky, group_sticky) = (column(&s, "clip_order"), column(&s, "sticky_order"), column(&s, "group_sticky_order"));
        let home_before = numbers(&s, &shown(&s, ListScope::Group(home), false), "group_order");

        assert_eq!(s.reset_clip_order(Some(work)).unwrap(), 3);
        assert_eq!(everything_shown(&s), before);
        let in_work = shown(&s, ListScope::Group(work), false);
        // The sticky one first, then the others from the top down.
        assert_eq!(in_work.len(), 3);
        assert!(s.summary(in_work[0]).unwrap().group_sticky);
        let mut work_numbers = numbers(&s, &in_work, "group_order");
        work_numbers.sort_by(f64::total_cmp);
        assert_eq!(work_numbers, vec![1.0, 2.0, 3.0]);
        assert_eq!(numbers(&s, &in_work[1..], "group_order"), vec![3.0, 1.0], "the top above the end");
        assert_eq!(numbers(&s, &shown(&s, ListScope::Group(home), false), "group_order"), home_before);
        assert_eq!((column(&s, "clip_order"), column(&s, "sticky_order"), column(&s, "group_sticky_order")), (clip_orders, sticky, group_sticky));
        // A group that is not there any more: nothing to number.
        assert_eq!(s.reset_clip_order(Some(work + home + 100)).unwrap(), 0);
    }

    #[test]
    fn clips_with_the_same_number_keep_their_places() {
        let mut s = Store::open_in_memory().unwrap();
        let ids: Vec<i64> = (0..6).map(|i| add(&mut s, &format!("clip {i}"))).collect();
        let work = s.create_group("Work", None).unwrap();
        s.move_to_group(&ids[3..], Some(work)).unwrap();
        // As a Ditto database can bring them. Two moves within lists of different clips can as well.
        s.connection().execute("UPDATE clips SET clip_order = 7.5 WHERE id IN (?1, ?2, ?3)", [ids[0], ids[2], ids[4]]).unwrap();
        s.connection().execute("UPDATE clips SET group_order = -3 WHERE group_id = ?1", [work]).unwrap();
        let before = everything_shown(&s);

        s.reset_clip_order(None).unwrap();
        s.reset_clip_order(Some(work)).unwrap();
        assert_eq!(everything_shown(&s), before);
        // And none of them have the same number any more.
        let main = shown(&s, ListScope::Main, true);
        assert_eq!(numbers(&s, &main, "clip_order"), vec![6.0, 5.0, 4.0, 3.0, 2.0, 1.0]);
        assert_eq!(numbers(&s, &shown(&s, ListScope::Group(work), false), "group_order"), vec![3.0, 2.0, 1.0]);
    }

    #[test]
    fn new_clips_still_go_on_top() {
        let (mut s, work, _) = used_history();
        s.reset_clip_order(None).unwrap();
        s.reset_clip_order(Some(work)).unwrap();
        let new = add(&mut s, "new");
        let main = shown(&s, ListScope::Main, true);
        // Below the sticky clips, above all the others.
        let first_unstuck = main.iter().position(|id| !s.summary(*id).unwrap().sticky).unwrap();
        assert_eq!(main[first_unstuck], new);
        assert_eq!(numbers(&s, &[new], "clip_order"), vec![9.0]);
        s.move_to_group(&[new], Some(work)).unwrap();
        assert_eq!(numbers(&s, &[new], "group_order"), vec![4.0]);
        assert_eq!(shown(&s, ListScope::Group(work), false)[1], new, "below the sticky clip of the group");
    }
}
