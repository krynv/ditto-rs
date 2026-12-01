//! The clipboard library's view of the clipboard, opened for one job at a time.
//!
//! On Windows and macOS, and under Wayland, opening it costs nothing and leaves nothing behind.
//! Under X11 every view the library opens keeps a thread and two connections to the X server
//! until the program ends, whether it is still used or not. The server has a few hundred
//! connections for all programs together, and once they are gone no program can open a window.
//! There, two views serve the whole program: one reads and one writes.

use clipboard_rs::{Clipboard, ClipboardContent, ClipboardContext};

use crate::{PlatformError, Result};

fn err(e: impl std::fmt::Display) -> PlatformError {
    PlatformError::Clipboard(e.to_string())
}

fn open() -> Result<ClipboardContext> {
    ClipboardContext::new().map_err(err)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) use single::{read, write};
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) use x11::{is_x11, read, write};

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod single {
    use super::*;

    /// Look at the clipboard.
    pub(crate) fn read<T>(job: impl FnOnce(&ClipboardContext) -> Result<T>) -> Result<T> {
        job(&open()?)
    }

    /// Put what `make` makes on the clipboard, in place of everything there is.
    pub(crate) fn write(mut make: impl FnMut() -> Vec<ClipboardContent>) -> Result<()> {
        open()?.set(make()).map_err(err)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod x11 {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use super::*;

    struct Kept {
        context: Option<ClipboardContext>,
        /// How many more times it may be replaced by a new one.
        renewals: u32,
    }

    static READING: Mutex<Kept> = Mutex::new(Kept { context: None, renewals: 16 });
    static WRITING: Mutex<Kept> = Mutex::new(Kept { context: None, renewals: 0 });

    /// The library waits half a second for an answer. One that arrives later would be taken for
    /// the answer to what is asked next.
    const LATE: Duration = Duration::from_millis(450);

    /// How often something is put on the clipboard before giving up.
    const TRIES: u32 = 3;

    fn lock(kept: &'static Mutex<Kept>) -> MutexGuard<'static, Kept> {
        kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Run `job` with the view that is kept, or under Wayland with one of its own: a program
    /// can keep a reader waiting there for as long as it likes, and nobody else has to wait too.
    fn with<T>(kept: &'static Mutex<Kept>, job: impl FnOnce(&ClipboardContext) -> Result<T>) -> Result<T> {
        let mut kept = lock(kept);
        let context = match kept.context.take() {
            Some(context) => context,
            None => open()?,
        };
        if !matches!(context, ClipboardContext::X11(_)) {
            drop(kept);
            return job(&context);
        }
        let start = Instant::now();
        // The list of formats is an answer of the other program, and the library panics at one
        // that is cut short.
        let result = catch_unwind(AssertUnwindSafe(|| job(&context))).unwrap_or_else(|_| Err(err("the program that made the copy gave an answer that makes no sense")));
        if start.elapsed() >= LATE && kept.renewals > 0 {
            kept.renewals -= 1;
        } else {
            kept.context = Some(context);
        }
        result
    }

    /// Look at the clipboard.
    pub(crate) fn read<T>(job: impl FnOnce(&ClipboardContext) -> Result<T>) -> Result<T> {
        with(&READING, job)
    }

    /// Whether this is X11 and not Wayland.
    pub(crate) fn is_x11() -> Result<bool> {
        read(|context| Ok(matches!(context, ClipboardContext::X11(_))))
    }

    /// Put what `make` makes on the clipboard, in place of everything there is.
    pub(crate) fn write(mut make: impl FnMut() -> Vec<ClipboardContent>) -> Result<()> {
        for _ in 0..TRIES {
            let x11 = with(&WRITING, |context| {
                context.set(make()).map_err(err)?;
                Ok(matches!(context, ClipboardContext::X11(_)))
            })?;
            // When another program takes the clipboard over, the library empties what it offers
            // a moment later, and that can be what was put there after that. Asking for the
            // formats waits for it: an empty list means that it happened.
            if !x11 || !read(|context| context.available_formats().map_err(err)).is_ok_and(|formats| formats.is_empty()) {
                return Ok(());
            }
            log::debug!("what was put on the clipboard is gone again: trying once more");
        }
        Err(err("what is put on the clipboard does not stay there"))
    }
}
