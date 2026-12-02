//! The description window (F3; Ditto: `CToolTipEx`): a window of its own beside the quick-paste
//! window, which shows all of the selected clip. What it shows is `ui/viewer.js`; here it is opened,
//! placed, sized and closed.
//!
//! It belongs to the quick-paste window. The keyboard stays there when it opens, the two do not
//! lose the focus to each other, and it closes with it unless it is "Always on top". A window that
//! cannot be opened is no loss: the quick-paste window then shows the clip over its list, as it
//! does where there are no windows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use ditto_core::rich::Rich;
use ditto_core::viewer::{Area, DESCRIPTION_MIN, cut_to_screen, kept_on_screen, size_for};
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Listener, LogicalSize, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WindowEvent,
};

use crate::popup::{self, POPUP};
use crate::state::{EVENT_SETTINGS_CHANGED, state};

pub const WINDOW: &str = "viewer";
/// To its page: what it is to show ([`Shown`]).
const EVENT_SHOW: &str = "viewer-show";
/// To its page: the next place that is searched for.
const EVENT_FIND: &str = "viewer-find";
/// To the quick-paste window: it has been closed.
const EVENT_CLOSED: &str = "viewer-closed";
/// To the quick-paste window: a key that was pressed in it, or what was done with its buttons.
const EVENT_ASKED: &str = "viewer-asked";

/// How long after one of the two windows has lost the focus it is looked where that has gone: it
/// leaves the one before it gets to the other.
const FOCUS_WAIT: Duration = Duration::from_millis(120);

type CmdResult<T> = Result<T, String>;

/// What the window shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    id: i64,
    /// What is searched for, which it marks.
    search: String,
    /// "Always on top": it stays when the quick-paste window goes (Ditto: `m_showPersistant`).
    on_top: bool,
}

/// Managed by Tauri.
#[derive(Default)]
pub struct Viewer {
    shown: Mutex<Option<Shown>>,
    /// Held while the window is opened, so that two keys pressed at once do not both open it.
    opening: Mutex<()>,
    /// It has been closed and is not gone yet.
    going: AtomicBool,
    /// It is being looked where the focus has gone.
    looking: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(WINDOW)
}

pub fn init(app: &AppHandle) {
    app.manage(Viewer::default());
    // "Interface size" zooms every window.
    let handle = app.clone();
    app.listen(EVENT_SETTINGS_CHANGED, move |_| {
        if let Some(window) = window(&handle) {
            popup::apply_zoom(&window, popup::zoom_factor(&state(&handle).settings()));
        }
    });
}

// ---- where it opens -----------------------------------------------------------------------------

/// Where it is to open, as the quick-paste window knows it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Place {
    /// The lower left corner of the clip's row, in the page.
    left: f64,
    bottom: f64,
    /// How large what it shows is, and whether that is a picture.
    width: f64,
    height: f64,
    picture: bool,
}

fn area_of(monitor: &Monitor) -> Area {
    let area = monitor.work_area();
    Area { x: area.position.x.into(), y: area.position.y.into(), w: area.size.width.into(), h: area.size.height.into() }
}

/// The part of the screen it takes, in pixels. `scale` is how many of them one of the page's is.
fn place(settings: &ditto_core::viewer::ViewerSettings, at: (f64, f64), content: &Place, scale: f64, screen: Area) -> Area {
    let scaled = |(w, h): (f64, f64)| (w * scale, h * scale);
    if settings.size_to_content {
        cut_to_screen(at, scaled(size_for((content.width, content.height), content.picture)), scaled(DESCRIPTION_MIN), screen)
    } else {
        kept_on_screen(at, scaled((settings.size.0.into(), settings.size.1.into())), screen)
    }
}

fn monitor_at(app: &AppHandle, point: (f64, f64)) -> Option<Monitor> {
    let popup = app.get_webview_window(POPUP)?;
    let at_point = popup.monitor_from_point(point.0, point.1).ok().flatten();
    at_point.or_else(|| popup.current_monitor().ok().flatten()).or_else(|| popup.primary_monitor().ok().flatten())
}

/// The lower left corner of the clip's row on the screen (Ditto: `CQListCtrl::ShowFullDescription`).
fn row_on_screen(app: &AppHandle, content: &Place) -> (f64, f64) {
    let Some(popup) = app.get_webview_window(POPUP) else { return (100.0, 100.0) };
    let scale = popup.scale_factor().unwrap_or(1.0) * popup::zoom_factor(&state(app).settings());
    let corner = popup.inner_position().map_or((100.0, 100.0), |p| (f64::from(p.x), f64::from(p.y)));
    (corner.0 + content.left * scale, corner.1 + content.bottom * scale)
}

fn put(window: &WebviewWindow, area: Area) {
    let (x, y) = (area.x.round() as i32, area.y.round() as i32);
    let (w, h) = (area.w.round() as u32, area.h.round() as u32);
    if window.inner_size().is_ok_and(|s| s.width.abs_diff(w) > 1 || s.height.abs_diff(h) > 1) {
        let _ = window.set_size(PhysicalSize::new(w, h));
    }
    if window.outer_position().is_ok_and(|p| p.x.abs_diff(x) > 1 || p.y.abs_diff(y) > 1) {
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

fn open(app: &AppHandle, content: &Place) -> CmdResult<()> {
    let settings = state(app).settings();
    let zoom = popup::zoom_factor(&settings);
    let remembered = settings.viewer.position.filter(|_| settings.viewer.remember_position).map(|(x, y)| (f64::from(x), f64::from(y)));
    let at = remembered.unwrap_or_else(|| row_on_screen(app, content));
    let monitor = monitor_at(app, at).ok_or("no screen")?;
    let scale = monitor.scale_factor();
    let area = place(&settings.viewer, at, content, scale * zoom, area_of(&monitor));
    let built = crate::web_view::window(app, WINDOW, WebviewUrl::App("viewer.html".into()))
        .title("Ditto-RS")
        .position(area.x / scale, area.y / scale)
        .inner_size(area.w / scale, area.h / scale)
        .decorations(false)
        .resizable(true)
        .maximizable(false)
        .skip_taskbar(true)
        .shadow(true)
        .visible_on_all_workspaces(true)
        // The quick-paste window is on top of all others, and this one is beside it.
        .always_on_top(true)
        // The keyboard stays in the list, and the first click counts.
        .focused(false)
        .accept_first_mouse(true)
        .build()
        .map_err(|e| e.to_string())?;
    popup::apply_zoom(&built, zoom);
    crate::snapping::attach(&built);
    let _ = built.set_min_size(Some(LogicalSize::new(120.0 * zoom, 80.0 * zoom)));
    put(&built, area);
    let handle = app.clone();
    built.on_window_event(move |event| match event {
        WindowEvent::Focused(false) => look_where_the_focus_is(&handle),
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            hide(&handle, true);
        }
        WindowEvent::Destroyed => handle.state::<Viewer>().going.store(false, Ordering::SeqCst),
        _ => {}
    });
    Ok(())
}

/// Wait for a window that has just been closed to be gone: there can be only one of its name.
fn wait_until_gone(app: &AppHandle) {
    for _ in 0..100 {
        if !app.state::<Viewer>().going.load(Ordering::SeqCst) || window(app).is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ---- what it is told ----------------------------------------------------------------------------

/// Show a clip. A window that is there already stays where it is, and gets the size of what it shows
/// if it has that (Ditto: `ShowFullDescription` while going from one clip to the next).
///
/// Async, so that it runs off the main thread: creating a window from the main thread can deadlock
/// on Windows.
#[tauri::command(rename_all = "snake_case")]
pub async fn viewer_show(app: AppHandle, id: i64, search: String, at: Place) -> CmdResult<()> {
    show(&app, id, search, &at)
}

fn show(app: &AppHandle, id: i64, search: String, at: &Place) -> CmdResult<()> {
    let viewer = app.state::<Viewer>();
    let _opening = lock(&viewer.opening);
    wait_until_gone(app);
    let shown = {
        let mut now = lock(&viewer.shown);
        let shown = Shown { id, search, on_top: now.as_ref().is_some_and(|s| s.on_top) };
        *now = Some(shown.clone());
        shown
    };
    if let Some(window) = window(app) {
        fit(app, &window, at);
        let _ = app.emit_to(WINDOW, EVENT_SHOW, shown);
        return Ok(());
    }
    if let Err(e) = open(app, at) {
        log::error!("cannot open the description window: {e}");
        *lock(&viewer.shown) = None;
        return Err(e);
    }
    // It may have been closed before it was there.
    if lock(&viewer.shown).is_none() {
        hide(app, false);
    }
    Ok(())
}

/// Its size again, where it is.
fn fit(app: &AppHandle, window: &WebviewWindow, content: &Place) {
    let settings = state(app).settings();
    if !settings.viewer.size_to_content {
        return;
    }
    let (Ok(at), Ok(Some(monitor))) = (window.outer_position(), window.current_monitor()) else { return };
    let scale = monitor.scale_factor() * popup::zoom_factor(&settings);
    put(window, place(&settings.viewer, (at.x.into(), at.y.into()), content, scale, area_of(&monitor)));
}

/// "Size window to content" has been turned on or off.
#[tauri::command(rename_all = "snake_case")]
pub async fn viewer_fit(app: AppHandle, at: Place) {
    if let Some(window) = window(&app) {
        fit(&app, &window, &at);
    }
}

/// What it shows: asked by its page when it is there, and by the quick-paste window when it comes back.
#[tauri::command(rename_all = "snake_case")]
pub fn viewer_shown(app: AppHandle) -> Option<Shown> {
    window(&app)?;
    lock(&app.state::<Viewer>().shown).clone()
}

/// Its RTF as HTML, with nothing in it but what `ditto_core::rich` writes.
#[tauri::command(async, rename_all = "snake_case")]
pub fn viewer_rtf(app: AppHandle, id: i64) -> Option<String> {
    let content = state(&app).store().content(id).ok()?;
    content.rtf().map(|rtf| Rich::from_rtf(rtf).to_html())
}

/// "Always on top" (Ditto: `OnFirstAlwaysontop`). Not remembered: it is for this clip.
#[tauri::command(rename_all = "snake_case")]
pub fn viewer_toggle_on_top(app: AppHandle) -> bool {
    let viewer = app.state::<Viewer>();
    let mut shown = lock(&viewer.shown);
    let Some(shown) = shown.as_mut() else { return false };
    shown.on_top = !shown.on_top;
    let _ = app.emit_to(WINDOW, EVENT_SHOW, shown.clone());
    let _ = app.emit_to(POPUP, EVENT_SHOW, shown.clone());
    shown.on_top
}

/// Something that was asked for in it and that the quick-paste window does: a key, the next clip.
#[tauri::command(rename_all = "snake_case")]
pub fn viewer_ask(app: AppHandle, what: serde_json::Value) {
    // Nothing is pasted from a list that nobody sees.
    if app.get_webview_window(POPUP).is_some_and(|popup| crate::window_look::is_shown(&popup)) {
        let _ = app.emit_to(POPUP, EVENT_ASKED, what);
    }
}

/// F3 again while something is searched for: the next place, or the one before (Ditto: `DoSearch`).
#[tauri::command(rename_all = "snake_case")]
pub fn viewer_find(app: AppHandle, back: bool) {
    let _ = app.emit_to(WINDOW, EVENT_FIND, serde_json::json!({ "back": back }));
}

/// Close it. The window that asks for it knows; the other one is told.
#[tauri::command(rename_all = "snake_case")]
pub fn viewer_hide(window: WebviewWindow) {
    hide(window.app_handle(), window.label() != POPUP);
}

// ---- closing ------------------------------------------------------------------------------------

/// Remember where it is and how large (Ditto: `SaveWindowSize`).
fn remember(app: &AppHandle, window: &WebviewWindow) {
    let st = state(app);
    let zoom = popup::zoom_factor(&st.settings());
    let (Ok(at), Some(size)) = (window.outer_position(), popup::logical_inner_size(window)) else { return };
    let (position, size) = (Some((at.x, at.y)), ((size.0 / zoom).round() as u32, (size.1 / zoom).round() as u32));
    let now = st.settings().viewer;
    if (position, size) != (now.position, now.size) {
        st.update_settings(|s| {
            s.viewer.position = position;
            s.viewer.size = size;
        });
    }
}

fn hide(app: &AppHandle, tell: bool) {
    let viewer = app.state::<Viewer>();
    let was_shown = lock(&viewer.shown).take().is_some();
    if let Some(window) = window(app) {
        let had_focus = window.is_focused().unwrap_or(false);
        if was_shown {
            remember(app, &window);
        }
        viewer.going.store(true, Ordering::SeqCst);
        let _ = window.destroy();
        // The keyboard goes back to the list (Ditto: `GetParent()->SetFocus()`).
        if let Some(popup) = app.get_webview_window(POPUP).filter(|p| had_focus && p.is_visible().unwrap_or(false)) {
            let _ = popup.set_focus();
        }
    }
    if tell && was_shown {
        let _ = app.emit_to(POPUP, EVENT_CLOSED, ());
    }
}

/// The quick-paste window has gone (Ditto: `HidePopup(true)`).
pub fn popup_hidden(app: &AppHandle) {
    let Some(viewer) = app.try_state::<Viewer>() else { return };
    let stays = lock(&viewer.shown).as_ref().is_some_and(|s| s.on_top);
    if !stays {
        hide(app, true);
    }
}

// ---- the focus ----------------------------------------------------------------------------------

pub fn has_the_focus(app: &AppHandle) -> bool {
    window(app).is_some_and(|w| w.is_focused().unwrap_or(false))
}

/// The quick-paste window has lost the focus: whether this one may have got it. If so, it is looked a
/// moment later where the focus has gone, and the two are closed if it is in neither.
pub fn may_have_the_focus(app: &AppHandle) -> bool {
    let there = window(app).is_some();
    if there {
        look_where_the_focus_is(app);
    }
    there
}

fn look_where_the_focus_is(app: &AppHandle) {
    let viewer = app.state::<Viewer>();
    if viewer.looking.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FOCUS_WAIT);
        let handle = app.clone();
        let looked = app.run_on_main_thread(move || {
            handle.state::<Viewer>().looking.store(false, Ordering::SeqCst);
            let focused = |label: &str| handle.get_webview_window(label).is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
            if focused(POPUP) || focused(WINDOW) {
                return;
            }
            // Ditto: `OnToolTipWndInactive`. Kept open, the quick-paste window stays and this one goes.
            if popup::lost_focus(&handle) {
                popup_hidden(&handle);
            }
        });
        if looked.is_err() {
            app.state::<Viewer>().looking.store(false, Ordering::SeqCst);
        }
    });
}

#[cfg(test)]
mod tests {
    use ditto_core::viewer::ViewerSettings;

    use super::*;

    const SCREEN: Area = Area { x: 0.0, y: 50.0, w: 3024.0, h: 1838.0 };

    fn text(width: f64, height: f64) -> Place {
        Place { left: 0.0, bottom: 0.0, width, height, picture: false }
    }

    #[test]
    fn it_has_the_size_of_what_it_shows() {
        let s = ViewerSettings::default();
        // On a screen with two pixels for each of the page's, at 100 % and at 150 %.
        assert_eq!(place(&s, (400.0, 600.0), &text(60.0, 17.0), 2.0, SCREEN), Area { x: 400.0, y: 600.0, w: 1000.0, h: 264.0 });
        assert_eq!(place(&s, (400.0, 600.0), &text(60.0, 17.0), 3.0, SCREEN), Area { x: 400.0, y: 600.0, w: 1500.0, h: 396.0 });
        let picture = Place { picture: true, ..text(960.0, 540.0) };
        assert_eq!(place(&s, (400.0, 600.0), &picture, 2.0, SCREEN), Area { x: 400.0, y: 600.0, w: 2619.0, h: 1283.0 }, "as much of it as there is room for");
    }

    #[test]
    fn or_the_size_it_had() {
        let s = ViewerSettings { size_to_content: false, size: (420, 310), ..Default::default() };
        assert_eq!(place(&s, (400.0, 600.0), &text(6000.0, 17.0), 2.0, SCREEN), Area { x: 400.0, y: 600.0, w: 840.0, h: 620.0 });
        assert_eq!(place(&s, (2900.0, 1800.0), &text(60.0, 17.0), 2.0, SCREEN), Area { x: 2184.0, y: 1268.0, w: 840.0, h: 620.0 });
    }

    #[test]
    fn the_page_is_told_what_to_show() {
        let shown = Shown { id: 7, search: "fox".into(), on_top: true };
        assert_eq!(serde_json::to_value(&shown).unwrap(), serde_json::json!({ "id": 7, "search": "fox", "on_top": true }));
        let at: Place = serde_json::from_value(serde_json::json!({ "left": 0, "bottom": 75.5, "width": 300, "height": 17, "picture": false })).unwrap();
        assert_eq!(at, Place { bottom: 75.5, ..text(300.0, 17.0) });
    }
}
