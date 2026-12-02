//! The quick-paste window and the description window snap to the edges of the screen while they are
//! dragged (Ditto: `SnapWindow` in `CWndEx` and `CToolTipEx`). Ditto's editor and QR code windows
//! snap as well; here those are dialogs of the quick-paste window, so they go with it.
//!
//! Only on Windows: on macOS and Linux the system moves a window that is dragged and the program
//! has no say (see `ditto_platform::snap`). A window that has snapped is simply where it is, so
//! "At Previous Position" and the description window's remembered place are where it snapped to.

use tauri::WebviewWindow;

/// Let a window that has just been made snap to the screen's edges while it is dragged.
pub fn attach(window: &WebviewWindow) {
    let Some(handle) = handle(window) else { return };
    let label = window.label().to_owned();
    // Only the thread that made a window may listen to its messages.
    let _ = window.run_on_main_thread(move || {
        // SAFETY: one of our windows, checked again there. This is the thread that made it.
        if !unsafe { ditto_platform::snap::attach(handle) } {
            log::warn!("the {label} window cannot snap to the edges of the screen");
        }
    });
}

/// The window's `HWND`. Elsewhere there is nothing to do.
fn handle(window: &WebviewWindow) -> Option<usize> {
    #[cfg(windows)]
    return window.hwnd().ok().map(|hwnd| hwnd.0 as usize);
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}
