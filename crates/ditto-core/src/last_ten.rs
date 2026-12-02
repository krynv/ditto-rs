//! "Use currently selected group in Ditto's UI for last ten copies" (Ditto: Options → Keyboard). With
//! it the global hot keys of the paste positions take their clips from the group that the quick-paste
//! window has open, in the order of that group and not from the main list (Ditto:
//! `CMainFrame::DoFirstTenPositionsPaste`).

use serde::{Deserialize, Serialize};

/// The `last_ten` field of [`crate::Settings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastTenSettings {
    /// Ditto `UseUISelectedGroupForLastTenCopies` = FALSE.
    pub use_ui_group: bool,
}

/// The group that the quick-paste window has open (`None`: the main list), while it can be seen and
/// once it has been hidden. Ditto keeps one (`theApp.m_GroupID`). When it hides the window it
/// takes that back to the top level ("Revert to top level group on close") or to the group the
/// window was in before a group's hot key or the program in front opened another for the moment
/// (`CQPasteWnd::HideQPasteWindow`). Ditto-RS does that when the window opens next, so its page says
/// both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WindowGroup {
    pub shown: Option<i64>,
    pub hidden: Option<i64>,
}

impl LastTenSettings {
    /// The group whose clips the paste positions take, `None` for the main list. A group that has
    /// been deleted is not open any more: the window goes back to the main list.
    pub fn group(self, window: WindowGroup, visible: bool, exists: impl Fn(i64) -> bool) -> Option<i64> {
        if !self.use_ui_group {
            return None;
        }
        let open = if visible { window.shown } else { window.hidden };
        open.filter(|&group| exists(group))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn it_is_off_as_in_ditto_and_kept_in_the_settings() {
        let fresh = Settings::default();
        assert!(!fresh.last_ten.use_ui_group);
        let older: Settings = serde_json::from_str(r#"{"max_entries": 7}"#).unwrap();
        assert_eq!(older.last_ten, LastTenSettings::default());
        let on: Settings = serde_json::from_str(r#"{"last_ten": {"use_ui_group": true}}"#).unwrap();
        assert!(on.last_ten.use_ui_group);
        assert_eq!(serde_json::from_str::<Settings>(&serde_json::to_string(&on).unwrap()).unwrap().last_ten, on.last_ten);
    }

    #[test]
    fn the_group_of_the_window_while_it_is_seen_and_after() {
        let on = LastTenSettings { use_ui_group: true };
        let window = WindowGroup { shown: Some(7), hidden: Some(3) };
        let all = |_| true;
        // Off, the main list whatever the window shows.
        assert_eq!(LastTenSettings::default().group(window, true, all), None);
        assert_eq!(LastTenSettings::default().group(window, false, all), None);
        assert_eq!(on.group(window, true, all), Some(7));
        assert_eq!(on.group(window, false, all), Some(3));
        assert_eq!(on.group(WindowGroup { shown: Some(7), hidden: None }, false, all), None);
        assert_eq!(on.group(WindowGroup::default(), true, all), None);
        // A group that is gone is not open.
        assert_eq!(on.group(window, true, |group| group != 7), None);
        assert_eq!(on.group(window, false, |group| group != 7), Some(3));
    }

    /// What the hot keys do with the group (app/src/hotkeys.rs): its clips in its order and a paste
    /// that moves the clip up in that order, not in the main list's.
    #[cfg(feature = "store")]
    #[test]
    fn the_positions_of_a_group_are_in_its_order_and_a_paste_from_it_stays_in_it() {
        use crate::model::ClipContent;
        use crate::store::{AddOptions, ListScope, StickyOp, Store};
        let mut store = Store::open_in_memory().unwrap();
        let mut add = |text: &str| store.add_clip(&ClipContent::from_text(text), &AddOptions::default()).unwrap().id();
        let (a, b, c, d) = (add("a"), add("b"), add("c"), add("d"));
        let group = store.create_group("Work", None).unwrap();
        store.move_to_group(&[b, d], Some(group)).unwrap();
        let at = |store: &Store, scope| [0, 1, 2, 3].map(|position| store.clip_at(scope, true, position).unwrap());
        let main = ListScope::Main;
        let work = ListScope::Group(group);
        assert_eq!(at(&store, main), [Some(d), Some(c), Some(b), Some(a)]);
        assert_eq!(at(&store, work), [Some(d), Some(b), None, None]);
        // Pasted from the group, it goes to the top of the group; the main list stays as it was
        // (Ditto: m_pastedFromGroup).
        store.mark_pasted(&[b], true, true).unwrap();
        assert_eq!(at(&store, work), [Some(b), Some(d), None, None]);
        assert_eq!(at(&store, main), [Some(d), Some(c), Some(b), Some(a)]);
        // Pasted from the main list, the other way round.
        store.mark_pasted(&[d], true, false).unwrap();
        assert_eq!(at(&store, main)[0], Some(d));
        store.mark_pasted(&[a], true, false).unwrap();
        assert_eq!(at(&store, main), [Some(a), Some(d), Some(c), Some(b)]);
        assert_eq!(at(&store, work), [Some(b), Some(d), None, None]);
        // A clip that is sticky in the group stays first there.
        store.set_sticky(d, StickyOp::Top, work).unwrap();
        store.mark_pasted(&[b], true, true).unwrap();
        assert_eq!(at(&store, work), [Some(d), Some(b), None, None]);
    }
}
