#![allow(dead_code)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uuid::Uuid;

use crate::backup;
use crate::cloud_backup::config;
use crate::cloud_backup::crypto::{self, CryptoProgress, SNAPSHOT_CORRUPTED_ERROR};
use crate::cloud_backup::errors::{
    validation_error, CLOUD_BACKUP_NOT_CONFIGURED_ERROR, RESTORE_FAILED_ERROR,
    SNAPSHOT_INCOMPATIBLE_ERROR, SNAPSHOT_NOT_FOUND_ERROR,
};
use crate::cloud_backup::remote::layout;
use crate::cloud_backup::remote::manifest;
use crate::cloud_backup::remote::RemoteStorage;
use crate::cloud_backup::service::{
    format_timestamp, CloudBackupService, HashProgressWriter, PhaseProgress, TASK_RESTORE,
};
use crate::models::cloud_backup::{
    CloudBackupSnapshotMeta, CloudRestoreResult, CloudBackupStatusEvent,
};
use crate::rag::indexer::IndexService;

struct RestoreWorkDir {
    dir: PathBuf,
}

impl RestoreWorkDir {
    fn create(cache_dir: &Path) -> Result<Self, String> {
        let work_root = cache_dir.join("cloud-backup");
        fs::create_dir_all(&work_root)
            .map_err(|error| format!("RESTORE_FAILED: 创建恢复临时目录失败：{error}"))?;
        let dir = work_root.join(format!("restore-{}", Uuid::new_v4()));
        fs::create_dir(&dir)
            .map_err(|error| format!("RESTORE_FAILED: 创建恢复临时目录失败：{error}"))?;
        Ok(Self { dir })
    }
}

impl Drop for RestoreWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct LocatedSnapshot {
    device_id: String,
    meta: CloudBackupSnapshotMeta,
    file_key: String,
}

fn locate_snapshot(
    storage: &dyn RemoteStorage,
    remote_path: &str,
    snapshot_id: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<LocatedSnapshot, String> {
    let app_prefix = layout::remote_app_prefix(remote_path)?;
    let devices_prefix = format!("{app_prefix}/devices");
    let device_entries = storage.list(&devices_prefix)?;
    let mut hard_error: Option<String> = None;
    let mut processed_devices = 0_usize;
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
        match manifest::load_device_snapshot_bundle(storage, remote_path, device_id, "", now) {
            Ok(bundle) => {
                processed_devices += 1;
                if let Some(meta) = bundle
                    .metas
                    .into_iter()
                    .find(|meta| meta.id == snapshot_id)
                {
                    let file_key = layout::device_key(remote_path, device_id, &meta.file)?;
                    return Ok(LocatedSnapshot {
                        device_id: device_id.to_string(),
                        meta,
                        file_key,
                    });
                }
            }
            Err(error) => {
                if hard_error.is_none() {
                    hard_error = Some(error);
                }
            }
        }
    }
    if processed_devices == 0 {
        if let Some(error) = hard_error {
            return Err(error);
        }
    }
    Err(SNAPSHOT_NOT_FOUND_ERROR.to_string())
}

impl CloudBackupService {
    pub(crate) fn restore_from_cloud_backup(
        &self,
        config_id: &str,
        snapshot_id: &str,
        override_passphrase: Option<&str>,
        index_service: Option<Arc<IndexService>>,
    ) -> Result<CloudRestoreResult, String> {
        if self.is_busy() {
            return Err(crate::cloud_backup::snapshot::CLOUD_BUSY_ERROR.to_string());
        }
        let config_id = config_id.trim();
        if config_id.is_empty() {
            return Err(validation_error("配置 ID 不能为空"));
        }
        let snapshot_id = snapshot_id.trim();
        if snapshot_id.is_empty() {
            return Err(validation_error("快照 ID 不能为空"));
        }
        let conn = self.open_db()?;
        let config = config::get_config_by_id(&conn, config_id)?
            .ok_or_else(|| CLOUD_BACKUP_NOT_CONFIGURED_ERROR.to_string())?;
        let password = self.load_webdav_password(&config)?;
        let passphrase = self.resolve_passphrase(&config, override_passphrase)?;
        let current_device_id = config::read_device_id(&conn)?;
        drop(conn);

        let started_dt = self.clock.now();
        let run_id = Uuid::new_v4().to_string();
        let guard = self.acquire_flight(
            TASK_RESTORE,
            &run_id,
            &config.id,
            false,
            started_dt,
        )?;
        let storage = self.storage_for_config(&config, password.as_deref())?;
        let located = locate_snapshot(
            storage.as_ref(),
            &config.remote_path,
            snapshot_id,
            self.clock.now(),
        )?;
        let meta = located.meta;
        if meta.schema_version > crate::db::current_schema_version() {
            return Err(SNAPSHOT_INCOMPATIBLE_ERROR.to_string());
        }
        let is_other_device = current_device_id
            .as_deref()
            .map(|current| current.trim() != meta.device_id.trim())
            .unwrap_or(true);
        let work = RestoreWorkDir::create(&self.cache_dir)?;
        let cipher_path = work.dir.join("snapshot.db.age");

        guard.set_phase("download");
        let expected_size = u64::try_from(meta.size_bytes).unwrap_or(0);
        let mut download_progress = PhaseProgress::start(
            &*self.events,
            &config.id,
            &run_id,
            "download",
            "正在下载云端快照",
            expected_size,
        );
        let file = File::create(&cipher_path)
            .map_err(|error| format!("RESTORE_FAILED: 创建临时快照文件失败：{error}"))?;
        let (computed_sha, downloaded_bytes) = {
            let mut on_progress = |processed: u64, total: u64| {
                download_progress.report(processed, total);
            };
            let mut writer = HashProgressWriter::new(file, expected_size, &mut on_progress);
            storage.read_to_writer(&located.file_key, &mut writer)?;
            writer.finalize()
        };
        download_progress.finish(downloaded_bytes);
        if downloaded_bytes != expected_size
            || !computed_sha.eq_ignore_ascii_case(meta.sha256.trim())
        {
            return Err(SNAPSHOT_CORRUPTED_ERROR.to_string());
        }

        guard.set_phase("decrypt");
        let mut decrypt_progress = PhaseProgress::start(
            &*self.events,
            &config.id,
            &run_id,
            "decrypt",
            "正在解密云端快照",
            downloaded_bytes,
        );
        let decrypted = {
            let mut on_progress = |progress: CryptoProgress| {
                decrypt_progress.report(progress.processed_bytes, progress.total_bytes);
            };
            crypto::decrypt_snapshot(
                &cipher_path,
                &meta.sha256,
                &self.cache_dir,
                &passphrase,
                &|| false,
                &mut on_progress,
            )
        }?;
        decrypt_progress.finish(decrypted.size_bytes);

        guard.set_phase("restore");
        let mut restore_progress = PhaseProgress::start(
            &*self.events,
            &config.id,
            &run_id,
            "restore",
            "正在恢复数据库",
            0,
        );
        backup::validate_database_file(decrypted.path())
            .map_err(|_| SNAPSHOT_CORRUPTED_ERROR.to_string())?;
        let restore_result = match backup::restore_database_file(
            decrypted.path(),
            &self.db_path,
            index_service.as_deref(),
        ) {
            Ok(result) => result,
            Err(_) => return Err(RESTORE_FAILED_ERROR.to_string()),
        };
        restore_progress.finish(1);

        let finished_dt = self.clock.now();
        let restored_at = format_timestamp(finished_dt);
        let conn = self.open_db()?;
        let _ = config::reset_after_cloud_restore(&conn, &restored_at)?;
        for restored_config in config::list_configs(&conn)? {
            let credential_state =
                config::credential_state_for_config(&restored_config, self.credentials.as_ref())
                    .unwrap_or("ok");
            self.events.emit_status(&CloudBackupStatusEvent {
                config_id: restored_config.id,
                enabled: false,
                credential_state: credential_state.to_string(),
                next_run_at: None,
                message: "已从云端恢复，自动备份已暂停，请确认凭据后重新启用".to_string(),
            });
        }
        let database = backup::collect_database_info(&self.db_path)?;
        let source_device_label = if meta.device_label.trim().is_empty() {
            located.device_id.clone()
        } else {
            meta.device_label.clone()
        };
        let _ = (config.id, run_id, located.device_id, guard);
        Ok(CloudRestoreResult {
            source_snapshot_id: meta.id,
            source_device_id: meta.device_id,
            source_device_label,
            source_file: meta.file,
            is_other_device,
            safety_backup_path: restore_result.safety_backup_path,
            restored_at,
            database,
        })
    }
}
