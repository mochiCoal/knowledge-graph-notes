#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};

use crate::cloud_backup::clock::{CHECK_INTERVAL_SECONDS, STARTUP_DELAY_SECONDS};
use crate::cloud_backup::config;
use crate::cloud_backup::crypto::PASSPHRASE_REQUIRED_ERROR;
use crate::cloud_backup::errors::{
    CLOUD_BACKUP_NOT_CONFIGURED_ERROR, CREDENTIAL_NOT_FOUND_ERROR, CREDENTIAL_STORE_FAILED_ERROR,
    RUN_INTERRUPTED_ERROR,
};
use crate::cloud_backup::remote::layout;
use crate::cloud_backup::remote::{cleanup_orphan_tmp_files_24h, RemoteStorage};
use crate::cloud_backup::service::{
    format_timestamp, parse_timestamp, save_status, trim_runs, CloudBackupService,
    TRIGGER_RETRY, TRIGGER_SCHEDULE, TRIGGER_STARTUP,
};
use crate::models::cloud_backup::{CloudBackupStatus, CloudBackupStatusEvent};

pub(crate) const MAX_RETRIES: i64 = 3;
pub(crate) const RETRY_DELAY_MINUTES: [i64; 3] = [1, 5, 15];

/// 计算下一次自动备份时间：
/// - 有成功记录：`last_success_at + interval_minutes`
/// - 从未成功：`now + 启动延迟（60 秒）`
pub(crate) fn compute_next_run_at(
    last_success_at: Option<DateTime<Utc>>,
    interval_minutes: i64,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    let now = now.with_timezone(&Utc);
    match last_success_at {
        Some(last_success) => {
            last_success.with_timezone(&Utc) + Duration::minutes(interval_minutes.max(1))
        }
        None => now + Duration::seconds(STARTUP_DELAY_SECONDS),
    }
}

/// 第 1 / 2 / 3 次重试对应的退避时间（1 / 5 / 15 分钟）
pub(crate) fn retry_delay(retry_count: i64) -> Option<Duration> {
    if retry_count <= 0 || retry_count > MAX_RETRIES {
        return None;
    }
    let minutes = RETRY_DELAY_MINUTES[(retry_count - 1) as usize];
    Some(Duration::minutes(minutes))
}

/// 可重试错误：423 锁定、429 限流、5xx/网络、超时、DNS/TLS
pub(crate) fn is_retryable_error(error: &str) -> bool {
    let code = error
        .split(':')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    match code.as_str() {
        "CLOUD_LOCKED" | "CLOUD_RATE_LIMITED" | "CLOUD_TIMEOUT" | "CLOUD_UNREACHABLE"
        | "NETWORK_UNAVAILABLE" => true,
        "CLOUD_AUTH_FAILED" | "CLOUD_QUOTA_EXCEEDED" | "CLOUD_PATH_INVALID" | "CLOUD_CONFLICT"
        | "SNAPSHOT_CORRUPTED" | "ENCRYPTION_FAILED" | "PASSPHRASE_INVALID"
        | "PASSPHRASE_REQUIRED" | "CREDENTIAL_NOT_FOUND" | "VALIDATION_FAILED"
        | "SNAPSHOT_NOT_FOUND" | "CANCELLED" | "RESTORE_FAILED" | "CLOUD_BACKUP_NOT_CONFIGURED"
        | "SNAPSHOT_INCOMPATIBLE" | "RUN_INTERRUPTED" | "DATABASE_ERROR" | "CREDENTIAL_STORE_FAILED" => {
            false
        }
        _ => {
            let lower = error.to_ascii_lowercase();
            [
                "timed out",
                "timeout",
                "dns",
                "tls",
                "connection refused",
                "connection reset",
                "network is unreachable",
                "temporary failure in name resolution",
            ]
            .iter()
            .any(|needle| lower.contains(needle))
        }
    }
}

fn db_error(error: rusqlite::Error) -> String {
    format!("DATABASE_ERROR: 读取备份调度状态失败：{error}")
}

fn remove_local_temp_dirs(cache_dir: &Path) -> usize {
    let work_root = cache_dir.join("cloud-backup");
    let Ok(entries) = fs::read_dir(&work_root) else {
        return 0;
    };
    let mut removed = 0_usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !(name.starts_with("tmp-")
            || name.starts_with("crypto-")
            || name.starts_with("restore-"))
        {
            continue;
        }
        let path = entry.path();
        let result = if path.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        if result.is_ok() {
            removed += 1;
        }
    }
    removed
}

fn pause_config(
    service: &CloudBackupService,
    conn: &rusqlite::Connection,
    config: &crate::models::cloud_backup::CloudBackupConfig,
    credential_state: &str,
    last_error: &str,
    message: &str,
    now_str: &str,
) -> Result<(), String> {
    config::set_config_enabled(conn, &config.id, false)?;
    let existing = config::get_status_row(conn, &config.id)?;
    save_status(
        conn,
        &CloudBackupStatus {
            config_id: config.id.clone(),
            last_attempt_at: existing.as_ref().and_then(|row| row.last_attempt_at.clone()),
            last_success_at: existing.as_ref().and_then(|row| row.last_success_at.clone()),
            last_fingerprint: existing.as_ref().and_then(|row| row.last_fingerprint.clone()),
            last_error: Some(last_error.to_string()),
            next_run_at: None,
            retry_count: existing.as_ref().map(|row| row.retry_count).unwrap_or(0),
            updated_at: now_str.to_string(),
        },
    )?;
    service.events.emit_status(&CloudBackupStatusEvent {
        config_id: config.id.clone(),
        enabled: false,
        credential_state: credential_state.to_string(),
        next_run_at: None,
        message: message.to_string(),
    });
    Ok(())
}

/// 应用启动恢复：
/// - 将残留的 running 记录标记为 failed / RUN_INTERRUPTED
/// - 清理本地临时目录
/// - 重新计算 next_run_at
/// - 凭据缺失的启用配置暂停并发 status 事件
/// - 清理远端超过 24 小时的孤立 .tmp
/// - 不自动开始任何备份或恢复
pub(crate) fn startup_recovery(service: &CloudBackupService) -> Result<(), String> {
    let conn = service.open_db()?;
    let now = service.clock.now();
    let now_str = format_timestamp(now);

    let mut interrupted = Vec::new();
    {
        let mut statement = conn
            .prepare("SELECT id, config_id, started_at FROM cloud_backup_runs WHERE status = 'running'")
            .map_err(db_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(db_error)?;
        for row in rows {
            interrupted.push(row.map_err(db_error)?);
        }
    }
    for (run_id, config_id, started_at) in interrupted {
        let duration_ms = parse_timestamp(&started_at)
            .map(|started| (now - started).num_milliseconds().max(0))
            .unwrap_or(0);
        conn.execute(
            "UPDATE cloud_backup_runs SET status = 'failed', error = ?2, finished_at = ?3, duration_ms = ?4 WHERE id = ?1 AND status = 'running'",
            rusqlite::params![run_id, RUN_INTERRUPTED_ERROR, now_str, duration_ms],
        )
        .map_err(db_error)?;
        let _ = trim_runs(&conn, &config_id);
    }

    remove_local_temp_dirs(&service.cache_dir);

    for config in config::list_configs(&conn)? {
        if !config.enabled {
            if let Some(mut status) = config::get_status_row(&conn, &config.id)? {
                if status.next_run_at.is_some() {
                    status.next_run_at = None;
                    status.updated_at = now_str.clone();
                    save_status(&conn, &status)?;
                }
            }
            continue;
        }
        let credential_state = match config::credential_state_for_config(
            &config,
            service.credentials.as_ref(),
        ) {
            Ok(state) => state,
            Err(_) => {
                pause_config(
                    service,
                    &conn,
                    &config,
                    "password_missing",
                    CREDENTIAL_STORE_FAILED_ERROR,
                    "系统凭据库不可用，已暂停自动备份，请检查系统凭据服务",
                    &now_str,
                )?;
                continue;
            }
        };
        if credential_state != "ok" {
            let (last_error, message) = if credential_state == "passphrase_missing" {
                (
                    PASSPHRASE_REQUIRED_ERROR,
                    "缺少加密口令，已暂停自动备份，请前往设置重新填写",
                )
            } else {
                (
                    CREDENTIAL_NOT_FOUND_ERROR,
                    "缺少云端备份密码，已暂停自动备份，请前往设置重新填写",
                )
            };
            pause_config(
                service,
                &conn,
                &config,
                credential_state,
                last_error,
                message,
                &now_str,
            )?;
            continue;
        }

        let existing = config::get_status_row(&conn, &config.id)?;
        let last_success = existing
            .as_ref()
            .and_then(|row| row.last_success_at.as_deref())
            .and_then(parse_timestamp);
        let next_dt = compute_next_run_at(last_success, config.interval_minutes, now);
        let next_run_str = Some(format_timestamp(next_dt));
        save_status(
            &conn,
            &CloudBackupStatus {
                config_id: config.id.clone(),
                last_attempt_at: existing
                    .as_ref()
                    .and_then(|row| row.last_attempt_at.clone()),
                last_success_at: existing
                    .as_ref()
                    .and_then(|row| row.last_success_at.clone()),
                last_fingerprint: existing
                    .as_ref()
                    .and_then(|row| row.last_fingerprint.clone()),
                last_error: existing.as_ref().and_then(|row| row.last_error.clone()),
                next_run_at: next_run_str.clone(),
                retry_count: existing.as_ref().map(|row| row.retry_count).unwrap_or(0),
                updated_at: now_str.clone(),
            },
        )?;
        service.events.emit_status(&CloudBackupStatusEvent {
            config_id: config.id.clone(),
            enabled: true,
            credential_state: "ok".to_string(),
            next_run_at: next_run_str,
            message: "下次自动备份时间已更新".to_string(),
        });

        if let Some(device_id) = config::read_device_id(&conn)?
            .filter(|value| !value.trim().is_empty())
        {
            if let Ok(password) = service.load_webdav_password(&config) {
                if let Ok(storage) = service.storage_for_config(&config, password.as_deref()) {
                    if let Ok(prefix) = layout::device_prefix(&config.remote_path, &device_id) {
                        let _ = cleanup_orphan_tmp_files_24h(storage.as_ref(), &prefix, now);
                    }
                }
            }
        }
    }
    Ok(())
}

/// 调度检查一次：凭据缺失会暂停配置并发事件；到期任务按 trigger 启动。
pub(crate) fn tick(
    service: &CloudBackupService,
    trigger: &str,
    blocking: bool,
) -> Result<(), String> {
    if service.is_busy() {
        return Ok(());
    }
    let conn = service.open_db()?;
    let configs = config::list_configs(&conn)?;
    for config in configs {
        if service.is_busy() {
            break;
        }
        if !config.enabled {
            continue;
        }
        let now = service.clock.now();
        let now_str = format_timestamp(now);
        let credential_state = match config::credential_state_for_config(
            &config,
            service.credentials.as_ref(),
        ) {
            Ok(state) => state,
            Err(_) => {
                pause_config(
                    service,
                    &conn,
                    &config,
                    "password_missing",
                    CREDENTIAL_STORE_FAILED_ERROR,
                    "系统凭据库不可用，已暂停自动备份，请检查系统凭据服务",
                    &now_str,
                )?;
                continue;
            }
        };
        if credential_state != "ok" {
            let (last_error, message) = if credential_state == "passphrase_missing" {
                (
                    PASSPHRASE_REQUIRED_ERROR,
                    "缺少加密口令，已暂停自动备份，请前往设置重新填写",
                )
            } else {
                (
                    CREDENTIAL_NOT_FOUND_ERROR,
                    "缺少云端备份密码，已暂停自动备份，请前往设置重新填写",
                )
            };
            pause_config(
                service,
                &conn,
                &config,
                credential_state,
                last_error,
                message,
                &now_str,
            )?;
            continue;
        }

        let existing = config::get_status_row(&conn, &config.id)?;
        let next_dt = match existing
            .as_ref()
            .and_then(|row| row.next_run_at.as_deref())
            .and_then(parse_timestamp)
        {
            Some(dt) => dt,
            None => {
                let last_success = existing
                    .as_ref()
                    .and_then(|row| row.last_success_at.as_deref())
                    .and_then(parse_timestamp);
                let computed = compute_next_run_at(last_success, config.interval_minutes, now);
                let computed_str = Some(format_timestamp(computed));
                save_status(
                    &conn,
                    &CloudBackupStatus {
                        config_id: config.id.clone(),
                        last_attempt_at: existing
                            .as_ref()
                            .and_then(|row| row.last_attempt_at.clone()),
                        last_success_at: existing
                            .as_ref()
                            .and_then(|row| row.last_success_at.clone()),
                        last_fingerprint: existing
                            .as_ref()
                            .and_then(|row| row.last_fingerprint.clone()),
                        last_error: existing.as_ref().and_then(|row| row.last_error.clone()),
                        next_run_at: computed_str.clone(),
                        retry_count: existing.as_ref().map(|row| row.retry_count).unwrap_or(0),
                        updated_at: now_str.clone(),
                    },
                )?;
                service.events.emit_status(&CloudBackupStatusEvent {
                    config_id: config.id.clone(),
                    enabled: true,
                    credential_state: "ok".to_string(),
                    next_run_at: computed_str,
                    message: "下次自动备份时间已更新".to_string(),
                });
                computed
            }
        };
        if next_dt > now {
            continue;
        }
        let retry_count = existing.as_ref().map(|row| row.retry_count).unwrap_or(0);
        let run_trigger = if retry_count > 0 {
            TRIGGER_RETRY
        } else if trigger == TRIGGER_STARTUP {
            TRIGGER_STARTUP
        } else {
            TRIGGER_SCHEDULE
        };
        let config_id = config.id.clone();
        if blocking {
            match service.run_backup_blocking(&config_id, run_trigger, false, None) {
                Ok(_) => {}
                Err(error) if error.starts_with("CLOUD_BUSY:") => {}
                Err(_) => {}
            }
        } else {
            match service.start_backup_async(&config_id, run_trigger, false, None) {
                Ok(_) => {}
                Err(_) => {}
            }
        }
    }
    Ok(())
}

fn wait_or_stopped(stop: &Arc<(Mutex<bool>, Condvar)>, duration: StdDuration) -> bool {
    let (lock, condition) = &**stop;
    let guard = lock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if *guard {
        return true;
    }
    let (guard, _) = condition
        .wait_timeout_while(guard, duration, |stopped| !*stopped)
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard
}

pub(crate) struct SchedulerHandle {
    stop: Arc<(Mutex<bool>, Condvar)>,
    join: Option<thread::JoinHandle<()>>,
}

impl SchedulerHandle {
    /// 启动后台调度线程：延迟 60 秒首次检查，之后每 60 秒检查一次
    pub(crate) fn spawn(service: CloudBackupService) -> Self {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let stop_for_thread = stop.clone();
        let join = thread::Builder::new()
            .name("cloud-backup-scheduler".to_string())
            .spawn(move || {
                let _ = startup_recovery(&service);
                if wait_or_stopped(
                    &stop_for_thread,
                    StdDuration::from_secs(STARTUP_DELAY_SECONDS.max(0) as u64),
                ) {
                    return;
                }
                let _ = tick(&service, TRIGGER_STARTUP, false);
                loop {
                    if wait_or_stopped(
                        &stop_for_thread,
                        StdDuration::from_secs(CHECK_INTERVAL_SECONDS.max(0) as u64),
                    ) {
                        break;
                    }
                    let _ = tick(&service, TRIGGER_SCHEDULE, false);
                }
            })
            .ok();
        Self { stop, join }
    }

    pub(crate) fn stop(&self) {
        let (lock, condition) = &*self.stop;
        let mut stopped = lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *stopped = true;
        condition.notify_all();
    }
}

impl Drop for SchedulerHandle {
    fn drop(&mut self) {
        self.stop();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

pub(crate) fn describe_missing_config_error() -> String {
    CLOUD_BACKUP_NOT_CONFIGURED_ERROR.to_string()
}

pub(crate) fn cleanup_orphan_tmp_for_config(
    service: &CloudBackupService,
    config: &crate::models::cloud_backup::CloudBackupConfig,
    storage: &dyn RemoteStorage,
    now: DateTime<Utc>,
) -> Result<usize, String> {
    let conn = service.open_db()?;
    let Some(device_id) = config::read_device_id(&conn)?.filter(|value| !value.trim().is_empty())
    else {
        return Ok(0);
    };
    let prefix = layout::device_prefix(&config.remote_path, &device_id)?;
    let report = cleanup_orphan_tmp_files_24h(storage, &prefix, now)?;
    Ok(report.deleted.len())
}
