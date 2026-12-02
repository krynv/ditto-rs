//! User options. Defaults follow Ditto's `CGetSetOptions` (Options.cpp) unless noted.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::search::{SearchMode, SearchScopes};

/// Which clipboard formats are captured (Ditto: Options → Supported Types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureFormats {
    pub text: bool,
    pub html: bool,
    pub rtf: bool,
    pub images: bool,
    pub files: bool,
}

impl Default for CaptureFormats {
    fn default() -> Self {
        Self { text: true, html: true, rtf: true, images: true, files: true }
    }
}

/// Where the quick-paste window opens (Ditto: Popup Positioning).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupPosition {
    /// Ditto's default is "At Caret" (`window.at_caret`, see [`Settings::fresh`]). The text caret
    /// cannot be found everywhere, so this is what there is beside it.
    #[default]
    AtCursor,
    AtPreviousPosition,
    CenterOfScreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// Smallest and largest "Interface size", in per cent.
pub const UI_ZOOM_RANGE: std::ops::RangeInclusive<u32> = 50..=300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // ---- General -------------------------------------------------------------------
    /// "Start Ditto on System Startup".
    pub start_on_login: bool,
    /// "Maximum Number of Saved Copies" checkbox, ticked from the start. `GetCheckForMaxEntries` says
    /// off (on in the portable build), but Ditto's first run ticks it for every new user
    /// (`CGetSetOptions::LoadSettings`: no database yet and no copy counted).
    pub limit_entries: bool,
    /// Ditto default: 500, and 100 in a portable copy (`GetMaxEntries`, [`Settings::fresh_portable`]).
    pub max_entries: u32,
    /// "Paste Entries Expire after N Days" (off by default, 5 days).
    pub expire_entries: bool,
    pub expire_days: u32,
    /// Keep identical copies as separate clips (Ditto `AllowDuplicates`, off: a repeated copy
    /// moves the existing clip to the top).
    pub allow_duplicates: bool,
    /// Characters kept for the list description (Ditto `DescTextSize` = 500).
    pub description_chars: u32,
    /// Skip clips larger than this many bytes; 0 = no limit (Ditto `MaxClipSizeInBytes` = 0).
    pub max_clip_bytes: u64,
    /// Ignore a copy that comes this soon after the last one, in milliseconds (Ditto
    /// `SaveClipDelay` = 500). Not shown in the options.
    pub ignore_copies_faster_ms: u64,
    pub capture: CaptureFormats,
    /// The formats added to those of `capture` (Ditto: what its user adds to Supported Types).
    pub custom_formats: crate::custom_formats::CustomFormats,
    /// Only save copies made in these apps; `;`-separated, `*` wildcards (Ditto `CopyAppInclude`).
    pub copy_app_include: String,
    /// Never save copies made in these apps (Ditto `CopyAppExclude`).
    pub copy_app_exclude: String,
    /// Honour "do not record" markers set by password managers (Ditto honours
    /// `Clipboard Viewer Ignore` and `ExcludeClipboardContentFromMonitorProcessing`).
    pub respect_privacy_markers: bool,
    /// Recognise the text in image clips (OCR) so they can be found by searching. Not in Ditto.
    pub read_image_text: bool,

    // ---- Keyboard ------------------------------------------------------------------
    /// Global hotkey that opens the quick-paste window (Ditto `DittoHotKey` 704 = Ctrl+`).
    pub hotkey_activate: String,
    /// Global hotkey that pastes the top clip as plain text (unset by default).
    pub hotkey_text_only_paste: String,
    /// Global hotkeys for positions 1–10 ("Global Hot Keys for Last Ten Items Copied").
    pub position_hotkeys: Vec<String>,
    /// Paste after a position hotkey, otherwise only load the clipboard (Ditto: TRUE).
    pub position_hotkeys_send_paste: bool,
    /// Move a clip to the top when one of those hotkeys pastes it (Ditto `MoveClipsOnGlobal10` =
    /// FALSE: they are for the last items copied, so what they paste stays where it is).
    pub position_hotkeys_move_to_top: bool,
    /// "Use currently selected group in Ditto's UI for last ten copies".
    pub last_ten: crate::last_ten::LastTenSettings,
    /// Move a clip to the top when it is pasted (Ditto `UpdateTimeOnPaste` = TRUE).
    pub move_to_top_on_paste: bool,
    /// The activation hotkey pressed again, with its modifiers still held, moves the selection
    /// down. Letting go of them pastes (Ditto `MoveSelectionOnOpenHotkey` = TRUE).
    pub hotkey_again_moves_selection: bool,

    // ---- Quick paste window ---------------------------------------------------------
    pub popup_position: PopupPosition,
    /// "Text Lines per Clip" (Ditto `LinesPerRow` = 2).
    pub lines_per_clip: u32,
    /// "Show text for first ten copy hot keys" (Ditto: TRUE).
    pub show_quick_paste_numbers: bool,
    /// "Show indicator a clip has been pasted" (Ditto `ShowIfClipWasPasted` = TRUE).
    pub show_pasted_indicator: bool,
    pub show_leading_whitespace: bool,
    pub show_thumbnails: bool,
    /// "Draw RTF Text" (Ditto `DrawRTF` = FALSE).
    pub draw_rtf: bool,
    pub find_as_you_type: bool,
    pub prompt_on_delete: bool,
    /// "Show Clips That are in Groups in Main List" (Ditto `ShowAllClipsInMainList` = TRUE).
    pub show_grouped_in_main: bool,
    /// Send the paste keystroke after choosing a clip (Ditto `SendPasteMessageAfterSelection`).
    pub paste_after_selection: bool,
    /// Separator between clips of a multi-clip paste (Ditto `MultiPasteSeparator` = `[LF]`).
    pub multi_paste_separator: String,
    /// Paste a multi-selection bottom-up, i.e. oldest first (Ditto `MultiPasteReverse` = TRUE).
    pub multi_paste_reverse: bool,
    /// Keep the window open when it loses focus.
    pub keep_open_on_blur: bool,
    /// Long lines wrap in the editor (Ditto `EditWordWrap` = TRUE).
    pub edit_word_wrap: bool,
    pub theme: Theme,
    /// Size of the clip text in the list, in pixels.
    pub font_size: u32,
    /// "Interface size": how much both windows are zoomed, in per cent (text, pictures, icons
    /// and spacing together). Not in Ditto, which relies on the Windows display scale.
    pub ui_zoom: u32,
    /// Size of the quick-paste window at 100 % interface size, in logical pixels.
    pub window_width: u32,
    pub window_height: u32,
    /// Last window position, used by [`PopupPosition::AtPreviousPosition`].
    pub last_position: Option<(i32, i32)>,
    /// Ditto's first run turns "Contains Text Search" on (`CGetSetOptions::LoadSettings`).
    pub search_mode: SearchMode,
    pub search_scopes: SearchScopes,
    /// Delay between giving focus back to the target app and sending the paste keystroke.
    pub paste_delay_ms: u64,
    /// Copy buffers: their hot keys and options (Ditto: Options → Copy Buffers).
    pub copy_buffers: crate::copy_buffer::CopyBufferSettings,
    /// The language of the interface, by its code: "en", "de", "pt-BR" (Ditto `LanguageFile`,
    /// English unless the user chooses another). See [`crate::i18n`].
    pub language: String,
    /// Clip compare: the diff program, if not Ditto-RS's own compare window.
    pub compare: crate::compare::CompareSettings,
    /// The folders clips were last imported from and exported to (Ditto `LastImportDir`,
    /// `LastExportDir`). Not shown in the options.
    pub last_import_dir: String,
    pub last_export_dir: String,

    // ---- Friends -------------------------------------------------------------------
    /// Sending clips to other computers and receiving them (Ditto: the Friends page).
    pub network: crate::net::NetworkSettings,
    /// "On Copy Scripts" and "On Paste Scripts" (Ditto: `CopyScriptsXml`, `PasteScriptsXml`).
    pub scripts: crate::script::Scripts,
    /// The shortcuts of the quick-paste window that were changed (Ditto: Options → Quick Paste
    /// Keyboard).
    pub quick_paste_keyboard: crate::quick_paste_keyboard::QuickPasteKeyboard,
    /// What is kept of a copy and how a paste is sent (Ditto: Advanced options).
    #[serde(deserialize_with = "crate::copy_paste::lenient")]
    pub copy_paste: crate::copy_paste::CopyPasteSettings,
    /// More hot keys, and the mouse clicks among those shortcuts.
    pub hotkeys_more: crate::hotkey_extras::HotkeyExtras,
    /// Dragging clips out of the window and importing the contents of files.
    pub clip_tools: crate::clip_tools::ClipToolsSettings,
    /// The description window, the editors and the place of the database (Ditto: the description
    /// window's menu, the editor's check box, Advanced, Database Path).
    pub viewer: crate::viewer::ViewerSettings,
    /// How the quick-paste window looks, where it opens and what becomes of it when it is left.
    pub window: crate::window_look::WindowSettings,
    /// What Ditto has in its "Advanced" dialog and nowhere else.
    pub advanced: crate::advanced::AdvancedSettings,
    /// Connect To Clipboard as it was last, and the message at start-up.
    pub shell: crate::shell::ShellSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_on_login: false,
            limit_entries: true,
            max_entries: 500,
            expire_entries: false,
            expire_days: 5,
            allow_duplicates: false,
            description_chars: 500,
            max_clip_bytes: 0,
            ignore_copies_faster_ms: 500,
            capture: CaptureFormats::default(),
            custom_formats: Default::default(),
            copy_app_include: "*".into(),
            copy_app_exclude: String::new(),
            respect_privacy_markers: true,
            read_image_text: true,
            hotkey_activate: "Ctrl+Backquote".into(),
            hotkey_text_only_paste: String::new(),
            position_hotkeys: vec![String::new(); 10],
            position_hotkeys_send_paste: true,
            position_hotkeys_move_to_top: false,
            last_ten: Default::default(),
            move_to_top_on_paste: true,
            hotkey_again_moves_selection: true,
            popup_position: PopupPosition::AtCursor,
            lines_per_clip: 2,
            show_quick_paste_numbers: true,
            show_pasted_indicator: true,
            show_leading_whitespace: false,
            show_thumbnails: true,
            draw_rtf: false,
            find_as_you_type: true,
            prompt_on_delete: true,
            show_grouped_in_main: true,
            paste_after_selection: true,
            multi_paste_separator: "[LF]".into(),
            multi_paste_reverse: true,
            keep_open_on_blur: false,
            edit_word_wrap: true,
            theme: Theme::System,
            font_size: 13,
            ui_zoom: 100,
            window_width: 420,
            window_height: 520,
            last_position: None,
            search_mode: SearchMode::Contains,
            search_scopes: SearchScopes::default(),
            paste_delay_ms: 120,
            copy_buffers: Default::default(),
            language: crate::i18n::SOURCE_LANGUAGE.into(),
            compare: crate::compare::CompareSettings::default(),
            last_import_dir: String::new(),
            last_export_dir: String::new(),
            network: crate::net::NetworkSettings::default(),
            scripts: Default::default(),
            quick_paste_keyboard: Default::default(),
            copy_paste: Default::default(),
            hotkeys_more: Default::default(),
            clip_tools: Default::default(),
            viewer: Default::default(),
            window: Default::default(),
            advanced: Default::default(),
            shell: Default::default(),
        }
    }
}

impl Settings {
    /// Load settings, falling back to defaults (with a warning) when missing or invalid.
    pub fn load(path: &Path) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(s) => match serde_json::from_str::<Settings>(&s) {
                Ok(mut settings) => {
                    settings.normalize();
                    settings
                }
                Err(e) => {
                    log::warn!("ignoring invalid settings file {}: {e}", path.display());
                    Settings::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::fresh(),
            Err(e) => {
                log::warn!("cannot read settings file {}: {e}", path.display());
                Settings::default()
            }
        }
    }

    /// What a new user begins with, and what "Reset to Defaults" leads back to. Ditto's window opens
    /// at the text caret, where a system can tell where that is. For those who have had Ditto-RS
    /// longer than that it goes on opening where it did.
    pub fn fresh() -> Settings {
        let mut settings = Settings::default();
        settings.window.at_caret = cfg!(any(target_os = "windows", target_os = "macos"));
        settings
    }

    /// [`Settings::fresh`] for a portable copy (a file named `portable` beside the program): it keeps
    /// 100 clips, as Ditto's portable build does. That build also starts without receiving clips
    /// from friends (`GetDisableRecieve`), as every copy of Ditto-RS does.
    pub fn fresh_portable() -> Settings {
        Settings { max_entries: 100, ..Settings::fresh() }
    }

    /// Save atomically (write a temp file, then rename over the old one).
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Clamp values into sane ranges.
    pub fn normalize(&mut self) {
        self.position_hotkeys.resize(10, String::new());
        self.lines_per_clip = self.lines_per_clip.clamp(1, 5);
        self.description_chars = self.description_chars.clamp(16, 100_000);
        self.font_size = self.font_size.clamp(9, 24);
        self.ui_zoom = self.ui_zoom.clamp(*UI_ZOOM_RANGE.start(), *UI_ZOOM_RANGE.end());
        self.window_width = self.window_width.clamp(260, 6000);
        self.window_height = self.window_height.clamp(200, 6000);
        self.paste_delay_ms = self.paste_delay_ms.min(2000);
        self.expire_days = self.expire_days.max(1);
        self.custom_formats.normalize();
        self.copy_buffers.normalize();
        self.language = crate::i18n::resolve(&self.language).into();
        self.compare.normalize();
        self.network.normalize();
        self.scripts.normalize();
        self.quick_paste_keyboard.normalize();
        self.copy_paste.normalize();
        self.hotkeys_more.normalize();
        self.viewer.normalize();
        self.window.normalize();
        self.advanced.normalize();
        self.shell.normalize();
    }

    /// Whether a copy made in `app` should be saved (Ditto `CopyAppInclude`/`CopyAppExclude`).
    pub fn accepts_app(&self, app: Option<&str>) -> bool {
        let Some(app) = app.map(str::trim).filter(|a| !a.is_empty()) else {
            return true;
        };
        let matches_any = |list: &str| list.split(';').map(str::trim).filter(|p| !p.is_empty()).any(|p| wildcard_match(p, app));
        let include = self.copy_app_include.trim();
        let included = include.is_empty() || matches_any(include);
        included && !matches_any(&self.copy_app_exclude)
    }
}

/// Case-insensitive `*`/`?` wildcard match of a whole string.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("keepass*", "KeePassXC"));
        assert!(wildcard_match("*.exe", "chrome.exe"));
        assert!(!wildcard_match("c?ome.exe", "chrome.exe"));
        assert!(wildcard_match("ch?ome.exe", "chrome.exe"));
        assert!(!wildcard_match("chrome", "chrome.exe"));
    }

    #[test]
    fn interface_size_is_kept_in_range() {
        assert_eq!(Settings::default().ui_zoom, 100);
        for (given, kept) in [(0, 50), (49, 50), (50, 50), (150, 150), (300, 300), (301, 300), (5000, 300)] {
            let mut s = Settings { ui_zoom: given, ..Default::default() };
            s.normalize();
            assert_eq!(s.ui_zoom, kept, "{given}");
        }
        // The window size is kept at 100 %, so it does not depend on the interface size.
        let mut s = Settings { window_width: 2400, window_height: 3000, ui_zoom: 300, ..Default::default() };
        s.normalize();
        assert_eq!((s.window_width, s.window_height), (2400, 3000));
    }

    #[test]
    fn a_new_user_keeps_as_many_clips_as_in_ditto() {
        // Ditto's first run ticks "Maximum Number of Saved Copies", with 500 in its box.
        let fresh = Settings::fresh();
        assert_eq!((fresh.limit_entries, fresh.max_entries), (true, 500));
        // Its portable build has 100 there.
        let portable = Settings::fresh_portable();
        assert_eq!((portable.limit_entries, portable.max_entries), (true, 100));
        assert!(!portable.network.receive, "and receives no clips until that is switched on");
        assert_eq!(Settings { max_entries: 500, ..portable }, fresh, "nothing else differs");
    }

    #[test]
    fn app_filters() {
        let mut s = Settings::default();
        assert!(s.accepts_app(Some("Safari")));
        assert!(s.accepts_app(None));
        s.copy_app_exclude = "1Password*; keepass*".into();
        assert!(!s.accepts_app(Some("1Password 7")));
        assert!(!s.accepts_app(Some("KeePassXC")));
        assert!(s.accepts_app(Some("Terminal")));
        s.copy_app_include = "Terminal;Code".into();
        assert!(s.accepts_app(Some("code")));
        assert!(!s.accepts_app(Some("Safari")));
    }

    #[test]
    fn roundtrip_and_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // A new user's window opens at the caret. An older file says nothing of that, and then it does not.
        assert!(Settings::load(&path) == Settings::fresh());
        std::fs::write(&path, r#"{"popup_position": "at_cursor"}"#).unwrap();
        assert!(Settings::load(&path) == Settings::default() && !Settings::load(&path).window.at_caret);
        assert_eq!(Settings::fresh().window.at_caret, !cfg!(target_os = "linux"));
        let mut s = Settings { max_entries: 42, ..Settings::default() };
        s.position_hotkeys[3] = "Ctrl+Alt+4".into();
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        // Unknown and missing keys are tolerated; out-of-range values are clamped.
        std::fs::write(&path, r#"{"max_entries": 7, "lines_per_clip": 99, "something_new": true}"#).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded.max_entries, 7);
        assert_eq!(loaded.lines_per_clip, 5);
        assert_eq!(loaded.hotkey_activate, "Ctrl+Backquote");
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }
}
