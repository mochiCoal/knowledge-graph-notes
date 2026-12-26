//! 子树回收站命令（列表 / 预览 / 恢复 / 彻底删除）。

use chrono::Utc;
use tauri::{AppHandle, Manager};

use crate::db::get_connection;
use crate::models::notes::{
    TrashSubtreeItem, TrashSubtreeRestoreOptions, TrashSubtreeRestorePreview,
    TrashSubtreeRestoreResult,
};
use crate::rag::hooks;
use crate::rag::indexer::IndexService;

/// 列出回收站中的知识点与课程快照（先清理过期项）
#[tauri::command]
pub fn list_trash_subtrees(app: AppHandle) -> Result<Vec<TrashSubtreeItem>, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    let now = Utc::now();
    crate::commands::note_trash::purge_expired_with_hooks(&conn, now, service.as_ref())?;
    crate::review::subtree_trash::list_trash_subtrees_at(&conn, now)
}

/// 读取子树恢复冲突预览
#[tauri::command]
pub fn get_trash_subtree_restore_preview(
    app: AppHandle,
    batch_id: String,
) -> Result<TrashSubtreeRestorePreview, String> {
    let conn = get_connection(&app)?;
    crate::review::subtree_trash::get_trash_subtree_restore_preview_at(&conn, &batch_id)
}

/// 按选项恢复回收站中的知识点或课程子树
#[tauri::command]
pub fn restore_trash_subtree(
    app: AppHandle,
    batch_id: String,
    options: Option<TrashSubtreeRestoreOptions>,
) -> Result<TrashSubtreeRestoreResult, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    let options = options.unwrap_or_default();
    let outcome = crate::review::subtree_trash::restore_trash_subtree_at(
        &conn,
        &batch_id,
        &options,
        Utc::now(),
    )?;
    let hook_result = match outcome.course_id.as_deref() {
        Some(course_id) => hooks::on_course_changed(
            &conn,
            course_id,
            &outcome.point_ids,
            &outcome.note_ids,
            service.as_ref(),
        ),
        None => hooks::on_notes_saved(&conn, &outcome.note_ids, service.as_ref()),
    };
    if let Err(error) = hook_result {
        eprintln!("索引钩子（恢复子树）失败：{error}");
    }
    Ok(outcome.result)
}

/// 彻底删除回收站中的子树快照
#[tauri::command]
pub fn purge_trash_subtree(app: AppHandle, batch_id: String) -> Result<(), String> {
    let conn = get_connection(&app)?;
    crate::review::subtree_trash::purge_trash_subtree_at(&conn, &batch_id)?;
    crate::materials::collect(&conn, &crate::db::database_path(&app)?.with_file_name("materials"))
}
