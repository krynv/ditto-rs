//! How far one of Ditto-RS's own windows can be seen through, all of it together (Ditto:
//! `CAlphaBlend`).
//!
//! Windows, macOS, and Linux under X11 with a compositor. Wayland has no such thing.

/// Let a window be seen through: `opacity` is how much of it covers what is behind it, 255 being
/// all of it. Whether the system was told.
///
/// # Safety
/// `window` must be one of this program's own windows, which is open: its `NSWindow` (macOS), its
/// `HWND` (Windows) or its X11 window id. To be called on the main thread.
pub unsafe fn set(window: usize, opacity: u8) -> bool {
    if window == 0 {
        return false;
    }
    // SAFETY: the caller promises what each of these needs.
    unsafe { imp::set(window, opacity) }
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    pub unsafe fn set(window: usize, opacity: u8) -> bool {
        unsafe extern "C" {
            fn pthread_main_np() -> i32;
        }
        // SAFETY: the first has no preconditions. The window is an NSWindow by contract, which
        // takes this message on the main thread.
        unsafe {
            if pthread_main_np() == 0 {
                return false;
            }
            let window = window as *mut AnyObject;
            let () = msg_send![window, setAlphaValue: f64::from(opacity) / 255.0];
        }
        true
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, IsWindow, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW, WS_EX_LAYERED,
    };

    pub unsafe fn set(window: usize, opacity: u8) -> bool {
        let hwnd = window as HWND;
        let layered = WS_EX_LAYERED as isize;
        // SAFETY: Win32 calls on a window that is checked first.
        unsafe {
            if IsWindow(hwnd) == 0 {
                return false;
            }
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if opacity == u8::MAX {
                // A window that is not seen through needs no layer.
                if style & layered != 0 {
                    SetLayeredWindowAttributes(hwnd, 0, u8::MAX, LWA_ALPHA);
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !layered);
                }
                return true;
            }
            if style & layered == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | layered);
            }
            SetLayeredWindowAttributes(hwnd, 0, opacity, LWA_ALPHA) != 0
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    /// The compositor looks for this on the window (EWMH): a fraction of the largest number.
    const PROPERTY: &[u8] = b"_NET_WM_WINDOW_OPACITY";

    pub unsafe fn set(window: usize, opacity: u8) -> bool {
        told(window, opacity).is_some()
    }

    fn told(window: usize, opacity: u8) -> Option<()> {
        std::env::var_os("DISPLAY")?;
        let window = u32::try_from(window).ok()?;
        let (conn, _) = x11rb::connect(None).ok()?;
        let property = conn.intern_atom(false, PROPERTY).ok()?.reply().ok()?.atom;
        if opacity == u8::MAX {
            conn.delete_property(window, property).ok()?.check().ok()?;
        } else {
            let share = (f64::from(opacity) / 255.0 * f64::from(u32::MAX)) as u32;
            conn.change_property32(PropMode::REPLACE, window, property, AtomEnum::CARDINAL, &[share]).ok()?.check().ok()?;
        }
        conn.flush().ok()
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    pub unsafe fn set(_: usize, _: u8) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn no_window_is_no_problem() {
        // SAFETY: nothing is done where there is no window.
        assert!(!unsafe { super::set(0, 128) });
    }
}
