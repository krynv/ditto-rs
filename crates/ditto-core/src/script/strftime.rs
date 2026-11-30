//! `FormatCurrentTime(format)`: Ditto calls MFC's `CTime::Format`, which is C's `strftime`
//! with the codes of the Microsoft C run-time. Written out here rather than left to a
//! library so that no format a script passes can panic.
//!
//! Ditto sets the C library's time locale to the user's own (`setlocale(LC_TIME, ".OCP")`),
//! so there the names of days and months and the forms of `%c`, `%x` and `%X` follow the
//! language of Windows. Here they are those of the "C" locale on every system: English
//! names, `%x` as month/day/year. A script that writes its form out in full
//! (`%d/%m/%Y %H:%M`) gets the same text everywhere.

use chrono::{Datelike, NaiveDateTime, Timelike};

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// `CTime::Format` writes into a buffer of 128 characters and gives an empty string when
/// the result does not fit.
const MAX_CHARS: usize = 127;

/// Format `now` (local time, `offset_seconds` east of UTC). An unknown `%` code gives an
/// empty string, as it does in Ditto.
pub(crate) fn format_time(format: &str, now: &NaiveDateTime, offset_seconds: i32) -> String {
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut code = chars.next();
        // `%#d` drops leading zeros; `%#c` and `%#x` are the long forms.
        let alternate = code == Some('#');
        if alternate {
            code = chars.next();
        }
        // The C99 modifiers E and O ask for a locale's alternative form; the "C" locale has none.
        if matches!(code, Some('E' | 'O')) {
            code = chars.next();
        }
        let Some(code) = code else { return String::new() };
        if !write_code(&mut out, code, alternate, now, offset_seconds) {
            return String::new();
        }
    }
    if out.chars().count() > MAX_CHARS { String::new() } else { out }
}

fn number(out: &mut String, value: i64, width: usize, alternate: bool) {
    if alternate { out.push_str(&value.to_string()) } else { out.push_str(&format!("{value:0width$}")) }
}

fn write_code(out: &mut String, code: char, alternate: bool, now: &NaiveDateTime, offset_seconds: i32) -> bool {
    let weekday = now.weekday().num_days_from_sunday() as usize;
    let month = now.month0() as usize;
    let hour12 = match now.hour() % 12 {
        0 => 12,
        h => h,
    };
    let year = i64::from(now.year());
    let again = |out: &mut String, format: &str| out.push_str(&format_time(format, now, offset_seconds));
    match code {
        'a' => out.push_str(&DAYS[weekday][..3]),
        'A' => out.push_str(DAYS[weekday]),
        'b' | 'h' => out.push_str(&MONTHS[month][..3]),
        'B' => out.push_str(MONTHS[month]),
        'c' if alternate => again(out, "%A, %B %d, %Y %H:%M:%S"),
        'c' => again(out, "%m/%d/%y %H:%M:%S"),
        'C' => number(out, year.div_euclid(100), 2, alternate),
        'd' => number(out, i64::from(now.day()), 2, alternate),
        'D' => again(out, "%m/%d/%y"),
        'e' => out.push_str(&format!("{:2}", now.day())),
        'F' => again(out, "%Y-%m-%d"),
        'g' => number(out, i64::from(now.iso_week().year()).rem_euclid(100), 2, alternate),
        'G' => number(out, i64::from(now.iso_week().year()), 4, alternate),
        'H' => number(out, i64::from(now.hour()), 2, alternate),
        'I' => number(out, i64::from(hour12), 2, alternate),
        'j' => number(out, i64::from(now.ordinal()), 3, alternate),
        'm' => number(out, i64::from(now.month()), 2, alternate),
        'M' => number(out, i64::from(now.minute()), 2, alternate),
        'n' => out.push('\n'),
        'p' => out.push_str(if now.hour() < 12 { "AM" } else { "PM" }),
        'r' => again(out, "%I:%M:%S %p"),
        'R' => again(out, "%H:%M"),
        'S' => number(out, i64::from(now.second()), 2, alternate),
        't' => out.push('\t'),
        'T' | 'X' => again(out, "%H:%M:%S"),
        'u' => number(out, i64::from(now.weekday().number_from_monday()), 1, alternate),
        // Week of the year, counting from the first Sunday (%U) or the first Monday (%W).
        'U' => number(out, i64::from((now.ordinal0() + 7 - now.weekday().num_days_from_sunday()) / 7), 2, alternate),
        'W' => number(out, i64::from((now.ordinal0() + 7 - now.weekday().num_days_from_monday()) / 7), 2, alternate),
        'V' => number(out, i64::from(now.iso_week().week()), 2, alternate),
        'w' => number(out, weekday as i64, 1, alternate),
        'x' if alternate => again(out, "%A, %B %d, %Y"),
        'x' => again(out, "%m/%d/%y"),
        'y' => number(out, year.rem_euclid(100), 2, alternate),
        'Y' => number(out, year, 4, alternate),
        'z' | 'Z' => {
            let minutes = offset_seconds / 60;
            let sign = if minutes < 0 { '-' } else { '+' };
            let (hours, minutes) = (minutes.abs() / 60, minutes.abs() % 60);
            // Windows prints the name of the time zone for %Z; the offset is what is known here.
            out.push_str(&if code == 'z' { format!("{sign}{hours:02}{minutes:02}") } else { format!("UTC{sign}{hours:02}:{minutes:02}") });
        }
        '%' => out.push('%'),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, s).unwrap()
    }

    #[test]
    fn the_codes_of_the_microsoft_c_runtime() {
        // A Wednesday.
        let t = at(2024, 3, 6, 14, 5, 9);
        let f = |format: &str| format_time(format, &t, 3600);
        assert_eq!(f("%Y-%m-%d %H:%M:%S"), "2024-03-06 14:05:09");
        assert_eq!(f("%m/%d/%Y"), "03/06/2024");
        assert_eq!(f("%d.%m.%y"), "06.03.24");
        assert_eq!(f("%a %A %b %B %h"), "Wed Wednesday Mar March Mar");
        assert_eq!(f("%I:%M %p"), "02:05 PM");
        assert_eq!(f("%j %w %u"), "066 3 3");
        assert_eq!(f("%U %W %V %G %g"), "09 10 10 2024 24");
        assert_eq!(f("%c"), "03/06/24 14:05:09");
        assert_eq!(f("%x %X"), "03/06/24 14:05:09");
        assert_eq!(f("%#c"), "Wednesday, March 06, 2024 14:05:09");
        assert_eq!(f("%#x"), "Wednesday, March 06, 2024");
        assert_eq!(f("%D %F %R %T %r"), "03/06/24 2024-03-06 14:05 14:05:09 02:05:09 PM");
        assert_eq!(f("%C %e|%n|%t|%%"), "20  6|\n|\t|%");
        assert_eq!(f("%#d/%#m/%#Y %#H:%#M:%#S %#I %#j"), "6/3/2024 14:5:9 2 66");
        assert_eq!(f("%z %Z"), "+0100 UTC+01:00");
        assert_eq!(format_time("%z", &t, -(5 * 3600 + 30 * 60)), "-0530");
        assert_eq!(f("%Ec %Od"), "03/06/24 14:05:09 06");
        assert_eq!(f("no codes at all"), "no codes at all");
        assert_eq!(f(""), "");
    }

    #[test]
    fn midnight_noon_and_the_edges_of_the_year() {
        assert_eq!(format_time("%I %p", &at(2024, 1, 1, 0, 0, 0), 0), "12 AM");
        assert_eq!(format_time("%I %p", &at(2024, 1, 1, 12, 0, 0), 0), "12 PM");
        assert_eq!(format_time("%I %p", &at(2024, 1, 1, 23, 59, 59), 0), "11 PM");
        // 1 January 2023 was a Sunday: week 1 by %U, week 0 by %W, and still ISO week 52 of 2022.
        assert_eq!(format_time("%U %W %V %G %j", &at(2023, 1, 1, 0, 0, 0), 0), "01 00 52 2022 001");
        assert_eq!(format_time("%U %W %V %j", &at(2024, 12, 31, 0, 0, 0), 0), "52 53 01 366");
        assert_eq!(format_time("%Y %y %C", &at(999, 5, 5, 0, 0, 0), 0), "0999 99 09");
    }

    #[test]
    fn a_bad_format_gives_an_empty_string_and_never_panics() {
        let t = at(2024, 3, 6, 14, 5, 9);
        for bad in ["%Q", "%", "abc %", "%#", "%E", "%1", "100%", "%Y %!"] {
            assert_eq!(format_time(bad, &t, 0), "", "{bad}");
        }
        // Too long for Ditto's buffer of 128 characters.
        assert_eq!(format_time(&"%A ".repeat(40), &t, 0), "");
        assert_eq!(format_time(&"x".repeat(127), &t, 0).len(), 127);
        assert_eq!(format_time(&"x".repeat(128), &t, 0), "");
        // Characters outside ASCII pass through.
        assert_eq!(format_time("à %H ünï", &t, 0), "à 14 ünï");
    }
}
