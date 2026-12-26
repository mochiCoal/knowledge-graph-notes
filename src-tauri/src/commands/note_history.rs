//! 笔记历史版本命令。

use tauri::{AppHandle, Manager};

use crate::db::get_connection;
use crate::models::notes::{NoteVersionDetail, NoteVersionSummary, RestoreNoteVersionResult};
use crate::rag::indexer::IndexService;

/// 读取笔记历史版本摘要列表（仅活跃笔记）
#[tauri::command]
pub fn list_note_versions(
    app: AppHandle,
    note_id: String,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<Vec<NoteVersionSummary>, String> {
    let conn = get_connection(&app)?;
    crate::review::history::list_versions(&conn, &note_id, limit, offset)
}

/// 读取指定历史版本详情（回收站中的笔记也允许读取）
#[tauri::command]
pub fn get_note_version(app: AppHandle, version_id: String) -> Result<NoteVersionDetail, String> {
    let conn = get_connection(&app)?;
    crate::review::history::get_version(&conn, &version_id)
}

/// 将当前已保存笔记记录为手动重要版本
#[tauri::command]
pub fn create_note_version(
    app: AppHandle,
    note_id: String,
    label: Option<String>,
) -> Result<NoteVersionSummary, String> {
    let conn = get_connection(&app)?;
    crate::review::history::create_manual_version(
        &conn,
        &note_id,
        label.as_deref(),
        chrono::Utc::now(),
    )
}

/// 恢复笔记到指定历史版本
#[tauri::command]
pub fn restore_note_version(
    app: AppHandle,
    note_id: String,
    version_id: String,
) -> Result<RestoreNoteVersionResult, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    crate::commands::note::restore_note_version_with_hooks(
        &conn,
        &note_id,
        &version_id,
        chrono::Utc::now(),
        service.as_ref(),
    )
}
