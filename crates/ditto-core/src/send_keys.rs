//! Keystrokes as text, the way Ditto writes them (`CSendKeys::SendKeys`): `^{VKEY86}` is Ctrl+V,
//! `+{INS}` is Shift+Insert. The text is read here. The keys are pressed by
//! `ditto_platform::keystrokes`.
//!
//! | Written                     | Means                                                        |
//! |-----------------------------|--------------------------------------------------------------|
//! | `^` `%` `+` `@`             | Ctrl, Alt, Shift and Win (⌘ on a Mac), held for the next key |
//! | `(` ... `)`                 | held for all the keys between the two                        |
//! | `~`                         | Enter                                                        |
//! | `{VKEY86}`                  | the key that has this number on Windows                      |
//! | `{INS}` `{LEFT 3}`          | a key by its name and how many times it is pressed           |
//! | `{DELAY100}` `{DELAY=100}`  | a pause in ms before the next key or before every one        |
//! | `{BEEP 800 200}`            | a sound                                                      |
//! | any other character         | the key that types it                                        |
//!
//! A letter by its number is the same key whatever the keyboard's alphabet, which is why Ditto
//! pastes with `^{VKEY86}` and not with `^v`.
//!
//! Ditto compares a name only as far as it was written: there `{F1}` is F19, `{LEFT}` a parenthesis
//! and a count (`{TAB 3}`) finds nothing. Here a name is the name.

/// A key that is held while others are pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Modifier {
    // In the order in which they are let go of (`PopUpShiftKeys`).
    Shift,
    LeftShift,
    RightShift,
    Control,
    LeftControl,
    RightControl,
    Alt,
    /// The Windows key; ⌘ on a Mac.
    Win,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// By the number Windows has for it, a virtual key code.
    Virtual(u8),
    /// The one that types this character.
    Char(char),
}

/// One step of what is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Down(Modifier),
    Up(Modifier),
    /// Pressed and let go of.
    Press(Key),
    /// Nothing for so many milliseconds.
    Wait(u32),
    Beep,
}

/// A text of keystrokes as it was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keystrokes {
    pub steps: Vec<Step>,
    /// What is written in braces and means nothing, braces and all. It is passed over.
    pub unknown: Vec<String>,
}

/// The longest text that is read, in characters.
pub const MAX_CHARS: usize = 300;
/// A key is pressed no more often than this in a row. No text has more steps than that.
const MAX_TIMES: u32 = 100;
const MAX_STEPS: usize = 1000;
/// All pauses of a text together, in milliseconds. Whoever waits for the paste waits for them.
const MAX_WAIT: u32 = 5000;

const VK_RETURN: u8 = 0x0D;

/// The keys that have names (`CSendKeys::KeyNames`), with their numbers.
const KEY_NAMES: [(&str, u8); 88] = [
    ("ADD", 0x6B), ("APPS", 0x5D), ("BACKSPACE", 0x08), ("BKSP", 0x08), ("BREAK", 0x03), ("BROWSER_BACK", 0xA6), ("BROWSER_FAVORITES", 0xAB),
    ("BROWSER_FORWARD", 0xA7), ("BROWSER_HOME", 0xAC), ("BROWSER_REFRESH", 0xA8), ("BROWSER_SEARCH", 0xAA), ("BROWSER_STOP", 0xA9), ("BS", 0x08),
    ("CAPSLOCK", 0x14), ("CLEAR", 0x0C), ("DECIMAL", 0x6E), ("DEL", 0x2E), ("DELETE", 0x2E), ("DIVIDE", 0x6F), ("DOWN", 0x28), ("END", 0x23),
    ("ENTER", VK_RETURN), ("ESC", 0x1B), ("ESCAPE", 0x1B), ("F1", 0x70), ("F10", 0x79), ("F11", 0x7A), ("F12", 0x7B), ("F13", 0x7C), ("F14", 0x7D),
    ("F15", 0x7E), ("F16", 0x7F), ("F17", 0x80), ("F18", 0x81), ("F19", 0x82), ("F2", 0x71), ("F20", 0x83), ("F21", 0x84), ("F22", 0x85),
    ("F23", 0x86), ("F24", 0x87), ("F3", 0x72), ("F4", 0x73), ("F5", 0x74), ("F6", 0x75), ("F7", 0x76), ("F8", 0x77), ("F9", 0x78), ("HELP", 0x2F),
    ("HOME", 0x24), ("INS", 0x2D), ("LAUNCH_APP1", 0xB6), ("LAUNCH_APP2", 0xB7), ("LAUNCH_MAIL", 0xB4), ("LAUNCH_MEDIA_SELECT", 0xB5),
    ("LEFT", 0x25), ("LWIN", 0x5B), ("MEDIA_NEXT_TRACK", 0xB0), ("MEDIA_PLAY_PAUSE", 0xB3), ("MEDIA_PREV_TRACK", 0xB1), ("MEDIA_STOP", 0xB2),
    ("MULTIPLY", 0x6A), ("NUMLOCK", 0x90), ("NUMPAD0", 0x60), ("NUMPAD1", 0x61), ("NUMPAD2", 0x62), ("NUMPAD3", 0x63), ("NUMPAD4", 0x64),
    ("NUMPAD5", 0x65), ("NUMPAD6", 0x66), ("NUMPAD7", 0x67), ("NUMPAD8", 0x68), ("NUMPAD9", 0x69), ("PGDN", 0x22), ("PGUP", 0x21), ("PRTSC", 0x2A),
    ("RIGHT", 0x27), ("RWIN", 0x5C), ("SCROLL", 0x91), ("SEPARATOR", 0x6C), ("SNAPSHOT", 0x2C), ("SUBTRACT", 0x6D), ("TAB", 0x09), ("UP", 0x26),
    ("VOLUME_DOWN", 0xAE), ("VOLUME_MUTE", 0xAD), ("VOLUME_UP", 0xAF), ("WIN", 0x5B),
];

/// The characters that mean something else when they are written as they are.
const CHARACTER_NAMES: [(&str, char); 9] = [
    ("AT", '@'), ("CARET", '^'), ("LEFTBRACE", '{'), ("LEFTPAREN", '('), ("PERCENT", '%'), ("PLUS", '+'), ("RIGHTBRACE", '}'), ("RIGHTPAREN", ')'),
    ("TILDE", '~'),
];

fn key_called(name: &str) -> Option<Key> {
    let character = CHARACTER_NAMES.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, c)| Key::Char(*c));
    character.or_else(|| KEY_NAMES.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, code)| Key::Virtual(*code)))
}

/// What is written after `word`, whatever its capitals.
fn after<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let start = text.get(..word.len())?;
    start.eq_ignore_ascii_case(word).then(|| &text[word.len()..])
}

/// The number a text starts with, as C reads it (`_ttoi`): none is 0.
fn number(text: &str) -> u32 {
    let digits: String = text.trim_start().chars().take_while(char::is_ascii_digit).take(9).collect();
    digits.parse().unwrap_or(0)
}

/// Reads a text. Nothing in it is an error: what means nothing is passed over, as in Ditto.
pub fn parse(text: &str) -> Keystrokes {
    let chars: Vec<char> = text.chars().take(MAX_CHARS).collect();
    let mut reader = Reader::default();
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            '(' => reader.together = true,
            ')' => {
                reader.together = false;
                reader.let_go();
            }
            '%' => reader.hold(Modifier::Alt),
            '+' => reader.hold(Modifier::Shift),
            '^' => reader.hold(Modifier::Control),
            '@' => reader.hold(Modifier::Win),
            '~' => {
                // The only key without the pause that `{DELAY}` asks for.
                reader.step(Step::Press(Key::Virtual(VK_RETURN)));
                reader.let_go();
            }
            '{' => {
                let Some(length) = chars[at + 1..].iter().position(|c| *c == '}') else {
                    reader.unknown.push(chars[at..].iter().collect());
                    break;
                };
                let inside: String = chars[at + 1..at + 1 + length].iter().collect();
                if !reader.in_braces(&inside) {
                    reader.unknown.push(format!("{{{inside}}}"));
                }
                at += length + 1;
            }
            c => {
                reader.press(Key::Char(c), 1);
                reader.let_go();
            }
        }
        at += 1;
    }
    reader.together = false;
    reader.let_go();
    Keystrokes { steps: reader.steps, unknown: reader.unknown }
}

/// The shortcuts that these steps press, written as hot keys are (`Ctrl+Shift+KeyV`). Keys that a
/// hot key is hardly made of are left out.
pub fn shortcuts(steps: &[Step]) -> Vec<String> {
    let mut held: Vec<Modifier> = Vec::new();
    let mut pressed = Vec::new();
    for step in steps {
        match *step {
            Step::Down(modifier) => held.push(modifier),
            Step::Up(modifier) => held.retain(|m| *m != modifier),
            Step::Press(key) => {
                let has = |any: &[Modifier]| held.iter().any(|m| any.contains(m));
                let modifiers = [
                    ("Ctrl", has(&[Modifier::Control, Modifier::LeftControl, Modifier::RightControl])),
                    ("Alt", has(&[Modifier::Alt])),
                    ("Shift", has(&[Modifier::Shift, Modifier::LeftShift, Modifier::RightShift])),
                    ("Super", has(&[Modifier::Win])),
                ];
                let mut parts: Vec<String> = modifiers.into_iter().filter(|(_, down)| *down).map(|(name, _)| name.to_string()).collect();
                if let Some(key) = code_name(key) {
                    parts.push(key);
                    pressed.push(parts.join("+"));
                }
            }
            Step::Wait(_) | Step::Beep => {}
        }
    }
    pressed
}

/// What a key is called in a hot key.
fn code_name(key: Key) -> Option<String> {
    let code = match key {
        Key::Virtual(code) => code,
        Key::Char(c) => u8::try_from(c.to_ascii_uppercase()).ok().filter(|c| c.is_ascii_alphanumeric() || *c == b' ')?,
    };
    Some(match code {
        b'A'..=b'Z' => format!("Key{}", char::from(code)),
        b'0'..=b'9' => format!("Digit{}", char::from(code)),
        0x70..=0x87 => format!("F{}", code - 0x6F),
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        VK_RETURN => "Enter".into(),
        0x1B => "Escape".into(),
        0x20 => "Space".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "ArrowLeft".into(),
        0x26 => "ArrowUp".into(),
        0x27 => "ArrowRight".into(),
        0x28 => "ArrowDown".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        _ => return None,
    })
}

#[derive(Default)]
struct Reader {
    steps: Vec<Step>,
    unknown: Vec<String>,
    held: Vec<Modifier>,
    /// Between `(` and `)`.
    together: bool,
    /// The pause before the next key and the one before every key.
    pause: u32,
    pause_always: u32,
    waited: u32,
}

impl Reader {
    fn step(&mut self, step: Step) {
        // A modifier that went down comes up again, however long the text is.
        if self.steps.len() < MAX_STEPS || matches!(step, Step::Up(_)) {
            self.steps.push(step);
        }
    }

    fn hold(&mut self, modifier: Modifier) {
        if self.steps.len() >= MAX_STEPS {
            return;
        }
        self.step(Step::Down(modifier));
        if !self.held.contains(&modifier) {
            self.held.push(modifier);
        }
    }

    /// Ditto's `PopUpShiftKeys`.
    fn let_go(&mut self) {
        if self.together {
            return;
        }
        let mut held = std::mem::take(&mut self.held);
        held.sort_unstable();
        for modifier in held {
            self.step(Step::Up(modifier));
        }
    }

    /// Ditto's `CarryDelay`.
    fn carry_delay(&mut self) {
        let pause = if self.pause == 0 { self.pause_always } else { self.pause };
        self.pause = 0;
        let pause = pause.min(MAX_WAIT - self.waited);
        if pause > 0 {
            self.waited += pause;
            self.step(Step::Wait(pause));
        }
    }

    fn press(&mut self, key: Key, times: u32) {
        for _ in 0..times.min(MAX_TIMES) {
            self.carry_delay();
            self.step(Step::Press(key));
        }
    }

    /// What is written between braces. Whether it means something.
    fn in_braces(&mut self, text: &str) -> bool {
        if let Some(rest) = after(text, "VKEY") {
            return self.by_number(number(rest));
        }
        if let Some(rest) = after(text, "BEEP") {
            // A frequency and a length, which are the system's own here.
            let numbers = rest.split_whitespace().count() == 2;
            if numbers {
                self.step(Step::Beep);
            }
            return numbers;
        }
        if let Some(rest) = after(text, "DELAY") {
            match rest.strip_prefix('=') {
                Some(always) => self.pause_always = number(always),
                None => self.pause = number(rest),
            }
            return true;
        }
        let (key, times) = match key_called(text) {
            Some(key) => (key, 1),
            None => {
                let name = text.trim_end_matches(|c: char| c.is_ascii_digit());
                match key_called(name.trim_end()) {
                    Some(key) if name.len() < text.len() => (key, number(&text[name.len()..])),
                    _ => return false,
                }
            }
        };
        self.press(key, times);
        self.let_go();
        true
    }

    /// `{VKEY86}`: the lower byte is the key, the upper one the modifiers it is pressed with.
    fn by_number(&mut self, number: u32) -> bool {
        let Ok(number) = u16::try_from(number) else { return false };
        let [with, code] = number.to_be_bytes();
        let held = match code {
            0 | 0xFF => return false,
            0xA0 => Some(Modifier::LeftShift),
            0xA1 => Some(Modifier::RightShift),
            0xA2 => Some(Modifier::LeftControl),
            0xA3 => Some(Modifier::RightControl),
            _ => None,
        };
        if let (Some(modifier), 0) = (held, with) {
            self.hold(modifier);
            return true;
        }
        let with: Vec<Modifier> = [(1, Modifier::Shift), (2, Modifier::Control), (4, Modifier::Alt)].into_iter().filter(|(bit, _)| with & bit != 0).map(|(_, m)| m).collect();
        for modifier in &with {
            self.step(Step::Down(*modifier));
        }
        self.press(Key::Virtual(code), 1);
        for modifier in with {
            self.step(Step::Up(modifier));
        }
        self.let_go();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::Key::{Char, Virtual};
    use super::Modifier::*;
    use super::Step::*;
    use super::*;

    fn steps(text: &str) -> Vec<Step> {
        let read = parse(text);
        assert_eq!(read.unknown, Vec::<String>::new(), "{text}");
        read.steps
    }

    #[test]
    fn the_strings_ditto_starts_with_are_ctrl_and_a_letter() {
        assert_eq!(steps("^{VKEY86}"), [Down(Control), Press(Virtual(b'V')), Up(Control)]);
        assert_eq!(steps("^{vkey67}"), [Down(Control), Press(Virtual(b'C')), Up(Control)]);
        assert_eq!(steps("@{VKEY86}"), [Down(Win), Press(Virtual(b'V')), Up(Win)]);
    }

    #[test]
    fn the_strings_people_use_for_programs_that_do_not_know_ctrl_v() {
        assert_eq!(steps("+{INS}"), [Down(Shift), Press(Virtual(0x2D)), Up(Shift)]);
        // The menu of an old console window: Alt+Space, E, P.
        assert_eq!(steps("% {DELAY100}ep"), [Down(Alt), Press(Char(' ')), Up(Alt), Wait(100), Press(Char('e')), Press(Char('p'))]);
        assert_eq!(steps("^+v"), [Down(Control), Down(Shift), Press(Char('v')), Up(Shift), Up(Control)], "let go of in Ditto's order");
        assert_eq!(steps(""), []);
    }

    #[test]
    fn a_modifier_is_held_for_one_key_or_for_those_in_parentheses() {
        assert_eq!(steps("^ab"), [Down(Control), Press(Char('a')), Up(Control), Press(Char('b'))]);
        assert_eq!(steps("^(ab)c"), [Down(Control), Press(Char('a')), Press(Char('b')), Up(Control), Press(Char('c'))]);
        assert_eq!(steps("^(a"), [Down(Control), Press(Char('a')), Up(Control)], "nothing is left down");
        assert_eq!(steps("^"), [Down(Control), Up(Control)]);
        assert_eq!(steps("^~"), [Down(Control), Press(Virtual(0x0D)), Up(Control)]);
        assert_eq!(steps("{VKEY162}a"), [Down(LeftControl), Press(Char('a')), Up(LeftControl)]);
        assert_eq!(steps("{VKEY161}{VKEY163}x"), [Down(RightShift), Down(RightControl), Press(Char('x')), Up(RightShift), Up(RightControl)]);
    }

    #[test]
    fn keys_have_names_and_can_be_pressed_several_times() {
        assert_eq!(steps("{F1}"), [Press(Virtual(0x70))], "and not F19");
        assert_eq!(steps("{f12}"), [Press(Virtual(0x7B))]);
        assert_eq!(steps("{LEFT 3}"), [Press(Virtual(0x25)); 3]);
        assert_eq!(steps("{LEFT2}"), [Press(Virtual(0x25)); 2]);
        assert_eq!(steps("{TAB 0}"), []);
        assert_eq!(steps("{PERCENT}{Plus}{LEFTBRACE}{RIGHTBRACE}"), [Press(Char('%')), Press(Char('+')), Press(Char('{')), Press(Char('}'))]);
        assert_eq!(steps("+{ENTER}a"), [Down(Shift), Press(Virtual(0x0D)), Up(Shift), Press(Char('a'))]);
        for (name, _) in KEY_NAMES {
            assert_eq!(steps(&format!("{{{name}}}")).len(), 1, "{name}");
        }
        let mut names: Vec<&str> = KEY_NAMES.iter().map(|(name, _)| *name).chain(CHARACTER_NAMES.iter().map(|(name, _)| *name)).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), KEY_NAMES.len() + CHARACTER_NAMES.len(), "no name twice");
    }

    #[test]
    fn a_number_can_carry_its_modifiers() {
        assert_eq!(steps("{VKEY342}"), [Down(Shift), Press(Virtual(b'V')), Up(Shift)], "0x156");
        assert_eq!(steps("{VKEY1622}"), [Down(Control), Down(Alt), Press(Virtual(b'V')), Up(Control), Up(Alt)], "0x656");
    }

    #[test]
    fn pauses_come_before_the_next_key_or_before_every_key() {
        assert_eq!(steps("{DELAY 50}ab"), [Wait(50), Press(Char('a')), Press(Char('b'))]);
        assert_eq!(steps("{DELAY=20}ab{DELAY 70}c"), [Wait(20), Press(Char('a')), Wait(20), Press(Char('b')), Wait(70), Press(Char('c'))]);
        assert_eq!(steps("{DELAY=20}{LEFT 2}"), [Wait(20), Press(Virtual(0x25)), Wait(20), Press(Virtual(0x25))]);
        assert_eq!(steps("{DELAY100}"), [], "nothing comes after it");
        assert_eq!(steps("{DELAY100}~"), [Press(Virtual(0x0D))], "Ditto's ~ does not wait");
        assert_eq!(steps("{BEEP 800 200}"), [Beep]);
    }

    #[test]
    fn what_means_nothing_is_named_and_passed_over() {
        let read = parse("{FOO}a{VKEY}{VKEY0}{VKEY99999}{BEEP 1}{APPACTIVATE Notepad}{}b{LEFT x}");
        assert_eq!(read.steps, [Press(Char('a')), Press(Char('b'))]);
        assert_eq!(read.unknown, ["{FOO}", "{VKEY}", "{VKEY0}", "{VKEY99999}", "{BEEP 1}", "{APPACTIVATE Notepad}", "{}", "{LEFT x}"]);
        let open = parse("^a{INS");
        assert_eq!((open.steps, open.unknown), (vec![Down(Control), Press(Char('a')), Up(Control)], vec!["{INS".to_string()]));
        let held = parse("^{FOO}v");
        assert_eq!(held.steps, [Down(Control), Press(Char('v')), Up(Control)]);
    }

    #[test]
    fn it_is_known_which_shortcuts_a_text_presses() {
        let pressed = |text: &str| shortcuts(&parse(text).steps);
        assert_eq!(pressed("^{VKEY86}"), ["Ctrl+KeyV"]);
        assert_eq!(pressed("@{VKEY86}"), ["Super+KeyV"]);
        assert_eq!(pressed("^+v"), ["Ctrl+Shift+KeyV"]);
        assert_eq!(pressed("+{INS}"), ["Shift+Insert"]);
        assert_eq!(pressed("% {DELAY100}ep"), ["Alt+Space", "KeyE", "KeyP"]);
        assert_eq!(pressed("^(1{F12}~)"), ["Ctrl+Digit1", "Ctrl+F12", "Ctrl+Enter"]);
        assert_eq!(pressed("{VKEY163}{VKEY342}"), ["Ctrl+Shift+KeyV"]);
        assert_eq!(pressed("^{VOLUME_UP}é{BEEP 1 2}"), Vec::<String>::new());
    }

    #[test]
    fn no_text_takes_for_ever_or_leaves_a_key_down() {
        let long = format!("{{DELAY=4000}}{}", "^a".repeat(5000));
        let read = parse(&long);
        assert!(read.steps.len() <= MAX_CHARS * 4);
        assert_eq!(read.steps.iter().map(|s| if let Wait(ms) = s { *ms } else { 0 }).sum::<u32>(), MAX_WAIT);
        let many = parse(&"{LEFT 99}".repeat(30));
        assert!(many.steps.len() <= MAX_STEPS);
        for text in ["^%+@(", "^(%a", "{VKEY162}", &"^".repeat(5000), &format!("^({}", "{LEFT 99}".repeat(30)), "^({LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}{LEFT 100}", "日本語^", "{", "}", "^{", "{VKEY"] {
            let mut down = Vec::new();
            for step in parse(text).steps {
                match step {
                    Down(m) => down.push(m),
                    Up(m) => down.retain(|d| *d != m),
                    _ => {}
                }
            }
            assert_eq!(down, [], "{}", text.chars().take(20).collect::<String>());
        }
    }
}
