//! What the program is like around its windows. Whether it is connected to the clipboard is remembered
//! (Ditto: `CCP_MainApp::SetConnectCV`, `CCP_MainApp::StartCopyThread`). When it starts it shows a
//! message (Ditto: `CMainFrame::OnCreate`, the balloon of its tray icon).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// The `shell` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellSettings {
    /// "Connect To Clipboard", as it was when the program last ran (Ditto `ConnectedToClipboard` =
    /// TRUE). It is changed by the menus, the shortcut and the command line, never by the options.
    pub connected_to_clipboard: bool,
    /// "Show Startup Message" in both menus, "Show startup tooltip message" in Ditto's Advanced
    /// options (Ditto `ShowStartupMessage` = TRUE).
    pub show_startup_message: bool,
    /// How long a message beside the tray icon is shown, in milliseconds (Ditto `BalloonTimeout` =
    /// 2500). Not in the options, as in Ditto.
    pub balloon_timeout_ms: u32,
}

/// Shorter than this a message cannot be read; longer, it is in the way.
const BALLOON_TIMEOUT_MS: std::ops::RangeInclusive<u32> = 1_000..=60_000;

impl Default for ShellSettings {
    fn default() -> Self {
        Self { connected_to_clipboard: true, show_startup_message: true, balloon_timeout_ms: 2_500 }
    }
}

/// A value that is damaged costs nothing but itself: it is left at its default and the others are read.
impl<'de> Deserialize<'de> for ShellSettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        fn take<T: DeserializeOwned>(value: &Value, name: &str, place: &mut T) {
            if let Some(read) = value.get(name).and_then(|v| T::deserialize(v).ok()) {
                *place = read;
            }
        }
        let mut settings = Self::default();
        take(&value, "connected_to_clipboard", &mut settings.connected_to_clipboard);
        take(&value, "show_startup_message", &mut settings.show_startup_message);
        take(&value, "balloon_timeout_ms", &mut settings.balloon_timeout_ms);
        settings.normalize();
        Ok(settings)
    }
}

impl ShellSettings {
    /// Bring a hand-edited value into shape.
    pub fn normalize(&mut self) {
        self.balloon_timeout_ms = self.balloon_timeout_ms.clamp(*BALLOON_TIMEOUT_MS.start(), *BALLOON_TIMEOUT_MS.end());
    }

    /// What the options window saves, with what is not its own left as it is: whether the program is
    /// connected to the clipboard, which a window that has been open for a while knows only as it was.
    pub fn saved_by_options(self, now: &ShellSettings) -> ShellSettings {
        ShellSettings { connected_to_clipboard: now.connected_to_clipboard, ..self }
    }
}

/// What the command line says about the clipboard when the program starts (Ditto's `/Connect` and
/// `/Disconnect`, `m_connectOnStartup`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Connect,
    Disconnect,
}

/// Whether the program starts connected to the clipboard (Ditto: `CCP_MainApp::StartCopyThread`). It
/// is not when the command line says so, nor when it was not when it last ran: as in Ditto, a `Connect`
/// on the command line does not undo that at start, only once it is running.
pub fn connected_at_start(remembered: bool, asked: Option<Connection>) -> bool {
    asked != Some(Connection::Disconnect) && remembered
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn the_defaults_are_dittos_and_a_damaged_value_costs_only_itself() {
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7}"#).unwrap();
        assert_eq!(old.shell, ShellSettings::default());
        assert_eq!((old.shell.connected_to_clipboard, old.shell.show_startup_message, old.shell.balloon_timeout_ms), (true, true, 2_500));
        let odd: Settings = serde_json::from_str(r#"{"max_entries": 7, "shell": {"connected_to_clipboard": "no", "show_startup_message": false, "balloon_timeout_ms": 5, "later": 1}}"#).unwrap();
        assert_eq!((odd.max_entries, odd.shell.connected_to_clipboard, odd.shell.show_startup_message, odd.shell.balloon_timeout_ms), (7, true, false, 1_000));
        for broken in ["null", "1", "[]", r#""text""#] {
            let read: Settings = serde_json::from_str(&format!(r#"{{"max_entries": 7, "shell": {broken}}}"#)).unwrap();
            assert_eq!((read.max_entries, read.shell.clone()), (7, ShellSettings::default()), "{broken}");
        }
        let mut long = ShellSettings { balloon_timeout_ms: u32::MAX, ..Default::default() };
        long.normalize();
        assert_eq!(long.balloon_timeout_ms, 60_000);
    }

    #[test]
    fn the_options_window_does_not_connect_or_disconnect() {
        let now = ShellSettings { connected_to_clipboard: false, ..Default::default() };
        let from_the_window = ShellSettings { connected_to_clipboard: true, show_startup_message: false, balloon_timeout_ms: 3_000 };
        assert_eq!(from_the_window.saved_by_options(&now), ShellSettings { connected_to_clipboard: false, show_startup_message: false, balloon_timeout_ms: 3_000 });
    }

    #[test]
    fn it_starts_as_ditto_does() {
        // Not asked: as it was when it last ran.
        assert!(connected_at_start(true, None));
        assert!(!connected_at_start(false, None));
        // `/Disconnect` wins over a remembered connection.
        assert!(!connected_at_start(true, Some(Connection::Disconnect)));
        assert!(!connected_at_start(false, Some(Connection::Disconnect)));
        // `/Connect` keeps a connection, but a remembered disconnection wins over it at start.
        assert!(connected_at_start(true, Some(Connection::Connect)));
        assert!(!connected_at_start(false, Some(Connection::Connect)));
    }
}
