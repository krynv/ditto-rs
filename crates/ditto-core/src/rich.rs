//! Formatted text that can be edited (Ditto: `CDittoRulerRichEditCtrl`). A clip's HTML or RTF is
//! read into paragraphs of runs, and these are written as HTML and RTF again. What the window
//! shows and what is saved is only ever what is written here: no markup of the clip's own, no
//! scripts and nothing that is loaded from anywhere.

use crate::model::{ClipContent, formats};
use crate::text;
use crate::transform::LINE_ENDING;

/// Deeper than this nothing is nested in a document that somebody has written.
pub(crate) const MAX_DEPTH: usize = 400;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Style {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) strike: bool,
    pub(crate) color: Option<[u8; 3]>,
    pub(crate) back: Option<[u8; 3]>,
    /// In half points, as RTF counts.
    pub(crate) size: Option<u16>,
    pub(crate) font: Option<String>,
    pub(crate) link: Option<String>,
}

/// One step of the editor's indent, in twips (Ditto's tab stops, `CRulerRichEditCtrl`).
pub(crate) const STEP: u16 = 640;
/// A row of the list has no room for more than this.
const ROW_PARAGRAPHS: usize = 10;
const ROW_CHARS: usize = 600;
/// No paragraph is indented by more than ten inches.
pub(crate) const MAX_INDENT: u16 = 14_400;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Align {
    /// Where the text itself starts.
    #[default]
    Auto,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum List {
    #[default]
    None,
    Bullet,
    Number,
}

/// What a paragraph looks like as a whole.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Format {
    pub(crate) align: Align,
    /// In twips, as RTF counts. For an item of a list: how much more than the list itself.
    pub(crate) indent: u16,
    pub(crate) list: List,
}

impl Format {
    /// How deep in a list an item is, from 1 on; 0 for what is no item.
    pub(crate) fn depth(&self) -> usize {
        if self.list == List::None { 0 } else { 1 + usize::from((self.indent + STEP / 2) / STEP) }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Paragraph {
    pub(crate) runs: Vec<(String, Style)>,
    pub(crate) format: Format,
}

/// A text with its formatting.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rich(pub(crate) Vec<Paragraph>);

/// The formats with formatting that a clip may be saved with (the capture options).
#[derive(Debug, Clone, Copy)]
pub struct Saved {
    pub html: bool,
    pub rtf: bool,
}

/// What a clip looks like in the editor, or `None` if it has no formatting to keep.
pub fn editable(content: &ClipContent) -> Option<String> {
    let rich = content.html().map(Rich::from_html).or_else(|| content.rtf().map(Rich::from_rtf))?;
    (!rich.0.is_empty()).then(|| rich.to_editor())
}

/// What a row of the list shows of a clip with RTF (Ditto `DrawRTF`): its beginning, with its
/// fonts, sizes and colours. Nothing for a clip without RTF, as in Ditto.
pub fn row(content: &ClipContent) -> Option<String> {
    let rich = Rich::from_rtf(content.rtf()?).head(ROW_PARAGRAPHS, ROW_CHARS);
    (!rich.0.is_empty()).then(|| rich.to_editor())
}

/// A clip that was edited in the editor: its plain text, and its HTML and RTF if it had them. A
/// clip that had neither gets what may be saved, once there is formatting in it. Custom formats
/// would not match the text any more.
pub fn edited(content: &ClipContent, html: &str, saved: Saved) -> ClipContent {
    let rich = Rich::from_editor(html);
    let mut new = content.clone();
    crate::custom_formats::remove_all(&mut new);
    new.set(formats::TEXT, rich.to_text().into_bytes());
    let (had_html, had_rtf) = (content.html().is_some(), content.rtf().is_some());
    let first = !had_html && !had_rtf && !rich.is_plain();
    if had_html || (first && saved.html) {
        new.set(formats::HTML, rich.to_html().into_bytes());
    }
    if had_rtf || (first && saved.rtf) {
        new.set(formats::RTF, rich.to_rtf().into_bytes());
    }
    new
}

/// Where the text goes while a document is read.
#[derive(Default)]
pub(crate) struct Builder {
    done: Vec<Paragraph>,
    pub(crate) now: Paragraph,
    /// A space, in the style it has, that only counts if text follows in the same paragraph.
    space: Option<Style>,
    /// What the paragraphs that start here look like.
    pub(crate) format: Format,
    /// The next paragraph is an item of such a list.
    pub(crate) item: List,
    /// How much of an item's indent is that of the list.
    pub(crate) list_indent: u16,
    /// In an item: the paragraphs after its first one are in line with its text.
    in_item: bool,
}

impl Builder {
    /// What the paragraph that starts now looks like.
    fn start(&mut self) {
        let Format { align, indent, .. } = self.format;
        let list = std::mem::take(&mut self.item);
        let indent = match list {
            List::None if self.in_item => indent.saturating_add(STEP),
            List::None => indent,
            _ => indent.saturating_sub(self.list_indent),
        };
        self.now.format = Format { align, indent: indent.min(MAX_INDENT), list };
    }

    pub(crate) fn push(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
        }
        if self.now.runs.is_empty() {
            self.start();
        }
        match self.now.runs.last_mut() {
            Some((last, s)) if s == style => last.push_str(text),
            _ => self.now.runs.push((text.to_string(), style.clone())),
        }
    }

    /// Text in which white space counts as one space, as in HTML.
    fn push_collapsed(&mut self, text: &str, style: &Style) {
        for c in text.chars() {
            if c.is_ascii_whitespace() {
                if !self.now.runs.is_empty() {
                    self.space.get_or_insert_with(|| style.clone());
                }
                continue;
            }
            if let Some(of) = self.space.take() {
                self.push(" ", &of);
            }
            // A space that is to stay is what an editor writes for the second of two.
            self.push(if c == '\u{a0}' { ' ' } else { c }.encode_utf8(&mut [0; 4]), style);
        }
    }

    pub(crate) fn end(&mut self, always: bool) {
        self.space = None;
        if always && self.now.runs.is_empty() {
            self.start();
        }
        let now = std::mem::take(&mut self.now);
        if always || !now.runs.is_empty() {
            self.done.push(now);
        }
    }

    pub(crate) fn finish(mut self) -> Rich {
        self.end(false);
        Rich(self.done)
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn css_color(value: &str) -> Option<[u8; 3]> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        return match d.len() {
            3 | 4 => Some([d[0] * 17, d[1] * 17, d[2] * 17]),
            6 | 8 => Some([d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5]]),
            _ => None,
        };
    }
    if let Some(rest) = v.strip_prefix("rgb") {
        let inner = rest.trim_start_matches('a').trim().strip_prefix('(')?.strip_suffix(')')?;
        let n: Vec<f32> = inner.split([',', ' ', '/']).filter(|p| !p.is_empty()).map(|p| p.trim_end_matches('%').parse().ok()).collect::<Option<_>>()?;
        // Nothing to see is no colour.
        return (n.len() >= 3 && n.get(3).is_none_or(|a| *a > 0.0)).then(|| [n[0] as u8, n[1] as u8, n[2] as u8]);
    }
    Some(match v.as_str() {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "orange" => [255, 165, 0],
        "purple" => [128, 0, 128],
        "gray" | "grey" => [128, 128, 128],
        "navy" => [0, 0, 128],
        "teal" => [0, 128, 128],
        "maroon" => [128, 0, 0],
        _ => return None,
    })
}

/// A font's name as it can be written into a style and a font table.
pub(crate) fn font_name(value: &str) -> Option<String> {
    let first = value.split(',').next()?.trim().trim_matches(['"', '\'']).trim();
    let clean: String = first.chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).take(64).collect();
    // What is worked out somewhere else is no name.
    (!clean.is_empty() && clean != "inherit" && clean != "initial" && !first.contains('(')).then_some(clean)
}

fn safe_link(href: &str) -> Option<String> {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    (["http://", "https://", "mailto:", "file://"].iter().any(|p| lower.starts_with(p)) && !h.contains(char::is_control)).then(|| h.to_string())
}

/// A length of CSS in twips.
fn twips(value: &str) -> Option<u16> {
    let v = value.trim();
    if v == "0" {
        return Some(0);
    }
    let unit = v.find(|c: char| c.is_ascii_alphabetic())?;
    let n: f32 = v[..unit].trim().parse().ok()?;
    // What a browser indents by is one step.
    if n == 40.0 && &v[unit..] == "px" {
        return Some(STEP);
    }
    let each = match &v[unit..] {
        "px" => 15.0,
        "pt" => 20.0,
        "pc" => 240.0,
        "in" => 1440.0,
        "cm" => 567.0,
        "mm" => 56.7,
        _ => return None,
    };
    Some((n * each).round().clamp(0.0, f32::from(MAX_INDENT)) as u16)
}

fn alignment(value: &str) -> Option<Align> {
    Some(match value {
        "start" | "auto" | "-webkit-auto" | "initial" => Align::Auto,
        "left" => Align::Left,
        "center" | "middle" | "-webkit-center" => Align::Center,
        "right" | "end" => Align::Right,
        "justify" => Align::Justify,
        _ => return None,
    })
}

/// What a `style="…"` changes of a paragraph. `margin` is how far it is indented.
fn apply_block_css(css: &str, align: &mut Align, margin: &mut Option<u16>) {
    for part in css.split(';') {
        let Some((name, value)) = part.split_once(':') else { continue };
        let value = value.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
        match name.trim().to_ascii_lowercase().as_str() {
            "text-align" => *align = alignment(&value).unwrap_or(*align),
            "margin-left" | "margin-inline-start" => *margin = twips(&value).or(*margin),
            "margin" => {
                let sides: Vec<&str> = value.split_ascii_whitespace().collect();
                let left = match sides.len() {
                    1 => sides[0],
                    2 | 3 => sides[1],
                    4 => sides[3],
                    _ => continue,
                };
                *margin = twips(left).or(*margin);
            }
            _ => {}
        }
    }
}

/// What a `style="…"` changes of the text, and whether white space is kept.
fn apply_css(css: &str, style: &mut Style, keep_space: &mut bool) {
    for part in css.split(';') {
        let Some((name, value)) = part.split_once(':') else { continue };
        let value = value.trim().trim_end_matches("!important").trim();
        let lower = value.to_ascii_lowercase();
        match name.trim().to_ascii_lowercase().as_str() {
            "font-weight" => style.bold = lower.starts_with("bold") || lower.parse::<u32>().is_ok_and(|w| w >= 600),
            "font-style" => style.italic = lower.starts_with("italic") || lower.starts_with("oblique"),
            "text-decoration" | "text-decoration-line" => {
                style.underline = lower.contains("underline");
                style.strike = lower.contains("line-through");
            }
            "color" => style.color = css_color(&lower).or(style.color),
            "background" | "background-color" => style.back = css_color(&lower).filter(|c| *c != [255, 255, 255]).or(style.back),
            "font-family" => style.font = font_name(value).or(style.font.take()),
            "font-size" => {
                let half = lower.strip_suffix("pt").and_then(|n| n.trim().parse::<f32>().ok()).map(|n| n * 2.0)
                    .or_else(|| lower.strip_suffix("px").and_then(|n| n.trim().parse::<f32>().ok()).map(|n| n * 1.5));
                style.size = half.filter(|h| (2.0..=800.0).contains(h)).map(|h| h.round() as u16).or(style.size);
            }
            "white-space" => *keep_space = lower.starts_with("pre") || lower.starts_with("break-spaces"),
            _ => {}
        }
    }
}

/// The attributes of a tag that matter here, with their entities decoded.
fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag.trim_start_matches(|c: char| !c.is_ascii_whitespace());
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        let end = rest.find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/').unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        let name = &rest[..end];
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => after[1..].split_once(q).unwrap_or((&after[1..], "")),
                _ => after.split_at(after.find(|c: char| c.is_ascii_whitespace()).unwrap_or(after.len())),
            };
        }
        if name.eq_ignore_ascii_case(wanted) {
            return Some(text::decode_entities(value).trim().to_string()).filter(|v| !v.is_empty());
        }
    }
}

/// The end of a tag that starts at 0: a `>` in a quoted value is none.
fn tag_end(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in rest.char_indices() {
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

/// An element that is open while HTML is read.
#[derive(Clone, Default)]
struct Open {
    name: String,
    style: Style,
    /// White space counts.
    keep: bool,
    format: Format,
    /// The kind of the innermost list, and how many lists it is in.
    list: List,
    lists: usize,
    item: bool,
    table: bool,
}

fn read_html(html: &str, keep: bool) -> Rich {
    let mut out = Builder::default();
    let mut open: Vec<Open> = vec![Open { keep, ..Open::default() }];
    let mut rest = html;
    while !rest.is_empty() {
        let now = open.last().cloned().unwrap_or_default();
        (out.format, out.in_item) = (now.format, now.item);
        let Some(at) = rest.find('<') else {
            add_text(&mut out, rest, &now.style, now.keep);
            break;
        };
        add_text(&mut out, &rest[..at], &now.style, now.keep);
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |e| &comment[e + 3..]);
            continue;
        }
        let after = rest[1..].chars().next().unwrap_or(' ');
        if !(after.is_ascii_alphabetic() || after == '/' || after == '!' || after == '?') {
            add_text(&mut out, "<", &now.style, now.keep);
            rest = &rest[1..];
            continue;
        }
        let Some(end) = tag_end(rest) else { break };
        let tag = rest[1..end].trim();
        rest = &rest[end + 1..];
        let closing = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split(|c: char| c.is_ascii_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        let block = matches!(name.as_str(), "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "ul" | "ol" | "blockquote" | "center" | "tr" | "table" | "pre" | "section" | "article" | "header" | "footer" | "dl" | "dt" | "dd" | "body" | "html");
        if matches!(name.as_str(), "script" | "style" | "head" | "title" | "template" | "noscript" | "svg" | "iframe" | "object") && !closing && !tag.ends_with('/') {
            let lower = rest.to_ascii_lowercase();
            rest = lower.find(&format!("</{name}")).map_or("", |e| &rest[e..]);
            continue;
        }
        match name.as_str() {
            "br" => {
                out.end(true);
                continue;
            }
            "hr" | "" | "!doctype" | "meta" | "link" | "img" | "input" | "wbr" | "col" => continue,
            "td" | "th" if closing => {
                out.push("\t", &now.style);
                continue;
            }
            _ => {}
        }
        if block {
            out.end(false);
        }
        if closing {
            if let Some(i) = open.iter().rposition(|o| o.name == name).filter(|i| *i > 0) {
                open.truncate(i);
            }
            if name == "li" {
                out.item = List::None;
            }
            continue;
        }
        if tag.ends_with('/') || open.len() >= MAX_DEPTH {
            continue;
        }
        let mut new = Open { name, ..now };
        let mut margin = None;
        let name = new.name.as_str();
        match name {
            "b" | "strong" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "th" => new.style.bold = true,
            "i" | "em" | "cite" | "var" => new.style.italic = true,
            "u" | "ins" => new.style.underline = true,
            "s" | "strike" | "del" => new.style.strike = true,
            "code" | "kbd" | "samp" | "tt" | "pre" => {
                new.style.font = Some("Courier New".into());
                new.keep |= name == "pre";
            }
            "a" => new.style.link = attribute(tag, "href").and_then(|h| safe_link(&h)).or(new.style.link),
            "font" => {
                new.style.color = attribute(tag, "color").and_then(|c| css_color(&c)).or(new.style.color);
                new.style.font = attribute(tag, "face").and_then(|f| font_name(&f)).or(new.style.font);
            }
            "ul" | "ol" => {
                new.list = if name == "ol" { List::Number } else { List::Bullet };
                margin = (new.lists > 0).then_some(STEP);
                new.lists += 1;
            }
            "li" => {
                out.item = if new.list == List::None { List::Bullet } else { new.list };
                new.item = true;
            }
            "blockquote" => margin = Some(STEP),
            "center" => new.format.align = Align::Center,
            "table" => new.table = true,
            _ => {}
        }
        let css = attribute(tag, "style");
        // What a table's cells look like says nothing about a row of them, which is a paragraph here.
        if block && !new.table {
            if let Some(a) = attribute(tag, "align").and_then(|a| alignment(&a.to_ascii_lowercase())) {
                new.format.align = a;
            }
            let mut own = margin;
            apply_block_css(css.as_deref().unwrap_or(""), &mut new.format.align, &mut own);
            // The margin of a list makes room for its bullets.
            let margin = if new.list != List::None && matches!(name, "ul" | "ol") { margin } else { own };
            new.format.indent = new.format.indent.saturating_add(margin.unwrap_or(0)).min(MAX_INDENT);
        }
        if let Some(css) = css {
            apply_css(&css, &mut new.style, &mut new.keep);
        }
        open.push(new);
    }
    out.finish()
}

impl Rich {
    pub fn from_html(html: &str) -> Rich {
        read_html(html, false)
    }

    /// What the editor holds: white space counts there, as it does in a text.
    pub fn from_editor(html: &str) -> Rich {
        read_html(html, true)
    }

    /// Its beginning: so many paragraphs at most, with so many characters in all.
    fn head(mut self, paragraphs: usize, mut chars: usize) -> Rich {
        self.0.truncate(paragraphs);
        for p in &mut self.0 {
            for (text, _) in &mut p.runs {
                let cut = text::truncate_chars(text, chars).len();
                text.truncate(cut);
                chars -= text.chars().count().min(chars);
            }
            p.runs.retain(|(text, _)| !text.is_empty());
        }
        self
    }

    /// No formatting at all: what is left is its text.
    pub fn is_plain(&self) -> bool {
        self.0.iter().all(|p| p.format == Format::default() && p.runs.iter().all(|(_, s)| *s == Style::default()))
    }

    /// HTML that only has what this module knows.
    pub fn to_html(&self) -> String {
        self.write_html(false)
    }

    /// The same for the editor: white space counts there anyway, and what is indented is so in
    /// the way that the editor's own commands indent.
    pub fn to_editor(&self) -> String {
        self.write_html(true)
    }

    fn write_html(&self, editor: bool) -> String {
        let tag = |l: &List| if *l == List::Number { "ol" } else { "ul" };
        let mut out = String::new();
        let mut lists: Vec<List> = Vec::new();
        for p in &self.0 {
            let Format { align, indent, list } = p.format;
            let depth = p.format.depth();
            while lists.len() > depth || (depth > 0 && lists.len() == depth && lists[depth - 1] != list) {
                out.push_str(&format!("</{}>", tag(&lists.pop().unwrap_or_default())));
            }
            while lists.len() < depth {
                lists.push(list);
                out.push_str(&format!("<{}>", tag(&list)));
            }
            let mut css = String::from(match align {
                Align::Auto => "",
                Align::Left => "text-align:left;",
                Align::Center => "text-align:center;",
                Align::Right => "text-align:right;",
                Align::Justify => "text-align:justify;",
            });
            let mut quotes = 0;
            if depth == 0 && indent > 0 {
                if editor {
                    let step = |px: f32| format!("<blockquote style=\"margin:0 0 0 {px}px;border:none;padding:0px;\">");
                    out.push_str(&step(40.0).repeat(usize::from(indent / STEP)));
                    quotes = usize::from(indent / STEP);
                    if indent % STEP > 0 {
                        out.push_str(&step(f32::from(indent % STEP) / 15.0));
                        quotes += 1;
                    }
                } else {
                    css.push_str(&format!("margin-left:{}pt;", f32::from(indent) / 20.0));
                }
            }
            out.push_str(if depth > 0 { "<li" } else { "<div" });
            if !css.is_empty() {
                out.push_str(&format!(" style=\"{css}\""));
            }
            out.push('>');
            let (mut spaced, last) = (true, p.runs.len().saturating_sub(1));
            for (i, (text, s)) in p.runs.iter().enumerate() {
                let mut css = String::new();
                if let Some(c) = s.color {
                    css.push_str(&format!("color:{};", hex(c)));
                }
                if let Some(c) = s.back {
                    css.push_str(&format!("background-color:{};", hex(c)));
                }
                if let Some(size) = s.size {
                    css.push_str(&format!("font-size:{}pt;", f32::from(size) / 2.0));
                }
                if let Some(font) = &s.font {
                    css.push_str(&format!("font-family:{font};"));
                }
                // Spaces and tabs count, in the editor and in what is pasted.
                if !editor && (text.contains("  ") || text.contains('\t') || (spaced && text.starts_with(' ')) || (i == last && text.ends_with(' '))) {
                    css.push_str("white-space:pre-wrap;");
                }
                spaced = text.ends_with([' ', '\t']);
                let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                let mut html = if css.is_empty() { escaped } else { format!("<span style=\"{css}\">{escaped}</span>") };
                for (on, tag) in [(s.strike, "s"), (s.underline, "u"), (s.italic, "i"), (s.bold, "b")] {
                    if on {
                        html = format!("<{tag}>{html}</{tag}>");
                    }
                }
                if let Some(link) = &s.link {
                    html = format!("<a href=\"{}\">{html}</a>", link.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;"));
                }
                out.push_str(&html);
            }
            if p.runs.is_empty() {
                out.push_str("<br>");
            }
            out.push_str(if depth > 0 { "</li>" } else { "</div>" });
            out.push_str(&"</blockquote>".repeat(quotes));
        }
        while let Some(list) = lists.pop() {
            out.push_str(&format!("</{}>", tag(&list)));
        }
        out
    }

    pub fn to_text(&self) -> String {
        let line = |p: &Paragraph| p.runs.iter().map(|(t, _)| t.as_str()).collect::<String>();
        self.0.iter().map(line).collect::<Vec<_>>().join(LINE_ENDING)
    }

    pub fn to_rtf(&self) -> String {
        crate::rich_rtf::write(self)
    }

    pub fn from_rtf(rtf: &str) -> Rich {
        crate::rich_rtf::read(rtf)
    }
}

fn add_text(out: &mut Builder, raw: &str, style: &Style, keep: bool) {
    if raw.is_empty() {
        return;
    }
    let decoded = text::decode_entities(raw);
    if keep {
        for (i, line) in decoded.replace("\r\n", "\n").split('\n').enumerate() {
            if i > 0 {
                out.end(true);
            }
            out.push(line, style);
        }
    } else {
        out.push_collapsed(&decoded, style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(html: &str) -> String {
        Rich::from_html(html).to_html()
    }

    #[test]
    fn formatting_survives_html_and_rtf() {
        let html = "<p>Plain <b>bold <i>both</i></b> <u>under</u> <s>gone</s> <span style=\"color: #C00; background-color: rgb(255, 255, 0); font-size: 18px; font-family: 'Comic Sans MS', cursive\">loud</span></p><ul><li>one</li><li><p>two &amp; \u{e9} \u{1F600}</p></li></ul><p>end</p>";
        let rich = Rich::from_html(html);
        assert_eq!(rich.to_text().replace("\r\n", "\n"), "Plain bold both under gone loud\none\ntwo & \u{e9} \u{1F600}\nend");
        let written = rich.to_html();
        for part in ["<b>bold </b>", "<b><i>both</i></b>", "<u>under</u>", "<s>gone</s>", "color:#cc0000;background-color:#ffff00;font-size:13.5pt;font-family:Comic Sans MS;", "<ul><li>one</li><li>two &amp; \u{e9} \u{1F600}</li></ul>"] {
            assert!(written.contains(part), "{part} in {written}");
        }
        assert_eq!(Rich::from_html(&written), rich, "what is written is read back");
        let rtf = rich.to_rtf();
        let again = Rich::from_rtf(&rtf);
        assert_eq!(again.to_text(), rich.to_text(), "{rtf}");
        let styles = |r: &Rich| r.0.iter().flat_map(|p| &p.runs).map(|(t, s)| (t.clone(), s.bold, s.italic, s.underline, s.strike, s.color, s.back, s.font.clone())).collect::<Vec<_>>();
        assert_eq!(styles(&again), styles(&rich));
        assert_eq!(again.0.iter().map(|p| p.format.list).collect::<Vec<_>>(), vec![List::None, List::Bullet, List::Bullet, List::None]);
    }

    #[test]
    fn nothing_of_the_clips_own_markup_gets_through() {
        for bad in [
            "<script>alert(1)</script>ok", "<img src=x onerror=alert(1)>ok", "<b onclick=\"alert(1)\">ok</b>", "<a href=\"javascript:alert(1)\">ok</a>", "<a href=\"&#106;avascript:alert(1)\">ok</a>",
            "<iframe src=\"https://evil.example\"></iframe>ok", "<svg onload=alert(1)></svg>ok", "<style>@import 'https://evil.example'</style>ok", "<span style=\"background:url(https://evil.example)\">ok</span>",
            "<span style='font-family: x;} body{background:url(//evil.example)'>ok</span>", "<font face='\"><script>alert(1)</script>'>ok</font>", "<a href=\"https://a.example/\" onmouseover=\"alert(1)\">ok</a>", "<!--><script>alert(1)</script>-->ok", "<b title=\"><script>alert(1)</script>\">ok</b>",
        ] {
            let out = round(bad);
            let lower = out.to_ascii_lowercase();
            assert!(!["<script", "onclick", "onerror", "onload", "onmouseover", "javascript", "url(", "<img", "<iframe", "<svg", "<style", "evil"].iter().any(|w| lower.contains(w)), "{bad}\n-> {out}");
        }
        assert_eq!(round("a <b>b</b> c < d &lt;script&gt; &amp;amp;"), "<div>a <b>b</b> c &lt; d &lt;script&gt; &amp;amp;</div>");
        assert!(round("<a href=\"https://a.example/?x=1&amp;y='2'\">go</a>").contains("<a href=\"https://a.example/?x=1&amp;y='2'\">go</a>"));
        // Nothing here may take forever or fall over.
        for long in ["<b>".repeat(50_000), "<".repeat(50_000), "{".repeat(50_000), "\\".repeat(50_000), "<a href=\"".repeat(5_000), "&".repeat(50_000), "\\u-10179?".repeat(5_000)] {
            let _ = (round(&long), Rich::from_rtf(&long).to_html());
        }
    }

    #[test]
    fn rtf_of_other_programs_is_read() {
        let word = "{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0\\fswiss\\fcharset0 Arial;}{\\f1\\froman{\\*\\panose 020b}Times New Roman;}}{\\colortbl ;\\red255\\green0\\blue0;}{\\*\\generator Word;}{\\info{\\author Nobody}}\\viewkind4\\uc1\\pard\\f1\\fs24 Caf\\'e9 \\b bold\\b0  \\cf1 red\\cf0\\par\r\n\\pard{\\pntext\\f0\\'B7\\tab}item \\u8364?\\par}";
        let rich = Rich::from_rtf(word);
        assert_eq!(rich.to_text().replace("\r\n", "\n").trim_end(), "Caf\u{e9} bold red\nitem \u{20ac}");
        let html = rich.to_html();
        assert!(html.contains("<b><span style=\"font-size:12pt;font-family:Times New Roman;\">bold</span></b>") && html.contains("color:#ff0000;") && html.contains("<li>"), "{html}");
        assert!(!html.contains("Nobody") && !html.contains("Word"));
    }

    #[test]
    fn an_edited_clip_keeps_the_formats_it_had() {
        let clip = ClipContent::from_text("old").with(formats::HTML, b"<b>old</b>".to_vec()).with(formats::RTF, b"{\\rtf1 {\\b old}}".to_vec());
        assert_eq!(editable(&clip).unwrap(), "<div><b>old</b></div>");
        let both = Saved { html: true, rtf: true };
        let new = edited(&clip, "<b>new</b> text<div>line</div>", both);
        assert_eq!(new.text().unwrap().replace("\r\n", "\n"), "new text\nline");
        assert!(new.html().unwrap().contains("<b>new</b>"));
        assert!(Rich::from_rtf(new.rtf().unwrap()).to_html().contains("<b>"));
        let rtf_only = ClipContent::from_text("old").with(formats::RTF, b"{\\rtf1 {\\i old}}".to_vec());
        assert_eq!(editable(&rtf_only).unwrap(), "<div><i>old</i></div>");
        assert!(edited(&rtf_only, "<i>new</i>", both).html().is_none());
        assert_eq!(editable(&ClipContent::from_text("plain")), None);
        // White space that was typed is kept.
        assert_eq!(edited(&clip, "<div>a  b</div><div><br></div><div>\tc</div>", both).text().unwrap().replace("\r\n", "\n"), "a  b\n\n\tc");
    }

    #[test]
    fn a_plain_clip_only_gets_formats_with_formatting() {
        let plain = ClipContent::from_text("a  b");
        let both = Saved { html: true, rtf: true };
        let same = edited(&plain, "<div>a  b</div><div>c</div>", both);
        assert!(same.html().is_none() && same.rtf().is_none());
        assert_eq!(same.text().unwrap().replace("\r\n", "\n"), "a  b\nc");
        let bold = edited(&plain, "<div>a  <b>b</b></div>", both);
        assert_eq!(bold.html().unwrap(), "<div><span style=\"white-space:pre-wrap;\">a  </span><b>b</b></div>");
        assert!(bold.rtf().unwrap().contains("\\b b"));
        assert_eq!(bold.text(), Some("a  b"));
        assert!(edited(&plain, "<div align=center>a</div>", both).html().is_some(), "a paragraph's format is formatting too");
        let html_only = edited(&plain, "<b>a</b>", Saved { html: true, rtf: false });
        assert!(html_only.html().is_some() && html_only.rtf().is_none());
        let none = edited(&plain, "<b>a</b>", Saved { html: false, rtf: false });
        assert!(none.html().is_none() && none.rtf().is_none());
    }

    #[test]
    fn a_row_shows_the_beginning_of_a_clip_with_rtf_and_only_of_one() {
        let rtf = "{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}{\\f1 Georgia;}}{\\colortbl;\\red255\\green104\\blue32;}\\pard\\f1\\fs36\\cf1\\b Title\\par\\plain\\f0\\fs20 text}";
        let clip = ClipContent::from_text("Title\ntext").with(formats::RTF, rtf.as_bytes().to_vec());
        assert_eq!(row(&clip).unwrap(), "<div><b><span style=\"color:#ff6820;font-size:18pt;font-family:Georgia;\">Title</span></b></div><div><span style=\"font-size:10pt;font-family:Arial;\">text</span></div>");
        assert_eq!(row(&ClipContent::from_text("x").with(formats::HTML, b"<b>x</b>".to_vec())), None, "Ditto draws RTF, not HTML");
        assert_eq!(row(&ClipContent::from_text("x")), None);
        let long = format!("{{\\rtf1 {}}}", "\u{41}bcde fghij\\par ".repeat(5_000));
        let shown = row(&ClipContent::from_text("x").with(formats::RTF, long.into_bytes())).unwrap();
        assert_eq!(shown.matches("<div").count(), ROW_PARAGRAPHS);
        let wide = format!("{{\\rtf1 {}}}", "é".repeat(9_000));
        assert_eq!(row(&ClipContent::from_text("x").with(formats::RTF, wide.into_bytes())).unwrap().chars().filter(|c| !c.is_ascii()).count(), ROW_CHARS);
    }

    /// A paragraph in short: what its list is, how it is aligned, how far it is indented.
    fn formats_of(r: &Rich) -> Vec<(String, List, Align, u16)> {
        r.0.iter().map(|p| (p.runs.iter().map(|(t, _)| t.as_str()).collect(), p.format.list, p.format.align, p.format.indent)).collect()
    }

    #[test]
    fn paragraphs_keep_their_format() {
        use {Align::*, List::*};
        let html = "<p align=\"right\">right</p><div style=\"text-align:center\">centre</div><center>old</center><p style=\"text-align: justify; margin: 0cm 0cm 8pt 36pt\">word</p>\
            <blockquote style=\"margin: 0 0 0 40px; border: none; padding: 0px;\"><div>in</div><blockquote style=\"margin:0 0 0 40px\">twice</blockquote></blockquote>\
            <ul style=\"margin-left:1em\"><li>a<ul><li style=\"text-align:center\">b</li></ul></li><li>c<br>line</li></ul><ol><li>one</li><li>two</li></ol><p>plain</p><ol><li>again</li></ol>";
        let rich = Rich::from_html(html);
        let wanted = vec![
            ("right".to_string(), None, Right, 0), ("centre".into(), None, Center, 0), ("old".into(), None, Center, 0), ("word".into(), None, Justify, 720), ("in".into(), None, Auto, 640), ("twice".into(), None, Auto, 1280),
            ("a".into(), Bullet, Auto, 0), ("b".into(), Bullet, Center, 640), ("c".into(), Bullet, Auto, 0), ("line".into(), None, Auto, 640), ("one".into(), Number, Auto, 0), ("two".into(), Number, Auto, 0), ("plain".into(), None, Auto, 0), ("again".into(), Number, Auto, 0),
        ];
        assert_eq!(formats_of(&rich), wanted);
        assert_eq!(formats_of(&Rich::from_html(&rich.to_html())), wanted, "{}", rich.to_html());
        assert_eq!(formats_of(&Rich::from_editor(&rich.to_editor())), wanted, "{}", rich.to_editor());
        let rtf = rich.to_rtf();
        assert_eq!(formats_of(&Rich::from_rtf(&rtf)), wanted, "{rtf}");
        // The two numbered lists count for themselves.
        assert!(rtf.contains("{\\pntext\\f0 2.\\tab}") && rtf.matches("{\\pntext\\f0 1.\\tab}").count() == 2 && rtf.contains("\\ls2\\ilvl0") && rtf.contains("\\ls3\\ilvl0"), "{rtf}");
        assert!(rich.to_html().contains("<ul><li>a</li><ul><li style=\"text-align:center;\">b</li></ul><li>c</li></ul>"), "{}", rich.to_html());
        // In the editor an indent is what its own commands make of it.
        assert!(rich.to_editor().contains("<blockquote style=\"margin:0 0 0 40px;border:none;padding:0px;\"><blockquote style=\"margin:0 0 0 40px;border:none;padding:0px;\"><div>twice</div></blockquote></blockquote>"), "{}", rich.to_editor());
        // Without lists there are no tables of them.
        assert!(!Rich::from_html("<p>x</p>").to_rtf().contains("list"));
        // A row of a table is one paragraph, whatever its cells look like.
        assert_eq!(formats_of(&Rich::from_html("<table><tr><td align=right>1</td><td style=\"text-align:center\">2</td></tr></table>")), vec![("1\t2\t".into(), None, Auto, 0)]);
        assert_eq!(formats_of(&Rich::from_rtf("{\\rtf1\\trowd\\pard\\intbl\\qr 1\\cell\\pard\\intbl\\qc 2\\cell\\row\\pard\\qc end\\par}")), vec![("1\t2\t".into(), None, Auto, 0), ("end".into(), None, Center, 0)]);
        // Lists of other programs.
        let word = "{\\rtf1{\\listtext\\pard\\plain\\f3 \\'b7\\tab}\\pard\\plain\\fi-360\\li720\\ls1 dot\\par{\\listtext\\pard\\plain o\\tab}\\pard\\fi-360\\li1440\\ls1\\ilvl1 deeper\\par{\\listtext\\pard\\plain a)\\tab}\\pard\\fi-360\\li720\\ls2 letter\\line more\\par\\pard end}";
        assert_eq!(formats_of(&Rich::from_rtf(word)), vec![("dot".into(), Bullet, Auto, 0), ("deeper".into(), Bullet, Auto, 720), ("letter".into(), Number, Auto, 0), ("more".into(), None, Auto, 720), ("end".into(), None, Auto, 0)]);
        // Too many lists are no more than so many.
        let many: String = (0..1000).map(|i| format!("<ol><li>{i}</li></ol><p>x</p>")).collect();
        assert!(Rich::from_html(&many).to_rtf().len() < 600_000);
    }
}
