//! Theme files: the colours of the quick-paste window (Ditto: `CTheme`, the files in its `Themes`
//! folder and the Theme list of its options).
//!
//! The twelve themes Ditto comes with are built in. A file in the folder `Themes` of the data
//! folder is one more, and goes before a built-in one of the same name, so that a theme made for
//! Ditto works here as it is.
//!
//! A theme says what colour the parts of the window have. What it leaves out, or what cannot be
//! read, has Ditto's own colour ([`Theme::default`], which is also the theme "(Ditto)").

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Serialize, Serializer};

use crate::text;

/// Ditto's own colours, as the options of Ditto name them.
pub const DITTO: &str = "(Ditto)";

/// The themes that Ditto comes with. Each file names who made it.
const BUILT_IN: [(&str, &[u8]); 12] = [
    ("Classic", include_bytes!("../themes/Classic.xml")),
    ("DarkerDitto", include_bytes!("../themes/DarkerDitto.xml")),
    ("MonoDark", include_bytes!("../themes/MonoDark.xml")),
    ("Monolight", include_bytes!("../themes/Monolight.xml")),
    ("Nord", include_bytes!("../themes/Nord.xml")),
    ("Selenized Black", include_bytes!("../themes/Selenized Black.xml")),
    ("Selenized Dark", include_bytes!("../themes/Selenized Dark.xml")),
    ("Selenized Light", include_bytes!("../themes/Selenized Light.xml")),
    ("Selenized Strong", include_bytes!("../themes/Selenized Strong.xml")),
    ("Selenized White", include_bytes!("../themes/Selenized White.xml")),
    ("Selenized-Dark", include_bytes!("../themes/Selenized-Dark.xml")),
    ("Terminal", include_bytes!("../themes/Terminal.xml")),
];

/// The files Ditto's list shows are of these versions (`COptionsGeneral::FillThemes`).
const VERSIONS: std::ops::Range<i32> = 2..100;
/// A theme has some forty lines. What is larger than this is no theme.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// A caption that is thinner than this has no room for a button, and one that is thicker would be
/// most of the window.
const CAPTION_SIZES: std::ops::RangeInclusive<i32> = 16..=80;
const CAPTION_FONT_SIZES: std::ops::RangeInclusive<i32> = 8..=40;

/// A colour, kept as red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colour(pub u8, pub u8, pub u8);

impl Colour {
    /// A number as Windows takes it for a colour (`COLORREF`): the red is in its lowest byte.
    fn from_number(number: i32) -> Colour {
        let [r, g, b, _] = number.to_le_bytes();
        Colour(r, g, b)
    }

    pub fn css(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// Whether light text belongs on it.
    fn is_dark(self) -> bool {
        0.2126 * f64::from(self.0) + 0.7152 * f64::from(self.1) + 0.0722 * f64::from(self.2) < 128.0
    }
}

impl Serialize for Colour {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.css())
    }
}

/// The colours of a theme: the field, its element in the file and Ditto's own colour.
macro_rules! colours {
    ($($field:ident $element:literal $r:literal $g:literal $b:literal)*) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
        pub struct Theme {
            $(pub $field: Colour,)*
            /// How thick the caption is and how large the text in it, in pixels.
            pub caption_size: i32,
            pub caption_font_size: i32,
        }

        impl Default for Theme {
            fn default() -> Self {
                Self { $($field: Colour($r, $g, $b),)* caption_size: 25, caption_font_size: 19 }
            }
        }

        impl Theme {
            fn colour_mut(&mut self, element: &str) -> Option<&mut Colour> {
                match element {
                    $($element => Some(&mut self.$field),)*
                    _ => None,
                }
            }
        }

        /// The elements that hold a colour.
        const COLOUR_ELEMENTS: &[&str] = &[$($element),*];
    };
}

colours! {
    caption_left "CaptionLeft" 255 255 255
    caption_right "CaptionRight" 204 204 204
    border "Border" 204 204 204
    border_top_most "BorderTopMost" 204 204 204
    border_not_connected "BorderNotConnected" 204 204 204
    caption_left_top_most "CaptionLeftTopMost" 255 255 255
    caption_right_top_most "CaptionRightTopMost" 204 204 204
    caption_left_not_connected "CaptionLeftNotConnected" 255 255 255
    caption_right_not_connected "CaptionRightNotConnected" 255 255 0
    caption_text "CaptionTextColor" 191 191 191
    odd_rows_bg "ListBoxOddRowsBG" 255 255 255
    even_rows_bg "ListBoxEvenRowsBG" 243 243 243
    odd_rows_text "ListBoxOddRowsText" 0 0 0
    even_rows_text "ListBoxEvenRowsText" 0 0 0
    selected_bg "ListBoxSelectedBG" 204 204 204
    selected_no_focus_bg "ListBoxSelectedNoFocusBG" 204 204 204
    selected_text "ListBoxSelectedText" 0 0 0
    selected_no_focus_text "ListBoxSelectedNoFocusText" 0 0 0
    clip_pasted "ClipPastedColor" 0 255 0
    main_window_bg "MainWindowBG" 240 240 240
    search_bg "SearchTextBoxFocusBG" 255 255 255
    search_text "SearchTextBoxFocusText" 0 0 0
    search_border "SearchTextBoxFocusBorder" 255 255 255
    search_highlight "SearchTextHighlight" 255 0 0
    group_tree_bg "GroupTreeBG" 240 240 240
    group_tree_text "GroupTreeText" 127 127 127
    description_bg "DescriptionWindowBG" 240 240 240
    description_text "DescriptionWindowText" 0 0 0
    scroll_bar_thumb "ScrollBarThumb" 180 180 180
    scroll_bar_thumb_hover "ScrollBarThumbHover" 140 140 140
    scroll_bar_track "ScrollBarTrack" 240 240 240
}

impl Theme {
    /// Whether the window is a dark one. What a theme says nothing about (menus, dialogs) follows
    /// this, so that it can be read beside the rest.
    pub fn is_dark(&self) -> bool {
        self.odd_rows_bg.is_dark()
    }

    /// The theme in a file, whatever its version. Nothing if it is not a theme file.
    pub fn parse(file: &[u8]) -> Option<Theme> {
        Some(Document::read(file)?.theme())
    }
}

/// What the list in the options says about a theme ("About Theme").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeInfo {
    pub name: String,
    pub version: i32,
    pub author: String,
    pub notes: String,
}

/// The themes that can be chosen, in alphabetical order.
pub fn list(folder: &Path) -> Vec<ThemeInfo> {
    // By the name in small letters: on Windows a file goes by either spelling.
    let mut found: BTreeMap<String, ThemeInfo> = BTreeMap::new();
    let mut add = |name: &str, file: &[u8]| {
        let info = Document::read(file).map(|document| document.info(name)).filter(|info| VERSIONS.contains(&info.version));
        if let Some(info) = info {
            found.insert(name.to_lowercase(), info);
        }
    };
    for (name, file) in BUILT_IN {
        add(name, file);
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let is_xml = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("xml"));
        // A name that is not text cannot be put down in the settings.
        if let Some(name) = path.file_stem().and_then(|name| name.to_str()).filter(|name| is_xml && is_name(name)) {
            if let Some(file) = read_file(&path) {
                add(name, &file);
            }
        }
    }
    found.into_values().collect()
}

/// The theme of that name, as it is in its file now. Nothing if there is no such theme: the window
/// then looks as it does without one.
pub fn load(folder: &Path, name: &str) -> Option<Theme> {
    if name == DITTO {
        return Some(Theme::default());
    }
    if !is_name(name) {
        return None;
    }
    let own = read_file(&folder.join(format!("{name}.xml"))).and_then(|file| Theme::parse(&file));
    own.or_else(|| BUILT_IN.iter().find(|(built_in, _)| built_in.eq_ignore_ascii_case(name)).and_then(|(_, file)| Theme::parse(file)))
}

/// A theme goes by the name of its file, which is in that one folder and nowhere else.
fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains(['/', '\\', ':']) && !name.chars().any(char::is_control) && name != "." && name != ".."
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read(path).inspect_err(|e| log::warn!("cannot read the theme {}: {e}", path.display())).ok()
}

// ---- the file ---------------------------------------------------------------------------------

/// A theme file as far as it matters: the attributes of `Ditto_Theme_File` and the text of the
/// elements in it.
struct Document {
    attributes: Vec<(String, String)>,
    elements: Vec<(String, String)>,
}

const ROOT: &str = "Ditto_Theme_File";

impl Document {
    fn read(file: &[u8]) -> Option<Document> {
        let file = file.strip_prefix(b"\xef\xbb\xbf").unwrap_or(file);
        let xml = match std::str::from_utf8(file) {
            Ok(xml) => xml.to_string(),
            Err(_) => text::decode_cp1252(file),
        };
        let mut rest = xml.as_str();
        // What the elements around the place are called, and the text of the one being read.
        let mut open: Vec<String> = Vec::new();
        let mut document: Option<Document> = None;
        let mut words = String::new();
        while let Some(at) = rest.find('<') {
            words.push_str(&rest[..at]);
            rest = &rest[at..];
            if let Some(after) = rest.strip_prefix("<!--") {
                rest = after.find("-->").map_or("", |end| &after[end + 3..]);
                continue;
            }
            let end = end_of_tag(rest)?;
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            if tag.starts_with(['?', '!']) {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                if open.pop().is_none_or(|opened| opened != name.trim()) {
                    return None;
                }
                match (open.len(), &mut document) {
                    (0, Some(found)) if name.trim() == ROOT => return Some(std::mem::replace(found, Document { attributes: Vec::new(), elements: Vec::new() })),
                    (1, Some(found)) => found.elements.push((name.trim().to_string(), unescape(&condense(&words)))),
                    _ => {}
                }
            } else {
                let (tag, empty) = tag.strip_suffix('/').map_or((tag, false), |tag| (tag, true));
                let name = tag.split(char::is_whitespace).next().unwrap_or_default();
                if open.is_empty() && name == ROOT && document.is_none() {
                    document = Some(Document { attributes: attributes(&tag[name.len()..]), elements: Vec::new() });
                }
                match (&mut document, open.len()) {
                    _ if !empty => open.push(name.to_string()),
                    (Some(_), 0) => return document,
                    (Some(found), 1) => found.elements.push((name.to_string(), String::new())),
                    _ => {}
                }
            }
            words.clear();
        }
        None
    }

    fn attribute(&self, name: &str) -> &str {
        self.attributes.iter().find(|(n, _)| n == name).map_or("", |(_, value)| value.as_str())
    }

    fn info(&self, name: &str) -> ThemeInfo {
        ThemeInfo {
            name: name.to_string(),
            version: number(self.attribute("Version")),
            author: self.attribute("Author").trim().to_string(),
            notes: self.attribute("Notes").trim().to_string(),
        }
    }

    /// Ditto's colours with those of the file in their places (`CTheme::Load`). Of two elements of
    /// the same name it is the first that counts.
    fn theme(&self) -> Theme {
        let mut theme = Theme::default();
        let value = |element: &str| self.elements.iter().find(|(name, _)| name == element).and_then(|(_, text)| read_value(text));
        for element in COLOUR_ELEMENTS {
            if let (Some(place), Some(value)) = (theme.colour_mut(element), value(element)) {
                *place = value.colour();
            }
        }
        for (place, element, range) in [(&mut theme.caption_size, "CaptionSize", CAPTION_SIZES), (&mut theme.caption_font_size, "CaptionFontSize", CAPTION_FONT_SIZES)] {
            if let Some(Value::Number(n)) = value(element) {
                *place = n.clamp(*range.start(), *range.end());
            }
        }
        theme
    }
}

/// Where the tag that `xml` begins with ends. A ">" between quotation marks belongs to a value.
fn end_of_tag(xml: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in xml.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(i),
            None => {}
        }
    }
    None
}

fn attributes(mut text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    while let Some((name, after)) = text.split_once('=') {
        let after = after.trim_start();
        let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else { break };
        let Some((value, rest)) = after[1..].split_once(quote) else { break };
        found.push((name.trim().to_string(), unescape(value)));
        text = rest;
    }
    found
}

/// A text as TinyXML keeps it: a space for any run of spaces, tabs and line breaks.
fn condense(text: &str) -> String {
    text.split([' ', '\t', '\n', '\r', '\u{b}', '\u{c}']).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The entities that TinyXML knows. Anything else with an "&" stays as it is.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = name.strip_prefix('#')?;
                    let code = code.strip_prefix('x').map_or_else(|| code.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
                    char::from_u32(code)?
                }
            };
            Some((c, end + 1))
        });
        let (c, length) = known.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

// ---- values -----------------------------------------------------------------------------------

/// What an element says: a colour, or a number, which can be taken for one.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    Colour(Colour),
    Number(i32),
}

impl Value {
    fn colour(self) -> Colour {
        match self {
            Value::Colour(colour) => colour,
            Value::Number(number) => Colour::from_number(number),
        }
    }
}

/// Ditto's `CTheme::LoadElement`: `RGB(r, g, b)`, `HSL(h, s%, l%)`, `#rrggbb` or a number. Nothing
/// for an element that is empty or says only half of a colour: what was there before stays.
fn read_value(text: &str) -> Option<Value> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let length = text.chars().count();
    let begins_with = |start: &str| length > start.len() && text.get(..start.len()).is_some_and(|s| s.eq_ignore_ascii_case(start));
    // Without the bracket at its end, whatever stands there.
    let between = |start: &str, dividers: &'static [char]| {
        let inner: String = text.chars().skip(start.len()).take(length - start.len() - 1).collect();
        let mut parts = inner.trim().split(dividers).filter(|part| !part.is_empty()).map(|part| part.trim().to_string()).collect::<Vec<_>>().into_iter();
        (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default())
    };
    if begins_with("rgb(") {
        let (r, g, b) = between("rgb(", &[',', ' ']);
        return match (r.is_empty(), g.is_empty(), b.is_empty()) {
            (false, true, true) => Some(Value::Colour(Colour::from_number(number(&r)))),
            // Of a number that is too large the lowest byte is taken.
            (false, false, false) => Some(Value::Colour(Colour(number(&r) as u8, number(&g) as u8, number(&b) as u8))),
            _ => None,
        };
    }
    if begins_with("hsl(") {
        let (h, s, l) = between("hsl(", &[',', ' ', '%']);
        if h.is_empty() || s.is_empty() || l.is_empty() {
            return None;
        }
        let part = |text: &str| decimal(text).clamp(0.0, 100.0) / 100.0;
        return Some(Value::Colour(hsl(decimal(&h), part(&s), part(&l))));
    }
    if text.starts_with('#') && length == 7 && text.is_ascii() {
        let pair = |from: usize| hexadecimal(&text[from..from + 2]);
        return Some(Value::Colour(Colour(pair(1), pair(3), pair(5))));
    }
    Some(Value::Number(number(text)))
}

/// The whole number that a text begins with, or 0 (`_wtoi`).
fn number(text: &str) -> i32 {
    let text = text.trim_start();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let value = digits[..end].chars().fold(0i64, |n, c| (n * 10 + i64::from(c as u8 - b'0')).min(i64::from(u32::MAX)));
    i32::try_from(if negative { -value } else { value }).unwrap_or(if negative { i32::MIN } else { i32::MAX })
}

/// The decimal number that a text begins with, or 0 (`_tstof`).
fn decimal(text: &str) -> f32 {
    let text = text.trim_start();
    let digits = |from: usize| text[from..].find(|c: char| !c.is_ascii_digit()).map_or(text.len(), |at| from + at);
    let sign = usize::from(text.starts_with(['+', '-']));
    let mut end = digits(sign);
    let mut has_digits = end > sign;
    if text[end..].starts_with('.') {
        let after = digits(end + 1);
        has_digits |= after > end + 1;
        end = after;
    }
    // An exponent is one if there are digits in it.
    if has_digits && text[end..].starts_with(['e', 'E']) {
        let from = end + 1 + usize::from(text[end + 1..].starts_with(['+', '-']));
        if digits(from) > from {
            end = digits(from);
        }
    }
    if has_digits { text[..end].parse().unwrap_or(0.0) } else { 0.0 }
}

/// Two hexadecimal digits as `_tcstol` reads them: as far as they are some.
fn hexadecimal(pair: &str) -> u8 {
    let digits: String = pair.chars().take_while(char::is_ascii_hexdigit).collect();
    u8::from_str_radix(&digits, 16).unwrap_or(0)
}

/// Ditto's `HslToRgb` of Theme.cpp: the hue in degrees, the other two from 0 to 1.
fn hsl(h: f32, s: f32, l: f32) -> Colour {
    let byte = |x: f32| (x * 255.0 + 0.5) as i32 as u8;
    if s == 0.0 {
        return Colour(byte(l), byte(l), byte(l));
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 1.0 / 2.0 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let h = h / 360.0;
    Colour(byte(channel(h + 1.0 / 3.0)), byte(channel(h)), byte(channel(h - 1.0 / 3.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(elements: &str) -> Theme {
        Theme::parse(format!("<Ditto_Theme_File Version=\"3\">{elements}</Ditto_Theme_File>").as_bytes()).unwrap()
    }

    /// The colour that an element gets from this text.
    fn colour(text: &str) -> Colour {
        theme(&format!("<CaptionLeft>{text}</CaptionLeft>")).caption_left
    }

    #[test]
    fn dittos_own_colours() {
        let t = Theme::default();
        assert_eq!((t.caption_left.css(), t.caption_right.css(), t.caption_text.css()), ("#ffffff".into(), "#cccccc".into(), "#bfbfbf".into()));
        assert_eq!((t.odd_rows_bg.css(), t.even_rows_bg.css(), t.selected_bg.css()), ("#ffffff".into(), "#f3f3f3".into(), "#cccccc".into()));
        assert_eq!((t.clip_pasted.css(), t.search_highlight.css(), t.group_tree_text.css()), ("#00ff00".into(), "#ff0000".into(), "#7f7f7f".into()));
        assert_eq!((t.caption_size, t.caption_font_size), (25, 19));
        assert!(!t.is_dark());
        assert_eq!(load(Path::new("/nowhere"), DITTO), Some(t));
    }

    #[test]
    fn the_themes_of_ditto_are_all_there() {
        let list = list(Path::new("/nowhere"));
        let names: Vec<&str> = list.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Classic", "DarkerDitto", "MonoDark", "Monolight", "Nord", "Selenized Black", "Selenized Dark", "Selenized Light", "Selenized Strong", "Selenized White", "Selenized-Dark", "Terminal"]);
        let about = |name: &str| list.iter().find(|t| t.name == name).map(|t| (t.version, t.author.as_str(), t.notes.as_str())).unwrap();
        assert_eq!(about("Classic"), (3, "Ditto", ""));
        assert_eq!(about("DarkerDitto"), (2, "Zigboom", "DarkTheme"), "version 2.5 is 2 to Ditto");
        assert_eq!(about("Nord"), (3, "Yaroslav Kargin", "www.nordtheme.com"));
        assert_eq!(about("Selenized-Dark"), (3, "Martin Arndt", "Adapted from https://github.com/jan-warchol/selenized/"));
        for info in &list {
            let theme = load(Path::new("/nowhere"), &info.name).unwrap();
            assert_ne!(theme, Theme::default(), "{}", info.name);
            let dark = !matches!(info.name.as_str(), "Classic" | "Monolight" | "Selenized Light" | "Selenized White");
            assert_eq!(theme.is_dark(), dark, "{}", info.name);
        }
    }

    #[test]
    fn a_theme_has_the_colours_of_its_file_and_dittos_for_the_rest() {
        let classic = load(Path::new("/nowhere"), "Classic").unwrap();
        assert_eq!((classic.caption_left.css(), classic.caption_right_not_connected.css(), classic.selected_bg.css()), ("#7a96df".into(), "#ffff00".into(), "#1e74d3".into()));
        assert_eq!((classic.caption_size, classic.caption_font_size), (18, 15));
        assert_eq!(classic.description_bg.css(), "#ffffe1");
        // Empty elements, and those that are not there.
        assert_eq!((classic.group_tree_bg, classic.main_window_bg, classic.clip_pasted), (Theme::default().group_tree_bg, Theme::default().main_window_bg, Theme::default().clip_pasted));
        let selenized = load(Path::new("/nowhere"), "Selenized-Dark").unwrap();
        assert_eq!((selenized.caption_size, selenized.caption_font_size), (25, 19), "<CaptionSize /> says nothing");
        assert_eq!(selenized.caption_left_top_most.css(), "#ff00ff", "after a comment");
    }

    #[test]
    fn every_way_of_writing_a_colour() {
        for (text, css) in [
            ("RGB(122, 150, 223)", "#7a96df"), ("rgb(1,2,3)", "#010203"), ("Rgb( 1  2  3 )", "#010203"), ("RGB(1,2,3,4)", "#010203"),
            ("RGB(255)", "#ff0000"), ("RGB(16711680)", "#0000ff"), ("RGB(256, 257, -1)", "#0001ff"), ("RGB(a, b, c)", "#000000"),
            // Ditto takes off the last character, bracket or not.
            ("RGB(1, 2, 30", "#010203"),
            ("#1e74D3", "#1e74d3"), ("#12345g", "#123405"), ("#xyzxyz", "#000000"),
            ("HSL(0, 100%, 50%)", "#ff0000"), ("hsl(120 100% 25%)", "#008000"), ("hsl(210, 50, 40)", "#336699"), ("HSL(0, 0%, 50%)", "#808080"),
            ("hsl(240deg, 100%, 50%)", "#0000ff"), ("hsl(12.5, 33.3%, 66.6%)", "#c6998d"), ("RGB(7\t12\n225)", "#070ce1"), ("hsl(0, 500%, 50%)", "#ff0000"),
            ("65280", "#00ff00"), ("0", "#000000"), ("-1", "#ffffff"), ("red", "#000000"), ("rgba(1,2,3,4)", "#000000"), ("#123", "#000000"), ("&#35;010203", "#010203"),
        ] {
            assert_eq!(colour(text).css(), css, "{text}");
        }
        // Not a whole colour: the one there was before stays.
        for text in ["", "  ", "RGB(1, 2)", "RGB()", "hsl(1, 2%)", "<!-- RGB(1,2,3) -->"] {
            assert_eq!(colour(text), Theme::default().caption_left, "{text:?}");
        }
    }

    #[test]
    fn sizes_are_numbers_and_are_kept_in_range() {
        let sizes = |size: &str, font: &str| {
            let t = theme(&format!("<CaptionSize>{size}</CaptionSize><CaptionFontSize>{font}</CaptionFontSize>"));
            (t.caption_size, t.caption_font_size)
        };
        assert_eq!(sizes("26", "13"), (26, 13));
        assert_eq!(sizes(" 26px ", "\n 13 \n"), (26, 13));
        assert_eq!(sizes("", ""), (25, 19));
        assert_eq!(sizes("RGB(30)", "#101010"), (25, 19), "a colour is no size");
        assert_eq!(sizes("0", "-5"), (16, 8));
        assert_eq!(sizes("99999999999", "1000"), (80, 40));
    }

    #[test]
    fn files_as_people_write_them() {
        for file in [
            "<Ditto_Theme_File Version='3'><Border>#010203</Border></Ditto_Theme_File>",
            "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<!-- a > b -->\r\n<Ditto_Theme_File\r\n Version = \"3\"\r\n Author=\"a > b &amp; c\">\r\n\t<Border >\r\n\t #010203 </Border >\r\n</Ditto_Theme_File>\r\n",
            "<!DOCTYPE x><other/><more><Border>#040506</Border></more><Ditto_Theme_File><Border>#010203</Border><Border>#040506</Border></Ditto_Theme_File>",
            "<Ditto_Theme_File><Nested><Border>#040506</Border></Nested><Empty/><Border><!-- why -->#010203</Border></Ditto_Theme_File>",
        ] {
            assert_eq!(Theme::parse(file.as_bytes()).unwrap().border.css(), "#010203", "{file}");
        }
        assert_eq!(Theme::parse(b"<Ditto_Theme_File/>").unwrap(), Theme::default());
        // Of two it is the first that counts, also if it says nothing.
        for (text, expected) in [("<CaptionSize/><CaptionSize>30</CaptionSize>", 25), ("<CaptionSize></CaptionSize><CaptionSize>30</CaptionSize>", 25), ("<CaptionSize>31</CaptionSize><CaptionSize/>", 31)] {
            assert_eq!(Theme::parse(format!("<Ditto_Theme_File>{text}</Ditto_Theme_File>").as_bytes()).unwrap().caption_size, expected, "{text}");
        }
        // Not UTF-8: as Windows wrote it.
        let document = Document::read(b"<Ditto_Theme_File Version=\"3\" Author=\"J\xfcrgen\" Notes=\"&quot;x&quot; &#228; &unknown; &\"/>").unwrap();
        assert_eq!(document.info("x"), ThemeInfo { name: "x".into(), version: 3, author: "Jürgen".into(), notes: "\"x\" ä &unknown; &".into() });
        for nothing in ["", "text", "<", "<a", "<Ditto_Theme_File", "<Ditto_Theme_File>", "<Theme><Border>#010203</Border></Theme>", "<Ditto_Theme_File><Border>#010203</Ditto_Theme_File>", "<Ditto_Theme_File><Border>#010203</Caption></Ditto_Theme_File>", "</Ditto_Theme_File>", "<Ditto_Theme_File Version=\"3>", "\0\0\0"] {
            assert_eq!(Theme::parse(nothing.as_bytes()), None, "{nothing:?}");
        }
    }

    #[test]
    fn made_up_files_never_make_it_fall_over() {
        let pieces = ["<", ">", "/", "Ditto_Theme_File", "Border", "Version", "=", "\"", "'", "3", "<!--", "-->", "<?", "?>", "&", ";", "#", "RGB(", ")", "hsl(", "%", " ", "é", "\u{1F600}", "#x1F600", "-", "."];
        let mut seed: u32 = 20_261_201;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        for _ in 0..20_000 {
            let text: String = (0..random(12)).map(|_| pieces[random(pieces.len())]).collect();
            let _ = Theme::parse(text.as_bytes());
            let _ = Theme::parse(format!("<Ditto_Theme_File {text}><Border>{text}</Border></Ditto_Theme_File>").as_bytes());
            let _ = read_value(&text);
        }
    }

    #[test]
    fn a_theme_of_ones_own_is_one_of_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Themes");
        assert_eq!(list(&folder).len(), 12, "no folder is no problem");
        std::fs::create_dir(&folder).unwrap();
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
        write("My theme.xml", "<Ditto_Theme_File Version=\"2\" Author=\"me\"><Border>#010203</Border></Ditto_Theme_File>");
        write("Nord.XML", "<Ditto_Theme_File Version=\"3\" Author=\"me\"><Border>#040506</Border></Ditto_Theme_File>");
        write("Too old.xml", "<Ditto_Theme_File Version=\"1\"/>");
        write("Too new.xml", "<Ditto_Theme_File Version=\"100\"/>");
        write("No version.xml", "<Ditto_Theme_File/>");
        write("No theme.xml", "<Theme/>");
        write("notes.txt", "<Ditto_Theme_File Version=\"3\"/>");
        std::fs::create_dir(folder.join("A folder.xml")).unwrap();
        let themes = list(&folder);
        assert_eq!(themes.len(), 13);
        assert_eq!(themes.iter().find(|t| t.name == "My theme").unwrap().author, "me");
        assert_eq!(themes.iter().find(|t| t.name == "Nord").unwrap().author, "me", "one's own goes first");
        assert_eq!(load(&folder, "My theme").unwrap().border.css(), "#010203");
        // It is read again each time: a theme can be worked on while it is in use.
        write("My theme.xml", "<Ditto_Theme_File Version=\"2\"><Border>#0a0b0c</Border></Ditto_Theme_File>");
        assert_eq!(load(&folder, "My theme").unwrap().border.css(), "#0a0b0c");
        // A file that is broken costs nothing but itself.
        write("Classic.xml", "<Ditto_Theme_File");
        assert_eq!(load(&folder, "Classic"), load(Path::new("/nowhere"), "Classic"));
        assert_eq!(list(&folder).iter().find(|t| t.name == "Classic").unwrap().author, "Ditto");
    }

    #[test]
    fn a_theme_is_looked_for_in_its_folder_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Themes");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(dir.path().join("secret.xml"), "<Ditto_Theme_File Version=\"3\"/>").unwrap();
        for name in ["../secret", "..\\secret", "/etc/secret", "C:secret", "", " ", "..", "a\0b", "a\nb", "No such theme"] {
            assert_eq!(load(&folder, name), None, "{name:?}");
        }
        let theme = "<Ditto_Theme_File Version=\"3\"/>";
        let long = |bytes: u64| theme.to_string() + &" ".repeat(bytes as usize - theme.len());
        std::fs::write(folder.join("long.xml"), long(MAX_FILE_BYTES)).unwrap();
        std::fs::write(folder.join("huge.xml"), long(MAX_FILE_BYTES + 1)).unwrap();
        assert_eq!((load(&folder, "long").is_some(), load(&folder, "huge")), (true, None));
    }

    #[test]
    fn the_interface_gets_colours_it_can_use() {
        let json = serde_json::to_value(load(Path::new("/nowhere"), "Nord").unwrap()).unwrap();
        assert_eq!(json["odd_rows_bg"], "#313742");
        assert_eq!(json["caption_size"], 18);
        for (name, value) in json.as_object().unwrap() {
            let css = value.as_str().is_some_and(|s| s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit()));
            assert!(css || value.is_i64(), "{name}: {value}");
        }
    }
}
