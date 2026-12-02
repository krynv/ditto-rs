//! Windows that snap to the edges of the screen while they are dragged (Ditto: `SnapWindow`, which
//! its quick-paste window, editor, QR code window and description window have).
//!
//! While such a window is moved it is put against an edge of the screen's work area as soon as it
//! comes nearer to it than the height of a window's caption. Holding Shift moves it freely.
//!
//! Only on Windows, where a window is asked at every step of a move where it may go (`WM_MOVING`).
//! On macOS and Linux the system moves a window that is dragged without asking the program. A
//! program that moves the window as well makes it jump between the two places, so there a window
//! moves as the system moves it. Many Linux window managers snap windows to the screen's edges
//! themselves; under Wayland no program may place its windows at all.

/// A rectangle on the screen in pixels. Right and bottom are just outside it, as Windows counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Edges {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Edges {
    fn moved(self, x: i32, y: i32) -> Edges {
        Edges { left: self.left + x, top: self.top + y, right: self.right + x, bottom: self.bottom + y }
    }

    fn size(self) -> (i32, i32) {
        (self.right - self.left, self.bottom - self.top)
    }
}

/// Where the mouse holds a window that is being dragged, from the window's upper left corner, and
/// how large the window was then (Ditto: `snap_x` and `snap_y`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grip {
    pub at: (i32, i32),
    pub size: (i32, i32),
}

impl Grip {
    /// The mouse at `cursor` over a window at `window`.
    pub fn of(window: Edges, cursor: (i32, i32)) -> Grip {
        Grip { at: (cursor.0 - window.left, cursor.1 - window.top), size: window.size() }
    }
}

/// Where a window that is being dragged goes (Ditto: `SnapWindow::OnSnapMoving`). `window` is where
/// the system would put it. The window goes where the mouse takes it instead, held at the same point
/// (`grip`). Then it goes against each edge of the work area that it is less than `margin` from: the
/// left one before the right and the top before the bottom.
///
/// When the system has made the window larger or smaller on the way (from half the screen back to
/// its own size or onto a screen of another scale), the mouse holds it from then on where the
/// system has put it. Ditto keeps the point it was picked up by, which would tear such a window
/// away from the mouse.
pub fn snapped(window: Edges, cursor: (i32, i32), grip: &mut Grip, work: Edges, margin: i32) -> Edges {
    if window.size() != grip.size {
        *grip = Grip::of(window, cursor);
    }
    let close = |a: i32, b: i32| a.abs_diff(b) < margin.unsigned_abs();
    let mut at = window.moved(cursor.0 - (window.left + grip.at.0), cursor.1 - (window.top + grip.at.1));
    if close(at.left, work.left) {
        at = at.moved(work.left - at.left, 0);
    } else if close(work.right, at.right) {
        at = at.moved(work.right - at.right, 0);
    }
    if close(at.top, work.top) {
        at = at.moved(0, work.top - at.top);
    } else if close(work.bottom, at.bottom) {
        at = at.moved(0, work.bottom - at.bottom);
    }
    at
}

/// Let one of the program's windows snap to the edges of the screen while it is dragged. Whether
/// it will: only on Windows.
///
/// # Safety
/// `window` must be one of this program's own windows, which is open: its `HWND`. To be called on
/// the thread that made it.
pub unsafe fn attach(window: usize) -> bool {
    if window == 0 {
        return false;
    }
    // SAFETY: the caller promises what it needs.
    unsafe { imp::attach(window) }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::cell::Cell;
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, GetWindowRect, IsWindow, NONCLIENTMETRICSW, SM_CYCAPTION, SPI_GETNONCLIENTMETRICS, SystemParametersInfoW,
        WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOVING, WM_NCDESTROY,
    };

    use super::{Edges, Grip, snapped};

    /// Which of the window's subclasses this one is.
    const ID: usize = 0x534e_4150;

    type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;
    type Set = unsafe extern "system" fn(HWND, Option<Procedure>, usize, usize) -> BOOL;
    type Get = unsafe extern "system" fn(HWND, Option<Procedure>, usize, *mut usize) -> BOOL;
    type Remove = unsafe extern "system" fn(HWND, Option<Procedure>, usize) -> BOOL;
    type PassOn = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    /// What GetProcAddress gives for any function.
    type Found = unsafe extern "system" fn() -> isize;

    /// The subclass functions of version 6 of the Common Controls, which only programs that ask for
    /// that version get (the app does, in its manifest). They are looked up when the app runs, so
    /// that a program without it, such as the tests of this crate, still starts: imported by name,
    /// the older library that such a program gets would stop it from starting at all.
    struct Subclassing {
        set: Set,
        get: Get,
        remove: Remove,
        pass_on: PassOn,
    }

    fn subclassing() -> Option<&'static Subclassing> {
        static FOUND: OnceLock<Option<Subclassing>> = OnceLock::new();
        FOUND
            .get_or_init(|| {
                let name: Vec<u16> = "comctl32.dll\0".encode_utf16().collect();
                // SAFETY: a library of the system, loaded for good; each address found is that of the
                // function its name says, whose signature is the one it is turned into.
                unsafe {
                    let library = LoadLibraryW(name.as_ptr());
                    if library.is_null() {
                        return None;
                    }
                    let find = |name: &[u8]| GetProcAddress(library, name.as_ptr());
                    Some(Subclassing {
                        set: std::mem::transmute::<Found, Set>(find(b"SetWindowSubclass\0")?),
                        get: std::mem::transmute::<Found, Get>(find(b"GetWindowSubclass\0")?),
                        remove: std::mem::transmute::<Found, Remove>(find(b"RemoveWindowSubclass\0")?),
                        pass_on: std::mem::transmute::<Found, PassOn>(find(b"DefSubclassProc\0")?),
                    })
                }
            })
            .as_ref()
    }

    /// What a window that snaps keeps (Ditto: the members of `SnapWindow`).
    struct Snap {
        /// How near an edge it has to come (Ditto: `snap_Margin`, the height of a caption).
        margin: i32,
        /// Where the mouse holds it, while it is moved.
        grip: Cell<Option<Grip>>,
    }

    pub unsafe fn attach(window: usize) -> bool {
        let hwnd = window as HWND;
        let Some(subclassing) = subclassing() else { return false };
        // SAFETY: Win32 calls on a window that is checked first. The data lives until the window
        // is destroyed, when `on_message` takes it back.
        unsafe {
            if IsWindow(hwnd) == 0 {
                return false;
            }
            // Once is enough.
            let mut had = 0;
            if (subclassing.get)(hwnd, Some(on_message), ID, &mut had) != 0 {
                return true;
            }
            let snap = Box::into_raw(Box::new(Snap { margin: caption_height(), grip: Cell::new(None) }));
            if (subclassing.set)(hwnd, Some(on_message), ID, snap as usize) == 0 {
                drop(Box::from_raw(snap));
                return false;
            }
        }
        true
    }

    /// The height of a window's caption (Ditto: `iCaptionHeight` of `SPI_GETNONCLIENTMETRICS`).
    fn caption_height() -> i32 {
        let mut metrics = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        // SAFETY: the structure is as large as it says.
        let read = unsafe { SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, metrics.cbSize, (&raw mut metrics).cast(), 0) } != 0;
        if read && metrics.iCaptionHeight > 0 {
            metrics.iCaptionHeight
        } else {
            // SAFETY: no preconditions.
            unsafe { GetSystemMetrics(SM_CYCAPTION) }
        }
    }

    fn edges(rect: &RECT) -> Edges {
        Edges { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom }
    }

    fn cursor() -> Option<(i32, i32)> {
        let mut point = POINT::default();
        // SAFETY: into memory of ours.
        (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
    }

    /// Where the mouse holds the window as a move begins (Ditto: `OnSnapEnterSizeMove`).
    fn grip(hwnd: HWND) -> Option<Grip> {
        let mut rect = RECT::default();
        // SAFETY: a plain Win32 call on our window, into memory of ours.
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return None;
        }
        Some(Grip::of(edges(&rect), cursor()?))
    }

    /// Where the window goes now that the system has proposed `rect`. Nothing if it goes there.
    fn snap_to(hwnd: HWND, snap: &Snap, rect: &RECT) -> Option<RECT> {
        let mut grip = snap.grip.get()?;
        // Shift held: where the mouse takes it (Ditto: `snap_ModifierKey`).
        // SAFETY: no preconditions.
        if unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) } < 0 {
            return None;
        }
        let cursor = cursor()?;
        // The work area of the screen that the window is on.
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: plain Win32 calls on our window, into memory of ours.
        if unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut screen) } == 0 {
            return None;
        }
        let to = snapped(edges(rect), cursor, &mut grip, edges(&screen.rcWork), snap.margin);
        snap.grip.set(Some(grip));
        Some(RECT { left: to.left, top: to.top, right: to.right, bottom: to.bottom })
    }

    unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _: usize, data: usize) -> LRESULT {
        // Found already: this is only called once `attach` has found them.
        let Some(subclassing) = subclassing() else { return 0 };
        if message == WM_NCDESTROY {
            // SAFETY: the subclass goes, with the data that `attach` made for it.
            unsafe {
                (subclassing.remove)(hwnd, Some(on_message), ID);
                drop(Box::from_raw(data as *mut Snap));
                return (subclassing.pass_on)(hwnd, message, wparam, lparam);
            }
        }
        // SAFETY: what `attach` gave the subclass, which is there until WM_NCDESTROY. Only shared
        // references are made, because the window's own handling below may come back in here.
        let snap = unsafe { &*(data as *const Snap) };
        // SAFETY: passes the message on to the window's own handling, unchanged.
        let pass = || unsafe { (subclassing.pass_on)(hwnd, message, wparam, lparam) };
        match message {
            WM_ENTERSIZEMOVE => {
                snap.grip.set(grip(hwnd));
                pass()
            }
            WM_MOVING => {
                let done = pass();
                // SAFETY: with WM_MOVING the system hands over the rectangle that it will put the
                // window in, which may be changed.
                let Some(rect) = (unsafe { (lparam as *mut RECT).as_mut() }) else { return done };
                match snap_to(hwnd, snap, rect) {
                    Some(to) => {
                        *rect = to;
                        1
                    }
                    None => done,
                }
            }
            WM_EXITSIZEMOVE => {
                snap.grip.set(None);
                pass()
            }
            _ => pass(),
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub unsafe fn attach(_: usize) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen of 1920 × 1080 with a taskbar of 40 at the bottom. The margin is Windows' caption at 100 %.
    const WORK: Edges = Edges { left: 0, top: 0, right: 1920, bottom: 1040 };
    const MARGIN: i32 = 23;

    /// A window of 400 × 300 at (x, y).
    fn window(x: i32, y: i32) -> Edges {
        Edges { left: x, top: y, right: x + 400, bottom: y + 300 }
    }
    /// It was picked up 50 from its left and 10 from its top.
    fn grip() -> Grip {
        Grip { at: (50, 10), size: (400, 300) }
    }

    /// Where the window goes with the mouse at (x, y).
    fn dragged_to(x: i32, y: i32) -> Edges {
        snapped(window(700, 300), (x, y), &mut grip(), WORK, MARGIN)
    }

    #[test]
    fn away_from_the_edges_it_goes_where_the_mouse_takes_it() {
        assert_eq!(dragged_to(850, 410), window(800, 400));
        // Not where the system would have put it.
        assert_eq!(snapped(window(-5000, 9000), (850, 410), &mut grip(), WORK, MARGIN), window(800, 400));
    }

    #[test]
    fn near_an_edge_it_goes_against_it() {
        assert_eq!(dragged_to(50 + 22, 410), window(0, 400), "22 from the left edge");
        assert_eq!(dragged_to(50 - 15, 410), window(0, 400), "15 over the left edge");
        assert_eq!(dragged_to(850, 10 + 5), window(800, 0), "5 from the top");
        assert_eq!(dragged_to(50 + 1500, 410), window(1520, 400), "20 from the right edge");
        assert_eq!(dragged_to(50 + 1530, 410), window(1520, 400), "10 over the right edge");
        assert_eq!(dragged_to(850, 10 + 739), window(800, 740), "1 above the taskbar");
        assert_eq!(dragged_to(50 + 3, 10 + 739), window(0, 740), "into a corner");
    }

    #[test]
    fn only_nearer_than_the_margin() {
        assert_eq!(dragged_to(50 + 23, 410), window(23, 400));
        assert_eq!(dragged_to(50 - 23, 410), window(-23, 400));
        assert_eq!(dragged_to(850, 10 + 740 - 23), window(800, 717));
        assert_eq!(snapped(window(700, 300), (850, 410), &mut grip(), WORK, 0), window(800, 400), "no margin, no snapping");
    }

    #[test]
    fn the_left_edge_and_the_top_go_first() {
        // Nearly as large as the screen, near both edges: Ditto looks at the left one and the top first.
        let large = Edges { left: 0, top: 0, right: 1910, bottom: 1030 };
        let grip = || Grip { at: (50, 10), size: (1910, 1030) };
        assert_eq!(snapped(large, (60, 20), &mut grip(), WORK, MARGIN), Edges { left: 0, top: 0, right: 1910, bottom: 1030 });
        // Not near those, it goes against the other two.
        assert_eq!(snapped(large, (75, 35), &mut grip(), WORK, MARGIN), Edges { left: 10, top: 10, right: 1920, bottom: 1040 });
    }

    #[test]
    fn every_screen_has_its_own_edges() {
        // A second screen to the left of the first, higher up, with no taskbar.
        let left = Edges { left: -1280, top: -200, right: 0, bottom: 824 };
        let at = |x, y| snapped(window(700, 300), (x, y), &mut grip(), left, MARGIN);
        assert_eq!(at(-1280 + 50 + 9, -200 + 10 + 9), Edges { left: -1280, top: -200, right: -880, bottom: 100 });
        assert_eq!(at(-400 + 50 + 12, 524 + 10 - 12), Edges { left: -400, top: 524, right: 0, bottom: 824 });
    }

    #[test]
    fn a_window_that_the_system_makes_smaller_on_the_way_stays_under_the_mouse() {
        // Picked up at 900 from the left of a window that fills the left half of the screen.
        let mut grip = Grip::of(Edges { left: 0, top: 0, right: 960, bottom: 1040 }, (900, 12));
        assert_eq!(grip, Grip { at: (900, 12), size: (960, 1040) });
        // The system brings it back to its own size around the mouse: it goes where the system puts it.
        let own = Edges { left: 700, top: 50, right: 1100, bottom: 350 };
        assert_eq!(snapped(own, (905, 60), &mut grip, WORK, MARGIN), own);
        assert_eq!(grip, Grip { at: (205, 10), size: (400, 300) });
        // And from then on it is held there, snapping as before.
        assert_eq!(snapped(window(0, 0), (1005, 110), &mut grip, WORK, MARGIN), window(800, 100));
        assert_eq!(snapped(window(0, 0), (205 + 10, 300), &mut grip, WORK, MARGIN), window(0, 290));
    }

    #[test]
    fn no_window_cannot_snap() {
        // SAFETY: nothing is done where there is no window.
        assert!(!unsafe { attach(0) });
    }
}
