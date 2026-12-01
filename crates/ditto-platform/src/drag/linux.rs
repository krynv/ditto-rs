//! Dragging on Linux: GTK's drag source, under X11 and Wayland alike.
//!
//! GTK is what the window is made with, so its library is there. The few functions of it that a
//! drag takes are declared here, so that this crate needs neither its bindings nor its headers.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::null_mut;
use std::rc::Rc;

use ditto_core::custom_formats::{self, System};
use ditto_core::model::formats;

use super::{BUTTON_IS_UP, Drag, Source, lines};
use crate::{PlatformError, Result};

/// An object of GTK's, whatever it is.
type Object = *mut c_void;
/// The name of a format as GDK knows it.
type Atom = *mut c_void;

/// `GDK_ACTION_COPY`.
const COPY: c_int = 1 << 1;
/// `GDK_BUTTON1_MASK`.
const BUTTON_1: c_uint = 1 << 8;
/// `G_SIGNAL_MATCH_DATA`.
const MATCH_DATA: c_uint = 1 << 4;
/// `G_SOURCE_CONTINUE`.
const AGAIN: c_int = 1;
/// How often it is looked where the pointer is.
const LOOK_EVERY_MS: c_uint = 100;
/// The picture under the pointer, out of the theme of the desktop.
const ICON: &CStr = c"edit-copy";

#[link(name = "gtk-3")]
unsafe extern "C" {
    fn gtk_target_list_new(targets: *const c_void, count: c_uint) -> Object;
    fn gtk_target_list_add(list: Object, target: Atom, flags: c_uint, info: c_uint);
    fn gtk_target_list_unref(list: Object);
    fn gtk_drag_begin_with_coordinates(widget: Object, targets: Object, actions: c_int, button: c_int, event: Object, x: c_int, y: c_int) -> Object;
    fn gtk_drag_set_icon_name(context: Object, name: *const c_char, x: c_int, y: c_int);
    fn gtk_selection_data_get_target(data: Object) -> Atom;
    fn gtk_selection_data_set(data: Object, kind: Atom, format: c_int, bytes: *const u8, length: c_int);
    fn gtk_selection_data_set_text(data: Object, text: *const c_char, length: c_int) -> c_int;
    fn gtk_selection_data_set_uris(data: Object, uris: *const *const c_char) -> c_int;
    fn gtk_widget_get_window(widget: Object) -> Object;
}

#[link(name = "gdk-3")]
unsafe extern "C" {
    fn gdk_atom_intern(name: *const c_char, only_if_exists: c_int) -> Atom;
    fn gdk_display_get_default() -> Object;
    fn gdk_display_get_default_seat(display: Object) -> Object;
    fn gdk_seat_get_pointer(seat: Object) -> Object;
    fn gdk_window_get_device_position(window: Object, device: Object, x: *mut c_int, y: *mut c_int, mask: *mut c_uint) -> Object;
}

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_signal_connect_data(instance: Object, signal: *const c_char, handler: *const c_void, data: Object, destroy: *const c_void, flags: c_uint) -> std::ffi::c_ulong;
    fn g_signal_handlers_disconnect_matched(instance: Object, mask: c_uint, signal: c_uint, detail: u32, closure: Object, function: Object, data: Object) -> c_uint;
}

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_timeout_add(interval: c_uint, function: unsafe extern "C" fn(Object) -> c_int, data: Object) -> c_uint;
    fn g_source_remove(id: c_uint) -> c_int;
}

fn failed(what: &'static str) -> PlatformError {
    PlatformError::Unsupported(what)
}

/// The names a format goes by.
fn targets_of(format: &str) -> Vec<&str> {
    match format {
        formats::TEXT => vec!["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"],
        formats::HTML => vec!["text/html"],
        formats::RTF => vec!["text/rtf", "application/rtf"],
        formats::PNG => vec!["image/png"],
        formats::FILES => vec!["text/uri-list"],
        own => vec![own].into_iter().filter(|name| custom_formats::check(System::Linux, name).is_ok()).collect(),
    }
}

/// The address of a file.
fn uri_of(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => uri.push(char::from(byte)),
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

/// A drag that is going on.
struct Dragged {
    source: RefCell<Box<dyn Source>>,
    /// The names that are offered and the formats they stand for.
    targets: Vec<(Atom, String)>,
    files: RefCell<Option<Vec<String>>>,
    failed: Cell<bool>,
    over: Cell<bool>,
    timer: Cell<c_uint>,
}

impl Dragged {
    fn files(&self) -> Vec<String> {
        let known = self.files.borrow().clone();
        known.unwrap_or_else(|| {
            let files = self.source.try_borrow_mut().map(|mut source| lines(source.data(formats::FILES))).unwrap_or_default();
            *self.files.borrow_mut() = Some(files.clone());
            files
        })
    }

    /// Hand over what is asked for.
    fn give(&self, data: Object) {
        // SAFETY: GTK hands over the data that is to be filled in.
        let target = unsafe { gtk_selection_data_get_target(data) };
        let Some((_, format)) = self.targets.iter().find(|(atom, _)| *atom == target) else { return };
        if format == formats::FILES {
            let uris: Vec<CString> = self.files().iter().filter_map(|path| CString::new(uri_of(path)).ok()).collect();
            let mut list: Vec<*const c_char> = uris.iter().map(|uri| uri.as_ptr()).collect();
            list.push(std::ptr::null());
            // SAFETY: a list that ends in a null, of strings that outlive the call.
            unsafe { gtk_selection_data_set_uris(data, list.as_ptr()) };
            return;
        }
        let Some(bytes) = self.source.try_borrow_mut().ok().and_then(|mut source| source.data(format)) else { return };
        let Ok(length) = c_int::try_from(bytes.len()) else { return };
        // SAFETY: the bytes outlive the call, which copies them.
        unsafe {
            if format == formats::TEXT {
                gtk_selection_data_set_text(data, bytes.as_ptr().cast(), length);
            } else {
                gtk_selection_data_set(data, target, 8, bytes.as_ptr(), length);
            }
        }
    }
}

// What GTK is handed with each of these is a share in the drag, which is given back by `on_end`.
// Until then the pointer is valid.

/// "drag-data-get"
unsafe extern "C" fn on_data_get(_: Object, _: Object, selection: Object, _: c_uint, _: c_uint, data: Object) {
    // SAFETY: see above.
    unsafe { &*data.cast::<Dragged>() }.give(selection);
}

/// "drag-failed": GTK shows how it goes back.
unsafe extern "C" fn on_failed(_: Object, _: Object, _: c_int, data: Object) -> c_int {
    // SAFETY: see above.
    unsafe { &*data.cast::<Dragged>() }.failed.set(true);
    0
}

/// "drag-end"
unsafe extern "C" fn on_end(widget: Object, _: Object, data: Object) {
    // SAFETY: the handlers are those that `start` connected with this pointer, and the share in
    // the drag is the one it handed over. Nothing uses the pointer from here on.
    let ended = unsafe {
        g_signal_handlers_disconnect_matched(widget, MATCH_DATA, 0, 0, null_mut(), null_mut(), data);
        Rc::from_raw(data.cast::<Dragged>())
    };
    ended.over.set(true);
    let timer = ended.timer.take();
    if timer != 0 {
        // SAFETY: the timer is there until it is removed.
        unsafe { g_source_remove(timer) };
    }
    let dropped = !ended.failed.get();
    if let Ok(mut source) = ended.source.try_borrow_mut() {
        source.ended(dropped);
    }
}

unsafe extern "C" fn on_timer(data: Object) -> c_int {
    // SAFETY: see above. The timer is removed before the share is given back.
    if let Ok(mut source) = unsafe { &*data.cast::<Dragged>() }.source.try_borrow_mut() {
        source.moved();
    }
    AGAIN
}

/// Whether the left button is held down, as far as that is known.
fn button_is_down(widget: Object) -> bool {
    // SAFETY: the widget is a window that is there. What may be missing is looked at first.
    unsafe {
        let window = gtk_widget_get_window(widget);
        let display = gdk_display_get_default();
        if window.is_null() || display.is_null() {
            return false;
        }
        let seat = gdk_display_get_default_seat(display);
        let pointer = if seat.is_null() { null_mut() } else { gdk_seat_get_pointer(seat) };
        if pointer.is_null() {
            return false;
        }
        let mut mask = 0;
        gdk_window_get_device_position(window, pointer, null_mut(), null_mut(), &mut mask);
        mask & BUTTON_1 != 0
    }
}

/// Begin a drag out of a window (a `GtkWindow`), with the mouse button that is held down.
///
/// # Safety
/// The window is there, or null.
pub unsafe fn start(window: *mut c_void, drag: Drag) -> Result<()> {
    if window.is_null() {
        return Err(failed("there is no window to drag out of"));
    }
    if !button_is_down(window) {
        return Err(failed(BUTTON_IS_UP));
    }
    let mut offered: Vec<(CString, String)> = Vec::new();
    let formats = drag.formats.iter().filter(|format| *format != formats::FILES).cloned().chain((drag.files > 0).then(|| formats::FILES.to_string()));
    for format in formats {
        let names: Vec<CString> = targets_of(&format).into_iter().filter_map(|name| CString::new(name).ok()).collect();
        offered.extend(names.into_iter().map(|name| (name, format.clone())));
    }
    if offered.is_empty() {
        return Err(failed("there is nothing to drag"));
    }
    // SAFETY: GTK is at work on this thread, and the widget is a window that is there. The share in
    // the drag that is handed over is given back by "drag-end", which GTK sends after every drag.
    unsafe {
        let targets: Vec<(Atom, String)> = offered.into_iter().map(|(name, format)| (gdk_atom_intern(name.as_ptr(), 0), format)).collect();
        let list = gtk_target_list_new(std::ptr::null(), 0);
        for (atom, _) in &targets {
            gtk_target_list_add(list, *atom, 0, 0);
        }
        let dragged = Rc::new(Dragged { source: RefCell::new(drag.source), targets, files: RefCell::default(), failed: Cell::default(), over: Cell::default(), timer: Cell::default() });
        let data: Object = Rc::into_raw(dragged.clone()).cast_mut().cast();
        for (signal, handler) in [(c"drag-data-get", on_data_get as *const c_void), (c"drag-failed", on_failed as *const c_void), (c"drag-end", on_end as *const c_void)] {
            g_signal_connect_data(window, signal.as_ptr(), handler, data, std::ptr::null(), 0);
        }
        let context = gtk_drag_begin_with_coordinates(window, list, COPY, 1, null_mut(), -1, -1);
        gtk_target_list_unref(list);
        if dragged.over.get() {
            return Ok(());
        }
        if context.is_null() {
            g_signal_handlers_disconnect_matched(window, MATCH_DATA, 0, 0, null_mut(), null_mut(), data);
            drop(Rc::from_raw(data.cast::<Dragged>()));
            return Err(failed("the window system does not begin a drag"));
        }
        gtk_drag_set_icon_name(context, ICON.as_ptr(), 0, 0);
        dragged.timer.set(g_timeout_add(LOOK_EVERY_MS, on_timer, data));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_go_by_the_names_of_the_system() {
        assert!(targets_of(formats::TEXT).contains(&"UTF8_STRING"));
        assert_eq!(targets_of(formats::PNG), ["image/png"]);
        assert_eq!(targets_of("image/svg+xml"), ["image/svg+xml"]);
        for name in ["XML Spreadsheet", "com.example.note", "Ditto File Data", "DELETE"] {
            assert!(targets_of(name).is_empty(), "{name}");
        }
    }

    #[test]
    fn files_are_handed_over_as_addresses() {
        assert_eq!(uri_of("/tmp/a b%.txt"), "file:///tmp/a%20b%25.txt");
        assert_eq!(uri_of("/home/ä/✓"), "file:///home/%C3%A4/%E2%9C%93");
    }
}
