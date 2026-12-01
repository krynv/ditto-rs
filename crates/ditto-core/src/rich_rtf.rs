//! RTF into the paragraphs and runs of [`crate::rich`].

use std::collections::HashMap;

use crate::rich::{Builder, MAX_DEPTH, Rich, Style};
use crate::text::cp1252_char;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Text,
    Fonts,
    Colors,
    /// What is not shown, such as the author's name, or a picture.
    Elsewhere,
    /// The bullet of a paragraph of a list.
    Bullet,
}

#[derive(Debug, Clone)]
struct Group {
    style: Style,
    place: Place,
    /// How many characters stand in for one that only newer programs know (`\uc`).
    stand_in: usize,
}

pub(crate) fn read(rtf: &str) -> Rich {
    let chars: Vec<char> = rtf.chars().collect();
    let mut out = Builder::default();
    let mut groups = vec![Group { style: Style::default(), place: Place::Text, stand_in: 1 }];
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
                    groups.pop();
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
                        "pntext" | "listtext" => {
                            group.place = Place::Bullet;
                            out.now.bullet = true;
                        }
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
                            let bullet = out.now.bullet && word == "line";
                            out.end(true);
                            out.now.bullet = bullet;
                        }
                        "pard" => {}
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
                                put(&mut out, groups.last().expect("the outermost group"), t, &mut font_name, &mut fonts, font, &mut colors, &mut rgb, &mut rgb_set);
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
            put(&mut out, groups.last().expect("the outermost group"), t, &mut font_name, &mut fonts, font, &mut colors, &mut rgb, &mut rgb_set);
        }
    }
    out.finish()
}

/// One character, where it belongs.
#[allow(clippy::too_many_arguments)]
fn put(out: &mut Builder, group: &Group, c: char, name: &mut String, fonts: &mut HashMap<i32, String>, font: i32, colors: &mut Vec<Option<[u8; 3]>>, rgb: &mut [u8; 3], rgb_set: &mut bool) {
    match group.place {
        Place::Text => out.push(c.encode_utf8(&mut [0; 4]), &group.style),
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
