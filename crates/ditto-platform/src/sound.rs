//! Sounds (Ditto: `PlaySound`): the short one of the copy buffers' "Play Sound on Copy" and the
//! file of "On copy play the sound".
//!
//! Each system plays its own alert sound, through the bindings that are already here: AppKit
//! on macOS, user32 on Windows and the X11 bell on Linux. Nothing is played where there is no
//! such thing (Linux without an X display). A file is played by AppKit, by Windows' `PlaySound`
//! or on Linux by the player that comes with the sound system.

/// Play the system's alert sound, without waiting for it to end. On macOS, call it on the main
/// thread like the rest of AppKit.
pub fn beep() {
    imp::beep();
}

/// Play a sound file, without waiting for it to end. One that cannot be played is the alert sound,
/// as for Ditto. On macOS, call it on the main thread.
pub fn play_file(path: &str) {
    if !imp::play_file(path) {
        log::info!("the sound {path:?} could not be played");
        beep();
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::RefCell;

    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::msg_send;
    use objc2_foundation::NSString;

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn NSBeep();
    }

    pub fn beep() {
        // SAFETY: NSBeep takes no arguments and has no preconditions.
        unsafe { NSBeep() }
    }

    thread_local! {
        /// The sound that is playing, which has to be kept until it ends.
        static PLAYING: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    }

    pub fn play_file(path: &str) -> bool {
        let Some(class) = AnyClass::get(c"NSSound") else { return false };
        // SAFETY: `NSSound` is a class of AppKit, and these are its methods with the types they take
        // and give. The sound is this thread's own.
        unsafe {
            let sound: Allocated<AnyObject> = msg_send![class, alloc];
            let sound: Option<Retained<AnyObject>> = msg_send![sound, initWithContentsOfFile: &*NSString::from_str(path), byReference: true];
            let Some(sound) = sound else { return false };
            PLAYING.with_borrow_mut(|playing| {
                // As on Windows a sound takes the place of the one before.
                if let Some(before) = playing.take() {
                    let _: bool = msg_send![&*before, stop];
                }
                let started: bool = msg_send![&*sound, play];
                *playing = started.then_some(sound);
                started
            })
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;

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

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(sound: *const u16, module: *mut c_void, flags: u32) -> i32;
    }
    const SND_ASYNC: u32 = 0x0001;
    const SND_FILENAME: u32 = 0x0002_0000;

    pub fn play_file(path: &str) -> bool {
        let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // SAFETY: the name ends with a NUL and lives until the call returns, which is when Windows
        // has read it. What cannot be played is the default sound, which Windows sees to itself.
        unsafe { PlaySoundW(path.as_ptr(), std::ptr::null_mut(), SND_FILENAME | SND_ASYNC) != 0 }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::process::{Command, Stdio};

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

    /// The players of PipeWire, PulseAudio and ALSA, one of which a desktop has.
    const PLAYERS: [&str; 3] = ["pw-play", "paplay", "aplay"];

    pub fn play_file(path: &str) -> bool {
        // The whole path, which begins with a slash: it is never taken for an option.
        let Ok(path) = std::fs::canonicalize(path) else { return false };
        path.is_file()
            && PLAYERS.iter().any(|player| {
                let started = Command::new(player).arg(&path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
                // Waited for elsewhere, so that it does not stay behind as a process that has ended.
                started.is_ok_and(|mut child| std::thread::Builder::new().name("sound".into()).spawn(move || child.wait()).is_ok())
            })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    pub fn beep() {}

    pub fn play_file(_: &str) -> bool {
        false
    }
}

// Nothing is heard of these: there is nothing to play. (Windows plays its default sound then.)
#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    #[test]
    fn what_is_no_sound_file_is_not_played() {
        let dir = std::env::temp_dir();
        for path in ["", " ", "/nonexistent/ding.wav", "ding.wav", "-h", &dir.display().to_string()] {
            assert!(!super::imp::play_file(path), "{path:?}");
        }
    }
}
