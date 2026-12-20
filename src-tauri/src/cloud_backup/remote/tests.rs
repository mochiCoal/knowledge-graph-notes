use std::io::Cursor;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::folder::{FolderRemoteStorage, FolderRetryPolicy};
use super::layout;
use super::manifest::{self, MANIFEST_APP_NAME};
use super::memory::MemoryRemoteStorage;
use super::retention::{prune_device_snapshots, select_expired_entries};
use super::{
    cleanup_orphan_tmp_files_24h, is_missing_remote_error, is_retryable_remote_error,
    map_http_status, RemoteStorage, CLOUD_CONFLICT_ERROR, CLOUD_LOCKED_ERROR,
};
use crate::models::cloud_backup::{
    CloudBackupManifest, CloudBackupManifestEntry, CloudBackupSnapshotMeta,
};

fn fixed_now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-17T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn created_at(base: DateTime<Utc>, ago: Duration) -> String {
    (base - ago).format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn meta_file_for_stem(stem: &str) -> String {
    format!("snapshots/{stem}.meta.json")
}

fn sample_meta(
    device_id: &str,
    id: &str,
    stem: &str,
    created_at: &str,
) -> CloudBackupSnapshotMeta {
    CloudBackupSnapshotMeta {
        format: 1,
        id: id.to_string(),
        file: format!("snapshots/{stem}.db.age"),
        size_bytes: 4096,
        sha256: "a".repeat(64),
        content_fingerprint: "fp-test".to_string(),
        created_at: created_at.to_string(),
        app_version: "1.0.0".to_string(),
        schema_version: 4,
        device_id: device_id.to_string(),
        device_label: "测试设备".to_string(),
        counts: Default::default(),
        encryption: Default::default(),
        rag_index_included: Some(false),
        size_warning: None,
    }
}

fn entry_for_meta(meta: &CloudBackupSnapshotMeta) -> CloudBackupManifestEntry {
    let stem = meta
        .file
        .rsplit('/')
        .next()
        .unwrap()
        .strip_suffix(".db.age")
        .unwrap();
    CloudBackupManifestEntry::from_meta(meta, &meta_file_for_stem(stem))
}

fn manifest_with_entries(
    device_id: &str,
    device_label: &str,
    snapshots: Vec<CloudBackupManifestEntry>,
) -> CloudBackupManifest {
    CloudBackupManifest {
        format: 1,
        app: MANIFEST_APP_NAME.to_string(),
        device_id: device_id.to_string(),
        device_label: device_label.to_string(),
        updated_at: "2026-12-17T11:00:00Z".to_string(),
        snapshots,
    }
}

fn entry_at(device_id: &str, id: &str, created_at: &str) -> CloudBackupManifestEntry {
    let random = Uuid::new_v4().simple().to_string();
    let stem = format!("kgn-20261217T103000Z-{}", &random[..8]);
    let meta = sample_meta(device_id, id, &stem, created_at);
    entry_for_meta(&meta)
}

fn put_snapshot(
    storage: &dyn RemoteStorage,
    remote_path: &str,
    device_id: &str,
    meta: &CloudBackupSnapshotMeta,
) {
    let file_key = layout::device_key(remote_path, device_id, &meta.file).unwrap();
    let meta_key = layout::device_key(
        remote_path,
        device_id,
        &meta_file_for_stem(
            meta.file
                .rsplit('/')
                .next()
                .unwrap()
                .strip_suffix(".db.age")
                .unwrap(),
        ),
    )
    .unwrap();
    storage.write_bytes(&file_key, b"ciphertext").unwrap();
    storage
        .write_bytes(&meta_key, &manifest::serialize_meta(meta).unwrap())
        .unwrap();
}

fn ids(entries: Vec<CloudBackupManifestEntry>) -> Vec<String> {
    entries.into_iter().map(|entry| entry.id).collect()
}

fn disk_path(root: &Path, key: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for segment in key.split('/') {
        path.push(segment);
    }
    path
}

#[test]
fn layout_encodes_segments_and_rejects_unsafe_paths() {
    assert_eq!(
        layout::remote_app_prefix("knowledge-graph-notes").unwrap(),
        "knowledge-graph-notes"
    );
    let encoded = layout::remote_app_prefix("备份 根/#1").unwrap();
    assert!(!encoded.contains(' '));
    assert!(!encoded.contains('#'));
    assert_eq!(encoded.split('/').count(), 2);
    assert!(layout::validate_remote_key(&encoded).is_ok());

    let chinese = layout::encode_segment("你好 #").unwrap();
    assert!(chinese.contains("%E4%BD%A0%E5%A5%BD"));
    assert!(chinese.contains("%20"));
    assert!(chinese.contains("%23"));
    assert!(layout::validate_remote_key(&chinese).is_ok());

    let reserved = layout::encode_segment("CON").unwrap();
    assert_eq!(reserved, "%43ON");
    assert!(layout::validate_remote_key(&reserved).is_ok());
    let trailing_dot = layout::encode_segment("a.").unwrap();
    assert_eq!(trailing_dot, "a%2E");
    assert!(layout::validate_remote_key(&trailing_dot).is_ok());

    assert!(layout::encode_segment("").is_err());
    assert!(layout::encode_segment(".").is_err());
    assert!(layout::encode_segment("..").is_err());
    assert!(layout::encode_segment("a/b").is_err());
    assert!(layout::encode_segment("a\\b").is_err());
    assert!(layout::encode_segment("a\u{0001}b").is_err());

    assert!(layout::remote_app_prefix("").is_err());
    assert!(layout::remote_app_prefix("../evil").is_err());
    assert!(layout::remote_app_prefix("/absolute").is_err());
    assert!(layout::remote_app_prefix("C:/absolute").is_err());
    assert!(layout::remote_app_prefix("a\\b").is_err());
    assert!(layout::remote_app_prefix("a/\u{0007}").is_err());

    assert!(layout::validate_remote_key("/leading").is_err());
    assert!(layout::validate_remote_key("trailing/").is_err());
    assert!(layout::validate_remote_key("a//b").is_err());
    assert!(layout::validate_remote_key("a b").is_err());
    assert!(layout::validate_remote_key("CON").is_err());
    assert!(layout::validate_remote_key("com1.txt").is_err());
    assert!(layout::validate_remote_key("segment.").is_err());
    assert!(layout::validate_remote_key("bad%2").is_err());

    let device_prefix = layout::device_prefix("knowledge-graph-notes", "设备 1").unwrap();
    assert!(device_prefix.starts_with("knowledge-graph-notes/devices/%E8%AE%BE%E5%A4%87%201"));
    assert!(layout::validate_remote_key(&device_prefix).is_ok());
    assert!(layout::device_prefix("root", "..").is_err());
    assert!(layout::device_key("root", "dev-1", "../evil").is_err());
    assert!(layout::device_key("root", "dev-1", "snapshots/a/../b").is_err());
}

#[test]
fn layout_generates_and_validates_snapshot_names() {
    let now = fixed_now();
    let names = layout::snapshot_file_names_at(now);
    assert!(names.stem.starts_with("kgn-20261217T120000Z-"));
    assert_eq!(names.stem.len(), 29);
    assert_eq!(names.file_name, format!("{}.db.age", names.stem));
    assert_eq!(names.meta_name, format!("{}.meta.json", names.stem));
    assert_eq!(
        layout::snapshot_stem_from_ciphertext_name(&names.file_name),
        Some(names.stem.as_str())
    );
    assert_eq!(
        layout::snapshot_stem_from_meta_name(&names.meta_name),
        Some(names.stem.as_str())
    );
    assert!(layout::validate_snapshot_file_name(&names.file_name).is_ok());
    assert!(layout::validate_snapshot_file_name(&names.meta_name).is_ok());

    assert!(
        layout::snapshot_stem_from_ciphertext_name("kgn-20261217T120000Z-ab12cd34.meta.json")
            .is_none()
    );
    assert!(
        layout::snapshot_stem_from_ciphertext_name("kgn-20261317T120000Z-ab12cd34.db.age")
            .is_none()
    );
    assert!(
        layout::snapshot_stem_from_ciphertext_name("kgn-20261217T120000Z-AB12CD34.db.age")
            .is_none()
    );
    assert!(
        layout::snapshot_stem_from_ciphertext_name("kgn-20261217T120000Z-ab12cd3.db.age").is_none()
    );
    assert!(layout::snapshot_stem_from_meta_name("other-20261217T120000Z-ab12cd34.meta.json").is_none());
    assert!(layout::validate_snapshot_file_name("README.md").is_err());

    let key = layout::device_snapshot_key(
        "knowledge-graph-notes",
        "dev-1",
        &names.file_name,
    )
    .unwrap();
    assert_eq!(
        key,
        format!(
            "knowledge-graph-notes/devices/dev-1/snapshots/{}",
            names.file_name
        )
    );
    assert!(layout::device_snapshot_key("root", "dev-1", "manifest.json").is_err());
}

#[test]
fn manifest_and_meta_roundtrip_and_field_validation() {
    let meta = sample_meta(
        "dev-1",
        "snap-1",
        "kgn-20261217T103000Z-ab12cd34",
        "2026-12-17T10:30:00Z",
    );
    let meta_name = "kgn-20261217T103000Z-ab12cd34.meta.json";
    let meta_bytes = manifest::serialize_meta(&meta).unwrap();
    assert!(meta_bytes.ends_with(b"\n"));
    let parsed_meta =
        manifest::deserialize_meta_for_device(&meta_bytes, "dev-1", meta_name).unwrap();
    assert_eq!(parsed_meta, meta);
    assert!(manifest::deserialize_meta_for_device(&meta_bytes, "dev-2", meta_name).is_err());

    let entry = entry_for_meta(&meta);
    let mut manifest_obj = manifest_with_entries("dev-1", "我的电脑", vec![entry.clone()]);
    let manifest_bytes = manifest::serialize_manifest(&manifest_obj).unwrap();
    let parsed_manifest =
        manifest::deserialize_manifest_for_device(&manifest_bytes, "dev-1").unwrap();
    assert_eq!(parsed_manifest, manifest_obj);
    assert!(manifest::deserialize_manifest_for_device(&manifest_bytes, "dev-2").is_err());

    let mut wrong_app = manifest_obj.clone();
    wrong_app.app = "other-app".to_string();
    let bytes = manifest::serialize_manifest(&wrong_app).unwrap();
    assert!(manifest::deserialize_manifest_for_device(&bytes, "dev-1").is_err());

    let mut wrong_format = manifest_obj.clone();
    wrong_format.format = 2;
    let bytes = manifest::serialize_manifest(&wrong_format).unwrap();
    assert!(manifest::deserialize_manifest_for_device(&bytes, "dev-1").is_err());

    manifest_obj.updated_at = String::new();
    let bytes = manifest::serialize_manifest(&manifest_obj).unwrap();
    assert!(manifest::deserialize_manifest_for_device(&bytes, "dev-1").is_err());

    let mut bad_meta = meta.clone();
    bad_meta.sha256 = "abc".to_string();
    let bytes = manifest::serialize_meta(&bad_meta).unwrap();
    assert!(manifest::deserialize_meta_for_device(&bytes, "dev-1", meta_name).is_err());

    let mut bad_meta = meta.clone();
    bad_meta.file = "snapshots/kgn-20261217T103000Z-ffffffff.db.age".to_string();
    let bytes = manifest::serialize_meta(&bad_meta).unwrap();
    assert!(manifest::deserialize_meta_for_device(&bytes, "dev-1", meta_name).is_err());

    let mut bad_meta = meta.clone();
    bad_meta.size_bytes = 0;
    let bytes = manifest::serialize_meta(&bad_meta).unwrap();
    assert!(manifest::deserialize_meta_for_device(&bytes, "dev-1", meta_name).is_err());

    let mut bad_meta = meta.clone();
    bad_meta.created_at = "not-a-time".to_string();
    let bytes = manifest::serialize_meta(&bad_meta).unwrap();
    assert!(manifest::deserialize_meta_for_device(&bytes, "dev-1", meta_name).is_err());

    let mut bad_entry = entry.clone();
    bad_entry.file = "snapshots/../evil.db.age".to_string();
    assert!(manifest::validate_manifest_entry(&bad_entry).is_err());

    let mut bad_entry = entry.clone();
    bad_entry.meta = "snapshots/kgn-20261217T103000Z-ffffffff.meta.json".to_string();
    assert!(manifest::validate_manifest_entry(&bad_entry).is_err());

    let mut bad_entry = entry;
    bad_entry.sha256 = "not-hex".to_string();
    assert!(manifest::validate_manifest_entry(&bad_entry).is_err());
}

#[test]
fn manifest_save_and_load_sorts_entries_and_fills_label() {
    let storage = MemoryRemoteStorage::new();
    let remote = "knowledge-graph-notes";
    let device = "dev-1";
    let older = entry_at(device, "snap-a", "2026-12-17T10:30:00Z");
    let newer = entry_at(device, "snap-b", "2026-12-17T11:00:00Z");
    let manifest_obj = manifest_with_entries(device, "", vec![older, newer.clone()]);
    manifest::save_manifest(&storage, remote, &manifest_obj).unwrap();

    let loaded =
        manifest::load_manifest_or_rebuild(&storage, remote, device, "传入设备名", fixed_now())
            .unwrap();
    assert!(!loaded.manifest_corrupt);
    assert!(loaded.warning.is_none());
    assert_eq!(loaded.manifest.device_label, "传入设备名");
    assert_eq!(
        loaded
            .manifest
            .snapshots
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        vec!["snap-b", "snap-a"]
    );
    assert_eq!(loaded.manifest.snapshots[0], newer);
}

#[test]
fn missing_manifest_is_rebuilt_from_meta_files() {
    let storage = MemoryRemoteStorage::new();
    let remote = "apps/备份 根";
    let device = "dev-1";
    let meta = sample_meta(
        device,
        "snap-b",
        "kgn-20261217T110000Z-bbbbbbbb",
        "2026-12-17T11:00:00Z",
    );
    put_snapshot(&storage, remote, device, &meta);

    let loaded = manifest::load_manifest_or_rebuild(&storage, remote, device, "离线设备", fixed_now())
        .unwrap();
    assert!(loaded.manifest_corrupt);
    let warning = loaded.warning.as_deref().unwrap();
    assert!(warning.contains("manifest 缺失"));
    assert!(warning.contains("重建"));
    assert_eq!(loaded.manifest.device_label, "离线设备");
    assert_eq!(loaded.manifest.snapshots.len(), 1);
    assert_eq!(loaded.manifest.snapshots[0].id, "snap-b");

    let manifest_key = layout::device_manifest_key(remote, device).unwrap();
    let persisted = storage.read_bytes(&manifest_key).unwrap();
    let parsed = manifest::deserialize_manifest_for_device(&persisted, device).unwrap();
    assert_eq!(parsed.snapshots, loaded.manifest.snapshots);

    let loaded_again =
        manifest::load_manifest_or_rebuild(&storage, remote, device, "离线设备", fixed_now())
            .unwrap();
    assert!(!loaded_again.manifest_corrupt);
    assert!(loaded_again.warning.is_none());
    assert_eq!(loaded_again.manifest.snapshots.len(), 1);
}

#[test]
fn corrupt_manifest_is_rebuilt_and_corrupt_entries_skipped() {
    let storage = MemoryRemoteStorage::new();
    let remote = "apps/备份 根";
    let device = "dev-1";
    let meta_a = sample_meta(
        device,
        "snap-a",
        "kgn-20261217T103000Z-aaaaaaaa",
        "2026-12-17T10:30:00Z",
    );
    let meta_b = sample_meta(
        device,
        "snap-b",
        "kgn-20261217T110000Z-bbbbbbbb",
        "2026-12-17T11:00:00Z",
    );
    put_snapshot(&storage, remote, device, &meta_a);
    put_snapshot(&storage, remote, device, &meta_b);

    storage
        .write_bytes(
            &layout::device_snapshot_key(remote, device, "kgn-20261217T113000Z-cccccccc.db.age")
                .unwrap(),
            b"cipher",
        )
        .unwrap();
    storage
        .write_bytes(
            &layout::device_key(
                remote,
                device,
                "snapshots/kgn-20261217T113000Z-cccccccc.meta.json",
            )
            .unwrap(),
            b"{ broken json",
        )
        .unwrap();

    let meta_d = sample_meta(
        device,
        "snap-d",
        "kgn-20261217T114000Z-dddddddd",
        "2026-12-17T11:40:00Z",
    );
    storage
        .write_bytes(
            &layout::device_key(
                remote,
                device,
                "snapshots/kgn-20261217T114000Z-dddddddd.meta.json",
            )
            .unwrap(),
            &manifest::serialize_meta(&meta_d).unwrap(),
        )
        .unwrap();

    storage
        .write_bytes(
            &layout::device_key(remote, device, "snapshots/broken.meta.json").unwrap(),
            b"{}",
        )
        .unwrap();

    let manifest_key = layout::device_manifest_key(remote, device).unwrap();
    storage
        .write_bytes(&manifest_key, b"{ corrupt manifest")
        .unwrap();

    let loaded =
        manifest::load_manifest_or_rebuild(&storage, remote, device, "我的设备", fixed_now())
            .unwrap();
    assert!(loaded.manifest_corrupt);
    let warning = loaded.warning.as_deref().unwrap();
    assert!(warning.contains("manifest 损坏"));
    assert!(warning.contains("已跳过 3 个损坏条目"));
    assert_eq!(loaded.manifest.device_label, "我的设备");
    assert_eq!(
        loaded
            .manifest
            .snapshots
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        vec!["snap-b", "snap-a"]
    );

    let persisted = storage.read_bytes(&manifest_key).unwrap();
    let parsed = manifest::deserialize_manifest_for_device(&persisted, device).unwrap();
    assert_eq!(parsed.snapshots, loaded.manifest.snapshots);
    let loaded_again =
        manifest::load_manifest_or_rebuild(&storage, remote, device, "我的设备", fixed_now())
            .unwrap();
    assert!(!loaded_again.manifest_corrupt);
    assert!(loaded_again.warning.is_none());
}

#[test]
fn valid_manifest_skips_corrupt_entries_with_warning() {
    let storage = MemoryRemoteStorage::new();
    let remote = "knowledge-graph-notes";
    let device = "dev-1";
    let meta = sample_meta(
        device,
        "snap-a",
        "kgn-20261217T103000Z-aaaaaaaa",
        "2026-12-17T10:30:00Z",
    );
    let valid_entry = entry_for_meta(&meta);
    let mut bad_entry = valid_entry.clone();
    bad_entry.id = "snap-bad".to_string();
    bad_entry.sha256 = "short".to_string();
    let manifest_obj = manifest_with_entries(device, "设备 A", vec![bad_entry, valid_entry]);
    let manifest_key = layout::device_manifest_key(remote, device).unwrap();
    storage
        .write_bytes(
            &manifest_key,
            &manifest::serialize_manifest(&manifest_obj).unwrap(),
        )
        .unwrap();

    let loaded =
        manifest::load_manifest_or_rebuild(&storage, remote, device, "设备 A", fixed_now())
            .unwrap();
    assert!(!loaded.manifest_corrupt);
    assert!(
        loaded
            .warning
            .as_deref()
            .unwrap()
            .contains("1 个损坏条目")
    );
    assert_eq!(loaded.manifest.snapshots.len(), 1);
    assert_eq!(loaded.manifest.snapshots[0].id, "snap-a");
}

#[test]
fn snapshot_bundle_matches_metas_and_skips_corrupt_meta() {
    let storage = MemoryRemoteStorage::new();
    let remote = "knowledge-graph-notes";
    let device = "dev-1";
    let meta_a = sample_meta(
        device,
        "snap-a",
        "kgn-20261217T103000Z-aaaaaaaa",
        "2026-12-17T10:30:00Z",
    );
    let meta_b = sample_meta(
        device,
        "snap-b",
        "kgn-20261217T110000Z-bbbbbbbb",
        "2026-12-17T11:00:00Z",
    );
    put_snapshot(&storage, remote, device, &meta_a);
    put_snapshot(&storage, remote, device, &meta_b);
    let manifest_obj = manifest_with_entries(
        device,
        "设备 A",
        vec![entry_for_meta(&meta_b), entry_for_meta(&meta_a)],
    );
    manifest::save_manifest(&storage, remote, &manifest_obj).unwrap();

    let bundle =
        manifest::load_device_snapshot_bundle(&storage, remote, device, "设备 A", fixed_now())
            .unwrap();
    assert!(!bundle.manifest_corrupt);
    assert!(bundle.warning.is_none());
    assert_eq!(bundle.metas, vec![meta_b.clone(), meta_a.clone()]);

    let old_meta_key = layout::device_key(
        remote,
        device,
        "snapshots/kgn-20261217T103000Z-aaaaaaaa.meta.json",
    )
    .unwrap();
    storage.write_bytes(&old_meta_key, b"{ bad").unwrap();

    let degraded =
        manifest::load_device_snapshot_bundle(&storage, remote, device, "设备 A", fixed_now())
            .unwrap();
    assert!(!degraded.manifest_corrupt);
    assert!(
        degraded
            .warning
            .as_deref()
            .unwrap()
            .contains("损坏的快照元数据")
    );
    assert_eq!(degraded.metas, vec![meta_b]);
    assert_eq!(degraded.manifest.snapshots.len(), 1);
    assert_eq!(degraded.manifest.snapshots[0].id, "snap-b");
}

#[test]
fn manifest_atomic_update_leaves_no_tmp_or_backup() {
    let storage = MemoryRemoteStorage::new();
    let remote = "knowledge-graph-notes";
    let device = "dev-1";
    let v1 = manifest_with_entries(
        device,
        "设备 A",
        vec![entry_at(device, "snap-a", "2026-12-17T10:30:00Z")],
    );
    let v2 = manifest_with_entries(
        device,
        "设备 A",
        vec![
            entry_at(device, "snap-a", "2026-12-17T10:30:00Z"),
            entry_at(device, "snap-b", "2026-12-17T11:00:00Z"),
        ],
    );
    manifest::save_manifest(&storage, remote, &v1).unwrap();
    manifest::save_manifest(&storage, remote, &v2).unwrap();

    let prefix = layout::device_prefix(remote, device).unwrap();
    let keys = storage.keys_with_prefix(&prefix);
    assert!(keys.iter().all(|key| !key.ends_with(".tmp")));
    assert!(keys.iter().all(|key| !key.ends_with(".bak")));
    let manifest_key = layout::device_manifest_key(remote, device).unwrap();
    let bytes = storage.read_bytes(&manifest_key).unwrap();
    let parsed = manifest::deserialize_manifest_for_device(&bytes, device).unwrap();
    assert_eq!(parsed.snapshots.len(), 2);
}

#[test]
fn manifest_fallback_keeps_previous_version_and_restores_on_failure() {
    let storage = MemoryRemoteStorage::without_atomic_move();
    let remote = "knowledge-graph-notes";
    let device = "dev-1";
    let v1 = manifest_with_entries(
        device,
        "设备 A",
        vec![entry_at(device, "snap-a", "2026-12-17T10:30:00Z")],
    );
    let v2 = manifest_with_entries(
        device,
        "设备 A",
        vec![
            entry_at(device, "snap-a", "2026-12-17T10:30:00Z"),
            entry_at(device, "snap-b", "2026-12-17T11:00:00Z"),
        ],
    );
    manifest::save_manifest(&storage, remote, &v1).unwrap();
    manifest::save_manifest(&storage, remote, &v2).unwrap();

    let manifest_key = layout::device_manifest_key(remote, device).unwrap();
    let backup_key = layout::device_manifest_backup_key(remote, device).unwrap();
    let backup_bytes = storage.read_bytes(&backup_key).unwrap();
    let parsed_backup = manifest::deserialize_manifest_for_device(&backup_bytes, device).unwrap();
    assert_eq!(parsed_backup, v1);
    let current =
        manifest::deserialize_manifest_for_device(&storage.read_bytes(&manifest_key).unwrap(), device)
            .unwrap();
    assert_eq!(current, v2);

    let v3 = manifest_with_entries(
        device,
        "设备 A",
        vec![entry_at(device, "snap-c", "2026-12-17T11:30:00Z")],
    );
    storage.fail_next_write_exact_key(&manifest_key);
    let error = manifest::save_manifest(&storage, remote, &v3).unwrap_err();
    assert!(error.starts_with("CLOUD_LOCKED:"));
    let restored =
        manifest::deserialize_manifest_for_device(&storage.read_bytes(&manifest_key).unwrap(), device)
            .unwrap();
    assert_eq!(restored, v2);
}

#[test]
fn retention_never_deletes_latest_and_respects_count() {
    let now = fixed_now();
    let entries = vec![
        entry_at("dev-1", "s-old", &created_at(now, Duration::hours(3))),
        entry_at("dev-1", "s-new", &created_at(now, Duration::hours(1))),
        entry_at("dev-1", "s-mid", &created_at(now, Duration::hours(2))),
    ];

    assert_eq!(
        ids(select_expired_entries(&entries, 1, 0, now)),
        vec!["s-mid", "s-old"]
    );
    assert!(select_expired_entries(&entries, 3, 0, now).is_empty());
    assert!(select_expired_entries(&entries, 10, 7, now).is_empty());

    let latest_and_old = vec![
        entry_at("dev-1", "s-new", &created_at(now, Duration::hours(1))),
        entry_at("dev-1", "s-old", &created_at(now, Duration::hours(2))),
    ];
    assert_eq!(
        ids(select_expired_entries(&latest_and_old, 0, 0, now)),
        vec!["s-old"]
    );
}

#[test]
fn retention_protects_within_days_and_deletes_beyond_boundary() {
    let now = fixed_now();
    let entries = vec![
        entry_at("dev-1", "s-latest", &created_at(now, Duration::hours(1))),
        entry_at("dev-1", "s-6d", &created_at(now, Duration::days(6))),
        entry_at("dev-1", "s-7d", &created_at(now, Duration::days(7))),
        entry_at(
            "dev-1",
            "s-over",
            &created_at(now, Duration::days(7) + Duration::seconds(1)),
        ),
    ];
    assert_eq!(
        ids(select_expired_entries(&entries, 1, 7, now)),
        vec!["s-over"]
    );

    let mixed = vec![
        entry_at("dev-1", "s-1h", &created_at(now, Duration::hours(1))),
        entry_at("dev-1", "s-10h", &created_at(now, Duration::hours(10))),
        entry_at("dev-1", "s-2d", &created_at(now, Duration::days(2))),
        entry_at("dev-1", "s-4d", &created_at(now, Duration::days(4))),
        entry_at("dev-1", "s-5d", &created_at(now, Duration::days(5))),
    ];
    assert_eq!(
        ids(select_expired_entries(&mixed, 2, 3, now)),
        vec!["s-4d", "s-5d"]
    );
}

#[test]
fn retention_ignores_invalid_timestamps_conservatively() {
    let now = fixed_now();
    let mut invalid = entry_at("dev-1", "s-invalid", &created_at(now, Duration::hours(2)));
    invalid.created_at = "not-a-timestamp".to_string();
    let entries = vec![
        entry_at("dev-1", "s-new", &created_at(now, Duration::hours(1))),
        invalid,
        entry_at("dev-1", "s-old", &created_at(now, Duration::days(10))),
    ];
    assert_eq!(
        ids(select_expired_entries(&entries, 1, 0, now)),
        vec!["s-old"]
    );
}

#[test]
fn prune_deletes_old_snapshot_and_manifest_within_device_namespace() {
    let now = fixed_now();
    let remote = "root/备份";
    let device = "dev-1";
    let storage = MemoryRemoteStorage::new();
    let latest = sample_meta(
        device,
        "snap-latest",
        "kgn-20261217T110000Z-aaaaaaaa",
        &created_at(now, Duration::hours(1)),
    );
    let mid = sample_meta(
        device,
        "snap-mid",
        "kgn-20261217T100000Z-bbbbbbbb",
        &created_at(now, Duration::days(2)),
    );
    let old = sample_meta(
        device,
        "snap-old",
        "kgn-20261217T090000Z-cccccccc",
        &created_at(now, Duration::days(10)),
    );
    for meta in [&latest, &mid, &old] {
        put_snapshot(&storage, remote, device, meta);
    }
    let other_key = layout::device_snapshot_key(
        remote,
        "dev-2",
        "kgn-20261217T120000Z-dddddddd.db.age",
    )
    .unwrap();
    storage.write_bytes(&other_key, b"other-device").unwrap();

    let mut manifest_obj = manifest_with_entries(
        device,
        "设备 A",
        vec![
            entry_for_meta(&latest),
            entry_for_meta(&mid),
            entry_for_meta(&old),
        ],
    );
    manifest::save_manifest(&storage, remote, &manifest_obj).unwrap();

    let report = prune_device_snapshots(
        &storage,
        remote,
        device,
        &mut manifest_obj,
        1,
        3,
        now,
        true,
    );
    assert!(report.upload_succeeded);
    assert_eq!(report.selected_snapshot_ids, vec!["snap-old"]);
    assert_eq!(report.deleted_snapshot_ids, vec!["snap-old"]);
    assert_eq!(report.deleted_keys.len(), 2);
    assert!(report.errors.is_empty());
    assert!(report.manifest_saved);
    assert_eq!(manifest_obj.snapshots.len(), 2);
    assert_eq!(manifest_obj.updated_at, "2026-12-17T12:00:00Z");
    assert_eq!(
        manifest_obj
            .snapshots
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        vec!["snap-latest", "snap-mid"]
    );

    let old_file = layout::device_key(remote, device, &old.file).unwrap();
    let old_meta = layout::device_key(remote, device, &meta_file_for_stem(
        old.file.rsplit('/').next().unwrap().strip_suffix(".db.age").unwrap(),
    ))
    .unwrap();
    let latest_file = layout::device_key(remote, device, &latest.file).unwrap();
    assert!(!storage.has_file(&old_file));
    assert!(!storage.has_file(&old_meta));
    assert!(storage.has_file(&latest_file));
    assert!(storage.has_file(&other_key));

    let reloaded =
        manifest::load_manifest_or_rebuild(&storage, remote, device, "设备 A", now).unwrap();
    assert_eq!(reloaded.manifest.snapshots.len(), 2);
    assert_eq!(
        reloaded
            .manifest
            .snapshots
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        vec!["snap-latest", "snap-mid"]
    );
}

#[test]
fn prune_deletion_failure_does_not_block_other_deletions() {
    let now = fixed_now();
    let remote = "root";
    let device = "dev-1";
    let storage = MemoryRemoteStorage::new();
    let latest = sample_meta(
        device,
        "snap-latest",
        "kgn-20261217T110000Z-11111111",
        &created_at(now, Duration::hours(1)),
    );
    let old1 = sample_meta(
        device,
        "snap-old1",
        "kgn-20261217T070000Z-22222222",
        &created_at(now, Duration::days(5)),
    );
    let old2 = sample_meta(
        device,
        "snap-old2",
        "kgn-20261217T060000Z-33333333",
        &created_at(now, Duration::days(6)),
    );
    for meta in [&latest, &old1, &old2] {
        put_snapshot(&storage, remote, device, meta);
    }
    let mut manifest_obj = manifest_with_entries(
        device,
        "设备 A",
        vec![
            entry_for_meta(&latest),
            entry_for_meta(&old1),
            entry_for_meta(&old2),
        ],
    );
    manifest::save_manifest(&storage, remote, &manifest_obj).unwrap();

    storage.fail_next_delete_containing("kgn-20261217T070000Z-22222222.meta.json");
    let report = prune_device_snapshots(
        &storage,
        remote,
        device,
        &mut manifest_obj,
        1,
        3,
        now,
        true,
    );
    assert_eq!(
        report.selected_snapshot_ids,
        vec!["snap-old1", "snap-old2"]
    );
    assert_eq!(report.deleted_snapshot_ids, vec!["snap-old2"]);
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].contains("kgn-20261217T070000Z-22222222.meta.json"));
    assert!(report.errors[0].contains("CLOUD_LOCKED"));
    assert!(report.manifest_saved);

    let old1_file = layout::device_key(remote, device, &old1.file).unwrap();
    let old1_meta = layout::device_key(
        remote,
        device,
        "snapshots/kgn-20261217T070000Z-22222222.meta.json",
    )
    .unwrap();
    let old2_file = layout::device_key(remote, device, &old2.file).unwrap();
    let latest_file = layout::device_key(remote, device, &latest.file).unwrap();
    assert!(!storage.has_file(&old1_file));
    assert!(storage.has_file(&old1_meta));
    assert!(!storage.has_file(&old2_file));
    assert!(storage.has_file(&latest_file));
    assert_eq!(
        manifest_obj
            .snapshots
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        vec!["snap-latest", "snap-old1"]
    );
}

#[test]
fn prune_skips_cleanup_when_upload_failed_or_device_mismatch() {
    let now = fixed_now();
    let remote = "root";
    let device = "dev-1";
    let storage = MemoryRemoteStorage::new();
    let latest = sample_meta(
        device,
        "snap-latest",
        "kgn-20261217T110000Z-aaaaaaaa",
        &created_at(now, Duration::hours(1)),
    );
    let old = sample_meta(
        device,
        "snap-old",
        "kgn-20261217T090000Z-bbbbbbbb",
        &created_at(now, Duration::days(10)),
    );
    put_snapshot(&storage, remote, device, &latest);
    put_snapshot(&storage, remote, device, &old);
    let mut manifest_obj = manifest_with_entries(
        device,
        "设备 A",
        vec![entry_for_meta(&latest), entry_for_meta(&old)],
    );
    manifest::save_manifest(&storage, remote, &manifest_obj).unwrap();
    let before = manifest_obj.clone();

    let report = prune_device_snapshots(
        &storage,
        remote,
        device,
        &mut manifest_obj,
        1,
        0,
        now,
        false,
    );
    assert!(!report.upload_succeeded);
    assert!(report.selected_snapshot_ids.is_empty());
    assert!(report.deleted_snapshot_ids.is_empty());
    assert!(report.deleted_keys.is_empty());
    assert!(report.errors.is_empty());
    assert!(!report.manifest_saved);
    assert_eq!(manifest_obj, before);
    let old_file = layout::device_key(remote, device, &old.file).unwrap();
    assert!(storage.has_file(&old_file));

    let mut foreign_manifest = manifest_with_entries(
        "dev-other",
        "另一台设备",
        vec![entry_for_meta(&old)],
    );
    let foreign_before = foreign_manifest.clone();
    let mismatch = prune_device_snapshots(
        &storage,
        remote,
        device,
        &mut foreign_manifest,
        1,
        0,
        now,
        true,
    );
    assert!(mismatch.selected_snapshot_ids.is_empty());
    assert!(!mismatch.errors.is_empty());
    assert_eq!(foreign_manifest, foreign_before);
    assert!(storage.has_file(&old_file));
}

#[test]
fn folder_adapter_full_lifecycle_with_chinese_and_special_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("备份 根 #1 同步");
    let storage = FolderRemoteStorage::new(root.clone()).unwrap();

    let app_prefix = layout::remote_app_prefix("知识 图谱/#备份").unwrap();
    let device_prefix = layout::device_prefix("知识 图谱/#备份", "设备 A").unwrap();
    let test_result = storage.test_connection(&app_prefix, &device_prefix).unwrap();
    assert!(test_result.ok);
    assert!(test_result.latency_ms >= 0);
    assert_eq!(test_result.message, "连接正常");
    let app_dir = app_prefix
        .split('/')
        .fold(root.clone(), |path, segment| path.join(segment));
    let device_dir = device_prefix
        .split('/')
        .fold(root.clone(), |path, segment| path.join(segment));
    assert!(app_dir.is_dir());
    assert!(!device_dir.exists());
    let leftovers = storage.list_recursive(&app_prefix).unwrap();
    assert!(leftovers.is_empty());

    let snapshot_dir = layout::device_snapshots_prefix("知识 图谱/#备份", "设备 A").unwrap();
    storage.create_dir_all(&snapshot_dir).unwrap();
    let file_key = layout::device_snapshot_key(
        "知识 图谱/#备份",
        "设备 A",
        "kgn-20261217T103000Z-ab12cd34.db.age",
    )
    .unwrap();
    let payload = "快照内容 snapshot bytes".as_bytes();
    storage.write_bytes(&file_key, payload).unwrap();
    let mut downloaded = Vec::new();
    let bytes = storage
        .read_to_writer(&file_key, &mut downloaded)
        .unwrap();
    assert_eq!(bytes, payload.len() as u64);
    assert_eq!(downloaded, payload);

    let updated = b"updated snapshot bytes";
    storage.write_bytes_atomic(&file_key, updated).unwrap();
    assert_eq!(storage.read_bytes(&file_key).unwrap(), updated.to_vec());

    let entries = storage.list(&snapshot_dir).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, file_key);
    assert!(!entries[0].is_dir);
    assert_eq!(entries[0].size_bytes, updated.len() as u64);
    assert!(entries[0].modified_at.is_some());
    assert!(
        storage
            .list_recursive(&device_prefix)
            .unwrap()
            .iter()
            .all(|entry| !entry.key.ends_with(".tmp"))
    );

    let missing_key = layout::device_snapshot_key(
        "知识 图谱/#备份",
        "设备 A",
        "kgn-20261217T110000Z-ffffffff.db.age",
    )
    .unwrap();
    let mut missing_out = Vec::new();
    let error = storage
        .read_to_writer(&missing_key, &mut missing_out)
        .unwrap_err();
    assert!(error.starts_with("SNAPSHOT_NOT_FOUND:"));
    assert!(storage.list("missing/prefix").unwrap().is_empty());

    let traversal_error = storage.write_bytes("../escape.txt", b"bad").unwrap_err();
    assert!(traversal_error.starts_with("CLOUD_PATH_INVALID:"));
    assert!(!temp.path().join("escape.txt").exists());
    assert!(!root.parent().unwrap().join("escape.txt").exists());

    let disk_file = disk_path(&root, &file_key);
    assert!(disk_file.exists());
    storage.delete(&file_key).unwrap();
    assert!(!disk_file.exists());
    assert!(storage.read_bytes(&file_key).is_err());
    storage.delete(&file_key).unwrap();
    assert!(root.is_dir());

    assert!(storage.supports_atomic_move().unwrap());
    assert!(FolderRemoteStorage::new("relative/path").is_err());
    let file_root = temp.path().join("a-file");
    std::fs::write(&file_root, b"x").unwrap();
    assert_eq!(
        FolderRemoteStorage::new(file_root).err().unwrap(),
        CLOUD_CONFLICT_ERROR
    );
}

#[test]
fn folder_adapter_creates_dirs_and_renames_with_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("nested-root");
    let storage = FolderRemoteStorage::new(root.clone()).unwrap();
    let src = "app/devices/dev-1/snapshots/a.tmp";
    let dest = "app/devices/dev-1/snapshots/renamed.db.age";
    storage.write_bytes(src, b"source").unwrap();
    storage.write_bytes(dest, b"old-dest").unwrap();
    assert!(root.is_dir());

    storage.rename(src, dest).unwrap();
    assert_eq!(storage.read_bytes(dest).unwrap(), b"source".to_vec());
    let missing = storage.read_bytes(src).unwrap_err();
    assert!(missing.starts_with("SNAPSHOT_NOT_FOUND:"));

    let dest2 = "app/devices/dev-1/other/nested/b.db.age";
    storage.rename(dest, dest2).unwrap();
    assert_eq!(storage.read_bytes(dest2).unwrap(), b"source".to_vec());
    let nested = storage
        .list("app/devices/dev-1/other/nested")
        .unwrap();
    assert_eq!(nested.len(), 1);
    assert_eq!(nested[0].key, dest2);

    let rename_missing = storage
        .rename("app/devices/dev-1/missing.db.age", dest2)
        .unwrap_err();
    assert!(rename_missing.starts_with("SNAPSHOT_NOT_FOUND:"));

    storage
        .create_dir_all("app/devices/dev-1/somedir")
        .unwrap();
    storage
        .write_bytes("app/devices/dev-1/src2.txt", b"x")
        .unwrap();
    let conflict = storage
        .rename("app/devices/dev-1/src2.txt", "app/devices/dev-1/somedir")
        .unwrap_err();
    assert!(conflict.starts_with("CLOUD_CONFLICT:"), "got {conflict}");
}

#[cfg(windows)]
#[test]
fn folder_adapter_retries_locked_file_and_maps_lock_conflict() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::mpsc;
    use std::time::Duration as StdDuration;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("locks");
    let storage = FolderRemoteStorage::with_retry_policy(
        root.clone(),
        FolderRetryPolicy {
            max_attempts: 8,
            base_delay_ms: 15,
        },
    )
    .unwrap();
    let key = "app/devices/dev-1/manifest.json";
    storage.write_bytes(key, b"before").unwrap();
    let target = disk_path(&root, key);
    let (locked_tx, locked_rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let _held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&target)
            .unwrap();
        locked_tx.send(()).unwrap();
        std::thread::sleep(StdDuration::from_millis(120));
    });
    locked_rx.recv().unwrap();
    storage.write_bytes(key, b"after").unwrap();
    assert_eq!(storage.read_bytes(key).unwrap(), b"after".to_vec());
    handle.join().unwrap();

    let (locked_tx, locked_rx) = mpsc::channel();
    let target = disk_path(&root, key);
    let handle = std::thread::spawn(move || {
        let _held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&target)
            .unwrap();
        locked_tx.send(()).unwrap();
        std::thread::sleep(StdDuration::from_millis(120));
    });
    locked_rx.recv().unwrap();
    storage.write_bytes_atomic(key, b"atomic-after").unwrap();
    assert_eq!(storage.read_bytes(key).unwrap(), b"atomic-after".to_vec());
    handle.join().unwrap();
    let prefix = layout::device_prefix("app", "dev-1").unwrap();
    assert!(
        storage
            .list_recursive(&prefix)
            .unwrap()
            .iter()
            .all(|entry| !entry.key.ends_with(".tmp"))
    );

    let quick = FolderRemoteStorage::with_retry_policy(
        root.clone(),
        FolderRetryPolicy {
            max_attempts: 2,
            base_delay_ms: 5,
        },
    )
    .unwrap();
    let locked_key = "app/devices/dev-1/locked.txt";
    quick.write_bytes(locked_key, b"data").unwrap();
    let locked_path = disk_path(&root, locked_key);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&locked_path)
        .unwrap();
    let delete_error = quick.delete(locked_key).unwrap_err();
    assert!(delete_error.starts_with("CLOUD_LOCKED:"));
    let write_error = quick.write_bytes(locked_key, b"more").unwrap_err();
    assert!(write_error.starts_with("CLOUD_LOCKED:"));
    drop(held);
    quick.delete(locked_key).unwrap();
}

#[test]
fn orphan_tmp_cleanup_removes_only_expired_tmp_files_in_memory() {
    let storage = MemoryRemoteStorage::new();
    let now = fixed_now();
    let old_time = now - Duration::hours(25);
    let boundary_time = now - Duration::hours(24);
    let fresh_time = now - Duration::hours(1);
    let prefix = "app/devices/dev-1";
    let old_key = format!("{prefix}/manifest.json.tmp");
    let nested_old_key = format!("{prefix}/snapshots/nested/old.tmp");
    let fresh_key = format!("{prefix}/snapshots/fresh.tmp");
    let boundary_key = format!("{prefix}/snapshots/boundary.tmp");
    let keep_key = format!("{prefix}/snapshots/keep.db.age");
    storage.insert_file(&old_key, b"old", old_time).unwrap();
    storage
        .insert_file(&nested_old_key, b"old", old_time)
        .unwrap();
    storage
        .insert_file(&fresh_key, b"fresh", fresh_time)
        .unwrap();
    storage
        .insert_file(&boundary_key, b"boundary", boundary_time)
        .unwrap();
    storage
        .insert_file(&keep_key, b"keep", old_time)
        .unwrap();

    let report = cleanup_orphan_tmp_files_24h(&storage, prefix, now).unwrap();
    let mut deleted = report.deleted.clone();
    deleted.sort();
    let mut expected = vec![old_key.clone(), nested_old_key.clone()];
    expected.sort();
    assert_eq!(deleted, expected);
    assert!(report.skipped.is_empty());
    assert!(report.errors.is_empty());
    assert!(!storage.has_file(&old_key));
    assert!(!storage.has_file(&nested_old_key));
    assert!(storage.has_file(&fresh_key));
    assert!(storage.has_file(&boundary_key));
    assert!(storage.has_file(&keep_key));
}

#[test]
fn orphan_tmp_cleanup_removes_only_expired_tmp_files_in_folder() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("tmp-clean");
    let storage = FolderRemoteStorage::new(root.clone()).unwrap();
    let prefix = "app/devices/dev-1";
    let old_key = format!("{prefix}/old.tmp");
    let fresh_key = format!("{prefix}/fresh.tmp");
    let keep_key = format!("{prefix}/keep.db.age");
    storage.write_bytes(&old_key, b"old").unwrap();
    storage.write_bytes(&fresh_key, b"fresh").unwrap();
    storage.write_bytes(&keep_key, b"keep").unwrap();

    let old_path = disk_path(&root, &old_key);
    let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 3600);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&old_path)
        .unwrap();
    file.set_modified(old_time).unwrap();
    drop(file);

    let report = cleanup_orphan_tmp_files_24h(&storage, prefix, Utc::now()).unwrap();
    assert_eq!(report.deleted, vec![old_key.clone()]);
    assert!(report.errors.is_empty());
    assert!(!old_path.exists());
    assert!(disk_path(&root, &fresh_key).exists());
    assert!(disk_path(&root, &keep_key).exists());
}

#[test]
fn memory_connection_test_and_error_mapping() {
    let storage = MemoryRemoteStorage::new();
    let app_prefix = "knowledge-graph-notes";
    let device_prefix = layout::device_prefix(app_prefix, "dev-1").unwrap();
    let result = storage.test_connection(app_prefix, &device_prefix).unwrap();
    assert!(result.ok);
    assert!(result.latency_ms >= 0);
    assert_eq!(result.message, "连接正常");
    assert!(storage.file_keys().is_empty());

    assert!(map_http_status(401).starts_with("CLOUD_AUTH_FAILED:"));
    assert!(map_http_status(403).starts_with("CLOUD_AUTH_FAILED:"));
    assert!(map_http_status(404).starts_with("CLOUD_PATH_INVALID:"));
    assert!(map_http_status(408).starts_with("CLOUD_TIMEOUT:"));
    assert!(map_http_status(409).starts_with("CLOUD_CONFLICT:"));
    assert!(map_http_status(423).starts_with("CLOUD_LOCKED:"));
    assert!(map_http_status(429).starts_with("CLOUD_RATE_LIMITED:"));
    assert!(map_http_status(507).starts_with("CLOUD_QUOTA_EXCEEDED:"));
    assert!(map_http_status(500).starts_with("CLOUD_UNREACHABLE:"));
    assert!(map_http_status(302).starts_with("CLOUD_UNREACHABLE:"));

    assert!(is_retryable_remote_error(CLOUD_LOCKED_ERROR));
    assert!(is_retryable_remote_error("CLOUD_RATE_LIMITED: x"));
    assert!(is_retryable_remote_error("CLOUD_TIMEOUT: x"));
    assert!(is_retryable_remote_error("CLOUD_UNREACHABLE: x"));
    assert!(!is_retryable_remote_error("CLOUD_AUTH_FAILED: x"));
    assert!(!is_retryable_remote_error("CLOUD_PATH_INVALID: x"));
    assert!(!is_retryable_remote_error("CLOUD_CONFLICT: x"));
    assert!(!is_retryable_remote_error("SNAPSHOT_NOT_FOUND: x"));
    assert!(is_missing_remote_error("SNAPSHOT_NOT_FOUND: x"));
    assert!(!is_missing_remote_error("CLOUD_PATH_INVALID: x"));
}

#[test]
fn memory_write_atomic_uses_tmp_then_rename() {
    let storage = MemoryRemoteStorage::new();
    let key = "app/devices/dev-1/snapshots/test.db.age";
    let mut cursor = Cursor::new(b"payload".as_slice());
    storage.write_atomic(key, &mut cursor).unwrap();
    assert_eq!(storage.read_bytes(key).unwrap(), b"payload".to_vec());
    assert!(!storage.has_file(&format!("{key}.tmp")));
}
