//! Custom formats on Linux: MIME types, under X11 and under Wayland as far as the clipboard
//! library (clipboard-rs) goes. What it does not allow:
//!
//! * A format's size is known only once it has been read: the limits are applied afterwards.
//! * X11: a program has half a second to hand a format over, and one larger than 16 MiB cannot
//!   be put back ([`MAX_LINUX_FORMAT_BYTES`](ditto_core::custom_formats::MAX_LINUX_FORMAT_BYTES)).
//! * Wayland: a new copy is noticed by its list of types or by its text. Two copies in a row
//!   that differ in nothing but a custom format are taken for one. A clip without plain text is
//!   also offered as plain text if one of its types reads like text (`text/csv`,
//!   `image/svg+xml`): the first that does.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use clipboard_rs::{Clipboard, ClipboardContext};
use ditto_core::model::ClipFormat;

use super::{FormatSource, Found, clipboard_text, err, stamp_of};
use crate::Result;
use crate::clipboard_context::{is_x11, read};

/// How long a program is given to hand over one format under Wayland. The library itself would
/// wait for as long as the program keeps it waiting.
const PATIENCE: Duration = Duration::from_secs(3);

/// A program is keeping us waiting for a format. It is not asked for another one meanwhile.
static WAITING: AtomicBool = AtomicBool::new(false);

pub struct Native;

impl Native {
    pub fn open() -> Result<Native> {
        read(|_| Ok(Native))
    }
}

impl FormatSource for Native {
    /// Neither X11 nor Wayland has a number for this: the formats have to tell.
    fn stamp(&mut self) -> Result<u64> {
        let mut names = self.names()?;
        // Wayland's come in no particular order.
        names.sort_unstable();
        Ok(stamp_of(0, &names))
    }

    fn names(&mut self) -> Result<Vec<String>> {
        read(|context| context.available_formats().map_err(err))
    }

    fn read(&mut self, name: &str, limit: usize) -> Result<Found> {
        let data = if is_x11()? { read(|context| context.get_buffer(name).map_err(err))? } else { read_in_time(name)? };
        Ok(match data.len() {
            0 => Found::Nothing,
            size if size > limit => Found::TooLarge(size as u64),
            _ => Found::Data(data),
        })
    }

    fn text(&mut self) -> Option<String> {
        clipboard_text()
    }
}

/// Read a format without waiting for ever. A program that does not hand it over in time is
/// left to it: the thread goes when the program lets go of it.
fn read_in_time(name: &str) -> Result<Vec<u8>> {
    if WAITING.swap(true, Ordering::SeqCst) {
        return Err(err("a program is still handing over an earlier copy"));
    }
    let (done, outcome) = mpsc::sync_channel(1);
    let name = name.to_string();
    let reader = std::thread::Builder::new().name("clipboard-format".into()).spawn(move || {
        // Under Wayland a context holds nothing.
        let data = ClipboardContext::new().and_then(|context| context.get_buffer(&name)).map_err(err);
        WAITING.store(false, Ordering::SeqCst);
        let _ = done.send(data);
    });
    if let Err(e) = reader {
        WAITING.store(false, Ordering::SeqCst);
        return Err(err(e));
    }
    outcome.recv_timeout(PATIENCE).unwrap_or_else(|_| Err(err("the program that made the copy did not hand it over in time")))
}

/// The formats go on the clipboard with everything else: there is nothing to add to it.
pub fn add(_: &[ClipFormat]) -> Result<()> {
    Ok(())
}
