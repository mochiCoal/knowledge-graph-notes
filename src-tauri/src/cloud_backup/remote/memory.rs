#![allow(dead_code)]

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::sync::Mutex;

use chrono::{DateTime, Utc};

use super::layout::validate_remote_key;
use super::{
    CLOUD_CONFLICT_ERROR, CLOUD_LOCKED_ERROR, CLOUD_PATH_INVALID_ERROR,
    SNAPSHOT_NOT_FOUND_ERROR, RemoteEntry, RemoteStorage, default_connection_test,
};
use crate::models::cloud_backup::CloudBackupConnectionTestResult;

struct MemoryFile {
    bytes: Vec<u8>,
    modified_at: DateTime<Utc>,
}

#[derive(Default)]
struct MemoryFaults {
    fail_next_write_fragment: Option<String>,
    fail_next_write_exact: Option<String>,
    fail_next_delete_fragment: Option<String>,
}

struct MemoryState {
    dirs: HashSet<String>,
    files: BTreeMap<String, MemoryFile>,
    faults: MemoryFaults,
}

pub(crate) struct MemoryRemoteStorage {
    state: Mutex<MemoryState>,
    atomic_move: bool,
}

impl MemoryRemoteStorage {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(MemoryState {
                dirs: HashSet::new(),
                files: BTreeMap::new(),
                faults: MemoryFaults::default(),
            }),
            atomic_move: true,
        }
    }

    pub(crate) fn with_atomic_move(atomic_move: bool) -> Self {
        let mut storage = Self::new();
        storage.atomic_move = atomic_move;
        storage
    }

    pub(crate) fn without_atomic_move() -> Self {
        Self::with_atomic_move(false)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn ensure_dirs_locked(state: &mut MemoryState, key: &str) -> Result<(), String> {
        let Some((parent, _)) = key.rsplit_once('/') else {
            return Ok(());
        };
        let mut current = String::new();
        for segment in parent.split('/') {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(segment);
            if state.files.contains_key(&current) {
                return Err(CLOUD_CONFLICT_ERROR.to_string());
            }
            state.dirs.insert(current.clone());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn insert_file(
        &self,
        key: &str,
        bytes: &[u8],
        modified_at: DateTime<Utc>,
    ) -> Result<(), String> {
        validate_remote_key(key)?;
        let mut state = self.lock();
        Self::ensure_dirs_locked(&mut state, key)?;
        if state.dirs.contains(key) {
            return Err(CLOUD_CONFLICT_ERROR.to_string());
        }
        state.files.insert(
            key.to_string(),
            MemoryFile {
                bytes: bytes.to_vec(),
                modified_at,
            },
        );
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_modified_at(
        &self,
        key: &str,
        modified_at: DateTime<Utc>,
    ) -> Result<(), String> {
        let mut state = self.lock();
        let Some(file) = state.files.get_mut(key) else {
            return Err(SNAPSHOT_NOT_FOUND_ERROR.to_string());
        };
        file.modified_at = modified_at;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fail_next_write_containing(&self, fragment: &str) {
        self.lock().faults.fail_next_write_fragment = Some(fragment.to_string());
    }

    #[cfg(test)]
    pub(crate) fn fail_next_write_exact_key(&self, key: &str) {
        self.lock().faults.fail_next_write_exact = Some(key.to_string());
    }

    #[cfg(test)]
    pub(crate) fn fail_next_delete_containing(&self, fragment: &str) {
        self.lock().faults.fail_next_delete_fragment = Some(fragment.to_string());
    }

    #[cfg(test)]
    pub(crate) fn file_keys(&self) -> Vec<String> {
        self.lock().files.keys().cloned().collect()
    }

    #[cfg(test)]
    pub(crate) fn has_file(&self, key: &str) -> bool {
        self.lock().files.contains_key(key)
    }

    #[cfg(test)]
    pub(crate) fn keys_with_prefix(&self, prefix: &str) -> Vec<String> {
        let needle = format!("{prefix}/");
        self.lock()
            .files
            .keys()
            .filter(|key| key.starts_with(&needle))
            .cloned()
            .collect()
    }
}

impl RemoteStorage for MemoryRemoteStorage {
    fn create_dir_all(&self, prefix: &str) -> Result<(), String> {
        if prefix.is_empty() {
            return Ok(());
        }
        validate_remote_key(prefix)?;
        let mut state = self.lock();
        let mut current = String::new();
        for segment in prefix.split('/') {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(segment);
            if state.files.contains_key(&current) {
                return Err(CLOUD_CONFLICT_ERROR.to_string());
            }
            state.dirs.insert(current.clone());
        }
        Ok(())
    }

    fn write_file(&self, key: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        validate_remote_key(key)?;
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .map_err(|_| CLOUD_PATH_INVALID_ERROR.to_string())?;
        let mut state = self.lock();
        if let Some(exact_key) = state.faults.fail_next_write_exact.clone()
            && key == exact_key
        {
            state.faults.fail_next_write_exact = None;
            return Err(CLOUD_LOCKED_ERROR.to_string());
        }
        if let Some(fragment) = state.faults.fail_next_write_fragment.clone()
            && key.contains(&fragment)
        {
            state.faults.fail_next_write_fragment = None;
            return Err(CLOUD_LOCKED_ERROR.to_string());
        }
        Self::ensure_dirs_locked(&mut state, key)?;
        if state.dirs.contains(key) {
            return Err(CLOUD_CONFLICT_ERROR.to_string());
        }
        state.files.insert(
            key.to_string(),
            MemoryFile {
                bytes,
                modified_at: Utc::now(),
            },
        );
        Ok(())
    }

    fn read_to_writer(
        &self,
        key: &str,
        writer: &mut dyn Write,
    ) -> Result<u64, String> {
        validate_remote_key(key)?;
        let bytes = {
            let state = self.lock();
            state
                .files
                .get(key)
                .map(|file| file.bytes.clone())
                .ok_or_else(|| SNAPSHOT_NOT_FOUND_ERROR.to_string())?
        };
        writer
            .write_all(&bytes)
            .map_err(|_| CLOUD_PATH_INVALID_ERROR.to_string())?;
        Ok(bytes.len() as u64)
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteEntry>, String> {
        if !prefix.is_empty() {
            validate_remote_key(prefix)?;
        }
        let state = self.lock();
        if !prefix.is_empty() && state.files.contains_key(prefix) {
            return Err(CLOUD_PATH_INVALID_ERROR.to_string());
        }
        if !prefix.is_empty()
            && !state.dirs.contains(prefix)
            && !state.files.keys().any(|key| key.starts_with(&format!("{prefix}/")))
        {
            return Ok(Vec::new());
        }
        let child_prefix = if prefix.is_empty() {
            String::new()
        } else {
            format!("{prefix}/")
        };
        let mut entries = Vec::new();
        for dir in &state.dirs {
            if let Some(rest) = dir.strip_prefix(&child_prefix)
                && !rest.is_empty()
                && !rest.contains('/')
            {
                entries.push(RemoteEntry {
                    key: dir.clone(),
                    is_dir: true,
                    size_bytes: 0,
                    modified_at: None,
                });
            }
        }
        for (key, file) in &state.files {
            if let Some(rest) = key.strip_prefix(&child_prefix)
                && !rest.is_empty()
                && !rest.contains('/')
            {
                entries.push(RemoteEntry {
                    key: key.clone(),
                    is_dir: false,
                    size_bytes: file.bytes.len() as u64,
                    modified_at: Some(file.modified_at),
                });
            }
        }
        entries.sort_by(|left, right| left.key.cmp(&right.key));
        Ok(entries)
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        validate_remote_key(key)?;
        let mut state = self.lock();
        if let Some(fragment) = state.faults.fail_next_delete_fragment.clone()
            && key.contains(&fragment)
        {
            state.faults.fail_next_delete_fragment = None;
            return Err(CLOUD_LOCKED_ERROR.to_string());
        }
        if state.files.remove(key).is_some() {
            return Ok(());
        }
        if state.dirs.contains(key) {
            let child_prefix = format!("{key}/");
            let has_children = state.dirs.iter().any(|dir| dir.starts_with(&child_prefix))
                || state.files.keys().any(|child| child.starts_with(&child_prefix));
            if has_children {
                return Err(CLOUD_CONFLICT_ERROR.to_string());
            }
            state.dirs.remove(key);
        }
        Ok(())
    }

    fn rename(&self, from_key: &str, to_key: &str) -> Result<(), String> {
        validate_remote_key(from_key)?;
        validate_remote_key(to_key)?;
        if from_key == to_key {
            return Ok(());
        }
        let mut state = self.lock();
        if !state.files.contains_key(from_key) {
            return Err(SNAPSHOT_NOT_FOUND_ERROR.to_string());
        }
        Self::ensure_dirs_locked(&mut state, to_key)?;
        if state.dirs.contains(to_key) {
            return Err(CLOUD_CONFLICT_ERROR.to_string());
        }
        let Some(mut file) = state.files.remove(from_key) else {
            return Err(SNAPSHOT_NOT_FOUND_ERROR.to_string());
        };
        file.modified_at = Utc::now();
        state.files.insert(to_key.to_string(), file);
        Ok(())
    }

    fn supports_atomic_move(&self) -> Result<bool, String> {
        Ok(self.atomic_move)
    }

    fn test_connection(
        &self,
        app_prefix: &str,
        device_prefix: &str,
    ) -> Result<CloudBackupConnectionTestResult, String> {
        default_connection_test(self, app_prefix, device_prefix)
    }
}
