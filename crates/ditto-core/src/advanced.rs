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
}

/// Longer than this nobody waits for a copy, and for a key.
const MAX_SAVE_DELAY_MS: u64 = 10_000;
const MAX_KEYS_DELAY_MS: u64 = 1_000;

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            hide_on_hotkey_if_visible: true,
            regex_case_insensitive: true,
            save_clipboard_delay_ms: 100,
            selected_index: 0,
            send_keys_delay_ms: 10,
            show_tray_icon: true,
        }
    }
}

impl AdvancedSettings {
    /// Bring a hand-edited or older settings file into shape.
    pub fn normalize(&mut self) {
        self.save_clipboard_delay_ms = self.save_clipboard_delay_ms.min(MAX_SAVE_DELAY_MS);
        self.send_keys_delay_ms = self.send_keys_delay_ms.min(MAX_KEYS_DELAY_MS);
        self.selected_index = self.selected_index.min(99);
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
}
