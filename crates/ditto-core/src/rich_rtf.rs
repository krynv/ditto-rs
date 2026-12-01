//! RTF into the paragraphs and runs of [`crate::rich`], and these into RTF.

use std::collections::HashMap;

use crate::rich::{Align, Builder, Format, List, MAX_DEPTH, MAX_INDENT, Rich, STEP, Style};
use crate::text::cp1252_char;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Text,
    Fonts,
    Colors,
    /// What is not shown, such as the author's name, or a picture.
    Elsewhere,
    /// The bullet or the number of an item of a list.
    Marker,
}

/// How far the text of a list's items is indented, in twips; their bullets and numbers are half
/// as far, as word processors have it.
const LIST_INDENT: u16 = 720;
/// The numbered lists of a document that each count for themselves.
const MAX_LISTS: usize = 200;

#[derive(Debug, Clone)]
struct Group {
    style: Style,
    place: Place,
    /// How many characters stand in for one that only newer programs know (`\uc`).
    stand_in: usize,
    format: Format,
    /// In a table, whose cells have formats of their own.
    cell: bool,
}

pub(crate) fn read(rtf: &str) -> Rich {
    let chars: Vec<char> = rtf.chars().collect();
    let mut out = Builder::default();
    out.list_indent = LIST_INDENT;
    let mut groups = vec![Group { style: Style::default(), place: Place::Text, stand_in: 1, format: Format::default(), cell: false }];
    let mut marker = String::new();
    let mut fonts: HashMap<i32, String> = HashMap::new();
    let mut colors: Vec<Option<[u8; 3]>> = Vec::new();
    let (mut font, mut font_name, mut rgb, mut rgb_set) = (0, String::new(), [0u8; 3], false);
    let (mut skip, mut high, mut optional, mut too_deep) = (0usize, None::<u16>, false, 0usize);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        let mut text: Option<char> = None;
        match c {
            '{' => {
                skip = 0;
                if groups.len() > MAX_DEPTH {
                    too_deep += 1;
                } else {
                    groups.push(groups.last().expect("the outermost group").clone());
                }
                optional = false;
            }
            '}' => {
                skip = 0;
                if too_deep > 0 {
                    too_deep -= 1;
                } else if groups.len() > 1 {
                    let was = groups.pop().map(|g| g.place);
                    if was == Some(Place::Marker) && groups.last().is_some_and(|g| g.place != Place::Marker) {
                        let number = marker.contains(|c: char| c.is_ascii_digit()) || marker.trim_end().ends_with(['.', ')']);
                        out.item = if number { List::Number } else { List::Bullet };
                        marker.clear();
                    }
                }
            }
            '\r' | '\n' => {}
            '\\' => {
                let Some(&next) = chars.get(i) else { break };
                let group = groups.last_mut().expect("the outermost group");
                if next.is_ascii_alphabetic() {
                    let start = i;
                    while chars.get(i).is_some_and(char::is_ascii_alphabetic) {
                        i += 1;
                    }
                    let word: String = chars[start..i].iter().collect();
                    let number_start = i;
                    if chars.get(i) == Some(&'-') {
                        i += 1;
                    }
                    while chars.get(i).is_some_and(char::is_ascii_digit) && i - number_start < 11 {
                        i += 1;
                    }
                    let number: Option<i32> = chars[number_start..i].iter().collect::<String>().parse().ok();
                    if chars.get(i) == Some(&' ') {
                        i += 1;
                    }
                    let on = number != Some(0);
                    let n = number.unwrap_or(0);
                    let color = |n: i32| usize::try_from(n).ok().and_then(|n| colors.get(n)).copied().flatten();
                    match word.as_str() {
                        "fonttbl" => group.place = Place::Fonts,
                        "colortbl" => group.place = Place::Colors,
                        "pntext" | "listtext" => group.place = Place::Marker,
                        "info" | "pict" | "stylesheet" | "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr" | "footerf" | "footnote" | "object" | "listtable"
                        | "listoverridetable" | "fldinst" | "nonshppict" | "xmlnstbl" | "themedata" | "datastore" | "generator" => group.place = Place::Elsewhere,
                        _ if optional => group.place = Place::Elsewhere,
                        "bin" => i = (i + usize::try_from(n).unwrap_or(0)).min(chars.len()),
                        "f" if group.place == Place::Fonts => font = n,
                        "red" => (rgb[0], rgb_set) = (n.clamp(0, 255) as u8, true),
                        "green" => (rgb[1], rgb_set) = (n.clamp(0, 255) as u8, true),
                        "blue" => (rgb[2], rgb_set) = (n.clamp(0, 255) as u8, true),
                        "f" => group.style.font = fonts.get(&n).cloned(),
                        "b" => group.style.bold = on,
                        "i" => group.style.italic = on,
                        "ul" | "uldb" | "uld" | "ulw" | "ulth" | "ulwave" | "uldash" => group.style.underline = on,
                        "ulnone" => group.style.underline = false,
                        "strike" | "striked" => group.style.strike = on,
                        "cf" => group.style.color = color(n),
                        "highlight" | "cb" | "chcbpat" => group.style.back = color(n).filter(|c| *c != [255, 255, 255]),
                        "fs" => group.style.size = u16::try_from(n).ok().filter(|s| (2..=800).contains(s)),
                        "plain" => group.style = Style::default(),
                        "uc" => group.stand_in = usize::try_from(n).unwrap_or(1).min(8),
                        "par" | "line" | "sect" | "page" if group.place == Place::Text => {
                            out.format = if group.cell { Format::default() } else { group.format };
                            out.end(true);
                        }
                        "pard" => (group.format, group.cell) = (Format::default(), false),
                        "intbl" => group.cell = true,
                        "ql" => group.format.align = Align::Auto,
                        "qc" => group.format.align = Align::Center,
                        "qr" => group.format.align = Align::Right,
                        "qj" => group.format.align = Align::Justify,
                        "li" => group.format.indent = n.clamp(0, i32::from(MAX_INDENT)) as u16,
                        "tab" if group.place == Place::Marker => {}
                        "tab" | "cell" => text = Some('\t'),
                        "row" if group.place == Place::Text => out.end(true),
                        "emdash" => text = Some('\u{2014}'),
                        "endash" => text = Some('\u{2013}'),
                        "lquote" => text = Some('\u{2018}'),
                        "rquote" => text = Some('\u{2019}'),
                        "ldblquote" => text = Some('\u{201c}'),
                        "rdblquote" => text = Some('\u{201d}'),
                        "bullet" => text = Some('\u{2022}'),
                        "u" => {
                            let unit = n as u16;
                            match (high.take(), unit) {
                                (Some(h), 0xDC00..=0xDFFF) => text = char::from_u32(0x10000 + ((u32::from(h) - 0xD800) << 10) + (u32::from(unit) - 0xDC00)),
                                (_, 0xD800..=0xDBFF) => high = Some(unit),
                                _ => text = char::from_u32(u32::from(unit)),
                            }
                            if let Some(t) = text.take() {
                                put(&mut out, groups.last().expect("the outermost group"), t, &mut font_name, &mut fonts, font, &mut colors, &mut rgb, &mut rgb_set, &mut marker);
                            }
                            skip = groups.last().expect("the outermost group").stand_in;
                            optional = false;
                            continue;
                        }
                        _ => {}
                    }
                    optional = false;
                } else {
                    i += 1;
                    match next {
                        '\\' | '{' | '}' => text = Some(next),
                        '~' => text = Some('\u{a0}'),
                        '_' => text = Some('-'),
                        '*' => optional = true,
                        '\r' | '\n' if group.place == Place::Text => out.end(true),
                        '\'' => {
                            let byte: String = chars[i..].iter().take(2).collect();
                            i = (i + 2).min(chars.len());
                            text = u8::from_str_radix(&byte, 16).ok().map(cp1252_char);
                        }
                        _ => {}
                    }
                }
            }
            c => text = Some(c),
        }
        if let Some(t) = text {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            put(&mut out, groups.last().expect("the outermost group"), t, &mut font_name, &mut fonts, font, &mut colors, &mut rgb, &mut rgb_set, &mut marker);
        }
    }
    out.finish()
}

/// One character, where it belongs.
#[allow(clippy::too_many_arguments)]
fn put(out: &mut Builder, group: &Group, c: char, name: &mut String, fonts: &mut HashMap<i32, String>, font: i32, colors: &mut Vec<Option<[u8; 3]>>, rgb: &mut [u8; 3], rgb_set: &mut bool, marker: &mut String) {
    match group.place {
        Place::Text => {
            out.format = if group.cell { Format::default() } else { group.format };
            out.push(c.encode_utf8(&mut [0; 4]), &group.style);
        }
        Place::Marker if marker.len() < 20 => marker.push(c),
        Place::Fonts if c == ';' => {
            let named = crate::rich::font_name(name);
            name.clear();
            if let (Some(n), true) = (named, fonts.len() < 1000) {
                fonts.entry(font).or_insert(n);
            }
        }
        Place::Fonts if name.len() < 200 => name.push(c),
        // The first entry is usually empty: the colour the text has anyway.
        Place::Colors if c == ';' && colors.len() < 10_000 => {
            colors.push(std::mem::take(rgb_set).then_some(*rgb));
            *rgb = [0; 3];
        }
        _ => {}
    }
}

/// The levels of a list, as programs that know lists want them.
fn levels(kind: List, symbol: usize) -> String {
    let mut out = String::new();
    for level in 0..9u16 {
        let (form, text, numbers, font) = match kind {
            List::Number => (0, format!("\\'02\\'0{level}."), "\\'01", 0),
            _ => (23, "\\'01\\'b7".to_string(), "", symbol),
        };
        out.push_str(&format!("{{\\listlevel\\levelnfc{form}\\levelnfcn{form}\\leveljc0\\leveljcn0\\levelfollow0\\levelstartat1\\levelspace0\\levelindent0{{\\leveltext{text};}}{{\\levelnumbers{numbers};}}\\f{font}\\fi-360\\li{}}}", LIST_INDENT + STEP * level));
    }
    out
}

/// Which list each paragraph is an item of, counted from 1 (the bullets are the first), and its
/// number in that list.
fn numbering(rich: &Rich) -> (Vec<(usize, usize)>, usize) {
    let mut lists = 1;
    // The numbered list that is going on, for each depth.
    let mut going: Vec<Option<(usize, usize)>> = Vec::new();
    let items = rich.0.iter().map(|p| {
        let depth = p.format.depth();
        going.truncate(depth);
        going.resize(depth, None);
        match (p.format.list, going.last_mut()) {
            (List::Number, Some(here)) => {
                let (list, n) = here.unwrap_or_else(|| {
                    lists = (lists + 1).min(MAX_LISTS);
                    (lists, 0)
                });
                *here = Some((list, n + 1));
                (list, n + 1)
            }
            (_, Some(here)) => {
                *here = None;
                (1, 0)
            }
            _ => (0, 0),
        }
    });
    let items = items.collect();
    (items, lists)
}

pub(crate) fn write(rich: &Rich) -> String {
    let mut fonts: Vec<&str> = vec!["Arial"];
    let mut colors: Vec<[u8; 3]> = Vec::new();
    for (_, s) in rich.0.iter().flat_map(|p| &p.runs) {
        if let Some(f) = s.font.as_deref().filter(|f| !fonts.contains(f)) {
            fonts.push(f);
        }
        for c in [s.color, s.back].into_iter().flatten() {
            if !colors.contains(&c) {
                colors.push(c);
            }
        }
    }
    let symbol = fonts.len();
    let mut out = String::from("{\\rtf1\\ansi\\deff0{\\fonttbl");
    for (i, f) in fonts.iter().enumerate() {
        out.push_str(&format!("{{\\f{i} {};}}", crate::multi_paste::rtf_of(f)));
    }
    let in_lists = rich.0.iter().any(|p| p.format.list != List::None);
    if in_lists {
        out.push_str(&format!("{{\\f{symbol}\\fnil\\fcharset2 Symbol;}}"));
    }
    out.push_str("}{\\colortbl;");
    for c in &colors {
        out.push_str(&format!("\\red{}\\green{}\\blue{};", c[0], c[1], c[2]));
    }
    out.push('}');
    let (items, lists) = numbering(rich);
    if in_lists {
        out.push_str("{\\*\\listtable");
        for id in 1..=lists {
            out.push_str(&format!("{{\\list\\listtemplateid{id}\\listhybrid{}{{\\listname ;}}\\listid{id}}}", levels(if id == 1 { List::Bullet } else { List::Number }, symbol)));
        }
        out.push_str("}{\\*\\listoverridetable");
        for id in 1..=lists {
            out.push_str(&format!("{{\\listoverride\\listid{id}\\listoverridecount0\\ls{id}}}"));
        }
        out.push('}');
    }
    let color = |c: [u8; 3]| colors.iter().position(|o| *o == c).map_or(0, |i| i + 1);
    for (n, (p, (list, number))) in rich.0.iter().zip(items).enumerate() {
        if n > 0 {
            out.push_str("\\par");
        }
        out.push_str("\\pard");
        let level = p.format.depth().saturating_sub(1).min(8);
        match p.format.list {
            List::None if p.format.indent > 0 => out.push_str(&format!("\\li{}", p.format.indent)),
            List::None => {}
            // Twice: for the programs that know lists, and for those that only know paragraphs
            // with a bullet or a number. (The text of either is `\pntext`, which both pass over:
            // Windows' own control shows `\listtext`.)
            List::Bullet => out.push_str(&format!("{{\\pntext\\f{symbol}\\'b7\\tab}}{{\\*\\pn\\pnlvlblt\\ilvl{level}\\ls{list}\\pnrnot0\\pnf{symbol}\\pnindent0{{\\pntxtb\\'b7}}}}")),
            List::Number => out.push_str(&format!("{{\\pntext\\f0 {number}.\\tab}}{{\\*\\pn\\pnlvlbody\\ilvl{level}\\ls{list}\\pnrnot0\\pnf0\\pnindent0\\pnstart1\\pndec{{\\pntxta.}}}}")),
        }
        if list > 0 {
            out.push_str(&format!("\\ls{list}\\ilvl{level}\\fi-360\\li{}", LIST_INDENT + p.format.indent));
        }
        out.push_str(match p.format.align {
            Align::Auto | Align::Left => "",
            Align::Center => "\\qc",
            Align::Right => "\\qr",
            Align::Justify => "\\qj",
        });
        out.push(' ');
        for (text, s) in &p.runs {
            out.push_str("{\\plain");
            if let Some(f) = &s.font {
                out.push_str(&format!("\\f{}", fonts.iter().position(|o| o == f).unwrap_or(0)));
            }
            out.push_str(&format!("\\fs{}", s.size.unwrap_or(24)));
            for (on, word) in [(s.bold, "\\b"), (s.italic, "\\i"), (s.underline, "\\ul"), (s.strike, "\\strike")] {
                if on {
                    out.push_str(word);
                }
            }
            if let Some(c) = s.color {
                out.push_str(&format!("\\cf{}", color(c)));
            }
            if let Some(c) = s.back {
                out.push_str(&format!("\\highlight{0}\\cb{0}", color(c)));
            }
            out.push(' ');
            out.push_str(&crate::multi_paste::rtf_of(text));
            out.push('}');
        }
    }
    out.push('}');
    out
}
