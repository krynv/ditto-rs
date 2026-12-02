//! "Reset Clip Order" in the options (Ditto: in its Advanced options). The numbering itself is
//! `ditto_core::clip_order`.

use tauri::AppHandle;

use crate::state::state;

/// Number the clips of the main list (no group, Ditto's "-No Group-") or of one group 1 to n again.
/// As in Ditto nothing is said when it is done, only what went wrong: the database's own message.
/// Nothing that is shown moves, so an open quick-paste window has nothing to read again.
///
/// Async, so that a long history is numbered off the main thread and the windows keep going.
#[tauri::command(rename_all = "snake_case")]
pub async fn reset_clip_order(app: AppHandle, group_id: Option<i64>) -> Result<(), String> {
    let numbered = state(&app).store().reset_clip_order(group_id).map_err(|e| e.to_string())?;
    log::info!("reset clip order of {}: {numbered} clip(s)", group_id.map_or_else(|| "the main list".to_owned(), |g| format!("group {g}")));
    Ok(())
}
