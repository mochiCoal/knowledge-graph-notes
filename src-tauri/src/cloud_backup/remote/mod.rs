#![allow(dead_code)]

use std::collections::HashSet;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::time::Instant;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::cloud_backup::CloudBackupConnectionTestResult;

pub mod folder;
pub mod layout;
pub mod manifest;
pub mod memory;
pub mod retention;
pub mod webdav;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod webdav_tests;

pub(crate) const CLOUD_AUTH_FAILED_ERROR: &str =
    "CLOUD_AUTH_FAILED: 云端认证失败，请检查用户名、应用专用密码或权限";
pub(crate) const CLOUD_UNREACHABLE_ERROR: &str =
    "CLOUD_UNREACHABLE: 无法连接云端服务，请检查地址、网络与证书";
pub(crate) const CLOUD_TIMEOUT_ERROR: &str =
    "CLOUD_TIMEOUT: 云端请求超时，请稍后重试或检查网络";
pub(crate) const CLOUD_RATE_LIMITED_ERROR: &str =
    "CLOUD_RATE_LIMITED: 请求过于频繁，请稍后重试并降低备份频率";
pub(crate) const CLOUD_QUOTA_EXCEEDED_ERROR: &str =
    "CLOUD_QUOTA_EXCEEDED: 云端空间不足，请清理旧快照或扩容";
pub(crate) const CLOUD_PATH_INVALID_ERROR: &str =
    "CLOUD_PATH_INVALID: 远端路径无效或不可写，请检查目录与权限";
pub(crate) const CLOUD_CONFLICT_ERROR: &str =
    "CLOUD_CONFLICT: 远端目录冲突，请更换远程目录或清理冲突文件";
pub(crate) const CLOUD_LOCKED_ERROR: &str =
    "CLOUD_LOCKED: 远端文件被锁定，请稍后重试并检查同步客户端";
pub(crate) const SNAPSHOT_NOT_FOUND_ERROR: &str =
    "SNAPSHOT_NOT_FOUND: 找不到该云端快照，请刷新列表";

pub(crate) const ORPHAN_TMP_MAX_AGE_HOURS: i64 = 24;

pub(crate) trait ReadSeek: Read + Seek {}
impl<T: Read + Seek + ?Sized> ReadSeek for T {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoteEntry {
    pub key: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_at: Option<DateTime<Utc>>,
}

pub(crate) trait RemoteStorage: Send + Sync {
    fn create_dir_all(&self, prefix: &str) -> Result<(), String>;

    fn write_file(&self, key: &str, reader: &mut dyn Read) -> Result<(), String>;

    fn write_atomic(
        &self,
        key: &str,
        reader: &mut dyn ReadSeek,
    ) -> Result<(), String> {
        layout::validate_remote_key(key)?;
        if self.supports_atomic_move()? {
            let tmp_key = format!("{key}.tmp");
            if let Err(error) = self.write_file(&tmp_key, reader) {
                let _ = self.delete(&tmp_key);
                return Err(error);
            }
            if let Err(error) = self.rename(&tmp_key, key) {
                let _ = self.delete(&tmp_key);
                return Err(error);
            }
            Ok(())
        } else {
            reader
                .seek(SeekFrom::Start(0))
                .map_err(|_| CLOUD_PATH_INVALID_ERROR.to_string())?;
            self.write_file(key, reader)
        }
    }

    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let mut cursor = Cursor::new(bytes);
        self.write_file(key, &mut cursor)
    }

    fn write_bytes_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let mut cursor = Cursor::new(bytes);
        self.write_atomic(key, &mut cursor)
    }

    fn read_to_writer(&self, key: &str, writer: &mut dyn Write) -> Result<u64, String>;

    fn read_bytes(&self, key: &str) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        self.read_to_writer(key, &mut bytes)?;
        Ok(bytes)
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteEntry>, String>;

    fn list_recursive(&self, prefix: &str) -> Result<Vec<RemoteEntry>, String> {
        let mut entries = Vec::new();
        let mut visited = HashSet::new();
        let mut stack = vec![(prefix.to_string(), 0_usize)];
        while let Some((current, depth)) = stack.pop() {
            if depth > 64 {
                return Err(CLOUD_PATH_INVALID_ERROR.to_string());
            }
            for entry in self.list(&current)? {
                if entry.is_dir {
                    if visited.insert(entry.key.clone()) {
                        stack.push((entry.key.clone(), depth + 1));
                    }
                }
                entries.push(entry);
            }
        }
        entries.sort_by(|left, right| left.key.cmp(&right.key));
        Ok(entries)
    }

    fn delete(&self, key: &str) -> Result<(), String>;

    fn rename(&self, from_key: &str, to_key: &str) -> Result<(), String>;

    fn supports_atomic_move(&self) -> Result<bool, String>;

    fn test_connection(
        &self,
        app_prefix: &str,
        device_prefix: &str,
    ) -> Result<CloudBackupConnectionTestResult, String>;
}

pub(crate) fn map_http_status(status: u16) -> String {
    let message = match status {
        401 | 403 => CLOUD_AUTH_FAILED_ERROR,
        404 | 405 | 501 => CLOUD_PATH_INVALID_ERROR,
        408 => CLOUD_TIMEOUT_ERROR,
        409 => CLOUD_CONFLICT_ERROR,
        423 => CLOUD_LOCKED_ERROR,
        429 => CLOUD_RATE_LIMITED_ERROR,
        507 => CLOUD_QUOTA_EXCEEDED_ERROR,
        500..=599 => CLOUD_UNREACHABLE_ERROR,
        400..=499 => CLOUD_PATH_INVALID_ERROR,
        _ => CLOUD_UNREACHABLE_ERROR,
    };
    message.to_string()
}

pub(crate) fn is_retryable_remote_error(error: &str) -> bool {
    let code = error.split(':').next().unwrap_or_default().trim();
    matches!(
        code,
        "CLOUD_LOCKED" | "CLOUD_RATE_LIMITED" | "CLOUD_TIMEOUT" | "CLOUD_UNREACHABLE"
    )
}

pub(crate) fn is_missing_remote_error(error: &str) -> bool {
    error.starts_with("SNAPSHOT_NOT_FOUND:")
}

pub(crate) fn default_connection_test(
    storage: &dyn RemoteStorage,
    app_prefix: &str,
    _device_prefix: &str,
) -> Result<CloudBackupConnectionTestResult, String> {
    let started = Instant::now();
    storage.create_dir_all(app_prefix)?;
    let test_key = format!(
        "{}/connection-test-{}.tmp",
        app_prefix.trim_end_matches('/'),
        Uuid::new_v4().simple()
    );
    let payload = Uuid::new_v4().as_bytes().to_vec();
    storage.write_bytes_atomic(&test_key, &payload)?;
    let verify = (|| -> Result<(), String> {
        let mut downloaded = Vec::new();
        storage.read_to_writer(&test_key, &mut downloaded)?;
        if downloaded != payload {
            return Err("CLOUD_CONFLICT: 远端写入校验失败，请稍后重试".to_string());
        }
        Ok(())
    })();
    let cleanup = storage.delete(&test_key);
    verify?;
    cleanup?;
    let latency_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    Ok(CloudBackupConnectionTestResult {
        ok: true,
        latency_ms,
        message: "连接正常".to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct OrphanTmpCleanupReport {
    pub deleted: Vec<String>,
    pub skipped: Vec<String>,
    pub errors: Vec<String>,
}

pub(crate) fn cleanup_orphan_tmp_files(
    storage: &dyn RemoteStorage,
    prefix: &str,
    now: DateTime<Utc>,
    max_age: Duration,
) -> Result<OrphanTmpCleanupReport, String> {
    let mut report = OrphanTmpCleanupReport::default();
    let now = now.with_timezone(&Utc);
    for entry in storage.list_recursive(prefix)? {
        if entry.is_dir {
            continue;
        }
        let name = entry.key.rsplit('/').next().unwrap_or(&entry.key);
        if !name.ends_with(".tmp") {
            continue;
        }
        let Some(modified_at) = entry.modified_at else {
            report.skipped.push(entry.key);
            continue;
        };
        if now.signed_duration_since(modified_at) <= max_age {
            continue;
        }
        match storage.delete(&entry.key) {
            Ok(()) => report.deleted.push(entry.key),
            Err(error) => report.errors.push(format!("{}: {}", entry.key, error)),
        }
    }
    Ok(report)
}

pub(crate) fn cleanup_orphan_tmp_files_24h(
    storage: &dyn RemoteStorage,
    prefix: &str,
    now: DateTime<Utc>,
) -> Result<OrphanTmpCleanupReport, String> {
    cleanup_orphan_tmp_files(
        storage,
        prefix,
        now,
        Duration::hours(ORPHAN_TMP_MAX_AGE_HOURS),
    )
}
