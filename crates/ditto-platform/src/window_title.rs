//! The title of the window in front (Ditto: `GetWndText` of the active window), which a
//! copy script can ask for with `clip.GetActiveAppTitle()`.
//!
//! Where the system lets it be read:
//!
//! * Windows: always.
//! * Linux: under X11, and for X11 windows under Wayland. Wayland itself does not tell one
//!   app the titles of another's windows.
//! * macOS: once Ditto-RS has the Accessibility permission, the one sending the paste
//!   keystroke needs too. It is never asked for here.

/// The title of the window that has the keyboard, or `None` when there is none, when it is
/// one of Ditto-RS's own, or when the system does not let the title be read.
pub fn foreground_window_title() -> Option<String> {
    imp::foreground_window_title().map(|title| title.trim_matches('\0').to_string()).filter(|title| !title.is_empty())
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSString;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
        fn AXUIElementSetMessagingTimeout(element: *const c_void, seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(element: *const c_void, attribute: *const c_void, value: *mut *const c_void) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    /// How long an app is given to answer. A copy must not wait for an app that is busy.
    const ANSWER_SECONDS: f32 = 0.25;

    /// One attribute of an accessibility element. The caller releases what comes back.
    ///
    /// # Safety
    /// `element` must be a valid `AXUIElementRef`.
    unsafe fn attribute(element: *const c_void, name: &str) -> Option<*const c_void> {
        // An NSString is a CFString (the two are "toll-free bridged").
        let name = NSString::from_str(name);
        let mut value: *const c_void = std::ptr::null();
        // SAFETY: the element is valid by contract, the name lives until the call returns
        // and `value` is a valid place for the result.
        let error = unsafe { AXUIElementCopyAttributeValue(element, Retained::as_ptr(&name).cast(), &mut value) };
        (error == 0 && !value.is_null()).then_some(value)
    }

    pub fn foreground_window_title() -> Option<String> {
        if !crate::input::can_send_keystrokes(false) {
            return None;
        }
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let pid = app.processIdentifier();
        if pid <= 0 || pid as u32 == std::process::id() {
            return None;
        }
        // SAFETY: documented ApplicationServices calls. Every reference a Create or Copy
        // function hands out is released exactly once: the element and the window here,
        // the title by `Retained`, which takes over the reference it is given.
        unsafe {
            let element = AXUIElementCreateApplication(pid);
            if element.is_null() {
                return None;
            }
            AXUIElementSetMessagingTimeout(element, ANSWER_SECONDS);
            let window = attribute(element, "AXFocusedWindow");
            CFRelease(element);
            let window = window?;
            let title = attribute(window, "AXTitle");
            CFRelease(window);
            // Every CoreFoundation object is an Objective-C object; it is used only if it
            // turns out to be a string.
            let title: Retained<AnyObject> = Retained::from_raw(title?.cast_mut().cast())?;
            Some(title.downcast::<NSString>().ok()?.to_string())
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetParent, GetWindowTextW, GetWindowThreadProcessId};

    pub fn foreground_window_title() -> Option<String> {
        // SAFETY: plain Win32 calls; the buffer is passed with its length.
        unsafe {
            let mut window = GetForegroundWindow();
            if window.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(window, &mut pid);
            if pid == std::process::id() {
                return None;
            }
            // Like Ditto: a window without a title of its own answers with its parent's.
            for _ in 0..100 {
                let mut buffer = [0u16; 512];
                let length = GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32);
                if length > 0 {
                    return Some(String::from_utf16_lossy(&buffer[..(length as usize).min(buffer.len())]));
                }
                window = GetParent(window);
                if window.is_null() {
                    break;
                }
            }
            None
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
    use x11rb::rust_connection::RustConnection;

    /// The longest title read, in units of four bytes.
    const MAX_UNITS: u32 = 1024;

    fn atom(conn: &RustConnection, name: &str) -> Option<u32> {
        Some(conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom)
    }

    fn property32(conn: &RustConnection, window: u32, name: &str, ty: AtomEnum) -> Option<u32> {
        let property = atom(conn, name)?;
        let reply = conn.get_property(false, window, property, ty, 0, 1).ok()?.reply().ok()?;
        reply.value32()?.next()
    }

    pub fn foreground_window_title() -> Option<String> {
        std::env::var_os("DISPLAY")?;
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let window = property32(&conn, root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW).filter(|window| *window != 0)?;
        if property32(&conn, window, "_NET_WM_PID", AtomEnum::CARDINAL) == Some(std::process::id()) {
            return None;
        }
        // The modern name is UTF-8; the old one is Latin-1 unless it says otherwise.
        let utf8 = atom(&conn, "UTF8_STRING")?;
        let modern = atom(&conn, "_NET_WM_NAME")?;
        let reply = conn.get_property(false, window, modern, utf8, 0, MAX_UNITS).ok()?.reply().ok()?;
        if !reply.value.is_empty() {
            return Some(String::from_utf8_lossy(&reply.value).into_owned());
        }
        let reply = conn.get_property(false, window, AtomEnum::WM_NAME, AtomEnum::ANY, 0, MAX_UNITS).ok()?.reply().ok()?;
        if reply.type_ == u32::from(AtomEnum::STRING) {
            Some(reply.value.iter().map(|&byte| char::from(byte)).collect())
        } else {
            Some(String::from_utf8_lossy(&reply.value).into_owned())
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    pub fn foreground_window_title() -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_for_the_title_is_safe_whatever_the_answer() {
        // Whether there is an answer depends on the desktop and its permissions; when
        // there is one it is a real title. What it says is nobody's business here.
        for _ in 0..3 {
            if let Some(title) = foreground_window_title() {
                assert!(!title.is_empty() && !title.contains('\0'));
            }
        }
    }
}
