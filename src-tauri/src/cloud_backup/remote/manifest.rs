#![allow(dead_code)]

use std::collections::HashSet;

use chrono::{DateTime, SecondsFormat, Utc};

use super::layout::{
    self, MANIFEST_FILE_NAME, SNAPSHOTS_DIR_NAME, SNAPSHOT_CIPHERTEXT_SUFFIX,
    SNAPSHOT_META_SUFFIX,
};
use super::{RemoteStorage, SNAPSHOT_NOT_FOUND_ERROR, CLOUD_PATH_INVALID_ERROR};
use crate::models::cloud_backup::{
    CloudBackupManifest, CloudBackupManifestEntry, CloudBackupSnapshotMeta,
};

const MANIFEST_FORMAT_VERSION: i64 = 1;
pub(crate) const MANIFEST_APP_NAME: &str = "knowledge-graph-notes";

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn is_hex_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_valid_created_at(value: &str) -> bool {
    !value.trim().is_empty() && DateTime::parse_from_rfc3339(value).is_ok()
}

fn parse_created_at(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

fn is_missing_manifest_error(error: &str) -> bool {
    error.starts_with("SNAPSHOT_NOT_FOUND:")
        || error.starts_with("CLOUD_PATH_INVALID:")
}

pub(crate) fn serialize_manifest(manifest: &CloudBackupManifest) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(manifest)
        .map_err(|_| validation_error("manifest 序列化失败"))?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(crate) fn serialize_meta(meta: &CloudBackupSnapshotMeta) -> Result<Vec<u8>, String> {
    let mut bytes = serde_json::to_vec_pretty(meta)
        .map_err(|_| validation_error("快照元数据序列化失败"))?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(crate) fn deserialize_manifest_for_device(
    bytes: &[u8],
    expected_device_id: &str,
) -> Result<CloudBackupManifest, String> {
    let manifest: CloudBackupManifest =
        serde_json::from_slice(bytes).map_err(|_| validation_error("manifest 损坏"))?;
    if manifest.format != MANIFEST_FORMAT_VERSION
        || manifest.app != MANIFEST_APP_NAME
        || manifest.device_id.trim().is_empty()
        || manifest.device_id.trim() != expected_device_id.trim()
        || !is_valid_created_at(&manifest.updated_at)
    {
        return Err(validation_error("manifest 字段不合法"));
    }
    Ok(manifest)
}

pub(crate) fn entry_relative_names(
    entry: &CloudBackupManifestEntry,
) -> Result<(&str, &str), String> {
    let file_name = entry
        .file
        .strip_prefix(&format!("{SNAPSHOTS_DIR_NAME}/"))
        .filter(|name| !name.contains('/'))
        .ok_or_else(|| validation_error("manifest 快照文件路径不合法"))?;
    let meta_name = entry
        .meta
        .strip_prefix(&format!("{SNAPSHOTS_DIR_NAME}/"))
        .filter(|name| !name.contains('/'))
        .ok_or_else(|| validation_error("manifest 元数据路径不合法"))?;
    layout::validate_remote_key(&entry.file)
        .map_err(|_| validation_error("manifest 快照文件路径不合法"))?;
    layout::validate_remote_key(&entry.meta)
        .map_err(|_| validation_error("manifest 元数据路径不合法"))?;
    let Some(file_stem) = layout::snapshot_stem_from_ciphertext_name(file_name) else {
        return Err(validation_error("manifest 快照文件名不合法"));
    };
    let Some(meta_stem) = layout::snapshot_stem_from_meta_name(meta_name) else {
        return Err(validation_error("manifest 元数据文件名不合法"));
    };
    if file_stem != meta_stem {
        return Err(validation_error("manifest 快照与元数据文件名不匹配"));
    }
    Ok((file_name, meta_name))
}

pub(crate) fn validate_manifest_entry(entry: &CloudBackupManifestEntry) -> Result<(), String> {
    if entry.id.trim().is_empty()
        || !is_hex_digest(&entry.sha256)
        || entry.size_bytes <= 0
        || entry.content_fingerprint.trim().is_empty()
        || !is_valid_created_at(&entry.created_at)
        || entry.app_version.trim().is_empty()
        || entry.schema_version <= 0
    {
        return Err(validation_error("manifest 快照条目字段不合法"));
    }
    entry_relative_names(entry)?;
    Ok(())
}

fn validate_meta_fields(
    meta: &CloudBackupSnapshotMeta,
    expected_device_id: &str,
    expected_meta_file_name: &str,
) -> Result<(), String> {
    let Some(stem) = layout::snapshot_stem_from_meta_name(expected_meta_file_name) else {
        return Err(validation_error("快照元数据文件名不合法"));
    };
    let expected_file = format!("{SNAPSHOTS_DIR_NAME}/{stem}{SNAPSHOT_CIPHERTEXT_SUFFIX}");
    if meta.format != MANIFEST_FORMAT_VERSION
        || meta.id.trim().is_empty()
        || meta.device_id.trim().is_empty()
        || meta.device_id.trim() != expected_device_id.trim()
        || meta.file != expected_file
        || !is_hex_digest(&meta.sha256)
        || meta.size_bytes <= 0
        || meta.content_fingerprint.trim().is_empty()
        || !is_valid_created_at(&meta.created_at)
        || meta.app_version.trim().is_empty()
        || meta.schema_version <= 0
    {
        return Err(validation_error("快照元数据字段不合法"));
    }
    Ok(())
}

pub(crate) fn deserialize_meta_for_device(
    bytes: &[u8],
    expected_device_id: &str,
    expected_meta_file_name: &str,
) -> Result<CloudBackupSnapshotMeta, String> {
    let meta: CloudBackupSnapshotMeta =
        serde_json::from_slice(bytes).map_err(|_| validation_error("快照元数据损坏"))?;
    validate_meta_fields(&meta, expected_device_id, expected_meta_file_name)?;
    Ok(meta)
}

fn sort_manifest_entries_newest_first(entries: &mut [CloudBackupManifestEntry]) {
    entries.sort_by(|left, right| {
        let left_time = parse_created_at(&left.created_at);
        let right_time = parse_created_at(&right.created_at);
        right_time
            .cmp(&left_time)
            .then_with(|| right.id.cmp(&left.id))
            .then_with(|| left.file.cmp(&right.file))
    });
}

fn clean_manifest_entries(
    entries: Vec<CloudBackupManifestEntry>,
) -> (Vec<CloudBackupManifestEntry>, usize) {
    let mut cleaned = Vec::with_capacity(entries.len());
    let mut seen_ids = HashSet::new();
    let mut skipped = 0_usize;
    for entry in entries {
        if validate_manifest_entry(&entry).is_err() || !seen_ids.insert(entry.id.clone()) {
            skipped += 1;
            continue;
        }
        cleaned.push(entry);
    }
    sort_manifest_entries_newest_first(&mut cleaned);
    (cleaned, skipped)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadedManifest {
    pub manifest: CloudBackupManifest,
    pub manifest_corrupt: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceSnapshotBundle {
    pub manifest: CloudBackupManifest,
    pub metas: Vec<CloudBackupSnapshotMeta>,
    pub manifest_corrupt: bool,
    pub warning: Option<String>,
}

pub(crate) fn save_manifest(
    storage: &dyn RemoteStorage,
    remote_path: &str,
    manifest: &CloudBackupManifest,
) -> Result<(), String> {
    let device_id = manifest.device_id.trim();
    if device_id.is_empty() {
        return Err(validation_error("manifest 缺少设备 ID"));
    }
    if manifest.format != MANIFEST_FORMAT_VERSION || manifest.app != MANIFEST_APP_NAME {
        return Err(validation_error("manifest 格式或应用标识不合法"));
    }
    for entry in &manifest.snapshots {
        validate_manifest_entry(entry)?;
    }

    let prefix = layout::device_prefix(remote_path, device_id)?;
    let manifest_key = layout::device_manifest_key(remote_path, device_id)?;
    let backup_key = layout::device_manifest_backup_key(remote_path, device_id)?;
    storage.create_dir_all(&prefix)?;
    let bytes = serialize_manifest(manifest)?;

    if storage.supports_atomic_move()? {
        let result = storage.write_bytes_atomic(&manifest_key, &bytes);
        if result.is_ok() {
            let _ = storage.delete(&backup_key);
        }
        return result;
    }

    let previous = match storage.read_bytes(&manifest_key) {
        Ok(bytes) => Some(bytes),
        Err(error) if is_missing_manifest_error(&error) => None,
        Err(error) => return Err(error),
    };
    if let Some(previous) = previous.as_deref() {
        storage.write_bytes(&backup_key, previous)?;
    }
    match storage.write_bytes(&manifest_key, &bytes) {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Some(previous) = previous.as_deref() {
                let _ = storage.write_bytes(&manifest_key, previous);
            }
            Err(error)
        }
    }
}

pub(crate) fn load_manifest_or_rebuild(
    storage: &dyn RemoteStorage,
    remote_path: &str,
    device_id: &str,
    device_label: &str,
    now: DateTime<Utc>,
) -> Result<LoadedManifest, String> {
    let device_id = device_id.trim();
    if device_id.is_empty() {
        return Err(validation_error("设备 ID 不能为空"));
    }
    let manifest_key = layout::device_manifest_key(remote_path, device_id)?;
    let mut reason = "manifest 损坏，已从 .meta.json 重建".to_string();

    match storage.read_bytes(&manifest_key) {
        Ok(bytes) => match deserialize_manifest_for_device(&bytes, device_id) {
            Ok(mut manifest) => {
                if manifest.device_label.trim().is_empty() && !device_label.trim().is_empty() {
                    manifest.device_label = device_label.trim().to_string();
                }
                let (entries, skipped) = clean_manifest_entries(manifest.snapshots);
                manifest.snapshots = entries;
                let warning = if skipped > 0 {
                    Some(format!("manifest 中存在 {skipped} 个损坏条目，已跳过"))
                } else {
                    None
                };
                return Ok(LoadedManifest {
                    manifest,
                    manifest_corrupt: false,
                    warning,
                });
            }
            Err(_) => {}
        },
        Err(error) if is_missing_manifest_error(&error) => {
            reason = "manifest 缺失，已从 .meta.json 重建".to_string();
        }
        Err(error) => return Err(error),
    }

    rebuild_manifest_from_metas(
        storage,
        remote_path,
        device_id,
        device_label,
        now,
        reason,
    )
}

fn rebuild_manifest_from_metas(
    storage: &dyn RemoteStorage,
    remote_path: &str,
    device_id: &str,
    device_label: &str,
    now: DateTime<Utc>,
    reason: String,
) -> Result<LoadedManifest, String> {
    let snapshots_prefix = layout::device_snapshots_prefix(remote_path, device_id)?;
    let listed = storage.list(&snapshots_prefix)?;
    let mut ciphertext_names = HashSet::new();
    for entry in &listed {
        if entry.is_dir {
            continue;
        }
        let Some(name) = entry.key.rsplit('/').next() else {
            continue;
        };
        if layout::snapshot_stem_from_ciphertext_name(name).is_some() {
            ciphertext_names.insert(name.to_string());
        }
    }

    let mut entries = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut skipped = 0_usize;
    for entry in &listed {
        if entry.is_dir {
            continue;
        }
        let Some(name) = entry.key.rsplit('/').next() else {
            continue;
        };
        let Some(stem) = layout::snapshot_stem_from_meta_name(name) else {
            if name.ends_with(SNAPSHOT_META_SUFFIX) {
                skipped += 1;
            }
            continue;
        };
        let expected_key = match layout::device_snapshot_key(remote_path, device_id, name) {
            Ok(key) => key,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        if entry.key != expected_key {
            skipped += 1;
            continue;
        }
        let meta = match storage
            .read_bytes(&expected_key)
            .and_then(|bytes| deserialize_meta_for_device(&bytes, device_id, name))
        {
            Ok(meta) => meta,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let ciphertext_name = format!("{stem}{SNAPSHOT_CIPHERTEXT_SUFFIX}");
        if !ciphertext_names.contains(&ciphertext_name) || !seen_ids.insert(meta.id.clone()) {
            skipped += 1;
            continue;
        }
        entries.push(CloudBackupManifestEntry::from_meta(
            &meta,
            &format!("{SNAPSHOTS_DIR_NAME}/{name}"),
        ));
    }
    sort_manifest_entries_newest_first(&mut entries);

    let label = if device_label.trim().is_empty() {
        String::new()
    } else {
        device_label.trim().to_string()
    };
    let manifest = CloudBackupManifest {
        format: MANIFEST_FORMAT_VERSION,
        app: MANIFEST_APP_NAME.to_string(),
        device_id: device_id.trim().to_string(),
        device_label: label,
        updated_at: now
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Secs, true),
        snapshots: entries,
    };

    let mut warnings = vec![reason];
    if skipped > 0 {
        warnings.push(format!("已跳过 {skipped} 个损坏条目"));
    }
    let warning = Some(warnings.join("，"));
    let _ = save_manifest(storage, remote_path, &manifest);

    Ok(LoadedManifest {
        manifest,
        manifest_corrupt: true,
        warning,
    })
}

pub(crate) fn load_device_snapshot_bundle(
    storage: &dyn RemoteStorage,
    remote_path: &str,
    device_id: &str,
    device_label: &str,
    now: DateTime<Utc>,
) -> Result<DeviceSnapshotBundle, String> {
    let loaded = load_manifest_or_rebuild(storage, remote_path, device_id, device_label, now)?;
    let mut kept_entries = Vec::new();
    let mut metas = Vec::new();
    let mut corrupt_meta_count = 0_usize;

    for entry in &loaded.manifest.snapshots {
        let Ok((_file_name, meta_name)) = entry_relative_names(entry) else {
            corrupt_meta_count += 1;
            continue;
        };
        let meta_key = layout::device_key(remote_path, device_id, &entry.meta)?;
        match storage
            .read_bytes(&meta_key)
            .and_then(|bytes| deserialize_meta_for_device(&bytes, device_id, meta_name))
        {
            Ok(meta)
                if meta.id == entry.id
                    && meta.file == entry.file
                    && meta.sha256 == entry.sha256
                    && meta.created_at == entry.created_at =>
            {
                metas.push(meta);
                kept_entries.push(entry.clone());
            }
            _ => corrupt_meta_count += 1,
        }
    }

    let mut warnings = Vec::new();
    if let Some(warning) = loaded.warning {
        warnings.push(warning);
    }
    if corrupt_meta_count > 0 {
        warnings.push(format!("已跳过 {corrupt_meta_count} 个损坏的快照元数据"));
    }
    let warning = if warnings.is_empty() {
        None
    } else {
        Some(warnings.join("；"))
    };
    let mut manifest = loaded.manifest;
    manifest.snapshots = kept_entries;
    Ok(DeviceSnapshotBundle {
        manifest,
        metas,
        manifest_corrupt: loaded.manifest_corrupt,
        warning,
    })
}

pub(crate) fn manifest_relative_meta_key(entry: &CloudBackupManifestEntry) -> Result<&str, String> {
    let (_file_name, meta_name) = entry_relative_names(entry)?;
    Ok(meta_name)
}

pub(crate) fn manifest_meta_key(
    remote_path: &str,
    device_id: &str,
    entry: &CloudBackupManifestEntry,
) -> Result<String, String> {
    layout::device_key(remote_path, device_id, &entry.meta)
}

pub(crate) fn manifest_snapshot_key(
    remote_path: &str,
    device_id: &str,
    entry: &CloudBackupManifestEntry,
) -> Result<String, String> {
    layout::device_key(remote_path, device_id, &entry.file)
}

pub(crate) fn manifest_file_name() -> &'static str {
    MANIFEST_FILE_NAME
}

pub(crate) fn missing_snapshot_error() -> &'static str {
    SNAPSHOT_NOT_FOUND_ERROR
}

pub(crate) fn invalid_path_error() -> &'static str {
    CLOUD_PATH_INVALID_ERROR
}
