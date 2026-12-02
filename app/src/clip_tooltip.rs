//! The tooltip of a clip in the list (ui/clip_tooltip.js) says when the clip was copied and when it
//! was last used, written the way the system writes a date and a time (Ditto: `COleDateTime::Format`
//! in `CQPasteWnd::OnGetToolTipText`). A page cannot ask the system for that, so it asks here.

/// More moments than the rows a list draws at once are not asked for.
const MOST: usize = 5_000;

/// Each moment, in milliseconds since 1970, as the user's system writes it.
#[tauri::command(rename_all = "snake_case")]
pub fn format_dates(times: Vec<i64>) -> Vec<String> {
    written(&times)
}

fn written(times: &[i64]) -> Vec<String> {
    times.iter().take(MOST).map(|&ms| ditto_platform::datetime::at(ms)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_moment_is_written_in_its_place() {
        let times = [1_615_816_445_000, 1_615_816_446_000, 1_615_816_445_000];
        let dates = super::written(&times);
        assert_eq!(dates.len(), 3);
        assert_eq!(dates[0], ditto_platform::datetime::at(times[0]));
        assert_eq!(dates[0], dates[2]);
        assert_ne!(dates[0], dates[1]);
        assert_eq!(super::written(&vec![0; super::MOST + 10]).len(), super::MOST);
    }
}
