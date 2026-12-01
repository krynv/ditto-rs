//! Dragging clips out of a window and into another program (Ditto: `CProcessPaste::DoDrag`, which
//! hands a `COleDataSource` to OLE's `DoDragDrop`). What is dragged, and as what, is decided in
//! [`ditto_core::clip_tools::drag`].
//!
//! A drag only names what it offers. What a format holds is asked for when a program wants it, as
//! Ditto renders it delayed: a file is not written for a drag that ends in a text editor.
//!
//! * **macOS**: a dragging session of AppKit, which goes on while the program does.
//! * **Windows**: OLE. [`start`] comes back when the drag is over; meanwhile OLE keeps the
//!   messages of the windows going.
//! * **Linux**: GTK, whose window the window is. What GTK's library does is declared here, so
//!   that this crate can be checked without it.
//!
//! Everything here happens on the main thread.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod payload;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::start;
#[cfg(target_os = "macos")]
pub use macos::start;
#[cfg(target_os = "windows")]
pub use windows::start;

/// What is dragged.
pub struct Drag {
    /// The formats offered, by the names they are stored under.
    pub formats: Vec<String>,
    /// How many files it can be dropped as.
    pub files: usize,
    pub source: Box<dyn Source>,
}

/// Where it comes from, and who wants to know how the drag gets on.
pub trait Source {
    /// What a format holds, as it is stored: of `files` the paths, a line for each. `None` if there
    /// is nothing after all.
    fn data(&mut self, format: &str) -> Option<Vec<u8>>;

    /// The pointer has moved, or some time has gone by.
    fn moved(&mut self);

    /// It is over. Whether a program has taken what was dragged.
    fn ended(&mut self, dropped: bool);
}

/// The paths of the format `files`.
fn lines(data: Option<Vec<u8>>) -> Vec<String> {
    data.map(|data| String::from_utf8_lossy(&data).lines().map(str::to_string).collect()).unwrap_or_default()
}

/// Why a drag does not begin when the button is up by the time it would: there is nothing to say.
pub const BUTTON_IS_UP: &str = "the mouse button is up";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_lines() {
        assert_eq!(lines(Some(b"/tmp/a b\n/tmp/c".to_vec())), ["/tmp/a b", "/tmp/c"]);
        assert!(lines(None).is_empty() && lines(Some(Vec::new())).is_empty());
    }
}
