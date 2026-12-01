//! What is kept of a copy and how a paste is sent (Ditto: a good part of its Advanced options): the
//! filters that keep copies out of the history, the sound of a copy, the keystrokes for programs
//! that do not paste with Ctrl+V and the smaller options beside them.

use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize};

use crate::copy_buffer::BufferAction;
use crate::i18n::{Translator, mark};
use crate::model::ClipContent;
use crate::script::regex::{self, SEARCHES, SHORT_TEXT, search_until};
use crate::settings::wildcard_match;
use crate::{picture_file, send_keys};

/// Ditto: `MAX_REGEX_FILTERS`.
pub const MAX_REGEX_FILTERS: usize = 15;
/// How many programs can have keystrokes of their own.
pub const MAX_PROGRAMS: usize = 100;
/// The longest pattern, list of programs and path that are kept.
const MAX_TEXT_CHARS: usize = 10_000;
const MAX_SEPARATOR_CHARS: usize = 50;
/// How long all the filters together may take over one copy.
const FILTER_TIME: Duration = Duration::from_secs(2);

/// One of "Exclude clips by Regular Expressions" (Ditto: `CRegExFilterData`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegexFilter {
    /// A copy whose text matches it, all of the text, is not saved. Empty: there is no filter.
    pub regex: String,
    /// Only copies made in these programs; `;`-separated, `*` wildcards. Empty: in all of them.
    pub process_name: String,
}

impl RegexFilter {
    /// Ditto's `MatchesProcessFilters`. A program that is not known may be any of them.
    fn is_for(&self, app: Option<&str>) -> bool {
        let Some(app) = app.map(str::trim).filter(|app| !app.is_empty()) else { return true };
        let mut programs = listed(&self.process_name).peekable();
        programs.peek().is_none() || programs.any(|program| wildcard_match(program, app))
    }
}

/// The keystrokes of one program (Ditto: the values under `PasteStrings`, `CopyStrings` and
/// `CutStrings` that have its name). An empty one is the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgramStrings {
    pub program: String,
    pub paste: String,
    pub copy: String,
    pub cut: String,
}

/// The `copy_paste` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyPasteSettings {
    /// "Exclude clips by Regular Expressions" (Ditto `RegexFilter_n` and
    /// `RegexFilterByProcessName_n`, all empty).
    pub regex_filters: Vec<RegexFilter>,
    /// "On copy play the sound": a sound file (Ditto `PlaySoundOnCopy`, empty).
    pub sound_on_copy: String,
    /// "Allow back to back duplicates (if allowing duplicates)" (Ditto `AllowBackToBackDuplicates`
    /// = FALSE): the newest clip copied once more is another clip.
    pub allow_back_to_back_duplicates: bool,
    /// "Support all types ignoring supported type list" (Ditto `SupportAllTypes` = FALSE).
    pub support_all_types: bool,
    /// "Ignore CF_DIB when a clip is detected as text content": the programs whose pictures of the
    /// text they copy are left out; `;`-separated (Ditto `IgnoreAnnoyingCFDIB`, empty).
    pub ignore_images_from: String,
    /// "Default paste string", "Default copy string" and "Default cut string" ([`send_keys`]).
    /// An empty one sends nothing.
    pub paste_string: String,
    pub copy_string: String,
    pub cut_string: String,
    /// "Send custom strokes Per Application".
    pub program_strings: Vec<ProgramStrings>,
    /// "Save Multi-Pastes": several clips pasted together become a clip (Ditto `SaveMultiPaste` = 0).
    pub save_multi_pastes: bool,
    /// "Update clip Order on ctrl-c" (Ditto `UpdateClipOrderOnCtrlC` = FALSE).
    pub update_order_on_ctrl_c: bool,
    /// "Slugify Separator" (Ditto `SlugifySeparator` = "-").
    pub slugify_separator: String,
}

/// Ditto's `^{VKEY86}`, `^{VKEY67}` and `^{VKEY88}`: Ctrl with V, C or X by the number of the key,
/// so that they work on a keyboard of any alphabet. On a Mac it is ⌘ that they are pressed with.
pub fn default_string(action: BufferAction) -> &'static str {
    match (action, cfg!(target_os = "macos")) {
        (BufferAction::Paste, false) => "^{VKEY86}",
        (BufferAction::Copy, false) => "^{VKEY67}",
        (BufferAction::Cut, false) => "^{VKEY88}",
        (BufferAction::Paste, true) => "@{VKEY86}",
        (BufferAction::Copy, true) => "@{VKEY67}",
        (BufferAction::Cut, true) => "@{VKEY88}",
    }
}

impl Default for CopyPasteSettings {
    fn default() -> Self {
        Self {
            regex_filters: vec![RegexFilter::default(); MAX_REGEX_FILTERS],
            sound_on_copy: String::new(),
            allow_back_to_back_duplicates: false,
            support_all_types: false,
            ignore_images_from: String::new(),
            paste_string: default_string(BufferAction::Paste).into(),
            copy_string: default_string(BufferAction::Copy).into(),
            cut_string: default_string(BufferAction::Cut).into(),
            program_strings: Vec::new(),
            save_multi_pastes: false,
            update_order_on_ctrl_c: false,
            slugify_separator: "-".into(),
        }
    }
}

/// Read the value in the settings file. One that is damaged is the defaults, which costs the user no
/// other setting.
pub fn lenient<'de, D: Deserializer<'de>>(deserializer: D) -> Result<CopyPasteSettings, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_else(|e| {
        log::warn!("the options of copying and pasting cannot be read: {e}");
        CopyPasteSettings::default()
    }))
}

/// The entries of a list that is written with semicolons.
fn listed(list: &str) -> impl Iterator<Item = &str> {
    list.split(';').map(str::trim).filter(|entry| !entry.is_empty())
}

fn same_program(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Ditto's `MatchesRegEx`: all of the text has to match. A pattern that is no pattern or takes too
/// long matches nothing.
fn matches(pattern: &str, text: &str, deadline: Instant) -> bool {
    let compiled = match regex::compile(pattern, true, true) {
        Ok(compiled) => compiled,
        Err(e) => {
            log::info!("a filter for copies cannot be used: {e}");
            return false;
        }
    };
    if text.len() <= SHORT_TEXT {
        return compiled.is_match(text);
    }
    let text = text.to_string();
    search_until(&SEARCHES, deadline, move || compiled.is_match(&text)).unwrap_or_else(|e| {
        log::warn!("a filter for copies gave no answer: {e:?}");
        false
    })
}

/// What a filter is called, its pattern and its programs (Ditto: "1 Regex" and "1 Process Name").
const FILTER_NAME: &str = mark("{number} Regex");

const STRING_NAMES: [(BufferAction, &str); 3] =
    [(BufferAction::Paste, mark("Default paste string")), (BufferAction::Copy, mark("Default copy string")), (BufferAction::Cut, mark("Default cut string"))];

impl CopyPasteSettings {
    /// Bring values that were loaded or edited into shape.
    pub fn normalize(&mut self) {
        let cut = |text: &mut String, max: usize| {
            if let Some((end, _)) = text.char_indices().nth(max) {
                text.truncate(end);
            }
        };
        self.regex_filters.resize(MAX_REGEX_FILTERS, RegexFilter::default());
        for filter in &mut self.regex_filters {
            cut(&mut filter.regex, MAX_TEXT_CHARS);
            cut(&mut filter.process_name, MAX_TEXT_CHARS);
        }
        // A path copied on Windows with "Copy as path" comes with quotes.
        let path = self.sound_on_copy.trim();
        self.sound_on_copy = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(path).trim().to_string();
        cut(&mut self.sound_on_copy, MAX_TEXT_CHARS);
        cut(&mut self.ignore_images_from, MAX_TEXT_CHARS);
        cut(&mut self.slugify_separator, MAX_SEPARATOR_CHARS);
        for string in [&mut self.paste_string, &mut self.copy_string, &mut self.cut_string] {
            cut(string, send_keys::MAX_CHARS);
        }
        let mut kept: Vec<ProgramStrings> = Vec::new();
        for mut entry in std::mem::take(&mut self.program_strings) {
            entry.program = entry.program.trim().to_string();
            cut(&mut entry.program, MAX_TEXT_CHARS);
            for string in [&mut entry.paste, &mut entry.copy, &mut entry.cut] {
                cut(string, send_keys::MAX_CHARS);
            }
            if !entry.program.is_empty() && kept.len() < MAX_PROGRAMS && !kept.iter().any(|known| same_program(&known.program, &entry.program)) {
                kept.push(entry);
            }
        }
        self.program_strings = kept;
    }

    /// Which filter keeps a copy out of the history, if one does: its number (Ditto:
    /// `CRegExFilterHelper::TextMatchFilters`). `description` is what the clip would be called, which
    /// is the beginning of a long text.
    pub fn excluded_by(&self, app: Option<&str>, description: &str) -> Option<usize> {
        if description.is_empty() {
            return None;
        }
        let deadline = Instant::now() + FILTER_TIME;
        self.regex_filters.iter().position(|filter| !filter.regex.is_empty() && filter.is_for(app) && matches(&filter.regex, description, deadline)).map(|at| at + 1)
    }

    /// Whether the pictures that come with the text of a program's copies are left out (Ditto:
    /// `GetIgnoreAnnoyingCFDIBSet`).
    pub fn ignores_images_from(&self, app: Option<&str>) -> bool {
        app.is_some_and(|app| listed(&self.ignore_images_from).any(|program| same_program(program, app.trim())))
    }

    /// The keystrokes that paste, copy or cut in a program (Ditto: `GetPasteString` and its like).
    pub fn string_for(&self, action: BufferAction, program: Option<&str>) -> &str {
        let own = program.and_then(|program| self.program_strings.iter().find(|entry| same_program(&entry.program, program.trim()))).map(|entry| match action {
            BufferAction::Paste => &entry.paste,
            BufferAction::Copy => &entry.copy,
            BufferAction::Cut => &entry.cut,
        });
        let default = match action {
            BufferAction::Paste => &self.paste_string,
            BufferAction::Copy => &self.copy_string,
            BufferAction::Cut => &self.cut_string,
        };
        own.filter(|string| !string.is_empty()).unwrap_or(default)
    }

    /// What cannot be used of what was entered, in words for the user. It is saved all the same, as
    /// in Ditto, which says nothing.
    pub fn problems(&self, tr: &Translator) -> Vec<String> {
        let patterns = self.regex_filters.iter().enumerate().filter(|(_, filter)| !filter.regex.is_empty());
        let mut problems: Vec<String> = patterns
            .filter_map(|(at, filter)| Some(format!("{}: {}", tr.t_with(FILTER_NAME, &[("number", &(at + 1))]), regex::compile(&filter.regex, true, true).err()?)))
            .collect();
        let mut check = |name: &str, string: &str| {
            let unknown = send_keys::parse(string).unknown;
            if !unknown.is_empty() {
                problems.push(tr.t_with("{name}: {keys} means nothing and is passed over", &[("name", &name), ("keys", &unknown.join(" "))]));
            }
        };
        for (action, name) in STRING_NAMES {
            check(tr.t(name), self.string_for(action, None));
        }
        for entry in &self.program_strings {
            for string in [&entry.paste, &entry.copy, &entry.cut] {
                check(&entry.program, string);
            }
        }
        problems
    }
}

#[cfg(feature = "store")]
impl crate::Settings {
    /// What becomes of a copy that is in the history already (Ditto: `CClip::FindDuplicate`).
    pub fn duplicate_policy(&self) -> crate::store::DuplicatePolicy {
        use crate::store::DuplicatePolicy;
        match (self.allow_duplicates, self.copy_paste.allow_back_to_back_duplicates) {
            (false, _) => DuplicatePolicy::MoveToTop,
            (true, false) => DuplicatePolicy::Allow,
            (true, true) => DuplicatePolicy::Always,
        }
    }
}

// ---- special pastes that are no change of the text ------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialPaste {
    /// "Paste new Guid" (Ditto: `PutGuidOntoClipboard`): a new one, whatever is selected.
    NewGuid,
    /// "Paste as Image" (Ditto: `PasteAsImage`): the picture whose path the clip is.
    AsImage,
}

impl SpecialPaste {
    /// What is pasted in place of `content`. As in Ditto a clip that is not the path of a picture is
    /// pasted as it is.
    pub fn apply(self, content: ClipContent) -> ClipContent {
        match self {
            SpecialPaste::NewGuid => ClipContent::from_text(new_guid()),
            SpecialPaste::AsImage => match content.text().and_then(picture_file::named_by) {
                Some(png) => ClipContent::from_png(png),
                None => content,
            },
        }
    }
}

/// A new GUID, written as Ditto writes it (`NewGuidString`): 32 small hexadecimal digits.
pub fn new_guid() -> String {
    let mut bytes = [0u8; 16];
    if let Err(e) = getrandom::fill(&mut bytes) {
        // Better one that could be had again than none: it is made of the time.
        log::warn!("no random numbers for a GUID: {e}");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        bytes = (now.wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835)).to_be_bytes();
    }
    // A random one (version 4) of the usual kind.
    bytes[6] = bytes[6] & 0x0F | 0x40;
    bytes[8] = bytes[8] & 0x3F | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;
    use crate::model::formats;

    fn with_filters(filters: &[(&str, &str)]) -> CopyPasteSettings {
        let mut settings = CopyPasteSettings::default();
        for (at, (regex, process_name)) in filters.iter().enumerate() {
            settings.regex_filters[at] = RegexFilter { regex: regex.to_string(), process_name: process_name.to_string() };
        }
        settings
    }

    #[test]
    fn the_defaults_are_dittos() {
        let fresh = CopyPasteSettings::default();
        assert_eq!(fresh.regex_filters.len(), 15);
        assert!(fresh.regex_filters.iter().all(|f| *f == RegexFilter::default()));
        assert!(!fresh.allow_back_to_back_duplicates && !fresh.support_all_types && !fresh.save_multi_pastes && !fresh.update_order_on_ctrl_c);
        assert!(fresh.sound_on_copy.is_empty() && fresh.ignore_images_from.is_empty() && fresh.program_strings.is_empty());
        assert_eq!(fresh.slugify_separator, "-");
        let modifier = if cfg!(target_os = "macos") { '@' } else { '^' };
        assert_eq!([&fresh.paste_string, &fresh.copy_string, &fresh.cut_string], [&format!("{modifier}{{VKEY86}}"), &format!("{modifier}{{VKEY67}}"), &format!("{modifier}{{VKEY88}}")]);
        let mut tidied = fresh.clone();
        tidied.normalize();
        assert_eq!(tidied, fresh);
    }

    #[test]
    fn settings_of_older_versions_have_the_defaults_and_new_ones_come_back() {
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7, "allow_duplicates": true}"#).unwrap();
        assert_eq!(old.copy_paste, CopyPasteSettings::default());
        let part: Settings = serde_json::from_str(r#"{"copy_paste": {"save_multi_pastes": true, "regex_filters": [{"regex": "a"}], "something_new": 1}}"#).unwrap();
        assert!(part.copy_paste.save_multi_pastes);
        assert_eq!(part.copy_paste.slugify_separator, "-");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut settings = Settings { copy_paste: with_filters(&[("\\d+", "a.exe")]), ..Settings::default() };
        settings.copy_paste.program_strings = vec![ProgramStrings { program: "cmd.exe".into(), paste: "+{INS}".into(), ..Default::default() }];
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        // A list that is too short or too long has fifteen again.
        std::fs::write(&path, r#"{"copy_paste": {"regex_filters": [{"regex": "a"}]}}"#).unwrap();
        let loaded = Settings::load(&path).copy_paste;
        assert_eq!((loaded.regex_filters.len(), loaded.regex_filters[0].regex.as_str()), (15, "a"));
    }

    #[test]
    fn a_damaged_value_costs_nothing_but_itself() {
        for broken in ["null", "1", "true", r#""text""#, "[]", r#"{"regex_filters": 5}"#, r#"{"program_strings": [1]}"#, r#"{"save_multi_pastes": "yes"}"#] {
            let settings: Settings = serde_json::from_str(&format!(r#"{{"max_entries": 7, "copy_paste": {broken}, "font_size": 20}}"#)).unwrap_or_else(|e| panic!("{broken}: {e}"));
            assert_eq!((settings.max_entries, settings.font_size), (7, 20), "{broken}");
            assert_eq!(settings.copy_paste, CopyPasteSettings::default(), "{broken}");
        }
    }

    #[test]
    fn a_copy_whose_whole_text_matches_is_kept_out() {
        let s = with_filters(&[("\\d{4}", ""), ("secret.*", "")]);
        assert_eq!(s.excluded_by(Some("Safari"), "1234"), Some(1));
        assert_eq!(s.excluded_by(None, "secret plan"), Some(2));
        assert_eq!(s.excluded_by(None, "12345"), None, "all of the text, not a part of it");
        assert_eq!(s.excluded_by(None, "my secret"), None);
        assert_eq!(s.excluded_by(None, "Secret plan"), None, "capitals count");
        assert_eq!(s.excluded_by(None, "secret\nplan"), None, "a dot is no line break");
        assert_eq!(s.excluded_by(None, ""), None);
        assert_eq!(CopyPasteSettings::default().excluded_by(None, "anything"), None);
        // Ditto's regular expressions are those of JavaScript.
        assert_eq!(with_filters(&[("[^]*", "")]).excluded_by(None, "a\nb"), Some(1));
        assert_eq!(with_filters(&[("", "a.exe")]).excluded_by(Some("a.exe"), ""), None, "a program without a pattern is no filter");
    }

    #[test]
    fn a_filter_can_be_for_some_programs_only() {
        let s = with_filters(&[("x", "chrome.exe; Fire*"), ("x", "*"), ("y", "only.exe")]);
        assert_eq!(s.excluded_by(Some("chrome.exe"), "x"), Some(1));
        assert_eq!(s.excluded_by(Some("CHROME.EXE"), "x"), Some(1));
        assert_eq!(s.excluded_by(Some("firefox"), "x"), Some(1));
        assert_eq!(s.excluded_by(Some("other"), "x"), Some(2));
        assert_eq!(s.excluded_by(Some("other"), "y"), None);
        assert_eq!(s.excluded_by(None, "y"), Some(3), "an unknown program may be that one");
        assert_eq!(s.excluded_by(Some("  "), "y"), Some(3));
        assert_eq!(with_filters(&[("x", " ; ;")]).excluded_by(Some("a"), "x"), Some(1), "an empty list is for all");
    }

    #[test]
    fn a_pattern_that_cannot_be_used_keeps_nothing_out_and_is_named() {
        let s = with_filters(&[("(", ""), ("a(?=b)", ""), ("\\1", ""), ("x", "")]);
        assert_eq!(s.excluded_by(None, "("), None);
        assert_eq!(s.excluded_by(None, "x"), Some(4), "the others still work");
        let problems = s.problems(&Translator::new("en"));
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].starts_with("1 Regex: Invalid regular expression: ") && problems[1].starts_with("2 Regex: ") && problems[2].starts_with("3 Regex: "), "{problems:?}");
        assert!(CopyPasteSettings::default().problems(&Translator::new("en")).is_empty());
    }

    #[test]
    fn a_pattern_that_takes_for_ever_does_not_hold_up_a_copy() {
        let s = with_filters(&[("[ab]*a[ab]{2000}", "")]);
        let started = Instant::now();
        let _ = s.excluded_by(None, &"ab".repeat(400_000));
        assert!(started.elapsed() < FILTER_TIME + Duration::from_secs(2), "{:?}", started.elapsed());
    }

    #[test]
    fn the_picture_of_a_programs_text_can_be_left_out() {
        let mut s = CopyPasteSettings::default();
        assert!(!s.ignores_images_from(Some("excel.exe")));
        s.ignore_images_from = "excel.exe; onenote.exe; powerpnt.exe".into();
        for app in ["excel.exe", "EXCEL.EXE", "onenote.exe", "POWERPNT.exe"] {
            assert!(s.ignores_images_from(Some(app)), "{app}");
        }
        assert!(!s.ignores_images_from(Some("winword.exe")) && !s.ignores_images_from(Some("")) && !s.ignores_images_from(None));
    }

    #[test]
    fn a_program_can_have_keystrokes_of_its_own() {
        let mut s = CopyPasteSettings {
            program_strings: vec![ProgramStrings { program: "cmd.exe".into(), paste: "% {DELAY100}ep".into(), ..Default::default() }, ProgramStrings { program: "Terminal".into(), copy: "^+c".into(), cut: "~".into(), ..Default::default() }],
            ..Default::default()
        };
        assert_eq!(s.string_for(BufferAction::Paste, Some("CMD.EXE")), "% {DELAY100}ep");
        assert_eq!(s.string_for(BufferAction::Copy, Some("cmd.exe")), default_string(BufferAction::Copy), "one that is empty is the default");
        assert_eq!(s.string_for(BufferAction::Copy, Some("terminal")), "^+c");
        assert_eq!(s.string_for(BufferAction::Cut, Some("Terminal")), "~");
        assert_eq!(s.string_for(BufferAction::Paste, Some("cmd")), default_string(BufferAction::Paste), "the whole name");
        assert_eq!(s.string_for(BufferAction::Paste, None), default_string(BufferAction::Paste));
        s.paste_string = "+{INS}".into();
        assert_eq!(s.string_for(BufferAction::Paste, Some("Terminal")), "+{INS}");
        s.paste_string.clear();
        assert_eq!(s.string_for(BufferAction::Paste, None), "", "Ditto sends nothing then");
    }

    #[test]
    fn keystrokes_that_mean_nothing_are_named() {
        let mut s = CopyPasteSettings { cut_string: "^{NOPE}x{ALSO}".into(), ..Default::default() };
        s.program_strings = vec![ProgramStrings { program: "cmd.exe".into(), paste: "{INSERT}".into(), copy: "^c".into(), ..Default::default() }];
        assert_eq!(s.problems(&Translator::new("en")), ["Default cut string: {NOPE} {ALSO} means nothing and is passed over", "cmd.exe: {INSERT} means nothing and is passed over"]);
        for action in BufferAction::ALL {
            assert!(send_keys::parse(default_string(action)).unknown.is_empty());
        }
    }

    #[test]
    fn what_was_entered_is_tidied() {
        let entry = |program: &str| ProgramStrings { program: program.into(), ..Default::default() };
        let mut s = CopyPasteSettings {
            regex_filters: vec![RegexFilter { regex: "x".repeat(20_000), process_name: String::new() }; 40],
            sound_on_copy: " \"C:\\Sounds\\ding.wav\" ".into(),
            paste_string: "é".repeat(5000),
            slugify_separator: "-".repeat(500),
            program_strings: [entry(" cmd.exe "), entry(""), entry("   "), entry("CMD.exe"), entry("b")].into_iter().chain((0..500).map(|n| entry(&n.to_string()))).collect(),
            ..Default::default()
        };
        s.normalize();
        assert_eq!((s.regex_filters.len(), s.regex_filters[0].regex.len()), (15, 10_000));
        assert_eq!(s.sound_on_copy, "C:\\Sounds\\ding.wav");
        assert_eq!((s.paste_string.chars().count(), s.slugify_separator.len()), (300, 50));
        assert_eq!((s.program_strings.len(), s.program_strings[0].program.as_str(), s.program_strings[1].program.as_str()), (MAX_PROGRAMS, "cmd.exe", "b"));
        let once = s.clone();
        s.normalize();
        assert_eq!(s, once);
        // A separator of spaces is a separator.
        let mut spaces = CopyPasteSettings { slugify_separator: "  ".into(), ..Default::default() };
        spaces.normalize();
        assert_eq!(spaces.slugify_separator, "  ");
    }

    #[cfg(feature = "store")]
    #[test]
    fn duplicates_back_to_back_are_allowed_only_with_duplicates() {
        use crate::store::DuplicatePolicy;
        let policy = |allow_duplicates, allow_back_to_back_duplicates| {
            Settings { allow_duplicates, copy_paste: CopyPasteSettings { allow_back_to_back_duplicates, ..Default::default() }, ..Default::default() }.duplicate_policy()
        };
        assert_eq!(policy(false, false), DuplicatePolicy::MoveToTop);
        assert_eq!(policy(false, true), DuplicatePolicy::MoveToTop);
        assert_eq!(policy(true, false), DuplicatePolicy::Allow);
        assert_eq!(policy(true, true), DuplicatePolicy::Always);
    }

    #[cfg(feature = "store")]
    #[test]
    fn the_newest_clip_copied_again_is_another_clip_if_that_is_allowed() {
        use crate::store::{AddOptions, AddOutcome, DuplicatePolicy, Store};
        let mut store = Store::open_in_memory().unwrap();
        let options = |duplicates| AddOptions { duplicates, ..Default::default() };
        let mut copy = |policy| store.add_clip(&ClipContent::from_text("a"), &options(policy)).unwrap();
        assert!(matches!(copy(DuplicatePolicy::Allow), AddOutcome::Inserted(_)));
        assert!(matches!(copy(DuplicatePolicy::Allow), AddOutcome::Duplicate(_)));
        assert!(matches!(copy(DuplicatePolicy::Always), AddOutcome::Inserted(_)));
        assert!(matches!(copy(DuplicatePolicy::Always), AddOutcome::Inserted(_)));
        assert_eq!(store.count().unwrap(), 3);
    }

    #[cfg(feature = "store")]
    #[test]
    fn whoever_waits_for_it_is_told_of_every_clip_that_is_added() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU32, Ordering};

        use crate::store::{AddOptions, DuplicatePolicy, Store};
        let told = Arc::new(AtomicU32::new(0));
        let mut store = Store::open_in_memory().unwrap();
        store.add_clip(&ClipContent::from_text("before"), &AddOptions::default()).unwrap();
        let counter = told.clone();
        store.on_added(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let mut add = |text: &str, duplicates| store.add_clip(&ClipContent::from_text(text), &AddOptions { duplicates, ..Default::default() }).is_ok();
        assert!(add("a", DuplicatePolicy::MoveToTop) && told.load(Ordering::SeqCst) == 1);
        // Ditto plays no sound for a copy that is there already.
        assert!(add("a", DuplicatePolicy::MoveToTop) && told.load(Ordering::SeqCst) == 1);
        assert!(add("a", DuplicatePolicy::Always) && told.load(Ordering::SeqCst) == 2);
        assert!(!add("", DuplicatePolicy::MoveToTop) && told.load(Ordering::SeqCst) == 2, "nothing to save");
        // Nor is there one for every clip of a Ditto database that is brought over.
        assert!(add("imported", DuplicatePolicy::Skip) && told.load(Ordering::SeqCst) == 2);
    }

    #[test]
    fn a_new_guid_is_written_as_dittos() {
        let guid = new_guid();
        let parts: Vec<&str> = guid.split('-').collect();
        assert_eq!(parts.iter().map(|part| part.len()).collect::<Vec<_>>(), [8, 4, 4, 4, 12]);
        assert!(guid.chars().all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c)), "{guid}");
        assert!(parts[2].starts_with('4') && "89ab".contains(&parts[3][..1]), "{guid}");
        let many: std::collections::HashSet<String> = (0..1000).map(|_| new_guid()).collect();
        assert_eq!(many.len(), 1000);
    }

    #[test]
    fn a_guid_takes_the_place_of_the_clip_and_a_picture_that_of_its_path() {
        let rich = ClipContent::from_text("hi").with(formats::HTML, b"<b>hi</b>".to_vec());
        let guid = SpecialPaste::NewGuid.apply(rich.clone());
        assert_eq!((guid.format_names(), guid.text().map(str::len)), (vec!["text".to_string()], Some(36)));
        assert_eq!(SpecialPaste::AsImage.apply(rich.clone()), rich, "no path: pasted as it is");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.png");
        let png = crate::model::tests::tiny_png();
        std::fs::write(&path, &png).unwrap();
        let clip = ClipContent::from_text(format!("  {}\n", path.display())).with(formats::HTML, b"<i>p</i>".to_vec());
        assert_eq!(SpecialPaste::AsImage.apply(clip), ClipContent::from_png(png));
        // A copied file is not text and neither is a picture.
        let file = ClipContent::from_files(&[path.display().to_string()]);
        assert_eq!(SpecialPaste::AsImage.apply(file.clone()), file);
        assert_eq!(serde_json::to_string(&SpecialPaste::NewGuid).unwrap(), "\"new_guid\"");
        assert_eq!(serde_json::from_str::<SpecialPaste>("\"as_image\"").unwrap(), SpecialPaste::AsImage);
    }
}
