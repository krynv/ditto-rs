//! Regular expressions as Ditto's script functions understand them.
//!
//! Ditto hands the pattern to C++'s `std::regex`, whose grammar is ECMAScript's (the one
//! JavaScript uses), and the replacement text to `std::regex_replace`, with `$1`, `$&` and
//! so on. The `regex` crate that runs them here writes a few things differently, so a
//! pattern is translated first. That crate never backtracks, which is what makes a pattern
//! from a script safe to run: its time grows with the length of the text, whatever the
//! pattern. The price is that back-references (`\1`) and look-ahead (`(?=`, `(?!`) cannot
//! be offered; they are reported as errors.
//!
//! Linear is not the same as fast. A pattern of a few characters, such as
//! `[ab]*a[ab]{2000}`, keeps thousands of possibilities open at every character and takes
//! seconds on a megabyte of text, and the crate offers no way to interrupt a search. So a
//! search over more than a short text runs on a thread of its own ([`search_until`]) and
//! is waited for only as long as the script has time left. A search that is given up on
//! finishes by itself in the background; only a few may do so at one time.
//!
//! `^` and `$` match at the start and end of the text and also after and before every
//! line feed in it. The ECMAScript grammar asks for that only in its multi-line mode, but
//! the C++ library Ditto is built with (Microsoft's) has always done it for `std::regex`,
//! so that is what a script written for Ditto relies on.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use regex::{Captures, Regex, RegexBuilder};

/// Longest pattern accepted, in bytes.
const MAX_PATTERN: usize = 10_000;
/// How large the compiled form may grow.
const MAX_COMPILED: usize = 4 * 1024 * 1024;

/// A text up to this many bytes is searched where the script runs: even the slowest
/// pattern that compiles is done with it in a fraction of a second.
pub(crate) const SHORT_TEXT: usize = 256;

/// How many searches may be under way at one time.
pub(crate) struct Slots {
    taken: AtomicUsize,
    most: usize,
}

impl Slots {
    pub(crate) const fn new(most: usize) -> Self {
        Slots { taken: AtomicUsize::new(0), most }
    }

    #[cfg(test)]
    fn taken(&self) -> usize {
        self.taken.load(Ordering::SeqCst)
    }
}

/// The searches of all scripts: the ones being waited for and the ones left behind.
pub(crate) static SEARCHES: Slots = Slots::new(4);

/// A slot, given back when the search has really ended.
struct Taken(&'static Slots);

impl Drop for Taken {
    fn drop(&mut self) {
        self.0.taken.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Why a search gave no answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoAnswer {
    /// It was not done by the deadline, and goes on by itself.
    TooSlow,
    /// Too many searches are still under way.
    Busy,
    /// It could not be started, or broke down.
    Failed,
}

/// Run `search` on a thread of its own and wait for its answer until `deadline`.
pub(crate) fn search_until<T: Send + 'static>(slots: &'static Slots, deadline: Instant, search: impl FnOnce() -> T + Send + 'static) -> Result<T, NoAnswer> {
    if slots.taken.fetch_add(1, Ordering::SeqCst) >= slots.most {
        slots.taken.fetch_sub(1, Ordering::SeqCst);
        return Err(NoAnswer::Busy);
    }
    let taken = Taken(slots);
    let (answer, waiting) = mpsc::sync_channel(1);
    // If the thread cannot be started the closure is dropped, and the slot with it.
    let started = std::thread::Builder::new().name("script-regex".into()).spawn(move || {
        // Declared in this order so that the slot goes first if the search breaks down as well.
        let answer = answer;
        let taken = taken;
        let found = search();
        // The search has ended: its slot is free before anyone hears the answer, so the next
        // search of the same script never finds it still taken.
        drop(taken);
        let _ = answer.send(found);
    });
    if started.is_err() {
        return Err(NoAnswer::Failed);
    }
    match waiting.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(found) => Ok(found),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(NoAnswer::TooSlow),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(NoAnswer::Failed),
    }
}

/// Compile `pattern`. `whole`: it must match all of the text (`std::regex_match`).
/// `unicode`: `\w`, `\s` and `\b` know about letters outside ASCII, as they do in the
/// wide-character `std::wregex` Ditto matches with; its replace functions work on bytes,
/// where they do not.
pub(crate) fn compile(pattern: &str, whole: bool, unicode: bool) -> Result<Regex, String> {
    if pattern.len() > MAX_PATTERN {
        return Err(format!("Invalid regular expression: it is longer than {MAX_PATTERN} characters"));
    }
    let body = translate(pattern, unicode).map_err(|why| format!("Invalid regular expression: {why}"))?;
    // The two ends of the text itself, whatever the lines in it.
    let full = if whole { format!(r"\A(?:{body})\z") } else { body };
    RegexBuilder::new(&full).multi_line(true).size_limit(MAX_COMPILED).dfa_size_limit(MAX_COMPILED).nest_limit(64).build().map_err(|error| {
        // The crate's message quotes the translated pattern over several lines; keep the reason.
        let text = error.to_string();
        let reason = text.lines().rev().find_map(|line| line.trim().strip_prefix("error: ")).unwrap_or_else(|| text.lines().next().unwrap_or("it cannot be used")).to_string();
        format!("Invalid regular expression: {reason}")
    })
}

fn literal(c: char, out: &mut String) {
    let mut buffer = [0u8; 4];
    out.push_str(&regex::escape(c.encode_utf8(&mut buffer)));
}

fn code_point(value: u32, out: &mut String) -> Result<(), String> {
    match char::from_u32(value) {
        Some(_) => {
            out.push_str(&format!("\\x{{{value:X}}}"));
            Ok(())
        }
        None => Err(format!("\\u{value:04X} is not a character")),
    }
}

fn hex(chars: &[char], from: usize, digits: usize) -> Option<u32> {
    let slice = chars.get(from..from + digits)?;
    slice.iter().try_fold(0u32, |value, c| c.to_digit(16).map(|d| value * 16 + d))
}

/// Translate what follows a backslash at `chars[at]`; returns how many characters it used.
fn escape(chars: &[char], at: usize, in_class: bool, unicode: bool, out: &mut String) -> Result<usize, String> {
    let Some(&c) = chars.get(at) else {
        return Err("it ends with a single backslash".into());
    };
    let mut used = 1;
    match c {
        'd' => out.push_str(if in_class { "0-9" } else { "[0-9]" }),
        'D' => out.push_str("[^0-9]"),
        'w' if unicode => out.push_str(r"\w"),
        'W' if unicode => out.push_str(r"\W"),
        's' if unicode => out.push_str(r"\s"),
        'S' if unicode => out.push_str(r"\S"),
        'w' => out.push_str(if in_class { "0-9A-Za-z_" } else { "[0-9A-Za-z_]" }),
        'W' => out.push_str("[^0-9A-Za-z_]"),
        's' => out.push_str(if in_class { r"\x09-\x0D\x20" } else { r"[\x09-\x0D\x20]" }),
        'S' => out.push_str(r"[^\x09-\x0D\x20]"),
        'b' if in_class => out.push_str(r"\x08"),
        'b' if unicode => out.push_str(r"\b"),
        'b' => out.push_str(r"(?-u:\b)"),
        'B' if in_class => return Err(r"\B cannot be used between [ and ]".into()),
        'B' => out.push_str(r"\B"),
        't' => out.push_str(r"\x09"),
        'n' => out.push_str(r"\x0A"),
        'v' => out.push_str(r"\x0B"),
        'f' => out.push_str(r"\x0C"),
        'r' => out.push_str(r"\x0D"),
        '0' => out.push_str(r"\x00"),
        'x' => {
            let value = hex(chars, at + 1, 2).ok_or(r"\x must be followed by two hexadecimal digits")?;
            code_point(value, out)?;
            used = 3;
        }
        'u' => {
            let value = hex(chars, at + 1, 4).ok_or(r"\u must be followed by four hexadecimal digits")?;
            code_point(value, out)?;
            used = 5;
        }
        'c' => {
            let letter = chars.get(at + 1).filter(|l| l.is_ascii_alphabetic()).ok_or(r"\c must be followed by a letter")?;
            code_point(*letter as u32 % 32, out)?;
            used = 2;
        }
        '1'..='9' => return Err(format!("back-references such as \\{c} are not supported in Ditto-RS")),
        c if c.is_ascii_alphabetic() => return Err(format!("\\{c} is not an escape that ECMAScript regular expressions have")),
        other => literal(other, out),
    }
    Ok(used)
}

/// `{n}`, `{n,}` or `{n,m}` at `chars[at]`: its length, if it is one.
fn repetition(chars: &[char], at: usize) -> Option<usize> {
    let mut i = at + 1;
    let digits = |i: &mut usize| {
        let start = *i;
        while chars.get(*i).is_some_and(char::is_ascii_digit) {
            *i += 1;
        }
        *i > start
    };
    if !digits(&mut i) {
        return None;
    }
    if chars.get(i) == Some(&',') {
        i += 1;
        digits(&mut i);
    }
    (chars.get(i) == Some(&'}')).then_some(i + 1 - at)
}

/// The names `[[:name:]]` may have, and what the `regex` crate calls them.
fn posix_class(name: &str) -> Option<&'static str> {
    Some(match name {
        "alnum" => "alnum",
        "alpha" => "alpha",
        "blank" => "blank",
        "cntrl" => "cntrl",
        "digit" | "d" => "digit",
        "graph" => "graph",
        "lower" => "lower",
        "print" => "print",
        "punct" => "punct",
        "space" | "s" => "space",
        "upper" => "upper",
        "xdigit" => "xdigit",
        "w" => "word",
        _ => return None,
    })
}

/// Translate the class that opens at `chars[at]`; returns the position after its `]`.
fn class(chars: &[char], at: usize, unicode: bool, out: &mut String) -> Result<usize, String> {
    let mut i = at + 1;
    let negated = chars.get(i) == Some(&'^');
    if negated {
        i += 1;
    }
    // In ECMAScript `[]` matches nothing and `[^]` any character.
    if chars.get(i) == Some(&']') {
        out.push_str(if negated { r"[\s\S]" } else { r"[^\s\S]" });
        return Ok(i + 1);
    }
    out.push_str(if negated { "[^" } else { "[" });
    // Whether a single character came just before, which a dash can then extend to a range,
    // and whether such a range is waiting for its end.
    let (mut after_char, mut in_range) = (false, false);
    loop {
        let Some(&c) = chars.get(i) else {
            return Err("a [ is never closed with ]".into());
        };
        let mut is_char = true;
        match c {
            ']' => {
                out.push(']');
                return Ok(i + 1);
            }
            '[' => match chars.get(i + 1) {
                Some(':') => {
                    let rest = &chars[i + 2..];
                    let end = rest.windows(2).position(|pair| pair == [':', ']']).ok_or("a [: is never closed with :]")?;
                    let name: String = rest[..end].iter().collect();
                    let known = posix_class(&name).ok_or_else(|| format!("[:{name}:] is not a character class"))?;
                    out.push_str(&format!("[:{known}:]"));
                    i += end + 4;
                    is_char = false;
                }
                Some('.' | '=') => return Err("collating elements ([. .] and [= =]) are not supported in Ditto-RS".into()),
                _ => {
                    out.push_str(r"\[");
                    i += 1;
                }
            },
            '\\' => {
                is_char = !matches!(chars.get(i + 1), Some('d' | 'D' | 'w' | 'W' | 's' | 'S'));
                i += 1 + escape(chars, i + 1, true, unicode, out)?;
            }
            '-' => {
                in_range = after_char && chars.get(i + 1).is_some_and(|next| *next != ']');
                out.push_str(if in_range { "-" } else { r"\-" });
                i += 1;
                after_char = false;
                continue;
            }
            other => {
                literal(other, out);
                i += 1;
            }
        }
        // The character that ends a range cannot start another.
        after_char = is_char && !in_range;
        in_range = false;
    }
}

/// Rewrite an ECMAScript pattern in the syntax of the `regex` crate.
pub(crate) fn translate(pattern: &str, unicode: bool) -> Result<String, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        match c {
            '\\' => i += 1 + escape(&chars, i + 1, false, unicode, &mut out)?,
            // Every character but the ends of a line.
            '.' => {
                out.push_str(r"[^\x0A\x0D\x{2028}\x{2029}]");
                i += 1;
            }
            '[' => i = class(&chars, i, unicode, &mut out)?,
            '(' if chars.get(i + 1) == Some(&'?') => match chars.get(i + 2) {
                Some(':') => {
                    out.push_str("(?:");
                    i += 3;
                }
                Some('=' | '!') => return Err("look-ahead ((?= and (?!) is not supported in Ditto-RS".into()),
                _ => return Err("( cannot be followed by ? here (only (?: is known)".into()),
            },
            '{' => match repetition(&chars, i) {
                Some(len) => {
                    out.extend(&chars[i..i + len]);
                    i += len;
                }
                None => {
                    out.push_str(r"\{");
                    i += 1;
                }
            },
            '}' | ']' => {
                out.push('\\');
                out.push(c);
                i += 1;
            }
            // These mean the same in both dialects.
            '(' | ')' | '|' | '*' | '+' | '?' | '^' | '$' => {
                out.push(c);
                i += 1;
            }
            other => {
                literal(other, &mut out);
                i += 1;
            }
        }
    }
    Ok(out)
}

/// A piece of a replacement text.
enum Piece {
    Text(String),
    /// `$&` (0) and `$1` to `$99`.
    Group(usize),
    /// `` $` ``: the text before the match.
    Before,
    /// `$'`: the text after the match.
    After,
}

fn replacement(format: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            text.push(c);
            continue;
        }
        let special = match chars.peek() {
            Some('$') => None,
            Some('&') => Some(Piece::Group(0)),
            Some('`') => Some(Piece::Before),
            Some('\'') => Some(Piece::After),
            Some(d) if d.is_ascii_digit() => {
                // One or two digits, as std::regex_replace reads them.
                let mut group = d.to_digit(10).unwrap_or(0) as usize;
                chars.next();
                if let Some(second) = chars.peek().and_then(|d| d.to_digit(10)) {
                    group = group * 10 + second as usize;
                    chars.next();
                }
                pieces.push(Piece::Text(std::mem::take(&mut text)));
                pieces.push(Piece::Group(group));
                continue;
            }
            // A dollar before anything else is just a dollar.
            _ => {
                text.push('$');
                continue;
            }
        };
        chars.next();
        match special {
            None => text.push('$'),
            Some(piece) => {
                pieces.push(Piece::Text(std::mem::take(&mut text)));
                pieces.push(piece);
            }
        }
    }
    pieces.push(Piece::Text(text));
    pieces
}

fn expand(pieces: &[Piece], captures: &Captures<'_>, text: &str, out: &mut String) {
    let Some(whole) = captures.get(0) else { return };
    for piece in pieces {
        match piece {
            Piece::Text(literal) => out.push_str(literal),
            // A group that does not exist or took no part in the match is empty.
            Piece::Group(index) => out.push_str(captures.get(*index).map_or("", |m| m.as_str())),
            Piece::Before => out.push_str(&text[..whole.start()]),
            Piece::After => out.push_str(&text[whole.end()..]),
        }
    }
}

/// `std::regex_replace(text, regex, format)`: every match replaced, the rest kept.
/// `None` when the result would be longer than `max_bytes`.
pub(crate) fn replace_all(regex: &Regex, text: &str, format: &str, max_bytes: usize) -> Option<String> {
    let pieces = replacement(format);
    let mut out = String::new();
    let (mut copied, mut at) = (0, 0);
    while at <= text.len() {
        let Some(captures) = regex.captures_at(text, at) else { break };
        let Some(found) = captures.get(0) else { break };
        out.push_str(&text[copied..found.start()]);
        expand(&pieces, &captures, text, &mut out);
        copied = found.end();
        if out.len() > max_bytes {
            return None;
        }
        at = if found.is_empty() {
            // Step over one character, so that the same empty match is not found for ever.
            match text[found.end()..].chars().next() {
                Some(c) => found.end() + c.len_utf8(),
                None => break,
            }
        } else {
            found.end()
        };
    }
    out.push_str(&text[copied..]);
    (out.len() <= max_bytes).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        compile(pattern, true, true).unwrap_or_else(|e| panic!("{pattern}: {e}")).is_match(text)
    }

    fn replace(pattern: &str, text: &str, with: &str) -> String {
        let regex = compile(pattern, false, false).unwrap_or_else(|e| panic!("{pattern}: {e}"));
        replace_all(&regex, text, with, usize::MAX).unwrap()
    }

    fn error(pattern: &str) -> String {
        compile(pattern, false, false).unwrap_err()
    }

    #[test]
    fn a_match_must_cover_the_whole_text() {
        assert!(matches("test", "test"));
        assert!(!matches("test", "a test"));
        assert!(matches(".*test.*", "a test here"));
        assert!(matches("a|b", "b"));
        assert!(!matches("a|b", "ab"), "the alternatives are tried as a whole");
        assert!(matches("^[0-9]+$", "12345"));
        assert!(!matches("[0-9]+", "123 45"));
        assert!(matches("", ""));
        assert!(!matches("", "x"));
    }

    #[test]
    fn a_dot_stops_at_the_end_of_a_line() {
        assert!(!matches(".*", "two\nlines"));
        assert!(!matches(".*", "two\r\nlines"));
        assert!(matches("[\\s\\S]*", "two\nlines"));
        assert!(matches("(.|\\n)*", "two\nlines"));
        assert!(matches(".", "é"), "one character, not one byte");
        assert!(matches("...", "日本語"));
    }

    #[test]
    fn classes_and_escapes_of_ecmascript() {
        assert!(matches("\\d{3}-\\d{4}", "555-0199"));
        assert!(!matches("\\d", "٣"), "\\d is 0 to 9 only");
        assert!(matches("\\w+", "héllo_1"), "wide matching knows letters outside ASCII");
        assert!(matches("\\s+", " \t\r\n"));
        assert!(matches("\\S+\\s\\S+", "two words"));
        assert!(matches("a\\.b\\*c\\\\d", "a.b*c\\d"));
        assert!(matches("\\x41\\u0042\\cJ\\t\\0", "AB\n\t\0"));
        assert!(matches("\\/\\-\\_\\<\\>\\ \\\"", "/-_<> \""));
        assert!(matches("[a-c\\d_]+", "abc123_"));
        assert!(matches("[^a-c]+", "xyz"));
        assert!(matches("[\\]\\[]+", "[]"));
        assert!(matches("[[]", "["), "an opening bracket inside a class is a plain character");
        assert!(matches("[a&&b]+", "a&b"), "&& has no special meaning");
        assert!(matches("[a\\-c]+", "a-c"));
        assert!(matches("[-a]+[a-]+", "-a-a"));
        assert!(matches("[\\w-]+", "a-b"));
        assert!(matches("[[:alpha:]]+[[:digit:]]+", "abc123"));
        assert!(matches("[^]", "x"));
        assert!(!matches("[]", "x"));
        assert!(matches("a{2}b{1,}c{0,2}", "aabbbc"));
        assert!(matches("x{y}", "x{y}"), "braces that are not a repetition are plain characters");
        assert!(matches("(?:ab)+", "abab"));
        assert!(matches("a+?b*?", "aaa"));
        assert!(matches("\\bword\\b", "word"));
        assert!(matches("https?://[^/]+/.*", "https://example.com/a?b=c"));
    }

    #[test]
    fn what_cannot_be_run_is_an_error_not_a_wrong_answer() {
        assert!(error("(a)\\1").contains("back-references"));
        assert!(error("a(?=b)").contains("look-ahead"));
        assert!(error("a(?!b)").contains("look-ahead"));
        assert!(error("(?<n>a)").contains("only (?: is known"));
        assert!(error("\\p{L}").contains("\\p is not an escape"));
        assert!(error("\\q").contains("\\q is not an escape"));
        assert!(error("abc\\").contains("single backslash"));
        assert!(error("[abc").contains("never closed"));
        assert!(error("(abc").starts_with("Invalid regular expression: "));
        assert!(error("a)").starts_with("Invalid regular expression: "));
        assert!(error("*a").starts_with("Invalid regular expression: "));
        assert!(error("[z-a]").starts_with("Invalid regular expression: "));
        assert!(error("\\xZZ").contains("two hexadecimal digits"));
        assert!(error("[[:nope:]]").contains("not a character class"));
        assert!(error("[[.a.]]").contains("collating"));
        assert!(!error("(abc").contains('\n'), "one line, without the translated pattern");
        assert!(error(&"a".repeat(MAX_PATTERN + 1)).contains("longer than"));
        // Too big to compile is reported, not attempted.
        assert!(error("(a{1000}){1000}").starts_with("Invalid regular expression: "));
    }

    #[test]
    fn replacing_follows_std_regex_replace() {
        assert_eq!(replace("o", "foo boo", "0"), "f00 b00");
        assert_eq!(replace("(\\w+)@(\\w+)", "me@host you@there", "$2 at $1"), "host at me there at you");
        assert_eq!(replace("b+", "abbbc", "[$&]"), "a[bbb]c");
        assert_eq!(replace("b", "abc", "$$"), "a$c");
        assert_eq!(replace("b", "abc", "<$`|$'>"), "a<a|c>c");
        assert_eq!(replace("(b)", "abc", "$1$1$9"), "abbc", "a group that is not there is empty");
        assert_eq!(replace("(b)", "abc", "$10"), "ac", "two digits are read as one number");
        assert_eq!(replace("(b)", "abc", "$01x"), "abxc");
        assert_eq!(replace("b", "abc", "$ $x $"), "a$ $x $c");
        assert_eq!(replace("b", "abc", "$0"), "abc");
        assert_eq!(replace("x", "abc", "y"), "abc");
        assert_eq!(replace("", "abc", "-"), "-a-b-c-");
        assert_eq!(replace("a*", "baac", "X"), "XbXXcX");
        assert_eq!(replace(".*", "", "new"), "new");
        assert_eq!(replace(".*", "abc", "X"), "XX", "as in C++ and JavaScript: the empty match at the end counts");
        assert_eq!(replace("^", "abc", "> "), "> abc");
        assert_eq!(replace("$", "abc", "!"), "abc!");
        assert_eq!(replace("\\s+$", "trailing  \n", ""), "trailing");
        assert_eq!(replace("é", "café é", "e"), "cafe e");
        assert_eq!(replace("", "日本", "|"), "|日|本|", "never splits a character");
        assert_eq!(replace("\\w+", "héllo", "X"), "XéX", "the replace functions see letters outside ASCII as Ditto's byte regex does");
        assert_eq!(replace("\\?.*$", "https://example.com/page?utm_source=x&id=1", ""), "https://example.com/page");
        assert_eq!(replace("([?&])utm_[^&]*&?", "https://e.com/p?utm_source=x&id=1&utm_medium=y", "$1"), "https://e.com/p?id=1&");
    }

    #[test]
    fn a_caret_and_a_dollar_also_match_at_the_ends_of_each_line() {
        assert_eq!(replace("^> ", "> one\n> two", ""), "one\ntwo");
        assert_eq!(replace(";$", "a;\nb;", ""), "a\nb");
        assert_eq!(replace("^", "a\nb", "- "), "- a\n- b");
        assert_eq!(replace("[ \\t]+$", "a  \nb\t", ""), "a\nb");
        assert_eq!(replace("^$", "a\n\nb", "(empty)"), "a\n(empty)\nb");
        assert_eq!(replace("^\\s+|\\s+$", "  both ends  ", ""), "both ends");
        // A line ends at its line feed; a carriage return before it belongs to the line.
        assert_eq!(replace("a$", "a\r\na", "X"), "a\r\nX");
        // Matching still asks for the whole text.
        assert!(!matches("^b$", "a\nb"));
        assert!(!matches("a", "a\n"));
        assert!(matches("a$\\n^b", "a\nb"));
        assert!(matches("^[0-9]+$", "12345"));
    }

    #[test]
    fn a_search_is_waited_for_only_until_its_deadline() {
        use std::time::Duration;
        let slots: &'static Slots = Box::leak(Box::new(Slots::new(2)));
        let soon = || Instant::now() + Duration::from_secs(30);
        assert_eq!(search_until(slots, soon(), || 6 * 7), Ok(42));
        assert_eq!(slots.taken(), 0);
        // A search that is not done in time is given up on, and goes on by itself.
        let (release, held) = mpsc::channel::<()>();
        let started = Instant::now();
        let slow = search_until(slots, Instant::now() + Duration::from_millis(30), move || held.recv().is_ok());
        assert_eq!(slow, Err(NoAnswer::TooSlow));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(slots.taken(), 1, "it still counts while it runs");
        // With too many under way no new one is started.
        let (release_second, held_second) = mpsc::channel::<()>();
        assert_eq!(search_until(slots, Instant::now(), move || held_second.recv().is_ok()), Err(NoAnswer::TooSlow));
        assert_eq!(slots.taken(), 2);
        assert_eq!(search_until(slots, soon(), || 1), Err(NoAnswer::Busy));
        assert_eq!(slots.taken(), 2);
        // When they end, there is room again.
        release.send(()).unwrap();
        release_second.send(()).unwrap();
        let waited = Instant::now();
        while slots.taken() > 0 && waited.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(slots.taken(), 0);
        assert_eq!(search_until(slots, soon(), || "again"), Ok("again"));
        // A search that breaks down is an error, not a crash, and gives its slot back.
        assert_eq!(search_until(slots, soon(), || -> u8 { panic!("on purpose") }), Err(NoAnswer::Failed));
        let waited = Instant::now();
        while slots.taken() > 0 && waited.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(slots.taken(), 0);
    }

    #[test]
    fn a_replacement_that_grows_too_large_is_refused() {
        let regex = compile(".", false, false).unwrap();
        let text = "x".repeat(1000);
        assert!(replace_all(&regex, &text, "0123456789", 100_000).is_some());
        assert!(replace_all(&regex, &text, "0123456789", 5000).is_none());
        assert!(replace_all(&regex, &text, "$&$&$&$&", 3999).is_none());
    }

    #[test]
    fn translation_never_panics_on_odd_input() {
        for pattern in ["", "\\", "[", "[^", "[\\", "(?", "(?:", "{", "{1", "{1,", "{,1}", "\\x4", "\\u12", "\\c", "\\c1", "[[:", "[a-", "[-", "[]", "[^]", "$", "^", "é{2}", "\u{0}", "[\u{10FFFF}]", "a{99999}", "\\uD800"] {
            let _ = compile(pattern, true, true);
            let _ = compile(pattern, false, false);
        }
    }
}
