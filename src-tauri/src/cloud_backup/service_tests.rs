use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, TimeZone, Utc};
use rusqlite::params;
use serde_json::Value;

use super::test_support::{
    base_input, TestEnv, TEST_PASSPHRASE, TEST_PASSWORD,
};
use crate::cloud_backup::clock::Clock;
use crate::cloud_backup::config;
use crate::cloud_backup::crypto::PASSPHRASE_REQUIRED_ERROR;
use crate::cloud_backup::errors::{CREDENTIAL_NOT_FOUND_ERROR, RUN_INTERRUPTED_ERROR};
use crate::cloud_backup::remote::layout;
use crate::cloud_backup::remote::manifest;
use crate::cloud_backup::remote::RemoteStorage;
use crate::cloud_backup::scheduler::compute_next_run_at;
use crate::cloud_backup::service::{
    format_timestamp, parse_timestamp, save_status, CloudBackupEventSink, CloudBackupService,
    PhaseProgress, RecordingCloudBackupEventSink, TASK_BACKUP,
    TASK_RESTORE, TRIGGER_MANUAL, TRIGGER_SCHEDULE, TRIGGER_STARTUP,
};
use crate::cloud_backup::snapshot::CLOUD_BUSY_ERROR;
use crate::rag::credentials::CredentialStore;
use crate::models::cloud_backup::{
    CloudBackupFinishedEvent, CloudBackupProgressEvent,
    CloudBackupStatus, CloudBackupStatusEvent,
};

const NOTE_SECRET_TEXT: &str = "敏感正文";

fn expect_ok(
    env: &TestEnv,
    force: bool,
) -> crate::cloud_backup::service::BackupRunOutcome {
    env.service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, force, None)
        .expect("备份应成功")
}

fn remote_snapshot_keys(env: &TestEnv) -> Vec<String> {
    env.memory
        .file_keys()
        .into_iter()
        .filter(|key| key.ends_with(".db.age"))
        .collect()
}

fn remote_meta_keys(env: &TestEnv) -> Vec<String> {
    env.memory
        .file_keys()
        .into_iter()
        .filter(|key| key.ends_with(".meta.json"))
        .collect()
}

fn device_id(env: &TestEnv) -> String {
    config::read_device_id(&env.open_db())
        .expect("读取设备 ID 失败")
        .expect("设备 ID 不存在")
}

struct CancelOnPhaseSink {
    target_phase: String,
    service: OnceLock<CloudBackupService>,
    progress: Mutex<Vec<CloudBackupProgressEvent>>,
    finished: Mutex<Vec<CloudBackupFinishedEvent>>,
    status: Mutex<Vec<CloudBackupStatusEvent>>,
    triggered: AtomicBool,
}

impl CancelOnPhaseSink {
    fn new(target_phase: &str) -> Self {
        Self {
            target_phase: target_phase.to_string(),
            service: OnceLock::new(),
            progress: Mutex::new(Vec::new()),
            finished: Mutex::new(Vec::new()),
            status: Mutex::new(Vec::new()),
            triggered: AtomicBool::new(false),
        }
    }

    fn finished_events(&self) -> Vec<CloudBackupFinishedEvent> {
        self.finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn status_events(&self) -> Vec<CloudBackupStatusEvent> {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl CloudBackupEventSink for CancelOnPhaseSink {
    fn emit_progress(&self, event: &CloudBackupProgressEvent) {
        self.progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event.clone());
        if event.phase == self.target_phase
            && !self.triggered.swap(true, Ordering::SeqCst)
            && let Some(service) = self.service.get()
        {
            let _ = service.cancel_cloud_backup(Some(&event.run_id));
        }
    }

    fn emit_finished(&self, event: &CloudBackupFinishedEvent) {
        self.finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event.clone());
    }

    fn emit_status(&self, event: &CloudBackupStatusEvent) {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(event.clone());
    }
}

fn run_with_cancel_phase(
    env: &TestEnv,
    target_phase: &str,
    force: bool,
) -> (
    Result<crate::cloud_backup::service::BackupRunOutcome, String>,
    Arc<CancelOnPhaseSink>,
) {
    let sink = Arc::new(CancelOnPhaseSink::new(target_phase));
    let service = env.build_service_with_events_and_clock(sink.clone(), env.clock.clone());
    let _ = sink.service.set(service.clone());
    let result = service.run_backup_blocking(&env.config_id, TRIGGER_MANUAL, force, None);
    (result, sink)
}

#[test]
fn backup_success_records_state_history_events_and_cleans_temp() {
    let env = TestEnv::folder();
    let outcome = expect_ok(&env, false);
    assert_eq!(outcome.status, "succeeded");
    let meta = outcome.snapshot.clone().expect("成功结果应包含快照元数据");
    assert_eq!(meta.schema_version, 15);
    assert_eq!(meta.counts.note_count, 1);
    assert_eq!(meta.device_label, "测试设备");
    assert_eq!(meta.schema_version, crate::db::current_schema_version());

    let runs = env.runs();
    assert_eq!(runs.len(), 1);
    let run = &runs[0];
    assert_eq!(run.id, outcome.run_id);
    assert_eq!(run.trigger, TRIGGER_MANUAL);
    assert_eq!(run.status, "succeeded");
    assert_eq!(run.snapshot_id.as_deref(), Some(meta.id.as_str()));
    assert!(run.remote_key.as_deref().unwrap_or_default().contains(".db.age"));
    assert_eq!(run.size_bytes, Some(meta.size_bytes));
    assert!(run.duration_ms.unwrap_or(-1) >= 0);
    assert_eq!(run.error, None);
    assert!(run.finished_at.is_some());

    let status = env.status().expect("成功后应写入调度状态");
    assert!(parse_timestamp(status.last_attempt_at.as_deref().unwrap()).is_some());
    assert!(parse_timestamp(status.last_success_at.as_deref().unwrap()).is_some());
    assert_eq!(status.last_fingerprint.as_deref(), Some(meta.content_fingerprint.as_str()));
    assert_eq!(status.last_error, None);
    assert_eq!(status.retry_count, 0);
    let now = env.clock.now();
    let expected_next = format_timestamp(compute_next_run_at(Some(now), 60, now));
    assert_eq!(status.next_run_at.as_deref(), Some(expected_next.as_str()));

    let config = env.config();
    let device_id = device_id(&env);
    let file_key = layout::device_key(&config.remote_path, &device_id, &meta.file)
        .expect("构造远端快照键失败");
    let meta_file_name = meta
        .file
        .rsplit('/')
        .next()
        .unwrap()
        .trim_end_matches(".db.age")
        .to_string()
        + ".meta.json";
    let meta_key = layout::device_snapshot_key(&config.remote_path, &device_id, &meta_file_name)
        .expect("构造远端元数据键失败");
    assert!(env.memory.has_file(&file_key));
    assert!(env.memory.has_file(&meta_key));
    let manifest_key =
        layout::device_manifest_key(&config.remote_path, &device_id).expect("构造 manifest 键失败");
    assert!(env.memory.has_file(&manifest_key));
    let manifest_value: Value = serde_json::from_slice(
        &env.memory
            .read_bytes(&manifest_key)
            .expect("读取 manifest 失败"),
    )
    .expect("manifest 应为 JSON");
    assert_eq!(manifest_value["snapshots"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        manifest_value["snapshots"][0]["id"].as_str(),
        Some(meta.id.as_str())
    );
    let meta_value: Value = serde_json::from_slice(
        &env.memory.read_bytes(&meta_key).expect("读取 meta 失败"),
    )
    .expect("meta 应为 JSON");
    assert_eq!(meta_value["id"].as_str(), Some(meta.id.as_str()));
    assert_eq!(meta_value["counts"]["note_count"].as_i64(), Some(1));

    let conn = env.open_db();
    let cached: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cloud_backup_snapshots WHERE config_id = ?1 AND snapshot_id = ?2",
            params![env.config_id, meta.id],
            |row| row.get(0),
        )
        .expect("查询本地快照缓存失败");
    assert_eq!(cached, 1);

    let progress = env.sink.progress_events();
    let phases: Vec<&str> = progress.iter().map(|event| event.phase.as_str()).collect();
    for expected in ["snapshot", "encrypt", "upload", "manifest", "prune"] {
        assert!(phases.contains(&expected), "缺少阶段进度事件：{expected}，实际：{phases:?}");
    }
    assert!(progress.iter().all(|event| event.run_id == outcome.run_id));
    assert!(progress.iter().all(|event| event.config_id == env.config_id));
    let value = serde_json::to_value(&progress[0]).expect("序列化进度事件失败");
    for key in [
        "configId",
        "runId",
        "phase",
        "processedBytes",
        "totalBytes",
        "message",
    ] {
        assert!(value.get(key).is_some(), "进度事件缺少字段：{key}");
    }
    let upload_events: Vec<&CloudBackupProgressEvent> = progress
        .iter()
        .filter(|event| event.phase == "upload")
        .collect();
    assert!(!upload_events.is_empty());
    assert!(upload_events.iter().any(|event| {
        event.processed_bytes == meta.size_bytes && event.total_bytes == meta.size_bytes
    }));

    let finished = env.sink.finished_events();
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0].status, "succeeded");
    assert_eq!(finished[0].config_id, env.config_id);
    assert_eq!(finished[0].run_id, outcome.run_id);
    assert_eq!(
        finished[0].snapshot.as_ref().map(|item| item.id.as_str()),
        Some(meta.id.as_str())
    );
    assert_eq!(finished[0].error, None);
    let finished_value = serde_json::to_value(&finished[0]).expect("序列化完成事件失败");
    for key in ["configId", "runId", "status", "snapshot", "error"] {
        assert!(finished_value.get(key).is_some(), "完成事件缺少字段：{key}");
    }

    let status_events = env.sink.status_events();
    let last_status = status_events.last().expect("应发出状态事件");
    assert_eq!(last_status.config_id, env.config_id);
    assert!(last_status.enabled);
    assert_eq!(last_status.credential_state, "ok");
    assert_eq!(last_status.next_run_at.as_deref(), Some(expected_next.as_str()));
    assert_eq!(last_status.message, "下次自动备份时间已更新");
    let status_value = serde_json::to_value(last_status).expect("序列化状态事件失败");
    for key in [
        "configId",
        "enabled",
        "credentialState",
        "nextRunAt",
        "message",
    ] {
        assert!(status_value.get(key).is_some(), "状态事件缺少字段：{key}");
    }

    assert!(env.work_temp_entries().is_empty(), "临时工作目录应被清理");
    let cipher = env.memory.read_bytes(&file_key).expect("读取密文失败");
    let meta_bytes = env.memory.read_bytes(&meta_key).expect("读取元数据失败");
    let manifest_bytes = env.memory.read_bytes(&manifest_key).expect("读取清单失败");
    for payload in [&cipher, &meta_bytes, &manifest_bytes] {
        assert!(
            !payload.windows(NOTE_SECRET_TEXT.len()).any(|window| window == NOTE_SECRET_TEXT.as_bytes()),
            "远端文件不应包含笔记正文"
        );
    }
    for event in [
        serde_json::to_string(&progress[0]).unwrap(),
        serde_json::to_string(&finished[0]).unwrap(),
        serde_json::to_string(&last_status).unwrap(),
    ] {
        assert!(!event.contains(NOTE_SECRET_TEXT), "事件不应包含笔记正文：{event}");
    }
}

#[test]
fn backup_skips_unchanged_and_force_bypasses_skip() {
    let env = TestEnv::folder();
    let first = expect_ok(&env, false);
    let first_meta = first.snapshot.clone().expect("缺少首份快照");
    let first_success = env.status().unwrap().last_success_at.clone();
    assert_eq!(remote_snapshot_keys(&env).len(), 1);
    env.clock.advance(ChronoDuration::minutes(2));

    let second = expect_ok(&env, false);
    assert_eq!(second.status, "skipped");
    assert_eq!(second.snapshot, None);
    assert_eq!(second.error, None);
    assert_eq!(remote_snapshot_keys(&env).len(), 1, "跳过不应上传新快照");
    assert_eq!(remote_meta_keys(&env).len(), 1);
    let runs = env.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].status, "skipped");
    assert_eq!(runs[0].snapshot_id, None);
    assert_eq!(runs[0].trigger, TRIGGER_MANUAL);
    let status = env.status().unwrap();
    assert_eq!(status.last_success_at, first_success, "跳过不应改变最近成功时间");
    assert_eq!(
        status.last_fingerprint.as_deref(),
        Some(first_meta.content_fingerprint.as_str())
    );
    assert_eq!(status.retry_count, 0);
    assert_eq!(status.last_error, None);
    let finished = env.sink.finished_events();
    assert_eq!(finished.last().unwrap().status, "skipped");
    assert_eq!(finished.last().unwrap().snapshot, None);
    assert_eq!(
        env.last_status_event().message,
        "内容未变化，已跳过本次备份"
    );
    assert!(env.work_temp_entries().is_empty());

    let forced = expect_ok(&env, true);
    assert_eq!(forced.status, "succeeded");
    assert!(forced.snapshot.is_some());
    assert_eq!(remote_snapshot_keys(&env).len(), 2, "强制备份应新增快照");
    assert_eq!(env.runs().len(), 3);
    let conn = env.open_db();
    let cached: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_backup_snapshots", [], |row| row.get(0))
        .expect("统计快照缓存失败");
    assert_eq!(cached, 2);
}

#[test]
fn backup_failure_keeps_old_manifest_updates_status_and_sanitizes_secrets() {
    let mut env = TestEnv::webdav();
    let baseline = expect_ok(&env, false);
    let baseline_meta = baseline.snapshot.unwrap();
    let baseline_status = env.status().unwrap();
    let config = env.config();
    let device_id = device_id(&env);
    let manifest_key =
        layout::device_manifest_key(&config.remote_path, &device_id).expect("构造 manifest 键失败");
    let old_manifest = env.memory.read_bytes(&manifest_key).expect("读取旧 manifest 失败");

    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp1', '新笔记', '新正文', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
            [],
        )
        .expect("写入新笔记失败");
    }
    env.clock.advance(ChronoDuration::minutes(5));
    let fail_time = env.clock.now();
    let leaky = Arc::new(super::test_support::SecretLeakingStorage {
        inner: env.memory.clone(),
        fail_fragment: ".db.age".to_string(),
        message: format!(
            "CLOUD_LOCKED: 上传中断 password={} passphrase={}",
            TEST_PASSWORD, TEST_PASSPHRASE
        ),
    });
    env.replace_storage(leaky);

    let error = env
        .service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("上传失败应返回错误");
    assert!(error.starts_with("CLOUD_LOCKED:"), "{error}");
    assert!(error.contains("***"), "错误应脱敏为 ***：{error}");
    assert!(!error.contains(TEST_PASSWORD), "错误不应泄露密码：{error}");
    assert!(!error.contains(TEST_PASSPHRASE), "错误不应泄露口令：{error}");

    assert_eq!(
        env.memory.read_bytes(&manifest_key).expect("读取 manifest 失败"),
        old_manifest,
        "上传失败应保留旧 manifest"
    );
    assert_eq!(remote_snapshot_keys(&env).len(), 1, "失败不应新增远端快照");
    let runs = env.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].status, "failed");
    assert_eq!(runs[0].snapshot_id, None);
    assert_eq!(runs[0].remote_key, None);
    assert_eq!(runs[0].error.as_deref(), Some(error.as_str()));
    assert_eq!(runs[0].trigger, TRIGGER_MANUAL);

    let status = env.status().unwrap();
    assert_eq!(status.last_success_at, baseline_status.last_success_at);
    assert_eq!(status.last_fingerprint, baseline_status.last_fingerprint);
    assert_eq!(status.last_error.as_deref(), Some(error.as_str()));
    assert_eq!(status.retry_count, 1, "首次可重试失败应计入重试次数");
    let expected_next = format_timestamp(
        parse_timestamp(&status.last_attempt_at.clone().unwrap())
            .map(|started| started + ChronoDuration::minutes(1))
            .unwrap_or(fail_time),
    );
    assert_eq!(status.next_run_at.as_deref(), Some(expected_next.as_str()));

    let finished = env.sink.finished_events();
    let last_finished = finished.last().unwrap();
    assert_eq!(last_finished.status, "failed");
    assert_eq!(last_finished.snapshot, None);
    assert_eq!(last_finished.error.as_deref(), Some(error.as_str()));
    let last_status = env.last_status_event();
    assert_eq!(last_status.message, "备份失败，已按计划安排下次自动备份");
    assert_eq!(last_status.next_run_at.as_deref(), Some(expected_next.as_str()));
    assert!(env.work_temp_entries().is_empty());

    let db_bytes = fs::read(&env.db_path).expect("读取数据库文件失败");
    for secret in [TEST_PASSWORD, TEST_PASSPHRASE] {
        assert!(
            !db_bytes.windows(secret.len()).any(|window| window == secret.as_bytes()),
            "数据库不应包含测试密钥：{secret}"
        );
    }
    for event in [
        serde_json::to_string(last_finished).unwrap(),
        serde_json::to_string(&last_status).unwrap(),
    ] {
        for secret in [TEST_PASSWORD, TEST_PASSPHRASE] {
            assert!(!event.contains(secret), "事件不应泄露密钥：{event}");
        }
    }
    let _ = baseline_meta;
}

#[test]
fn non_retryable_failure_resets_retry_and_keeps_last_success() {
    let mut env = TestEnv::folder();
    let baseline = expect_ok(&env, false);
    let baseline_status = env.status().unwrap();
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp1', '新笔记', '', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
            [],
        )
        .expect("写入新笔记失败");
    }
    env.clock.advance(ChronoDuration::minutes(1));
    let fail_time = env.clock.now();
    env.replace_storage(Arc::new(super::test_support::SecretLeakingStorage {
        inner: env.memory.clone(),
        fail_fragment: ".db.age".to_string(),
        message: "CLOUD_AUTH_FAILED: 认证失败".to_string(),
    }));
    let error = env
        .service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("认证失败应返回错误");
    assert!(error.starts_with("CLOUD_AUTH_FAILED:"), "{error}");
    let status = env.status().unwrap();
    assert_eq!(status.last_success_at, baseline_status.last_success_at);
    assert_eq!(status.last_error.as_deref(), Some(error.as_str()));
    assert_eq!(status.retry_count, 0, "不可重试错误不应安排重试");
    let expected_next = format_timestamp(fail_time + ChronoDuration::minutes(60));
    assert_eq!(status.next_run_at.as_deref(), Some(expected_next.as_str()));
    assert_eq!(env.runs()[0].status, "failed");
    let _ = baseline;
}

#[test]
fn manual_retryable_failure_on_disabled_config_does_not_schedule_retry() {
    let env = TestEnv::folder();
    {
        let conn = env.open_db();
        config::set_config_enabled(&conn, &env.config_id, false).expect("暂停配置失败");
    }
    env.memory.fail_next_write_containing(".db.age");
    let error = env
        .service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("模拟锁定应失败");
    assert!(error.starts_with("CLOUD_LOCKED:"), "{error}");
    let status = env.status().unwrap();
    assert_eq!(status.retry_count, 1);
    assert_eq!(status.next_run_at, None, "自动备份禁用时不应安排下次重试");
    assert_eq!(
        env.last_status_event().message,
        "备份失败"
    );
    assert_eq!(env.runs().len(), 1);
}

#[test]
fn retention_cleanup_failure_is_recorded_without_failing_backup() {
    let env = TestEnv::folder();
    env.save_config_input(|input| {
        input.retention_count = Some(1);
        input.retention_days = Some(0);
    })
    .expect("更新保留策略失败");
    let first = expect_ok(&env, false);
    let first_meta = first.snapshot.unwrap();
    let config = env.config();
    let device_id = device_id(&env);
    let old_file_key =
        layout::device_key(&config.remote_path, &device_id, &first_meta.file)
            .expect("构造旧快照键失败");
    assert!(env.memory.has_file(&old_file_key));
    env.clock.advance(ChronoDuration::minutes(2));
    sleep(Duration::from_millis(1100));
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp1', '新笔记', '', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
            [],
        )
        .expect("写入新笔记失败");
    }
    env.memory.fail_next_delete_containing(".db.age");
    let second = expect_ok(&env, false);
    assert_eq!(second.status, "succeeded");
    let new_meta = second.snapshot.unwrap();
    let new_file_key =
        layout::device_key(&config.remote_path, &device_id, &new_meta.file)
            .expect("构造新快照键失败");
    assert!(env.memory.has_file(&new_file_key));
    assert!(env.memory.has_file(&old_file_key), "删除失败时旧快照应保留");
    assert_eq!(remote_snapshot_keys(&env).len(), 2);

    let runs = env.runs();
    assert_eq!(runs[0].status, "succeeded");
    let cleanup_error = runs[0].error.clone().expect("清理失败应记录到运行记录");
    assert!(cleanup_error.contains("清理远端旧快照失败"), "{cleanup_error}");
    let status = env.status().unwrap();
    assert_eq!(status.last_error, None);
    assert_eq!(status.retry_count, 0);
    let finished = env.sink.finished_events();
    assert_eq!(finished.last().unwrap().status, "succeeded");
    assert_eq!(finished.last().unwrap().error, None);
    assert_eq!(finished.last().unwrap().snapshot.as_ref().map(|meta| meta.id.clone()), Some(new_meta.id));
    assert!(env.work_temp_entries().is_empty());
}

#[test]
fn cancellation_before_snapshot_leaves_no_remote_files() {
    let env = TestEnv::folder();
    let (result, sink) = run_with_cancel_phase(&env, "snapshot", false);
    let outcome = result.expect("取消应返回 cancelled 结果");
    assert_eq!(outcome.status, "cancelled");
    assert_eq!(outcome.snapshot, None);
    assert!(env.memory.file_keys().is_empty(), "取消后不应有远端文件");
    let runs = env.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, "cancelled");
    assert_eq!(runs[0].snapshot_id, None);
    assert_eq!(runs[0].error, None);
    let status = env.status().unwrap();
    assert_eq!(status.last_success_at, None);
    assert_eq!(status.last_fingerprint, None);
    assert_eq!(status.retry_count, 0);
    assert_eq!(
        status.next_run_at.as_deref(),
        Some(format_timestamp(env.clock.now() + ChronoDuration::seconds(60)).as_str())
    );
    assert_eq!(sink.finished_events().last().unwrap().status, "cancelled");
    assert_eq!(
        sink.status_events().last().expect("应发状态事件").message,
        "已取消本次备份"
    );
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}

#[test]
fn cancellation_at_upload_boundary_keeps_uploaded_files_without_updating_manifest() {
    let env = TestEnv::folder();
    let baseline = expect_ok(&env, false);
    let baseline_meta = baseline.snapshot.unwrap();
    let config = env.config();
    let device_id = device_id(&env);
    let manifest_key =
        layout::device_manifest_key(&config.remote_path, &device_id).expect("构造 manifest 键失败");
    let old_manifest = env.memory.read_bytes(&manifest_key).expect("读取 manifest 失败");
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp1', '新笔记', '', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
            [],
        )
        .expect("写入新笔记失败");
    }
    env.clock.advance(ChronoDuration::minutes(1));
    let (result, sink) = run_with_cancel_phase(&env, "upload", false);
    let outcome = result.expect("取消应返回 cancelled 结果");
    assert_eq!(outcome.status, "cancelled");
    assert_eq!(outcome.snapshot, None);
    // 当前上传请求完成后停止：密文与 meta 已上传，但 manifest 尚未提交
    assert_eq!(remote_snapshot_keys(&env).len(), 2);
    assert_eq!(remote_meta_keys(&env).len(), 2);
    assert_eq!(
        env.memory.read_bytes(&manifest_key).expect("读取 manifest 失败"),
        old_manifest,
        "上传阶段取消不应提交新 manifest"
    );
    let runs = env.runs();
    assert_eq!(runs[0].status, "cancelled");
    assert_eq!(runs[0].snapshot_id, None);
    assert_eq!(runs[0].remote_key, None);
    let status = env.status().unwrap();
    assert!(status.last_success_at.is_some());
    assert_eq!(status.retry_count, 0);
    let conn = env.open_db();
    let cached: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_backup_snapshots", [], |row| row.get(0))
        .unwrap();
    assert_eq!(cached, 1, "未提交 manifest 的取消不应写入本地快照缓存");
    assert_eq!(sink.finished_events().last().unwrap().status, "cancelled");
    assert!(env.work_temp_entries().is_empty());
    let _ = baseline_meta;
}

#[test]
fn cancellation_at_manifest_keeps_committed_snapshot_and_cache() {
    let env = TestEnv::folder();
    let baseline = expect_ok(&env, false);
    let baseline_meta = baseline.snapshot.unwrap();
    let baseline_status = env.status().unwrap();
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp1', '新笔记', '', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
            [],
        )
        .expect("写入新笔记失败");
    }
    env.clock.advance(ChronoDuration::minutes(1));
    let (result, sink) = run_with_cancel_phase(&env, "manifest", false);
    let outcome = result.expect("取消应返回 cancelled 结果");
    assert_eq!(outcome.status, "cancelled");
    assert_eq!(outcome.snapshot, None);
    let runs = env.runs();
    assert_eq!(runs[0].status, "cancelled");
    let committed_id = runs[0].snapshot_id.clone().expect("已提交快照应记录 snapshot_id");
    assert_ne!(committed_id, baseline_meta.id);
    assert!(runs[0].remote_key.is_some());
    assert!(runs[0].size_bytes.unwrap_or(0) > 0);
    // 已上传并写入 manifest 的快照不回滚
    let config = env.config();
    let device_id = device_id(&env);
    let manifest_key =
        layout::device_manifest_key(&config.remote_path, &device_id).expect("构造 manifest 键失败");
    let manifest_value: Value = serde_json::from_slice(
        &env.memory.read_bytes(&manifest_key).expect("读取 manifest 失败"),
    )
    .unwrap();
    let snapshots = manifest_value["snapshots"].as_array().unwrap();
    assert_eq!(snapshots.len(), 2);
    assert!(snapshots.iter().any(|entry| entry["id"].as_str() == Some(committed_id.as_str())));
    assert_eq!(remote_snapshot_keys(&env).len(), 2);
    let conn = env.open_db();
    let cached: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cloud_backup_snapshots WHERE snapshot_id = ?1",
            [&committed_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cached, 1, "已提交快照应写入本地快照缓存");
    let status = env.status().unwrap();
    assert_eq!(status.last_success_at, baseline_status.last_success_at);
    assert_eq!(status.retry_count, 0);
    assert_eq!(sink.finished_events().last().unwrap().status, "cancelled");
    assert_eq!(sink.finished_events().last().unwrap().snapshot, None);
    assert!(env.work_temp_entries().is_empty());
}

#[test]
fn cancellation_at_prune_does_not_roll_back_committed_snapshot() {
    let env = TestEnv::folder();
    expect_ok(&env, false);
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp1', '新笔记', '', '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z')",
            [],
        )
        .expect("写入新笔记失败");
    }
    env.clock.advance(ChronoDuration::minutes(1));
    let (result, sink) = run_with_cancel_phase(&env, "prune", false);
    let outcome = result.expect("取消应返回 cancelled 结果");
    assert_eq!(outcome.status, "cancelled");
    let runs = env.runs();
    assert_eq!(runs[0].status, "cancelled");
    assert!(runs[0].snapshot_id.is_some());
    assert_eq!(remote_snapshot_keys(&env).len(), 2);
    let config = env.config();
    let device_id = device_id(&env);
    let manifest_key =
        layout::device_manifest_key(&config.remote_path, &device_id).expect("构造 manifest 键失败");
    let manifest_value: Value = serde_json::from_slice(
        &env.memory.read_bytes(&manifest_key).expect("读取 manifest 失败"),
    )
    .unwrap();
    assert_eq!(manifest_value["snapshots"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        sink.status_events().last().expect("应发状态事件").message,
        "已取消本次备份"
    );
    assert!(env.work_temp_entries().is_empty());
}

#[test]
fn cancel_command_checks_active_task_and_run_id() {
    let env = TestEnv::folder();
    let error = env
        .service
        .cancel_cloud_backup(None)
        .expect_err("无任务时取消应失败");
    assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");

    let guard = env
        .service
        .acquire_flight(TASK_BACKUP, "run-1", &env.config_id, true, env.clock.now())
        .expect("获取任务锁失败");
    let active = env.service.active_task().expect("应有活动任务");
    assert_eq!(active.run_id, "run-1");
    assert_eq!(active.kind, "backup");
    assert_eq!(active.phase, "preparing");
    assert!(active.cancellable);
    let error = env
        .service
        .cancel_cloud_backup(Some("other-run"))
        .expect_err("运行 ID 不匹配应失败");
    assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    let result = env
        .service
        .cancel_cloud_backup(Some("run-1"))
        .expect("匹配运行 ID 应返回取消结果");
    assert_eq!(result.run_id, "run-1");
    assert!(result.cancelling);
    assert_eq!(result.status, "cancelling");
    guard.set_cancellable(false, "restore");
    let error = env
        .service
        .cancel_cloud_backup(None)
        .expect_err("不可取消任务应拒绝取消");
    assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    drop(guard);
    assert!(!env.service.is_busy());
    assert!(env.service.active_task().is_none());
}

#[test]
fn backup_rejects_when_backup_or_restore_flight_is_active() {
    let env = TestEnv::folder();
    let guard = env
        .service
        .acquire_flight(TASK_RESTORE, "restore-1", &env.config_id, false, env.clock.now())
        .expect("占用恢复锁失败");
    let error = env
        .service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("恢复中备份应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    let error = env
        .service
        .start_backup_async(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("恢复中异步备份应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    drop(guard);

    let guard = env
        .service
        .acquire_flight(TASK_BACKUP, "backup-1", &env.config_id, true, env.clock.now())
        .expect("占用备份锁失败");
    let error = env
        .service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("备份中重复触发应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    let error = env
        .service
        .start_backup_async(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("备份中异步触发应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    let error = env
        .service
        .restore_from_cloud_backup(&env.config_id, "snap-any", None, None)
        .expect_err("备份中恢复应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    drop(guard);
    assert!(!env.service.is_busy());
}

#[test]
fn async_backup_runs_to_completion_and_publishes_events() {
    let env = TestEnv::folder();
    let started = env
        .service
        .start_backup_async(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect("启动异步备份失败");
    assert!(uuid::Uuid::parse_str(&started.run_id).is_ok());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let runs = env.runs();
        if !env.service.is_busy() && runs.first().map(|run| run.status.as_str()) != Some("running") {
            break;
        }
        assert!(Instant::now() < deadline, "等待异步备份超时");
        sleep(Duration::from_millis(20));
    }
    let runs = env.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id, started.run_id);
    assert_eq!(runs[0].status, "succeeded");
    assert!(runs[0].snapshot_id.is_some());
    let finished = env.sink.finished_events();
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0].run_id, started.run_id);
    assert_eq!(finished[0].status, "succeeded");
    assert!(env.work_temp_entries().is_empty());

    let guard = env
        .service
        .acquire_flight(TASK_BACKUP, "busy-run", &env.config_id, true, env.clock.now())
        .expect("占用任务锁失败");
    let error = env
        .service
        .start_backup_async(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("运行中应拒绝重复触发");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    drop(guard);
}

#[test]
fn run_history_keeps_recent_50_records() {
    let env = TestEnv::folder();
    {
        let conn = env.open_db();
        for index in 0..60 {
            conn.execute(
                "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
                 VALUES (?1, ?2, 'manual', 'succeeded', ?3)",
                params![
                    format!("old-{index:02}"),
                    env.config_id,
                    format!("2025-01-01T00:{index:02}:00Z")
                ],
            )
            .expect("写入旧运行记录失败");
        }
    }
    let outcome = expect_ok(&env, false);
    let runs = env.runs();
    assert_eq!(runs.len(), 50, "运行历史应只保留最近 50 条");
    assert_eq!(runs.first().unwrap().id, outcome.run_id);
    assert!(runs.iter().any(|run| run.id == "old-59"));
    assert!(!runs.iter().any(|run| run.id == "old-00"));
    assert!(!runs.iter().any(|run| run.id == "old-10"));
    assert!(runs.iter().any(|run| run.id == "old-11"));
}

#[test]
fn remote_listing_groups_devices_and_delete_removes_files_and_cache() {
    let env = TestEnv::folder();
    let outcome = expect_ok(&env, false);
    let meta = outcome.snapshot.unwrap();
    let config = env.config();
    let device_id = device_id(&env);
    let remote_path = config.remote_path.clone();
    let now = env.clock.now();

    // 构造另一设备快照
    let names = layout::snapshot_file_names_at(now - ChronoDuration::days(1));
    let mut other_meta = meta.clone();
    other_meta.id = "other-snap-1".to_string();
    other_meta.file = format!("snapshots/{}", names.file_name);
    other_meta.device_id = "other-device".to_string();
    other_meta.device_label = "旧笔记本".to_string();
    other_meta.created_at = format_timestamp(now - ChronoDuration::days(1));
    let other_meta_bytes = manifest::serialize_meta(&other_meta).expect("序列化另一设备 meta 失败");
    let current_file_key =
        layout::device_key(&remote_path, &device_id, &meta.file).expect("构造当前快照键失败");
    let cipher_bytes = env.memory.read_bytes(&current_file_key).expect("读取当前密文失败");
    let other_file_key = layout::device_key(&remote_path, "other-device", &other_meta.file)
        .expect("构造另一设备快照键失败");
    let other_meta_key = layout::device_snapshot_key(&remote_path, "other-device", &names.meta_name)
        .expect("构造另一设备 meta 键失败");
    env.memory
        .insert_file(&other_file_key, &cipher_bytes, now - ChronoDuration::days(1))
        .expect("写入另一设备快照失败");
    env.memory
        .insert_file(&other_meta_key, &other_meta_bytes, now - ChronoDuration::days(1))
        .expect("写入另一设备 meta 失败");
    let other_manifest = crate::models::cloud_backup::CloudBackupManifest {
        format: 1,
        app: manifest::MANIFEST_APP_NAME.to_string(),
        device_id: "other-device".to_string(),
        device_label: "旧笔记本".to_string(),
        updated_at: format_timestamp(now),
        snapshots: vec![crate::models::cloud_backup::CloudBackupManifestEntry::from_meta(
            &other_meta,
            &format!("snapshots/{}", names.meta_name),
        )],
    };
    manifest::save_manifest(env.memory.as_ref(), &remote_path, &other_manifest)
        .expect("保存另一设备 manifest 失败");

    // 损坏 manifest 的设备分组
    let broken_prefix = layout::device_prefix(&remote_path, "broken-device").unwrap();
    env.memory.create_dir_all(&broken_prefix).expect("创建损坏设备目录失败");
    let broken_manifest_key = layout::device_manifest_key(&remote_path, "broken-device").unwrap();
    env.memory
        .insert_file(&broken_manifest_key, b"{broken json", now)
        .expect("写入损坏 manifest 失败");

    let list = env
        .service
        .list_remote_cloud_backups(&env.config_id)
        .expect("列出远端备份失败");
    assert_eq!(list.current_device_id.as_deref(), Some(device_id.as_str()));
    assert_eq!(list.devices.len(), 3);
    let current_device = &list.devices[0];
    assert_eq!(current_device.device_id, device_id);
    assert!(current_device.is_current_device);
    assert_eq!(current_device.device_label, "测试设备");
    assert_eq!(current_device.snapshot_count, 1);
    assert!(current_device.latest_backup_at.is_some());
    assert!(!current_device.manifest_corrupt);
    let other_device = &list.devices[1];
    assert_eq!(other_device.device_id, "other-device");
    assert!(!other_device.is_current_device);
    assert_eq!(other_device.device_label, "旧笔记本");
    assert_eq!(other_device.snapshot_count, 1);
    assert_eq!(other_device.snapshots[0].id, "other-snap-1");
    let broken_device = &list.devices[2];
    assert_eq!(broken_device.device_id, "broken-device");
    assert!(broken_device.manifest_corrupt);
    assert_eq!(broken_device.snapshot_count, 0);
    assert!(broken_device.warning.is_some());

    let meta_name = format!(
        "{}.meta.json",
        meta.file.rsplit('/').next().unwrap().trim_end_matches(".db.age")
    );
    let current_meta_key =
        layout::device_snapshot_key(&remote_path, &device_id, &meta_name).expect("构造 meta 键失败");
    env.service
        .delete_remote_cloud_backup(&env.config_id, &meta.id)
        .expect("删除远端快照失败");
    assert!(!env.memory.has_file(&current_file_key));
    assert!(!env.memory.has_file(&current_meta_key));
    let manifest_key = layout::device_manifest_key(&remote_path, &device_id).unwrap();
    let manifest_value: Value =
        serde_json::from_slice(&env.memory.read_bytes(&manifest_key).unwrap()).unwrap();
    assert_eq!(manifest_value["snapshots"].as_array().map(Vec::len), Some(0));
    let conn = env.open_db();
    let cached: i64 = conn
        .query_row("SELECT COUNT(*) FROM cloud_backup_snapshots", [], |row| row.get(0))
        .unwrap();
    assert_eq!(cached, 0);
    let error = env
        .service
        .delete_remote_cloud_backup(&env.config_id, &meta.id)
        .expect_err("重复删除应返回 SNAPSHOT_NOT_FOUND");
    assert!(error.starts_with("SNAPSHOT_NOT_FOUND:"), "{error}");
    let guard = env
        .service
        .acquire_flight(TASK_BACKUP, "busy-run", &env.config_id, true, env.clock.now())
        .expect("占用任务锁失败");
    let error = env
        .service
        .delete_remote_cloud_backup(&env.config_id, "other-snap-1")
        .expect_err("运行中删除应返回 CLOUD_BUSY");
    assert_eq!(error, CLOUD_BUSY_ERROR);
    drop(guard);

    let result = env
        .service
        .test_connection(&base_input("folder", &env.sync_dir.to_string_lossy()), None)
        .expect("Folder 连接测试应成功");
    assert!(result.ok);
    assert!(result.latency_ms >= 0);
    assert!(!result.message.is_empty());
}

#[test]
fn success_never_leaks_secrets_or_note_content() {
    let env = TestEnv::webdav();
    expect_ok(&env, false);
    let db_bytes = fs::read(&env.db_path).expect("读取数据库失败");
    for secret in [TEST_PASSWORD, TEST_PASSPHRASE] {
        assert!(
            !db_bytes.windows(secret.len()).any(|window| window == secret.as_bytes()),
            "数据库不得包含密钥明文：{secret}"
        );
    }
    for key in env.memory.file_keys() {
        let bytes = env.memory.read_bytes(&key).expect("读取远端文件失败");
        for needle in [TEST_PASSWORD, TEST_PASSPHRASE, NOTE_SECRET_TEXT] {
            assert!(
                !bytes.windows(needle.len()).any(|window| window == needle.as_bytes()),
                "远端文件 {key} 不得包含敏感内容：{needle}"
            );
        }
    }
    let mut serialized_events = Vec::new();
    for event in env.sink.progress_events() {
        serialized_events.push(serde_json::to_string(&event).unwrap());
    }
    for event in env.sink.finished_events() {
        serialized_events.push(serde_json::to_string(&event).unwrap());
    }
    for event in env.sink.status_events() {
        serialized_events.push(serde_json::to_string(&event).unwrap());
    }
    for event in serialized_events {
        for needle in [TEST_PASSWORD, TEST_PASSPHRASE, NOTE_SECRET_TEXT] {
            assert!(!event.contains(needle), "事件不得包含敏感内容：{event}");
        }
    }
}

#[test]
fn phase_progress_throttles_by_percent_and_bytes() {
    let sink = RecordingCloudBackupEventSink::new();
    let mut progress = PhaseProgress::start(&sink, "cfg", "run", "encrypt", "正在加密", 10_000_000);
    progress.report(1_000, 10_000_000);
    progress.report(1_500_000, 10_000_000);
    progress.report(1_500_001, 10_000_000);
    progress.finish(10_000_000);
    let events = sink.progress_events();
    let bytes: Vec<i64> = events.iter().map(|event| event.processed_bytes).collect();
    assert_eq!(bytes, vec![0, 1_500_000, 10_000_000]);

    let sink = RecordingCloudBackupEventSink::new();
    let mut progress = PhaseProgress::start(&sink, "cfg", "run", "upload", "正在上传", 0);
    progress.report(1024, 0);
    progress.report(300_000, 0);
    progress.report(301_000, 0);
    progress.finish(301_000);
    let events = sink.progress_events();
    let bytes: Vec<i64> = events.iter().map(|event| event.processed_bytes).collect();
    assert_eq!(bytes, vec![0, 300_000, 301_000]);
}

#[test]
fn credential_errors_and_validation_are_reported_before_starting() {
    let env = TestEnv::folder();
    let conn = env.open_db();
    let passphrase_ref = env.config().passphrase_ref.unwrap();
    env.store.delete_secret(&passphrase_ref).expect("删除测试口令失败");
    let error = env
        .service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("缺口令应失败");
    assert_eq!(error, PASSPHRASE_REQUIRED_ERROR);
    assert_eq!(env.runs().len(), 0, "预检查失败不应插入运行记录");
    drop(conn);
    drop(env);

    let env = TestEnv::webdav();
    let password_ref = env.config().password_ref.unwrap();
    env.store.delete_secret(&password_ref).expect("删除测试密码失败");
    let error = env
        .service
        .run_backup_blocking(&env.config_id, TRIGGER_MANUAL, false, None)
        .expect_err("缺密码应失败");
    assert_eq!(error, CREDENTIAL_NOT_FOUND_ERROR);
    let _ = RUN_INTERRUPTED_ERROR;
}

#[test]
fn startup_recovery_cleans_stale_state_and_running_records() {
    let now = Utc.with_ymd_and_hms(2026, 3, 1, 8, 0, 0).unwrap();
    let env = TestEnv::folder_with_now(now);
    let config = env.config();
    let device_id = device_id(&env);
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
             VALUES ('stale-run', ?1, 'manual', 'running', ?2)",
            params![env.config_id, format_timestamp(now - ChronoDuration::minutes(10))],
        )
        .expect("写入运行记录失败");
        save_status(
            &conn,
            &CloudBackupStatus {
                config_id: env.config_id.clone(),
                last_attempt_at: Some(format_timestamp(now - ChronoDuration::minutes(10))),
                last_success_at: Some(format_timestamp(now - ChronoDuration::hours(2))),
                last_fingerprint: Some("fp-old".to_string()),
                last_error: Some("旧错误".to_string()),
                next_run_at: Some(format_timestamp(now - ChronoDuration::hours(1))),
                retry_count: 2,
                updated_at: format_timestamp(now - ChronoDuration::hours(2)),
            },
        )
        .expect("写入调度状态失败");
    }
    let work_root = env.cache_dir.join("cloud-backup");
    fs::create_dir_all(work_root.join("tmp-1")).unwrap();
    fs::create_dir_all(work_root.join("crypto-1")).unwrap();
    fs::create_dir_all(work_root.join("restore-1")).unwrap();
    fs::create_dir_all(work_root.join("keep-me")).unwrap();
    let device_prefix = layout::device_prefix(&config.remote_path, &device_id).unwrap();
    let old_tmp = format!("{device_prefix}/snapshots/orphan-old.db.age.tmp");
    let recent_tmp = format!("{device_prefix}/snapshots/orphan-recent.db.age.tmp");
    let normal_file = format!("{device_prefix}/snapshots/normal.txt");
    env.memory
        .insert_file(&old_tmp, b"old", now - ChronoDuration::hours(25))
        .unwrap();
    env.memory
        .insert_file(&recent_tmp, b"recent", now - ChronoDuration::hours(1))
        .unwrap();
    env.memory.insert_file(&normal_file, b"keep", now - ChronoDuration::hours(25)).unwrap();

    super::scheduler::startup_recovery(&env.service).expect("启动恢复失败");
    let runs = env.runs();
    assert_eq!(runs.len(), 1, "启动恢复不应创建新运行记录");
    assert_eq!(runs[0].id, "stale-run");
    assert_eq!(runs[0].status, "failed");
    assert_eq!(runs[0].error.as_deref(), Some(RUN_INTERRUPTED_ERROR));
    assert_eq!(runs[0].finished_at.as_deref(), Some(format_timestamp(now).as_str()));
    assert_eq!(runs[0].duration_ms, Some(10 * 60 * 1000));

    assert!(!work_root.join("tmp-1").exists());
    assert!(!work_root.join("crypto-1").exists());
    assert!(!work_root.join("restore-1").exists());
    assert!(work_root.join("keep-me").exists());
    assert!(!env.memory.has_file(&old_tmp));
    assert!(env.memory.has_file(&recent_tmp));
    assert!(env.memory.has_file(&normal_file));

    let status = env.status().unwrap();
    let expected_next = format_timestamp(
        parse_timestamp(status.last_success_at.as_deref().unwrap()).unwrap()
            + ChronoDuration::minutes(config.interval_minutes),
    );
    assert_eq!(status.next_run_at.as_deref(), Some(expected_next.as_str()));
    assert_eq!(status.last_error.as_deref(), Some("旧错误"));
    assert_eq!(status.retry_count, 2);
    let status_event = env.last_status_event();
    assert!(status_event.enabled);
    assert_eq!(status_event.credential_state, "ok");
    assert_eq!(status_event.next_run_at.as_deref(), Some(expected_next.as_str()));
    assert_eq!(status_event.message, "下次自动备份时间已更新");
    assert!(env.sink.finished_events().is_empty());
    assert!(env.sink.progress_events().is_empty());
    assert!(!env.service.is_busy());
    let _ = TRIGGER_STARTUP;
    let _ = TRIGGER_SCHEDULE;
}

#[test]
fn review_settings_or_rating_only_changes_trigger_upload_and_restore_keeps_progress() {
    let env = TestEnv::folder();
    {
        let conn = env.open_db();
        let content = "单链表插入复杂度？ :: O(1) #card";
        conn.execute(
            "UPDATE notes SET content = ?1 WHERE id = 'n1'",
            [content],
        )
        .expect("写入卡片笔记失败");
        crate::review::sync::sync_note_cards_with_transaction(
            &conn,
            "n1",
            content,
            Utc::now(),
        )
        .expect("生成复习卡片失败");
    }

    let baseline = expect_ok(&env, false);
    let baseline_meta = baseline.snapshot.expect("基线备份应包含快照");
    assert_eq!(baseline.status, "succeeded");
    assert_eq!(remote_snapshot_keys(&env).len(), 1);

    // 只修改复习设置，不改笔记，也应改变指纹并上传新快照
    {
        let conn = env.open_db();
        conn.execute(
            "UPDATE review_settings
                SET desired_retention = 0.85, updated_at = '2026-02-01T00:00:00Z'
              WHERE id = 1",
            [],
        )
        .expect("修改复习设置失败");
    }
    env.clock.advance(ChronoDuration::minutes(2));
    let after_settings = expect_ok(&env, false);
    let settings_meta = after_settings.snapshot.expect("设置变化应触发上传");
    assert_eq!(after_settings.status, "succeeded");
    assert_ne!(settings_meta.id, baseline_meta.id);
    assert_ne!(settings_meta.content_fingerprint, baseline_meta.content_fingerprint);
    assert_eq!(remote_snapshot_keys(&env).len(), 2, "仅改设置也应上传新快照");

    // 只评分（更新状态并写日志），不改笔记，也应改变指纹并上传新快照
    {
        let conn = env.open_db();
        conn.execute_batch(
            "
            UPDATE review_states
               SET phase = 'learning', due_at = '2026-02-01T00:10:00Z',
                   last_reviewed_at = '2026-02-01T00:00:00Z',
                   stability = 1.0, stability_fast = 1.0, difficulty = 5.0,
                   interval_days = 0, reps = 1, lapses = 0,
                   updated_at = '2026-02-01T00:00:00Z';
            INSERT INTO review_logs
                (id, card_id, request_id, rating, phase_before, phase_after,
                 reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                 state_before, state_after, model_version, parameters_hash)
            SELECT 'rl-service', id, 'req-service', 3, 'new', 'learning',
                   '2026-02-01T00:00:00Z', '2026-02-01', 0, 0, 150,
                   NULL, '{}', 'fsrs-7', 'hash'
              FROM review_cards LIMIT 1;
            ",
        )
        .expect("写入评分结果失败");
    }
    env.clock.advance(ChronoDuration::minutes(2));
    let after_rating = expect_ok(&env, false);
    let rating_meta = after_rating.snapshot.expect("评分变化应触发上传");
    assert_eq!(after_rating.status, "succeeded");
    assert_ne!(rating_meta.id, settings_meta.id);
    assert_ne!(rating_meta.content_fingerprint, settings_meta.content_fingerprint);
    assert_eq!(remote_snapshot_keys(&env).len(), 3, "仅评分也应上传新快照");
    assert_eq!(
        env.status().unwrap().last_fingerprint.as_deref(),
        Some(rating_meta.content_fingerprint.as_str())
    );

    // 恢复最新快照后应保留复习设置、状态与日志
    let result = env
        .service
        .restore_from_cloud_backup(&env.config_id, &rating_meta.id, None, None)
        .expect("恢复含复习进度的快照应成功");
    assert_eq!(result.source_snapshot_id, rating_meta.id);
    let conn = env.open_db();
    let retention: f64 = conn
        .query_row(
            "SELECT desired_retention FROM review_settings WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .expect("读取恢复后的复习设置失败");
    assert!((retention - 0.85).abs() < 1e-9);
    let (phase, reps, lapses, interval_days): (String, i64, i64, f64) = conn
        .query_row(
            "SELECT phase, reps, lapses, interval_days FROM review_states LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("读取恢复后的复习状态失败");
    assert_eq!((phase.as_str(), reps, lapses), ("learning", 1, 0));
    assert_eq!(interval_days, 0.0);
    let (request_id, rating): (String, i64) = conn
        .query_row(
            "SELECT request_id, rating FROM review_logs LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取恢复后的复习日志失败");
    assert_eq!(request_id, "req-service");
    assert_eq!(rating, 3);
    let log_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_logs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(log_count, 1);
    let note_content: String = conn
        .query_row("SELECT content FROM notes WHERE id = 'n1'", [], |row| {
            row.get(0)
        })
        .expect("读取恢复后的笔记失败");
    assert_eq!(note_content, "单链表插入复杂度？ :: O(1) #card");
    drop(conn);
    assert!(env.work_temp_entries().is_empty());
    assert!(!env.service.is_busy());
}
