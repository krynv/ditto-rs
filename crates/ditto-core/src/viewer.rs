//! What Ditto's description window, its editor, the editors of other programs and the place of the
//! database are set to (one part of the settings), and how large the description window is and
//! where it opens (Ditto: `CToolTipEx::Show`, `CQListCtrl::ShowFullDescription`).

use serde::{Deserialize, Serialize};

/// The smallest the description window gets, at 100 % interface size.
pub const DESCRIPTION_MIN: (f64, f64) = (260.0, 140.0);
/// The longest delay that can be set for the editors of other programs, in seconds.
const MAX_DELAY_SECONDS: u32 = 3600;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewerSettings {
    // ---- the description window (F3), as its own menu has them -------------------------------
    /// "Remember window position" (Ditto `RememberDescPos` = FALSE).
    pub remember_position: bool,
    /// "Size window to content" (Ditto `SizeDescWindowToContent` = TRUE). Off: it has the size it
    /// had last.
    pub size_to_content: bool,
    /// "Scale images to fit window" (Ditto `ScaleImagesToDescWindow` = TRUE).
    pub scale_images: bool,
    /// "Hide description window on mouse clip selection" (Ditto `MouseClickHidesDescription` = TRUE).
    pub hide_on_click: bool,
    /// "Wrap Text" (Ditto `WrapDescriptionText` = FALSE).
    pub wrap_text: bool,
    /// Where it was last, in pixels of the screen (Ditto `DescWndX`, `DescWndY`).
    pub position: Option<(i32, i32)>,
    /// How large it was last, at 100 % interface size (Ditto `DescWndCX`, `DescWndCY` = 300).
    pub size: (u32, u32),

    // ---- editing clips -----------------------------------------------------------------------
    /// "Update clip description on save?" (Ditto `UpdateDescWhenSaving` = TRUE).
    pub update_description: bool,
    /// The program that text is edited with; none: the editor of Ditto-RS (Ditto `TextEditorPath`).
    pub text_editor: String,
    /// The same for formatted text (Ditto `RTFEditorPath`).
    pub rtf_editor: String,
    /// The program that pictures are edited with; none: the one the system has for them (Ditto
    /// `ImageEditorPath`).
    pub image_editor: String,
    /// What changes in a file this soon after it was opened is not the user's doing (Ditto
    /// `ClipEditSaveDelayAfterLoadSeconds` = 3).
    pub save_delay_after_load_seconds: u32,
    /// A file that has not changed for this long has been saved (Ditto
    /// `ClipEditSaveDelayAfterSaveSeconds` = 3).
    pub save_delay_after_save_seconds: u32,

    // ---- the database ------------------------------------------------------------------------
    /// "Database Path", as it was typed (Ditto `DBPath3`). Empty: in the data folder.
    pub database_path: String,
}

impl Default for ViewerSettings {
    fn default() -> Self {
        Self {
            remember_position: false,
            size_to_content: true,
            scale_images: true,
            hide_on_click: true,
            wrap_text: false,
            position: None,
            size: (300, 300),
            update_description: true,
            text_editor: String::new(),
            rtf_editor: String::new(),
            image_editor: String::new(),
            save_delay_after_load_seconds: 3,
            save_delay_after_save_seconds: 3,
            database_path: String::new(),
        }
    }
}

/// A path without spaces around it and without the quotes that "Copy as path" on Windows puts there.
fn tidy_path(path: &mut String) {
    let tidied = path.trim();
    let tidied = tidied.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(tidied).trim();
    if tidied != path.as_str() {
        *path = tidied.to_string();
    }
}

impl ViewerSettings {
    pub fn normalize(&mut self) {
        self.size = (self.size.0.clamp(DESCRIPTION_MIN.0 as u32, 6000), self.size.1.clamp(DESCRIPTION_MIN.1 as u32, 6000));
        self.save_delay_after_load_seconds = self.save_delay_after_load_seconds.min(MAX_DELAY_SECONDS);
        self.save_delay_after_save_seconds = self.save_delay_after_save_seconds.min(MAX_DELAY_SECONDS);
        for path in [&mut self.text_editor, &mut self.rtf_editor, &mut self.image_editor, &mut self.database_path] {
            tidy_path(path);
        }
    }

    /// What the options window saves, with what is not its own left as it is: the place of the
    /// database, which is changed by a command that moves to it, and where the description window
    /// was last.
    pub fn saved_by_options(self, now: &ViewerSettings) -> ViewerSettings {
        ViewerSettings { database_path: now.database_path.clone(), position: now.position, size: now.size, ..self }
    }
}

/// A part of the screen: its upper left corner, its width and its height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// How large a description window is for what it shows, `content` (Ditto: `GetBoundsRect` and then
/// `Show`, with "Size window to content"): room for scroll bars, and more than twice as large each
/// way, so that the text does not touch the edges and a long line is not all there is to see.
pub fn size_for(content: (f64, f64), picture: bool) -> (f64, f64) {
    /// Ditto's margins around a text, and the width of a scroll bar.
    const MARGINS: f64 = 5.0;
    const SCROLL_BAR: f64 = 17.0;
    const ROOM: f64 = 20.0;
    const NARROWEST: f64 = 500.0;
    let bounds = |side: f64| if picture { side + SCROLL_BAR } else { side + MARGINS + SCROLL_BAR + ROOM };
    let (w, h) = (bounds(content.0), bounds(content.1));
    ((w * 2.25).floor().max(NARROWEST), (h * 2.25).floor())
}

/// Where a window of `size` opens that has its upper left corner at `point`: what would be off the
/// screen is cut off (Ditto: `Show`, with "Size window to content"). `least` is what has to stay
/// of it; a list at the edge of the screen would otherwise leave a strip of nothing.
pub fn cut_to_screen(point: (f64, f64), size: (f64, f64), least: (f64, f64), screen: Area) -> Area {
    const EDGE: f64 = 5.0;
    let along = |at: f64, long: f64, least: f64, from: f64, room: f64| {
        let start = if at < from { from + EDGE } else { at };
        let end = from + room - EDGE;
        let least = least.min(long).min(room);
        let start = start.min(end - least).max(from);
        (start, long.min(end - start).max(least))
    };
    let (x, w) = along(point.0, size.0, least.0, screen.x, screen.w);
    let (y, h) = along(point.1, size.1, least.1, screen.y, screen.h);
    Area { x, y, w, h }
}

/// Where a window of `size` opens that keeps it: moved back inside the screen, and never larger
/// (Ditto: `EnsureWindowVisible`).
pub fn kept_on_screen(point: (f64, f64), size: (f64, f64), screen: Area) -> Area {
    let along = |at: f64, long: f64, from: f64, room: f64| {
        let long = long.min(room);
        (at.clamp(from, from + room - long), long)
    };
    let (x, w) = along(point.0, size.0, screen.x, screen.w);
    let (y, h) = along(point.1, size.1, screen.y, screen.h);
    Area { x, y, w, h }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    const SCREEN: Area = Area { x: 0.0, y: 25.0, w: 1512.0, h: 919.0 };

    #[test]
    fn the_defaults_are_dittos() {
        let s = ViewerSettings::default();
        assert!(!s.remember_position && s.size_to_content && s.scale_images && s.hide_on_click && !s.wrap_text);
        assert!(s.update_description);
        assert_eq!((s.size, s.position), ((300, 300), None));
        assert_eq!((s.save_delay_after_load_seconds, s.save_delay_after_save_seconds), (3, 3));
        assert!([&s.text_editor, &s.rtf_editor, &s.image_editor, &s.database_path].iter().all(|p| p.is_empty()));
        // Settings of an earlier version have none of them.
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7}"#).unwrap();
        assert_eq!(old.viewer, s);
        let partly: Settings = serde_json::from_str(r#"{"viewer": {"wrap_text": true}}"#).unwrap();
        assert_eq!(partly.viewer, ViewerSettings { wrap_text: true, ..s });
    }

    #[test]
    fn what_cannot_be_is_put_right() {
        let mut s = Settings {
            viewer: ViewerSettings {
                size: (0, 100_000),
                text_editor: " \"C:\\Program Files\\Editor\\editor.exe\" ".into(),
                rtf_editor: "\"".into(),
                image_editor: "\n/usr/bin/gimp ".into(),
                database_path: "  ~/clips.db ".into(),
                save_delay_after_load_seconds: 1_000_000,
                save_delay_after_save_seconds: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        s.normalize();
        let v = &s.viewer;
        assert_eq!(v.size, (260, 6000));
        assert_eq!((v.text_editor.as_str(), v.rtf_editor.as_str(), v.image_editor.as_str(), v.database_path.as_str()), ("C:\\Program Files\\Editor\\editor.exe", "\"", "/usr/bin/gimp", "~/clips.db"));
        assert_eq!((v.save_delay_after_load_seconds, v.save_delay_after_save_seconds), (3600, 0));
        let before = s.clone();
        s.normalize();
        assert_eq!(s, before, "once is enough");
    }

    #[test]
    fn the_options_window_does_not_move_the_database() {
        let now = ViewerSettings { database_path: "/new/clips.db".into(), position: Some((10, 20)), size: (400, 500), ..Default::default() };
        // What the window has had open since before the database was moved.
        let drawn = ViewerSettings { wrap_text: true, text_editor: "/usr/bin/vim".into(), ..Default::default() };
        let saved = drawn.saved_by_options(&now);
        assert_eq!(saved, ViewerSettings { wrap_text: true, text_editor: "/usr/bin/vim".into(), ..now });
    }

    #[test]
    fn the_window_is_larger_than_its_content() {
        // One short line: 500 wide, and as high as Ditto's is for it.
        assert_eq!(size_for((60.0, 17.0), false), (500.0, 132.0));
        assert_eq!(size_for((400.0, 1700.0), false), (994.0, 3919.0));
        // A picture: its own size and the scroll bars.
        assert_eq!(size_for((960.0, 540.0), true), (2198.0, 1253.0));
        assert_eq!(size_for((16.0, 16.0), true), (500.0, 74.0));
    }

    #[test]
    fn what_is_off_the_screen_is_cut_off() {
        let least = (260.0, 140.0);
        let at = |x, y, w, h| cut_to_screen((x, y), (w, h), least, SCREEN);
        assert_eq!(at(100.0, 200.0, 500.0, 132.0), Area { x: 100.0, y: 200.0, w: 500.0, h: 132.0 });
        assert_eq!(at(900.0, 600.0, 2198.0, 1253.0), Area { x: 900.0, y: 600.0, w: 607.0, h: 339.0 });
        assert_eq!(at(-50.0, 3.0, 500.0, 132.0), Area { x: 5.0, y: 30.0, w: 500.0, h: 132.0 });
        // A list at the lower right: a part of the window stays, and it is no smaller than that.
        assert_eq!(at(1400.0, 900.0, 994.0, 400.0), Area { x: 1247.0, y: 799.0, w: 260.0, h: 140.0 });
        assert_eq!(at(1400.0, 900.0, 994.0, 40.0), Area { x: 1247.0, y: 899.0, w: 260.0, h: 40.0 }, "what is small anyway");
        // A screen smaller than that.
        let tiny = Area { x: 10.0, y: 10.0, w: 200.0, h: 100.0 };
        assert_eq!(cut_to_screen((50.0, 50.0), (500.0, 400.0), least, tiny), Area { x: 10.0, y: 10.0, w: 200.0, h: 100.0 });
        // A screen to the left of the main one.
        let left = Area { x: -1920.0, y: 0.0, w: 1920.0, h: 1080.0 };
        assert_eq!(cut_to_screen((-300.0, 100.0), (500.0, 132.0), least, left), Area { x: -300.0, y: 100.0, w: 295.0, h: 132.0 });
    }

    #[test]
    fn a_window_that_keeps_its_size_is_moved_back() {
        assert_eq!(kept_on_screen((100.0, 100.0), (300.0, 300.0), SCREEN), Area { x: 100.0, y: 100.0, w: 300.0, h: 300.0 });
        assert_eq!(kept_on_screen((1400.0, 900.0), (300.0, 300.0), SCREEN), Area { x: 1212.0, y: 644.0, w: 300.0, h: 300.0 });
        assert_eq!(kept_on_screen((-400.0, -400.0), (300.0, 300.0), SCREEN), Area { x: 0.0, y: 25.0, w: 300.0, h: 300.0 });
        assert_eq!(kept_on_screen((0.0, 0.0), (5000.0, 5000.0), SCREEN), Area { x: 0.0, y: 25.0, w: 1512.0, h: 919.0 });
    }
}
