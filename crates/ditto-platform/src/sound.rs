//! A short sound (Ditto: `PlaySound("ding.wav")` for the copy buffers' "Play Sound on Copy").
//!
//! Each system plays its own alert sound, through the bindings that are already here: AppKit
//! on macOS, user32 on Windows and the X11 bell on Linux. Nothing is played where there is no
//! such thing (Linux without an X display).

/// Play the system's alert sound, without waiting for it to end. On macOS, call it on the main
/// thread like the rest of AppKit.
pub fn beep() {
    imp::beep();
}

#[cfg(target_os = "macos")]
mod imp {
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn NSBeep();
    }

    pub fn beep() {
        // SAFETY: NSBeep takes no arguments and has no preconditions.
        unsafe { NSBeep() }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBeep(kind: u32) -> i32;
    }
    /// The "Default Beep" sound, which is also what Ditto's `PlaySound` falls back to.
    const MB_OK: u32 = 0;

    pub fn beep() {
        // SAFETY: MessageBeep only takes a sound type; it queues the sound and returns.
        unsafe {
            MessageBeep(MB_OK);
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;

    /// The X11 bell at its base volume. Desktops decide what it sounds like, and some keep it
    /// silent.
    pub fn beep() {
        if std::env::var_os("DISPLAY").is_none() {
            return;
        }
        if let Ok((conn, _)) = x11rb::connect(None) {
            let _ = conn.bell(0);
            let _ = conn.flush();
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    pub fn beep() {}
}
