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

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Paragraph {
    pub(crate) runs: Vec<(String, Style)>,
    pub(crate) bullet: bool,
}

/// A text with its formatting.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rich(Vec<Paragraph>);

/// What a clip looks like in the editor, or `None` if it has no formatting to keep.
pub fn editable(content: &ClipContent) -> Option<String> {
    let rich = content.html().map(Rich::from_html).or_else(|| content.rtf().map(Rich::from_rtf))?;
    (!rich.0.is_empty()).then(|| rich.to_html())
}

/// A clip whose text was edited in the editor: its plain text, and its HTML and RTF if it had
/// them. Custom formats would not match the text any more.
pub fn edited(content: &ClipContent, html: &str) -> ClipContent {
    let rich = Rich::from_html(html);
    let mut new = content.clone();
    crate::custom_formats::remove_all(&mut new);
    new.set(formats::TEXT, rich.to_text().into_bytes());
    if content.html().is_some() {
        new.set(formats::HTML, rich.to_html().into_bytes());
    }
    if content.rtf().is_some() {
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
}

impl Builder {
    pub(crate) fn push(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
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
    (!clean.is_empty() && clean != "inherit" && clean != "initial").then_some(clean)
}

fn safe_link(href: &str) -> Option<String> {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    (["http://", "https://", "mailto:", "file://"].iter().any(|p| lower.starts_with(p)) && !h.contains(char::is_control)).then(|| h.to_string())
}

/// What a `style="…"` changes. Returns whether white space is kept.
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

impl Rich {
    pub fn from_html(html: &str) -> Rich {
        let mut out = Builder::default();
        let mut open: Vec<(String, Style, bool)> = vec![(String::new(), Style::default(), false)];
        let mut rest = html;
        while !rest.is_empty() {
            let (style, keep) = open.last().map(|(_, s, k)| (s.clone(), *k)).unwrap_or_default();
            let Some(at) = rest.find('<') else {
                add_text(&mut out, rest, &style, keep);
                break;
            };
            add_text(&mut out, &rest[..at], &style, keep);
            rest = &rest[at..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.find("-->").map_or("", |e| &comment[e + 3..]);
                continue;
            }
            let after = rest[1..].chars().next().unwrap_or(' ');
            if !(after.is_ascii_alphabetic() || after == '/' || after == '!' || after == '?') {
                add_text(&mut out, "<", &style, keep);
                rest = &rest[1..];
                continue;
            }
            let Some(end) = tag_end(rest) else { break };
            let tag = rest[1..end].trim();
            rest = &rest[end + 1..];
            let closing = tag.starts_with('/');
            let name = tag.trim_start_matches('/').split(|c: char| c.is_ascii_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
            let block = matches!(name.as_str(), "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "ul" | "ol" | "blockquote" | "tr" | "table" | "pre" | "section" | "article" | "header" | "footer" | "dl" | "dt" | "dd" | "body" | "html");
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
                    out.push("\t", &style);
                    continue;
                }
                _ => {}
            }
            // A paragraph in an item of a list is the item.
            if block && !(out.now.bullet && out.now.runs.is_empty() && !closing) {
                out.end(false);
            }
            if closing {
                if let Some(i) = open.iter().rposition(|(n, ..)| *n == name).filter(|i| *i > 0) {
                    open.truncate(i);
                }
                continue;
            }
            if tag.ends_with('/') || open.len() >= MAX_DEPTH {
                continue;
            }
            let (mut style, mut keep) = (style, keep);
            match name.as_str() {
                "b" | "strong" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "th" => style.bold = true,
                "i" | "em" | "cite" | "var" => style.italic = true,
                "u" | "ins" => style.underline = true,
                "s" | "strike" | "del" => style.strike = true,
                "code" | "kbd" | "samp" | "tt" | "pre" => {
                    style.font = Some("Courier New".into());
                    keep |= name == "pre";
                }
                "a" => style.link = attribute(tag, "href").and_then(|h| safe_link(&h)).or(style.link),
                "font" => {
                    style.color = attribute(tag, "color").and_then(|c| css_color(&c)).or(style.color);
                    style.font = attribute(tag, "face").and_then(|f| font_name(&f)).or(style.font);
                }
                "li" => out.now.bullet = true,
                _ => {}
            }
            if let Some(css) = attribute(tag, "style") {
                apply_css(&css, &mut style, &mut keep);
            }
            open.push((name, style, keep));
        }
        out.finish()
    }

    /// HTML that only has what this module knows.
    pub fn to_html(&self) -> String {
        let mut out = String::new();
        let mut in_list = false;
        for p in &self.0 {
            if p.bullet != in_list {
                out.push_str(if p.bullet { "<ul>" } else { "</ul>" });
                in_list = p.bullet;
            }
            out.push_str(if p.bullet { "<li>" } else { "<div>" });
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
                if text.contains("  ") || text.contains('\t') || (spaced && text.starts_with(' ')) || (i == last && text.ends_with(' ')) {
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
            out.push_str(if p.bullet { "</li>" } else { "</div>" });
        }
        if in_list {
            out.push_str("</ul>");
        }
        out
    }

    pub fn to_text(&self) -> String {
        let line = |p: &Paragraph| p.runs.iter().map(|(t, _)| t.as_str()).collect::<String>();
        self.0.iter().map(line).collect::<Vec<_>>().join(LINE_ENDING)
    }

    pub fn to_rtf(&self) -> String {
        let mut fonts: Vec<&str> = vec!["Arial"];
        let mut colors: Vec<[u8; 3]> = Vec::new();
        for (_, s) in self.0.iter().flat_map(|p| &p.runs) {
            if let Some(f) = s.font.as_deref().filter(|f| !fonts.contains(f)) {
                fonts.push(f);
            }
            for c in [s.color, s.back].into_iter().flatten() {
                if !colors.contains(&c) {
                    colors.push(c);
                }
            }
        }
        let mut out = String::from("{\\rtf1\\ansi\\deff0{\\fonttbl");
        for (i, f) in fonts.iter().enumerate() {
            out.push_str(&format!("{{\\f{i} {};}}", crate::multi_paste::rtf_of(f)));
        }
        out.push_str("}{\\colortbl;");
        for c in &colors {
            out.push_str(&format!("\\red{}\\green{}\\blue{};", c[0], c[1], c[2]));
        }
        out.push('}');
        let color = |c: [u8; 3]| colors.iter().position(|o| *o == c).map_or(0, |i| i + 1);
        for (n, p) in self.0.iter().enumerate() {
            if n > 0 {
                out.push_str("\\par");
            }
            out.push_str("\\pard ");
            if p.bullet {
                out.push_str("{\\pntext\\bullet\\tab}");
            }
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
        assert_eq!(again.0.iter().map(|p| p.bullet).collect::<Vec<_>>(), vec![false, true, true, false]);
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
        let new = edited(&clip, "<b>new</b> text<div>line</div>");
        assert_eq!(new.text().unwrap().replace("\r\n", "\n"), "new text\nline");
        assert!(new.html().unwrap().contains("<b>new</b>"));
        assert!(Rich::from_rtf(new.rtf().unwrap()).to_html().contains("<b>"));
        let rtf_only = ClipContent::from_text("old").with(formats::RTF, b"{\\rtf1 {\\i old}}".to_vec());
        assert_eq!(editable(&rtf_only).unwrap(), "<div><i>old</i></div>");
        assert!(edited(&rtf_only, "<i>new</i>").html().is_none());
        assert_eq!(editable(&ClipContent::from_text("plain")), None);
        // White space that was typed is kept.
        assert_eq!(edited(&clip, "<div>a&nbsp; b</div><div><br></div><div>c</div>").text().unwrap().replace("\r\n", "\n"), "a  b\n\nc");
    }
}
