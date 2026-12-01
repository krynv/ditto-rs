//! Ditto's `clip` object: what a script may ask about a clip and do to it
//! (DittoChaiScript.cpp), over Ditto-RS's portable clip formats.
//!
//! # Format names
//!
//! Ditto's functions take Windows clipboard format names. They are mapped onto the formats
//! Ditto-RS keeps, so that a script written for Ditto works unchanged ([`FORMAT_NAMES`]):
//!
//! | In a script                         | Ditto-RS format | Bytes for `GetClipSize` / `GetClipMD5`                         |
//! |-------------------------------------|-----------------|----------------------------------------------------------------|
//! | `CF_UNICODETEXT`                    | `text`          | the text in UTF-16, low byte first, with its closing zero       |
//! | `CF_TEXT`                           | `text`          | the text in Windows-1252 (`?` for other characters), closing zero |
//! | `HTML Format`                       | `html`          | the HTML fragment in UTF-8 (without Windows' `CF_HTML` header) |
//! | `Rich Text Format`                  | `rtf`           | the RTF as stored                                              |
//! | `PNG`                               | `png`           | the PNG file                                                   |
//! | `CF_DIB`                            | `png`           | size: the picture as a 32-bit bitmap; MD5: the PNG file        |
//! | `CF_HDROP`                          | `files`         | a `DROPFILES` block with the paths in UTF-16                   |
//! | `text`, `html`, `rtf`, `png`, `files` | themselves    | exactly what Ditto-RS stores                                   |
//! | any other                           | the custom format of that name | its bytes, as they were on the clipboard        |
//!
//! Windows keeps text twice, as `CF_TEXT` and `CF_UNICODETEXT`, and Ditto's scripts can tell
//! the two apart: `RemoveFormat("CF_TEXT")` leaves the Unicode text, `SetAsciiString` leaves
//! only `CF_TEXT`. Ditto-RS has one text, so a clip remembers which of the two names it
//! answers to; the text itself goes when both are removed. A picture is different: `CF_DIB`
//! and `PNG` are two names for the one picture, and removing either removes it, because a
//! script that removes `CF_DIB` means the picture to go.
//!
//! `CF_...` names are compared exactly and the others without regard to case, as in Ditto
//! (its `GetFormatID` and Windows' registered format names).

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::ast::Pos;
use super::interp::{Eval, Interp, eval_fault, limit_fault};
use super::md5::Md5;
use super::value::{self, Num, Text, Val, Value};
use super::{regex, strftime};
use crate::custom_formats;
use crate::model::{ClipContent, formats, png_dimensions};
use crate::text::cp1252_char;

/// The functions Ditto registers on `clip` (ChaiScriptOnCopy.cpp), in its order.
pub(crate) const FUNCTIONS: [&str; 16] = [
    "GetClipMD5",
    "GetClipSize",
    "GetAsciiString",
    "SetAsciiString",
    "GetActiveApp",
    "GetActiveAppTitle",
    "SetMakeTopSticky",
    "SetMakeLastSticky",
    "SetReplaceTopSticky",
    "FormatExists",
    "RemoveFormat",
    "SetParentId",
    "AsciiTextMatchesRegex",
    "AsciiTextReplaceRegex",
    "DescriptionMatchesRegex",
    "DescriptionReplaceRegex",
];

/// The format names a script can use: (name in a script, Ditto-RS format).
pub const FORMAT_NAMES: [(&str, &str); 12] = [
    ("CF_UNICODETEXT", formats::TEXT),
    ("CF_TEXT", formats::TEXT),
    ("HTML Format", formats::HTML),
    ("Rich Text Format", formats::RTF),
    ("CF_DIB", formats::PNG),
    ("PNG", formats::PNG),
    ("CF_HDROP", formats::FILES),
    ("text", formats::TEXT),
    ("html", formats::HTML),
    ("rtf", formats::RTF),
    ("png", formats::PNG),
    ("files", formats::FILES),
];

/// What a script asked for when the clip is saved (Ditto: `AddToDbStickyEnum`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StickyRequest {
    /// `SetMakeTopSticky()`
    Top,
    /// `SetMakeLastSticky()`
    Last,
    /// `SetReplaceTopSticky()`
    ReplaceTop,
}

/// The formats other than text, in the order of [`Work::removed`].
const OTHER: [&str; 4] = [formats::HTML, formats::RTF, formats::PNG, formats::FILES];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    AnsiText,
    UnicodeText,
    /// Ditto-RS's own name: the text under both Windows names.
    Text,
    /// A format other than text, by its place in [`OTHER`], under Ditto-RS's own name.
    Other(usize),
    Dib,
    Hdrop,
    /// A custom format, by its place among the clip's formats.
    Custom(usize),
    Unknown,
}

fn target(name: &str) -> Target {
    // Ditto compares the standard names exactly (its GetFormatID).
    match name {
        "CF_TEXT" => return Target::AnsiText,
        "CF_UNICODETEXT" => return Target::UnicodeText,
        "CF_DIB" => return Target::Dib,
        "CF_HDROP" => return Target::Hdrop,
        _ => {}
    }
    // Every other name is one registered with Windows, which ignores case.
    match name.to_ascii_lowercase().as_str() {
        "html format" | "html" => Target::Other(0),
        "rich text format" | "rtf" => Target::Other(1),
        "png" => Target::Other(2),
        "files" => Target::Other(3),
        "text" => Target::Text,
        _ => Target::Unknown,
    }
}

/// One character in Windows-1252, the "ANSI" code page of Western Windows.
fn cp1252_byte(c: char) -> u8 {
    match c as u32 {
        code @ (0..=0x7f | 0xa0..=0xff) => code as u8,
        _ => (0x80..=0x9fu8).find(|byte| cp1252_char(*byte) == c).unwrap_or(b'?'),
    }
}

/// A clip as a chain of scripts sees it: its formats, and what the scripts asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptClip {
    content: ClipContent,
    /// Whether the text answers to `CF_TEXT` and to `CF_UNICODETEXT` (see the module notes).
    ansi_text: bool,
    unicode_text: bool,
    description: String,
    group_id: Option<i64>,
    sticky: Option<StickyRequest>,
}

impl ScriptClip {
    /// `description_chars`: how much of the text makes the description (the user's setting).
    pub fn new(content: ClipContent, description_chars: usize) -> Self {
        let has_text = content.text().is_some();
        let description = content.description(description_chars);
        Self { content, ansi_text: has_text, unicode_text: has_text, description, group_id: None, sticky: None }
    }

    pub fn content(&self) -> &ClipContent {
        &self.content
    }

    pub fn into_content(self) -> ClipContent {
        self.content
    }

    /// The description scripts match with `DescriptionMatchesRegex`. Ditto makes it afresh
    /// from the clip once its copy scripts have run, so a change to it is never saved.
    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn set_description(&mut self, description: impl Into<String>) {
        self.description = description.into();
    }

    /// The group `SetParentId` asked for.
    pub fn group_id(&self) -> Option<i64> {
        self.group_id
    }

    pub fn sticky(&self) -> Option<StickyRequest> {
        self.sticky
    }

    /// The Windows names the clip answers to, for showing what a script left of it.
    pub fn format_names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        if self.content.has(formats::TEXT) {
            if self.unicode_text {
                names.push("CF_UNICODETEXT");
            }
            if self.ansi_text {
                names.push("CF_TEXT");
            }
        }
        for (ours, windows) in [(formats::HTML, "HTML Format"), (formats::RTF, "Rich Text Format"), (formats::PNG, "CF_DIB"), (formats::FILES, "CF_HDROP")] {
            if self.content.has(ours) {
                names.push(windows);
            }
        }
        names.extend(custom_formats::of(&self.content).map(|format| format.name.as_str()));
        names
    }

    pub(crate) fn apply(&mut self, changes: Changes) {
        for (index, name) in OTHER.iter().enumerate() {
            if changes.removed[index] {
                self.content.remove(name);
            }
        }
        for name in &changes.removed_custom {
            self.content.remove(name);
        }
        match changes.text {
            Some(Some(text)) => self.content.set(formats::TEXT, text.into_bytes()),
            Some(None) => {
                self.content.remove(formats::TEXT);
            }
            None => {}
        }
        self.ansi_text = changes.ansi;
        self.unicode_text = changes.unicode;
        if let Some(description) = changes.description {
            self.description = description;
        }
        self.group_id = changes.group_id;
        self.sticky = changes.sticky;
    }
}

/// What one script did, applied to the clip only if the script ran to its end.
#[derive(Debug)]
pub(crate) struct Changes {
    /// `Some(None)`: the text was removed; `Some(Some(_))`: replaced; `None`: untouched.
    text: Option<Option<String>>,
    ansi: bool,
    unicode: bool,
    removed: [bool; 4],
    /// The names of the custom formats that were removed.
    removed_custom: Vec<String>,
    description: Option<String>,
    group_id: Option<i64>,
    sticky: Option<StickyRequest>,
}

/// The clip while one script runs. Nothing large is copied: the formats stay where they
/// are, and only what the script changes is kept here.
pub(crate) struct Work<'a> {
    base: &'a ScriptClip,
    text: Option<Cow<'a, str>>,
    ansi: bool,
    unicode: bool,
    removed: [bool; 4],
    /// The custom formats that were removed, by their place among the clip's formats.
    removed_custom: Vec<usize>,
    description: Cow<'a, str>,
    group_id: Option<i64>,
    sticky: Option<StickyRequest>,
}

impl<'a> Work<'a> {
    pub fn new(base: &'a ScriptClip) -> Self {
        Self {
            base,
            text: base.content.text().map(Cow::Borrowed),
            ansi: base.ansi_text,
            unicode: base.unicode_text,
            removed: [false; 4],
            removed_custom: Vec::new(),
            description: Cow::Borrowed(&base.description),
            group_id: base.group_id,
            sticky: base.sticky,
        }
    }

    pub fn finish(self) -> Changes {
        let text = match self.text {
            Some(Cow::Owned(text)) => Some(Some(text)),
            Some(Cow::Borrowed(_)) => None,
            None if self.base.content.has(formats::TEXT) => Some(None),
            None => None,
        };
        let description = match self.description {
            Cow::Owned(description) => Some(description),
            Cow::Borrowed(_) => None,
        };
        let formats = self.base.content.formats();
        let removed_custom = self.removed_custom.iter().map(|&place| formats[place].name.clone()).collect();
        Changes { text, ansi: self.ansi, unicode: self.unicode, removed: self.removed, removed_custom, description, group_id: self.group_id, sticky: self.sticky }
    }

    /// What a script means by a format name, for this clip.
    fn target(&self, name: &str) -> Target {
        match target(name) {
            Target::Unknown => {
                let found = custom_formats::find(&self.base.content, name);
                found.and_then(|found| self.base.content.formats().iter().position(|format| format.name == found.name)).map_or(Target::Unknown, Target::Custom)
            }
            known => known,
        }
    }

    fn other(&self, index: usize) -> Option<&'a [u8]> {
        if self.removed[index] { None } else { self.base.content.get(OTHER[index]) }
    }

    /// `CF_TEXT` as Ditto's `GetAsciiString` reads it. (Ditto gets it in the Windows code
    /// page and loses what that cannot hold; here the text is given whole.)
    fn ascii_string(&self) -> &str {
        if self.ansi { self.text.as_deref().unwrap_or("") } else { "" }
    }

    /// Ditto's `GetUnicodeString`: `CF_UNICODETEXT`, else `CF_TEXT`.
    fn unicode_string(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }

    /// Ditto's `SetAsciiString`: every format goes, and the clip is this text as `CF_TEXT`.
    fn set_ascii(&mut self, text: String) {
        self.removed = [true; 4];
        let formats = self.base.content.formats();
        self.removed_custom = (0..formats.len()).filter(|&place| !formats::ALL.contains(&formats[place].name.as_str())).collect();
        self.text = Some(Cow::Owned(text));
        self.ansi = true;
        self.unicode = false;
    }

    fn exists(&self, target: Target) -> bool {
        match target {
            Target::AnsiText => self.ansi && self.text.is_some(),
            Target::UnicodeText => self.unicode && self.text.is_some(),
            Target::Text => self.text.is_some(),
            Target::Other(index) => self.other(index).is_some(),
            Target::Dib => self.other(2).is_some(),
            Target::Hdrop => self.other(3).is_some(),
            Target::Custom(place) => !self.removed_custom.contains(&place),
            Target::Unknown => false,
        }
    }

    fn remove(&mut self, target: Target) -> bool {
        if !self.exists(target) {
            return false;
        }
        match target {
            Target::AnsiText => self.ansi = false,
            Target::UnicodeText => self.unicode = false,
            Target::Text => (self.ansi, self.unicode) = (false, false),
            Target::Other(index) => self.removed[index] = true,
            Target::Dib => self.removed[2] = true,
            Target::Hdrop => self.removed[3] = true,
            Target::Custom(place) => self.removed_custom.push(place),
            Target::Unknown => {}
        }
        if !self.ansi && !self.unicode {
            self.text = None;
        }
        true
    }

    /// The bytes of a format as Windows would hold them (see the module notes), in pieces.
    /// `false` when the clip has no such format.
    fn bytes(&self, target: Target, sink: &mut dyn FnMut(&[u8])) -> bool {
        if !self.exists(target) {
            return false;
        }
        let text = self.text.as_deref().unwrap_or("");
        let mut buffer: Vec<u8> = Vec::with_capacity(4096);
        match target {
            Target::AnsiText => {
                for c in text.chars() {
                    buffer.push(cp1252_byte(c));
                    if buffer.len() >= 4096 {
                        sink(&buffer);
                        buffer.clear();
                    }
                }
                buffer.push(0);
            }
            Target::UnicodeText => {
                for unit in text.encode_utf16() {
                    buffer.extend_from_slice(&unit.to_le_bytes());
                    if buffer.len() >= 4096 {
                        sink(&buffer);
                        buffer.clear();
                    }
                }
                buffer.extend_from_slice(&[0, 0]);
            }
            Target::Text => buffer.extend_from_slice(text.as_bytes()),
            Target::Other(index) => sink(self.other(index).unwrap_or_default()),
            Target::Dib => sink(self.other(2).unwrap_or_default()),
            Target::Hdrop => {
                // DROPFILES: the offset of the names, a point, and "the names are wide".
                for field in [20u32, 0, 0, 0, 1] {
                    buffer.extend_from_slice(&field.to_le_bytes());
                }
                for path in String::from_utf8_lossy(self.other(3).unwrap_or_default()).lines().filter(|line| !line.trim().is_empty()) {
                    for unit in path.encode_utf16().chain([0]) {
                        buffer.extend_from_slice(&unit.to_le_bytes());
                    }
                }
                buffer.extend_from_slice(&[0, 0]);
            }
            Target::Custom(place) => sink(&self.base.content.formats()[place].data),
            Target::Unknown => {}
        }
        if !buffer.is_empty() {
            sink(&buffer);
        }
        true
    }

    /// `GetClipSize`: 0 when there is no such format.
    fn size(&self, target: Target) -> u64 {
        if !self.exists(target) {
            return 0;
        }
        let text = self.text.as_deref().unwrap_or("");
        match target {
            Target::AnsiText => text.chars().count() as u64 + 1,
            Target::UnicodeText => (text.encode_utf16().count() as u64 + 1) * 2,
            // What the picture takes as the bitmap Windows would hold: a header and four bytes a pixel.
            Target::Dib => {
                let png = self.other(2).unwrap_or_default();
                png_dimensions(png).map_or(png.len() as u64, |(width, height)| 40 + 4 * u64::from(width) * u64::from(height))
            }
            other => {
                let mut total = 0u64;
                self.bytes(other, &mut |piece| total += piece.len() as u64);
                total
            }
        }
    }

    /// `GetClipMD5`: empty when there is no such format.
    fn md5(&self, target: Target) -> String {
        let mut hash = Md5::new();
        if self.bytes(target, &mut |piece| hash.update(piece)) { hash.hex_upper() } else { String::new() }
    }
}

fn text_value(it: &mut Interp<'_>, pos: Pos, text: &str) -> Eval {
    let chars: Vec<char> = text.chars().collect();
    it.reserve(pos, value::text_bytes(chars.len()))?;
    it.work(pos, chars.len())?;
    Ok(Val::Temp(Value::Str(Text::from_chars(chars))))
}

/// A `BOOL`: Ditto's functions answer 1 or 0, an `int` to ChaiScript, not `true` or `false`.
fn flag(yes: bool) -> Eval {
    Ok(Val::Temp(Value::int(i32::from(yes))))
}

/// How each function is called, for messages.
fn usage(name: &str) -> &'static str {
    match name {
        "GetClipMD5" => "clip.GetClipMD5(\"format name\")",
        "GetClipSize" => "clip.GetClipSize(\"format name\")",
        "GetAsciiString" => "clip.GetAsciiString()",
        "SetAsciiString" => "clip.SetAsciiString(\"text\")",
        "GetActiveApp" => "clip.GetActiveApp()",
        "GetActiveAppTitle" => "clip.GetActiveAppTitle()",
        "SetMakeTopSticky" => "clip.SetMakeTopSticky()",
        "SetMakeLastSticky" => "clip.SetMakeLastSticky()",
        "SetReplaceTopSticky" => "clip.SetReplaceTopSticky()",
        "FormatExists" => "clip.FormatExists(\"format name\")",
        "RemoveFormat" => "clip.RemoveFormat(\"format name\")",
        "SetParentId" => "clip.SetParentId(number of the group)",
        "AsciiTextMatchesRegex" => "clip.AsciiTextMatchesRegex(\"regular expression\")",
        "AsciiTextReplaceRegex" => "clip.AsciiTextReplaceRegex(\"regular expression\", \"replacement\")",
        "DescriptionMatchesRegex" => "clip.DescriptionMatchesRegex(\"regular expression\")",
        "DescriptionReplaceRegex" => "clip.DescriptionReplaceRegex(\"regular expression\", \"replacement\")",
        _ => "FormatCurrentTime(\"format\")",
    }
}

/// Call one of Ditto's functions: those of `clip` and `FormatCurrentTime`. `Ok(None)` when
/// `name` is not one of them.
pub(crate) fn call(it: &mut Interp<'_>, name: &str, args: &[Val], pos: Pos) -> Eval<Option<Val>> {
    let is_time = name == "FormatCurrentTime";
    if !is_time && !FUNCTIONS.contains(&name) {
        return Ok(None);
    }
    let wrong = || eval_fault(pos, format!("Error with function dispatch for function '{name}': it is called as {}", usage(name)));
    let strings = |values: &[Val]| -> Option<Vec<String>> {
        values
            .iter()
            .map(|value| match &*value.get() {
                Value::Str(text) => Some(text.to_string()),
                _ => None,
            })
            .collect()
    };
    if is_time {
        let format = match strings(args).as_deref() {
            Some([format]) => format.clone(),
            _ => return Err(wrong()),
        };
        let (now, offset) = it.env.local_now();
        let formatted = strftime::format_time(&format, &now, offset);
        return text_value(it, pos, &formatted).map(Some);
    }
    let Some((receiver, rest)) = args.split_first().filter(|(receiver, _)| matches!(&*receiver.get(), Value::Clip)) else {
        return Err(eval_fault(pos, format!("{name} is a function of clip: it is called as {}", usage(name))));
    };
    let _ = receiver;
    // Every argument is a string, except the number of the group for SetParentId.
    let texts = if name == "SetParentId" { Some(Vec::new()) } else { strings(rest) };
    let Some(texts) = texts else { return Err(wrong()) };
    let result = match (name, rest.len()) {
        ("GetAsciiString", 0) => {
            // Asked for before the copy is made: the text of a clip can be very large.
            let length = it.clip.ascii_string().chars().count();
            it.reserve(pos, value::text_bytes(length))?;
            it.work(pos, length)?;
            Val::Temp(Value::Str(Text::from_chars(it.clip.ascii_string().chars().collect())))
        }
        ("SetAsciiString", 1) => {
            it.work(pos, texts[0].len())?;
            it.clip.set_ascii(texts.into_iter().next().unwrap_or_default());
            Val::void()
        }
        ("GetClipSize", 1) => Val::Temp(Value::Num(Num::ULong(it.clip.size(it.clip.target(&texts[0]))))),
        ("GetClipMD5", 1) => {
            let which = it.clip.target(&texts[0]);
            it.work(pos, usize::try_from(it.clip.size(which)).unwrap_or(usize::MAX))?;
            let hash = it.clip.md5(which);
            text_value(it, pos, &hash)?
        }
        ("GetActiveApp", 0) => {
            let env = it.env;
            text_value(it, pos, &env.active_app)?
        }
        ("GetActiveAppTitle", 0) => {
            let env = it.env;
            text_value(it, pos, &env.active_app_title)?
        }
        ("SetMakeTopSticky", 0) => {
            it.clip.sticky = Some(StickyRequest::Top);
            Val::void()
        }
        ("SetMakeLastSticky", 0) => {
            it.clip.sticky = Some(StickyRequest::Last);
            Val::void()
        }
        ("SetReplaceTopSticky", 0) => {
            it.clip.sticky = Some(StickyRequest::ReplaceTop);
            Val::void()
        }
        ("FormatExists", 1) => flag(it.clip.exists(it.clip.target(&texts[0])))?,
        ("RemoveFormat", 1) => {
            let which = it.clip.target(&texts[0]);
            flag(it.clip.remove(which))?
        }
        ("SetParentId", 1) => {
            let Value::Num(number) = &*rest[0].get() else { return Err(wrong()) };
            let id = number.to_i64();
            let found = it.env.group_ids.contains(&id);
            if found {
                it.clip.group_id = Some(id);
            }
            flag(found)?
        }
        ("AsciiTextMatchesRegex", 1) => {
            // Ditto: std::regex_match on the wide text, so the whole text must match.
            let pattern = ::regex::Regex::clone(&*it.regex(pos, &texts[0], true, true)?);
            let text = it.clip.unicode_string().to_string();
            it.work(pos, text.len())?;
            flag(it.search(pos, text, move |text| pattern.is_match(text))?)?
        }
        ("AsciiTextReplaceRegex", 2) => {
            let pattern = ::regex::Regex::clone(&*it.regex(pos, &texts[0], false, false)?);
            let text = it.clip.unicode_string().to_string();
            it.work(pos, text.len())?;
            let (with, room) = (texts[1].clone(), it.memory_left());
            // `Some(None)`: nothing changed.
            let replaced = it.search(pos, text, move |text| regex::replace_all(&pattern, text, &with, room).map(|new| (new != text).then_some(new)))?;
            let Some(replaced) = replaced else {
                return Err(limit_fault(pos, "The script was stopped: the text after AsciiTextReplaceRegex would be larger than a script may make it"));
            };
            // As in Ditto: only when something changed, and then the clip is the new text alone.
            if let Some(new) = replaced {
                it.clip.set_ascii(new);
            }
            Val::void()
        }
        ("DescriptionMatchesRegex", 1) => {
            let pattern = ::regex::Regex::clone(&*it.regex(pos, &texts[0], true, true)?);
            let text = it.clip.description.to_string();
            it.work(pos, text.len())?;
            flag(it.search(pos, text, move |text| pattern.is_match(text))?)?
        }
        ("DescriptionReplaceRegex", 2) => {
            let pattern = ::regex::Regex::clone(&*it.regex(pos, &texts[0], false, false)?);
            let text = it.clip.description.to_string();
            it.work(pos, text.len())?;
            let (with, room) = (texts[1].clone(), it.memory_left());
            let replaced = it.search(pos, text, move |text| regex::replace_all(&pattern, text, &with, room))?;
            let Some(replaced) = replaced else {
                return Err(limit_fault(pos, "The script was stopped: the description after DescriptionReplaceRegex would be larger than a script may make it"));
            };
            it.clip.description = Cow::Owned(replaced);
            Val::void()
        }
        _ => return Err(wrong()),
    };
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::tiny_png;

    fn rich() -> ScriptClip {
        let content = ClipContent::from_text("héllo €")
            .with(formats::HTML, b"<b>h\xc3\xa9llo</b>".to_vec())
            .with(formats::RTF, b"{\\rtf1 hello}".to_vec())
            .with(formats::PNG, tiny_png())
            .with(formats::FILES, b"C:\\a.txt\n/tmp/b c.txt".to_vec());
        ScriptClip::new(content, 500)
    }

    #[test]
    fn windows_names_map_onto_our_formats() {
        let clip = rich();
        let work = Work::new(&clip);
        for (name, _) in FORMAT_NAMES {
            assert!(work.exists(target(name)), "{name}");
        }
        // Registered names ignore case; the CF_ names do not, as in Ditto.
        assert!(work.exists(target("html format")) && work.exists(target("RICH TEXT FORMAT")) && work.exists(target("Png")));
        for name in ["cf_text", "Cf_Dib", "CF_BITMAP", "CF_OEMTEXT", "CF_DIBV5", "FileNameW", "", "HTML", "HTML  Format"] {
            let known = matches!(name, "HTML");
            assert_eq!(work.exists(target(name)), known, "{name:?}");
        }
        assert_eq!(clip.format_names(), vec!["CF_UNICODETEXT", "CF_TEXT", "HTML Format", "Rich Text Format", "CF_DIB", "CF_HDROP"]);
    }

    #[test]
    fn sizes_and_hashes_are_those_of_the_windows_forms() {
        let clip = rich();
        let work = Work::new(&clip);
        // "héllo €": 7 characters, each one UTF-16 unit and one Windows-1252 byte, plus the closing zero.
        assert_eq!(work.size(Target::UnicodeText), 16);
        assert_eq!(work.size(Target::AnsiText), 8);
        assert_eq!(work.size(Target::Text), "héllo €".len() as u64);
        assert_eq!(work.size(target("HTML Format")), 13);
        assert_eq!(work.size(target("Rich Text Format")), 13);
        assert_eq!(work.size(target("PNG")), tiny_png().len() as u64);
        assert_eq!(work.size(target("CF_DIB")), 40 + 4 * 2 * 3, "a 2 × 3 picture as a 32-bit bitmap");
        assert_eq!(work.size(target("nothing")), 0);

        let md5 = |bytes: &[u8]| {
            let mut hash = Md5::new();
            hash.update(bytes);
            hash.hex_upper()
        };
        assert_eq!(work.md5(Target::AnsiText), md5(b"h\xe9llo \x80\0"));
        let utf16: Vec<u8> = "héllo €".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        assert_eq!(work.md5(Target::UnicodeText), md5(&utf16));
        assert_eq!(work.md5(Target::Text), md5("héllo €".as_bytes()));
        assert_eq!(work.md5(target("PNG")), md5(&tiny_png()));
        assert_eq!(work.md5(target("CF_DIB")), md5(&tiny_png()), "the picture is hashed as the PNG it is kept as");
        assert_eq!(work.md5(target("nothing")), "");

        // The file list as the DROPFILES block Explorer would put on the clipboard.
        let mut drop: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|field| field.to_le_bytes()).collect();
        for path in ["C:\\a.txt", "/tmp/b c.txt"] {
            drop.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        drop.extend([0, 0]);
        assert_eq!(work.size(Target::Hdrop), drop.len() as u64);
        assert_eq!(work.md5(Target::Hdrop), md5(&drop));
    }

    #[test]
    fn characters_outside_windows_1252_become_question_marks_in_cf_text() {
        assert_eq!(cp1252_byte('A'), b'A');
        assert_eq!(cp1252_byte('é'), 0xe9);
        assert_eq!(cp1252_byte('€'), 0x80);
        assert_eq!(cp1252_byte('”'), 0x94);
        assert_eq!(cp1252_byte('日'), b'?');
        assert_eq!(cp1252_byte('😀'), b'?');
        let clip = ScriptClip::new(ClipContent::from_text("日本 😀"), 500);
        let work = Work::new(&clip);
        assert_eq!(work.size(Target::AnsiText), 5);
        assert_eq!(work.size(Target::UnicodeText), (2 + 1 + 2 + 1) * 2, "the emoji is two UTF-16 units");
    }

    #[test]
    fn text_has_two_windows_names_and_goes_when_both_are_removed() {
        let clip = rich();
        let mut work = Work::new(&clip);
        assert!(work.remove(Target::AnsiText));
        assert!(!work.remove(Target::AnsiText), "already gone");
        assert!(!work.exists(Target::AnsiText) && work.exists(Target::UnicodeText) && work.exists(Target::Text));
        assert_eq!(work.ascii_string(), "", "GetAsciiString reads CF_TEXT only");
        assert_eq!(work.unicode_string(), "héllo €");
        assert!(work.remove(Target::UnicodeText));
        assert!(!work.exists(Target::Text));
        let mut after = clip.clone();
        after.apply(work.finish());
        assert_eq!(after.content().text(), None);
        assert_eq!(after.format_names(), vec!["HTML Format", "Rich Text Format", "CF_DIB", "CF_HDROP"]);

        // Removing only one of the two names leaves the text in the clip.
        let mut work = Work::new(&clip);
        assert!(work.remove(Target::UnicodeText));
        let mut after = clip.clone();
        after.apply(work.finish());
        assert_eq!(after.content().text(), Some("héllo €"));
        assert_eq!(after.format_names()[0], "CF_TEXT");
        // The next script of the chain sees that.
        let work = Work::new(&after);
        assert!(work.exists(Target::AnsiText) && !work.exists(Target::UnicodeText));
    }

    #[test]
    fn a_picture_has_two_names_and_either_removes_it() {
        for name in ["CF_DIB", "PNG", "png"] {
            let clip = rich();
            let mut work = Work::new(&clip);
            assert!(work.remove(target(name)), "{name}");
            assert!(!work.exists(target("CF_DIB")) && !work.exists(target("PNG")));
            let mut after = clip.clone();
            after.apply(work.finish());
            assert!(!after.content().has(formats::PNG));
            assert!(after.content().has(formats::HTML));
        }
    }

    #[test]
    fn set_ascii_string_leaves_only_cf_text() {
        let clip = rich();
        let mut work = Work::new(&clip);
        work.set_ascii("new".into());
        assert!(work.exists(Target::AnsiText) && !work.exists(Target::UnicodeText));
        assert_eq!(work.unicode_string(), "new", "the Unicode reading falls back on CF_TEXT");
        for name in ["HTML Format", "Rich Text Format", "CF_DIB", "PNG", "CF_HDROP"] {
            assert!(!work.exists(target(name)), "{name}");
        }
        let mut after = clip.clone();
        after.apply(work.finish());
        assert_eq!(after.content(), &ClipContent::from_text("new"));
        assert_eq!(after.format_names(), vec!["CF_TEXT"]);
    }

    #[test]
    fn an_untouched_clip_is_left_exactly_as_it_was() {
        let clip = rich();
        let work = Work::new(&clip);
        let changes = work.finish();
        assert!(changes.text.is_none() && changes.description.is_none());
        let mut after = clip.clone();
        after.apply(changes);
        assert_eq!(after, clip);
    }

    #[test]
    fn a_clip_without_text_or_with_only_text() {
        let image = ScriptClip::new(ClipContent::from_png(tiny_png()), 500);
        let work = Work::new(&image);
        assert!(!work.exists(Target::AnsiText) && !work.exists(Target::UnicodeText) && !work.exists(Target::Text));
        assert_eq!(work.ascii_string(), "");
        assert_eq!(work.size(Target::AnsiText), 0);
        assert_eq!(work.md5(Target::UnicodeText), "");
        assert_eq!(image.description(), "Image 2 × 3");

        let empty = ScriptClip::new(ClipContent::from_text(""), 500);
        let work = Work::new(&empty);
        assert!(work.exists(Target::AnsiText), "an empty text is still a text");
        assert_eq!(work.size(Target::AnsiText), 1);
        assert_eq!(work.size(Target::UnicodeText), 2);
        assert_eq!(work.md5(Target::AnsiText), "93B885ADFE0DA089CDF634904FD59F71", "the MD5 of one zero byte");
    }
}
