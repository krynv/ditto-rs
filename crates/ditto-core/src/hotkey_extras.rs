//! Hot keys beside the one that opens the window (Ditto: the rest of its "Keyboard Shortcuts" page
//! and the hot keys of "Copy Properties").
//!
//! * [`HotkeyExtras`]: the second and the third activation hot key, those for "Save Current
//!   Clipboard" and "Copy And Save Current Clipboard", and the mouse clicks among the shortcuts of
//!   the window.
//! * A clip's hot key works in the window, and everywhere only if it is "available globally"
//!   (Ditto: `Main.globalShortCut`). A group has two: one opens it and one saves the selection
//!   straight into it (Ditto: `Main.MoveToGroupShortCut`), each of them in the window or everywhere.
//! * [`GroupPresses`] and [`NextCopy`]: what pressing a group's hot key means (Ditto:
//!   `CMainFrame::PasteOrShowGroup` and `CCP_MainApp::SetActiveGroupId`). They know nothing of the
//!   system and are told the time, so every path is tested.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::i18n::mark;
use crate::quick_paste_keyboard::{MAX_COMMANDS, usable_id, usable_list};

/// How long after the copy keystroke "Copy And Save Current Clipboard" saves the clipboard, in
/// milliseconds (Ditto `CopyAndSveDelay` = 1000).
pub const DEFAULT_COPY_AND_SAVE_DELAY_MS: u64 = 1000;
/// Nobody waits longer than this for a copy, and a mistyped delay is over some day.
pub const MAX_DELAY_MS: u64 = 60_000;
/// A command has at most this many shortcuts that begin with a click (as `ui/shortcuts.js`).
pub const MAX_CLICKS: usize = 2;

// ---- options ---------------------------------------------------------------------------------

/// The `hotkeys_more` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyExtras {
    /// Two more global hot keys that open the window (Ditto `DittoHotKey2`, `DittoHotKey3`, unset).
    pub activate_2: String,
    pub activate_3: String,
    /// "Save Current Clipboard" (Ditto `SaveClipboard`, unset).
    pub save_clipboard: String,
    /// "Copy And Save Current Clipboard" (Ditto `CopyAndSaveClipboard`, unset).
    pub copy_and_save_clipboard: String,
    /// "Copy and save clipboard delay (ms)".
    pub copy_and_save_delay_ms: u64,
    /// Pressed twice within this time, a group's hot key saves the selection into the group (Ditto
    /// `GroupDoubleClickTimeMS` = 500). Like the two after it, it is not shown in the options.
    pub group_double_press_ms: u64,
    /// How long a copy for a group is waited for (Ditto `SaveToGroupTimeoutMS` = 1000).
    pub save_to_group_timeout_ms: u64,
    /// Say so when a clip was saved straight into a group (Ditto `ShowMsgWndOnCopyToGroup` = TRUE).
    pub show_saved_to_group: bool,
    /// Command → its shortcuts that begin with a click of the mouse, for the commands that do not
    /// have their default ones. Those that begin with a key are in
    /// [`crate::quick_paste_keyboard::QuickPasteKeyboard::keys`]. They are kept apart because what
    /// an earlier version has saved there says nothing about clicks: a command that was given a
    /// key then would lose its double click now.
    #[serde(deserialize_with = "read_mouse")]
    pub mouse: BTreeMap<String, Vec<String>>,
}

impl Default for HotkeyExtras {
    fn default() -> Self {
        Self {
            activate_2: String::new(),
            activate_3: String::new(),
            save_clipboard: String::new(),
            copy_and_save_clipboard: String::new(),
            copy_and_save_delay_ms: DEFAULT_COPY_AND_SAVE_DELAY_MS,
            group_double_press_ms: 500,
            save_to_group_timeout_ms: 1000,
            show_saved_to_group: true,
            mouse: BTreeMap::new(),
        }
    }
}

impl HotkeyExtras {
    /// Bring a hand-edited or older settings file into shape.
    pub fn normalize(&mut self) {
        self.copy_and_save_delay_ms = self.copy_and_save_delay_ms.min(MAX_DELAY_MS);
        self.group_double_press_ms = self.group_double_press_ms.min(MAX_DELAY_MS);
        self.save_to_group_timeout_ms = self.save_to_group_timeout_ms.min(MAX_DELAY_MS);
        let mouse = std::mem::take(&mut self.mouse);
        self.mouse = mouse.into_iter().filter_map(|(id, list)| Some((usable_id(id)?, usable_list(list)?))).take(MAX_COMMANDS).collect();
    }

    /// The four hot keys, set or not, with the names they go by: Ditto's, save that the first two
    /// open Ditto-RS.
    pub fn hotkeys(&self) -> [(&'static str, &String); 4] {
        [
            (mark("Open Ditto-RS"), &self.activate_2),
            (mark("Open Ditto-RS"), &self.activate_3),
            (mark("Save Current Clipboard"), &self.save_clipboard),
            (mark("Copy And Save Current Clipboard"), &self.copy_and_save_clipboard),
        ]
    }
}

/// As the keys are read: one damaged command costs no other, and a damaged whole nothing but itself.
fn read_mouse<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let commands = value.as_object().into_iter().flatten().filter_map(|(id, list)| {
        let list = list.as_array()?.iter().take(MAX_CLICKS).map(|click| click.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?;
        Some((id.clone(), list))
    });
    Ok(commands.collect())
}

// ---- a group's hot key -----------------------------------------------------------------------

/// What a press of a group's hot key means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupPress {
    /// The first one: the window opens with the group once no second one has come
    /// ([`GroupPresses::due`], to be asked with this number).
    Wait(u64),
    /// The second one in time: the selection is saved into the group.
    Save,
}

/// The presses of the groups' hot keys (Ditto: `m_doubleClickGroupId` and the timer
/// `GROUP_DOUBLE_CLICK` of `CMainFrame`). Times are milliseconds of any clock that only goes forward.
#[derive(Debug, Default)]
pub struct GroupPresses {
    /// The group that is waited for, and since when.
    waiting: Option<(i64, u64)>,
    /// A number of its own for every wait, so that one that was called off is not taken for the next.
    turn: u64,
}

impl GroupPresses {
    pub fn press(&mut self, group: i64, now: u64, double_press_ms: u64) -> GroupPress {
        if self.waiting.is_some_and(|(waiting, since)| waiting == group && now.saturating_sub(since) < double_press_ms) {
            self.call_off();
            return GroupPress::Save;
        }
        self.waiting = Some((group, now));
        self.turn += 1;
        GroupPress::Wait(self.turn)
    }

    /// The time is up: the group to open, unless the wait was called off or the time was up so
    /// long ago that it would come as a surprise.
    pub fn due(&mut self, turn: u64, now: u64, double_press_ms: u64) -> Option<i64> {
        if turn != self.turn {
            return None;
        }
        let (group, since) = self.waiting.take()?;
        (now.saturating_sub(since) < double_press_ms + double_press_ms / 2).then_some(group)
    }

    /// Another hot key was pressed.
    pub fn call_off(&mut self) {
        self.waiting = None;
        self.turn += 1;
    }
}

/// The group that the next copy goes into (Ditto: `SetActiveGroupId`, `GetActiveGroupId`).
#[derive(Debug, Default)]
pub struct NextCopy(Option<(i64, u64)>);

impl NextCopy {
    pub fn goes_into(&mut self, group: i64, now: u64) {
        self.0 = Some((group, now));
    }

    /// A copy has been made: the group it goes into, if it came in time. It is asked once.
    pub fn take(&mut self, now: u64, timeout_ms: u64) -> Option<i64> {
        let (group, since) = self.0.take()?;
        (now.saturating_sub(since) < timeout_ms).then_some(group)
    }
}

// ---- the database ----------------------------------------------------------------------------

#[cfg(feature = "store")]
pub use stored::{GroupHotkeys, HotkeyOf, StoredHotkey, TABLE};

#[cfg(feature = "store")]
mod stored {
    use rusqlite::{Connection, OptionalExtension, params};
    use serde::{Deserialize, Serialize};

    use crate::store::Store;
    use crate::{Error, Result};

    /// The groups' hot keys. In a table of their own: an earlier version that opens the history
    /// knows nothing of it and deletes them with their group all the same.
    pub const TABLE: &str = "CREATE TABLE IF NOT EXISTS group_hotkeys (
        group_id      INTEGER PRIMARY KEY REFERENCES groups(id) ON DELETE CASCADE,
        hotkey        TEXT,
        hotkey_global INTEGER NOT NULL DEFAULT 0,
        move_hotkey   TEXT,
        move_global   INTEGER NOT NULL DEFAULT 0
    );";

    /// What a stored hot key does.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum HotkeyOf {
        /// Pastes the clip.
        Clip,
        /// Opens the group.
        Group,
        /// Saves or moves the selection into the group (Ditto: `CHotKey::MOVE_TO_GROUP`).
        MoveToGroup,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct StoredHotkey {
        pub of: HotkeyOf,
        /// The clip's or the group's.
        pub id: i64,
        pub accelerator: String,
        /// "Hotkey available globally". Otherwise it only works in the window.
        pub global: bool,
    }

    /// A group's hot keys, as "Properties" shows them.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct GroupHotkeys {
        pub hotkey: Option<String>,
        pub hotkey_global: bool,
        /// "Save/Move To Group".
        pub move_hotkey: Option<String>,
        pub move_global: bool,
    }

    fn set(hotkey: Option<&str>) -> Option<&str> {
        hotkey.map(str::trim).filter(|h| !h.is_empty())
    }

    /// A hot key that opens or pastes belongs to one clip or group.
    fn take_from_others(conn: &Connection, hotkey: &str, clip: Option<i64>, group: Option<i64>) -> Result<()> {
        conn.execute("UPDATE clips SET hotkey = NULL WHERE hotkey = ?1 AND id IS NOT ?2", params![hotkey, clip])?;
        conn.execute("UPDATE group_hotkeys SET hotkey = NULL WHERE hotkey = ?1 AND group_id IS NOT ?2", params![hotkey, group])?;
        Ok(())
    }

    impl Store {
        /// Every hot key of clips and groups, in Ditto's order: what pastes or opens first, then
        /// what moves (`CCP_MainApp::LoadGlobalClips`, `CMainTableFunctions::LoadAcceleratorKeys`).
        pub fn stored_hotkeys(&self) -> Result<Vec<StoredHotkey>> {
            let conn = self.connection();
            let mut all = Vec::new();
            let mut read = |of: HotkeyOf, sql: &str| -> Result<()> {
                let mut stmt = conn.prepare(sql)?;
                let rows = stmt.query_map([], |r| Ok(StoredHotkey { of, id: r.get(0)?, accelerator: r.get(1)?, global: r.get(2)? }))?;
                for row in rows {
                    all.push(row?);
                }
                Ok(())
            };
            read(HotkeyOf::Clip, "SELECT id, hotkey, COALESCE(hotkey_global, 1) FROM clips WHERE hotkey IS NOT NULL ORDER BY id")?;
            read(HotkeyOf::Group, "SELECT group_id, hotkey, hotkey_global FROM group_hotkeys WHERE hotkey IS NOT NULL ORDER BY group_id")?;
            read(HotkeyOf::MoveToGroup, "SELECT group_id, move_hotkey, move_global FROM group_hotkeys WHERE move_hotkey IS NOT NULL ORDER BY group_id")?;
            Ok(all)
        }

        /// Whether a clip's hot key works everywhere. One from before there was a choice does.
        pub fn clip_hotkey_is_global(&self, id: i64) -> Result<bool> {
            let found: Option<bool> = self
                .connection()
                .query_row("SELECT COALESCE(hotkey_global, 1) FROM clips WHERE id = ?1", [id], |r| r.get(0))
                .optional()?;
            found.ok_or_else(|| Error::NotFound(format!("clip {id}")))
        }

        /// Give a clip a hot key, or none. Whoever had it loses it.
        pub fn set_clip_hotkey(&mut self, id: i64, hotkey: Option<&str>, global: bool) -> Result<()> {
            let hotkey = set(hotkey);
            let conn = self.connection();
            let tx = conn.unchecked_transaction()?;
            if let Some(hotkey) = hotkey {
                take_from_others(&tx, hotkey, Some(id), None)?;
            }
            let n = tx.execute("UPDATE clips SET hotkey = ?1, hotkey_global = ?2 WHERE id = ?3", params![hotkey, global, id])?;
            if n == 0 {
                return Err(Error::NotFound(format!("clip {id}")));
            }
            tx.commit()?;
            Ok(())
        }

        pub fn group_hotkeys(&self, id: i64) -> Result<GroupHotkeys> {
            Ok(self
                .connection()
                .query_row("SELECT hotkey, hotkey_global, move_hotkey, move_global FROM group_hotkeys WHERE group_id = ?1", [id], |r| {
                    Ok(GroupHotkeys { hotkey: r.get(0)?, hotkey_global: r.get(1)?, move_hotkey: r.get(2)?, move_global: r.get(3)? })
                })
                .optional()?
                .unwrap_or_default())
        }

        /// Give a group its hot keys. Whoever had one of them loses it. (Ditto takes a "Save/Move To
        /// Group" key from the group that has the number of the other key: a slip.)
        pub fn set_group_hotkeys(&mut self, id: i64, hotkeys: &GroupHotkeys) -> Result<()> {
            let (hotkey, move_hotkey) = (set(hotkeys.hotkey.as_deref()), set(hotkeys.move_hotkey.as_deref()));
            let conn = self.connection();
            let tx = conn.unchecked_transaction()?;
            if tx.query_row("SELECT id FROM groups WHERE id = ?1", [id], |_| Ok(())).optional()?.is_none() {
                return Err(Error::NotFound(format!("group {id}")));
            }
            if let Some(hotkey) = hotkey {
                take_from_others(&tx, hotkey, None, Some(id))?;
            }
            if let Some(hotkey) = move_hotkey {
                tx.execute("UPDATE group_hotkeys SET move_hotkey = NULL WHERE move_hotkey = ?1 AND group_id <> ?2", params![hotkey, id])?;
            }
            tx.execute(
                "INSERT INTO group_hotkeys (group_id, hotkey, hotkey_global, move_hotkey, move_global) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(group_id) DO UPDATE SET hotkey = ?2, hotkey_global = ?3, move_hotkey = ?4, move_global = ?5",
                params![id, hotkey, hotkeys.hotkey_global, move_hotkey, hotkeys.move_global],
            )?;
            tx.commit()?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn nothing_is_set_to_begin_with_and_the_times_are_dittos() {
        let fresh = HotkeyExtras::default();
        assert!(fresh.hotkeys().iter().all(|(_, hotkey)| hotkey.is_empty()));
        assert_eq!((fresh.copy_and_save_delay_ms, fresh.group_double_press_ms, fresh.save_to_group_timeout_ms), (1000, 500, 1000));
        assert!(fresh.show_saved_to_group && fresh.mouse.is_empty());
        assert_eq!(Settings::default().hotkeys_more, fresh);
        // Settings of earlier versions.
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7, "hotkey_activate": "F9"}"#).unwrap();
        assert_eq!((old.hotkeys_more, old.hotkey_activate.as_str()), (fresh, "F9"));
    }

    #[test]
    fn what_was_set_is_read_back() {
        let saved = HotkeyExtras {
            activate_2: "Ctrl+F12".into(),
            copy_and_save_clipboard: "Ctrl+Shift+KeyC".into(),
            copy_and_save_delay_ms: 250,
            show_saved_to_group: false,
            mouse: [("paste_selected".to_string(), vec!["Click".to_string()]), ("edit_clip".to_string(), vec![])].into(),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = Settings { hotkeys_more: saved.clone(), ..Settings::default() };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        assert_eq!(saved.hotkeys().map(|(name, hotkey)| (name, hotkey.as_str())), [
            ("Open Ditto-RS", "Ctrl+F12"),
            ("Open Ditto-RS", ""),
            ("Save Current Clipboard", ""),
            ("Copy And Save Current Clipboard", "Ctrl+Shift+KeyC"),
        ]);
    }

    #[test]
    fn a_hand_edited_value_is_brought_into_shape() {
        let mut settings: Settings = serde_json::from_str(
            r#"{"hotkeys_more": {"copy_and_save_delay_ms": 99999999, "group_double_press_ms": 70000, "save_to_group_timeout_ms": 60001, "something_new": 1}}"#,
        )
        .unwrap();
        settings.normalize();
        let more = &mut settings.hotkeys_more;
        assert_eq!((more.copy_and_save_delay_ms, more.group_double_press_ms, more.save_to_group_timeout_ms), (60_000, 60_000, 60_000));
        // No time at all is one too.
        (more.copy_and_save_delay_ms, more.group_double_press_ms, more.save_to_group_timeout_ms) = (0, 0, 0);
        let none = settings.clone();
        settings.normalize();
        assert_eq!(settings, none);
    }

    #[test]
    fn a_damaged_click_costs_no_other() {
        for broken in ["null", "1", "\"Click\"", "{}", "[1]", "[\"Click\", null]", "[\"\"]", "[\"Click\\n\"]"] {
            let json = format!(r#"{{"max_entries": 7, "hotkeys_more": {{"mouse": {{"edit_clip": {broken}, "new_clip": ["MiddleClick"]}}}}}}"#);
            let mut settings: Settings = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json}: {e}"));
            settings.normalize();
            assert_eq!(settings.max_entries, 7);
            assert_eq!(settings.hotkeys_more.mouse, [("new_clip".to_string(), vec!["MiddleClick".to_string()])].into(), "{broken}");
        }
        for broken in ["null", "5", "[]", "\"x\"", "{}"] {
            let settings: Settings = serde_json::from_str(&format!(r#"{{"hotkeys_more": {{"mouse": {broken}, "activate_2": "F9"}}}}"#)).unwrap();
            assert_eq!((settings.hotkeys_more.mouse.len(), settings.hotkeys_more.activate_2.as_str()), (0, "F9"), "{broken}");
        }
        // A name that can be none.
        let long = "x".repeat(10_000);
        let mut settings: Settings = serde_json::from_value(serde_json::json!({ "hotkeys_more": { "mouse": { "": ["Click"], "a\nb": ["Click"], long: ["Click"], "new_clip": [] } } })).unwrap();
        settings.normalize();
        assert_eq!(settings.hotkeys_more.mouse, [("new_clip".to_string(), vec![])].into());
        // Far more than there can be.
        let many: serde_json::Map<String, Value> = (0..5000).map(|n| (format!("command_{n:05}"), serde_json::json!(vec!["Click"; 50]))).collect();
        let mut settings: Settings = serde_json::from_value(serde_json::json!({ "hotkeys_more": { "mouse": many } })).unwrap();
        settings.normalize();
        assert_eq!(settings.hotkeys_more.mouse.len(), MAX_COMMANDS);
        assert!(settings.hotkeys_more.mouse.values().all(|list| list.len() == MAX_CLICKS));
    }

    #[test]
    fn a_groups_hot_key_opens_the_group_when_it_is_pressed_once() {
        let mut presses = GroupPresses::default();
        let GroupPress::Wait(turn) = presses.press(7, 1000, 500) else { panic!("the first press waits") };
        assert_eq!(presses.due(turn, 1500, 500), Some(7));
        assert_eq!(presses.due(turn, 1500, 500), None, "once");
        // Too late, because the computer was busy: nobody expects the window any more.
        let GroupPress::Wait(turn) = presses.press(7, 2000, 500) else { panic!() };
        assert_eq!(presses.due(turn, 2750, 500), None);
        let GroupPress::Wait(turn) = presses.press(7, 3000, 500) else { panic!() };
        assert_eq!(presses.due(turn, 3749, 500), Some(7));
    }

    #[test]
    fn pressed_twice_it_saves_the_selection_into_the_group() {
        let mut presses = GroupPresses::default();
        let GroupPress::Wait(turn) = presses.press(7, 1000, 500) else { panic!() };
        assert_eq!(presses.press(7, 1499, 500), GroupPress::Save);
        assert_eq!(presses.due(turn, 1500, 500), None, "and the group is not opened as well");
        // The third press is a first one again.
        assert!(matches!(presses.press(7, 1600, 500), GroupPress::Wait(_)));
        // Not quick enough.
        let mut presses = GroupPresses::default();
        presses.press(7, 1000, 500);
        assert!(matches!(presses.press(7, 1500, 500), GroupPress::Wait(_)));
    }

    #[test]
    fn another_groups_hot_key_is_no_second_press() {
        let mut presses = GroupPresses::default();
        let GroupPress::Wait(first) = presses.press(7, 1000, 500) else { panic!() };
        let GroupPress::Wait(second) = presses.press(8, 1100, 500) else { panic!("another group") };
        assert_eq!(presses.due(first, 1500, 500), None);
        assert_eq!(presses.due(second, 1600, 500), Some(8));
    }

    #[test]
    fn any_other_hot_key_calls_the_wait_off() {
        let mut presses = GroupPresses::default();
        let GroupPress::Wait(turn) = presses.press(7, 1000, 500) else { panic!() };
        presses.call_off();
        assert_eq!(presses.due(turn, 1500, 500), None);
        let GroupPress::Wait(_) = presses.press(7, 1000, 500) else { panic!() };
        presses.call_off();
        assert!(matches!(presses.press(7, 1100, 500), GroupPress::Wait(_)), "nor is the next press a second one");
    }

    #[test]
    fn the_next_copy_goes_into_the_group_if_it_comes_in_time() {
        let mut next = NextCopy::default();
        assert_eq!(next.take(0, 1000), None);
        next.goes_into(7, 5000);
        assert_eq!(next.take(5999, 1000), Some(7));
        assert_eq!(next.take(5999, 1000), None, "only the next one");
        next.goes_into(7, 5000);
        assert_eq!(next.take(6000, 1000), None);
        assert_eq!(next.take(5500, 1000), None, "and one that came late ends the wait");
        next.goes_into(7, 5000);
        next.goes_into(8, 5100);
        assert_eq!(next.take(5200, 1000), Some(8));
    }

    #[cfg(feature = "store")]
    mod stored {
        use super::super::*;
        use crate::model::ClipContent;
        use crate::store::{AddOptions, Store};
        use crate::Error;

        fn add(s: &mut Store, text: &str) -> i64 {
            s.add_clip(&ClipContent::from_text(text), &AddOptions::default()).unwrap().id()
        }

        fn all(s: &Store) -> Vec<(HotkeyOf, i64, String, bool)> {
            s.stored_hotkeys().unwrap().into_iter().map(|h| (h.of, h.id, h.accelerator, h.global)).collect()
        }

        #[test]
        fn a_clips_hot_key_is_for_the_window_or_for_everywhere() {
            let mut s = Store::open_in_memory().unwrap();
            let (a, b) = (add(&mut s, "a"), add(&mut s, "b"));
            s.set_clip_hotkey(a, Some("Ctrl+Digit1"), false).unwrap();
            s.set_clip_hotkey(b, Some(" Ctrl+Digit2 "), true).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, a, "Ctrl+Digit1".into(), false), (HotkeyOf::Clip, b, "Ctrl+Digit2".into(), true)]);
            assert_eq!((s.clip_hotkey_is_global(a).unwrap(), s.clip_hotkey_is_global(b).unwrap()), (false, true));
            assert_eq!(s.summary(a).unwrap().hotkey.as_deref(), Some("Ctrl+Digit1"));
            for none in [None, Some(""), Some("  ")] {
                s.set_clip_hotkey(a, none, false).unwrap();
                assert_eq!(s.summary(a).unwrap().hotkey, None);
            }
            assert!(matches!(s.set_clip_hotkey(99, Some("F9"), true), Err(Error::NotFound(_))));
            assert!(matches!(s.clip_hotkey_is_global(99), Err(Error::NotFound(_))));
        }

        #[test]
        fn a_group_has_one_that_opens_it_and_one_that_saves_into_it() {
            let mut s = Store::open_in_memory().unwrap();
            let work = s.create_group("Work", None).unwrap();
            assert_eq!(s.group_hotkeys(work).unwrap(), GroupHotkeys::default());
            let keys = GroupHotkeys { hotkey: Some("F9".into()), hotkey_global: true, move_hotkey: Some("F11".into()), move_global: false };
            s.set_group_hotkeys(work, &keys).unwrap();
            assert_eq!(s.group_hotkeys(work).unwrap(), keys);
            assert_eq!(all(&s), vec![(HotkeyOf::Group, work, "F9".into(), true), (HotkeyOf::MoveToGroup, work, "F11".into(), false)]);
            let fewer = GroupHotkeys { hotkey: Some("   ".into()), move_hotkey: Some("F11".into()), ..Default::default() };
            s.set_group_hotkeys(work, &fewer).unwrap();
            assert_eq!(s.group_hotkeys(work).unwrap(), GroupHotkeys { move_hotkey: Some("F11".into()), ..Default::default() });
            assert!(matches!(s.set_group_hotkeys(99, &keys), Err(Error::NotFound(_))));
            // They go with their group.
            s.delete_group(work, false).unwrap();
            assert_eq!(all(&s), vec![]);
            assert_eq!(s.connection().query_row("SELECT COUNT(*) FROM group_hotkeys", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        }

        #[test]
        fn a_hot_key_belongs_to_one_clip_or_group() {
            let mut s = Store::open_in_memory().unwrap();
            let (a, b) = (add(&mut s, "a"), add(&mut s, "b"));
            let (work, home) = (s.create_group("Work", None).unwrap(), s.create_group("Home", None).unwrap());
            let opens = |key: &str| GroupHotkeys { hotkey: Some(key.into()), ..Default::default() };
            let saves = |key: &str| GroupHotkeys { move_hotkey: Some(key.into()), ..Default::default() };
            s.set_clip_hotkey(a, Some("F9"), false).unwrap();
            s.set_clip_hotkey(b, Some("F9"), true).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, b, "F9".into(), true)]);
            s.set_group_hotkeys(work, &opens("F9")).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Group, work, "F9".into(), false)]);
            s.set_group_hotkeys(home, &opens("F9")).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Group, home, "F9".into(), false)]);
            s.set_clip_hotkey(a, Some("F9"), true).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, a, "F9".into(), true)]);
            // Those that save into a group are a kind of their own.
            s.set_group_hotkeys(work, &saves("F9")).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, a, "F9".into(), true), (HotkeyOf::MoveToGroup, work, "F9".into(), false)]);
            s.set_group_hotkeys(home, &saves("F9")).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, a, "F9".into(), true), (HotkeyOf::MoveToGroup, home, "F9".into(), false)]);
            // The same again takes nothing from itself, and each of the two has its own place to work in.
            for (hotkey_global, move_global) in [(false, true), (true, false), (true, true), (false, false)] {
                let both = GroupHotkeys { hotkey: Some("F8".into()), hotkey_global, move_hotkey: Some("F9".into()), move_global };
                s.set_group_hotkeys(home, &both).unwrap();
                assert_eq!(s.group_hotkeys(home).unwrap(), both);
            }
        }

        #[test]
        fn a_hot_key_from_before_there_was_a_choice_works_everywhere() {
            let mut s = Store::open_in_memory().unwrap();
            let a = add(&mut s, "a");
            // What an earlier version writes.
            s.connection().execute("UPDATE clips SET hotkey = 'F9' WHERE id = ?1", [a]).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, a, "F9".into(), true)]);
            assert!(s.clip_hotkey_is_global(a).unwrap());
            s.set_hotkey(a, Some("F8")).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, a, "F8".into(), true)]);
        }

        #[test]
        fn a_history_made_before_is_opened_and_one_that_has_them_is_kept() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("history.db");
            let clip = {
                let mut s = Store::open(&path).unwrap();
                let id = add(&mut s, "a");
                s.create_group("Work", None).unwrap();
                s.set_hotkey(id, Some("F9")).unwrap();
                // As it was before.
                s.connection().execute_batch("DROP TABLE group_hotkeys; ALTER TABLE clips DROP COLUMN hotkey_global;").unwrap();
                id
            };
            let group = {
                let mut s = Store::open(&path).unwrap();
                assert_eq!(all(&s), vec![(HotkeyOf::Clip, clip, "F9".into(), true)]);
                let group = s.groups().unwrap()[0].id;
                s.set_group_hotkeys(group, &GroupHotkeys { move_hotkey: Some("F8".into()), ..Default::default() }).unwrap();
                s.set_clip_hotkey(clip, Some("F9"), false).unwrap();
                group
            };
            let s = Store::open(&path).unwrap();
            assert_eq!(all(&s), vec![(HotkeyOf::Clip, clip, "F9".into(), false), (HotkeyOf::MoveToGroup, group, "F8".into(), false)]);
            // An earlier version still finds the version it expects.
            let version: String = s.connection().query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get(0)).unwrap();
            assert_eq!(version, "1");
        }

        #[test]
        fn a_copy_for_a_group_is_saved_even_if_there_is_one_like_it() {
            use crate::store::{AddOutcome, DuplicatePolicy, ListQuery, ListScope};
            let mut s = Store::open_in_memory().unwrap();
            let work = s.create_group("Work", None).unwrap();
            let first = add(&mut s, "same");
            let straight = AddOptions { duplicates: DuplicatePolicy::Always, group_id: Some(work), ..Default::default() };
            for _ in 0..2 {
                assert!(matches!(s.add_clip(&ClipContent::from_text("same"), &straight).unwrap(), AddOutcome::Inserted(_)));
            }
            assert_eq!(s.count().unwrap(), 3);
            assert_eq!(s.summary(first).unwrap().group_id, None, "the one that was there stays where it was");
            let there = s.list(&ListQuery { scope: ListScope::Group(work), limit: 9, ..Default::default() }).unwrap().items;
            assert_eq!(there.len(), 2);
        }
    }
}
