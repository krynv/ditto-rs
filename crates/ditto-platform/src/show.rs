//! Showing one of the program's windows without making it the active one (Windows: `ShowWindow` with
//! `SW_SHOWNOACTIVATE`), so that the keyboard stays with the program in front.

/// Show a window of this program that is hidden, without taking the keyboard. Only on Windows: elsewhere
/// `false`, and the window is to be shown the usual way.
///
/// # Safety
/// `window` must be an open window of this program: its `HWND`.
pub unsafe fn without_activating(window: usize) -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, SW_SHOWNOACTIVATE, ShowWindow};
        let hwnd = window as windows_sys::Win32::Foundation::HWND;
        // SAFETY: a window of ours, checked first; ShowWindow's answer is only whether it was visible.
        unsafe {
            if IsWindow(hwnd) == 0 {
                return false;
            }
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        true
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
        false
    }
}
