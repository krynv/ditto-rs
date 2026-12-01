//! Presses the keys of a text of keystrokes (Ditto: `CSendKeys`). What the text means is read by
//! [`ditto_core::send_keys`].
//!
//! On Windows the keys are pressed the way Ditto presses them, by their numbers. Elsewhere a number
//! is the key that Windows has it for, as far as the system has one.

use std::time::Duration;

use ditto_core::send_keys::{Key, Modifier, Step};

use crate::Result;

/// Press these keys, each of which is down for `key_down` before anything else happens (Ditto:
/// `RealSendKeysDelay`). It takes as long as its pauses do. On macOS this must be called on the main
/// thread (see [`crate::input`]); elsewhere on any.
pub fn send(steps: &[Step], key_down: Duration) -> Result<()> {
    imp::send(steps, key_down)
}

#[cfg(target_os = "windows")]
mod imp {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_HOME, VK_INSERT,
        VK_LCONTROL, VK_LEFT, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RCONTROL, VK_RIGHT, VK_RSHIFT, VK_SHIFT, VK_UP, VkKeyScanW, keybd_event,
    };

    use super::*;

    /// Ditto's `ExtendedVKeys`.
    const EXTENDED: [VIRTUAL_KEY; 12] = [VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_INSERT, VK_DELETE, VK_CONTROL, VK_SHIFT];

    fn event(key: VIRTUAL_KEY, up: bool) {
        let extended = if EXTENDED.contains(&key) { KEYEVENTF_EXTENDEDKEY } else { 0 };
        // SAFETY: both take numbers only. A key without a scan code has the code 0.
        unsafe {
            let scan = MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC);
            keybd_event(key as u8, scan as u8, extended | if up { KEYEVENTF_KEYUP } else { 0 }, 0);
        }
    }

    fn down(key: VIRTUAL_KEY, key_down: Duration) {
        event(key, false);
        std::thread::sleep(key_down);
    }

    fn press(key: VIRTUAL_KEY, key_down: Duration) {
        down(key, key_down);
        event(key, true);
    }

    fn key_of(modifier: Modifier) -> VIRTUAL_KEY {
        match modifier {
            Modifier::Shift => VK_SHIFT,
            Modifier::LeftShift => VK_LSHIFT,
            Modifier::RightShift => VK_RSHIFT,
            Modifier::Control => VK_CONTROL,
            Modifier::LeftControl => VK_LCONTROL,
            Modifier::RightControl => VK_RCONTROL,
            Modifier::Alt => VK_MENU,
            Modifier::Win => VK_LWIN,
        }
    }

    /// The key that types a character, with the modifiers it takes for that.
    fn press_character(c: char, key_down: Duration) {
        let mut units = [0u16; 2];
        for unit in c.encode_utf16(&mut units) {
            // SAFETY: it only looks the character up in the keyboard's layout.
            let found = unsafe { VkKeyScanW(*unit) };
            if found == -1 {
                log::debug!("no key types a character of the keystrokes");
                continue;
            }
            let [with, key] = found.to_be_bytes();
            let with: Vec<VIRTUAL_KEY> = [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU)].into_iter().filter(|(bit, _)| with & bit != 0).map(|(_, key)| key).collect();
            with.iter().for_each(|key| down(*key, key_down));
            press(VIRTUAL_KEY::from(key), key_down);
            with.iter().for_each(|key| event(*key, true));
        }
    }

    pub fn send(steps: &[Step], key_down: Duration) -> Result<()> {
        for step in steps {
            match *step {
                Step::Down(modifier) => down(key_of(modifier), key_down),
                Step::Up(modifier) => event(key_of(modifier), true),
                Step::Press(Key::Virtual(code)) => press(VIRTUAL_KEY::from(code), key_down),
                Step::Press(Key::Char(c)) => press_character(c, key_down),
                Step::Wait(ms) => std::thread::sleep(Duration::from_millis(u64::from(ms))),
                Step::Beep => crate::sound::beep(),
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use enigo::{Direction, Enigo, Key as Native, Keyboard, Settings};

    use super::*;
    use crate::PlatformError;
    use crate::input::{character_key, ready_to_send};

    fn err(e: impl std::fmt::Display) -> PlatformError {
        PlatformError::Input(e.to_string())
    }

    fn key_of(modifier: Modifier) -> Native {
        match modifier {
            Modifier::Shift => Native::Shift,
            Modifier::LeftShift => Native::LShift,
            Modifier::RightShift => Native::RShift,
            Modifier::Control => Native::Control,
            Modifier::LeftControl => Native::LControl,
            Modifier::RightControl => Native::RControl,
            Modifier::Alt => Native::Alt,
            Modifier::Win => Native::Meta,
        }
    }

    /// The key Windows has this number for, if there is such a key here.
    pub(super) fn key_by_number(code: u8) -> Option<Native> {
        Some(match code {
            b'0'..=b'9' | b'A'..=b'Z' => character_key(char::from(code).to_ascii_lowercase()),
            0x08 => Native::Backspace,
            0x09 => Native::Tab,
            0x0D => Native::Return,
            0x10 => Native::Shift,
            0x11 => Native::Control,
            0x12 => Native::Alt,
            0x14 => Native::CapsLock,
            0x1B => Native::Escape,
            0x20 => Native::Space,
            0x21 => Native::PageUp,
            0x22 => Native::PageDown,
            0x23 => Native::End,
            0x24 => Native::Home,
            0x25 => Native::LeftArrow,
            0x26 => Native::UpArrow,
            0x27 => Native::RightArrow,
            0x28 => Native::DownArrow,
            #[cfg(not(target_os = "macos"))]
            0x0C => Native::Clear,
            #[cfg(not(target_os = "macos"))]
            0x13 => Native::Pause,
            #[cfg(not(target_os = "macos"))]
            0x2A | 0x2C => Native::PrintScr,
            #[cfg(not(target_os = "macos"))]
            0x2D => Native::Insert,
            // Where a PC's keyboard has Insert, a Mac's has Help.
            #[cfg(target_os = "macos")]
            0x2D => Native::Help,
            0x2E => Native::Delete,
            0x2F => Native::Help,
            0x5B | 0x5C => Native::Meta,
            // The key that opens a menu, which Linux calls so.
            #[cfg(not(target_os = "macos"))]
            0x5D => Native::LMenu,
            0x60 => Native::Numpad0,
            0x61 => Native::Numpad1,
            0x62 => Native::Numpad2,
            0x63 => Native::Numpad3,
            0x64 => Native::Numpad4,
            0x65 => Native::Numpad5,
            0x66 => Native::Numpad6,
            0x67 => Native::Numpad7,
            0x68 => Native::Numpad8,
            0x69 => Native::Numpad9,
            0x6A => Native::Multiply,
            0x6B => Native::Add,
            0x6D => Native::Subtract,
            0x6E => Native::Decimal,
            0x6F => Native::Divide,
            0x70 => Native::F1,
            0x71 => Native::F2,
            0x72 => Native::F3,
            0x73 => Native::F4,
            0x74 => Native::F5,
            0x75 => Native::F6,
            0x76 => Native::F7,
            0x77 => Native::F8,
            0x78 => Native::F9,
            0x79 => Native::F10,
            0x7A => Native::F11,
            0x7B => Native::F12,
            0x7C => Native::F13,
            0x7D => Native::F14,
            0x7E => Native::F15,
            0x7F => Native::F16,
            0x80 => Native::F17,
            0x81 => Native::F18,
            0x82 => Native::F19,
            0x83 => Native::F20,
            #[cfg(not(target_os = "macos"))]
            0x84 => Native::F21,
            #[cfg(not(target_os = "macos"))]
            0x85 => Native::F22,
            #[cfg(not(target_os = "macos"))]
            0x86 => Native::F23,
            #[cfg(not(target_os = "macos"))]
            0x87 => Native::F24,
            #[cfg(not(target_os = "macos"))]
            0x90 => Native::Numlock,
            #[cfg(not(target_os = "macos"))]
            0x91 => Native::ScrollLock,
            0xA4 | 0xA5 => Native::Alt,
            0xAD => Native::VolumeMute,
            0xAE => Native::VolumeDown,
            0xAF => Native::VolumeUp,
            0xB0 => Native::MediaNextTrack,
            0xB1 => Native::MediaPrevTrack,
            #[cfg(not(target_os = "macos"))]
            0xB2 => Native::MediaStop,
            0xB3 => Native::MediaPlayPause,
            // Where these are on an American keyboard.
            0xBA => character_key(';'),
            0xBB => character_key('='),
            0xBC => character_key(','),
            0xBD => character_key('-'),
            0xBE => character_key('.'),
            0xBF => character_key('/'),
            0xC0 => character_key('`'),
            0xDB => character_key('['),
            0xDC => character_key('\\'),
            0xDD => character_key(']'),
            0xDE => character_key('\''),
            _ => return None,
        })
    }

    fn press(enigo: &mut Enigo, key: Native, key_down: Duration) -> Result<()> {
        enigo.key(key, Direction::Press).map_err(err)?;
        std::thread::sleep(key_down);
        enigo.key(key, Direction::Release).map_err(err)
    }

    /// Whether a character is typed as a text and which one. As a part of a shortcut it is not:
    /// then it is the key that counts.
    pub(super) fn typed(c: char, held: &[Modifier]) -> Option<char> {
        let shift = held.iter().all(|m| matches!(m, Modifier::Shift | Modifier::LeftShift | Modifier::RightShift));
        // X11 finds or makes a key for every character. A Mac's keys have to be known and Shift with them.
        (cfg!(target_os = "macos") && shift).then(|| if held.is_empty() { c } else { c.to_uppercase().next().unwrap_or(c) })
    }

    fn press_character(enigo: &mut Enigo, c: char, held: &[Modifier], key_down: Duration) -> Result<()> {
        if let Some(c) = typed(c, held) {
            return enigo.text(&c.to_string()).map_err(err);
        }
        let capital = cfg!(target_os = "macos") && c.is_ascii_uppercase() && !held.contains(&Modifier::Shift);
        if capital {
            enigo.key(Native::Shift, Direction::Press).map_err(err)?;
        }
        let key = if cfg!(target_os = "macos") { character_key(c.to_ascii_lowercase()) } else { Native::Unicode(c) };
        let pressed = press(enigo, key, key_down);
        if capital {
            enigo.key(Native::Shift, Direction::Release).map_err(err)?;
        }
        pressed
    }

    pub fn send(steps: &[Step], key_down: Duration) -> Result<()> {
        ready_to_send()?;
        // Keys that are still down when something goes wrong come up when this goes.
        let mut enigo = Enigo::new(&Settings::default()).map_err(err)?;
        let mut held = Vec::new();
        for step in steps {
            match *step {
                Step::Down(modifier) => {
                    enigo.key(key_of(modifier), Direction::Press).map_err(err)?;
                    std::thread::sleep(key_down);
                    held.push(modifier);
                }
                Step::Up(modifier) => {
                    enigo.key(key_of(modifier), Direction::Release).map_err(err)?;
                    held.retain(|m| *m != modifier);
                }
                Step::Press(Key::Virtual(code)) => match key_by_number(code) {
                    Some(key) => press(&mut enigo, key, key_down)?,
                    None => log::info!("there is no key for {{VKEY{code}}} here"),
                },
                Step::Press(Key::Char(c)) => press_character(&mut enigo, c, &held, key_down)?,
                Step::Wait(ms) => std::thread::sleep(Duration::from_millis(u64::from(ms))),
                Step::Beep => crate::sound::beep(),
            }
        }
        Ok(())
    }
}

// Nothing here presses a key.
#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_typed_unless_it_is_part_of_a_shortcut() {
        use Modifier::*;
        let mac = cfg!(target_os = "macos");
        assert_eq!(imp::typed('e', &[]), mac.then_some('e'));
        assert_eq!(imp::typed('e', &[Shift]), mac.then_some('E'));
        assert_eq!(imp::typed('ß', &[RightShift]), mac.then_some('S'));
        for held in [&[Control][..], &[Alt], &[Win], &[Shift, Control], &[LeftControl]] {
            assert_eq!(imp::typed('e', held), None, "{held:?}");
        }
    }

    // Letters, digits and signs are looked up in the keyboard's layout, which a Mac allows its main
    // thread only.
    #[test]
    fn the_keys_with_names_are_keys_here_too() {
        use enigo::Key as Native;
        for (text, key) in [("{ENTER}", Native::Return), ("{TAB}", Native::Tab), ("{DEL}", Native::Delete), ("{F5}", Native::F5), ("{PGUP}", Native::PageUp), ("{NUMPAD7}", Native::Numpad7), ("{WIN}", Native::Meta)] {
            let steps = ditto_core::send_keys::parse(text).steps;
            let [Step::Press(Key::Virtual(code))] = steps[..] else { panic!("{text}: {steps:?}") };
            assert_eq!(imp::key_by_number(code), Some(key), "{text}");
        }
        let insert = if cfg!(target_os = "macos") { Native::Help } else { imp::key_by_number(0x2D).unwrap() };
        assert_eq!(imp::key_by_number(0x2D), Some(insert));
        for nothing in [0x00, 0x03, 0x07, 0x5F, 0xFF] {
            assert_eq!(imp::key_by_number(nothing), None);
        }
    }
}
