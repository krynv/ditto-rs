//! How the quick-paste window looks, where it opens and what becomes of it when it loses the
//! keyboard (Ditto: `CQPasteWnd`, `CWndEx`, `CDittoWindow`, `CQuickPaste::ShowQPasteWnd` and the
//! options that go with them).
//!
//! Here are the options, the `window` field of [`crate::Settings`], and what can be worked out
//! without a window: how far it is seen through, where it belongs on the screen, what is left of
//! it when it is rolled up.
//!
//! Most defaults are Ditto's. Where Ditto's would change how Ditto-RS has always looked, the
//! default is what it looked like: the caption is at the top, the window opens at the mouse, the
//! numbers of the first ten clips are 11 pixels high, the scroll bar is there all the time and no
//! colours are drawn beside the clips that name one.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// The side of the window that its caption is on (Ditto: `CaptionPos`, "View Caption Bar On").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionSide {
    #[default]
    Top,
    Right,
    Bottom,
    Left,
}

/// What a double click on the caption does (Ditto: `DoubleClickingOnCaptionDoes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionDoubleClick {
    /// "Toggles Always on Top".
    #[default]
    AlwaysOnTop,
    /// "Rolls-up Window".
    RollUp,
    /// "Toggles Always Show Description". Ditto's window does what "View Full Description" does.
    Description,
}

/// The thickness of the caption without a theme, in CSS pixels (`.titlebar` of popup.css).
pub const CAPTION_SIZE: i32 = 34;
/// The border around the window's page, on each side.
pub const BORDER: i32 = 1;
/// The caption of a window that is rolled up opens it again once the mouse has been over it, at
/// the earliest this long after it was rolled up and this long after the mouse came (Ditto:
/// `AutoMaxDelaySeconds`, `TimeBeforeExpandWindow`).
pub const EXPAND_AFTER_MS: u64 = 2000;
pub const EXPAND_DELAY_MS: u64 = 250;
/// How often a window that stays open looks for the program a clip would be pasted into (Ditto:
/// `FocusWndTimerTimeout`).
pub const TARGET_INTERVAL_MS: u64 = 2000;

const MAX_TEXT_CHARS: usize = 200;
const FIRST_TEN_FONT_SIZES: std::ops::RangeInclusive<u32> = 4..=40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowSettings {
    /// "Transparency enabled" (Ditto `EnableTransparency` = FALSE).
    pub transparency: bool,
    /// "Transparency percentage": how much is seen through (Ditto `TransparencyPercent` = 14).
    pub transparency_percent: u32,
    /// Ditto's caption is on the right unless its user has another wish.
    pub caption: CaptionSide,
    pub caption_double_click: CaptionDoubleClick,
    /// "Auto Roll-up": a window that stays open is rolled up when it loses the keyboard, or has
    /// pasted (Ditto `AutoHide` = FALSE).
    pub auto_roll_up: bool,
    /// "Do not hide Ditto window on deactivate" (Ditto `DoNotHideOnDeactivate` = FALSE). Unlike one
    /// that is kept open, such a window is not on top of the others.
    pub stay_on_deactivate: bool,
    /// The theme file, by its name without ".xml". Empty: none (Ditto `Theme2`).
    pub theme: String,
    /// "Display Font" (Ditto `DisplayFont6` = Segoe UI). Empty: the fonts of the interface.
    pub font_family: String,
    pub font_bold: bool,
    pub font_italic: bool,
    /// Popup position "At Caret", which is Ditto's default. It goes before `popup_position`, which
    /// an older version of Ditto-RS keeps to.
    pub at_caret: bool,
    /// "Center window below cursor or caret" (Ditto `CenterWindowBelowCursorOrCaret` = FALSE).
    pub centre_below: bool,
    /// "Ensure entire window is visible" (Ditto `EnsureEntireWindowCanBeSeen` = TRUE).
    pub ensure_visible: bool,
    /// "Draw swatch for hex, RGB, and HSL colors" (Ditto `DrawCopiedColorCode` = TRUE).
    pub draw_swatches: bool,
    /// "Always show scroll bar" (Ditto `ShowScrollBar` = FALSE).
    pub always_show_scroll_bar: bool,
    /// "Use modern scroll bar" (Ditto `UseModernScrollBar` = TRUE). Off: the one of the system.
    pub modern_scroll_bar: bool,
    /// "First ten hot keys start index": the number beside the first clip (Ditto
    /// `FirstTenHotKeysStart` = 1). It changes what is shown, not which keys paste.
    pub first_ten_start: i32,
    /// "First ten hot keys font size" (Ditto `FirstTenHotKeysFontSize` = 5 points), in pixels.
    pub first_ten_font_size: u32,
    /// "Revert to top level group on close" (Ditto `RevertToTopLevelGroup` = FALSE).
    pub revert_to_top_group: bool,
    /// "Maintain search view" (Ditto `MaintainSearchView` = FALSE).
    pub maintain_search_view: bool,
    /// "Open to group same as active exe" (Ditto `OpenToGroupByActiveExe` = FALSE).
    pub open_to_active_group: bool,
    /// "Show in taskbar" (Ditto `ShowInTaskBar` = FALSE). Where there is a taskbar.
    pub show_in_taskbar: bool,
    /// "Hide taskbar icon when Ditto window closes" (Ditto `HideTaskbarIconOnClose` = TRUE).
    pub hide_taskbar_icon_on_close: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            transparency: false,
            transparency_percent: 14,
            caption: CaptionSide::Top,
            caption_double_click: CaptionDoubleClick::AlwaysOnTop,
            auto_roll_up: false,
            stay_on_deactivate: false,
            theme: String::new(),
            font_family: String::new(),
            font_bold: false,
            font_italic: false,
            at_caret: false,
            centre_below: false,
            ensure_visible: true,
            draw_swatches: false,
            always_show_scroll_bar: true,
            modern_scroll_bar: true,
            first_ten_start: 1,
            first_ten_font_size: 11,
            revert_to_top_group: false,
            maintain_search_view: false,
            open_to_active_group: false,
            show_in_taskbar: false,
            hide_taskbar_icon_on_close: true,
        }
    }
}

/// A value that is damaged, or of a version that knows more choices, costs nothing but itself: it
/// is left at its default and the others are read.
impl<'de> Deserialize<'de> for WindowSettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_value(&Value::deserialize(deserializer)?))
    }
}

impl WindowSettings {
    fn from_value(value: &Value) -> Self {
        fn take<T: DeserializeOwned>(value: &Value, name: &str, place: &mut T) {
            if let Some(read) = value.get(name).and_then(|v| T::deserialize(v).ok()) {
                *place = read;
            }
        }
        macro_rules! read {
            ($($name:ident)*) => {{
                let mut settings = Self::default();
                $(take(value, stringify!($name), &mut settings.$name);)*
                settings
            }};
        }
        let mut settings = read!(
            transparency transparency_percent caption caption_double_click auto_roll_up stay_on_deactivate theme font_family font_bold
            font_italic at_caret centre_below ensure_visible draw_swatches always_show_scroll_bar modern_scroll_bar first_ten_start
            first_ten_font_size revert_to_top_group maintain_search_view open_to_active_group show_in_taskbar hide_taskbar_icon_on_close
        );
        settings.normalize();
        settings
    }

    /// Bring a hand-edited or damaged value into shape.
    pub fn normalize(&mut self) {
        self.transparency_percent = self.transparency_percent.min(100);
        self.first_ten_start = self.first_ten_start.clamp(-1000, 1000);
        self.first_ten_font_size = self.first_ten_font_size.clamp(*FIRST_TEN_FONT_SIZES.start(), *FIRST_TEN_FONT_SIZES.end());
        for text in [&mut self.theme, &mut self.font_family] {
            let usable = text.chars().count() <= MAX_TEXT_CHARS && !text.chars().any(char::is_control);
            *text = if usable { text.trim().to_string() } else { String::new() };
        }
    }

    /// How much of the window covers what is behind it, 255 being all of it (Ditto:
    /// `CQPasteWnd::SetCurrentTransparency`).
    pub fn opacity(&self) -> u8 {
        if !self.transparency {
            return u8::MAX;
        }
        // The fraction is cut off, as Ditto does it.
        u8::MAX - (f64::from(self.transparency_percent.min(100)) / 100.0 * 255.0) as u8
    }
}

// ---- where the window opens -------------------------------------------------------------------

/// A part of the screen, in pixels (on a Mac: in points).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    fn right(self) -> i32 {
        self.x + self.w
    }

    fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub fn centre(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The size of what the two have in common, and how far they are apart if that is nothing.
    fn nearness(self, other: Rect) -> (i64, std::cmp::Reverse<i64>) {
        let gap = |a0: i32, a1: i32, b0: i32, b1: i32| i64::from((b0 - a1).max(a0 - b1));
        let (across, down) = (gap(self.x, self.right(), other.x, other.right()), gap(self.y, self.bottom(), other.y, other.bottom()));
        let shared = if across < 0 && down < 0 { across * down } else { 0 };
        (shared, std::cmp::Reverse(across.max(0).pow(2) + down.max(0).pow(2)))
    }
}

/// What the window opens at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// The end of the text caret, just below it.
    Caret((i32, i32)),
    Cursor((i32, i32)),
    /// The middle of a window or a screen: where there is no caret to be found.
    MiddleOf(Rect),
    /// Where the window was last.
    Corner((i32, i32)),
}

/// Keeps the mouse from being over the window, which would show what it has to say about a clip.
const BESIDE_CURSOR: i32 = 2;

impl Spot {
    /// The corner of a window of this size that opens here (Ditto: `CQuickPaste::ShowQPasteWnd`).
    /// `below`: its middle is below the cursor or the caret.
    pub fn corner(self, (w, h): (i32, i32), below: bool) -> (i32, i32) {
        let aside = |x: i32| if below { x - w / 2 } else { x };
        match self {
            Spot::Caret((x, y)) => (aside(x), y),
            Spot::Cursor((x, y)) => (aside(x + BESIDE_CURSOR), y + BESIDE_CURSOR),
            Spot::MiddleOf(rect) => (rect.centre().0 - w / 2, rect.centre().1 - h / 2),
            Spot::Corner(corner) => corner,
        }
    }

    /// The point that decides which screen the window opens on.
    pub fn point(self) -> (i32, i32) {
        match self {
            Spot::Caret(point) | Spot::Cursor(point) | Spot::Corner(point) => point,
            Spot::MiddleOf(rect) => rect.centre(),
        }
    }
}

/// Which of these screens a rectangle is on: the one with most of it, or else the nearest.
pub fn screen_of(rect: Rect, screens: &[Rect]) -> Option<usize> {
    (0..screens.len()).max_by_key(|&i| (rect.nearness(screens[i]), std::cmp::Reverse(i)))
}

/// The window moved as far as it has to be to be on its screen with all of it, and made smaller if
/// the screen is (Ditto: `EnsureWindowVisible`).
pub fn bring_into_view(window: Rect, screen: Rect) -> Rect {
    let fit = |at: i32, size: i32, from: i32, room: i32| {
        let size = size.min(room);
        (at.clamp(from, from + room - size), size)
    };
    let (x, w) = fit(window.x, window.w, screen.x, screen.w);
    let (y, h) = fit(window.y, window.h, screen.y, screen.h);
    Rect { x, y, w, h }
}

// ---- rolled up --------------------------------------------------------------------------------

impl CaptionSide {
    /// What is left of a window that is rolled up: its caption (Ditto: `CDittoWindow::MinMaxWindow`).
    pub fn rolled_up(self, full: Rect, thickness: i32) -> Rect {
        match self {
            CaptionSide::Top => Rect { h: thickness, ..full },
            CaptionSide::Bottom => Rect { y: full.bottom() - thickness, h: thickness, ..full },
            CaptionSide::Left => Rect { w: thickness, ..full },
            CaptionSide::Right => Rect { x: full.right() - thickness, w: thickness, ..full },
        }
    }

    /// The window that `full` was before it was rolled up, where its caption is `now`: it may have
    /// been moved meanwhile, and made longer or shorter.
    pub fn unrolled(self, now: Rect, full: Rect) -> Rect {
        match self {
            CaptionSide::Top => Rect { h: full.h, ..now },
            CaptionSide::Bottom => Rect { y: now.bottom() - full.h, h: full.h, ..now },
            CaptionSide::Left => Rect { w: full.w, ..now },
            CaptionSide::Right => Rect { x: now.right() - full.w, w: full.w, ..now },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn the_defaults_are_dittos_or_what_the_window_has_always_looked_like() {
        let w = WindowSettings::default();
        // Ditto's (Options.cpp).
        assert_eq!((w.transparency, w.transparency_percent, w.auto_roll_up, w.stay_on_deactivate), (false, 14, false, false));
        assert_eq!((w.centre_below, w.ensure_visible, w.modern_scroll_bar, w.first_ten_start), (false, true, true, 1));
        assert_eq!((w.revert_to_top_group, w.maintain_search_view, w.open_to_active_group), (false, false, false));
        assert_eq!((w.show_in_taskbar, w.hide_taskbar_icon_on_close, w.theme.as_str()), (false, true, ""));
        assert_eq!(w.caption_double_click, CaptionDoubleClick::AlwaysOnTop);
        // Not Ditto's: these would change the look of the window.
        assert_eq!((w.caption, w.at_caret, w.draw_swatches, w.always_show_scroll_bar, w.first_ten_font_size), (CaptionSide::Top, false, false, true, 11));
        assert_eq!(Settings::default().window, w);
        assert_eq!(w.opacity(), 255);
    }

    #[test]
    fn every_option_is_written_and_read_back() {
        let names: Vec<String> = serde_json::to_value(WindowSettings::default()).unwrap().as_object().unwrap().keys().cloned().collect();
        assert_eq!(names.len(), 23);
        for name in names {
            let mut value = serde_json::to_value(WindowSettings::default()).unwrap();
            let other = match &value[&name] {
                Value::Bool(b) => Value::Bool(!b),
                Value::Number(n) => Value::from(n.as_i64().unwrap() + 1),
                Value::String(s) if s == "top" => "left".into(),
                Value::String(s) if s == "always_on_top" => "roll_up".into(),
                Value::String(_) => "Nord".into(),
                other => panic!("{name}: {other}"),
            };
            value[&name] = other.clone();
            let read: WindowSettings = serde_json::from_value(value.clone()).unwrap();
            assert_ne!(read, WindowSettings::default(), "{name} is not read");
            assert_eq!(serde_json::to_value(&read).unwrap(), value, "{name}");
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            let settings = Settings { window: read, ..Settings::default() };
            settings.save(&path).unwrap();
            assert_eq!(Settings::load(&path), settings);
        }
    }

    #[test]
    fn a_damaged_option_costs_nothing_but_itself() {
        for broken in ["null", "1", "true", r#""text""#, "[]", "{}", r#"{"caption": null}"#, r#"{"caption": "diagonal"}"#, r#"{"caption": 3, "transparency": "yes"}"#, r#"{"theme": ["a"], "first_ten_start": "1"}"#, r#"{"first_ten_font_size": -4, "transparency_percent": 1.5}"#, r#"{"of_the_future": {"x": 1}}"#] {
            let json = format!(r#"{{"max_entries": 7, "window": {broken}, "font_size": 20}}"#);
            let settings: Settings = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{json}: {e}"));
            assert_eq!((settings.max_entries, settings.font_size), (7, 20), "{broken}");
            assert_eq!(settings.window, WindowSettings::default(), "{broken}");
        }
        let mixed: WindowSettings = serde_json::from_str(r#"{"caption": "diagonal", "draw_swatches": true, "theme": 5, "at_caret": true}"#).unwrap();
        assert_eq!(mixed, WindowSettings { draw_swatches: true, at_caret: true, ..Default::default() });
    }

    #[test]
    fn settings_of_older_versions_have_the_defaults() {
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7, "theme": "dark"}"#).unwrap();
        assert_eq!(old.window, WindowSettings::default());
    }

    #[test]
    fn options_are_kept_in_range() {
        let mut w = WindowSettings { transparency_percent: 500, first_ten_start: i32::MIN, first_ten_font_size: 0, theme: "  Nord ".into(), font_family: "A\u{7}B".into(), ..Default::default() };
        w.normalize();
        assert_eq!((w.transparency_percent, w.first_ten_start, w.first_ten_font_size, w.theme.as_str(), w.font_family.as_str()), (100, -1000, 4, "Nord", ""));
        let mut w = WindowSettings { first_ten_font_size: 400, theme: "x".repeat(201), font_family: "é".repeat(200), ..Default::default() };
        w.normalize();
        assert_eq!((w.first_ten_font_size, w.theme.as_str(), w.font_family.chars().count()), (40, "", 200));
    }

    #[test]
    fn the_window_is_seen_through_as_far_as_ditto_lets_it() {
        let opacity = |percent| WindowSettings { transparency: true, transparency_percent: percent, ..Default::default() }.opacity();
        // 255 - (int)(percent / 100 * 255)
        for (percent, expected) in [(0, 255), (5, 243), (10, 230), (14, 220), (15, 217), (20, 204), (25, 192), (30, 179), (35, 166), (40, 153), (50, 128), (99, 3), (100, 0), (1000, 0)] {
            assert_eq!(opacity(percent), expected, "{percent} %");
        }
        assert_eq!(WindowSettings { transparency: false, transparency_percent: 100, ..Default::default() }.opacity(), 255);
    }

    const SCREEN: Rect = Rect { x: 0, y: 25, w: 1512, h: 900 };
    const SIZE: (i32, i32) = (420, 520);

    #[test]
    fn the_window_opens_at_the_caret_the_cursor_or_where_it_was() {
        assert_eq!(Spot::Caret((300, 200)).corner(SIZE, false), (300, 200));
        assert_eq!(Spot::Caret((300, 200)).corner(SIZE, true), (90, 200));
        assert_eq!(Spot::Cursor((300, 200)).corner(SIZE, false), (302, 202));
        assert_eq!(Spot::Cursor((300, 200)).corner(SIZE, true), (92, 202));
        for below in [false, true] {
            assert_eq!(Spot::Corner((7, 9)).corner(SIZE, below), (7, 9));
            // No caret: in the middle of the window that has the keyboard, or of the screen.
            assert_eq!(Spot::MiddleOf(Rect::new(100, 100, 800, 600)).corner(SIZE, below), (290, 140));
            assert_eq!(Spot::MiddleOf(SCREEN).corner(SIZE, below), (546, 215));
        }
    }

    #[test]
    fn a_window_that_sticks_out_is_moved_into_its_screen() {
        let into = |x, y, w, h| bring_into_view(Rect::new(x, y, w, h), SCREEN);
        assert_eq!(into(300, 200, 420, 520), Rect::new(300, 200, 420, 520));
        assert_eq!(into(-50, 0, 420, 520), Rect::new(0, 25, 420, 520));
        assert_eq!(into(1400, 800, 420, 520), Rect::new(1092, 405, 420, 520));
        assert_eq!(into(5000, -5000, 420, 520), Rect::new(1092, 25, 420, 520));
        // Larger than the screen: as large as the screen.
        assert_eq!(into(-10, 500, 2000, 2000), SCREEN);
    }

    #[test]
    fn the_screen_is_the_one_with_most_of_the_window_or_the_nearest() {
        let screens = [SCREEN, Rect::new(1512, 0, 1920, 1080), Rect::new(0, -1080, 1512, 1080)];
        let on = |x, y| screen_of(Rect::new(x, y, 420, 520), &screens);
        assert_eq!(on(300, 200), Some(0));
        assert_eq!(on(1400, 200), Some(1), "most of it is on the second");
        assert_eq!(on(1200, 200), Some(0));
        assert_eq!(on(300, -400), Some(2));
        assert_eq!(on(9000, 400), Some(1), "on none of them: the nearest");
        assert_eq!(on(-9000, 400), Some(0));
        assert_eq!(on(0, 1500), Some(0));
        assert_eq!(on(1300, 1500), Some(1));
        assert_eq!(screen_of(SCREEN, &[]), None);
        // Equal ones: the first.
        assert_eq!(screen_of(Rect::new(0, 0, 10, 10), &[SCREEN, SCREEN]), Some(0));
        assert!(SCREEN.contains((0, 25)) && !SCREEN.contains((0, 24)) && !SCREEN.contains((1512, 25)));
    }

    #[test]
    fn a_window_is_rolled_up_to_its_caption_and_back() {
        let full = Rect::new(100, 200, 420, 520);
        for (side, rolled) in [
            (CaptionSide::Top, Rect::new(100, 200, 420, 36)),
            (CaptionSide::Bottom, Rect::new(100, 684, 420, 36)),
            (CaptionSide::Left, Rect::new(100, 200, 36, 520)),
            (CaptionSide::Right, Rect::new(484, 200, 36, 520)),
        ] {
            assert_eq!(side.rolled_up(full, 36), rolled, "{side:?}");
            assert_eq!(side.unrolled(rolled, full), full, "{side:?}");
            // Moved meanwhile: it opens from where its caption is now.
            let moved = Rect { x: rolled.x + 50, y: rolled.y - 30, ..rolled };
            assert_eq!(side.unrolled(moved, full), Rect { x: 150, y: 170, ..full }, "{side:?}");
        }
        // Made longer meanwhile: that stays.
        assert_eq!(CaptionSide::Top.unrolled(Rect::new(100, 200, 600, 36), full), Rect::new(100, 200, 600, 520));
        assert_eq!(CaptionSide::Right.unrolled(Rect::new(484, 200, 36, 300), full), Rect::new(100, 200, 420, 300));
    }

    #[test]
    fn the_interface_knows_the_choices_by_these_names() {
        assert_eq!(serde_json::to_string(&[CaptionSide::Top, CaptionSide::Right, CaptionSide::Bottom, CaptionSide::Left]).unwrap(), r#"["top","right","bottom","left"]"#);
        assert_eq!(serde_json::to_string(&[CaptionDoubleClick::AlwaysOnTop, CaptionDoubleClick::RollUp, CaptionDoubleClick::Description]).unwrap(), r#"["always_on_top","roll_up","description"]"#);
    }
}
