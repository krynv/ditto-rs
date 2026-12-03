//! Simulated keystrokes (Ditto's `DefaultPasteString` is `^{VKEY86}`, i.e. Ctrl+V).

use enigo::{Direction, Enigo, Key, Keyboard, Settings};

use crate::{PlatformError, Result};

fn input_err(e: impl std::fmt::Display) -> PlatformError {
    PlatformError::Input(e.to_string())
}

/// The platform's "paste" shortcut: Cmd+V on macOS, Ctrl+V elsewhere.
///
/// On macOS this must be called on the main thread (the key code for "v" is looked up in
/// the current keyboard layout through an API that asserts it runs on the main queue);
/// elsewhere it can be called from any thread.
pub fn send_paste() -> Result<()> {
    send_with_modifier('v')
}

/// The platform's "copy" shortcut (for "copy and save current clipboard").
pub fn send_copy() -> Result<()> {
    send_with_modifier('c')
}

/// The platform's "cut" shortcut: Cmd+X on macOS, Ctrl+X elsewhere (Ditto's `DefaultCutString`
/// is `^{VKEY88}`). The main-thread rule of [`send_paste`] applies.
pub fn send_cut() -> Result<()> {
    send_with_modifier('x')
}

/// Whether keystrokes can be sent from here.
pub(crate) fn ready_to_send() -> Result<()> {
    #[cfg(target_os = "macos")]
    if !is_main_thread() {
        return Err(PlatformError::Input("on macOS keystrokes must be sent from the main thread".into()));
    }
    #[cfg(target_os = "macos")]
    if !accessibility::trusted(false) {
        return Err(PlatformError::Input(
            "macOS has not granted Accessibility access, so the paste keystroke cannot be sent".into(),
        ));
    }
    Ok(())
}

/// The key that has this letter, digit or sign. On a keyboard of another alphabet it is the one at
/// its place on an American keyboard, which is the key that programs take for it there (Ditto sends
/// `{VKEY86}`, "the base ascii value", for the same reason).
pub(crate) fn character_key(c: char) -> Key {
    #[cfg(target_os = "windows")]
    if c.is_ascii_alphanumeric() {
        return Key::Other(u32::from(c.to_ascii_uppercase()));
    }
    #[cfg(target_os = "macos")]
    if let Some((_, place)) = AMERICAN_KEYS.iter().find(|(known, _)| *known == c) {
        // One that is not found is 0, which is the place of a key too.
        let found = |c: char| u16::try_from(Key::Unicode(c)).unwrap_or(0);
        let here = found(c);
        let latin = here != 0 || ['c', 'v', 'x'].into_iter().any(|letter| found(letter) != 0);
        return Key::Other(u32::from(if latin { here } else { *place }));
    }
    Key::Unicode(c)
}

/// Where the keys of an American keyboard are on a Mac (`kVK_ANSI_V` and its like).
#[cfg(target_os = "macos")]
const AMERICAN_KEYS: [(char, u16); 48] = [
    ('a', 0x00), ('s', 0x01), ('d', 0x02), ('f', 0x03), ('h', 0x04), ('g', 0x05), ('z', 0x06), ('x', 0x07), ('c', 0x08), ('v', 0x09), ('b', 0x0B), ('q', 0x0C),
    ('w', 0x0D), ('e', 0x0E), ('r', 0x0F), ('y', 0x10), ('t', 0x11), ('1', 0x12), ('2', 0x13), ('3', 0x14), ('4', 0x15), ('6', 0x16), ('5', 0x17), ('=', 0x18),
    ('9', 0x19), ('7', 0x1A), ('-', 0x1B), ('8', 0x1C), ('0', 0x1D), (']', 0x1E), ('o', 0x1F), ('u', 0x20), ('[', 0x21), ('i', 0x22), ('p', 0x23), ('l', 0x25),
    ('j', 0x26), ('\'', 0x27), ('k', 0x28), (';', 0x29), ('\\', 0x2A), (',', 0x2B), ('/', 0x2C), ('n', 0x2D), ('m', 0x2E), ('.', 0x2F), (' ', 0x31), ('`', 0x32),
];

fn send_with_modifier(key: char) -> Result<()> {
    ready_to_send()?;
    let mut enigo = Enigo::new(&Settings::default()).map_err(input_err)?;
    let modifier = if cfg!(target_os = "macos") { Key::Meta } else { Key::Control };
    enigo.key(modifier, Direction::Press).map_err(input_err)?;
    let result = enigo.key(character_key(key), Direction::Click).map_err(input_err);
    enigo.key(modifier, Direction::Release).map_err(input_err)?;
    result
}

/// Wait (up to `timeout`) until Shift/Ctrl/Alt/Cmd/Win are all released, so a simulated
/// Ctrl+V is not combined with keys the user is still holding (e.g. after Shift+Enter or a
/// Ctrl+Alt+1 hotkey). Returns `false` on timeout.
pub fn wait_for_modifiers_released(timeout: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    let mut probe = modifiers::Probe::new();
    while probe.any_down() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}

/// Whether Shift, Ctrl, Alt, Cmd or Win are held down, to be asked again and again. Always "no"
/// where the state of the keyboard cannot be read (pure Wayland).
pub struct HeldModifiers(modifiers::Probe);

impl HeldModifiers {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(modifiers::Probe::new())
    }

    pub fn any_down(&mut self) -> bool {
        self.0.any_down()
    }
}

/// Whether a Shift key is held down right now (Ditto: `GetKeyState(VK_SHIFT)`). Always `false`
/// where the state of the keyboard cannot be read: under pure Wayland, for one.
/// Whether the main mouse button is down or has been pressed since this was last asked, where that can
/// be read: on Windows (`GetAsyncKeyState`, the right button for someone who has swapped them).
/// Elsewhere `None`: there the pages of the windows get their clicks themselves.
pub fn main_button_pressed() -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
        // SAFETY: both only read global state.
        let state = unsafe { GetAsyncKeyState(i32::from(if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON })) } as u16;
        Some(state & 0x8001 != 0)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

pub fn shift_is_down() -> bool {
    modifiers::Probe::new().shift_down()
}

#[cfg(target_os = "macos")]
mod modifiers {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceFlagsState(state_id: i32) -> u64;
    }
    const COMBINED_SESSION_STATE: i32 = 0;
    // kCGEventFlagMaskShift | Control | Alternate | Command
    const MASK: u64 = 0x0002_0000 | 0x0004_0000 | 0x0008_0000 | 0x0010_0000;
    // kCGEventFlagMaskShift
    const SHIFT: u64 = 0x0002_0000;

    pub struct Probe;

    impl Probe {
        pub fn new() -> Self {
            Probe
        }

        pub fn any_down(&mut self) -> bool {
            // SAFETY: a pure query of the current modifier state.
            unsafe { CGEventSourceFlagsState(COMBINED_SESSION_STATE) & MASK != 0 }
        }

        pub fn shift_down(&mut self) -> bool {
            // SAFETY: a pure query of the current modifier state.
            unsafe { CGEventSourceFlagsState(COMBINED_SESSION_STATE) & SHIFT != 0 }
        }
    }
}

#[cfg(target_os = "windows")]
mod modifiers {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };

    pub struct Probe;

    impl Probe {
        pub fn new() -> Self {
            Probe
        }

        pub fn any_down(&mut self) -> bool {
            [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
                .iter()
                // SAFETY: GetAsyncKeyState only reads global key state.
                .any(|&vk| (unsafe { GetAsyncKeyState(i32::from(vk)) } as u16) & 0x8000 != 0)
        }

        pub fn shift_down(&mut self) -> bool {
            // SAFETY: GetAsyncKeyState only reads global key state.
            (unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) } as u16) & 0x8000 != 0
        }
    }
}

#[cfg(target_os = "linux")]
mod modifiers {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;
    use x11rb::rust_connection::RustConnection;

    /// X11 only; under pure Wayland we cannot observe global key state and return "up".
    pub struct Probe {
        conn: Option<RustConnection>,
        keycodes: Vec<u8>,
        /// The Shift keys among `keycodes`.
        shift_keycodes: Vec<u8>,
    }

    impl Probe {
        pub fn new() -> Self {
            let conn = std::env::var_os("DISPLAY").and_then(|_| x11rb::connect(None).ok()).map(|(c, _)| c);
            let mut keycodes = Vec::new();
            let mut shift_keycodes = Vec::new();
            if let Some(c) = &conn {
                if let Some(map) = c.get_modifier_mapping().ok().and_then(|cookie| cookie.reply().ok()) {
                    let per = map.keycodes.len() / 8;
                    // Shift (0), Control (2), Mod1/Alt (3), Mod4/Super (6)
                    for m in [0usize, 2, 3, 6] {
                        keycodes.extend(map.keycodes[m * per..(m + 1) * per].iter().copied().filter(|k| *k != 0));
                    }
                    shift_keycodes.extend(map.keycodes[..per].iter().copied().filter(|k| *k != 0));
                }
            }
            let _ = conn.as_ref().map(|c| c.flush());
            Probe { conn, keycodes, shift_keycodes }
        }

        pub fn any_down(&mut self) -> bool {
            self.down(&self.keycodes)
        }

        pub fn shift_down(&mut self) -> bool {
            self.down(&self.shift_keycodes)
        }

        fn down(&self, keycodes: &[u8]) -> bool {
            let Some(conn) = &self.conn else { return false };
            let Some(keymap) = conn.query_keymap().ok().and_then(|c| c.reply().ok()) else { return false };
            keycodes.iter().any(|&k| keymap.keys[usize::from(k / 8)] & (1 << (k % 8)) != 0)
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod modifiers {
    pub struct Probe;

    impl Probe {
        pub fn new() -> Self {
            Probe
        }

        pub fn any_down(&mut self) -> bool {
            false
        }

        pub fn shift_down(&mut self) -> bool {
            false
        }
    }
}

#[cfg(target_os = "macos")]
fn is_main_thread() -> bool {
    unsafe extern "C" {
        fn pthread_main_np() -> i32;
    }
    // SAFETY: pthread_main_np has no preconditions.
    unsafe { pthread_main_np() != 0 }
}

/// Whether keystrokes can be simulated. On macOS this needs the Accessibility permission;
/// with `prompt` the system dialog asking for it is shown.
pub fn can_send_keystrokes(prompt: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        accessibility::trusted(prompt)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = prompt;
        true
    }
}

#[cfg(target_os = "macos")]
mod accessibility {
    use std::ffi::c_void;

    #[repr(C)]
    struct Opaque {
        _private: [u8; 0],
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
        static kAXTrustedCheckOptionPrompt: *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: Opaque;
        static kCFTypeDictionaryValueCallBacks: Opaque;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const Opaque,
            value_callbacks: *const Opaque,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    pub fn trusted(prompt: bool) -> bool {
        // SAFETY: documented CoreFoundation/ApplicationServices calls; the dictionary is
        // created with the standard CFType callbacks and released after use.
        unsafe {
            if !prompt {
                return AXIsProcessTrusted();
            }
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let options = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            let trusted = AXIsProcessTrustedWithOptions(options);
            if !options.is_null() {
                CFRelease(options);
            }
            trusted
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn every_letter_and_digit_has_one_place() {
        let mut places: Vec<u16> = AMERICAN_KEYS.iter().map(|(_, place)| *place).collect();
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), AMERICAN_KEYS.len());
        for c in ('a'..='z').chain('0'..='9') {
            assert!(AMERICAN_KEYS.iter().any(|(known, _)| *known == c), "{c}");
        }
        // The three of the keystrokes themselves.
        assert!([('x', 0x07), ('c', 0x08), ('v', 0x09)].iter().all(|key| AMERICAN_KEYS.contains(key)));
    }

    /// This only asks for the state of the Shift key: nothing is sent to anyone. Whatever the
    /// answer is, asking must work on every system, with or without a display.
    #[test]
    fn asking_whether_shift_is_held_works_everywhere() {
        let _held: bool = shift_is_down();
        #[cfg(target_os = "linux")]
        if std::env::var_os("DISPLAY").is_none() {
            assert!(!shift_is_down(), "without a display there is no key state to read");
        }
    }
}
