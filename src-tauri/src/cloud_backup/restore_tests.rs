use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use rusqlite::{params, Connection};
use uuid::Uuid;

use super::test_support::{TestEnv, TEST_PASSPHRASE, TEST_PASSWORD};
use crate::cloud_backup::clock::Clock;
use crate::cloud_backup::config;
use crate::cloud_backup::crypto::{
    self, PASSPHRASE_INVALID_ERROR, PASSPHRASE_REQUIRED_ERROR, SNAPSHOT_CORRUPTED_ERROR,
};
use crate::cloud_backup::errors::{
    CLOUD_BACKUP_NOT_CONFIGURED_ERROR, CREDENTIAL_NOT_FOUND_ERROR, RESTORE_FAILED_ERROR,
    SNAPSHOT_INCOMPATIBLE_ERROR,
};
use crate::cloud_backup::remote::layout;
use crate::cloud_backup::remote::manifest;
use crate::cloud_backup::remote::RemoteStorage;
use crate::cloud_backup::service::{format_timestamp, TASK_BACKUP, TASK_RESTORE};
use crate::cloud_backup::snapshot::CLOUD_BUSY_ERROR;
use crate::models::cloud_backup::{
    CloudBackupManifest, CloudBackupManifestEntry, CloudBackupSnapshotMeta,
};
use crate::rag::credentials::CredentialStore;
use crate::rag::embedding::EmbeddingEngineRegistry;
use crate::rag::indexer::{IndexService, NoopEventSink};

const NOTE_SECRET_TEXT: &str = "敏感正文";

fn current_device_id(env: &TestEnv) -> String {
    config::read_device_id(&env.open_db())
        .expect("读取设备 ID 失败")
        .expect("设备 ID 不存在")
}

fn safety_backup_count(env: &TestEnv) -> usize {
    fs::read_dir(&env.db_dir)
        .expect("读取数据目录失败")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("knowledge_graph-before-restore-")
        })
        .count()
}

fn note_title(db_path: &Path, note_id: &str) -> Option<String> {
    let conn = Connection::open(db_path).expect("打开数据库失败");
    conn.query_row("SELECT title FROM notes WHERE id = ?1", [note_id], |row| {
        row.get(0)
    })
    .ok()
}

fn note_count(db_path: &Path) -> i64 {
    let conn = Connection::open(db_path).expect("打开数据库失败");
    conn.query_row("SELECT COUNT(*) FROM notes", [], |row| row.get(0))
        .expect("统计笔记失败")
}

fn table_exists(db_path: &Path, table: &str) -> bool {
    let conn = Connection::open(db_path).expect("打开数据库失败");
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .expect("查询表结构失败");
    count > 0
}

fn create_valid_db(path: &Path, note_id: &str, title: &str) {
    let conn = Connection::open(path).expect("创建测试数据库失败");
    crate::db::run_migrations(&conn).expect("执行迁移失败");
    crate::rag::settings::ensure_defaults(&conn).expect("写入默认设置失败");
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c1', '数据结构', '基础课程', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp1', 'c1', NULL, '链表', '线性结构', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("写入基础数据失败");
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, 'kp1', ?2, '测试正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![note_id, title],
    )
    .expect("写入笔记失败");
}

fn create_old_schema_db(path: &Path, note_id: &str, title: &str) {
    let conn = Connection::open(path).expect("创建旧版测试数据库失败");
    conn.execute_batch(include_str!("../../migrations/001_initial.sql"))
        .expect("执行 001 迁移失败");
    conn.execute_batch(include_str!("../../migrations/002_relations.sql"))
        .expect("执行 002 迁移失败");
    conn.execute_batch(include_str!("../../migrations/003_rag_backend.sql"))
        .expect("执行 003 迁移失败");
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c-old', '旧课程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp-old', 'c-old', NULL, '旧知识点', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("写入旧版基础数据失败");
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, 'kp-old', ?2, '旧正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![note_id, title],
    )
    .expect("写入旧版笔记失败");
    for table in ["cloud_backup_configs", "cloud_backup_runs", "cloud_backup_status"] {
        assert!(!table_exists(path, table), "旧库不应包含表：{table}");
    }
}

fn create_broken_schema_db(path: &Path) {
    let conn = Connection::open(path).expect("创建损坏结构测试数据库失败");
    conn.execute_batch(
        "
        CREATE TABLE courses (id TEXT PRIMARY KEY);
        CREATE TABLE knowledge_points (id TEXT PRIMARY KEY);
        CREATE TABLE notes (id TEXT PRIMARY KEY);
        CREATE TABLE tags (id TEXT PRIMARY KEY);
        CREATE TABLE note_tags (note_id TEXT, tag_id TEXT);
        CREATE TABLE knowledge_relations (id TEXT PRIMARY KEY);
        CREATE TABLE relation_types (bogus TEXT);
        ",
    )
    .expect("创建不兼容表结构失败");
}

fn upload_plain_snapshot(
    env: &TestEnv,
    plain_path: &Path,
    device_id: &str,
    device_label: &str,
    schema_version: i64,
) -> CloudBackupSnapshotMeta {
    let config = env.config();
    let now = env.clock.now();
    let names = layout::snapshot_file_names_at(now);
    let mut meta = CloudBackupSnapshotMeta {
        format: 1,
        id: Uuid::new_v4().to_string(),
        file: names.file_relative_key(),
        size_bytes: 0,
        sha256: String::new(),
        content_fingerprint: "custom-content-fingerprint".to_string(),
        created_at: format_timestamp(now),
        app_version: "1.0.0".to_string(),
        schema_version,
        device_id: device_id.to_string(),
        device_label: device_label.to_string(),
        counts: Default::default(),
        encryption: Default::default(),
        rag_index_included: Some(false),
        size_warning: None,
    };
    let encrypted = crypto::encrypt_snapshot(
        plain_path,
        &mut meta,
        &env.cache_dir,
        TEST_PASSPHRASE,
        &|| false,
        &mut |_| {},
    )
    .expect("加密测试快照失败");
    let cipher = fs::read(encrypted.path()).expect("读取测试密文失败");
    drop(encrypted);
    let file_key = layout::device_key(&config.remote_path, device_id, &meta.file)
        .expect("构造测试快照键失败");
    env.memory
        .insert_file(&file_key, &cipher, now)
        .expect("写入测试快照失败");
    let meta_bytes = manifest::serialize_meta(&meta).expect("序列化测试元数据失败");
    let meta_key = layout::device_key(&config.remote_path, device_id, &names.meta_relative_key())
        .expect("构造测试元数据键失败");
    env.memory
        .insert_file(&meta_key, &meta_bytes, now)
        .expect("写入测试元数据失败");
    let manifest_model = CloudBackupManifest {
        format: 1,
        app: manifest::MANIFEST_APP_NAME.to_string(),
        device_id: device_id.to_string(),
        device_label: device_label.to_string(),
        updated_at: format_timestamp(now),
        snapshots: vec![CloudBackupManifestEntry::from_meta(
            &meta,
            &names.meta_relative_key(),
        )],
    };
    manifest::save_manifest(env.memory.as_ref(), &config.remote_path, &manifest_model)
        .expect("保存测试 manifest 失败");
    meta
}

fn make_baseline_backup(env: &TestEnv) -> CloudBackupSnapshotMeta {
    env.service
        .run_backup_blocking(&env.config_id, "manual", false, None)
        .expect("生成基线备份失败")
        .snapshot
        .expect("基线备份应包含快照")
}

fn modify_local_note(env: &TestEnv) {
    let conn = env.open_db();
    conn.execute(
        "UPDATE notes SET title = '恢复前本地修改', content = '恢复前本地正文' WHERE id = 'n1'",
        [],
    )
    .expect("修改本地笔记失败");
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES ('n-local', 'kp1', '恢复前新增笔记', '本地新增', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
        [],
    )
    .expect("新增本地笔记失败");
}

#[test]
fn note_images_encrypted_backup_restores_files_missing_on_this_device() {
    let env = TestEnv::folder();
    let png = include_bytes!("../../icons/32x32.png");
    let link = crate::note_images::test_image(&env.db_path, png);
    let path = env.db_path.parent().unwrap().join(&link);
    let content = format!("![示意图]({link}) :: $E=mc^2$ #card");
    {
        let conn = env.open_db();
        conn.execute("UPDATE notes SET content=?1 WHERE id='n1'", [&content]).unwrap();
        crate::review::sync::sync_note_cards(&conn, "n1", &content, Utc::now()).unwrap();
    }
    let meta = make_baseline_backup(&env);
    fs::remove_file(&path).unwrap();
    assert!(!path.exists());
    env.service.restore_from_cloud_backup(&env.config_id, &meta.id, None, None).unwrap();
    assert_eq!(fs::read(&path).unwrap(), png);
    assert!(!table_exists(&env.db_path, "note_images_v1"));
    let conn = env.open_db();
    let front: String = conn.query_row(
        "SELECT front_md FROM review_cards WHERE note_id='n1'", [], |row| row.get(0),
    ).unwrap();
    assert_eq!(front, format!("![示意图]({link})"));
}

#[test]
fn restore_success_replaces_database_resets_state_and_emits_events() {
    let env = TestEnv::folder();
    let old_device_id = current_device_id(&env);
    let old_config = env.config();
    let meta = make_baseline_backup(&env);
    assert_eq!(meta.device_id, old_device_id);
    modify_local_note(&env);
    {
        let conn = env.open_db();
        conn.execute(
            "UPDATE cloud_backup_configs SET label = '本地修改标签' WHERE id = ?1",
            [&env.config_id],
        )
        .expect("修改本地配置标签失败");
    }
    let runs_before_restore = env.runs().len();
    assert!(runs_before_restore >= 1);

    let result = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect("云端恢复应成功");
    assert_eq!(result.source_snapshot_id, meta.id);
    assert_eq!(result.source_device_id, old_device_id);
    assert_eq!(result.source_device_label, "测试设备");
    assert_eq!(result.source_file, meta.file);
    assert!(!result.is_other_device);
    assert!(Path::new(&result.safety_backup_path).exists());
    assert_eq!(result.database.counts.note_count, 1);
    assert!(chrono::DateTime::parse_from_rfc3339(&result.restored_at).is_ok());
    assert_eq!(
        note_title(Path::new(&result.safety_backup_path), "n1").as_deref(),
        Some("恢复前本地修改")
    );
    assert_eq!(note_count(Path::new(&result.safety_backup_path)), 2);

    assert_eq!(note_title(&env.db_path, "n1").as_deref(), Some("链表笔记"));
    assert_eq!(note_title(&env.db_path, "n-local"), None);
    assert_eq!(note_count(&env.db_path), 1);
    assert_eq!(safety_backup_count(&env), 1);

    let conn = env.open_db();
    let restored_config = config::get_config_by_id(&conn, &env.config_id)
        .expect("读取恢复后配置失败")
        .expect("恢复后配置应保留");
    assert_eq!(restored_config.id, old_config.id);
    assert_eq!(restored_config.provider, old_config.provider);
    assert_eq!(restored_config.label, old_config.label, "应保留快照中的配置元数据");
    assert_eq!(restored_config.endpoint, old_config.endpoint);
    assert_eq!(restored_config.remote_path, old_config.remote_path);
    assert_eq!(restored_config.interval_minutes, old_config.interval_minutes);
    assert_eq!(restored_config.retention_count, old_config.retention_count);
    assert_eq!(restored_config.retention_days, old_config.retention_days);
    assert_eq!(restored_config.include_rag_index, old_config.include_rag_index);
    assert_eq!(restored_config.timeout_ms, old_config.timeout_ms);
    assert_eq!(restored_config.encryption_mode, old_config.encryption_mode);
    assert_eq!(restored_config.password_ref, old_config.password_ref);
    assert_eq!(restored_config.passphrase_ref, old_config.passphrase_ref);
    assert!(!restored_config.enabled, "恢复后自动备份应暂停");
    assert_eq!(
        config::credential_state_for_config(&restored_config, env.store.as_ref())
            .expect("判定凭据状态失败"),
        "ok"
    );
    let new_device_id = config::read_device_id(&conn)
        .expect("读取设备 ID 失败")
        .expect("恢复后应重新生成设备 ID");
    assert_ne!(new_device_id, old_device_id);
    assert!(Uuid::parse_str(&new_device_id).is_ok());
    assert_eq!(
        config::read_device_label(&conn).expect("读取设备标签失败"),
        Some(config::default_device_label())
    );
    let runs_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_backup_runs", [], |row| row.get(0))
        .unwrap();
    let snapshots_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_backup_snapshots", [], |row| row.get(0))
        .unwrap();
    let status_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_backup_status", [], |row| row.get(0))
        .unwrap();
    assert_eq!(runs_count, 0);
    assert_eq!(snapshots_count, 0);
    assert_eq!(status_count, 0);
    drop(conn);
    assert!(env.status().is_none());

    let progress = env.sink.progress_events();
    let phases: Vec<&str> = progress.iter().map(|event| event.phase.as_str()).collect();
    for phase in ["download", "decrypt", "restore"] {
        assert!(phases.contains(&phase), "缺少恢复进度阶段：{phase}，实际：{phases:?}");
    }
    let status_events = env.sink.status_events();
    let last_status = status_events.last().expect("恢复后应发状态事件");
    assert_eq!(last_status.config_id, env.config_id);
    assert!(!last_status.enabled);
    assert_eq!(last_status.credential_state, "ok");
    assert_eq!(last_status.next_run_at, None);
    assert_eq!(
        last_status.message,
        "已从云端恢复，自动备份已暂停，请确认凭据后重新启用"
    );
    for event in progress
        .iter()
        .map(|event| serde_json::to_string(event).unwrap())
        .chain(
            env.sink
                .finished_events()
                .iter()
                .map(|event| serde_json::to_string(event).unwrap()),
        )
        .chain(
            status_events
                .iter()
                .map(|event| serde_json::to_string(event).unwrap()),
        )
    {
        for secret in [TEST_PASSPHRASE, TEST_PASSWORD] {
            assert!(!event.contains(secret), "事件不应泄露凭据：{event}");
        }
        assert!(!event.contains(NOTE_SECRET_TEXT), "事件不应包含笔记正文：{event}");
    }
    assert!(env.work_temp_entries().is_empty(), "恢复临时目录应清理");
    assert!(!env.service.is_busy());
}

#[test]
fn restore_with_index_service_quiesces_resumes_and_recovers() {
    let env = TestEnv::folder();
    let meta = make_baseline_backup(&env);
    modify_local_note(&env);
    let registry = Arc::new(EmbeddingEngineRegistry::default());
    let index_service = Arc::new(
        IndexService::new(
            env.db_path.clone(),
            registry,
            Arc::new(NoopEventSink),
        )
        .expect("创建索引服务失败"),
    );
    let result = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, Some(index_service.clone()))
        .expect("带索引服务的恢复应成功");
    assert_eq!(result.database.counts.note_count, 1);
    assert_eq!(note_title(&env.db_path, "n1").as_deref(), Some("链表笔记"));
    assert!(!index_service.is_busy());
    assert!(index_service.wait_until_worker_idle(Duration::from_secs(2)));
    index_service
        .recover_after_startup()
        .expect("恢复后索引服务应可恢复");
    index_service.shutdown();
    assert!(env.work_temp_entries().is_empty());
    assert_eq!(safety_backup_count(&env), 1);
}

#[test]
fn restore_old_schema_snapshot_replays_migrations_and_adds_cloud_tables() {
    let env = TestEnv::folder();
    let device = current_device_id(&env);
    let plain = env.root.join("old-schema.db");
    create_old_schema_db(&plain, "n-old", "旧版笔记");
    let meta = upload_plain_snapshot(&env, &plain, &device, "测试设备", 3);
    assert!(!table_exists(&env.db_path, "cloud_backup_configs") == false);
    let result = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect("旧 schema 快照应恢复成功");
    assert_eq!(result.database.counts.note_count, 1);
    assert_eq!(note_title(&env.db_path, "n-old").as_deref(), Some("旧版笔记"));
    assert_eq!(note_title(&env.db_path, "n1"), None);
    for table in [
        "cloud_backup_configs",
        "cloud_backup_status",
        "cloud_backup_runs",
        "cloud_backup_snapshots",
        "rag_index_status",
    ] {
        assert!(table_exists(&env.db_path, table), "恢复后应补齐表：{table}");
    }
    let conn = env.open_db();
    let configs: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_backup_configs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(configs, 0);
    drop(conn);
    assert_eq!(safety_backup_count(&env), 1);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_old_schema_snapshot_replays_review_migration_and_backfills_cards() {
    let env = TestEnv::folder();
    let device = current_device_id(&env);
    let plain = env.root.join("old-schema-with-cards.db");
    create_old_schema_db(&plain, "n-old", "旧版卡片笔记");
    {
        let conn = Connection::open(&plain).expect("打开旧快照数据库失败");
        conn.execute(
            "UPDATE notes SET content = '单链表插入复杂度？ :: O(1) #card' WHERE id = 'n-old'",
            [],
        )
        .expect("写入 basic 卡片笔记失败");
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n-old-2', 'kp-old', '旧版填空笔记',
                     'TCP 是 {{c1::面向连接}}的协议 #card/cloze',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入 cloze 卡片笔记失败");
    }
    assert!(!table_exists(&plain, "review_cards"));

    let meta = upload_plain_snapshot(&env, &plain, &device, "测试设备", 3);
    let result = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect("旧 schema 快照应恢复成功");
    assert_eq!(result.database.counts.note_count, 2);
    for table in ["review_settings", "review_cards", "review_states", "review_logs"] {
        assert!(table_exists(&env.db_path, table), "恢复后应补齐复习表：{table}");
    }

    let conn = env.open_db();
    let mut stmt = conn
        .prepare("SELECT kind FROM review_cards ORDER BY kind ASC")
        .expect("准备查询卡片失败");
    let kinds: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .expect("查询卡片失败")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("收集卡片失败");
    assert_eq!(kinds, vec!["basic".to_string(), "cloze".to_string()]);
    let states_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_states", [], |row| row.get(0))
        .unwrap();
    assert_eq!(states_count, 2);
    let non_new_states: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM review_states
             WHERE phase <> 'new' OR reps <> 0 OR lapses <> 0
                OR due_at IS NOT NULL OR last_reviewed_at IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(non_new_states, 0, "回填卡片应全部为 new 状态");
    let logs_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_logs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(logs_count, 0);
    let settings_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(settings_count, 1);
    drop(stmt);
    drop(conn);
    assert_eq!(safety_backup_count(&env), 1);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_v6_snapshot_upgrades_to_latest_and_keeps_history_trash_usable() {
    let env = TestEnv::folder();
    let device = current_device_id(&env);
    let plain = env.root.join("old-v6.db");
    let report = crate::test_support::create_v6_database_at(&plain)
        .expect("创建 v6 快照数据库失败");
    assert_eq!(report.schema_version, 6);
    assert!(!report.note_versions_table_exists);
    assert!(!report.note_trash_table_exists);
    assert!(!report.trash_subtrees_table_exists);
    assert!(!report.ai_card_proposals_table_exists);

    let meta = upload_plain_snapshot(&env, &plain, &device, "旧版设备", 6);
    let result = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect("旧 v6 云快照应恢复成功");
    assert_eq!(result.database.counts.note_count, 4);
    assert_eq!(crate::db::current_schema_version(), 15);
    for table in [
        "note_versions",
        "note_trash",
        "trash_subtrees",
        "ai_card_proposals",
        "chat_message_mentions",
    ] {
        assert!(table_exists(&env.db_path, table), "恢复后应补齐表：{table}");
    }
    let conn = env.open_db();
    let retention: String = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'trash.retention_days'",
            [],
            |row| row.get(0),
        )
        .expect("恢复后应存在默认保留期限");
    assert_eq!(retention, "30");
    let version = crate::review::history::create_manual_version(
        &conn,
        crate::test_support::FIXTURE_NOTE_A,
        Some("旧库恢复后可写"),
        chrono::Utc::now(),
    )
    .expect("恢复后历史版本表应可写");
    assert_eq!(version.source, "manual");
    let trash_result = crate::commands::note::delete_note_at_with_hooks(
        &conn,
        crate::test_support::FIXTURE_NOTE_TRASH,
        chrono::Utc::now(),
        None,
    );
    assert!(trash_result.is_ok(), "恢复后回收站表应可写：{trash_result:?}");
    drop(conn);
    assert_eq!(safety_backup_count(&env), 1);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_other_device_snapshot_sets_warning_flag_and_label() {
    let env = TestEnv::folder();
    let plain = env.root.join("other-device.db");
    create_valid_db(&plain, "n-other", "跨设备笔记");
    let meta = upload_plain_snapshot(&env, &plain, "other-device-id", "同事电脑", 4);
    let result = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect("其他设备快照应恢复成功");
    assert!(result.is_other_device);
    assert_eq!(result.source_device_id, "other-device-id");
    assert_eq!(result.source_device_label, "同事电脑");
    assert_eq!(result.source_file, meta.file);
    assert_eq!(result.database.counts.note_count, 1);
    assert_eq!(note_title(&env.db_path, "n-other").as_deref(), Some("跨设备笔记"));
    assert_eq!(note_title(&env.db_path, "n1"), None);
    assert_eq!(note_count(&env.db_path), 1);
    let conn = env.open_db();
    assert!(
        config::get_config_by_id(&conn, &env.config_id)
            .expect("读取配置失败")
            .is_none(),
        "恢复其他设备数据库后应包含该设备自己的配置"
    );
    drop(conn);
    assert_eq!(safety_backup_count(&env), 1);
    assert_eq!(
        note_title(Path::new(&result.safety_backup_path), "n1").as_deref(),
        Some("链表笔记")
    );
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_rejects_snapshot_with_newer_schema_version() {
    let env = TestEnv::folder();
    let plain = env.root.join("too-new.db");
    create_valid_db(&plain, "n-new", "新版本笔记");
    let meta = upload_plain_snapshot(
        &env,
        &plain,
        &current_device_id(&env),
        "测试设备",
        crate::db::current_schema_version() + 1,
    );
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect_err("更高 schema 版本应拒绝恢复");
    assert_eq!(error, SNAPSHOT_INCOMPATIBLE_ERROR);
    assert_eq!(note_title(&env.db_path, "n1").as_deref(), Some("链表笔记"));
    assert_eq!(safety_backup_count(&env), 0);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_rejects_hash_mismatch_without_touching_database() {
    let env = TestEnv::folder();
    let device = current_device_id(&env);
    let plain = env.root.join("valid-for-tamper.db");
    create_valid_db(&plain, "n-valid", "有效笔记");
    let meta = upload_plain_snapshot(&env, &plain, &device, "测试设备", 4);
    let config = env.config();
    let file_key = layout::device_key(&config.remote_path, &device, &meta.file)
        .expect("构造快照键失败");
    assert_eq!(env.memory.read_bytes(&file_key).unwrap().len() as i64, meta.size_bytes);
    env.memory
        .insert_file(&file_key, b"tampered-ciphertext-bytes", Utc::now())
        .expect("篡改密文失败");
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect_err("哈希不一致应失败");
    assert_eq!(error, SNAPSHOT_CORRUPTED_ERROR);
    assert_eq!(note_title(&env.db_path, "n1").as_deref(), Some("链表笔记"));
    assert_eq!(note_count(&env.db_path), 1);
    assert_eq!(safety_backup_count(&env), 0);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_rejects_wrong_passphrase_and_corrupted_plaintext() {
    let env = TestEnv::folder();
    let device = current_device_id(&env);
    let plain = env.root.join("valid-for-pass.db");
    create_valid_db(&plain, "n-valid", "有效笔记");
    let meta = upload_plain_snapshot(&env, &plain, &device, "测试设备", 4);
    let error = env
        .service
        .restore_from_cloud_backup(
            &env.config_id,
            &meta.id,
            Some("wrong-passphrase-value"),
            None,
        )
        .expect_err("错误口令应失败");
    assert_eq!(error, PASSPHRASE_INVALID_ERROR);
    assert!(!error.contains(TEST_PASSPHRASE));
    assert_eq!(note_title(&env.db_path, "n1").as_deref(), Some("链表笔记"));
    assert_eq!(safety_backup_count(&env), 0);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
    drop(env);

    let env = TestEnv::folder();
    let device = current_device_id(&env);
    let plain = env.root.join("not-sqlite.bin");
    fs::write(&plain, b"this is not a sqlite database file").expect("写入非数据库文件失败");
    let meta = upload_plain_snapshot(&env, &plain, &device, "测试设备", 4);
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect_err("非 SQLite 快照应失败");
    assert_eq!(error, SNAPSHOT_CORRUPTED_ERROR);
    assert_eq!(note_title(&env.db_path, "n1").as_deref(), Some("链表笔记"));
    assert_eq!(note_count(&env.db_path), 1);
    assert_eq!(safety_backup_count(&env), 0);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_migration_failure_rolls_back_to_pre_restore_data() {
    let env = TestEnv::folder();
    let plain = env.root.join("broken-schema.db");
    create_broken_schema_db(&plain);
    let meta = upload_plain_snapshot(
        &env,
        &plain,
        &current_device_id(&env),
        "测试设备",
        4,
    );
    modify_local_note(&env);
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect_err("迁移失败应返回错误");
    assert_eq!(error, RESTORE_FAILED_ERROR);
    assert_eq!(
        note_title(&env.db_path, "n1").as_deref(),
        Some("恢复前本地修改")
    );
    assert_eq!(note_title(&env.db_path, "n-local").as_deref(), Some("恢复前新增笔记"));
    assert_eq!(note_count(&env.db_path), 2);
    assert_eq!(safety_backup_count(&env), 1);
    assert!(env.config().enabled, "恢复失败不应暂停配置");
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_index_reconcile_failure_rolls_back_and_keeps_local_data() {
    let env = TestEnv::folder();
    let original_mode: String = {
        let conn = env.open_db();
        conn.query_row(
            "SELECT value FROM app_settings WHERE key = 'embedding.mode'",
            [],
            |row| row.get(0),
        )
        .expect("读取默认设置失败")
    };
    {
        let conn = env.open_db();
        conn.execute(
            "UPDATE app_settings SET value = 'not-valid-json' WHERE key = 'embedding.mode'",
            [],
        )
        .expect("破坏设置 JSON 失败");
    }
    let meta = make_baseline_backup(&env);
    {
        let conn = env.open_db();
        conn.execute(
            "UPDATE app_settings SET value = ?1 WHERE key = 'embedding.mode'",
            [&original_mode],
        )
        .expect("恢复本地设置失败");
        conn.execute(
            "UPDATE notes SET title = '恢复前本地修改' WHERE id = 'n1'",
            [],
        )
        .expect("修改本地笔记失败");
        crate::rag::settings::get_backend_settings(&conn).expect("本地设置应恢复为有效 JSON");
    }
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, &meta.id, None, None)
        .expect_err("索引对账失败应返回错误");
    assert_eq!(error, RESTORE_FAILED_ERROR);
    assert_eq!(
        note_title(&env.db_path, "n1").as_deref(),
        Some("恢复前本地修改")
    );
    assert_eq!(note_count(&env.db_path), 1);
    let conn = env.open_db();
    crate::rag::settings::get_backend_settings(&conn).expect("回滚后本地设置应有效");
    drop(conn);
    assert_eq!(safety_backup_count(&env), 1);
    assert!(env.config().enabled, "恢复失败不应暂停配置");
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_precheck_rejects_missing_credentials_and_bad_params() {
    let env = TestEnv::folder();
    let error = env
        .service
        .restore_from_cloud_backup("  ", "snap-1", None, None)
        .expect_err("空配置 ID 应失败");
    assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, "  ", None, None)
        .expect_err("空快照 ID 应失败");
    assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    let error = env
        .service
        .restore_from_cloud_backup("missing-config", "snap-1", None, None)
        .expect_err("不存在的配置应失败");
    assert_eq!(error, CLOUD_BACKUP_NOT_CONFIGURED_ERROR);
    assert!(!env.service.is_busy());
    drop(env);

    let env = TestEnv::folder();
    let passphrase_ref = env.config().passphrase_ref.clone().unwrap();
    env.store.delete_secret(&passphrase_ref).unwrap();
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, "snap-1", None, None)
        .expect_err("缺口令应失败");
    assert_eq!(error, PASSPHRASE_REQUIRED_ERROR);
    assert_eq!(safety_backup_count(&env), 0);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
    drop(env);

    let env = TestEnv::webdav();
    let password_ref = env.config().password_ref.clone().unwrap();
    env.store.delete_secret(&password_ref).unwrap();
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, "snap-1", None, None)
        .expect_err("缺密码应失败");
    assert_eq!(error, CREDENTIAL_NOT_FOUND_ERROR);
    assert_eq!(safety_backup_count(&env), 0);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn restore_is_mutually_exclusive_with_backup_and_other_restore() {
    let env = TestEnv::folder();
    let guard = env
        .service
        .acquire_flight(TASK_BACKUP, "backup-active", &env.config_id, true, env.clock.now())
        .expect("占用备份任务锁失败");
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, "snap-1", None, None)
        .expect_err("备份中恢复应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    drop(guard);
    assert!(!env.service.is_busy());

    let guard = env
        .service
        .acquire_flight(TASK_RESTORE, "restore-active", &env.config_id, false, env.clock.now())
        .expect("占用恢复任务锁失败");
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, "snap-1", None, None)
        .expect_err("恢复中再次恢复应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    let error = env
        .service
        .run_backup_blocking(&env.config_id, "manual", false, None)
        .expect_err("恢复中备份应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    drop(guard);
    assert!(!env.service.is_busy());
    assert!(env.runs().is_empty());
}
