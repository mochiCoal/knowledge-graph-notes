use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::cloud_backup::config;
use crate::cloud_backup::scheduler::compute_next_run_at;
use crate::cloud_backup::service::{
    format_timestamp, parse_timestamp, save_status, CloudBackupService, TRIGGER_MANUAL,
};
use crate::cloud_backup::snapshot::CLOUD_BUSY_ERROR;
use crate::db::{database_path, get_connection};
use crate::models::cloud_backup::{
    CloudBackupCancelResult, CloudBackupConfigView, CloudBackupConnectionTestResult,
    CloudBackupRunStartResult, CloudBackupStatus, CloudBackupStatusSnapshot, CloudRestoreResult,
    RemoteCloudBackupList, SaveCloudBackupConfigInput,
};
use crate::rag::credentials::SystemCredentialStore;
use crate::rag::indexer::IndexService;

fn service(app: &AppHandle) -> Result<CloudBackupService, String> {
    app.try_state::<CloudBackupService>()
        .map(|state| state.inner().clone())
        .ok_or_else(|| "CLOUD_BACKUP_NOT_CONFIGURED: 云端备份服务未初始化".to_string())
}

fn sync_status_after_config_save(app: &AppHandle, saved: &CloudBackupConfigView) -> Result<(), String> {
    let Ok(service) = service(app) else {
        return Ok(());
    };
    let conn = get_connection(app)?;
    let now = service.clock.now();
    let now_str = format_timestamp(now);
    let existing = config::get_status_row(&conn, &saved.id)?;
    if saved.enabled {
        let last_success = existing
            .as_ref()
            .and_then(|row| row.last_success_at.as_deref())
            .and_then(parse_timestamp);
        let next_dt = compute_next_run_at(last_success, saved.interval_minutes, now);
        let next_run_at = Some(format_timestamp(next_dt));
        save_status(
            &conn,
            &CloudBackupStatus {
                config_id: saved.id.clone(),
                last_attempt_at: existing.as_ref().and_then(|row| row.last_attempt_at.clone()),
                last_success_at: existing.as_ref().and_then(|row| row.last_success_at.clone()),
                last_fingerprint: existing.as_ref().and_then(|row| row.last_fingerprint.clone()),
                last_error: existing.as_ref().and_then(|row| row.last_error.clone()),
                next_run_at: next_run_at.clone(),
                retry_count: existing.as_ref().map(|row| row.retry_count).unwrap_or(0),
                updated_at: now_str,
            },
        )?;
        service.emit_status_message(&conn, &saved.id, next_run_at, "下次自动备份时间已更新");
    } else {
        if let Some(mut status) = existing {
            if status.next_run_at.is_some() {
                status.next_run_at = None;
                status.updated_at = now_str;
                save_status(&conn, &status)?;
            }
        }
        service.emit_status_message(&conn, &saved.id, None, "自动备份已暂停");
    }
    Ok(())
}

fn emit_status_for_existing_config(app: &AppHandle, config_id: &str, message: &str) {
    let Ok(service) = service(app) else {
        return;
    };
    let Ok(conn) = get_connection(app) else {
        return;
    };
    let ok = config::get_config_by_id(&conn, config_id.trim()).ok().flatten().is_some();
    if ok {
        service.emit_status_message(&conn, config_id, None, message);
    }
}

#[tauri::command]
pub fn get_cloud_backup_config(app: AppHandle) -> Result<Option<CloudBackupConfigView>, String> {
    let conn = get_connection(&app)?;
    let store = SystemCredentialStore::new();
    config::get_cloud_backup_config(&conn, &store)
}

#[tauri::command]
pub fn save_cloud_backup_config(
    app: AppHandle,
    config: SaveCloudBackupConfigInput,
) -> Result<CloudBackupConfigView, String> {
    let conn = get_connection(&app)?;
    let db_path = database_path(&app)?;
    let store = SystemCredentialStore::new();
    let saved = config::save_cloud_backup_config(&conn, &store, &db_path, &config)?;
    let _ = sync_status_after_config_save(&app, &saved);
    Ok(saved)
}

#[tauri::command]
pub fn delete_cloud_backup_config(app: AppHandle, config_id: String) -> Result<(), String> {
    if let Ok(service) = service(&app) {
        if service.is_busy() {
            return Err(CLOUD_BUSY_ERROR.to_string());
        }
    }
    let conn = get_connection(&app)?;
    let store = SystemCredentialStore::new();
    config::delete_cloud_backup_config(&conn, &store, &config_id)?;
    Ok(())
}

#[tauri::command]
pub fn set_cloud_backup_secret(
    app: AppHandle,
    config_id: String,
    kind: String,
    value: String,
) -> Result<(), String> {
    let conn = get_connection(&app)?;
    let store = SystemCredentialStore::new();
    config::set_cloud_backup_secret(&conn, &store, &config_id, &kind, &value)
}

#[tauri::command]
pub fn clear_cloud_backup_secret(
    app: AppHandle,
    config_id: String,
    kind: String,
) -> Result<(), String> {
    let conn = get_connection(&app)?;
    let store = SystemCredentialStore::new();
    config::clear_cloud_backup_secret(&conn, &store, &config_id, &kind)?;
    emit_status_for_existing_config(&app, &config_id, "自动备份已暂停");
    Ok(())
}

#[tauri::command]
pub fn get_cloud_backup_status(
    app: AppHandle,
    config_id: Option<String>,
) -> Result<CloudBackupStatusSnapshot, String> {
    let conn = get_connection(&app)?;
    let store = SystemCredentialStore::new();
    let mut snapshot = config::get_cloud_backup_status(&conn, &store, config_id.as_deref())?;
    if let Ok(service) = service(&app) {
        snapshot.active_task = service.active_task();
    }
    Ok(snapshot)
}

#[tauri::command]
pub fn test_cloud_backup_connection(
    app: AppHandle,
    draft: SaveCloudBackupConfigInput,
    password: Option<String>,
) -> Result<CloudBackupConnectionTestResult, String> {
    let service = service(&app)?;
    service.test_connection(&draft, password.as_deref())
}

#[tauri::command]
pub fn run_cloud_backup_now(
    app: AppHandle,
    config_id: String,
    force: Option<bool>,
    passphrase: Option<String>,
) -> Result<CloudBackupRunStartResult, String> {
    let service = service(&app)?;
    service.start_backup_async(
        &config_id,
        TRIGGER_MANUAL,
        force.unwrap_or(false),
        passphrase,
    )
}

#[tauri::command]
pub fn cancel_cloud_backup(
    app: AppHandle,
    run_id: Option<String>,
) -> Result<CloudBackupCancelResult, String> {
    let service = service(&app)?;
    service.cancel_cloud_backup(run_id.as_deref())
}

#[tauri::command]
pub fn list_remote_cloud_backups(
    app: AppHandle,
    config_id: String,
) -> Result<RemoteCloudBackupList, String> {
    let service = service(&app)?;
    service.list_remote_cloud_backups(&config_id)
}

#[tauri::command]
pub fn restore_from_cloud_backup(
    app: AppHandle,
    config_id: String,
    snapshot_id: String,
    passphrase: Option<String>,
) -> Result<CloudRestoreResult, String> {
    let service = service(&app)?;
    let index_service = app
        .try_state::<IndexService>()
        .map(|state| Arc::new(state.inner().clone()));
    service.restore_from_cloud_backup(
        &config_id,
        &snapshot_id,
        passphrase.as_deref(),
        index_service,
    )
}

#[tauri::command]
pub fn delete_remote_cloud_backup(
    app: AppHandle,
    config_id: String,
    snapshot_id: String,
) -> Result<(), String> {
    let service = service(&app)?;
    service.delete_remote_cloud_backup(&config_id, &snapshot_id)
}

pub(crate) fn initialize_cloud_backup_service(
    app: &tauri::AppHandle,
) -> Result<CloudBackupService, String> {
    let db_path = database_path(app)?;
    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| format!("读取缓存目录失败：{error}"))?;
    let service = CloudBackupService::with_defaults(
        db_path,
        cache_dir,
        Arc::new(SystemCredentialStore::new()),
        Arc::new(crate::cloud_backup::service::TauriCloudBackupEventSink::new(
            app.clone(),
        )),
        Arc::new(crate::cloud_backup::clock::SystemClock),
    );
    Ok(service)
}
