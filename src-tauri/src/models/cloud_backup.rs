//! 云端备份（第一期 · 单设备快照备份）数据模型。
//!
//! 约定：
//! 1. 与 SQLite 表 / 命令响应对应的结构沿用 `snake_case` 字段，与现有 `rag` / `backup`
//!    模型保持一致；
//! 2. 命令入参使用 `camelCase`（`#[serde(rename_all = "camelCase")]`）并拒绝未知字段，
//!    确保密码 / 口令等敏感字段无法通过配置保存接口进入；
//! 3. `cloud-backup://progress` / `finished` / `status` 事件负载按任务书使用 `camelCase`；
//! 4. 配置视图（`CloudBackupConfigView`）只暴露 `has_password` / `has_passphrase` 布尔值，
//!    不包含 `password_ref` / `passphrase_ref`。

use serde::{Deserialize, Serialize};

use crate::models::backup::DatabaseInfo;

/// 云端备份配置（`cloud_backup_configs` 行）
///
/// 仅内部使用；返回给前端的配置对象统一转换为 [`CloudBackupConfigView`]，
/// 不暴露 `password_ref` / `passphrase_ref`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudBackupConfig {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub endpoint: String,
    pub remote_path: String,
    pub username: Option<String>,
    pub password_ref: Option<String>,
    pub passphrase_ref: Option<String>,
    pub encryption_mode: String,
    pub enabled: bool,
    pub interval_minutes: i64,
    pub retention_count: i64,
    pub retention_days: i64,
    pub include_rag_index: bool,
    pub timeout_ms: i64,
    pub allow_insecure_http: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// 配置视图：非敏感配置字段 + 凭据是否已设置 + 设备身份
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudBackupConfigView {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub endpoint: String,
    pub remote_path: String,
    pub username: Option<String>,
    pub encryption_mode: String,
    pub enabled: bool,
    pub interval_minutes: i64,
    pub retention_count: i64,
    pub retention_days: i64,
    pub include_rag_index: bool,
    pub timeout_ms: i64,
    pub allow_insecure_http: bool,
    pub has_password: bool,
    pub has_passphrase: bool,
    pub device_id: Option<String>,
    pub device_label: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// `save_cloud_backup_config` 入参（`camelCase`；拒绝密码 / 口令 / 凭据引用等未知字段）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveCloudBackupConfigInput {
    #[serde(default)]
    pub id: Option<String>,
    pub provider: String,
    #[serde(default)]
    pub label: Option<String>,
    pub endpoint: String,
    #[serde(default)]
    pub remote_path: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub device_label: Option<String>,
    #[serde(default)]
    pub interval_minutes: Option<i64>,
    #[serde(default)]
    pub retention_count: Option<i64>,
    #[serde(default)]
    pub retention_days: Option<i64>,
    #[serde(default)]
    pub include_rag_index: Option<bool>,
    #[serde(default)]
    pub timeout_ms: Option<i64>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub allow_insecure_http: Option<bool>,
}

/// 云端备份调度 / 最近一次运行状态（`cloud_backup_status` 行）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudBackupStatus {
    pub config_id: String,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_fingerprint: Option<String>,
    pub last_error: Option<String>,
    pub next_run_at: Option<String>,
    pub retry_count: i64,
    pub updated_at: String,
}

/// 云端备份运行历史（`cloud_backup_runs` 行）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudBackupRun {
    pub id: String,
    pub config_id: String,
    pub trigger: String,
    pub status: String,
    pub snapshot_id: Option<String>,
    pub remote_key: Option<String>,
    pub size_bytes: Option<i64>,
    pub duration_ms: Option<i64>,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

/// 本地快照缓存（`cloud_backup_snapshots` 行）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudBackupSnapshot {
    pub config_id: String,
    pub snapshot_id: String,
    pub remote_key: String,
    pub meta_key: Option<String>,
    pub file_hash: String,
    pub content_fingerprint: String,
    pub size_bytes: i64,
    pub app_version: Option<String>,
    pub schema_version: Option<i64>,
    pub device_id: Option<String>,
    pub created_at: String,
    pub uploaded_at: String,
}

/// 快照元数据中的数据量计数（五类业务表）
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudBackupCounts {
    pub course_count: i64,
    pub knowledge_point_count: i64,
    pub note_count: i64,
    pub tag_count: i64,
    pub relation_count: i64,
}

/// 快照元数据中的加密与压缩算法描述
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudBackupEncryptionInfo {
    pub alg: String,
    pub compression: String,
}

impl Default for CloudBackupEncryptionInfo {
    fn default() -> Self {
        Self {
            alg: "age-passphrase".to_string(),
            compression: "gzip".to_string(),
        }
    }
}

/// 单个快照的完整元数据（`.meta.json`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudBackupSnapshotMeta {
    pub format: i64,
    pub id: String,
    pub file: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub content_fingerprint: String,
    pub created_at: String,
    pub app_version: String,
    pub schema_version: i64,
    pub device_id: String,
    pub device_label: String,
    pub counts: CloudBackupCounts,
    pub encryption: CloudBackupEncryptionInfo,
    /// 快照是否包含 RAG 索引表（附加字段，旧版本缺失时按未包含处理）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rag_index_included: Option<bool>,
    /// 数据库超过 100 MB 时的体积提示（附加字段，旧版本缺失时视为无提示）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_warning: Option<String>,
}

impl Default for CloudBackupSnapshotMeta {
    fn default() -> Self {
        Self {
            format: 1,
            id: String::new(),
            file: String::new(),
            size_bytes: 0,
            sha256: String::new(),
            content_fingerprint: String::new(),
            created_at: String::new(),
            app_version: String::new(),
            schema_version: 0,
            device_id: String::new(),
            device_label: String::new(),
            counts: CloudBackupCounts::default(),
            encryption: CloudBackupEncryptionInfo::default(),
            rag_index_included: None,
            size_warning: None,
        }
    }
}

/// manifest 中的快照精简索引条目
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudBackupManifestEntry {
    pub id: String,
    pub file: String,
    pub meta: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub content_fingerprint: String,
    pub created_at: String,
    pub app_version: String,
    pub schema_version: i64,
}

impl CloudBackupManifestEntry {
    /// 由完整快照元数据与 `.meta.json` 远端键生成 manifest 条目
    pub fn from_meta(meta: &CloudBackupSnapshotMeta, meta_key: &str) -> Self {
        Self {
            id: meta.id.clone(),
            file: meta.file.clone(),
            meta: meta_key.to_string(),
            size_bytes: meta.size_bytes,
            sha256: meta.sha256.clone(),
            content_fingerprint: meta.content_fingerprint.clone(),
            created_at: meta.created_at.clone(),
            app_version: meta.app_version.clone(),
            schema_version: meta.schema_version,
        }
    }
}

/// 设备命名空间下的 manifest（`devices/<device-id>/manifest.json`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudBackupManifest {
    pub format: i64,
    pub app: String,
    pub device_id: String,
    pub device_label: String,
    pub updated_at: String,
    pub snapshots: Vec<CloudBackupManifestEntry>,
}

impl Default for CloudBackupManifest {
    fn default() -> Self {
        Self {
            format: 1,
            app: "knowledge-graph-notes".to_string(),
            device_id: String::new(),
            device_label: String::new(),
            updated_at: String::new(),
            snapshots: Vec::new(),
        }
    }
}

/// 远端按设备分组的快照列表项
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteCloudBackupDevice {
    pub device_id: String,
    pub device_label: String,
    pub snapshot_count: i64,
    /// 最近一份快照的 `created_at`（UTC ISO 8601）
    pub latest_backup_at: Option<String>,
    pub is_current_device: bool,
    /// manifest 缺失 / 损坏并尝试从 `.meta.json` 重建时为 true
    pub manifest_corrupt: bool,
    /// 局部降级提示（例如单个 meta 损坏被跳过），正常时为 null
    pub warning: Option<String>,
    pub snapshots: Vec<CloudBackupSnapshotMeta>,
}

/// `list_remote_cloud_backups` 返回：按设备分组的快照
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteCloudBackupList {
    pub current_device_id: Option<String>,
    pub devices: Vec<RemoteCloudBackupDevice>,
}

/// `restore_from_cloud_backup` 返回结果
#[derive(Debug, Clone, Serialize)]
pub struct CloudRestoreResult {
    pub source_snapshot_id: String,
    pub source_device_id: String,
    pub source_device_label: String,
    /// 远端快照键（`.db.age`）
    pub source_file: String,
    /// 快照是否来自其他设备（界面据此展示覆盖警告）
    pub is_other_device: bool,
    /// 恢复前自动创建的本地安全副本路径
    pub safety_backup_path: String,
    pub restored_at: String,
    /// 恢复后重新读取的数据库信息
    pub database: DatabaseInfo,
}

/// 当前活动的云端备份 / 恢复任务摘要
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudBackupActiveTask {
    pub run_id: String,
    /// `backup` / `restore`
    pub kind: String,
    pub phase: String,
    pub started_at: String,
    pub cancellable: bool,
}

/// `get_cloud_backup_status` 快照
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudBackupStatusSnapshot {
    pub configured: bool,
    pub config: Option<CloudBackupConfigView>,
    pub status: Option<CloudBackupStatus>,
    /// `ok` / `password_missing` / `passphrase_missing`
    pub credential_state: String,
    pub next_run_at: Option<String>,
    pub last_error: Option<String>,
    pub active_task: Option<CloudBackupActiveTask>,
    /// 最近运行历史（最多 50 条，按开始时间倒序）
    pub recent_runs: Vec<CloudBackupRun>,
}

/// `test_cloud_backup_connection` 返回结果（camelCase 响应）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupConnectionTestResult {
    pub ok: bool,
    pub latency_ms: i64,
    pub message: String,
}

/// `run_cloud_backup_now` 立即返回的任务标识（camelCase 响应）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupRunStartResult {
    pub run_id: String,
}

/// `cancel_cloud_backup` 返回的取消请求后任务状态（camelCase 响应）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupCancelResult {
    pub run_id: String,
    pub cancelling: bool,
    pub status: String,
}

/// `cloud-backup://progress` 事件负载（camelCase）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupProgressEvent {
    pub config_id: String,
    pub run_id: String,
    pub phase: String,
    pub processed_bytes: i64,
    pub total_bytes: i64,
    pub message: String,
}

/// `cloud-backup://finished` 事件负载（camelCase）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupFinishedEvent {
    pub config_id: String,
    pub run_id: String,
    pub status: String,
    pub snapshot: Option<CloudBackupSnapshotMeta>,
    pub error: Option<String>,
}

/// `cloud-backup://status` 事件负载（camelCase）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupStatusEvent {
    pub config_id: String,
    pub enabled: bool,
    pub credential_state: String,
    pub next_run_at: Option<String>,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::db::TableCounts;

    #[test]
    fn save_config_input_uses_camel_case_and_accepts_defaults() {
        let input: SaveCloudBackupConfigInput = serde_json::from_value(json!({
            "id": "cfg-1",
            "provider": "webdav",
            "label": "我的云端备份",
            "endpoint": "https://dav.example.com/dav",
            "remotePath": "knowledge-graph-notes",
            "username": "alice",
            "deviceLabel": "办公室电脑",
            "intervalMinutes": 60,
            "retentionCount": 10,
            "retentionDays": 7,
            "includeRagIndex": false,
            "timeoutMs": 60000,
            "enabled": true,
            "allowInsecureHttp": false
        }))
        .expect("反序列化配置入参失败");

        assert_eq!(input.id.as_deref(), Some("cfg-1"));
        assert_eq!(input.provider, "webdav");
        assert_eq!(input.remote_path.as_deref(), Some("knowledge-graph-notes"));
        assert_eq!(input.username.as_deref(), Some("alice"));
        assert_eq!(input.device_label.as_deref(), Some("办公室电脑"));
        assert_eq!(input.interval_minutes, Some(60));
        assert_eq!(input.retention_count, Some(10));
        assert_eq!(input.retention_days, Some(7));
        assert_eq!(input.include_rag_index, Some(false));
        assert_eq!(input.timeout_ms, Some(60_000));
        assert_eq!(input.enabled, Some(true));
        assert_eq!(input.allow_insecure_http, Some(false));

        // 仅提供必填的 provider / endpoint，其余字段使用默认（None 由命令层补默认值）
        let minimal: SaveCloudBackupConfigInput =
            serde_json::from_value(json!({ "provider": "folder", "endpoint": "D:\\Backup" }))
                .expect("最小配置入参应可反序列化");
        assert!(minimal.id.is_none());
        assert!(minimal.label.is_none());
        assert!(minimal.remote_path.is_none());
        assert!(minimal.interval_minutes.is_none());
        assert!(minimal.enabled.is_none());
    }

    #[test]
    fn save_config_input_rejects_secret_and_unknown_fields() {
        for (field, value) in [
            ("password", json!("plain-password-123")),
            ("passphrase", json!("plain-passphrase-123")),
            ("passwordRef", json!("kgn:cloud-backup:cfg:password")),
            ("passphraseRef", json!("kgn:cloud-backup:cfg:passphrase")),
            ("password_ref", json!("kgn:cloud-backup:cfg:password")),
            ("credentials", json!({ "password": "x" })),
        ] {
            let mut payload = json!({
                "provider": "webdav",
                "endpoint": "https://dav.example.com",
                "label": "我的云端备份",
                "remotePath": "knowledge-graph-notes",
                "intervalMinutes": 60,
                "retentionCount": 10,
                "retentionDays": 7,
                "includeRagIndex": false,
                "timeoutMs": 60000,
                "enabled": false,
                "allowInsecureHttp": false
            });
            payload[field] = value;
            assert!(
                serde_json::from_value::<SaveCloudBackupConfigInput>(payload).is_err(),
                "配置入参必须拒绝未知 / 敏感字段：{field}"
            );
        }
    }

    #[test]
    fn config_view_exposes_credential_flags_without_references() {
        let view = CloudBackupConfigView {
            id: "cfg-1".to_string(),
            provider: "webdav".to_string(),
            label: "我的云端备份".to_string(),
            endpoint: "https://dav.example.com".to_string(),
            remote_path: "knowledge-graph-notes".to_string(),
            username: Some("alice".to_string()),
            encryption_mode: "age_passphrase".to_string(),
            enabled: true,
            interval_minutes: 60,
            retention_count: 10,
            retention_days: 7,
            include_rag_index: false,
            timeout_ms: 60_000,
            allow_insecure_http: false,
            has_password: true,
            has_passphrase: false,
            device_id: Some("device-1".to_string()),
            device_label: Some("办公室电脑".to_string()),
            created_at: "2026-12-17T10:00:00Z".to_string(),
            updated_at: "2026-12-17T10:00:00Z".to_string(),
        };

        let value = serde_json::to_value(&view).expect("序列化配置视图失败");
        assert_eq!(value["id"], "cfg-1");
        assert_eq!(value["has_password"], true);
        assert_eq!(value["has_passphrase"], false);
        assert_eq!(value["device_id"], "device-1");
        assert_eq!(value["device_label"], "办公室电脑");
        assert!(value.get("password_ref").is_none());
        assert!(value.get("passphrase_ref").is_none());
        assert!(value.get("password").is_none());
        assert!(value.get("passphrase").is_none());

        // 内部行结构可转换字段完整，但视图类型在编译期就不含凭据引用
        let row = CloudBackupConfig {
            id: "cfg-1".to_string(),
            provider: "webdav".to_string(),
            label: "我的云端备份".to_string(),
            endpoint: "https://dav.example.com".to_string(),
            remote_path: "knowledge-graph-notes".to_string(),
            username: Some("alice".to_string()),
            password_ref: Some("kgn:cloud-backup:cfg-1:password".to_string()),
            passphrase_ref: None,
            encryption_mode: "age_passphrase".to_string(),
            enabled: true,
            interval_minutes: 60,
            retention_count: 10,
            retention_days: 7,
            include_rag_index: false,
            timeout_ms: 60_000,
            allow_insecure_http: false,
            created_at: "2026-12-17T10:00:00Z".to_string(),
            updated_at: "2026-12-17T10:00:00Z".to_string(),
        };
        let row_value = serde_json::to_value(&row).expect("序列化配置行失败");
        assert_eq!(row_value["password_ref"], "kgn:cloud-backup:cfg-1:password");
        let roundtrip: CloudBackupConfig =
            serde_json::from_value(row_value).expect("反序列化配置行失败");
        assert_eq!(roundtrip, row);
    }

    #[test]
    fn status_run_and_snapshot_rows_roundtrip() {
        let status = CloudBackupStatus {
            config_id: "cfg-1".to_string(),
            last_attempt_at: Some("2026-12-17T10:00:00Z".to_string()),
            last_success_at: Some("2026-12-17T10:00:05Z".to_string()),
            last_fingerprint: Some("fp-1".to_string()),
            last_error: None,
            next_run_at: Some("2026-12-17T11:00:00Z".to_string()),
            retry_count: 0,
            updated_at: "2026-12-17T10:00:05Z".to_string(),
        };
        let value = serde_json::to_value(&status).expect("序列化状态失败");
        assert_eq!(value["config_id"], "cfg-1");
        assert_eq!(value["retry_count"], 0);
        assert_eq!(
            serde_json::from_value::<CloudBackupStatus>(value).expect("反序列化状态失败"),
            status
        );

        let run = CloudBackupRun {
            id: "run-1".to_string(),
            config_id: "cfg-1".to_string(),
            trigger: "manual".to_string(),
            status: "succeeded".to_string(),
            snapshot_id: Some("snap-1".to_string()),
            remote_key: Some("devices/d/snapshots/a.db.age".to_string()),
            size_bytes: Some(1024),
            duration_ms: Some(250),
            error: None,
            started_at: "2026-12-17T10:00:00Z".to_string(),
            finished_at: Some("2026-12-17T10:00:01Z".to_string()),
        };
        let value = serde_json::to_value(&run).expect("序列化运行记录失败");
        assert_eq!(value["trigger"], "manual");
        assert_eq!(value["size_bytes"], 1024);
        assert_eq!(
            serde_json::from_value::<CloudBackupRun>(value).expect("反序列化运行记录失败"),
            run
        );

        let snapshot = CloudBackupSnapshot {
            config_id: "cfg-1".to_string(),
            snapshot_id: "snap-1".to_string(),
            remote_key: "devices/d/snapshots/a.db.age".to_string(),
            meta_key: Some("devices/d/snapshots/a.meta.json".to_string()),
            file_hash: "sha256-value".to_string(),
            content_fingerprint: "fp-1".to_string(),
            size_bytes: 1024,
            app_version: Some("1.0.0".to_string()),
            schema_version: Some(4),
            device_id: Some("device-1".to_string()),
            created_at: "2026-12-17T10:00:00Z".to_string(),
            uploaded_at: "2026-12-17T10:00:01Z".to_string(),
        };
        let value = serde_json::to_value(&snapshot).expect("序列化快照缓存失败");
        assert_eq!(value["snapshot_id"], "snap-1");
        assert_eq!(value["schema_version"], 4);
        assert_eq!(
            serde_json::from_value::<CloudBackupSnapshot>(value).expect("反序列化快照缓存失败"),
            snapshot
        );
    }

    fn sample_snapshot_meta() -> CloudBackupSnapshotMeta {
        CloudBackupSnapshotMeta {
            format: 1,
            id: "snap-1".to_string(),
            file: "snapshots/kgn-20261217T103000Z-ab12cd34.db.age".to_string(),
            size_bytes: 123_456,
            sha256: "cipher-sha256".to_string(),
            content_fingerprint: "content-fp".to_string(),
            created_at: "2026-12-17T10:30:00Z".to_string(),
            app_version: "1.0.0".to_string(),
            schema_version: 4,
            device_id: "device-1".to_string(),
            device_label: "办公室电脑".to_string(),
            counts: CloudBackupCounts {
                course_count: 3,
                knowledge_point_count: 42,
                note_count: 118,
                tag_count: 9,
                relation_count: 27,
            },
            encryption: CloudBackupEncryptionInfo::default(),
            rag_index_included: Some(false),
            size_warning: None,
        }
    }

    #[test]
    fn snapshot_meta_roundtrip_matches_spec_and_tolerates_missing_fields() {
        let meta = sample_snapshot_meta();
        let value = serde_json::to_value(&meta).expect("序列化快照元数据失败");
        assert_eq!(value["format"], 1);
        assert_eq!(value["id"], "snap-1");
        assert_eq!(value["size_bytes"], 123_456);
        assert_eq!(value["sha256"], "cipher-sha256");
        assert_eq!(value["content_fingerprint"], "content-fp");
        assert_eq!(value["schema_version"], 4);
        assert_eq!(value["device_id"], "device-1");
        assert_eq!(value["device_label"], "办公室电脑");
        assert_eq!(value["counts"]["course_count"], 3);
        assert_eq!(value["counts"]["knowledge_point_count"], 42);
        assert_eq!(value["counts"]["note_count"], 118);
        assert_eq!(value["counts"]["tag_count"], 9);
        assert_eq!(value["counts"]["relation_count"], 27);
        assert_eq!(value["encryption"]["alg"], "age-passphrase");
        assert_eq!(value["encryption"]["compression"], "gzip");
        assert_eq!(value["rag_index_included"], false);
        assert!(value.get("size_warning").is_none());
        assert_eq!(
            serde_json::from_value::<CloudBackupSnapshotMeta>(value)
                .expect("反序列化快照元数据失败"),
            meta
        );

        // 旧版本元数据缺少附加字段 / 部分可选项时不应崩溃
        let legacy: CloudBackupSnapshotMeta = serde_json::from_value(json!({
            "format": 1,
            "id": "snap-old",
            "file": "snapshots/kgn-old.db.age",
            "size_bytes": 100,
            "sha256": "hash",
            "content_fingerprint": "fp",
            "created_at": "2026-12-01T00:00:00Z"
        }))
        .expect("缺少可选字段的旧元数据应可解析");
        assert_eq!(legacy.id, "snap-old");
        assert_eq!(legacy.app_version, "");
        assert_eq!(legacy.schema_version, 0);
        assert_eq!(legacy.counts.course_count, 0);
        assert_eq!(legacy.encryption.alg, "age-passphrase");
        assert_eq!(legacy.encryption.compression, "gzip");
        assert_eq!(legacy.rag_index_included, None);
        assert_eq!(legacy.size_warning, None);
    }

    #[test]
    fn manifest_roundtrip_and_entry_from_meta() {
        let meta = sample_snapshot_meta();
        let entry = CloudBackupManifestEntry::from_meta(
            &meta,
            "snapshots/kgn-20261217T103000Z-ab12cd34.meta.json",
        );
        assert_eq!(entry.id, meta.id);
        assert_eq!(entry.file, meta.file);
        assert_eq!(
            entry.meta,
            "snapshots/kgn-20261217T103000Z-ab12cd34.meta.json"
        );
        assert_eq!(entry.size_bytes, meta.size_bytes);
        assert_eq!(entry.sha256, meta.sha256);
        assert_eq!(entry.content_fingerprint, meta.content_fingerprint);
        assert_eq!(entry.created_at, meta.created_at);
        assert_eq!(entry.app_version, meta.app_version);
        assert_eq!(entry.schema_version, meta.schema_version);

        let manifest = CloudBackupManifest {
            format: 1,
            app: "knowledge-graph-notes".to_string(),
            device_id: "device-1".to_string(),
            device_label: "办公室电脑".to_string(),
            updated_at: "2026-12-17T11:00:00Z".to_string(),
            snapshots: vec![entry.clone()],
        };
        let value = serde_json::to_value(&manifest).expect("序列化 manifest 失败");
        assert_eq!(value["app"], "knowledge-graph-notes");
        assert_eq!(value["snapshots"][0]["meta"], entry.meta);
        assert_eq!(
            serde_json::from_value::<CloudBackupManifest>(value).expect("反序列化 manifest 失败"),
            manifest
        );

        // 缺少 snapshots 数组的旧 manifest 默认视为空列表
        let empty: CloudBackupManifest = serde_json::from_value(json!({
            "format": 1,
            "app": "knowledge-graph-notes",
            "device_id": "device-1"
        }))
        .expect("缺少字段的 manifest 应可解析");
        assert!(empty.snapshots.is_empty());
        assert_eq!(empty.device_label, "");
    }

    #[test]
    fn remote_group_status_snapshot_and_restore_result_serialize() {
        let meta = sample_snapshot_meta();
        let list = RemoteCloudBackupList {
            current_device_id: Some("device-1".to_string()),
            devices: vec![
                RemoteCloudBackupDevice {
                    device_id: "device-1".to_string(),
                    device_label: "办公室电脑".to_string(),
                    snapshot_count: 1,
                    latest_backup_at: Some("2026-12-17T10:30:00Z".to_string()),
                    is_current_device: true,
                    manifest_corrupt: false,
                    warning: None,
                    snapshots: vec![meta.clone()],
                },
                RemoteCloudBackupDevice {
                    device_id: "device-2".to_string(),
                    device_label: "家里的笔记本".to_string(),
                    snapshot_count: 0,
                    latest_backup_at: None,
                    is_current_device: false,
                    manifest_corrupt: true,
                    warning: Some("manifest 损坏，已从 .meta.json 重建".to_string()),
                    snapshots: Vec::new(),
                },
            ],
        };
        let value = serde_json::to_value(&list).expect("序列化远端列表失败");
        assert_eq!(value["current_device_id"], "device-1");
        assert_eq!(value["devices"][0]["snapshot_count"], 1);
        assert_eq!(value["devices"][0]["is_current_device"], true);
        assert_eq!(value["devices"][1]["manifest_corrupt"], true);
        assert_eq!(
            serde_json::from_value::<RemoteCloudBackupList>(value).expect("反序列化远端列表失败"),
            list
        );

        let snapshot_status = CloudBackupStatusSnapshot {
            configured: true,
            config: None,
            status: Some(CloudBackupStatus {
                config_id: "cfg-1".to_string(),
                last_attempt_at: None,
                last_success_at: None,
                last_fingerprint: None,
                last_error: Some("CLOUD_TIMEOUT: 云端请求超时".to_string()),
                next_run_at: None,
                retry_count: 1,
                updated_at: "2026-12-17T10:00:00Z".to_string(),
            }),
            credential_state: "passphrase_missing".to_string(),
            next_run_at: None,
            last_error: Some("CLOUD_TIMEOUT: 云端请求超时".to_string()),
            active_task: Some(CloudBackupActiveTask {
                run_id: "run-1".to_string(),
                kind: "backup".to_string(),
                phase: "upload".to_string(),
                started_at: "2026-12-17T10:00:00Z".to_string(),
                cancellable: true,
            }),
            recent_runs: Vec::new(),
        };
        let value = serde_json::to_value(&snapshot_status).expect("序列化状态快照失败");
        assert_eq!(value["credential_state"], "passphrase_missing");
        assert_eq!(value["active_task"]["kind"], "backup");
        assert_eq!(
            serde_json::from_value::<CloudBackupStatusSnapshot>(value)
                .expect("反序列化状态快照失败"),
            snapshot_status
        );

        let restore = CloudRestoreResult {
            source_snapshot_id: "snap-1".to_string(),
            source_device_id: "device-2".to_string(),
            source_device_label: "家里的笔记本".to_string(),
            source_file: meta.file.clone(),
            is_other_device: true,
            safety_backup_path: "C:\\data\\knowledge_graph-before-restore-20261217.db".to_string(),
            restored_at: "2026-12-17T12:00:00Z".to_string(),
            database: DatabaseInfo {
                path: "C:\\data\\knowledge_graph.db".to_string(),
                directory: "C:\\data".to_string(),
                size_bytes: 2048,
                modified_at: Some("2026-12-17T12:00:00Z".to_string()),
                sqlite_version: "3.50.0".to_string(),
                counts: TableCounts {
                    course_count: 3,
                    knowledge_point_count: 42,
                    note_count: 118,
                    tag_count: 9,
                    relation_count: 27,
                },
            },
        };
        let value = serde_json::to_value(&restore).expect("序列化恢复结果失败");
        assert_eq!(value["source_snapshot_id"], "snap-1");
        assert_eq!(value["source_device_id"], "device-2");
        assert_eq!(value["source_device_label"], "家里的笔记本");
        assert_eq!(value["is_other_device"], true);
        assert_eq!(value["database"]["note_count"], 118);
        assert_eq!(value["database"]["course_count"], 3);
    }

    #[test]
    fn event_payloads_and_command_results_use_camel_case() {
        let progress = CloudBackupProgressEvent {
            config_id: "cfg-1".to_string(),
            run_id: "run-1".to_string(),
            phase: "upload".to_string(),
            processed_bytes: 1024,
            total_bytes: 4096,
            message: "正在上传快照".to_string(),
        };
        let value = serde_json::to_value(&progress).expect("序列化进度事件失败");
        assert_eq!(
            value,
            json!({
                "configId": "cfg-1",
                "runId": "run-1",
                "phase": "upload",
                "processedBytes": 1024,
                "totalBytes": 4096,
                "message": "正在上传快照"
            })
        );

        let finished = CloudBackupFinishedEvent {
            config_id: "cfg-1".to_string(),
            run_id: "run-1".to_string(),
            status: "succeeded".to_string(),
            snapshot: Some(sample_snapshot_meta()),
            error: None,
        };
        let value = serde_json::to_value(&finished).expect("序列化完成事件失败");
        assert_eq!(value["configId"], "cfg-1");
        assert_eq!(value["runId"], "run-1");
        assert_eq!(value["status"], "succeeded");
        assert_eq!(value["snapshot"]["id"], "snap-1");
        assert!(value.get("error").is_some_and(Value::is_null));
        assert!(value.get("config_id").is_none());

        let status = CloudBackupStatusEvent {
            config_id: "cfg-1".to_string(),
            enabled: true,
            credential_state: "ok".to_string(),
            next_run_at: Some("2026-12-17T11:00:00Z".to_string()),
            message: "下次自动备份时间已更新".to_string(),
        };
        let value = serde_json::to_value(&status).expect("序列化状态事件失败");
        assert_eq!(
            value,
            json!({
                "configId": "cfg-1",
                "enabled": true,
                "credentialState": "ok",
                "nextRunAt": "2026-12-17T11:00:00Z",
                "message": "下次自动备份时间已更新"
            })
        );

        let started = CloudBackupRunStartResult {
            run_id: "run-1".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&started).expect("序列化启动结果失败"),
            json!({ "runId": "run-1" })
        );

        let cancelled = CloudBackupCancelResult {
            run_id: "run-1".to_string(),
            cancelling: true,
            status: "cancelling".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&cancelled).expect("序列化取消结果失败"),
            json!({ "runId": "run-1", "cancelling": true, "status": "cancelling" })
        );

        let connection = CloudBackupConnectionTestResult {
            ok: true,
            latency_ms: 128,
            message: "连接正常".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&connection).expect("序列化连接测试结果失败"),
            json!({ "ok": true, "latencyMs": 128, "message": "连接正常" })
        );
    }
}
