use std::path::PathBuf;

use tauri::{AppHandle, Manager};

use crate::backup::{
    backup_to, collect_database_info, ensure_database_extension, path_display,
    restore_database_file, same_path,
};
use crate::db::{database_path, get_connection};
use crate::models::backup::{BackupResult, DatabaseInfo, RestoreResult};
use crate::rag::indexer::IndexService;

/// 当前数据库的路径、大小与各表数据量
#[tauri::command]
pub fn get_database_info(app: AppHandle) -> Result<DatabaseInfo, String> {
    let path = database_path(&app)?;
    collect_database_info(&path)
}

/// 把当前数据库备份到用户选择的位置
#[tauri::command]
pub fn backup_database(app: AppHandle, destination: String) -> Result<BackupResult, String> {
    let destination = destination.trim();
    if destination.is_empty() {
        return Err("请选择备份文件的保存位置".into());
    }

    let db_path = database_path(&app)?;
    let destination = ensure_database_extension(PathBuf::from(destination));

    if same_path(&db_path, &destination) {
        return Err("不能把备份保存为当前正在使用的数据库".into());
    }

    let conn = get_connection(&app)?;
    let size_bytes = backup_to(&conn, &destination)?;

    Ok(BackupResult {
        path: path_display(&destination),
        size_bytes,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}

/// 从备份文件恢复数据库
///
/// 恢复成功后立即重放幂等迁移，让旧版本备份补齐后续新增的表；
/// 迁移失败时回滚到恢复前的安全副本。
#[tauri::command]
pub fn restore_database(app: AppHandle, source: String) -> Result<RestoreResult, String> {
    let source = source.trim();
    if source.is_empty() {
        return Err("请选择要恢复的备份文件".into());
    }

    let source = PathBuf::from(source);
    let db_path = database_path(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    restore_database_file(&source, &db_path, service.as_ref())
}
