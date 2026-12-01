//! The date and the time as the user's system writes them: the short date and the time with its
//! seconds (Ditto: `COleDateTime::Format`, which follows the settings of Windows).

/// Now, in the user's time zone and way of writing.
#[cfg(target_os = "macos")]
pub fn now() -> String {
    use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle as Style};
    let now = NSDate::date();
    let date = NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(&now, Style::ShortStyle, Style::NoStyle);
    let time = NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(&now, Style::NoStyle, Style::MediumStyle);
    format!("{date} {time}")
}

#[cfg(target_os = "windows")]
pub fn now() -> String {
    use windows_sys::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx};
    let text = |buffer: &[u16], len: i32| String::from_utf16_lossy(&buffer[..(len.max(1) as usize - 1).min(buffer.len())]);
    let (mut date, mut time) = ([0u16; 128], [0u16; 128]);
    let null = std::ptr::null();
    // SAFETY: no locale name is the user's own, no time is now, and the buffers are as long as said.
    let (date_len, time_len) = unsafe {
        (
            GetDateFormatEx(null, DATE_SHORTDATE, null.cast(), null, date.as_mut_ptr(), date.len() as i32, null),
            GetTimeFormatEx(null, 0, null.cast(), null, time.as_mut_ptr(), time.len() as i32),
        )
    };
    format!("{} {}", text(&date, date_len), text(&time, time_len)).trim().to_string()
}

#[cfg(target_os = "linux")]
pub fn now() -> String {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is as long as said, the format and the locale's name are C strings, and the
    // locale is the user's own ("") or none, in which case the program's is used.
    let written = unsafe {
        let mut now: libc::tm = std::mem::zeroed();
        let seconds = libc::time(std::ptr::null_mut());
        libc::localtime_r(&seconds, &mut now);
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        let format = c"%x %X".as_ptr();
        if locale.is_null() {
            libc::strftime(buffer.as_mut_ptr().cast(), buffer.len(), format, &now)
        } else {
            let n = libc::strftime_l(buffer.as_mut_ptr().cast(), buffer.len(), format, &now, locale);
            libc::freelocale(locale);
            n
        }
    };
    String::from_utf8_lossy(&buffer[..written]).trim().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_date_and_the_time_are_there() {
        let now = super::now();
        assert!(now.chars().filter(char::is_ascii_digit).count() >= 6 || now.chars().filter(|c| c.is_numeric()).count() >= 6, "{now:?}");
        assert!(now.contains(' ') && now.contains([':', '.', 'h']), "{now:?}");
        assert_eq!(now, now.trim());
    }
}
