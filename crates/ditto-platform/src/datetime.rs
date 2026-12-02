//! The date and the time as the user's system writes them: the short date and the time with its
//! seconds (Ditto: `COleDateTime::Format`, which follows the settings of Windows).
//!
//! [`at`] writes a moment that `COleDateTime::Format` would write as a date alone, midnight, as the
//! date alone too. Ditto shows when a clip was copied and last used that way.

/// Now, in the user's time zone and way of writing.
#[cfg(target_os = "macos")]
pub fn now() -> String {
    use objc2_foundation::NSDate;
    written(&NSDate::date(), true)
}

/// A moment, in milliseconds since 1970, in the user's time zone and way of writing.
#[cfg(target_os = "macos")]
pub fn at(ms: i64) -> String {
    use objc2_foundation::NSDate;
    let seconds = ms.div_euclid(1000);
    written(&NSDate::dateWithTimeIntervalSince1970(seconds as f64), !local_midnight(seconds))
}

#[cfg(target_os = "macos")]
fn written(moment: &objc2_foundation::NSDate, with_time: bool) -> String {
    use objc2_foundation::{NSDateFormatter, NSDateFormatterStyle as Style};
    let date = NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(moment, Style::ShortStyle, Style::NoStyle);
    if !with_time {
        return date.to_string();
    }
    let time = NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(moment, Style::NoStyle, Style::MediumStyle);
    format!("{date} {time}")
}

#[cfg(target_os = "windows")]
pub fn now() -> String {
    written(None, true)
}

/// A moment, in milliseconds since 1970, in the user's time zone and way of writing.
#[cfg(target_os = "windows")]
pub fn at(ms: i64) -> String {
    match local_time(ms.div_euclid(1000)) {
        Some(local) => written(Some(&local), !is_midnight(&local)),
        None => String::new(),
    }
}

/// A moment, in seconds since 1970, in the user's time zone.
#[cfg(target_os = "windows")]
fn local_time(seconds: i64) -> Option<windows_sys::Win32::Foundation::SYSTEMTIME> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // A FILETIME counts hundreds of nanoseconds from 1601, which is 11,644,473,600 seconds before 1970.
    let ticks = (seconds + 11_644_473_600).max(0) as u64 * 10_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: the times are plain values that live through the calls and no time zone is the
    // user's own.
    let converted = unsafe { FileTimeToSystemTime(&file, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0 };
    converted.then_some(local)
}

#[cfg(target_os = "windows")]
fn is_midnight(local: &windows_sys::Win32::Foundation::SYSTEMTIME) -> bool {
    (local.wHour, local.wMinute, local.wSecond) == (0, 0, 0)
}

/// `at` is the local time to write, `None` now.
#[cfg(target_os = "windows")]
fn written(at: Option<&windows_sys::Win32::Foundation::SYSTEMTIME>, with_time: bool) -> String {
    use windows_sys::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx};
    let text = |buffer: &[u16], len: i32| String::from_utf16_lossy(&buffer[..(len.max(1) as usize - 1).min(buffer.len())]);
    let (mut date, mut time) = ([0u16; 128], [0u16; 128]);
    let null: *const u16 = std::ptr::null();
    let moment = at.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: no locale name is the user's own, no time is now, and the buffers are as long as said.
    let date_len = unsafe { GetDateFormatEx(null, DATE_SHORTDATE, moment, null, date.as_mut_ptr(), date.len() as i32, null) };
    if !with_time {
        return text(&date, date_len).trim().to_string();
    }
    // SAFETY: as above.
    let time_len = unsafe { GetTimeFormatEx(null, 0, moment, null, time.as_mut_ptr(), time.len() as i32) };
    format!("{} {}", text(&date, date_len), text(&time, time_len)).trim().to_string()
}

#[cfg(target_os = "linux")]
pub fn now() -> String {
    // SAFETY: with no place to put it, the time is only handed back.
    let seconds = unsafe { libc::time(std::ptr::null_mut()) };
    written(seconds as i64, true)
}

/// A moment, in milliseconds since 1970, in the user's time zone and way of writing.
#[cfg(target_os = "linux")]
pub fn at(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    written(seconds, !local_midnight(seconds))
}

#[cfg(target_os = "linux")]
fn written(seconds: i64, with_time: bool) -> String {
    let mut buffer = [0u8; 256];
    let seconds = seconds as libc::time_t;
    // SAFETY: the buffer is as long as said, the format and the locale's name are C strings, and the
    // locale is the user's own ("") or none, in which case the program's is used.
    let written = unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut local);
        let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
        let format = if with_time { c"%x %X" } else { c"%x" }.as_ptr();
        if locale.is_null() {
            libc::strftime(buffer.as_mut_ptr().cast(), buffer.len(), format, &local)
        } else {
            let n = libc::strftime_l(buffer.as_mut_ptr().cast(), buffer.len(), format, &local, locale);
            libc::freelocale(locale);
            n
        }
    };
    String::from_utf8_lossy(&buffer[..written]).trim().to_string()
}

/// Whether a moment, in seconds since 1970, is midnight in the user's time zone.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn local_midnight(seconds: i64) -> bool {
    let seconds = seconds as libc::time_t;
    // SAFETY: both are plain values that live through the call, which fills the second.
    unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        !libc::localtime_r(&seconds, &mut local).is_null() && (local.tm_hour, local.tm_min, local.tm_sec) == (0, 0, 0)
    }
}

#[cfg(test)]
mod tests {
    /// Whether a moment, in seconds since 1970, is midnight where the test runs.
    fn midnight_here(seconds: i64) -> bool {
        #[cfg(target_os = "windows")]
        return super::local_time(seconds).is_some_and(|local| super::is_midnight(&local));
        #[cfg(not(target_os = "windows"))]
        return super::local_midnight(seconds);
    }

    #[test]
    fn the_date_and_the_time_are_there() {
        let now = super::now();
        assert!(now.chars().filter(char::is_ascii_digit).count() >= 6 || now.chars().filter(|c| c.is_numeric()).count() >= 6, "{now:?}");
        assert!(now.contains(' ') && now.contains([':', '.', 'h']), "{now:?}");
        assert_eq!(now, now.trim());
    }

    #[test]
    fn a_moment_is_written_as_now_is() {
        // 15 March 2021 at 13:54:05 UTC, which is not midnight in any time zone.
        let moment = super::at(1_615_816_445_000);
        assert!(moment.chars().filter(|c| c.is_numeric()).count() >= 6, "{moment:?}");
        assert!(moment.contains(' ') && moment.contains([':', '.', 'h']), "{moment:?}");
        assert_eq!(moment, moment.trim());
        // A second later is written otherwise; a millisecond more is the same second.
        assert_ne!(moment, super::at(1_615_816_446_000));
        assert_eq!(moment, super::at(1_615_816_445_999));
    }

    #[test]
    fn at_midnight_only_the_date_is_written() {
        // The local midnight next to noon of a day in UTC: time zones are between 12 hours behind and
        // 14 ahead of it, all by quarters of an hour.
        let noon = 1_615_809_600_i64;
        let midnight = (noon - 14 * 3600..=noon + 14 * 3600).step_by(900).find(|&s| midnight_here(s)).expect("a midnight within the day");
        let date = super::at(midnight * 1000);
        assert!(date.chars().any(char::is_numeric) && date == date.trim(), "{date:?}");
        let second = super::at((midnight + 1) * 1000);
        assert!(second.starts_with(&date) && second.len() > date.len(), "{date:?} {second:?}");
    }
}
