//! The smaller options of Ditto's "Advanced" dialog that belong to nothing else.

use serde::{Deserialize, Serialize};

/// The `advanced` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedSettings {
    /// "Hide Ditto on hot key if Ditto is visible" (Ditto `HideDittoOnHotKeyIfAlreadyShown` = TRUE).
    pub hide_on_hotkey_if_visible: bool,
    /// "Regex case insensitive search" (Ditto `RegexCaseInsensitive` = TRUE).
    pub regex_case_insensitive: bool,
    /// "Save clipboard delay": how long after a copy the clipboard is read, in milliseconds (Ditto
    /// `ProcessDrawClipboardDelay` = 100). Programs put their formats there one after the other.
    pub save_clipboard_delay_ms: u64,
    /// "Selected index": the row that is selected when the list is filled, counted from 0 (Ditto
    /// `SelectedIndex` = 0, which its dialog shows as 1).
    pub selected_index: u32,
    /// "Send keys delay": how long a key that is sent is down, in milliseconds (Ditto
    /// `RealSendKeysDelay` = 10).
    pub send_keys_delay_ms: u64,
    /// "Display icon in system tray" (Ditto `ShowIconInSysTray` = TRUE).
    pub show_tray_icon: bool,
    /// "Tooltip display time(ms) max of 32000 (-1 default (5 seconds), 0 to turn off)": how long the
    /// tooltip of a clip in the list stays (Ditto `ToolTipTimeout` = -1, with which it in fact stays
    /// until something sends it away, whatever the label says). Signed and wide, so that a
    /// number out of range in a file written by hand is brought into it instead of spoiling the file.
    pub tooltip_timeout_ms: i64,
    /// "Tooltip maximum display lines" (Ditto `MaxToolTipLines` = 30).
    pub tooltip_lines: i64,
    /// "Tooltip display characters" (Ditto `MaxToolTipCharacters` = 1000).
    pub tooltip_chars: i64,
}

/// Longer than this nobody waits for a copy, and for a key.
const MAX_SAVE_DELAY_MS: u64 = 10_000;
const MAX_KEYS_DELAY_MS: u64 = 1_000;
/// The longest a tooltip of Windows can be told to stay, as Ditto's label says.
const MAX_TOOLTIP_MS: i64 = 32_000;
/// More lines than this do not fit on any screen.
const MAX_TOOLTIP_LINES: i64 = 10_000;
/// The tooltip shows no more of a clip than its description, which keeps at most this many.
const MAX_TOOLTIP_CHARS: i64 = 100_000;

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            hide_on_hotkey_if_visible: true,
            regex_case_insensitive: true,
            save_clipboard_delay_ms: 100,
            selected_index: 0,
            send_keys_delay_ms: 10,
            show_tray_icon: true,
            tooltip_timeout_ms: -1,
            tooltip_lines: 30,
            tooltip_chars: 1000,
        }
    }
}

impl AdvancedSettings {
    /// Bring a hand-edited or older settings file into shape.
    pub fn normalize(&mut self) {
        self.save_clipboard_delay_ms = self.save_clipboard_delay_ms.min(MAX_SAVE_DELAY_MS);
        self.send_keys_delay_ms = self.send_keys_delay_ms.min(MAX_KEYS_DELAY_MS);
        self.selected_index = self.selected_index.min(99);
        // -1 is the default time and 0 no tooltip at all.
        self.tooltip_timeout_ms = self.tooltip_timeout_ms.clamp(-1, MAX_TOOLTIP_MS);
        self.tooltip_lines = self.tooltip_lines.clamp(0, MAX_TOOLTIP_LINES);
        self.tooltip_chars = self.tooltip_chars.clamp(0, MAX_TOOLTIP_CHARS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn the_defaults_are_dittos_and_damaged_values_are_brought_into_shape() {
        let settings: Settings = serde_json::from_str(r#"{"max_entries": 7}"#).unwrap();
        assert_eq!(settings.advanced, AdvancedSettings::default());
        assert_eq!((settings.advanced.save_clipboard_delay_ms, settings.advanced.send_keys_delay_ms, settings.advanced.selected_index), (100, 10, 0));
        let mut odd: Settings = serde_json::from_str(r#"{"advanced": {"save_clipboard_delay_ms": 99999999, "send_keys_delay_ms": 5000, "selected_index": 4000000000, "later": 1}}"#).unwrap();
        odd.normalize();
        assert_eq!((odd.advanced.save_clipboard_delay_ms, odd.advanced.send_keys_delay_ms, odd.advanced.selected_index), (10_000, 1_000, 99));
        assert!(odd.advanced.hide_on_hotkey_if_visible && odd.advanced.show_tray_icon);
    }

    #[test]
    fn the_tooltip_options_have_dittos_defaults_and_its_limit() {
        let fresh = AdvancedSettings::default();
        assert_eq!((fresh.tooltip_timeout_ms, fresh.tooltip_lines, fresh.tooltip_chars), (-1, 30, 1000));
        // An older file has none of them.
        let older: Settings = serde_json::from_str(r#"{"advanced": {"selected_index": 2}}"#).unwrap();
        assert_eq!((older.advanced.tooltip_timeout_ms, older.advanced.tooltip_lines, older.advanced.tooltip_chars), (-1, 30, 1000));
        for (given, kept) in [(-1_i64, -1_i64), (0, 0), (-7, -1), (250, 250), (32_000, 32_000), (32_001, 32_000), (9_999_999_999, 32_000)] {
            let mut s: Settings = serde_json::from_str(&format!(r#"{{"advanced": {{"tooltip_timeout_ms": {given}}}}}"#)).unwrap();
            s.normalize();
            assert_eq!(s.advanced.tooltip_timeout_ms, kept, "{given}");
        }
        // Numbers a file was given by hand that are out of range do not spoil the other settings.
        let mut odd: Settings = serde_json::from_str(r#"{"max_entries": 7, "advanced": {"tooltip_lines": -3, "tooltip_chars": 5000000000}}"#).unwrap();
        odd.normalize();
        assert_eq!((odd.max_entries, odd.advanced.tooltip_lines, odd.advanced.tooltip_chars), (7, 0, 100_000));
    }
}
