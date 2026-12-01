//! Several clips pasted together (Ditto: `CClipIDs::AggregateData` and its aggregators). Text,
//! HTML, RTF and file lists are joined each on their own, so that a paste keeps its formatting.
//!
//! Ditto leaves a clip out of the formats it does not have: of a formatted clip and a plain one
//! only the first arrives in a word processor. Here the plain one is put into those formats too.

use crate::model::{ClipContent, formats};
use crate::transform::LINE_ENDING;

/// The clips as one, in this order. Empty when there is nothing to join (pictures alone, say).
pub fn join(clips: &[ClipContent], separator: &str) -> ClipContent {
    let mut joined = ClipContent::new();
    let files: Vec<String> = clips.iter().flat_map(ClipContent::files).collect();
    let texts: Vec<String> = clips.iter().filter(|c| c.files().is_empty()).filter_map(ClipContent::plain_text).collect();
    if !texts.is_empty() {
        joined.set(formats::TEXT, texts.join(separator).into_bytes());
    } else if !files.is_empty() {
        joined.set(formats::TEXT, files.join(LINE_ENDING).into_bytes());
    }
    joined.set_files(&files);

    let written: Vec<&ClipContent> = clips.iter().filter(|c| c.files().is_empty() && c.plain_text().is_some()).collect();
    if written.iter().any(|c| c.html().is_some()) {
        let parts: Vec<String> = written.iter().map(|c| c.html().map_or_else(|| html_of(&c.plain_text().unwrap_or_default()), str::to_string)).collect();
        joined.set(formats::HTML, parts.join(&html_of(separator)).into_bytes());
    }
    if written.iter().any(|c| c.rtf().is_some()) {
        let parts: Vec<String> = written.iter().map(|c| c.rtf().map_or_else(|| format!("{{\\rtf1\\ansi {}}}", rtf_of(&c.plain_text().unwrap_or_default())), str::to_string)).collect();
        joined.set(formats::RTF, join_rtf(&parts, &rtf_of(separator)).into_bytes());
    }
    joined
}

fn line_breaks(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Plain text as HTML.
fn html_of(text: &str) -> String {
    let escaped = line_breaks(text).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    escaped.replace('\n', "<br>").replace('\t', "&#9;")
}

/// Plain text as RTF, without the braces around it.
pub(crate) fn rtf_of(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in line_breaks(text).chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\par "),
            '\t' => out.push_str("\\tab "),
            ' '..='~' => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{}?", *unit as i16));
                }
            }
        }
    }
    out
}

/// One document out of several: all but the last lose their last brace, and all but the first
/// their `{\rtf1`.
fn join_rtf(documents: &[String], separator: &str) -> String {
    let mut out = String::new();
    for (i, document) in documents.iter().enumerate() {
        let body = document.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        let body = body.strip_suffix('}').unwrap_or(body);
        if i == 0 {
            out.push_str(body);
            continue;
        }
        out.push_str(separator);
        let rest = body.strip_prefix("{\\rtf").map_or(body, |r| r.trim_start_matches(|c: char| c.is_ascii_digit()));
        // What the document before has set (bold, a colour) is over.
        out.push_str("\\pard\\plain ");
        out.push_str(rest.trim_start());
    }
    out.push('}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text;

    fn clip(text: &str) -> ClipContent {
        ClipContent::from_text(text)
    }

    #[test]
    fn plain_clips_stay_plain() {
        assert_eq!(join(&[clip("a"), clip("b")], "\n"), clip("a\nb"));
        assert_eq!(join(&[clip("a"), clip("b")], ", "), clip("a, b"));
    }

    #[test]
    fn formatting_is_kept_and_no_clip_is_lost_in_any_format() {
        let bold = clip("bold").with(formats::HTML, b"<b>bold</b>".to_vec()).with(formats::RTF, b"{\\rtf1\\ansi{\\fonttbl{\\f0 Arial;}}\\b bold\\b0}".to_vec());
        let plain = clip("a < b & {c}\nnext ü \u{1F600}");
        for clips in [vec![bold.clone(), plain.clone()], vec![plain.clone(), bold.clone()], vec![bold.clone(), plain.clone(), bold.clone()]] {
            let one = join(&clips, "\r\n");
            let expected = clips.iter().map(|c| c.text().unwrap()).collect::<Vec<_>>().join("\n");
            assert_eq!(one.text().unwrap().replace("\r\n", "\n"), expected);
            let html = one.html().unwrap();
            assert!(html.contains("<b>bold</b>") && html.contains("a &lt; b &amp; {c}<br>next ü"), "{html}");
            assert_eq!(html.matches("<br>").count(), clips.len() - 1 + clips.iter().filter(|c| c.html().is_none()).count());
            let rtf = one.rtf().unwrap();
            assert!(rtf.starts_with("{\\rtf1") && rtf.ends_with('}') && rtf.contains("\\b bold"), "{rtf}");
            assert_eq!(rtf.matches("{\\rtf").count(), 1);
            let depth = rtf.replace("\\{", "").replace("\\}", "").chars().fold(0i32, |d, c| d + i32::from(c == '{') - i32::from(c == '}'));
            assert_eq!(depth, 0, "{rtf}");
            let read = text::rtf_to_text(rtf);
            for part in ["bold", "a < b & {c}", "next ü \u{1F600}"] {
                assert!(read.contains(part), "{part:?} in {read:?}");
            }
        }
    }

    #[test]
    fn files_and_text_go_into_their_own_formats() {
        let files = ClipContent::from_files(&["/tmp/a".into(), "/tmp/b".into()]);
        let one = join(&[files.clone(), clip("text")], "\n");
        assert_eq!((one.files(), one.text()), (vec!["/tmp/a".to_string(), "/tmp/b".into()], Some("text")));
        let more = join(&[files, ClipContent::from_files(&["/tmp/c".into()])], "\n");
        assert_eq!(more.files().len(), 3);
        assert_eq!(more.text().unwrap(), ["/tmp/a", "/tmp/b", "/tmp/c"].join(LINE_ENDING));
    }

    #[test]
    fn pictures_alone_are_nothing_to_join() {
        assert!(join(&[ClipContent::from_png(vec![1]), ClipContent::from_png(vec![2])], "\n").is_empty());
    }
}
