//! The shortcuts of the quick-paste window that the user has changed (Ditto: the "Quick Paste
//! Keyboard" options page with its `QP_ShortCut_<action>_<position>_A` and `_B` values, and
//! `DoubleKeyStrokeTimeout`).
//!
//! Which commands there are, which keys they have by default and what a shortcut means is the
//! business of the interface (`ui/shortcuts.js`). Here the changes are kept, and nothing else: a
//! command that is not listed has its default keys.
//!
//! A settings file is edited by hand, comes from another version or is damaged. So the value is
//! read leniently: a command whose shortcuts cannot be read is left out, which gives it its
//! defaults back, and one bad value costs the user neither the other commands nor the other
//! settings.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// How long the second key of a shortcut is waited for (Ditto `DoubleKeyStrokeTimeout` = 350).
pub const DEFAULT_TIMEOUT_MS: u32 = 350;
pub const MIN_TIMEOUT_MS: u32 = 50;
/// Long enough for anybody, and a command that waits for a second key is not stuck for ever.
pub const MAX_TIMEOUT_MS: u32 = 10_000;
/// There are about a hundred commands and at most a hundred paste scripts. The rest is room for
/// later versions and for scripts that are switched off.
pub const MAX_COMMANDS: usize = 500;
/// Ditto has room for ten shortcuts per command. The interface offers two.
pub const MAX_SHORTCUTS: usize = 10;
pub const MAX_SHORTCUT_CHARS: usize = 64;
const MAX_ID_CHARS: usize = 200;

/// The `quick_paste_keyboard` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuickPasteKeyboard {
    /// Command → its shortcuts, for the commands that do not have their default ones. An empty
    /// list is a command without any.
    pub keys: BTreeMap<String, Vec<String>>,
    /// "Double shortcut keystroke timeout", in milliseconds.
    pub double_keystroke_timeout_ms: u32,
}

impl Default for QuickPasteKeyboard {
    fn default() -> Self {
        Self { keys: BTreeMap::new(), double_keystroke_timeout_ms: DEFAULT_TIMEOUT_MS }
    }
}

impl QuickPasteKeyboard {
    /// Bring a hand-edited or damaged value into shape.
    pub fn normalize(&mut self) {
        let keys = std::mem::take(&mut self.keys);
        self.keys = keys.into_iter().filter_map(|(id, list)| Some((usable_id(id)?, usable_list(list)?))).take(MAX_COMMANDS).collect();
        self.double_keystroke_timeout_ms = self.double_keystroke_timeout_ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS);
    }

    /// Whatever can be made of a value: at worst the defaults.
    fn from_value(value: &Value) -> Self {
        let keys = value.get("keys").and_then(Value::as_object).map(|commands| {
            commands.iter().filter_map(|(id, list)| {
                // One entry that is not text spoils the command's list, not the other commands'.
                let list = list.as_array()?.iter().take(MAX_SHORTCUTS).map(|keys| keys.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?;
                Some((id.clone(), list))
            })
        });
        let mut read = Self { keys: keys.into_iter().flatten().collect(), ..Self::default() };
        if let Some(ms) = value.get("double_keystroke_timeout_ms").and_then(Value::as_f64) {
            // A cast of a float that is out of range takes the nearest number there is.
            read.double_keystroke_timeout_ms = ms.round() as u32;
        }
        read.normalize();
        read
    }
}

impl<'de> Deserialize<'de> for QuickPasteKeyboard {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_value(&Value::deserialize(deserializer)?))
    }
}

fn usable(text: &str, max_chars: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max_chars && !text.chars().any(char::is_control)
}

pub(crate) fn usable_id(id: String) -> Option<String> {
    usable(&id, MAX_ID_CHARS).then_some(id)
}

/// A command's shortcuts as they are kept, or `None` when one of them cannot be one.
pub(crate) fn usable_list(mut list: Vec<String>) -> Option<Vec<String>> {
    list.truncate(MAX_SHORTCUTS);
    list.iter().all(|keys| usable(keys, MAX_SHORTCUT_CHARS)).then_some(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    fn parse(json: &str) -> QuickPasteKeyboard {
        serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"))
    }

    fn keys(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        entries.iter().map(|(id, list)| (id.to_string(), list.iter().map(|k| k.to_string()).collect())).collect()
    }

    #[test]
    fn nothing_is_changed_to_begin_with() {
        let fresh = QuickPasteKeyboard::default();
        assert!(fresh.keys.is_empty());
        assert_eq!(fresh.double_keystroke_timeout_ms, 350, "Ditto's default");
        assert_eq!(Settings::default().quick_paste_keyboard, fresh);
        assert_eq!(parse("{}"), fresh);
    }

    #[test]
    fn settings_of_older_versions_have_the_defaults() {
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7, "hotkey_activate": "Ctrl+Backquote", "language": "de"}"#).unwrap();
        assert_eq!(old.quick_paste_keyboard, QuickPasteKeyboard::default());
        assert_eq!(old.max_entries, 7);
    }

    #[test]
    fn what_was_assigned_is_read_back() {
        let saved = QuickPasteKeyboard {
            keys: keys(&[("edit_clip", &["Mod+Shift+E", "F2"]), ("new_clip", &[]), ("paste_script:0f1e", &["Mod+K Mod+Ö"])]),
            double_keystroke_timeout_ms: 1200,
        };
        assert_eq!(parse(&serde_json::to_string(&saved).unwrap()), saved);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = Settings { quick_paste_keyboard: saved, max_entries: 42, ..Settings::default() };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn it_is_written_in_the_shape_the_interface_reads() {
        let saved = QuickPasteKeyboard { keys: keys(&[("new_clip", &["F9"]), ("edit_clip", &[])]), ..Default::default() };
        assert_eq!(serde_json::to_string(&saved).unwrap(), r#"{"keys":{"edit_clip":[],"new_clip":["F9"]},"double_keystroke_timeout_ms":350}"#);
    }

    #[test]
    fn a_damaged_value_costs_nothing_but_itself() {
        for broken in ["null", "1", "-1.5", "true", r#""text""#, "[]", r#"["Mod+E"]"#, r#"{"keys": null}"#, r#"{"keys": 5}"#, r#"{"keys": []}"#, r#"{"keys": ["Mod+E"]}"#, r#"{"keys": "Mod+E"}"#, r#"{"something_new": {"keys": 1}}"#] {
            assert_eq!(parse(broken), QuickPasteKeyboard::default(), "{broken}");
            let json = format!(r#"{{"max_entries": 7, "quick_paste_keyboard": {broken}, "font_size": 20}}"#);
            let settings: Settings = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json}: {e}"));
            assert_eq!((settings.max_entries, settings.font_size), (7, 20), "{broken}");
            assert_eq!(settings.quick_paste_keyboard, QuickPasteKeyboard::default(), "{broken}");
        }
    }

    #[test]
    fn a_damaged_command_costs_no_other() {
        for broken in ["null", "1", "true", r#""F8""#, "{}", r#"{"0": "F8"}"#, "[1]", "[null]", r#"["F8", 1]"#, r#"["F8", null]"#, r#"[["F8"]]"#, r#"["F8", ""]"#, r#"["   "]"#, r#"["F8", "Mod+\u0000"]"#, r#"["Mod+\n"]"#] {
            let read = parse(&format!(r#"{{"keys": {{"edit_clip": {broken}, "new_clip": ["F9"]}}, "double_keystroke_timeout_ms": 500}}"#));
            assert_eq!(read.keys, keys(&[("new_clip", &["F9"])]), "{broken}");
            assert_eq!(read.double_keystroke_timeout_ms, 500);
        }
        // What the interface cannot read either is kept: a later version may know it.
        let read = parse(r#"{"keys": {"command_of_the_future": ["Hyper+E"]}}"#);
        assert_eq!(read.keys, keys(&[("command_of_the_future", &["Hyper+E"])]));
    }

    #[test]
    fn the_timeout_is_kept_in_range() {
        for (given, kept) in [("350", 350), ("49", 50), ("0", 50), ("-5", 50), ("10001", 10_000), ("4294967296", 10_000), ("99.6", 100), ("1e300", 10_000), ("-1e300", 50), (r#""500""#, 350), ("null", 350), ("[]", 350), ("true", 350)] {
            assert_eq!(parse(&format!(r#"{{"double_keystroke_timeout_ms": {given}}}"#)).double_keystroke_timeout_ms, kept, "{given}");
        }
        let mut settings = Settings { quick_paste_keyboard: QuickPasteKeyboard { double_keystroke_timeout_ms: 0, ..Default::default() }, ..Settings::default() };
        settings.normalize();
        assert_eq!(settings.quick_paste_keyboard.double_keystroke_timeout_ms, MIN_TIMEOUT_MS);
    }

    #[test]
    fn a_settings_file_cannot_fill_the_memory_of_the_program() {
        // Far more commands, shortcuts and text than there can be.
        let commands: serde_json::Map<String, Value> = (0..20_000).map(|n| (format!("command_{n:05}"), serde_json::json!(vec!["F8"; 50]))).collect();
        let read = parse(&serde_json::json!({ "keys": commands }).to_string());
        assert_eq!(read.keys.len(), MAX_COMMANDS);
        assert!(read.keys.values().all(|list| list.len() == MAX_SHORTCUTS));

        let long = "x".repeat(1_000_000);
        let read = parse(&serde_json::json!({ "keys": { "edit_clip": [long.clone()], long: ["F8"], "new_clip": ["F9"] } }).to_string());
        assert_eq!(read.keys, keys(&[("new_clip", &["F9"])]));

        // Counted in characters, not in bytes.
        let exactly = "ö".repeat(MAX_SHORTCUT_CHARS);
        assert_eq!(parse(&serde_json::json!({ "keys": { "edit_clip": [exactly.clone()] } }).to_string()).keys, keys(&[("edit_clip", &[&exactly])]));
        assert!(parse(&serde_json::json!({ "keys": { "edit_clip": [format!("{exactly}ö")] } }).to_string()).keys.is_empty());
    }

    #[test]
    fn deep_nesting_is_survived() {
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        for json in [deep.clone(), format!(r#"{{"keys": {{"edit_clip": {deep}}}}}"#), format!(r#"{{"keys": {deep}}}"#)] {
            // Refused as a whole or read as the defaults, but never a crash.
            if let Ok(read) = serde_json::from_str::<QuickPasteKeyboard>(&json) {
                assert_eq!(read, QuickPasteKeyboard::default());
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, format!(r#"{{"quick_paste_keyboard": {deep}}}"#)).unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }

    #[test]
    fn what_the_program_puts_together_itself_is_brought_into_shape_too() {
        let mut keyboard = QuickPasteKeyboard {
            keys: keys(&[("edit_clip", &["F8"]), ("", &["F9"]), (" ", &["F9"]), ("bad\u{7}", &["F9"]), ("new_clip", &["F8", ""]), ("options", &[])]),
            double_keystroke_timeout_ms: u32::MAX,
        };
        keyboard.keys.insert("refresh_list".into(), vec!["F5".into(); 30]);
        keyboard.normalize();
        assert_eq!(keyboard.keys.keys().collect::<Vec<_>>(), ["edit_clip", "options", "refresh_list"]);
        assert_eq!(keyboard.keys["refresh_list"].len(), MAX_SHORTCUTS);
        assert_eq!(keyboard.double_keystroke_timeout_ms, MAX_TIMEOUT_MS);
        let once = keyboard.clone();
        keyboard.normalize();
        assert_eq!(keyboard, once);
    }
}
