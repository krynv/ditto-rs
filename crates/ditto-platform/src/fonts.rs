//! The names of the fonts that are installed, for the editor (Ditto: `CFontComboBox`).

/// The families, in alphabetical order.
pub fn families() -> Vec<String> {
    tidy(installed())
}

/// Without those that are for the system itself, or for text that is written downwards.
fn tidy(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| !n.trim().is_empty() && !n.starts_with(['.', '@']));
    names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    names.dedup_by_key(|n| n.to_lowercase());
    names
}

#[cfg(target_os = "macos")]
fn installed() -> Vec<String> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSArray, NSString};

    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerCopyAvailableFontFamilyNames() -> *mut NSArray<NSString>;
    }
    // SAFETY: the function hands over an array of strings (a CFArray is an NSArray), or nothing.
    let names = unsafe { Retained::from_raw(CTFontManagerCopyAvailableFontFamilyNames()) };
    names.map(|names| names.iter().map(|n| n.to_string()).collect()).unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn installed() -> Vec<String> {
    use windows_sys::Win32::Foundation::LPARAM;
    use windows_sys::Win32::Graphics::Gdi::{DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC, TEXTMETRICW};

    unsafe extern "system" fn each(font: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, names: LPARAM) -> i32 {
        // SAFETY: Windows hands over a font, and the list that was given to it below.
        let (font, names) = unsafe { (&*font, &mut *(names as *mut Vec<String>)) };
        let face = &font.lfFaceName;
        names.push(String::from_utf16_lossy(&face[..face.iter().position(|c| *c == 0).unwrap_or(face.len())]));
        1
    }
    let mut names: Vec<String> = Vec::new();
    // SAFETY: the list outlives the call, which is over when it returns.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mut any: LOGFONTW = std::mem::zeroed();
        any.lfCharSet = DEFAULT_CHARSET;
        EnumFontFamiliesExW(screen, &any, Some(each), &raw mut names as LPARAM, 0);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
    names
}

#[cfg(target_os = "linux")]
fn installed() -> Vec<String> {
    // Fontconfig's own program, which is there wherever its library is.
    let listed = std::process::Command::new("fc-list").args(["--format", "%{family[0]}\n"]).stderr(std::process::Stdio::null()).output();
    listed.map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_fonts_are_in_order_and_there_once() {
        let names = ["Verdana", "arial", ".SF NS", "@Meiryo", "Arial", "", "Verdana", "Courier New"].map(String::from).to_vec();
        assert_eq!(super::tidy(names), ["Arial", "Courier New", "Verdana"]);
        assert!(!cfg!(any(target_os = "macos", target_os = "windows")) || super::families().len() > 5);
    }
}
