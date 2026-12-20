#![allow(dead_code)]

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};

use super::layout::validate_remote_key;
use super::{
    default_connection_test, RemoteEntry, RemoteStorage, CLOUD_CONFLICT_ERROR,
    CLOUD_LOCKED_ERROR, CLOUD_PATH_INVALID_ERROR, SNAPSHOT_NOT_FOUND_ERROR,
};
use crate::models::cloud_backup::CloudBackupConnectionTestResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FolderRetryPolicy {
    pub max_attempts: u32,
    pub base_delay_ms: u64,
}

impl Default for FolderRetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_delay_ms: 50,
        }
    }
}

pub(crate) struct FolderRemoteStorage {
    root: PathBuf,
    retry: FolderRetryPolicy,
}

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn is_lock_error(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(32) | Some(33)))
}

fn map_folder_error(error: &io::Error, missing_as_not_found: bool) -> String {
    if is_lock_error(error) {
        return CLOUD_LOCKED_ERROR.to_string();
    }
    match error.kind() {
        io::ErrorKind::NotFound if missing_as_not_found => SNAPSHOT_NOT_FOUND_ERROR.to_string(),
        io::ErrorKind::AlreadyExists
        | io::ErrorKind::IsADirectory
        | io::ErrorKind::NotADirectory
        | io::ErrorKind::DirectoryNotEmpty => CLOUD_CONFLICT_ERROR.to_string(),
        _ => CLOUD_PATH_INVALID_ERROR.to_string(),
    }
}

impl FolderRemoteStorage {
    pub(crate) fn new(root: impl Into<PathBuf>) -> Result<Self, String> {
        let root = root.into();
        if root.as_os_str().is_empty() || !root.is_absolute() {
            return Err(validation_error("本地目录必须是绝对路径"));
        }
        if root.to_string_lossy().chars().any(char::is_control) {
            return Err(validation_error("本地目录不能包含控制字符"));
        }
        if root.exists() && !root.is_dir() {
            return Err(CLOUD_CONFLICT_ERROR.to_string());
        }
        Ok(Self {
            root,
            retry: FolderRetryPolicy::default(),
        })
    }

    pub(crate) fn with_retry_policy(
        root: impl Into<PathBuf>,
        retry: FolderRetryPolicy,
    ) -> Result<Self, String> {
        let mut storage = Self::new(root)?;
        storage.retry = FolderRetryPolicy {
            max_attempts: retry.max_attempts.max(1),
            base_delay_ms: retry.base_delay_ms,
        };
        Ok(storage)
    }

    fn resolve_key(&self, key: &str, allow_empty: bool) -> Result<PathBuf, String> {
        if key.is_empty() {
            if allow_empty {
                return Ok(self.root.clone());
            }
            return Err(validation_error("远端键不能为空"));
        }
        validate_remote_key(key)?;
        let mut path = self.root.clone();
        for segment in key.split('/') {
            path.push(segment);
        }
        Ok(path)
    }

    fn retry_delay(&self, attempt: u32) -> Duration {
        let multiplier = 1_u64.checked_shl(attempt.min(10)).unwrap_or(1024);
        let delay_ms = self
            .retry
            .base_delay_ms
            .saturating_mul(multiplier)
            .min(2_000);
        Duration::from_millis(delay_ms)
    }

    fn with_retry<T>(
        &self,
        mut operation: impl FnMut() -> io::Result<T>,
    ) -> io::Result<T> {
        let max_attempts = self.retry.max_attempts.max(1);
        let mut last_error: Option<io::Error> = None;
        for attempt in 0..max_attempts {
            match operation() {
                Ok(value) => return Ok(value),
                Err(error) => {
                    let retryable = is_lock_error(&error);
                    if !retryable || attempt + 1 >= max_attempts {
                        return Err(error);
                    }
                    last_error = Some(error);
                    let delay = self.retry_delay(attempt);
                    if !delay.is_zero() {
                        std::thread::sleep(delay);
                    }
                }
            }
        }
        Err(last_error.unwrap_or_else(|| io::Error::other("retry exhausted")))
    }

    fn ensure_dir(&self, path: &Path) -> Result<(), String> {
        match self.with_retry(|| fs::create_dir_all(path)) {
            Ok(()) => {}
            Err(error) => return Err(map_folder_error(&error, false)),
        }
        match self.with_retry(|| fs::metadata(path)) {
            Ok(metadata) if metadata.is_dir() => Ok(()),
            Ok(_) => Err(CLOUD_CONFLICT_ERROR.to_string()),
            Err(error) => Err(map_folder_error(&error, false)),
        }
    }
}

impl RemoteStorage for FolderRemoteStorage {
    fn create_dir_all(&self, prefix: &str) -> Result<(), String> {
        let path = self.resolve_key(prefix, true)?;
        self.ensure_dir(&path)
    }

    fn write_file(&self, key: &str, reader: &mut dyn Read) -> Result<(), String> {
        let path = self.resolve_key(key, false)?;
        let Some(parent) = path.parent() else {
            return Err(validation_error("远端键缺少父目录"));
        };
        self.ensure_dir(parent)?;
        if path.is_dir() {
            return Err(CLOUD_CONFLICT_ERROR.to_string());
        }
        let mut file = self
            .with_retry(|| {
                fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&path)
            })
            .map_err(|error| map_folder_error(&error, false))?;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|_| CLOUD_PATH_INVALID_ERROR.to_string())?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])
                .map_err(|error| map_folder_error(&error, false))?;
        }
        file.flush()
            .map_err(|error| map_folder_error(&error, false))?;
        Ok(())
    }

    fn read_to_writer(&self, key: &str, writer: &mut dyn Write) -> Result<u64, String> {
        let path = self.resolve_key(key, false)?;
        let metadata = self
            .with_retry(|| fs::metadata(&path))
            .map_err(|error| map_folder_error(&error, true))?;
        if !metadata.is_file() {
            return Err(CLOUD_PATH_INVALID_ERROR.to_string());
        }
        let mut file = self
            .with_retry(|| fs::File::open(&path))
            .map_err(|error| map_folder_error(&error, true))?;
        let mut buffer = [0_u8; 64 * 1024];
        let mut total = 0_u64;
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|error| map_folder_error(&error, false))?;
            if read == 0 {
                break;
            }
            writer
                .write_all(&buffer[..read])
                .map_err(|_| CLOUD_PATH_INVALID_ERROR.to_string())?;
            total = total.saturating_add(read as u64);
        }
        Ok(total)
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteEntry>, String> {
        let path = self.resolve_key(prefix, true)?;
        let metadata = match self.with_retry(|| fs::metadata(&path)) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(map_folder_error(&error, false)),
        };
        if !metadata.is_dir() {
            return Err(CLOUD_PATH_INVALID_ERROR.to_string());
        }
        let dir_entries = match self.with_retry(|| {
            let mut collected = Vec::new();
            for entry in fs::read_dir(&path)? {
                collected.push(entry?);
            }
            Ok(collected)
        }) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(map_folder_error(&error, false)),
        };

        let mut entries = Vec::new();
        for dir_entry in dir_entries {
            let file_name = dir_entry.file_name();
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if validate_remote_key(name).is_err() {
                continue;
            }
            let child_path = dir_entry.path();
            let child_metadata = match self.with_retry(|| fs::symlink_metadata(&child_path)) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(map_folder_error(&error, false)),
            };
            if child_metadata.file_type().is_symlink() {
                continue;
            }
            let key = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            let modified_at = child_metadata
                .modified()
                .ok()
                .map(DateTime::<Utc>::from);
            entries.push(RemoteEntry {
                key,
                is_dir: child_metadata.is_dir(),
                size_bytes: if child_metadata.is_dir() {
                    0
                } else {
                    child_metadata.len()
                },
                modified_at,
            });
        }
        entries.sort_by(|left, right| left.key.cmp(&right.key));
        Ok(entries)
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        let path = self.resolve_key(key, false)?;
        let metadata = match self.with_retry(|| fs::symlink_metadata(&path)) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(map_folder_error(&error, false)),
        };
        if metadata.is_dir() {
            match self.with_retry(|| fs::remove_dir(&path)) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(map_folder_error(&error, false)),
            }
        } else {
            match self.with_retry(|| fs::remove_file(&path)) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(map_folder_error(&error, false)),
            }
        }
    }

    fn rename(&self, from_key: &str, to_key: &str) -> Result<(), String> {
        let from_path = self.resolve_key(from_key, false)?;
        let to_path = self.resolve_key(to_key, false)?;
        if from_path == to_path {
            return Ok(());
        }
        let Some(to_parent) = to_path.parent() else {
            return Err(validation_error("目标键缺少父目录"));
        };
        self.ensure_dir(to_parent)?;

        let operation = || -> io::Result<()> {
            match fs::rename(&from_path, &to_path) {
                Ok(()) => Ok(()),
                Err(error) => {
                    if is_lock_error(&error) {
                        return Err(error);
                    }
                    let replaceable = error.kind() == io::ErrorKind::AlreadyExists
                        || error.kind() == io::ErrorKind::PermissionDenied;
                    if replaceable && (to_path.is_file() || to_path.is_symlink()) {
                        match fs::remove_file(&to_path) {
                            Ok(()) => {}
                            Err(remove_error)
                                if remove_error.kind() == io::ErrorKind::NotFound => {}
                            Err(remove_error) => return Err(remove_error),
                        }
                        return fs::rename(&from_path, &to_path);
                    }
                    Err(error)
                }
            }
        };

        self.with_retry(operation).map_err(|error| {
            let mapped = map_folder_error(&error, true);
            if mapped.starts_with("CLOUD_PATH_INVALID") && to_path.is_dir() {
                CLOUD_CONFLICT_ERROR.to_string()
            } else {
                mapped
            }
        })
    }

    fn supports_atomic_move(&self) -> Result<bool, String> {
        Ok(true)
    }

    fn test_connection(
        &self,
        app_prefix: &str,
        device_prefix: &str,
    ) -> Result<CloudBackupConnectionTestResult, String> {
        default_connection_test(self, app_prefix, device_prefix)
    }
}
