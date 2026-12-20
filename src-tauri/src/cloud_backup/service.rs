#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use tauri::Emitter;
use uuid::Uuid;

use crate::cloud_backup::clock::Clock;
use crate::cloud_backup::config;
use crate::cloud_backup::crypto::{
    self, is_cancelled_error, CryptoProgress, ENCRYPTION_FAILED_ERROR, PASSPHRASE_REQUIRED_ERROR,
    PROGRESS_THROTTLE_BYTES, SNAPSHOT_CORRUPTED_ERROR,
};
use crate::cloud_backup::errors::{
    sanitize_error, validation_error, CLOUD_BACKUP_NOT_CONFIGURED_ERROR,
    CREDENTIAL_NOT_FOUND_ERROR, SNAPSHOT_NOT_FOUND_ERROR, UNSUPPORTED_PROVIDER_ERROR,
};
use crate::cloud_backup::remote::folder::FolderRemoteStorage;
use crate::cloud_backup::remote::layout;
use crate::cloud_backup::remote::manifest;
use crate::cloud_backup::remote::memory::MemoryRemoteStorage;
use crate::cloud_backup::remote::retention::prune_device_snapshots;
use crate::cloud_backup::remote::webdav::WebDavRemoteStorage;
use crate::cloud_backup::remote::{is_missing_remote_error, RemoteStorage};
use crate::cloud_backup::scheduler;
use crate::cloud_backup::snapshot::{
    self, SnapshotOutcome, SnapshotRequest, CLOUD_BUSY_ERROR,
};
use crate::models::cloud_backup::{
    CloudBackupActiveTask, CloudBackupCancelResult, CloudBackupConfig,
    CloudBackupConnectionTestResult, CloudBackupFinishedEvent, CloudBackupManifestEntry,
    CloudBackupProgressEvent, CloudBackupRunStartResult, CloudBackupSnapshotMeta,
    CloudBackupStatus, CloudBackupStatusEvent, RemoteCloudBackupDevice, RemoteCloudBackupList,
    SaveCloudBackupConfigInput,
};

pub(crate) const PROGRESS_EVENT: &str = "cloud-backup://progress";
pub(crate) const FINISHED_EVENT: &str = "cloud-backup://finished";
pub(crate) const STATUS_EVENT: &str = "cloud-backup://status";
pub(crate) const RECENT_RUNS_LIMIT: i64 = 50;

pub(crate) const TRIGGER_MANUAL: &str = "manual";
pub(crate) const TRIGGER_STARTUP: &str = "startup";
pub(crate) const TRIGGER_SCHEDULE: &str = "schedule";
pub(crate) const TRIGGER_RETRY: &str = "retry";

pub(crate) const RUN_RUNNING: &str = "running";
pub(crate) const RUN_SUCCEEDED: &str = "succeeded";
pub(crate) const RUN_FAILED: &str = "failed";
pub(crate) const RUN_SKIPPED: &str = "skipped";
pub(crate) const RUN_CANCELLED: &str = "cancelled";

pub(crate) const TASK_BACKUP: &str = "backup";
pub(crate) const TASK_RESTORE: &str = "restore";

const PHASE_NAMES: &[&str] = &[
    "preparing",
    "downloading",
    "snapshot",
    "encrypt",
    "upload",
    "manifest",
    "prune",
    "restoring",
];

pub(crate) trait CloudBackupEventSink: Send + Sync {
    fn emit_progress(&self, event: &CloudBackupProgressEvent);
    fn emit_finished(&self, event: &CloudBackupFinishedEvent);
    fn emit_status(&self, event: &CloudBackupStatusEvent);
}

pub(crate) struct NoopCloudBackupEventSink;

impl CloudBackupEventSink for NoopCloudBackupEventSink {
    fn emit_progress(&self, _event: &CloudBackupProgressEvent) {}

    fn emit_finished(&self, _event: &CloudBackupFinishedEvent) {}

    fn emit_status(&self, _event: &CloudBackupStatusEvent) {}
}

pub(crate) struct TauriCloudBackupEventSink {
    app: tauri::AppHandle,
}

impl TauriCloudBackupEventSink {
    pub(crate) fn new(app: tauri::AppHandle) -> Self {
        Self { app }
    }
}

impl CloudBackupEventSink for TauriCloudBackupEventSink {
    fn emit_progress(&self, event: &CloudBackupProgressEvent) {
        let _ = self.app.emit(PROGRESS_EVENT, event);
    }

    fn emit_finished(&self, event: &CloudBackupFinishedEvent) {
        let _ = self.app.emit(FINISHED_EVENT, event);
    }

    fn emit_status(&self, event: &CloudBackupStatusEvent) {
        let _ = self.app.emit(STATUS_EVENT, event);
    }
}

#[derive(Default)]
pub(crate) struct RecordingCloudBackupEventSink {
    progress: Mutex<Vec<CloudBackupProgressEvent>>,
    finished: Mutex<Vec<CloudBackupFinishedEvent>>,
    status: Mutex<Vec<CloudBackupStatusEvent>>,
}

impl RecordingCloudBackupEventSink {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn progress_events(&self) -> Vec<CloudBackupProgressEvent> {
        self.progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn finished_events(&self) -> Vec<CloudBackupFinishedEvent> {
        self.finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn status_events(&self) -> Vec<CloudBackupStatusEvent> {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl CloudBackupEventSink for RecordingCloudBackupEventSink {
    fn emit_progress(&self, event: &CloudBackupProgressEvent) {
        self.progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event.clone());
    }

    fn emit_finished(&self, event: &CloudBackupFinishedEvent) {
        self.finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event.clone());
    }

    fn emit_status(&self, event: &CloudBackupStatusEvent) {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event.clone());
    }
}

pub(crate) trait RemoteStorageProvider: Send + Sync {
    fn create_storage(
        &self,
        config: &CloudBackupConfig,
        password: Option<&str>,
    ) -> Result<Arc<dyn RemoteStorage>, String>;
}

pub(crate) struct DefaultRemoteStorageProvider;

impl RemoteStorageProvider for DefaultRemoteStorageProvider {
    fn create_storage(
        &self,
        config: &CloudBackupConfig,
        password: Option<&str>,
    ) -> Result<Arc<dyn RemoteStorage>, String> {
        match config.provider.trim() {
            "folder" => {
                let storage = FolderRemoteStorage::new(PathBuf::from(config.endpoint.trim()))?;
                Ok(Arc::new(storage))
            }
            "webdav" => {
                let password = password.ok_or_else(|| CREDENTIAL_NOT_FOUND_ERROR.to_string())?;
                let storage = WebDavRemoteStorage::new(
                    config.endpoint.trim(),
                    config
                        .username
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty()),
                    password,
                    config.allow_insecure_http,
                    config.timeout_ms.max(1) as u64,
                )?;
                Ok(Arc::new(storage))
            }
            _ => Err(UNSUPPORTED_PROVIDER_ERROR.to_string()),
        }
    }
}

pub(crate) struct FixedRemoteStorageProvider {
    storage: Arc<dyn RemoteStorage>,
}

impl FixedRemoteStorageProvider {
    pub(crate) fn new(storage: Arc<dyn RemoteStorage>) -> Self {
        Self { storage }
    }

    pub(crate) fn memory() -> (Self, Arc<MemoryRemoteStorage>) {
        let storage = Arc::new(MemoryRemoteStorage::new());
        (
            Self {
                storage: storage.clone(),
            },
            storage,
        )
    }
}

impl RemoteStorageProvider for FixedRemoteStorageProvider {
    fn create_storage(
        &self,
        _config: &CloudBackupConfig,
        _password: Option<&str>,
    ) -> Result<Arc<dyn RemoteStorage>, String> {
        Ok(self.storage.clone())
    }
}

struct ActiveTaskState {
    run_id: String,
    kind: String,
    config_id: String,
    phase: String,
    started_at: String,
    cancellable: bool,
    cancel: Arc<AtomicBool>,
}

pub(crate) struct FlightGuard {
    active: Arc<Mutex<Option<ActiveTaskState>>>,
    run_id: String,
    cancel: Arc<AtomicBool>,
}

impl FlightGuard {
    pub(crate) fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub(crate) fn set_phase(&self, phase: &str) {
        let mut guard = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(task) = guard.as_mut() {
            if task.run_id == self.run_id {
                task.phase = phase.to_string();
            }
        }
    }

    pub(crate) fn set_cancellable(&self, cancellable: bool, phase: &str) {
        let mut guard = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(task) = guard.as_mut() {
            if task.run_id == self.run_id {
                task.phase = phase.to_string();
                task.cancellable = cancellable;
            }
        }
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        let mut guard = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(task) = guard.as_ref() {
            if task.run_id == self.run_id {
                *guard = None;
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct CloudBackupService {
    pub(crate) db_path: PathBuf,
    pub(crate) cache_dir: PathBuf,
    pub(crate) credentials: Arc<dyn crate::rag::credentials::CredentialStore>,
    pub(crate) events: Arc<dyn CloudBackupEventSink>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) storage_provider: Arc<dyn RemoteStorageProvider>,
    active: Arc<Mutex<Option<ActiveTaskState>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BackupRunOutcome {
    pub run_id: String,
    pub status: String,
    pub snapshot: Option<CloudBackupSnapshotMeta>,
    pub error: Option<String>,
}

struct PreparedBackup {
    config: CloudBackupConfig,
    storage: Arc<dyn RemoteStorage>,
    password: Option<String>,
    passphrase: String,
}

enum RunResult {
    Succeeded {
        meta: CloudBackupSnapshotMeta,
        file_key: String,
        meta_key: String,
        prune_error: Option<String>,
    },
    Skipped {
        fingerprint: String,
    },
    Cancelled {
        committed: Option<(CloudBackupSnapshotMeta, String, String)>,
    },
}

impl CloudBackupService {
    pub(crate) fn new(
        db_path: PathBuf,
        cache_dir: PathBuf,
        credentials: Arc<dyn crate::rag::credentials::CredentialStore>,
        events: Arc<dyn CloudBackupEventSink>,
        clock: Arc<dyn Clock>,
        storage_provider: Arc<dyn RemoteStorageProvider>,
    ) -> Self {
        Self {
            db_path,
            cache_dir,
            credentials,
            events,
            clock,
            storage_provider,
            active: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn with_defaults(
        db_path: PathBuf,
        cache_dir: PathBuf,
        credentials: Arc<dyn crate::rag::credentials::CredentialStore>,
        events: Arc<dyn CloudBackupEventSink>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self::new(
            db_path,
            cache_dir,
            credentials,
            events,
            clock,
            Arc::new(DefaultRemoteStorageProvider),
        )
    }

    pub(crate) fn open_db(&self) -> Result<Connection, String> {
        crate::db::open_connection(&self.db_path)
    }

    pub(crate) fn active_task(&self) -> Option<CloudBackupActiveTask> {
        let guard = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.as_ref().map(|task| CloudBackupActiveTask {
            run_id: task.run_id.clone(),
            kind: task.kind.clone(),
            phase: task.phase.clone(),
            started_at: task.started_at.clone(),
            cancellable: task.cancellable,
        })
    }

    pub(crate) fn active_task_config_id(&self) -> Option<String> {
        let guard = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.as_ref().map(|task| task.config_id.clone())
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    pub(crate) fn acquire_flight(
        &self,
        kind: &str,
        run_id: &str,
        config_id: &str,
        cancellable: bool,
        started_dt: DateTime<Utc>,
    ) -> Result<FlightGuard, String> {
        let mut guard = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.is_some() {
            return Err(CLOUD_BUSY_ERROR.to_string());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *guard = Some(ActiveTaskState {
            run_id: run_id.to_string(),
            kind: kind.to_string(),
            config_id: config_id.to_string(),
            phase: "preparing".to_string(),
            started_at: format_timestamp(started_dt),
            cancellable,
            cancel: cancel.clone(),
        });
        Ok(FlightGuard {
            active: self.active.clone(),
            run_id: run_id.to_string(),
            cancel,
        })
    }

    pub(crate) fn load_webdav_password(
        &self,
        config: &CloudBackupConfig,
    ) -> Result<Option<String>, String> {
        if config.provider.trim() != "webdav" {
            return Ok(None);
        }
        let Some(key_ref) = config
            .password_ref
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Err(CREDENTIAL_NOT_FOUND_ERROR.to_string());
        };
        match self.credentials.get_secret(key_ref)? {
            Some(secret) if !secret.trim().is_empty() => Ok(Some(secret)),
            _ => Err(CREDENTIAL_NOT_FOUND_ERROR.to_string()),
        }
    }

    pub(crate) fn resolve_passphrase(
        &self,
        config: &CloudBackupConfig,
        override_passphrase: Option<&str>,
    ) -> Result<String, String> {
        if let Some(value) = override_passphrase.map(str::trim).filter(|v| !v.is_empty()) {
            return Ok(value.to_string());
        }
        let Some(key_ref) = config
            .passphrase_ref
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Err(PASSPHRASE_REQUIRED_ERROR.to_string());
        };
        match self.credentials.get_secret(key_ref)? {
            Some(secret) if !secret.trim().is_empty() => Ok(secret.trim().to_string()),
            _ => Err(PASSPHRASE_REQUIRED_ERROR.to_string()),
        }
    }

    pub(crate) fn storage_for_config(
        &self,
        config: &CloudBackupConfig,
        password: Option<&str>,
    ) -> Result<Arc<dyn RemoteStorage>, String> {
        self.storage_provider.create_storage(config, password)
    }

    fn prepare_backup(
        &self,
        config_id: &str,
        trigger: &str,
        passphrase: Option<&str>,
    ) -> Result<PreparedBackup, String> {
        if !matches!(
            trigger,
            TRIGGER_MANUAL | TRIGGER_STARTUP | TRIGGER_SCHEDULE | TRIGGER_RETRY
        ) {
            return Err(validation_error("运行触发方式不合法"));
        }
        let config_id = config_id.trim();
        if config_id.is_empty() {
            return Err(validation_error("配置 ID 不能为空"));
        }
        let conn = self.open_db()?;
        let config = config::get_config_by_id(&conn, config_id)?
            .ok_or_else(|| CLOUD_BACKUP_NOT_CONFIGURED_ERROR.to_string())?;
        let password = self.load_webdav_password(&config)?;
        let passphrase = self.resolve_passphrase(&config, passphrase)?;
        let storage = self.storage_for_config(&config, password.as_deref())?;
        Ok(PreparedBackup {
            config,
            storage,
            password,
            passphrase,
        })
    }

    /// 立即启动手动备份，返回 run_id；实际任务在后台线程执行
    pub(crate) fn start_backup_async(
        &self,
        config_id: &str,
        trigger: &str,
        force: bool,
        passphrase: Option<String>,
    ) -> Result<CloudBackupRunStartResult, String> {
        if self.is_busy() {
            return Err(CLOUD_BUSY_ERROR.to_string());
        }
        let prepared = self.prepare_backup(config_id, trigger, passphrase.as_deref())?;
        let run_id = Uuid::new_v4().to_string();
        let started_dt = self.clock.now();
        let started_at = format_timestamp(started_dt);
        let guard = self.acquire_flight(
            TASK_BACKUP,
            &run_id,
            &prepared.config.id,
            true,
            started_dt,
        )?;
        {
            let conn = self.open_db()?;
            insert_run(&conn, &run_id, &prepared.config.id, trigger, &started_at)?;
        }
        let service = self.clone();
        let run_id_for_thread = run_id.clone();
        let trigger_owned = trigger.to_string();
        let started_at_for_thread = started_at.clone();
        let error_config_id = prepared.config.id.clone();
        let error_password = prepared.password.clone().unwrap_or_default();
        let spawn_result = thread::Builder::new()
            .name("cloud-backup-run".to_string())
            .spawn(move || {
                let guard_owned = guard;
                let _ = service.execute_backup(
                    &guard_owned,
                    prepared,
                    &run_id_for_thread,
                    &trigger_owned,
                    force,
                    started_dt,
                    &started_at_for_thread,
                );
            });
        if let Err(error) = spawn_result {
            let message = format!("启动云端备份线程失败：{error}");
            let finished_dt = self.clock.now();
            let finished_at = format_timestamp(finished_dt);
            let duration_ms = (finished_dt - started_dt).num_milliseconds().max(0);
            let sanitized = sanitize_error(
                &message,
                &[
                    passphrase.as_deref().unwrap_or_default(),
                    &error_password,
                ],
            );
            let conn = self.open_db()?;
            let _ = finalize_run_only(
                &conn,
                &run_id,
                RUN_FAILED,
                None,
                None,
                None,
                duration_ms,
                Some(&sanitized),
                &finished_at,
            );
            self.events.emit_finished(&CloudBackupFinishedEvent {
                config_id: error_config_id,
                run_id: run_id.clone(),
                status: RUN_FAILED.to_string(),
                snapshot: None,
                error: Some(sanitized.clone()),
            });
            return Err(sanitized);
        }
        Ok(CloudBackupRunStartResult { run_id })
    }

    /// 同步执行一次备份（调度器与测试使用）；执行失败会被记录并返回 Err
    pub(crate) fn run_backup_blocking(
        &self,
        config_id: &str,
        trigger: &str,
        force: bool,
        passphrase: Option<&str>,
    ) -> Result<BackupRunOutcome, String> {
        if self.is_busy() {
            return Err(CLOUD_BUSY_ERROR.to_string());
        }
        let prepared = self.prepare_backup(config_id, trigger, passphrase)?;
        let run_id = Uuid::new_v4().to_string();
        let started_dt = self.clock.now();
        let started_at = format_timestamp(started_dt);
        let guard = self.acquire_flight(
            TASK_BACKUP,
            &run_id,
            &prepared.config.id,
            true,
            started_dt,
        )?;
        {
            let conn = self.open_db()?;
            insert_run(&conn, &run_id, &prepared.config.id, trigger, &started_at)?;
        }
        let result = self.execute_backup(
            &guard,
            prepared,
            &run_id,
            trigger,
            force,
            started_dt,
            &started_at,
        );
        drop(guard);
        result
    }

    fn execute_backup(
        &self,
        guard: &FlightGuard,
        prepared: PreparedBackup,
        run_id: &str,
        _trigger: &str,
        force: bool,
        started_dt: DateTime<Utc>,
        started_at: &str,
    ) -> Result<BackupRunOutcome, String> {
        let config = prepared.config.clone();
        let cancel = guard.cancel_flag();
        let password_secret = prepared.password.clone().unwrap_or_default();
        let passphrase_secret = prepared.passphrase.clone();
        let secrets: [&str; 2] = [&password_secret, &passphrase_secret];

        guard.set_phase("preparing");
        let run_attempt = (|| -> Result<RunResult, String> {
            let conn = self.open_db()?;
            config::ensure_device_identity(&conn, started_at)?;
            let device_id = config::read_device_id(&conn)?
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| validation_error("设备 ID 未初始化"))?;
            let device_label = config::read_device_label(&conn)?
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(config::default_device_label);
            let last_fingerprint = config::get_status_row(&conn, &config.id)?
                .and_then(|status| status.last_fingerprint);
            drop(conn);

            guard.set_phase("snapshot");
            emit_phase_start(
                &*self.events,
                &config.id,
                run_id,
                "snapshot",
                "正在生成快照",
            );
            if cancel.load(Ordering::SeqCst) {
                return Ok(RunResult::Cancelled { committed: None });
            }
            let request = SnapshotRequest {
                include_rag_index: config.include_rag_index,
                device_id: device_id.clone(),
                device_label: device_label.clone(),
                force,
                last_fingerprint: last_fingerprint.clone(),
            };
            let outcome = snapshot::create_snapshot(&self.db_path, &self.cache_dir, &request)?;
            let mut draft = match outcome {
                SnapshotOutcome::Skipped { content_fingerprint } => {
                    return Ok(RunResult::Skipped {
                        fingerprint: content_fingerprint,
                    });
                }
                SnapshotOutcome::Ready(draft) => draft,
            };
            if cancel.load(Ordering::SeqCst) {
                return Ok(RunResult::Cancelled { committed: None });
            }

            guard.set_phase("encrypt");
            let snapshot_size = fs::metadata(draft.path()).map(|m| m.len()).unwrap_or(0);
            let mut encrypt_progress = PhaseProgress::start(
                &*self.events,
                &config.id,
                run_id,
                "encrypt",
                "正在加密快照",
                snapshot_size,
            );
            let snapshot_path = draft.path().to_path_buf();
            let encrypted = {
                let cancel_flag = cancel.clone();
                let cancel_fn = move || cancel_flag.load(Ordering::SeqCst);
                let mut on_progress =
                    |progress: CryptoProgress| {
                        encrypt_progress.report(progress.processed_bytes, progress.total_bytes);
                    };
                crypto::encrypt_snapshot(
                    &snapshot_path,
                    &mut draft.meta,
                    &self.cache_dir,
                    &prepared.passphrase,
                    &cancel_fn,
                    &mut on_progress,
                )
            };
            let encrypted = match encrypted {
                Ok(file) => file,
                Err(error) if is_cancelled_error(&error) => {
                    return Ok(RunResult::Cancelled { committed: None });
                }
                Err(error) => return Err(error),
            };
            encrypt_progress.finish(encrypted.size_bytes);
            if cancel.load(Ordering::SeqCst) {
                return Ok(RunResult::Cancelled { committed: None });
            }

            let meta = draft.meta.clone();
            let file_name = meta
                .file
                .rsplit('/')
                .next()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| validation_error("快照文件名不合法"))?
                .to_string();
            let file_stem = file_name
                .strip_suffix(layout::SNAPSHOT_CIPHERTEXT_SUFFIX)
                .ok_or_else(|| validation_error("快照文件扩展名不合法"))?;
            let meta_name = format!("{file_stem}{}", layout::SNAPSHOT_META_SUFFIX);
            let meta_relative_key = format!("{}/{}", layout::SNAPSHOTS_DIR_NAME, meta_name);
            let file_key =
                layout::device_snapshot_key(&config.remote_path, &device_id, &file_name)?;
            let meta_key =
                layout::device_snapshot_key(&config.remote_path, &device_id, &meta_name)?;

            guard.set_phase("upload");
            let snapshots_prefix =
                layout::device_snapshots_prefix(&config.remote_path, &device_id)?;
            prepared.storage.create_dir_all(&snapshots_prefix)?;
            let mut upload_progress = PhaseProgress::start(
                &*self.events,
                &config.id,
                run_id,
                "upload",
                "正在上传快照",
                encrypted.size_bytes,
            );
            {
                let file = File::open(encrypted.path())
                    .map_err(|_| ENCRYPTION_FAILED_ERROR.to_string())?;
                let mut on_progress = |processed: u64, total: u64| {
                    upload_progress.report(processed, total);
                };
                let mut reader =
                    ProgressReader::new(file, encrypted.size_bytes, &mut on_progress);
                prepared.storage.write_atomic(&file_key, &mut reader)?;
            }
            upload_progress.finish(encrypted.size_bytes);
            let meta_bytes = manifest::serialize_meta(&meta)?;
            prepared.storage.write_bytes_atomic(&meta_key, &meta_bytes)?;
            if cancel.load(Ordering::SeqCst) {
                return Ok(RunResult::Cancelled { committed: None });
            }

            guard.set_phase("manifest");
            emit_phase_start(
                &*self.events,
                &config.id,
                run_id,
                "manifest",
                "正在更新云端清单",
            );
            let manifest_now = self.clock.now();
            let loaded = manifest::load_manifest_or_rebuild(
                prepared.storage.as_ref(),
                &config.remote_path,
                &device_id,
                &device_label,
                manifest_now,
            )?;
            let mut remote_manifest = loaded.manifest;
            remote_manifest.device_label = device_label.clone();
            remote_manifest.updated_at = format_timestamp(manifest_now);
            let entry = CloudBackupManifestEntry::from_meta(&meta, &meta_relative_key);
            remote_manifest.snapshots.retain(|item| item.id != entry.id);
            remote_manifest.snapshots.insert(0, entry);
            manifest::save_manifest(prepared.storage.as_ref(), &config.remote_path, &remote_manifest)?;

            let committed = Some((meta.clone(), file_key.clone(), meta_key.clone()));
            if cancel.load(Ordering::SeqCst) {
                let conn = self.open_db()?;
                upsert_snapshot_cache(
                    &conn,
                    &config.id,
                    &meta,
                    &file_key,
                    &meta_key,
                    &format_timestamp(manifest_now),
                )?;
                return Ok(RunResult::Cancelled { committed });
            }

            guard.set_phase("prune");
            emit_phase_start(
                &*self.events,
                &config.id,
                run_id,
                "prune",
                "正在清理过期快照",
            );
            let prune_now = self.clock.now();
            let prune_report = prune_device_snapshots(
                prepared.storage.as_ref(),
                &config.remote_path,
                &device_id,
                &mut remote_manifest,
                config.retention_count,
                config.retention_days,
                prune_now,
                true,
            );
            let prune_error = if prune_report.errors.is_empty() {
                None
            } else {
                Some(format!(
                    "清理远端旧快照失败：{}",
                    prune_report.errors.join("；")
                ))
            };
            let conn = self.open_db()?;
            upsert_snapshot_cache(
                &conn,
                &config.id,
                &meta,
                &file_key,
                &meta_key,
                &format_timestamp(prune_now),
            )?;
            for snapshot_id in &prune_report.deleted_snapshot_ids {
                conn.execute(
                    "DELETE FROM cloud_backup_snapshots WHERE config_id = ?1 AND snapshot_id = ?2",
                    params![config.id, snapshot_id],
                )
                .map_err(db_error)?;
            }
            if cancel.load(Ordering::SeqCst) {
                return Ok(RunResult::Cancelled { committed });
            }
            Ok(RunResult::Succeeded {
                meta,
                file_key,
                meta_key,
                prune_error,
            })
        })();

        let finished_dt = self.clock.now();
        let finished_at = format_timestamp(finished_dt);
        let duration_ms = (finished_dt - started_dt).num_milliseconds().max(0);

        match run_attempt {
            Ok(RunResult::Succeeded {
                meta,
                file_key,
                meta_key,
                prune_error,
            }) => {
                let conn = self.open_db()?;
                finalize_run_only(
                    &conn,
                    run_id,
                    RUN_SUCCEEDED,
                    Some(&meta.id),
                    Some(&file_key),
                    Some(meta.size_bytes),
                    duration_ms,
                    prune_error.as_deref(),
                    &finished_at,
                )?;
                trim_runs(&conn, &config.id)?;
                let existing = config::get_status_row(&conn, &config.id)?;
                let next_run_at = scheduler::compute_next_run_at(
                    Some(finished_dt),
                    config.interval_minutes,
                    finished_dt,
                );
                let next_run_string = Some(format_timestamp(next_run_at));
                save_status(
                    &conn,
                    &CloudBackupStatus {
                        config_id: config.id.clone(),
                        last_attempt_at: Some(started_at.to_string()),
                        last_success_at: Some(finished_at.clone()),
                        last_fingerprint: Some(meta.content_fingerprint.clone()),
                        last_error: None,
                        next_run_at: next_run_string.clone(),
                        retry_count: 0,
                        updated_at: finished_at.clone(),
                    },
                )?;
                let _ = (existing, meta_key);
                self.events.emit_finished(&CloudBackupFinishedEvent {
                    config_id: config.id.clone(),
                    run_id: run_id.to_string(),
                    status: RUN_SUCCEEDED.to_string(),
                    snapshot: Some(meta.clone()),
                    error: None,
                });
                self.emit_status_message(
                    &conn,
                    &config.id,
                    next_run_string,
                    "下次自动备份时间已更新",
                );
                Ok(BackupRunOutcome {
                    run_id: run_id.to_string(),
                    status: RUN_SUCCEEDED.to_string(),
                    snapshot: Some(meta),
                    error: None,
                })
            }
            Ok(RunResult::Skipped { fingerprint }) => {
                let conn = self.open_db()?;
                finalize_run_only(
                    &conn,
                    run_id,
                    RUN_SKIPPED,
                    None,
                    None,
                    None,
                    duration_ms,
                    None,
                    &finished_at,
                )?;
                trim_runs(&conn, &config.id)?;
                let existing = config::get_status_row(&conn, &config.id)?;
                let next_dt = finished_dt + Duration::minutes(config.interval_minutes.max(1));
                let next_run_string = Some(format_timestamp(next_dt));
                save_status(
                    &conn,
                    &CloudBackupStatus {
                        config_id: config.id.clone(),
                        last_attempt_at: Some(started_at.to_string()),
                        last_success_at: existing.as_ref().and_then(|status| status.last_success_at.clone()),
                        last_fingerprint: Some(fingerprint),
                        last_error: None,
                        next_run_at: next_run_string.clone(),
                        retry_count: 0,
                        updated_at: finished_at.clone(),
                    },
                )?;
                self.events.emit_finished(&CloudBackupFinishedEvent {
                    config_id: config.id.clone(),
                    run_id: run_id.to_string(),
                    status: RUN_SKIPPED.to_string(),
                    snapshot: None,
                    error: None,
                });
                self.emit_status_message(
                    &conn,
                    &config.id,
                    next_run_string,
                    "内容未变化，已跳过本次备份",
                );
                Ok(BackupRunOutcome {
                    run_id: run_id.to_string(),
                    status: RUN_SKIPPED.to_string(),
                    snapshot: None,
                    error: None,
                })
            }
            Ok(RunResult::Cancelled { committed }) => {
                let conn = self.open_db()?;
                let (snapshot_id, remote_key, size_bytes) = match committed {
                    Some((meta, file_key, _)) => (
                        Some(meta.id),
                        Some(file_key),
                        Some(meta.size_bytes),
                    ),
                    None => (None, None, None),
                };
                finalize_run_only(
                    &conn,
                    run_id,
                    RUN_CANCELLED,
                    snapshot_id.as_deref(),
                    remote_key.as_deref(),
                    size_bytes,
                    duration_ms,
                    None,
                    &finished_at,
                )?;
                trim_runs(&conn, &config.id)?;
                let existing = config::get_status_row(&conn, &config.id)?;
                let latest_config = config::get_config_by_id(&conn, &config.id)?
                    .unwrap_or_else(|| config.clone());
                let next_run_string = if latest_config.enabled {
                    let last_success = existing
                        .as_ref()
                        .and_then(|status| status.last_success_at.as_deref())
                        .and_then(parse_timestamp);
                    Some(format_timestamp(scheduler::compute_next_run_at(
                        last_success,
                        latest_config.interval_minutes,
                        finished_dt,
                    )))
                } else {
                    existing.as_ref().and_then(|status| status.next_run_at.clone())
                };
                save_status(
                    &conn,
                    &CloudBackupStatus {
                        config_id: config.id.clone(),
                        last_attempt_at: Some(started_at.to_string()),
                        last_success_at: existing.as_ref().and_then(|status| status.last_success_at.clone()),
                        last_fingerprint: existing.as_ref().and_then(|status| status.last_fingerprint.clone()),
                        last_error: None,
                        next_run_at: next_run_string.clone(),
                        retry_count: 0,
                        updated_at: finished_at.clone(),
                    },
                )?;
                self.events.emit_finished(&CloudBackupFinishedEvent {
                    config_id: config.id.clone(),
                    run_id: run_id.to_string(),
                    status: RUN_CANCELLED.to_string(),
                    snapshot: None,
                    error: None,
                });
                self.emit_status_message(&conn, &config.id, next_run_string, "已取消本次备份");
                Ok(BackupRunOutcome {
                    run_id: run_id.to_string(),
                    status: RUN_CANCELLED.to_string(),
                    snapshot: None,
                    error: None,
                })
            }
            Err(error) => {
                let sanitized = sanitize_error(&error, &secrets);
                let conn = self.open_db()?;
                finalize_failed(
                    self,
                    &conn,
                    &config,
                    run_id,
                    started_dt,
                    started_at,
                    finished_dt,
                    &finished_at,
                    duration_ms,
                    &sanitized,
                )?;
                self.events.emit_finished(&CloudBackupFinishedEvent {
                    config_id: config.id.clone(),
                    run_id: run_id.to_string(),
                    status: RUN_FAILED.to_string(),
                    snapshot: None,
                    error: Some(sanitized.clone()),
                });
                Err(sanitized)
            }
        }
    }

    pub(crate) fn cancel_cloud_backup(
        &self,
        run_id: Option<&str>,
    ) -> Result<CloudBackupCancelResult, String> {
        let guard = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(task) = guard.as_ref() else {
            return Err(validation_error("当前没有正在运行的云端备份或恢复任务"));
        };
        if let Some(requested) = run_id.map(str::trim).filter(|value| !value.is_empty()) {
            if requested != task.run_id {
                return Err(validation_error("找不到对应的运行任务"));
            }
        }
        if !task.cancellable {
            return Err(validation_error("当前任务阶段暂不支持取消"));
        }
        task.cancel.store(true, Ordering::SeqCst);
        Ok(CloudBackupCancelResult {
            run_id: task.run_id.clone(),
            cancelling: true,
            status: "cancelling".to_string(),
        })
    }

    pub(crate) fn test_connection(
        &self,
        input: &SaveCloudBackupConfigInput,
        temp_password: Option<&str>,
    ) -> Result<CloudBackupConnectionTestResult, String> {
        let conn = self.open_db()?;
        let params = config::resolve_connection_test_params(
            &conn,
            self.credentials.as_ref(),
            &self.db_path,
            input,
            temp_password,
        )?;
        let storage: Arc<dyn RemoteStorage> = match params.provider.as_str() {
            "folder" => {
                let storage = FolderRemoteStorage::new(PathBuf::from(params.endpoint.trim()))?;
                Arc::new(storage)
            }
            "webdav" => {
                let password = params
                    .password
                    .as_deref()
                    .ok_or_else(|| CREDENTIAL_NOT_FOUND_ERROR.to_string())?;
                let storage = WebDavRemoteStorage::new(
                    params.endpoint.trim(),
                    params
                        .username
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty()),
                    password,
                    params.allow_insecure_http,
                    params.timeout_ms.max(1) as u64,
                )?;
                Arc::new(storage)
            }
            _ => return Err(UNSUPPORTED_PROVIDER_ERROR.to_string()),
        };
        let app_prefix = layout::remote_app_prefix(&params.remote_path)?;
        let device_prefix = layout::device_prefix(&params.remote_path, &params.device_id)?;
        let result = storage.test_connection(&app_prefix, &device_prefix)?;
        Ok(CloudBackupConnectionTestResult {
            ok: result.ok,
            latency_ms: result.latency_ms,
            message: result.message,
        })
    }

    pub(crate) fn list_remote_cloud_backups(
        &self,
        config_id: &str,
    ) -> Result<RemoteCloudBackupList, String> {
        let conn = self.open_db()?;
        let config = config::get_config_by_id(&conn, config_id.trim())?
            .ok_or_else(|| CLOUD_BACKUP_NOT_CONFIGURED_ERROR.to_string())?;
        let password = self.load_webdav_password(&config)?;
        let storage = self.storage_for_config(&config, password.as_deref())?;
        let current_device_id = config::read_device_id(&conn)?;
        let now = self.clock.now();
        let app_prefix = layout::remote_app_prefix(&config.remote_path)?;
        let devices_prefix = format!("{app_prefix}/devices");
        let device_entries = storage.list(&devices_prefix)?;
        let mut devices = Vec::new();
        for entry in device_entries {
            if !entry.is_dir {
                continue;
            }
            let Some(device_id) = entry
                .key
                .rsplit('/')
                .next()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            let is_current_device = current_device_id.as_deref() == Some(device_id);
            match manifest::load_device_snapshot_bundle(
                storage.as_ref(),
                &config.remote_path,
                device_id,
                "",
                now,
            ) {
                Ok(bundle) => {
                    let mut metas = bundle.metas;
                    metas.sort_by(|left, right| {
                        parse_timestamp(&right.created_at)
                            .cmp(&parse_timestamp(&left.created_at))
                            .then_with(|| right.id.cmp(&left.id))
                    });
                    let latest_backup_at = metas.first().map(|meta| meta.created_at.clone());
                    let device_label = if !bundle.manifest.device_label.trim().is_empty() {
                        bundle.manifest.device_label.trim().to_string()
                    } else if let Some(label) = metas
                        .first()
                        .map(|meta| meta.device_label.trim())
                        .filter(|label| !label.is_empty())
                    {
                        label.to_string()
                    } else {
                        device_id.to_string()
                    };
                    devices.push(RemoteCloudBackupDevice {
                        device_id: device_id.to_string(),
                        device_label,
                        snapshot_count: metas.len() as i64,
                        latest_backup_at,
                        is_current_device,
                        manifest_corrupt: bundle.manifest_corrupt,
                        warning: bundle.warning,
                        snapshots: metas,
                    });
                }
                Err(_) => {
                    devices.push(RemoteCloudBackupDevice {
                        device_id: device_id.to_string(),
                        device_label: device_id.to_string(),
                        snapshot_count: 0,
                        latest_backup_at: None,
                        is_current_device,
                        manifest_corrupt: true,
                        warning: Some("读取该设备快照失败，已跳过该分组".to_string()),
                        snapshots: Vec::new(),
                    });
                }
            }
        }
        devices.sort_by(|left, right| {
            right
                .is_current_device
                .cmp(&left.is_current_device)
                .then_with(|| right.latest_backup_at.cmp(&left.latest_backup_at))
                .then_with(|| left.device_id.cmp(&right.device_id))
        });
        Ok(RemoteCloudBackupList {
            current_device_id,
            devices,
        })
    }

    pub(crate) fn delete_remote_cloud_backup(
        &self,
        config_id: &str,
        snapshot_id: &str,
    ) -> Result<(), String> {
        let snapshot_id = snapshot_id.trim();
        if snapshot_id.is_empty() {
            return Err(validation_error("快照 ID 不能为空"));
        }
        if self.is_busy() {
            return Err(CLOUD_BUSY_ERROR.to_string());
        }
        let conn = self.open_db()?;
        let config = config::get_config_by_id(&conn, config_id.trim())?
            .ok_or_else(|| CLOUD_BACKUP_NOT_CONFIGURED_ERROR.to_string())?;
        let password = self.load_webdav_password(&config)?;
        let storage = self.storage_for_config(&config, password.as_deref())?;
        let device_id = config::read_device_id(&conn)?
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| SNAPSHOT_NOT_FOUND_ERROR.to_string())?;
        let now = self.clock.now();
        let bundle = manifest::load_device_snapshot_bundle(
            storage.as_ref(),
            &config.remote_path,
            &device_id,
            "",
            now,
        )?;
        let mut remote_manifest = bundle.manifest;
        let Some(index) = remote_manifest
            .snapshots
            .iter()
            .position(|entry| entry.id == snapshot_id)
        else {
            return Err(SNAPSHOT_NOT_FOUND_ERROR.to_string());
        };
        let entry = remote_manifest.snapshots[index].clone();
        let file_key = manifest::manifest_snapshot_key(&config.remote_path, &device_id, &entry)?;
        let meta_key = manifest::manifest_meta_key(&config.remote_path, &device_id, &entry)?;
        for key in [&file_key, &meta_key] {
            match storage.delete(key) {
                Ok(()) => {}
                Err(error) if is_missing_remote_error(&error) => {}
                Err(error) => return Err(error),
            }
        }
        remote_manifest.snapshots.remove(index);
        remote_manifest.updated_at = format_timestamp(now);
        manifest::save_manifest(storage.as_ref(), &config.remote_path, &remote_manifest)?;
        conn.execute(
            "DELETE FROM cloud_backup_snapshots WHERE config_id = ?1 AND snapshot_id = ?2",
            params![config.id, snapshot_id],
        )
        .map_err(db_error)?;
        Ok(())
    }

    pub(crate) fn emit_status_message(
        &self,
        conn: &Connection,
        config_id: &str,
        next_run_at: Option<String>,
        message: &str,
    ) {
        let Ok(Some(config)) = config::get_config_by_id(conn, config_id) else {
            return;
        };
        let credential_state =
            config::credential_state_for_config(&config, self.credentials.as_ref())
                .unwrap_or("ok");
        self.events.emit_status(&CloudBackupStatusEvent {
            config_id: config.id,
            enabled: config.enabled,
            credential_state: credential_state.to_string(),
            next_run_at,
            message: message.to_string(),
        });
    }
}

fn finalize_failed(
    service: &CloudBackupService,
    conn: &Connection,
    config: &CloudBackupConfig,
    run_id: &str,
    started_dt: DateTime<Utc>,
    started_at: &str,
    finished_dt: DateTime<Utc>,
    finished_at: &str,
    duration_ms: i64,
    error: &str,
) -> Result<(), String> {
    finalize_run_only(
        conn,
        run_id,
        RUN_FAILED,
        None,
        None,
        None,
        duration_ms,
        Some(error),
        finished_at,
    )?;
    trim_runs(conn, &config.id)?;
    let existing = config::get_status_row(conn, &config.id)?;
    let latest_config = config::get_config_by_id(conn, &config.id)?
        .unwrap_or_else(|| config.clone());
    let prev_retry = existing
        .as_ref()
        .map(|status| status.retry_count)
        .unwrap_or(0);
    let retryable = scheduler::is_retryable_error(error);
    let (retry_count, next_run_at) = if retryable {
        if latest_config.enabled {
            if prev_retry < scheduler::MAX_RETRIES {
                let next_count = prev_retry + 1;
                let delay = scheduler::retry_delay(next_count)
                    .unwrap_or_else(|| Duration::minutes(latest_config.interval_minutes.max(1)));
                (next_count, Some(format_timestamp(finished_dt + delay)))
            } else {
                let interval = Duration::minutes(latest_config.interval_minutes.max(1));
                (0, Some(format_timestamp(finished_dt + interval)))
            }
        } else {
            ((prev_retry + 1).min(scheduler::MAX_RETRIES), None)
        }
    } else if latest_config.enabled {
        let interval = Duration::minutes(latest_config.interval_minutes.max(1));
        (0, Some(format_timestamp(finished_dt + interval)))
    } else {
        (0, None)
    };
    save_status(
        conn,
        &CloudBackupStatus {
            config_id: config.id.clone(),
            last_attempt_at: Some(started_at.to_string()),
            last_success_at: existing.as_ref().and_then(|status| status.last_success_at.clone()),
            last_fingerprint: existing.as_ref().and_then(|status| status.last_fingerprint.clone()),
            last_error: Some(error.to_string()),
            next_run_at: next_run_at.clone(),
            retry_count,
            updated_at: finished_at.to_string(),
        },
    )?;
    let message = if next_run_at.is_some() {
        "备份失败，已按计划安排下次自动备份"
    } else {
        "备份失败"
    };
    service.emit_status_message(conn, &config.id, next_run_at, message);
    let _ = started_dt;
    Ok(())
}

fn insert_run(
    conn: &Connection,
    run_id: &str,
    config_id: &str,
    trigger: &str,
    started_at: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at) VALUES (?1, ?2, ?3, 'running', ?4)",
        params![run_id, config_id, trigger, started_at],
    )
    .map_err(db_error)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn finalize_run_only(
    conn: &Connection,
    run_id: &str,
    status: &str,
    snapshot_id: Option<&str>,
    remote_key: Option<&str>,
    size_bytes: Option<i64>,
    duration_ms: i64,
    error: Option<&str>,
    finished_at: &str,
) -> Result<(), String> {
    conn.execute(
        "UPDATE cloud_backup_runs SET status = ?2, snapshot_id = ?3, remote_key = ?4, size_bytes = ?5, duration_ms = ?6, error = ?7, finished_at = ?8 WHERE id = ?1",
        params![
            run_id,
            status,
            snapshot_id,
            remote_key,
            size_bytes,
            duration_ms,
            error,
            finished_at
        ],
    )
    .map_err(db_error)?;
    Ok(())
}

pub(crate) fn trim_runs(conn: &Connection, config_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM cloud_backup_runs WHERE config_id = ?1 AND id NOT IN (SELECT id FROM cloud_backup_runs WHERE config_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2)",
        params![config_id, RECENT_RUNS_LIMIT],
    )
    .map_err(db_error)?;
    Ok(())
}

pub(crate) fn save_status(conn: &Connection, status: &CloudBackupStatus) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_backup_status (config_id, last_attempt_at, last_success_at, last_fingerprint, last_error, next_run_at, retry_count, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(config_id) DO UPDATE SET last_attempt_at = excluded.last_attempt_at, last_success_at = excluded.last_success_at, last_fingerprint = excluded.last_fingerprint, last_error = excluded.last_error, next_run_at = excluded.next_run_at, retry_count = excluded.retry_count, updated_at = excluded.updated_at",
        params![
            status.config_id,
            status.last_attempt_at,
            status.last_success_at,
            status.last_fingerprint,
            status.last_error,
            status.next_run_at,
            status.retry_count,
            status.updated_at
        ],
    )
    .map_err(db_error)?;
    Ok(())
}

fn upsert_snapshot_cache(
    conn: &Connection,
    config_id: &str,
    meta: &CloudBackupSnapshotMeta,
    remote_key: &str,
    meta_key: &str,
    uploaded_at: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cloud_backup_snapshots (config_id, snapshot_id, remote_key, meta_key, file_hash, content_fingerprint, size_bytes, app_version, schema_version, device_id, created_at, uploaded_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) ON CONFLICT(config_id, snapshot_id) DO UPDATE SET remote_key = excluded.remote_key, meta_key = excluded.meta_key, file_hash = excluded.file_hash, content_fingerprint = excluded.content_fingerprint, size_bytes = excluded.size_bytes, app_version = excluded.app_version, schema_version = excluded.schema_version, device_id = excluded.device_id, created_at = excluded.created_at, uploaded_at = excluded.uploaded_at",
        params![
            config_id,
            meta.id,
            remote_key,
            meta_key,
            meta.sha256,
            meta.content_fingerprint,
            meta.size_bytes,
            meta.app_version,
            meta.schema_version,
            meta.device_id,
            meta.created_at,
            uploaded_at
        ],
    )
    .map_err(db_error)?;
    Ok(())
}

pub(crate) fn format_timestamp(value: DateTime<Utc>) -> String {
    value
        .with_timezone(&Utc)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub(crate) fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.trim())
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

fn db_error(error: rusqlite::Error) -> String {
    format!("DATABASE_ERROR: 云端备份数据读写失败：{error}")
}

fn emit_phase_start(
    sink: &dyn CloudBackupEventSink,
    config_id: &str,
    run_id: &str,
    phase: &str,
    message: &str,
) {
    sink.emit_progress(&CloudBackupProgressEvent {
        config_id: config_id.to_string(),
        run_id: run_id.to_string(),
        phase: phase.to_string(),
        processed_bytes: 0,
        total_bytes: 0,
        message: message.to_string(),
    });
}

pub(crate) struct PhaseProgress<'a> {
    sink: &'a dyn CloudBackupEventSink,
    config_id: String,
    run_id: String,
    phase: &'static str,
    message: &'static str,
    total_bytes: u64,
    last_bytes: u64,
    last_percent: i64,
    emitted: bool,
}

impl<'a> PhaseProgress<'a> {
    pub(crate) fn start(
        sink: &'a dyn CloudBackupEventSink,
        config_id: &str,
        run_id: &str,
        phase: &'static str,
        message: &'static str,
        total_bytes: u64,
    ) -> Self {
        let mut progress = Self {
            sink,
            config_id: config_id.to_string(),
            run_id: run_id.to_string(),
            phase,
            message,
            total_bytes,
            last_bytes: 0,
            last_percent: -1,
            emitted: false,
        };
        progress.emit(0, total_bytes);
        progress
    }

    pub(crate) fn report(&mut self, processed_bytes: u64, total_bytes: u64) {
        if total_bytes > 0 {
            self.total_bytes = total_bytes;
        }
        let processed = processed_bytes.min(self.total_bytes.max(processed_bytes));
        let should_emit = if !self.emitted {
            true
        } else if self.total_bytes > 0 {
            percent(processed, self.total_bytes) != self.last_percent
        } else {
            processed.saturating_sub(self.last_bytes) >= PROGRESS_THROTTLE_BYTES
        };
        if should_emit {
            self.emit(processed, self.total_bytes);
        }
    }

    pub(crate) fn finish(&mut self, processed_bytes: u64) {
        let processed = processed_bytes.max(self.last_bytes);
        if !self.emitted || processed != self.last_bytes {
            self.emit(processed, self.total_bytes.max(processed));
        }
    }

    fn emit(&mut self, processed_bytes: u64, total_bytes: u64) {
        let processed = processed_bytes.min(total_bytes.max(processed_bytes));
        let total = total_bytes.max(processed);
        self.emitted = true;
        self.last_bytes = processed;
        self.last_percent = if total > 0 {
            percent(processed, total)
        } else {
            -1
        };
        self.sink.emit_progress(&CloudBackupProgressEvent {
            config_id: self.config_id.clone(),
            run_id: self.run_id.clone(),
            phase: self.phase.to_string(),
            processed_bytes: i64::try_from(processed).unwrap_or(i64::MAX),
            total_bytes: i64::try_from(total).unwrap_or(i64::MAX),
            message: self.message.to_string(),
        });
    }
}

fn percent(processed: u64, total: u64) -> i64 {
    if total == 0 {
        return 0;
    }
    ((processed as u128 * 100) / total as u128) as i64
}

struct ProgressReader<'a, R: Read + Seek> {
    inner: R,
    processed: u64,
    total: u64,
    on_progress: &'a mut dyn FnMut(u64, u64),
}

impl<'a, R: Read + Seek> ProgressReader<'a, R> {
    fn new(inner: R, total: u64, on_progress: &'a mut dyn FnMut(u64, u64)) -> Self {
        Self {
            inner,
            processed: 0,
            total,
            on_progress,
        }
    }
}

impl<R: Read + Seek> Read for ProgressReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.processed = self.processed.saturating_add(read as u64);
        (self.on_progress)(self.processed, self.total);
        Ok(read)
    }
}

impl<R: Read + Seek> Seek for ProgressReader<'_, R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let position = self.inner.seek(pos)?;
        self.processed = position;
        (self.on_progress)(self.processed, self.total);
        Ok(position)
    }
}

pub(crate) struct HashProgressWriter<'a, W: Write> {
    inner: W,
    hasher: Sha256,
    processed: u64,
    total: u64,
    on_progress: &'a mut dyn FnMut(u64, u64),
}

impl<'a, W: Write> HashProgressWriter<'a, W> {
    pub(crate) fn new(
        inner: W,
        total: u64,
        on_progress: &'a mut dyn FnMut(u64, u64),
    ) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
            processed: 0,
            total,
            on_progress,
        }
    }

    pub(crate) fn finalize(mut self) -> (String, u64) {
        let _ = self.inner.flush();
        let digest = self.hasher.finalize();
        (hex_encode(&digest), self.processed)
    }
}

impl<W: Write> Write for HashProgressWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        if written > 0 {
            self.hasher.update(&buf[..written]);
            self.processed = self.processed.saturating_add(written as u64);
            (self.on_progress)(self.processed, self.total);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

pub(crate) fn phase_names() -> &'static [&'static str] {
    PHASE_NAMES
}

pub(crate) fn snapshot_corrupted_error() -> String {
    SNAPSHOT_CORRUPTED_ERROR.to_string()
}

pub(crate) fn is_known_phase(phase: &str) -> bool {
    PHASE_NAMES.contains(&phase)
}

impl CloudBackupService {
    pub(crate) fn status_row_optional(
        &self,
        conn: &Connection,
        config_id: &str,
    ) -> Result<Option<CloudBackupStatus>, String> {
        let status = config::get_status_row(conn, config_id)?;
        Ok(status)
    }

    pub(crate) fn latest_run(
        &self,
        conn: &Connection,
        config_id: &str,
    ) -> Result<Option<(String, String)>, String> {
        conn.query_row(
            "SELECT id, status FROM cloud_backup_runs WHERE config_id = ?1 ORDER BY started_at DESC, id DESC LIMIT 1",
            params![config_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(db_error)
    }
}
