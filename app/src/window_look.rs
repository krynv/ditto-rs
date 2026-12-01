//! The quick-paste window as a window: how far it is seen through, whether it is on top and in the
//! taskbar, where it opens, rolling it up to its caption, and the theme files (Ditto: `CWndEx`,
//! `CDittoWindow`, `CQuickPaste::ShowQPasteWnd` and what `CQPasteWnd` does when it is left).
//!
//! The options are in `ditto_core::window_look`, the colours and the page in `ui/window_look.js`.
//! popup.rs opens and hides the window and calls in here.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ditto_core::settings::{PopupPosition, Settings};
use ditto_core::theme_file::{self, Theme, ThemeInfo};
use ditto_core::window_look::{self as look, CaptionSide, Rect, Spot};
use ditto_platform::focus::{self, ForeignWindow};
use ditto_platform::{caret, opacity};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Listener, LogicalPosition, LogicalSize, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

use crate::popup::{self, POPUP};
use crate::state::{EVENT_SETTINGS_CHANGED, state};

/// The window has been rolled up, or is as it was again.
const EVENT_ROLLED: &str = "window-rolled";
/// A clip would be pasted into another program now.
const EVENT_TARGET: &str = "popup-target";
/// The options show what a theme looks like.
const EVENT_THEME_PREVIEW: &str = "theme-preview";

/// The folder in the data folder that theme files are put in (Ditto: `PATH_THEMES`).
const THEMES: &str = "Themes";
/// How often the mouse is looked at while the window is rolled up.
const MOUSE_INTERVAL: Duration = Duration::from_millis(100);

/// What the window was told to be. It is told again if that changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Applied {
    opacity: u8,
    on_top: bool,
    in_taskbar: bool,
}

impl Applied {
    /// As popup.rs makes the window.
    const NEW: Applied = Applied { opacity: u8::MAX, on_top: true, in_taskbar: false };

    fn wanted(settings: &Settings) -> Applied {
        Applied {
            opacity: settings.window.opacity(),
            // One that stays open without being kept open is a window like any other.
            on_top: settings.keep_open_on_blur || !settings.window.stay_on_deactivate,
            // There is no taskbar on a Mac.
            in_taskbar: settings.window.show_in_taskbar && cfg!(not(target_os = "macos")),
        }
    }
}

/// The window as it was before it was rolled up.
#[derive(Debug, Clone, Copy)]
pub struct Rolled {
    full: Rect,
    /// Its place in pixels, and its size in logical pixels.
    pub position: (i32, i32),
    pub size: (f64, f64),
    side: CaptionSide,
    thickness: f64,
    since: Instant,
}

pub struct WindowLook {
    applied: Mutex<Applied>,
    rolled: Mutex<Option<Rolled>>,
    /// Another number for every time it is shown, hidden, rolled up or opened again: what watches
    /// the mouse knows by that that it is not asked for any more.
    turn: AtomicU64,
    /// The same for what watches the program that has the keyboard.
    tracking: AtomicU64,
    /// It has been open before.
    opened: AtomicBool,
    /// It is in the taskbar instead of being hidden.
    minimized: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn the_look(app: &AppHandle) -> tauri::State<'_, WindowLook> {
    app.state::<WindowLook>()
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(POPUP)
}

/// Call before the window is made.
pub fn init(app: &AppHandle) {
    app.manage(WindowLook {
        applied: Mutex::new(Applied::NEW),
        rolled: Mutex::new(None),
        turn: AtomicU64::new(0),
        tracking: AtomicU64::new(0),
        opened: AtomicBool::new(false),
        minimized: AtomicBool::new(false),
    });
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| {
        let Some(window) = window(&handle) else { return };
        let settings = state(&handle).settings();
        // Its caption is on another side now, or of another size.
        let rolled = *lock(&the_look(&handle).rolled);
        if rolled.is_some_and(|r| r.side != settings.window.caption || r.thickness != caption_thickness(&handle, &settings)) {
            unroll(&handle, false);
        }
        apply(&window, &settings);
        track_target(&handle);
    });
}

fn native(window: &WebviewWindow) -> Option<usize> {
    #[cfg(target_os = "macos")]
    return window.ns_window().ok().map(|w| w as usize);
    #[cfg(windows)]
    return window.hwnd().ok().map(|w| w.0 as usize);
    #[cfg(target_os = "linux")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(handle) => usize::try_from(handle.window).ok(),
            RawWindowHandle::Xcb(handle) => usize::try_from(handle.window.get()).ok(),
            // Wayland windows cannot be seen through.
            _ => None,
        }
    }
}

/// Tell the window what the options say about it.
pub fn apply(window: &WebviewWindow, settings: &Settings) {
    tell(window, settings, window.is_visible().unwrap_or(false));
}

fn tell(window: &WebviewWindow, settings: &Settings, visible: bool) {
    let mut wanted = Applied::wanted(settings);
    // One that is hidden has no place in the taskbar. It gets it when it is shown.
    wanted.in_taskbar &= visible;
    let before = std::mem::replace(&mut *lock(&the_look(window.app_handle()).applied), wanted);
    if before.on_top != wanted.on_top {
        let _ = window.set_always_on_top(wanted.on_top);
    }
    if before.in_taskbar != wanted.in_taskbar {
        let _ = window.set_skip_taskbar(!wanted.in_taskbar);
    }
    // After the others and every time: on Windows it is lost when the window is shown, for one.
    if (before.opacity, wanted.opacity) == (u8::MAX, u8::MAX) {
        return;
    }
    let Some(handle) = native(window) else { return };
    let told = window.run_on_main_thread(move || {
        // SAFETY: the window is never closed, only hidden, and this is the main thread.
        if !unsafe { opacity::set(handle, wanted.opacity) } {
            log::debug!("the window cannot be seen through on this system");
        }
    });
    if let Err(e) = told {
        log::warn!("could not change how far the window is seen through: {e}");
    }
}

/// "Keep Window Open" was switched on or off, of which nobody else is told.
pub fn keep_open_changed(app: &AppHandle) {
    if let Some(window) = window(app) {
        apply(&window, &state(app).settings());
        track_target(app);
    }
}

/// Whether the window can be seen. One that is in the taskbar cannot.
pub fn is_shown(window: &WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false) && !the_look(window.app_handle()).minimized.load(Ordering::SeqCst)
}

/// It has been shown.
pub fn shown(app: &AppHandle) {
    let look = the_look(app);
    look.opened.store(true, Ordering::SeqCst);
    look.turn.fetch_add(1, Ordering::SeqCst);
    if let Some(window) = window(app) {
        tell(&window, &state(app).settings(), true);
    }
    track_target(app);
}

/// Take it off the screen (Ditto: the end of `HideQPasteWindow`).
pub fn hide(app: &AppHandle, window: &WebviewWindow, settings: &Settings) {
    let look = the_look(app);
    look.turn.fetch_add(1, Ordering::SeqCst);
    if Applied::wanted(settings).in_taskbar && !settings.window.hide_taskbar_icon_on_close {
        look.minimized.store(true, Ordering::SeqCst);
        let _ = window.minimize();
        return;
    }
    let _ = window.hide();
    if std::mem::take(&mut lock(&look.applied).in_taskbar) {
        let _ = window.set_skip_taskbar(true);
    }
}

/// Show it again as it was, where it was: it only went out of the way.
pub fn bring_back(app: &AppHandle, window: &WebviewWindow) {
    if the_look(app).minimized.swap(false, Ordering::SeqCst) {
        let _ = window.unminimize();
    }
    let _ = window.show();
    shown(app);
}

/// It has got the keyboard. If it was in the taskbar it has been opened from there, which its page
/// is to know: the answer is whether that is so.
pub fn came_from_taskbar(app: &AppHandle) -> bool {
    let was_there = the_look(app).minimized.swap(false, Ordering::SeqCst);
    if was_there {
        shown(app);
    }
    was_there
}

/// Whether the window is one that is not hidden when another program gets the keyboard.
fn stays(settings: &Settings) -> bool {
    settings.keep_open_on_blur || settings.window.stay_on_deactivate
}

/// The window has lost the keyboard (Ditto: `CQPasteWnd::OnActivate`). Whether it stays.
pub fn left(app: &AppHandle) -> bool {
    let settings = state(app).settings();
    if stays(&settings) && settings.window.auto_roll_up {
        roll_up(app);
    }
    stays(&settings)
}

/// A clip has been pasted out of the window (Ditto: `CQPasteWnd::OpenID`). One that stays gives the
/// keyboard back as well, whether the paste keystroke is sent or not.
pub fn pasted(app: &AppHandle) {
    if !left(app) {
        popup::hide(app);
        return;
    }
    let target = state(app).lock_previous_window().clone();
    let given_back = app.run_on_main_thread(move || {
        let activated = target.as_ref().is_some_and(focus::activate);
        log::debug!("gave focus back to {:?}, the window stays: {activated}", target.as_ref().map(|t| &t.app_name));
    });
    if let Err(e) = given_back {
        log::warn!("could not restore focus: {e}");
    }
}

/// Two clips are being compared (Ditto: `CQPasteWnd::DoClipCompare`). The window goes out of the
/// way, even one that stays when something else gets the keyboard, unless it is kept open.
pub fn comparing(app: &AppHandle) {
    let settings = state(app).settings();
    if !settings.keep_open_on_blur {
        popup::hide(app);
    } else if settings.window.auto_roll_up {
        roll_up(app);
    }
}

// ---- places on the screen ---------------------------------------------------------------------

/// How many pixels make one of the units that places are counted in here, on a screen of that
/// scale. They are pixels, except on a Mac: there the screens are next to one another in points,
/// whatever pixels each of them has.
fn unit(scale: f64) -> f64 {
    if cfg!(target_os = "macos") { scale } else { 1.0 }
}

fn in_units(pixels: impl Into<f64>, scale: f64) -> i32 {
    (pixels.into() / unit(scale)).round() as i32
}

/// Where the window is, which has no frame.
fn rect_of(window: &WebviewWindow) -> Option<Rect> {
    let (position, size, scale) = (window.outer_position().ok()?, window.inner_size().ok()?, window.scale_factor().ok()?);
    let n = |pixels: f64| in_units(pixels, scale);
    Some(Rect::new(n(position.x.into()), n(position.y.into()), n(size.width.into()), n(size.height.into())))
}

fn move_to(window: &WebviewWindow, (x, y): (i32, i32)) {
    let _ = if cfg!(target_os = "macos") { window.set_position(LogicalPosition::new(x, y)) } else { window.set_position(PhysicalPosition::new(x, y)) };
}

fn put(window: &WebviewWindow, rect: Rect) {
    let (w, h) = (rect.w.max(1) as u32, rect.h.max(1) as u32);
    let _ = if cfg!(target_os = "macos") { window.set_size(LogicalSize::new(w, h)) } else { window.set_size(PhysicalSize::new(w, h)) };
    move_to(window, (rect.x, rect.y));
}

/// Where the mouse is.
fn cursor(app: &AppHandle) -> Option<(i32, i32)> {
    let point = app.cursor_position().ok()?;
    // It is told in pixels of the main screen, wherever it is.
    let scale = app.primary_monitor().ok().flatten().map_or(1.0, |m| m.scale_factor());
    Some((in_units(point.x, scale), in_units(point.y, scale)))
}

/// A screen, and what of it there is without the taskbar and the like.
struct Screen {
    monitor: Monitor,
    area: Rect,
}

fn screens(app: &AppHandle) -> Vec<Screen> {
    let area = |m: &Monitor| {
        let work = m.work_area();
        let n = |pixels: f64| in_units(pixels, m.scale_factor());
        Rect::new(n(work.position.x.into()), n(work.position.y.into()), n(work.size.width.into()), n(work.size.height.into()))
    };
    app.available_monitors().unwrap_or_default().into_iter().map(|monitor| Screen { area: area(&monitor), monitor }).collect()
}

fn areas(screens: &[Screen]) -> Vec<Rect> {
    screens.iter().map(|s| s.area).collect()
}

// ---- rolled up --------------------------------------------------------------------------------

/// How thick the caption is with its border, in logical pixels.
fn caption_thickness(app: &AppHandle, settings: &Settings) -> f64 {
    let theme = (!settings.window.theme.is_empty()).then(|| theme_file::load(&themes_dir(app), &settings.window.theme)).flatten();
    let size = theme.map_or(look::CAPTION_SIZE, |theme| theme.caption_size);
    f64::from(size + 2 * look::BORDER) * popup::zoom_factor(settings)
}

/// Roll the window up to its caption (Ditto: `MinMaxWindow(FORCE_MIN)`). Whether it was done.
pub fn roll_up(app: &AppHandle) -> bool {
    let Some(window) = window(app).filter(is_shown) else { return false };
    let settings = state(app).settings();
    let (Some(full), Ok(position), Some(size)) = (rect_of(&window), window.outer_position(), popup::logical_inner_size(&window)) else { return false };
    let Ok(scale) = window.scale_factor() else { return false };
    let look = the_look(app);
    let side = settings.window.caption;
    let thickness = caption_thickness(app, &settings);
    {
        let mut rolled = lock(&look.rolled);
        if rolled.is_some() {
            return false;
        }
        *rolled = Some(Rolled { full, position: (position.x, position.y), size, side, thickness, since: Instant::now() });
    }
    // Its page is told first, so that nothing but the caption is there to be squeezed.
    let _ = app.emit_to(POPUP, EVENT_ROLLED, true);
    let min = match side {
        CaptionSide::Top | CaptionSide::Bottom => LogicalSize::new(60.0, thickness),
        CaptionSide::Left | CaptionSide::Right => LogicalSize::new(thickness, 60.0),
    };
    let _ = window.set_min_size(Some(min));
    put(&window, side.rolled_up(full, in_units(thickness * scale, scale)));
    watch_mouse(app, look.turn.fetch_add(1, Ordering::SeqCst) + 1);
    true
}

/// Open it again where it is (Ditto: `MinMaxWindow(FORCE_MAX)`). If it was rolled up, the size that
/// it has again, in logical pixels.
pub fn unroll(app: &AppHandle, focus: bool) -> Option<(f64, f64)> {
    let window = window(app)?;
    let rolled = take_rolled(app)?;
    let rect = rect_of(&window).map_or(rolled.full, |now| rolled.side.unrolled(now, rolled.full));
    restore(&window, rolled, rect);
    track_target(app);
    if focus {
        let _ = window.set_focus();
    }
    Some(rolled.size)
}

/// It is not rolled up any more as far as anybody else is concerned. Whoever takes it puts it back.
pub fn take_rolled(app: &AppHandle) -> Option<Rolled> {
    let look = the_look(app);
    let rolled = lock(&look.rolled).take();
    if rolled.is_some() {
        look.turn.fetch_add(1, Ordering::SeqCst);
    }
    rolled
}

/// As it was before it was rolled up, where it was then. For a window that has been hidden.
pub fn restore_hidden(window: &WebviewWindow, rolled: Rolled) {
    restore(window, rolled, rolled.full);
}

fn restore(window: &WebviewWindow, rolled: Rolled, rect: Rect) {
    let app = window.app_handle();
    let settings = state(app).settings();
    let min = popup::min_size(&settings, window.current_monitor().ok().flatten().as_ref());
    put(window, rect);
    // Afterwards: until then it is smaller than that.
    let _ = window.set_min_size(Some(LogicalSize::new(min.0.min(rolled.size.0), min.1.min(rolled.size.1))));
    let _ = app.emit_to(POPUP, EVENT_ROLLED, false);
}

/// While the window is rolled up, moving the mouse over it opens it again after a moment (Ditto:
/// `CWndEx::OnNcMouseMove`). A web view is told of the mouse only while its window has the keyboard
/// on some systems, so the mouse is looked at from here.
fn watch_mouse(app: &AppHandle, turn: u64) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut last = None;
        loop {
            std::thread::sleep(MOUSE_INTERVAL);
            let still = || the_look(&app).turn.load(Ordering::SeqCst) == turn;
            let since = lock(&the_look(&app).rolled).map(|rolled| rolled.since);
            let (true, Some(since), Some(window)) = (still(), since, window(&app)) else { return };
            let over = || cursor(&app).filter(|&point| rect_of(&window).is_some_and(|rect| rect.contains(point)));
            let Some(point) = over() else {
                last = None;
                continue;
            };
            // One that only happens to be there does not open it.
            let moved = last.replace(point).is_some_and(|before| before != point);
            if moved && since.elapsed() >= Duration::from_millis(look::EXPAND_AFTER_MS) {
                std::thread::sleep(Duration::from_millis(look::EXPAND_DELAY_MS));
                if still() && over().is_some() {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || _ = unroll(&handle, true));
                    return;
                }
            }
        }
    });
}

/// The caption's button, a double click on it or Esc. `up` is whether it is to be rolled up; nothing
/// is the other way from how it is. `leave`: the program that was in front gets the keyboard back.
/// The answer is whether it is rolled up now.
#[tauri::command(rename_all = "snake_case")]
pub fn roll_window(app: AppHandle, up: Option<bool>, leave: bool) -> bool {
    let is_up = || lock(&the_look(&app).rolled).is_some();
    if up.unwrap_or(!is_up()) {
        roll_up(&app);
        if leave {
            if let Some(target) = state(&app).lock_previous_window().clone() {
                focus::activate(&target);
            }
        }
    } else {
        unroll(&app, true);
    }
    is_up()
}

// ---- the program a clip would be pasted into --------------------------------------------------

/// A window that stays open follows the program that has the keyboard, so that a clip goes into the
/// one that was used last (Ditto: `ACTIVE_WINDOW_TIMER`, `ExternalWindowTracker::TrackActiveWnd`).
fn track_target(app: &AppHandle) {
    // Whoever did it until now need not any more.
    let mine = the_look(app).tracking.fetch_add(1, Ordering::SeqCst) + 1;
    let asked_for = |app: &AppHandle| stays(&state(app).settings()) && window(app).is_some_and(|w| is_shown(&w));
    if !asked_for(app) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(look::TARGET_INTERVAL_MS));
            if the_look(&app).tracking.load(Ordering::SeqCst) != mine || !asked_for(&app) {
                return;
            }
            let Some(target) = focus::foreground_window().filter(|w| !w.is_own_process()) else { continue };
            let st = state(&app);
            let changed = st.lock_previous_window().as_ref() != Some(&target);
            if changed {
                let name = target.app_name.clone();
                *st.lock_previous_window() = Some(target);
                let _ = app.emit_to(POPUP, EVENT_TARGET, name);
            }
        }
    });
}

// ---- where it opens ---------------------------------------------------------------------------

/// What the window opens at, if these options decide it and not popup.rs alone. `last` is where
/// it was.
fn spot(settings: &Settings, screens: &[Rect], cursor: Option<(i32, i32)>, last: Option<(i32, i32)>, target: Option<&ForeignWindow>) -> Option<Spot> {
    let options = &settings.window;
    if options.at_caret {
        let n = |units: f64| units.round() as i32;
        if let Some((x, y)) = target.and_then(caret::caret) {
            return Some(Spot::Caret((n(x), n(y))));
        }
        // Ditto: over the window that has the keyboard, or in the middle of the screen.
        if let Some(area) = target.and_then(caret::window_area) {
            return Some(Spot::MiddleOf(Rect::new(n(area.x), n(area.y), n(area.w), n(area.h))));
        }
        let on = cursor.map_or(Rect::default(), |(x, y)| Rect::new(x, y, 1, 1));
        return look::screen_of(on, screens).map(|i| Spot::MiddleOf(screens[i]));
    }
    match settings.popup_position {
        PopupPosition::AtCursor if options.centre_below || !options.ensure_visible => cursor.map(Spot::Cursor),
        PopupPosition::AtPreviousPosition => last.map(Spot::Corner),
        _ => None,
    }
}

/// Place the window as the options here say (Ditto: `CQuickPaste::ShowQPasteWnd`). False: they say
/// nothing about it, and popup.rs does as it always has.
pub fn position(app: &AppHandle, window: &WebviewWindow, settings: &Settings) -> bool {
    let screens = screens(app);
    let target = state(app).lock_previous_window().clone();
    let scale = window.scale_factor().unwrap_or(1.0);
    let last = settings.last_position.map(|(x, y)| (in_units(x, scale), in_units(y, scale)));
    let Some(spot) = spot(settings, &areas(&screens), cursor(app), last, target.as_ref()) else { return false };
    let point = spot.point();
    let Some(screen) = look::screen_of(Rect::new(point.0, point.1, 1, 1), &areas(&screens)).map(|i| &screens[i]) else { return false };
    let size = popup::size_popup(window, settings, Some(&screen.monitor));
    let scale = screen.monitor.scale_factor();
    let (w, h) = (in_units(size.0 * scale, scale), in_units(size.1 * scale, scale));
    let (x, y) = spot.corner((w, h), settings.window.centre_below);
    let rect = into_view(settings, &screens, Rect::new(x, y, w, h));
    move_to(window, (rect.x, rect.y));
    true
}

/// "Ensure entire window is visible".
fn into_view(settings: &Settings, screens: &[Screen], rect: Rect) -> Rect {
    match look::screen_of(rect, &areas(screens)) {
        Some(i) if settings.window.ensure_visible => look::bring_into_view(rect, screens[i].area),
        _ => rect,
    }
}

/// Whether the window is to be placed, which is about to be shown or brought to the front (Ditto:
/// the beginning of `ShowQPasteWnd`). One that is kept open comes back where it was. `visible`: it
/// can be seen already, and then only one that stays although it is not kept open is moved.
pub fn opens_anew(app: &AppHandle, window: &WebviewWindow, settings: &Settings, visible: bool) -> bool {
    // It does not come out of the taskbar by itself.
    the_look(app).minimized.store(false, Ordering::SeqCst);
    if visible {
        return settings.window.stay_on_deactivate && !settings.keep_open_on_blur && !state(app).editing.load(Ordering::SeqCst);
    }
    if !settings.keep_open_on_blur || !the_look(app).opened.load(Ordering::SeqCst) {
        return true;
    }
    // Its screen may be gone.
    let Some(rect) = rect_of(window) else { return true };
    let moved = into_view(settings, &screens(app), rect);
    if moved != rect {
        move_to(window, (moved.x, moved.y));
    }
    false
}

// ---- themes -----------------------------------------------------------------------------------

fn themes_dir(app: &AppHandle) -> PathBuf {
    state(app).paths.data_dir.join(THEMES)
}

/// What the options offer.
#[derive(Debug, Serialize)]
pub struct Themes {
    themes: Vec<ThemeInfo>,
    /// Where one's own go.
    folder: String,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn window_themes(app: AppHandle) -> Themes {
    let folder = themes_dir(&app);
    Themes { themes: theme_file::list(&folder), folder: folder.display().to_string() }
}

/// A theme as the page draws it.
#[derive(Debug, Serialize)]
pub struct ThemeView {
    #[serde(flatten)]
    theme: Theme,
    dark: bool,
}

/// The theme of that name, as its file is now.
#[tauri::command(async, rename_all = "snake_case")]
pub fn window_theme(app: AppHandle, name: String) -> Option<ThemeView> {
    let theme = theme_file::load(&themes_dir(&app), &name)?;
    Some(ThemeView { dark: theme.is_dark(), theme })
}

/// Show a theme that has not been saved, until the window is opened the next time (Ditto: the
/// "Preview" button, and choosing one while the window can be seen). `show`: open the window for it.
#[tauri::command(rename_all = "snake_case")]
pub fn preview_theme(app: AppHandle, name: String, show: bool) {
    if show {
        popup::show(&app);
    }
    let _ = app.emit_to(POPUP, EVENT_THEME_PREVIEW, name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_what_it_was_made_as_unless_an_option_says_otherwise() {
        let mut settings = Settings::default();
        assert_eq!(Applied::wanted(&settings), Applied::NEW);
        settings.window.transparency = true;
        assert_eq!(Applied::wanted(&settings), Applied { opacity: 220, ..Applied::NEW });
        settings.window.transparency = false;
        // Kept open: on top of the others, as it has always been.
        settings.keep_open_on_blur = true;
        assert_eq!(Applied::wanted(&settings), Applied::NEW);
        settings.window.stay_on_deactivate = true;
        assert_eq!(Applied::wanted(&settings), Applied::NEW);
        settings.keep_open_on_blur = false;
        assert_eq!(Applied::wanted(&settings), Applied { on_top: false, ..Applied::NEW });
        settings.window = Default::default();
        settings.window.show_in_taskbar = true;
        assert_eq!(Applied::wanted(&settings).in_taskbar, !cfg!(target_os = "macos"));
    }

    #[test]
    fn where_the_window_opens_is_popups_business_unless_an_option_says_otherwise() {
        let screen = Rect::new(0, 25, 1512, 900);
        let spot = |settings: &Settings| spot(settings, &[screen], Some((300, 200)), settings.last_position, None);
        let mut settings = Settings::default();
        assert_eq!(spot(&settings), None);
        settings.popup_position = PopupPosition::CenterOfScreen;
        assert_eq!(spot(&settings), None);
        settings.window.ensure_visible = false;
        assert_eq!(spot(&settings), None);
        settings.popup_position = PopupPosition::AtCursor;
        assert_eq!(spot(&settings), Some(Spot::Cursor((300, 200))));
        settings.window = Default::default();
        settings.window.centre_below = true;
        assert_eq!(spot(&settings), Some(Spot::Cursor((300, 200))));
        settings.popup_position = PopupPosition::AtPreviousPosition;
        assert_eq!(spot(&settings), None, "it has never been open");
        settings.last_position = Some((-1200, 40));
        assert_eq!(spot(&settings), Some(Spot::Corner((-1200, 40))));
        // At the caret goes before all of them. Nothing has the keyboard: the middle of the screen.
        settings.window.at_caret = true;
        assert_eq!(spot(&settings), Some(Spot::MiddleOf(screen)));
    }

    #[test]
    fn the_page_gets_a_theme_with_what_it_needs_to_know() {
        let theme = theme_file::load(std::path::Path::new("/nowhere"), "Nord").unwrap();
        let json = serde_json::to_value(ThemeView { dark: theme.is_dark(), theme }).unwrap();
        assert_eq!((json["dark"].as_bool(), json["odd_rows_bg"].as_str(), json["caption_size"].as_i64()), (Some(true), Some("#313742"), Some(18)));
    }
}
