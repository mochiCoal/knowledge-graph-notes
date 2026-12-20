#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use uuid::Uuid;

use crate::cloud_backup::clock::{Clock, MockClock};
use crate::cloud_backup::config;
use crate::cloud_backup::remote::memory::MemoryRemoteStorage;
use crate::cloud_backup::remote::RemoteStorage;
use crate::cloud_backup::service::{
    CloudBackupEventSink, CloudBackupService, FixedRemoteStorageProvider, RemoteStorageProvider,
    RecordingCloudBackupEventSink,
};
use crate::db::{open_connection, run_migrations};
use crate::models::cloud_backup::{
    CloudBackupConfig, CloudBackupConfigView, CloudBackupRun, CloudBackupStatus,
    CloudBackupStatusEvent, SaveCloudBackupConfigInput,
};
use crate::rag::credentials::{CredentialStore, MemoryCredentialStore};
use crate::rag::settings::ensure_defaults;

pub(crate) const TEST_PASSWORD: &str = "S3cretWebDavPass-9271";
pub(crate) const TEST_PASSPHRASE: &str = "correct-horse-battery-staple";

pub(crate) fn seed_business(conn: &Connection) {
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c1', '数据结构', '基础课程', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp1', 'c1', NULL, '链表', '线性结构', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp2', 'c1', NULL, '数组', '连续存储', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('n1', 'kp1', '链表笔记', '插入 O(1) 敏感正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO tags (id, name) VALUES ('t1', '重点');
        INSERT INTO note_tags (note_id, tag_id) VALUES ('n1', 't1');
        INSERT INTO knowledge_relations (id, source_id, target_id, relation_type, description, created_at)
        VALUES ('r1', 'kp1', 'kp2', 'related', '关联', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("写入业务数据失败");
}

pub(crate) fn base_input(provider: &str, endpoint: &str) -> SaveCloudBackupConfigInput {
    SaveCloudBackupConfigInput {
        id: None,
        provider: provider.to_string(),
        label: None,
        endpoint: endpoint.to_string(),
        remote_path: None,
        username: None,
        device_label: None,
        interval_minutes: None,
        retention_count: None,
        retention_days: None,
        include_rag_index: None,
        timeout_ms: None,
        enabled: None,
        allow_insecure_http: None,
    }
}

pub(crate) struct TestEnv {
    pub root: PathBuf,
    pub db_dir: PathBuf,
    pub db_path: PathBuf,
    pub cache_dir: PathBuf,
    pub sync_dir: PathBuf,
    pub provider: String,
    pub endpoint: String,
    pub config_id: String,
    pub store: Arc<MemoryCredentialStore>,
    pub sink: Arc<RecordingCloudBackupEventSink>,
    pub clock: Arc<MockClock>,
    pub memory: Arc<MemoryRemoteStorage>,
    pub service: CloudBackupService,
    _guard: MutexGuard<'static, ()>,
}

impl TestEnv {
    pub(crate) fn folder() -> Self {
        Self::new("folder", "unused", Utc::now())
    }

    pub(crate) fn webdav() -> Self {
        Self::new("webdav", "https://dav.example.com/dav", Utc::now())
    }

    pub(crate) fn folder_with_now(now: DateTime<Utc>) -> Self {
        Self::new("folder", "unused", now)
    }

    pub(crate) fn webdav_with_now(now: DateTime<Utc>) -> Self {
        Self::new("webdav", "https://dav.example.com/dav", now)
    }

    fn new(provider: &str, endpoint: &str, now: DateTime<Utc>) -> Self {
        let guard = crate::cloud_backup::TEST_FLIGHT_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = std::env::temp_dir().join(format!("kgn-cloud-service-{}", Uuid::new_v4()));
        let db_dir = root.join("appdata");
        let cache_dir = root.join("cache");
        let sync_dir = root.join("sync");
        fs::create_dir_all(&db_dir).expect("创建数据目录失败");
        fs::create_dir_all(&cache_dir).expect("创建缓存目录失败");
        fs::create_dir_all(&sync_dir).expect("创建同步目录失败");
        let db_path = db_dir.join("knowledge_graph.db");
        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            run_migrations(&conn).expect("执行迁移失败");
            ensure_defaults(&conn).expect("写入默认设置失败");
            seed_business(&conn);
        }
        let endpoint = if provider == "folder" {
            sync_dir.to_string_lossy().into_owned()
        } else {
            endpoint.to_string()
        };
        let store = Arc::new(MemoryCredentialStore::new());
        let (config_id, _) = {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            let mut create_input = base_input(provider, &endpoint);
            create_input.remote_path = Some("kgn-test".to_string());
            create_input.interval_minutes = Some(60);
            create_input.retention_count = Some(10);
            create_input.retention_days = Some(7);
            create_input.include_rag_index = Some(false);
            create_input.enabled = Some(false);
            create_input.device_label = Some("测试设备".to_string());
            let created = config::save_cloud_backup_config(
                &conn,
                store.as_ref(),
                &db_path,
                &create_input,
            )
            .expect("创建云端备份配置失败");
            if provider == "webdav" {
                config::set_cloud_backup_secret(
                    &conn,
                    store.as_ref(),
                    &created.id,
                    "password",
                    TEST_PASSWORD,
                )
                .expect("设置测试 WebDAV 密码失败");
            }
            config::set_cloud_backup_secret(
                &conn,
                store.as_ref(),
                &created.id,
                "passphrase",
                TEST_PASSPHRASE,
            )
            .expect("设置测试口令失败");
            let mut enable_input = create_input;
            enable_input.id = Some(created.id.clone());
            enable_input.enabled = Some(true);
            config::save_cloud_backup_config(
                &conn,
                store.as_ref(),
                &db_path,
                &enable_input,
            )
            .expect("启用云端备份配置失败");
            (created.id.clone(), created)
        };
        let sink = Arc::new(RecordingCloudBackupEventSink::new());
        let clock = Arc::new(MockClock::new(now));
        let memory = Arc::new(MemoryRemoteStorage::new());
        let service = build_service(
            &db_path,
            &cache_dir,
            store.clone(),
            sink.clone(),
            clock.clone(),
            Arc::new(FixedRemoteStorageProvider::new(memory.clone())),
        );
        Self {
            root,
            db_dir,
            db_path,
            cache_dir,
            sync_dir,
            provider: provider.to_string(),
            endpoint,
            config_id,
            store,
            sink,
            clock,
            memory,
            service,
            _guard: guard,
        }
    }

    pub(crate) fn open_db(&self) -> Connection {
        open_connection(&self.db_path).expect("打开测试数据库失败")
    }

    pub(crate) fn config(&self) -> CloudBackupConfig {
        let conn = self.open_db();
        config::get_config_by_id(&conn, &self.config_id)
            .expect("读取配置失败")
            .expect("配置不存在")
    }

    pub(crate) fn status(&self) -> Option<CloudBackupStatus> {
        let conn = self.open_db();
        config::get_status_row(&conn, &self.config_id).expect("读取调度状态失败")
    }

    pub(crate) fn runs(&self) -> Vec<CloudBackupRun> {
        let conn = self.open_db();
        let mut stmt = conn
            .prepare(
                "SELECT id, config_id, trigger, status, snapshot_id, remote_key, size_bytes,
                        duration_ms, error, started_at, finished_at
                 FROM cloud_backup_runs WHERE config_id = ?1
                 ORDER BY started_at DESC, id DESC",
            )
            .expect("准备运行历史查询失败");
        let rows = stmt
            .query_map([&self.config_id], |row| {
                Ok(CloudBackupRun {
                    id: row.get(0)?,
                    config_id: row.get(1)?,
                    trigger: row.get(2)?,
                    status: row.get(3)?,
                    snapshot_id: row.get(4)?,
                    remote_key: row.get(5)?,
                    size_bytes: row.get(6)?,
                    duration_ms: row.get(7)?,
                    error: row.get(8)?,
                    started_at: row.get(9)?,
                    finished_at: row.get(10)?,
                })
            })
            .expect("查询运行历史失败");
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集运行历史失败")
    }

    pub(crate) fn config_input(&self) -> SaveCloudBackupConfigInput {
        let config = self.config();
        SaveCloudBackupConfigInput {
            id: Some(config.id),
            provider: config.provider,
            label: Some(config.label),
            endpoint: config.endpoint,
            remote_path: Some(config.remote_path),
            username: config.username,
            device_label: None,
            interval_minutes: Some(config.interval_minutes),
            retention_count: Some(config.retention_count),
            retention_days: Some(config.retention_days),
            include_rag_index: Some(config.include_rag_index),
            timeout_ms: Some(config.timeout_ms),
            enabled: Some(config.enabled),
            allow_insecure_http: Some(config.allow_insecure_http),
        }
    }

    pub(crate) fn save_config_input(
        &self,
        mutate: impl FnOnce(&mut SaveCloudBackupConfigInput),
    ) -> Result<CloudBackupConfigView, String> {
        let mut input = self.config_input();
        mutate(&mut input);
        let conn = self.open_db();
        config::save_cloud_backup_config(&conn, self.store.as_ref(), &self.db_path, &input)
    }

    pub(crate) fn build_service_with_events_and_clock(
        &self,
        events: Arc<dyn CloudBackupEventSink>,
        clock: Arc<dyn Clock>,
    ) -> CloudBackupService {
        build_service(
            &self.db_path,
            &self.cache_dir,
            self.store.clone(),
            events,
            clock,
            Arc::new(FixedRemoteStorageProvider::new(self.memory.clone())),
        )
    }

    pub(crate) fn build_service_with_storage(&self, storage: Arc<dyn RemoteStorage>) -> CloudBackupService {
        build_service(
            &self.db_path,
            &self.cache_dir,
            self.store.clone(),
            self.sink.clone(),
            self.clock.clone(),
            Arc::new(FixedRemoteStorageProvider::new(storage)),
        )
    }

    pub(crate) fn replace_storage(&mut self, storage: Arc<dyn RemoteStorage>) {
        self.service = self.build_service_with_storage(storage);
    }

    pub(crate) fn replace_provider(&mut self, provider: Arc<dyn RemoteStorageProvider>) {
        self.service = build_service(
            &self.db_path,
            &self.cache_dir,
            self.store.clone(),
            self.sink.clone(),
            self.clock.clone(),
            provider,
        );
    }

    pub(crate) fn work_temp_entries(&self) -> Vec<String> {
        let work_root = self.cache_dir.join("cloud-backup");
        let Ok(entries) = fs::read_dir(work_root) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect()
    }

    pub(crate) fn last_status_event(&self) -> CloudBackupStatusEvent {
        self.sink
            .status_events()
            .last()
            .cloned()
            .expect("应发状态事件")
    }

    pub(crate) fn note_count(&self) -> i64 {
        self.open_db()
            .query_row("SELECT COUNT(*) FROM notes", [], |row| row.get(0))
            .expect("统计笔记失败")
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn build_service(
    db_path: &std::path::Path,
    cache_dir: &std::path::Path,
    store: Arc<MemoryCredentialStore>,
    sink: Arc<dyn CloudBackupEventSink>,
    clock: Arc<dyn Clock>,
    provider: Arc<dyn RemoteStorageProvider>,
) -> CloudBackupService {
    let store: Arc<dyn CredentialStore> = store;
    CloudBackupService::new(
        db_path.to_path_buf(),
        cache_dir.to_path_buf(),
        store,
        sink,
        clock,
        provider,
    )
}

/// 包装 MemoryRemoteStorage：在写入时返回包含凭据明文的错误，用于验证脱敏
pub(crate) struct SecretLeakingStorage {
    pub inner: Arc<MemoryRemoteStorage>,
    pub fail_fragment: String,
    pub message: String,
}

impl RemoteStorage for SecretLeakingStorage {
    fn create_dir_all(&self, prefix: &str) -> Result<(), String> {
        self.inner.create_dir_all(prefix)
    }

    fn write_file(&self, key: &str, reader: &mut dyn std::io::Read) -> Result<(), String> {
        if key.contains(&self.fail_fragment) {
            return Err(self.message.clone());
        }
        self.inner.write_file(key, reader)
    }

    fn read_to_writer(
        &self,
        key: &str,
        writer: &mut dyn std::io::Write,
    ) -> Result<u64, String> {
        self.inner.read_to_writer(key, writer)
    }

    fn list(
        &self,
        prefix: &str,
    ) -> Result<Vec<crate::cloud_backup::remote::RemoteEntry>, String> {
        self.inner.list(prefix)
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        self.inner.delete(key)
    }

    fn rename(&self, from_key: &str, to_key: &str) -> Result<(), String> {
        self.inner.rename(from_key, to_key)
    }

    fn supports_atomic_move(&self) -> Result<bool, String> {
        self.inner.supports_atomic_move()
    }

    fn test_connection(
        &self,
        app_prefix: &str,
        device_prefix: &str,
    ) -> Result<crate::models::cloud_backup::CloudBackupConnectionTestResult, String> {
        self.inner.test_connection(app_prefix, device_prefix)
    }
}

pub(crate) fn build_webdav_service(
    env: &TestEnv,
    events: Arc<dyn CloudBackupEventSink>,
    clock: Arc<dyn Clock>,
    provider: Arc<dyn RemoteStorageProvider>,
) -> CloudBackupService {
    build_service(
        &env.db_path,
        &env.cache_dir,
        env.store.clone(),
        events,
        clock,
        provider,
    )
}
