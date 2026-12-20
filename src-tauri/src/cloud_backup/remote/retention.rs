#![allow(dead_code)]

use std::collections::HashSet;

use chrono::{DateTime, Duration, SecondsFormat, Utc};

use super::layout;
use super::manifest::{save_manifest, validate_manifest_entry};
use super::RemoteStorage;
use crate::models::cloud_backup::{CloudBackupManifest, CloudBackupManifestEntry};

fn parse_created_at(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

pub(crate) fn select_expired_entries(
    entries: &[CloudBackupManifestEntry],
    retention_count: i64,
    retention_days: i64,
    now: DateTime<Utc>,
) -> Vec<CloudBackupManifestEntry> {
    let now = now.with_timezone(&Utc);
    let keep_count = retention_count.max(1);
    let mut valid: Vec<(DateTime<Utc>, &CloudBackupManifestEntry)> = Vec::new();
    for entry in entries {
        if let Some(created_at) = parse_created_at(&entry.created_at) {
            valid.push((created_at, entry));
        }
    }
    valid.sort_by(|(left_time, left), (right_time, right)| {
        right_time
            .cmp(left_time)
            .then_with(|| right.id.cmp(&left.id))
            .then_with(|| left.file.cmp(&right.file))
    });

    let mut expired = Vec::new();
    for (index, (created_at, entry)) in valid.into_iter().enumerate() {
        let rank = index as i64 + 1;
        if rank <= keep_count {
            continue;
        }
        if retention_days > 0 {
            let age = now.signed_duration_since(created_at);
            if age <= Duration::days(retention_days) {
                continue;
            }
        }
        expired.push(entry.clone());
    }
    expired
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct PruneReport {
    pub upload_succeeded: bool,
    pub selected_snapshot_ids: Vec<String>,
    pub deleted_snapshot_ids: Vec<String>,
    pub deleted_keys: Vec<String>,
    pub errors: Vec<String>,
    pub manifest_saved: bool,
}

pub(crate) fn prune_device_snapshots(
    storage: &dyn RemoteStorage,
    remote_path: &str,
    device_id: &str,
    manifest: &mut CloudBackupManifest,
    retention_count: i64,
    retention_days: i64,
    now: DateTime<Utc>,
    upload_succeeded: bool,
) -> PruneReport {
    let mut report = PruneReport {
        upload_succeeded,
        ..PruneReport::default()
    };
    if !upload_succeeded {
        return report;
    }
    let device_id = device_id.trim();
    if manifest.device_id.trim() != device_id {
        report
            .errors
            .push("VALIDATION_FAILED: 设备 ID 与 manifest 不一致，跳过清理".to_string());
        return report;
    }

    let expired = select_expired_entries(&manifest.snapshots, retention_count, retention_days, now);
    report.selected_snapshot_ids = expired.iter().map(|entry| entry.id.clone()).collect();

    let mut deleted_ids = HashSet::new();
    for entry in &expired {
        if validate_manifest_entry(entry).is_err() {
            report.errors.push(format!(
                "{}: manifest 条目无效，跳过删除",
                entry.id
            ));
            continue;
        }
        let file_key = match layout::device_key(remote_path, device_id, &entry.file) {
            Ok(key) => key,
            Err(error) => {
                report
                    .errors
                    .push(format!("{}: {}", entry.file, error));
                continue;
            }
        };
        let meta_key = match layout::device_key(remote_path, device_id, &entry.meta) {
            Ok(key) => key,
            Err(error) => {
                report
                    .errors
                    .push(format!("{}: {}", entry.meta, error));
                continue;
            }
        };

        let mut entry_failed = false;
        for key in [&file_key, &meta_key] {
            match storage.delete(key) {
                Ok(()) => report.deleted_keys.push(key.clone()),
                Err(error) => {
                    entry_failed = true;
                    report.errors.push(format!("{}: {}", key, error));
                }
            }
        }
        if !entry_failed {
            deleted_ids.insert(entry.id.clone());
            report.deleted_snapshot_ids.push(entry.id.clone());
        }
    }

    if !deleted_ids.is_empty() {
        manifest
            .snapshots
            .retain(|entry| !deleted_ids.contains(&entry.id));
        manifest.updated_at = now
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        match save_manifest(storage, remote_path, manifest) {
            Ok(()) => report.manifest_saved = true,
            Err(error) => report.errors.push(format!("manifest: {}", error)),
        }
    }

    report
}
