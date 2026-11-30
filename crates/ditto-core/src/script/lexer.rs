//! Splits a script into tokens, reading characters the way ChaiScript's parser does
//! (chaiscript_parser.hpp): the same comments, number forms, string escapes and `${...}`.

use super::ScriptError;
use super::ast::Pos;
use super::value::Num;

/// Words that can never be the name of a variable or function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kw {
    Def,
    Fun,
    While,
    For,
    If,
    Else,
    Auto,
    Var,
    Global,
    Return,
    Break,
    True,
    False,
    Class,
    Attr,
}

/// Punctuation and operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum P {
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    ColonColon,
    Dot,
    DotDot,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Assign,
    ColonAssign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    PercentAssign,
    ShlAssign,
    ShrAssign,
    AndAssign,
    XorAssign,
    OrAssign,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Not,
    Tilde,
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr,
    PlusPlus,
    MinusMinus,
}

/// Longest first, so that `<<=` is not read as `<` `<=`.
const PUNCTUATION: &[(&str, P)] = &[
    ("<<=", P::ShlAssign),
    (">>=", P::ShrAssign),
    ("==", P::EqEq),
    ("!=", P::NotEq),
    ("<=", P::Le),
    (">=", P::Ge),
    ("&&", P::AndAnd),
    ("||", P::OrOr),
    ("++", P::PlusPlus),
    ("--", P::MinusMinus),
    ("+=", P::PlusAssign),
    ("-=", P::MinusAssign),
    ("*=", P::StarAssign),
    ("/=", P::SlashAssign),
    ("%=", P::PercentAssign),
    ("&=", P::AndAssign),
    ("|=", P::OrAssign),
    ("^=", P::XorAssign),
    (":=", P::ColonAssign),
    ("<<", P::Shl),
    (">>", P::Shr),
    ("..", P::DotDot),
    ("::", P::ColonColon),
    ("(", P::LParen),
    (")", P::RParen),
    ("{", P::LBrace),
    ("}", P::RBrace),
    ("[", P::LBracket),
    ("]", P::RBracket),
    (",", P::Comma),
    (":", P::Colon),
    (".", P::Dot),
    ("?", P::Question),
    ("+", P::Plus),
    ("-", P::Minus),
    ("*", P::Star),
    ("/", P::Slash),
    ("%", P::Percent),
    ("=", P::Assign),
    ("<", P::Lt),
    (">", P::Gt),
    ("!", P::Not),
    ("~", P::Tilde),
    ("&", P::Amp),
    ("|", P::Pipe),
    ("^", P::Caret),
];

impl P {
    pub fn symbol(self) -> &'static str {
        PUNCTUATION.iter().find(|(_, p)| *p == self).map_or("?", |(s, _)| s)
    }
}

/// A piece of a double-quoted string.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StrPart {
    Text(Vec<char>),
    /// The inside of `${...}`, and where it starts.
    Code { source: String, pos: Pos },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Num(Num),
    Str(Vec<StrPart>),
    Char(char),
    Id(String),
    /// `` `+` ``: any text between backticks used as a name.
    Quoted(String),
    Kw(Kw),
    P(P),
    Newline,
    Semi,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    pub tok: Tok,
    pub pos: Pos,
}

const KEYWORDS: &[(&str, Kw)] = &[
    ("def", Kw::Def),
    ("fun", Kw::Fun),
    ("while", Kw::While),
    ("for", Kw::For),
    ("if", Kw::If),
    ("else", Kw::Else),
    ("auto", Kw::Auto),
    ("var", Kw::Var),
    ("global", Kw::Global),
    ("return", Kw::Return),
    ("break", Kw::Break),
    ("true", Kw::True),
    ("false", Kw::False),
    ("class", Kw::Class),
    ("attr", Kw::Attr),
];

fn keyword(word: &str) -> Option<Kw> {
    KEYWORDS.iter().find(|(text, _)| *text == word).map(|(_, kw)| *kw)
}

impl Kw {
    pub fn word(self) -> &'static str {
        KEYWORDS.iter().find(|(_, kw)| *kw == self).map_or("?", |(text, _)| text)
    }
}

/// How a character is shown in a message.
pub(crate) fn show_char(c: char) -> String {
    if c.is_control() || (c.is_whitespace() && c != ' ') || c == '\u{feff}' { format!("{}", c.escape_unicode()) } else { c.to_string() }
}

struct Lexer {
    chars: Vec<char>,
    i: usize,
    pos: Pos,
}

/// Split `source` into tokens; `start` is where its first character is (not 1:1 for the
/// inside of a `${...}`). The last token is always [`Tok::Eof`].
pub(crate) fn tokenize(source: &str, start: Pos) -> Result<Vec<Token>, ScriptError> {
    let mut lexer = Lexer { chars: source.chars().collect(), i: 0, pos: start };
    if lexer.peek() == Some('\u{feff}') {
        lexer.i += 1;
    }
    let mut tokens = Vec::new();
    loop {
        lexer.skip_blanks()?;
        let pos = lexer.pos;
        let Some(c) = lexer.peek() else {
            tokens.push(Token { tok: Tok::Eof, pos });
            return Ok(tokens);
        };
        let tok = match c {
            '\n' => {
                lexer.bump();
                Tok::Newline
            }
            '\r' => {
                lexer.bump();
                if lexer.peek() == Some('\n') {
                    lexer.bump();
                }
                Tok::Newline
            }
            ';' => {
                lexer.bump();
                Tok::Semi
            }
            '"' => Tok::Str(lexer.string()?),
            '\'' => Tok::Char(lexer.character()?),
            '`' => Tok::Quoted(lexer.quoted_name()?),
            '0'..='9' => Tok::Num(lexer.number()?),
            '.' if lexer.peek_at(1).is_some_and(|d| d.is_ascii_digit()) => Tok::Num(lexer.number()?),
            'a'..='z' | 'A'..='Z' | '_' => {
                let word = lexer.take_while(|c| c.is_ascii_alphanumeric() || c == '_');
                keyword(&word).map_or(Tok::Id(word), Tok::Kw)
            }
            _ => match PUNCTUATION.iter().find(|(text, _)| lexer.starts_with(text)) {
                Some((text, p)) => {
                    for _ in 0..text.len() {
                        lexer.bump();
                    }
                    Tok::P(*p)
                }
                None => return Err(ScriptError::syntax(pos, format!("Unexpected character '{}'", show_char(c)))),
            },
        };
        tokens.push(Token { tok, pos });
    }
}

impl Lexer {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.i + ahead).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(k, c)| self.peek_at(k) == Some(c))
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        if c == '\n' {
            self.pos.line += 1;
            self.pos.col = 1;
        } else {
            self.pos.col += 1;
        }
        Some(c)
    }

    fn take_while(&mut self, keep: impl Fn(char) -> bool) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek().filter(|c| keep(*c)) {
            out.push(c);
            self.bump();
        }
        out
    }

    /// Spaces, tabs and comments (`//`, `/* */` and `#`). A comment ends before the line break.
    fn skip_blanks(&mut self) -> Result<(), ScriptError> {
        loop {
            match self.peek() {
                Some(' ' | '\t') => {
                    self.bump();
                }
                Some('/') if self.peek_at(1) == Some('*') => {
                    let start = self.pos;
                    self.bump();
                    self.bump();
                    loop {
                        if self.starts_with("*/") {
                            self.bump();
                            self.bump();
                            break;
                        }
                        if self.bump().is_none() {
                            return Err(ScriptError::syntax(start, "This /* comment is never closed with */"));
                        }
                    }
                }
                Some('/') if self.peek_at(1) == Some('/') => self.skip_line(),
                Some('#') => self.skip_line(),
                _ => return Ok(()),
            }
        }
    }

    fn skip_line(&mut self) {
        while self.peek().is_some_and(|c| c != '\n' && c != '\r') {
            self.bump();
        }
    }

    // ---- numbers ----------------------------------------------------------------------

    fn number(&mut self) -> Result<Num, ScriptError> {
        let start = self.pos;
        let radix = match (self.peek(), self.peek_at(1), self.peek_at(2)) {
            (Some('0'), Some('x' | 'X'), Some(d)) if d.is_ascii_hexdigit() => Some(16),
            (Some('0'), Some('b' | 'B'), Some('0' | '1')) => Some(2),
            _ => None,
        };
        if let Some(radix) = radix {
            self.bump();
            self.bump();
            let digits = self.take_while(|c| c.is_digit(radix));
            let suffix = if radix == 16 { self.take_while(|c| matches!(c, 'u' | 'U' | 'l' | 'L')) } else { String::new() };
            return Ok(int_literal(u64::from_str_radix(&digits, radix).ok(), false, &suffix));
        }

        let mut text = self.take_while(|c| c.is_ascii_digit());
        let mut float = false;
        if self.peek() == Some('.') && self.peek_at(1).is_some_and(|d| d.is_ascii_digit()) {
            self.bump();
            text.push('.');
            text.push_str(&self.take_while(|c| c.is_ascii_digit()));
            float = true;
        }
        // An exponent counts only when it is complete: `1e5`, `2.5E-3`.
        if matches!(self.peek(), Some('e' | 'E')) && !text.is_empty() {
            let sign = usize::from(matches!(self.peek_at(1), Some('+' | '-')));
            if self.peek_at(1 + sign).is_some_and(|d| d.is_ascii_digit()) {
                for _ in 0..=sign {
                    if let Some(c) = self.bump() {
                        text.push(c);
                    }
                }
                text.push_str(&self.take_while(|c| c.is_ascii_digit()));
                float = true;
            }
        }
        if float {
            // `f` and `l` suffixes make a float or a long double in ChaiScript: all doubles here.
            self.take_while(|c| matches!(c, 'f' | 'F' | 'l' | 'L'));
            return match text.parse::<f64>() {
                Ok(value) => Ok(Num::Double(value)),
                Err(_) => Err(ScriptError::syntax(start, format!("'{text}' is not a number"))),
            };
        }
        let suffix = self.take_while(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        if text.len() > 1 && text.starts_with('0') {
            // A leading zero means base eight, as in C.
            if let Some(bad) = text.chars().find(|c| !c.is_digit(8)) {
                return Err(ScriptError::syntax(start, format!("'{text}' starts with 0, which makes it an octal number, but '{bad}' is not an octal digit")));
            }
            return Ok(int_literal(u64::from_str_radix(&text, 8).ok(), false, &suffix));
        }
        Ok(int_literal(text.parse::<u64>().ok(), true, &suffix))
    }

    // ---- strings ----------------------------------------------------------------------

    /// A double-quoted string. The closing quote is found as ChaiScript finds it: a quote
    /// inside `${ }` does not end the string.
    fn string(&mut self) -> Result<Vec<StrPart>, ScriptError> {
        let start = self.pos;
        self.bump();
        let content_pos = self.pos;
        let begin = self.i;
        let (mut prev, mut in_code, mut in_quote) = ('"', 0i32, false);
        loop {
            let Some(c) = self.peek() else {
                return Err(ScriptError::syntax(start, "Unclosed quoted string: this \" is never closed"));
            };
            if c == '"' && in_code <= 0 && prev != '\\' {
                break;
            }
            if c != '\n' && c != ';' {
                if prev == '$' && c == '{' {
                    in_code += 1;
                } else if prev != '\\' && c == '"' {
                    in_quote = !in_quote;
                } else if c == '}' && !in_quote {
                    in_code -= 1;
                }
                prev = if prev == '\\' { '\0' } else { c };
            }
            self.bump();
        }
        let end = self.i;
        self.bump();
        decode(&self.chars[begin..end], content_pos, true)
    }

    /// A single-quoted character.
    fn character(&mut self) -> Result<char, ScriptError> {
        let start = self.pos;
        self.bump();
        let content_pos = self.pos;
        let begin = self.i;
        let mut prev = '\'';
        loop {
            let Some(c) = self.peek() else {
                return Err(ScriptError::syntax(start, "Unclosed single-quoted string: this ' is never closed"));
            };
            if c == '\'' && prev != '\\' {
                break;
            }
            prev = if prev == '\\' { '\0' } else { c };
            self.bump();
        }
        let end = self.i;
        self.bump();
        let parts = decode(&self.chars[begin..end], content_pos, false)?;
        match parts.as_slice() {
            [StrPart::Text(text)] if text.len() == 1 => Ok(text[0]),
            _ => Err(ScriptError::syntax(start, "Single-quoted strings must be 1 character long (use double quotes for text)")),
        }
    }

    fn quoted_name(&mut self) -> Result<String, ScriptError> {
        let start = self.pos;
        self.bump();
        let name = self.take_while(|c| c != '`' && c != '\n' && c != '\r');
        if self.peek() != Some('`') {
            return Err(ScriptError::syntax(start, "Incomplete identifier literal: this ` is never closed"));
        }
        self.bump();
        if name.is_empty() {
            return Err(ScriptError::syntax(start, "Missing contents of identifier literal"));
        }
        Ok(name)
    }
}

/// The type of a whole-number literal: the first of int, unsigned int, long long and
/// unsigned long long that holds it, with C++'s rules for suffixes and for hex literals
/// (as on Windows, where Ditto runs, `long` is as wide as `int`).
fn int_literal(value: Option<u64>, decimal: bool, suffix: &str) -> Num {
    let unsigned = suffix.contains(['u', 'U']);
    // `5ll` is a long long however small the number; one `l` changes nothing here.
    let long_long = suffix.chars().filter(|c| matches!(c, 'l' | 'L')).count() >= 2;
    let Some(value) = value else { return Num::Long(i64::MAX) };
    let may_be_unsigned = unsigned || !decimal;
    if !long_long && !unsigned && value <= i32::MAX as u64 {
        Num::Int(value as i32)
    } else if !long_long && may_be_unsigned && value <= u64::from(u32::MAX) {
        Num::UInt(value as u32)
    } else if !unsigned && value <= i64::MAX as u64 {
        Num::Long(value as i64)
    } else {
        Num::ULong(value)
    }
}

fn hex_run(chars: &[char], from: usize, max: usize) -> (u32, usize) {
    let mut value = 0u32;
    let mut used = 0;
    while used < max {
        match chars.get(from + used).and_then(|c| c.to_digit(16)) {
            Some(d) => value = value * 16 + d,
            None => break,
        }
        used += 1;
    }
    (value, used)
}

/// Turn the inside of a quoted string into text and `${...}` pieces.
fn decode(chars: &[char], start: Pos, interpolate: bool) -> Result<Vec<StrPart>, ScriptError> {
    // The position of chars[k], kept as we go.
    let mut pos = start;
    let advance = |pos: &mut Pos, c: char| {
        if c == '\n' {
            pos.line += 1;
            pos.col = 1;
        } else {
            pos.col += 1;
        }
    };
    let mut parts = Vec::new();
    let mut text: Vec<char> = Vec::new();
    let mut k = 0;
    while k < chars.len() {
        let c = chars[k];
        if c == '\\' {
            let Some(&escaped) = chars.get(k + 1) else { break };
            let mut used = 2;
            match escaped {
                '0'..='7' => {
                    let mut value = 0u32;
                    used = 1;
                    while used < 4 {
                        match chars.get(k + used).and_then(|d| d.to_digit(8)) {
                            Some(d) => value = value * 8 + d,
                            None => break,
                        }
                        used += 1;
                    }
                    text.push(char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                'x' | 'u' => {
                    let (value, digits) = hex_run(chars, k + 2, if escaped == 'x' { 2 } else { 4 });
                    if digits > 0 {
                        text.push(char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER));
                    }
                    used += digits;
                }
                '\'' | '"' | '?' | '$' | '\\' => text.push(escaped),
                'a' => text.push('\u{7}'),
                'b' => text.push('\u{8}'),
                'f' => text.push('\u{c}'),
                'n' => text.push('\n'),
                'r' => text.push('\r'),
                't' => text.push('\t'),
                'v' => text.push('\u{b}'),
                other => {
                    let hint = if other.is_ascii_alphabetic() { format!(" (for a backslash, as in a regular expression, write \\\\{other})") } else { String::new() };
                    return Err(ScriptError::syntax(pos, format!("Unknown escaped sequence in string: \\{}{hint}", show_char(other))));
                }
            }
            for &consumed in &chars[k..k + used] {
                advance(&mut pos, consumed);
            }
            k += used;
        } else if interpolate && c == '$' && chars.get(k + 1) == Some(&'{') {
            let code_start = k + 2;
            let Some(len) = chars[code_start..].iter().position(|c| *c == '}') else {
                return Err(ScriptError::syntax(pos, "Unclosed in-string eval: this ${ has no }"));
            };
            parts.push(StrPart::Text(std::mem::take(&mut text)));
            advance(&mut pos, '$');
            advance(&mut pos, '{');
            parts.push(StrPart::Code { source: chars[code_start..code_start + len].iter().collect(), pos });
            for &consumed in &chars[code_start..=code_start + len] {
                advance(&mut pos, consumed);
            }
            k = code_start + len + 1;
        } else {
            text.push(c);
            advance(&mut pos, c);
            k += 1;
        }
    }
    parts.push(StrPart::Text(text));
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(source: &str) -> Vec<Tok> {
        tokenize(source, Pos::START).unwrap().into_iter().map(|t| t.tok).collect()
    }

    fn one(source: &str) -> Tok {
        let mut all = toks(source);
        assert_eq!(all.len(), 2, "{source}: {all:?}");
        all.remove(0)
    }

    fn text(s: &str) -> Tok {
        Tok::Str(vec![StrPart::Text(s.chars().collect())])
    }

    fn error(source: &str) -> ScriptError {
        tokenize(source, Pos::START).unwrap_err()
    }

    #[test]
    fn numbers_take_the_types_of_cpp_literals() {
        assert_eq!(one("0"), Tok::Num(Num::Int(0)));
        assert_eq!(one("42"), Tok::Num(Num::Int(42)));
        assert_eq!(one("2147483647"), Tok::Num(Num::Int(i32::MAX)));
        assert_eq!(one("2147483648"), Tok::Num(Num::Long(2147483648)));
        assert_eq!(one("5000000000"), Tok::Num(Num::Long(5_000_000_000)));
        assert_eq!(one("18446744073709551615"), Tok::Num(Num::ULong(u64::MAX)));
        assert_eq!(one("99999999999999999999999"), Tok::Num(Num::Long(i64::MAX)));
        assert_eq!(one("5u"), Tok::Num(Num::UInt(5)));
        assert_eq!(one("5l"), Tok::Num(Num::Int(5)));
        assert_eq!(one("5000000000ul"), Tok::Num(Num::ULong(5_000_000_000)));
        assert_eq!(one("0x1F"), Tok::Num(Num::Int(31)));
        assert_eq!(one("0XfF"), Tok::Num(Num::Int(255)));
        assert_eq!(one("0xFFFFFFFF"), Tok::Num(Num::UInt(u32::MAX)));
        assert_eq!(one("0x1FFFFFFFF"), Tok::Num(Num::Long(0x1_FFFF_FFFF)));
        assert_eq!(one("0b101"), Tok::Num(Num::Int(5)));
        assert_eq!(one("010"), Tok::Num(Num::Int(8)));
        assert_eq!(one("1.5"), Tok::Num(Num::Double(1.5)));
        assert_eq!(one(".5"), Tok::Num(Num::Double(0.5)));
        assert_eq!(one("1e3"), Tok::Num(Num::Double(1000.0)));
        assert_eq!(one("2.5E-1"), Tok::Num(Num::Double(0.25)));
        assert_eq!(one("1.5f"), Tok::Num(Num::Double(1.5)));
        assert_eq!(one("0.0"), Tok::Num(Num::Double(0.0)));
        assert!(error("08").message.contains("octal"));
    }

    #[test]
    fn a_dot_after_a_number_is_only_a_decimal_point_before_a_digit() {
        assert_eq!(toks("1..5"), vec![Tok::Num(Num::Int(1)), Tok::P(P::DotDot), Tok::Num(Num::Int(5)), Tok::Eof]);
        assert_eq!(toks("5.to_string"), vec![Tok::Num(Num::Int(5)), Tok::P(P::Dot), Tok::Id("to_string".into()), Tok::Eof]);
        // An unfinished exponent is not part of the number.
        assert_eq!(toks("1e"), vec![Tok::Num(Num::Int(1)), Tok::Id("e".into()), Tok::Eof]);
    }

    #[test]
    fn strings_use_chaiscripts_escapes() {
        assert_eq!(one(r#""a\tb\n""#), text("a\tb\n"));
        assert_eq!(one(r#""\"q\" \\ \' \? \$ \a\b\f\r\v""#), text("\"q\" \\ ' ? $ \u{7}\u{8}\u{c}\r\u{b}"));
        assert_eq!(one(r#""\101\x42C\0""#), text("ABC\0"));
        assert_eq!(one(r#""é\xe9\351""#), text("ééé"));
        assert_eq!(one(r#""\x4""#), text("\u{4}"));
        // A regular expression needs its backslashes doubled, exactly as in ChaiScript.
        assert_eq!(one(r#""\\d+\\.\\d+""#), text(r"\d+\.\d+"));
        let e = error(r#"var re = "\d+""#);
        assert!(e.message.contains("Unknown escaped sequence") && e.message.contains(r"\\d"), "{}", e.message);
        assert_eq!((e.line, e.column), (1, 11));
        assert_eq!(one("\"two\nlines; here\""), text("two\nlines; here"));
        assert!(error("\"never closed").message.contains("Unclosed quoted string"));
    }

    #[test]
    fn a_dollar_is_only_special_before_a_brace() {
        assert_eq!(one(r#""$5 and 5$""#), text("$5 and 5$"));
        // ChaiScript 6.0 drops a `$` at the very end of a string; a regular expression ending in `$` needs it.
        assert_eq!(one(r#""^\\s+$""#), text(r"^\s+$"));
        assert_eq!(one(r#""\${x}""#), text("${x}"));
        assert_eq!(
            one(r#""a${x + 1}b${ f("q") }""#),
            Tok::Str(vec![
                StrPart::Text(vec!['a']),
                StrPart::Code { source: "x + 1".into(), pos: Pos { line: 1, col: 5 } },
                StrPart::Text(vec!['b']),
                StrPart::Code { source: " f(\"q\") ".into(), pos: Pos { line: 1, col: 14 } },
                StrPart::Text(vec![]),
            ])
        );
        // As in ChaiScript, a quote inside an open ${ does not end the string.
        assert!(error(r#""${x""#).message.contains("Unclosed quoted string"));
        assert!(error(r#""}${x""#).message.contains("Unclosed in-string eval"));
    }

    #[test]
    fn characters_are_one_character() {
        assert_eq!(one("'a'"), Tok::Char('a'));
        assert_eq!(one(r"'\n'"), Tok::Char('\n'));
        assert_eq!(one(r"'\''"), Tok::Char('\''));
        assert_eq!(one("'$'"), Tok::Char('$'));
        assert_eq!(one("'é'"), Tok::Char('é'));
        assert!(error("'ab'").message.contains("1 character long"));
        assert!(error("''").message.contains("1 character long"));
        assert!(error("'a").message.contains("Unclosed single-quoted string"));
    }

    #[test]
    fn comments_and_line_ends() {
        assert_eq!(toks("a // one\nb # two\r\nc /* three\nlines */ d;e"), vec![
            Tok::Id("a".into()),
            Tok::Newline,
            Tok::Id("b".into()),
            Tok::Newline,
            Tok::Id("c".into()),
            Tok::Id("d".into()),
            Tok::Semi,
            Tok::Id("e".into()),
            Tok::Eof,
        ]);
        assert!(error("x /* never closed").message.contains("never closed"));
        assert_eq!(toks("#!/usr/bin/chai\n1"), vec![Tok::Newline, Tok::Num(Num::Int(1)), Tok::Eof]);
        assert_eq!(toks("\u{feff}1"), vec![Tok::Num(Num::Int(1)), Tok::Eof]);
    }

    #[test]
    fn operators_are_read_longest_first() {
        let p = |source: &str| toks(source).into_iter().filter_map(|t| if let Tok::P(p) = t { Some(p) } else { None }).collect::<Vec<_>>();
        assert_eq!(p("a <<= b >>= c"), vec![P::ShlAssign, P::ShrAssign]);
        assert_eq!(p("a<=b>=c==d!=e"), vec![P::Le, P::Ge, P::EqEq, P::NotEq]);
        assert_eq!(p("x=-1"), vec![P::Assign, P::Minus]);
        assert_eq!(p("x=!y"), vec![P::Assign, P::Not]);
        assert_eq!(p("i<-1"), vec![P::Lt, P::Minus]);
        assert_eq!(p("a&&b||!c"), vec![P::AndAnd, P::OrOr, P::Not]);
        assert_eq!(p("++i - --j"), vec![P::PlusPlus, P::Minus, P::MinusMinus]);
        assert_eq!(p("a := b"), vec![P::ColonAssign]);
        assert_eq!(p("[\"k\":1]"), vec![P::LBracket, P::Colon, P::RBracket]);
        for (text, punct) in PUNCTUATION {
            assert_eq!(p(text), vec![*punct], "{text}");
            assert_eq!(punct.symbol(), *text);
        }
    }

    #[test]
    fn words_names_and_positions() {
        assert_eq!(toks("var x1 = true"), vec![Tok::Kw(Kw::Var), Tok::Id("x1".into()), Tok::P(P::Assign), Tok::Kw(Kw::True), Tok::Eof]);
        assert_eq!(toks("`+` `my name`"), vec![Tok::Quoted("+".into()), Tok::Quoted("my name".into()), Tok::Eof]);
        assert!(error("`").message.contains("Incomplete identifier literal"));
        assert!(error("``").message.contains("Missing contents"));
        let all = tokenize("a\n  bb\tc", Pos::START).unwrap();
        let at: Vec<(u32, u32)> = all.iter().map(|t| (t.pos.line, t.pos.col)).collect();
        assert_eq!(at, vec![(1, 1), (1, 2), (2, 3), (2, 6), (2, 7)]);
        let e = error("x = 5 @ 3");
        assert_eq!((e.line, e.column), (1, 7));
        assert!(e.message.contains("Unexpected character '@'"));
        assert!(error("x\u{a0}= 1").message.contains("\\u{a0}"), "a no-break space is named, not shown as a blank");
    }
}
