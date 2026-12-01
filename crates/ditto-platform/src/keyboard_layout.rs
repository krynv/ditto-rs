//! Global hotkeys by the place of the key (Windows). `RegisterHotKey` takes virtual keys, and which
//! one is at a place depends on the keyboard's layout: next to the 1 of a British keyboard it is
//! not the one of an American keyboard.

use std::sync::mpsc;

use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, MAPVK_VSC_TO_VK_EX, MOD_NOREPEAT, MapVirtualKeyExW, RegisterHotKey, UnregisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT};

/// The virtual key at a place of the keyboard (its scan code), or 0 for none. It is that of the
/// layout of the window in front: Windows compares a key press with a hotkey by that one.
pub fn virtual_key_at(scan_code: u16) -> u16 {
    // SAFETY: these only read the state of the keyboard and of the window in front. A thread of 0
    // is this one, and a layout that is not known is none.
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
        let mut layout = GetKeyboardLayout(thread);
        if layout.is_null() {
            layout = GetKeyboardLayout(0);
        }
        MapVirtualKeyExW(u32::from(scan_code), MAPVK_VSC_TO_VK_EX, layout) as u16
    }
}

/// A hotkey as Windows takes it: its modifiers (`MOD_…`) and its virtual key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawHotkey {
    pub id: u32,
    pub modifiers: u32,
    pub virtual_key: u16,
}

/// Hotkeys that are registered for as long as this lives.
pub struct RawHotkeys {
    thread: u32,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl RawHotkeys {
    /// Register them. Returns the ids of those that another program has.
    pub fn register(hotkeys: Vec<RawHotkey>, on_press: impl Fn(u32) + Send + 'static) -> (Self, Vec<u32>) {
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            // SAFETY: plain calls for this thread; the message is written before it is read.
            unsafe {
                let mut message: MSG = std::mem::zeroed();
                // So that the thread has a queue before anybody posts to it.
                PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                let mut taken = Vec::new();
                for (i, h) in hotkeys.iter().enumerate() {
                    if RegisterHotKey(std::ptr::null_mut(), i as i32 + 1, h.modifiers | MOD_NOREPEAT, u32::from(h.virtual_key)) == 0 {
                        taken.push(h.id);
                    }
                }
                let _ = tx.send((GetCurrentThreadId(), taken));
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                    if message.message == WM_HOTKEY
                        && let Some(h) = message.wParam.checked_sub(1).and_then(|i| hotkeys.get(i))
                    {
                        on_press(h.id);
                    }
                }
                for i in 0..hotkeys.len() {
                    UnregisterHotKey(std::ptr::null_mut(), i as i32 + 1);
                }
            }
        });
        let (thread, taken) = rx.recv().unwrap_or_default();
        (Self { thread, worker: Some(worker) }, taken)
    }
}

impl Drop for RawHotkeys {
    fn drop(&mut self) {
        // SAFETY: the thread runs until it gets this message.
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
