//! The single formats of a clip, for Clip Properties (Ditto: `CCopyProperties`).

use tauri::AppHandle;

use crate::state::{emit_clips_changed, state};

/// Ditto: "Selected format MD5".
#[tauri::command(async, rename_all = "snake_case")]
pub fn clip_format_md5(app: AppHandle, id: i64, name: String) -> Result<Option<String>, String> {
    state(&app).store().format_md5(id, &name).map_err(|e| e.to_string())
}

/// Ditto: the "Delete" button of "Copy Formats", once the properties are saved.
#[tauri::command(rename_all = "snake_case")]
pub fn delete_clip_formats(app: AppHandle, id: i64, names: Vec<String>) -> Result<(), String> {
    state(&app).store().delete_formats(id, &names).map_err(|e| e.translated(&crate::i18n::translator(&app)))?;
    emit_clips_changed(&app);
    // Without its text a clip can be a picture, which is read like any other.
    crate::image_text::wake(&app);
    Ok(())
}
