//! Where the text caret of the program in front is, and where that program's window is, so that
//! the quick-paste window can open there (Ditto: `ExternalWindowTracker::FocusCaret` and
//! `CQuickPaste::ShowQPasteWnd`).
//!
//! * Windows: the three ways of Ditto, one after the other.
//! * macOS: through the accessibility interface, for which Ditto-RS needs the permission that the
//!   paste keystroke needs too. It is never asked for here.
//! * Linux: programs do not tell one another where their caret is in a way that can be relied on.
//!   The window can be found under X11.

use crate::focus::ForeignWindow;

/// A part of the screen: in pixels, on macOS in points. (0, 0) is the corner of the main screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The point below the right end of the caret in `window`, or `None` when there is no caret, or
/// when its program or the system does not say where it is. To be called on the main thread.
pub fn caret(window: &ForeignWindow) -> Option<(f64, f64)> {
    imp::caret(window)
}

/// Where a window is (on macOS: the front window of an application). `None` for the desktop.
pub fn window_area(window: &ForeignWindow) -> Option<Area> {
    imp::window_area(window).filter(|area| area.w > 0.0 && area.h > 0.0)
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::time::{Duration, Instant};

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::msg_send;
    use objc2_foundation::{NSArray, NSDictionary, NSString};

    use super::{Area, ForeignWindow};

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
        fn AXUIElementSetMessagingTimeout(element: *const c_void, seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(element: *const c_void, attribute: *const c_void, value: *mut *const c_void) -> i32;
        fn AXUIElementCopyParameterizedAttributeValue(element: *const c_void, attribute: *const c_void, parameter: *const c_void, value: *mut *const c_void) -> i32;
        fn AXValueCreate(kind: u32, value: *const c_void) -> *const c_void;
        fn AXValueGetValue(value: *const c_void, kind: u32, place: *mut c_void) -> bool;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut NSArray<NSDictionary<NSString, AnyObject>>;
        fn CGRectMakeWithDictionaryRepresentation(dictionary: *const c_void, rect: *mut Rect) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    /// `AXValueType`.
    const RECT: u32 = 3;
    const RANGE: u32 = 4;
    /// The windows that are on the screen, without those of the desktop.
    const ON_SCREEN: u32 = 1;
    const WITHOUT_DESKTOP: u32 = 16;

    /// How long an app is given for one answer, and for all of them: opening the window must not
    /// wait for an app that is busy.
    const ANSWER_SECONDS: f32 = 0.1;
    const PATIENCE: Duration = Duration::from_millis(250);

    /// `CGRect`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    /// `CFRange`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Range {
        location: isize,
        length: isize,
    }

    /// An object of CoreFoundation that this owns.
    struct Owned(*const c_void);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: `owned` made sure that there is an object, and it is released only here.
            unsafe { CFRelease(self.0) }
        }
    }

    /// What a Create or Copy function handed out, if that was something.
    fn owned(object: *const c_void) -> Option<Owned> {
        // Not `then_some`: that would make an owner of nothing first, and release nothing.
        (!object.is_null()).then(|| Owned(object))
    }

    fn attribute(element: &Owned, name: &str) -> Option<Owned> {
        // An NSString is a CFString (the two are "toll-free bridged").
        let name = NSString::from_str(name);
        let mut value: *const c_void = std::ptr::null();
        // SAFETY: the element is owned, the name lives until the call returns and `value` is a
        // valid place for the result.
        let error = unsafe { AXUIElementCopyAttributeValue(element.0, Retained::as_ptr(&name).cast(), &mut value) };
        owned(value).filter(|_| error == 0)
    }

    /// Where a stretch of an element's text is on the screen.
    fn bounds(element: &Owned, range: Range) -> Option<Rect> {
        let name = NSString::from_str("AXBoundsForRange");
        // SAFETY: a range is what is said to be at the pointer.
        let range = owned(unsafe { AXValueCreate(RANGE, (&raw const range).cast()) })?;
        let mut value: *const c_void = std::ptr::null();
        // SAFETY: as above; the range is owned as well.
        let error = unsafe { AXUIElementCopyParameterizedAttributeValue(element.0, Retained::as_ptr(&name).cast(), range.0, &mut value) };
        let value = owned(value).filter(|_| error == 0)?;
        let mut rect = Rect::default();
        // SAFETY: the place is one for a rectangle, which is what is asked for. (A value of another
        // kind is refused.)
        let read = unsafe { AXValueGetValue(value.0, RECT, (&raw mut rect).cast()) };
        // Some apps answer with an empty rectangle in a corner of the screen.
        (read && [rect.x, rect.y, rect.w, rect.h].iter().all(|n| n.is_finite()) && rect.h > 0.0 && (rect.x, rect.y) != (0.0, 0.0)).then_some(rect)
    }

    pub fn caret(window: &ForeignWindow) -> Option<(f64, f64)> {
        if !crate::input::can_send_keystrokes(false) {
            return None;
        }
        let started = Instant::now();
        let in_time = || started.elapsed() < PATIENCE;
        // SAFETY: no preconditions; the time is set for this one element, not for the program.
        let app = owned(unsafe { AXUIElementCreateApplication(i32::try_from(window.pid?).ok()?) })?;
        // SAFETY: the element is owned.
        unsafe { AXUIElementSetMessagingTimeout(app.0, ANSWER_SECONDS) };
        let focused = attribute(&app, "AXFocusedUIElement")?;
        // SAFETY: as above.
        unsafe { AXUIElementSetMessagingTimeout(focused.0, ANSWER_SECONDS) };
        let selected = attribute(&focused, "AXSelectedTextRange").filter(|_| in_time())?;
        let mut range = Range::default();
        // SAFETY: the place is one for a range, which is what is asked for.
        if !unsafe { AXValueGetValue(selected.0, RANGE, (&raw mut range).cast()) } || range.location < 0 {
            return None;
        }
        // Where nothing is selected, not every app says where that is: then the character before
        // the caret is asked about.
        let before = Range { location: range.location - 1, length: 1 };
        let rect = bounds(&focused, range).or_else(|| if in_time() && range.length == 0 && before.location >= 0 { bounds(&focused, before) } else { None })?;
        Some((rect.x + rect.w, rect.y + rect.h))
    }

    pub fn window_area(window: &ForeignWindow) -> Option<Area> {
        let pid = i32::try_from(window.pid?).ok()?;
        // SAFETY: the function hands over an array of dictionaries (a CFArray is an NSArray), or nothing.
        let windows = unsafe { Retained::from_raw(CGWindowListCopyWindowInfo(ON_SCREEN | WITHOUT_DESKTOP, 0)) }?;
        // They come from the front to the back.
        windows.iter().find_map(|info| {
            let number = |key: &str| {
                let value = info.objectForKey(&NSString::from_str(key))?;
                // SAFETY: these two values are numbers.
                let number: i32 = unsafe { msg_send![&*value, intValue] };
                Some(number)
            };
            // Menus, panels and the like are on other layers.
            if number("kCGWindowOwnerPID") != Some(pid) || number("kCGWindowLayer") != Some(0) {
                return None;
            }
            let bounds = info.objectForKey(&NSString::from_str("kCGWindowBounds"))?;
            let mut rect = Rect::default();
            // SAFETY: this value is a dictionary, and the place is one for a rectangle.
            unsafe { CGRectMakeWithDictionaryRepresentation(Retained::as_ptr(&bounds).cast(), &mut rect) }.then_some(Area { x: rect.x, y: rect.y, w: rect.w, h: rect.h })
        })
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, IAccessible};
    use windows::core::Interface;
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetCaretPos, GetClassNameW, GetGUIThreadInfo, GetWindowRect, GetWindowThreadProcessId, IsWindow,
    };

    use super::{Area, ForeignWindow};

    const OBJID_CARET: u32 = -8i32 as u32;
    const CHILDID_SELF: i32 = 0;
    /// What Ditto adds where it only knows the top of the caret.
    const LINE: i32 = 20;

    fn hwnd(window: &ForeignWindow) -> Option<HWND> {
        let hwnd = window.handle as usize as HWND;
        // SAFETY: the function checks the handle.
        (unsafe { IsWindow(hwnd) } != 0).then_some(hwnd)
    }

    pub fn caret(window: &ForeignWindow) -> Option<(f64, f64)> {
        let hwnd = hwnd(window)?;
        // SAFETY: plain Win32 calls with valid out-pointers on a window that was checked.
        let (thread, info) = unsafe {
            let thread = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
            let mut info: GUITHREADINFO = std::mem::zeroed();
            info.cbSize = size_of::<GUITHREADINFO>() as u32;
            (thread, (GetGUIThreadInfo(thread, &mut info) != 0).then_some(info))
        };
        let focus = info.map(|i| i.hwndFocus).filter(|f| !f.is_null()).unwrap_or(hwnd);
        let point = accessible(hwnd).or_else(|| of_thread(&info?, focus)).or_else(|| attached(thread, focus))?;
        Some((f64::from(point.x), f64::from(point.y)))
    }

    /// As the accessibility interface of the window knows it.
    fn accessible(hwnd: HWND) -> Option<POINT> {
        let mut object: *mut std::ffi::c_void = std::ptr::null_mut();
        let (mut left, mut top, mut width, mut height) = (0, 0, 0, 0);
        // SAFETY: the window was checked and the out-pointers are valid. What is handed out is an
        // IAccessible, as was asked for, which is released when it is dropped.
        unsafe {
            AccessibleObjectFromWindow(windows::Win32::Foundation::HWND(hwnd), OBJID_CARET, &IAccessible::IID, &mut object).ok()?;
            let caret = (!object.is_null()).then(|| IAccessible::from_raw(object))?;
            caret.accLocation(&mut left, &mut top, &mut width, &mut height, &VARIANT::from(CHILDID_SELF)).ok()?;
        }
        (left != 0 && top != 0).then_some(POINT { x: left + width, y: top + LINE })
    }

    /// As Windows knows it of the thread that the window belongs to.
    fn of_thread(info: &GUITHREADINFO, focus: HWND) -> Option<POINT> {
        let rect = info.rcCaret;
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return None;
        }
        let mut point = POINT { x: rect.right, y: rect.bottom };
        let window = if info.hwndCaret.is_null() { focus } else { info.hwndCaret };
        // SAFETY: the point is a valid place; the window is checked by the function.
        (unsafe { ClientToScreen(window, &mut point) } != 0).then_some(point)
    }

    /// As that thread knows it itself.
    fn attached(thread: u32, focus: HWND) -> Option<POINT> {
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: the threads are attached only for the calls between, and the point is a valid place.
        let found = unsafe {
            let me = GetCurrentThreadId();
            if thread == 0 || thread == me || AttachThreadInput(thread, me, 1) == 0 {
                return None;
            }
            let found = GetCaretPos(&mut point) != 0 && point.x != 0 && point.y != 0 && ClientToScreen(focus, &mut point) != 0;
            AttachThreadInput(thread, me, 0);
            found
        };
        (found && point.x != 0 && point.y != 0).then_some(POINT { x: point.x, y: point.y + LINE })
    }

    pub fn window_area(window: &ForeignWindow) -> Option<Area> {
        let hwnd = hwnd(window)?;
        let mut class = [0u16; 64];
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: the buffer is as long as said, and the rectangle is a valid place.
        let found = unsafe {
            let length = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
            // The desktop is as large as all screens together.
            String::from_utf16_lossy(&class[..length.min(class.len())]) != "Progman" && GetWindowRect(hwnd, &mut rect) != 0
        };
        found.then(|| Area { x: rect.left.into(), y: rect.top.into(), w: (rect.right - rect.left).into(), h: (rect.bottom - rect.top).into() })
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;

    use super::{Area, ForeignWindow};

    pub fn caret(_: &ForeignWindow) -> Option<(f64, f64)> {
        None
    }

    pub fn window_area(window: &ForeignWindow) -> Option<Area> {
        std::env::var_os("DISPLAY")?;
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let id = u32::try_from(window.handle).ok().filter(|id| *id != 0 && *id != root)?;
        let size = conn.get_geometry(id).ok()?.reply().ok()?;
        // The geometry is relative to the frame that a window manager puts around it.
        let corner = conn.translate_coordinates(id, root, 0, 0).ok()?.reply().ok()?;
        Some(Area { x: corner.dst_x.into(), y: corner.dst_y.into(), w: size.width.into(), h: size.height.into() })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    use super::{Area, ForeignWindow};

    pub fn caret(_: &ForeignWindow) -> Option<(f64, f64)> {
        None
    }

    pub fn window_area(_: &ForeignWindow) -> Option<Area> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_for_the_caret_is_safe_whatever_the_answer() {
        // Whether there is an answer depends on the program in front and on the permissions. It is
        // asked where nobody works: on a computer of one's own it would be what one is writing.
        let in_front = std::env::var_os("CI").and_then(|_| crate::focus::foreground_window());
        for window in [in_front, Some(ForeignWindow { handle: 0, pid: None, app_name: None }), Some(ForeignWindow { handle: u64::from(u32::MAX), pid: Some(u32::MAX), app_name: None })].into_iter().flatten() {
            if let Some((x, y)) = caret(&window) {
                assert!(x.is_finite() && y.is_finite());
            }
            if let Some(area) = window_area(&window) {
                assert!(area.w > 0.0 && area.h > 0.0 && area.x.is_finite() && area.y.is_finite());
            }
        }
    }

    #[test]
    fn a_window_that_is_not_there_is_nowhere() {
        for window in [ForeignWindow { handle: 0, pid: None, app_name: None }, ForeignWindow { handle: 0, pid: Some(u32::MAX), app_name: None }] {
            assert_eq!(caret(&window), None);
            assert_eq!(window_area(&window), None);
        }
    }
}
