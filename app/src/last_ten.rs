//! "Use currently selected group in Ditto's UI for last ten copies": the global hot keys of the paste
//! positions (hotkeys.rs) take the clips of the group that the quick-paste window has open. Which
//! group that is the window's page says (ui/last_ten.js), whenever it fills its list.

use std::sync::{Mutex, MutexGuard};

use ditto_core::last_ten::WindowGroup;
use ditto_core::settings::Settings;
use tauri::{AppHandle, Manager};

use crate::state::state;
use crate::{popup, window_look};

/// What the page said last. Until it has said anything the window is in the main list, as Ditto's
/// is when it starts.
static WINDOW: Mutex<WindowGroup> = Mutex::new(WindowGroup { shown: None, hidden: None });

fn window() -> MutexGuard<'static, WindowGroup> {
    WINDOW.lock().unwrap_or_else(|p| p.into_inner())
}

/// The page of the quick-paste window: the group it shows and the one it shows once it has been
/// hidden (`None`: the main list).
#[tauri::command(rename_all = "snake_case")]
pub fn window_group(shown: Option<i64>, hidden: Option<i64>) {
    *window() = WindowGroup { shown, hidden };
}

/// The group whose clips the paste positions take, `None` for the main list (Ditto:
/// `CMainFrame::DoFirstTenPositionsPaste`).
pub fn group(app: &AppHandle, settings: &Settings) -> Option<i64> {
    if !settings.last_ten.use_ui_group {
        return None;
    }
    let visible = app.get_webview_window(popup::POPUP).is_some_and(|w| window_look::is_shown(&w));
    let groups = state(app).store().groups().unwrap_or_default();
    settings.last_ten.group(*window(), visible, |id| groups.iter().any(|g| g.id == id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_says_which_group_and_the_last_word_counts() {
        window_group(Some(4), None);
        window_group(Some(7), Some(3));
        assert_eq!(*window(), WindowGroup { shown: Some(7), hidden: Some(3) });
        window_group(None, None);
        assert_eq!(*window(), WindowGroup::default());
    }
}
