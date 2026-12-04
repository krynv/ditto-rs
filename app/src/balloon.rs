//! A message beside the tray icon (Ditto: the balloon of its tray icon, `CTrayNotifyIcon::SetBalloonDetails`).
//! It is a small window of the program's own, so that it looks and does the same on every system and
//! needs no leave to notify. It does not take the keyboard. It goes when its time is over, but not while
//! the pointer is on it. A click on the message at start-up opens the quick-paste window, as one on
//! Ditto's does. What it shows is `ui/balloon.js`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ditto_core::viewer::Area;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow};

use crate::popup;
use crate::state::state;

pub const WINDOW: &str = "balloon";
/// To its page: another message ([`Balloon`]).
const EVENT_SHOW: &str = "balloon-show";
/// Its width at 100 % "Interface size", in logical pixels: about that of a notification of Windows.
const WIDTH: f64 = 360.0;
/// Its height until its page has measured what it shows.
const HEIGHT: f64 = 80.0;
/// How far it keeps from the taskbar and from the edges of the screen, in logical pixels.
const MARGIN: f64 = 12.0;
/// A page that has not measured itself by then is not going to: the window goes.
const FIT_WAIT: Duration = Duration::from_secs(5);
/// How often its time is looked at.
const TICK: Duration = Duration::from_millis(100);
/// How far from the upper right corner a click is one on the close button, at 100 % (it is 24 wide
/// with the window's padding around it).
const CLOSE_CORNER: f64 = 40.0;

/// What it says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Balloon {
    /// Which message it is: what is asked about an older one is not done.
    number: u64,
    /// In English: the page translates it.
    text: &'static str,
    /// What comes after the text as it is (a path).
    detail: Option<String>,
    /// A click opens the quick-paste window (Ditto: a click on its message at start-up).
    opens_window: bool,
}

/// Managed by Tauri.
#[derive(Default)]
struct Balloons {
    shown: Mutex<Option<Balloon>>,
    numbers: AtomicU64,
    /// When its time began: when it was put in its place or when the pointer left it. Nothing while the
    /// pointer is on it or before it is in its place.
    since: Mutex<Option<Instant>>,
    /// Its page has measured itself and it is in its place.
    fitted: AtomicBool,
    /// Held while the window is made, so that two messages at once do not make two.
    making: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn is_current(balloons: &Balloons, number: u64) -> bool {
    lock(&balloons.shown).as_ref().is_some_and(|shown| shown.number == number)
}

/// Show a message beside the tray icon, in place of one that is there. `text` is English, which the page
/// translates.
pub fn show(app: &AppHandle, text: &'static str, detail: Option<String>, opens_window: bool) {
    app.manage(Balloons::default());
    let balloons = app.state::<Balloons>();
    let balloon = Balloon { number: balloons.numbers.fetch_add(1, Ordering::SeqCst) + 1, text, detail, opens_window };
    *lock(&balloons.shown) = Some(balloon.clone());
    let app = app.clone();
    // Not on the main thread: making a window from there can deadlock on Windows.
    let spawned = std::thread::Builder::new().name("balloon".into()).spawn(move || {
        let made = {
            let balloons = app.state::<Balloons>();
            let _making = lock(&balloons.making);
            if app.get_webview_window(WINDOW).is_some() {
                // It measures itself again and its time begins again.
                let _ = app.emit_to(WINDOW, EVENT_SHOW, balloon);
                return;
            }
            make(&app)
        };
        match made {
            Ok(_) => watch(&app),
            Err(e) => log::warn!("cannot show a message beside the tray icon: {e}"),
        }
    });
    if let Err(e) = spawned {
        log::warn!("cannot show a message beside the tray icon: {e}");
    }
}

fn make(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let balloons = app.state::<Balloons>();
    balloons.fitted.store(false, Ordering::SeqCst);
    *lock(&balloons.since) = None;
    let zoom = popup::zoom_factor(&state(app).settings());
    let builder = crate::web_view::window(app, WINDOW, WebviewUrl::App("balloon.html".into()))
        .title("Ditto-RS")
        .inner_size(WIDTH * zoom, HEIGHT * zoom)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .shadow(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        // The keyboard stays where it is, and the first click counts.
        .focused(false)
        .accept_first_mouse(true);
    // Made hidden, and shown once it has its size and its place beside the tray icon (see `balloon_fit`).
    let builder = builder.visible(false);
    // On Windows a window that can never be activated (WS_EX_NOACTIVATE) gets no hover and no clicks
    // in its web view, so there it is only shown without being activated, which is what keeps the
    // keyboard where it is. Elsewhere it is not one that can take the keyboard at all.
    let builder = if cfg!(windows) { builder } else { builder.focusable(false) };
    let window = builder.build()?;
    popup::apply_zoom(&window, zoom);
    Ok(window)
}

/// Until the window is gone: it goes when its time is over or when its page never says how large it is.
fn watch(app: &AppHandle) {
    let made = Instant::now();
    let time = Duration::from_millis(state(app).settings().shell.balloon_timeout_ms.into());
    let mut hovered = false;
    // A press from before it was there is not a click on it.
    let _ = ditto_platform::input::main_button_pressed();
    loop {
        std::thread::sleep(TICK);
        let Some(window) = app.get_webview_window(WINDOW) else { return };
        let balloons = app.state::<Balloons>();
        // The app follows the pointer itself: on Windows the page of this window gets no mouse at
        // all, as it is never the active window. Its time stands still while the pointer is on it.
        let on = pointer_on(&window);
        if on.is_some() != hovered {
            hovered = on.is_some();
            if balloons.fitted.load(Ordering::SeqCst) {
                *lock(&balloons.since) = if hovered { None } else { Some(Instant::now()) };
            }
        }
        if let (Some(true), Some((x, y))) = (ditto_platform::input::main_button_pressed(), on) {
            // Its close button is in the upper right corner.
            let corner = CLOSE_CORNER * window.scale_factor().unwrap_or(1.0) * popup::zoom_factor(&state(app).settings());
            let width = window.outer_size().map_or(0.0, |size| f64::from(size.width));
            let number = lock(&balloons.shown).as_ref().map(|shown| shown.number).unwrap_or_default();
            let on_close = x >= width - corner && y <= corner;
            // On the main thread, as the page's own clicks are: from there the window it opens may come to the front.
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || if on_close { balloon_close(handle, number) } else { balloon_clicked(handle, number) });
            return;
        }
        let over = if balloons.fitted.load(Ordering::SeqCst) {
            lock(&balloons.since).is_some_and(|since| since.elapsed() >= time)
        } else {
            made.elapsed() >= FIT_WAIT
        };
        if over {
            close(app);
            return;
        }
    }
}

fn close(app: &AppHandle) {
    if let Some(balloons) = app.try_state::<Balloons>() {
        *lock(&balloons.shown) = None;
    }
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.destroy();
    }
}

/// What the page is to show.
#[tauri::command(rename_all = "snake_case")]
pub fn balloon_message(app: AppHandle) -> Option<Balloon> {
    app.try_state::<Balloons>().and_then(|balloons| lock(&balloons.shown).clone())
}

/// Its page has measured what it shows: `height` of its pixels. The window gets that size, goes beside the
/// tray icon and is shown. Its time begins then.
#[tauri::command(async, rename_all = "snake_case")]
pub fn balloon_fit(app: AppHandle, number: u64, height: f64) {
    let Some(balloons) = app.try_state::<Balloons>() else { return };
    let Some(window) = app.get_webview_window(WINDOW).filter(|_| is_current(&balloons, number)) else { return };
    let icon = tray_icon(&app);
    let monitor = icon
        .and_then(|icon| app.monitor_from_point(icon.x + icon.w / 2.0, icon.y + icon.h / 2.0).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else { return };
    let scale = monitor.scale_factor() * popup::zoom_factor(&state(&app).settings());
    let size = ((WIDTH * scale).round(), (height.clamp(1.0, 2_000.0) * scale).round());
    let screen = Area { x: monitor.position().x.into(), y: monitor.position().y.into(), w: monitor.size().width.into(), h: monitor.size().height.into() };
    let work = monitor.work_area();
    let work = Area { x: work.position.x.into(), y: work.position.y.into(), w: work.size.width.into(), h: work.size.height.into() };
    let (x, y) = place(icon, screen, work, size, (MARGIN * monitor.scale_factor()).round());
    let _ = window.set_size(PhysicalSize::new(size.0 as u32, size.1 as u32));
    let _ = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    // On Windows without being activated, which keeps the keyboard where it is: a window made out of
    // sight and moved into place was left where Windows puts new windows instead.
    if !shown_without_activating(&window) {
        let _ = window.show();
    }
    balloons.fitted.store(true, Ordering::SeqCst);
    *lock(&balloons.since) = Some(Instant::now());
}

/// The pointer is on it or has left it: its time stands still while the pointer is there.
#[tauri::command(rename_all = "snake_case")]
pub fn balloon_hover(app: AppHandle, number: u64, on: bool) {
    let Some(balloons) = app.try_state::<Balloons>() else { return };
    if is_current(&balloons, number) && balloons.fitted.load(Ordering::SeqCst) {
        *lock(&balloons.since) = if on { None } else { Some(Instant::now()) };
    }
}

/// A click on it. It goes. The message at start-up opens the quick-paste window (Ditto:
/// `CMainFrame::OnTrayNotification`, a click on the balloon).
#[tauri::command(rename_all = "snake_case")]
pub fn balloon_clicked(app: AppHandle, number: u64) {
    let Some(balloons) = app.try_state::<Balloons>() else { return };
    let opens = lock(&balloons.shown).as_ref().filter(|shown| shown.number == number).map(|shown| shown.opens_window);
    let Some(opens) = opens else { return };
    close(&app);
    if opens {
        popup::show(&app);
    }
}

/// Its close button.
#[tauri::command(rename_all = "snake_case")]
pub fn balloon_close(app: AppHandle, number: u64) {
    if app.try_state::<Balloons>().is_some_and(|balloons| is_current(&balloons, number)) {
        close(&app);
    }
}

/// Show it without making it the active window, where that can be done (Windows).
fn shown_without_activating(window: &WebviewWindow) -> bool {
    #[cfg(windows)]
    {
        // SAFETY: the HWND of a window of ours that is open.
        window.hwnd().is_ok_and(|hwnd| unsafe { ditto_platform::show::without_activating(hwnd.0 as usize) })
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        false
    }
}

/// Where the pointer is on the window, from its upper left corner in pixels of the screen, if it is on it.
fn pointer_on(window: &WebviewWindow) -> Option<(f64, f64)> {
    let cursor = window.cursor_position().ok()?;
    let at = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    let (x, y) = (cursor.x - f64::from(at.x), cursor.y - f64::from(at.y));
    (x >= 0.0 && y >= 0.0 && x < f64::from(size.width) && y < f64::from(size.height)).then_some((x, y))
}

/// Where the tray icon is, in pixels of the screen. Not known on Linux, nor for an icon that is hidden.
fn tray_icon(app: &AppHandle) -> Option<Area> {
    let rect = app.tray_by_id(crate::tray::TRAY_ID)?.rect().ok().flatten()?;
    // Pixels of the screen already: the scale is not used.
    let (position, size) = (rect.position.to_physical::<f64>(1.0), rect.size.to_physical::<f64>(1.0));
    (size.width > 0.0 && size.height > 0.0).then_some(Area { x: position.x, y: position.y, w: size.width, h: size.height })
}

/// Where a window of `size` goes, in pixels of the screen. Beside the tray icon, as Ditto's balloon points
/// at it: above a taskbar at the bottom, below a menu bar or a panel at the top, beside one at either side.
/// Without an icon, in the right corner of the work area: at the top if a panel is there, otherwise at the
/// bottom.
fn place(icon: Option<Area>, screen: Area, work: Area, size: (f64, f64), margin: f64) -> (f64, f64) {
    let (w, h) = size;
    let (left, top) = (work.x + margin, work.y + margin);
    let (right, bottom) = (work.x + work.w - w - margin, work.y + work.h - h - margin);
    let (x, y) = match icon {
        Some(icon) => {
            let (x, y) = (icon.x + icon.w / 2.0, icon.y + icon.h / 2.0);
            if x < work.x {
                (left, y - h / 2.0)
            } else if x > work.x + work.w {
                (right, y - h / 2.0)
            } else if y > work.y + work.h / 2.0 {
                (x - w / 2.0, bottom)
            } else {
                (x - w / 2.0, top)
            }
        }
        None if work.y > screen.y => (right, top),
        None => (right, bottom),
    };
    // On the screen; at its left or top edge when it is larger than that.
    let within = |value: f64, low: f64, high: f64| if high < low { low } else { value.clamp(low, high) };
    (within(x, left, right), within(y, top, bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area { x, y, w, h }
    }

    #[test]
    fn it_goes_beside_the_tray_icon() {
        let size = (360.0, 80.0);
        // Windows: the taskbar at the bottom, the icon near the right. Above the taskbar, over the icon,
        // and kept on the screen.
        let screen = area(0.0, 0.0, 1920.0, 1080.0);
        let work = area(0.0, 0.0, 1920.0, 1032.0);
        assert_eq!(place(Some(area(1700.0, 1040.0, 24.0, 32.0)), screen, work, size, 12.0), (1532.0, 940.0));
        assert_eq!(place(Some(area(1880.0, 1040.0, 24.0, 32.0)), screen, work, size, 12.0), (1548.0, 940.0));
        // macOS: the menu bar at the top. Below it.
        let mac = area(0.0, 0.0, 3024.0, 1964.0);
        let below_bar = area(0.0, 74.0, 3024.0, 1890.0);
        assert_eq!(place(Some(area(2400.0, 0.0, 44.0, 74.0)), mac, below_bar, (720.0, 160.0), 24.0), (2062.0, 98.0));
        // A taskbar at the left or the right: beside it, at the height of the icon.
        let at_left = area(62.0, 0.0, 1858.0, 1080.0);
        assert_eq!(place(Some(area(20.0, 900.0, 24.0, 24.0)), screen, at_left, size, 12.0), (74.0, 872.0));
        let at_right = area(0.0, 0.0, 1858.0, 1080.0);
        assert_eq!(place(Some(area(1876.0, 1050.0, 24.0, 24.0)), screen, at_right, size, 12.0), (1486.0, 988.0));
        // A screen on the left of the main one.
        let other = area(-1920.0, 0.0, 1920.0, 1080.0);
        assert_eq!(place(Some(area(-400.0, 1040.0, 24.0, 32.0)), other, area(-1920.0, 0.0, 1920.0, 1032.0), size, 12.0), (-568.0, 940.0));
    }

    #[test]
    fn without_the_icon_it_goes_into_the_corner_of_the_panel() {
        let size = (360.0, 80.0);
        let screen = area(0.0, 0.0, 1920.0, 1080.0);
        // A panel at the top (GNOME): the top right corner.
        assert_eq!(place(None, screen, area(0.0, 32.0, 1920.0, 1048.0), size, 12.0), (1548.0, 44.0));
        // At the bottom (KDE, Windows) or none at all: the bottom right corner.
        assert_eq!(place(None, screen, area(0.0, 0.0, 1920.0, 1036.0), size, 12.0), (1548.0, 944.0));
        assert_eq!(place(None, screen, screen, size, 12.0), (1548.0, 988.0));
        // Larger than the screen: at its top left, inside the margin.
        assert_eq!(place(None, screen, area(0.0, 0.0, 300.0, 60.0), size, 12.0), (12.0, 12.0));
    }
}
