use std::fs;
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, TimeZone, Utc};

use super::test_support::TestEnv;
use super::scheduler::{
    compute_next_run_at, is_retryable_error, retry_delay, startup_recovery, tick, SchedulerHandle,
    MAX_RETRIES, RETRY_DELAY_MINUTES,
};
use crate::cloud_backup::clock::{Clock, STARTUP_DELAY_SECONDS};
use crate::cloud_backup::config;
use crate::cloud_backup::crypto::PASSPHRASE_REQUIRED_ERROR;
use crate::cloud_backup::errors::{
    CREDENTIAL_NOT_FOUND_ERROR, CREDENTIAL_STORE_FAILED_ERROR, RUN_INTERRUPTED_ERROR,
};
use crate::cloud_backup::remote::layout;
use crate::cloud_backup::service::{
    format_timestamp, parse_timestamp, save_status, TRIGGER_RETRY,
    TRIGGER_SCHEDULE, TRIGGER_STARTUP,
};
use crate::models::cloud_backup::CloudBackupStatus;
use crate::rag::credentials::{CredentialStore, MemoryFault};

fn fixed_now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 3, 1, 8, 0, 0).unwrap()
}

fn next_run_from_status(env: &TestEnv) -> chrono::DateTime<Utc> {
    let status = env.status().expect("调度状态应存在");
    parse_timestamp(status.next_run_at.as_deref().expect("next_run_at 应存在"))
        .expect("next_run_at 应可解析")
}

#[test]
fn pure_schedule_helpers_are_deterministic() {
    let now = fixed_now();
    let last = now - ChronoDuration::hours(3);
    assert_eq!(
        compute_next_run_at(Some(last), 60, now),
        last + ChronoDuration::minutes(60)
    );
    assert_eq!(
        compute_next_run_at(Some(last), 5, now),
        last + ChronoDuration::minutes(5)
    );
    assert_eq!(
        compute_next_run_at(Some(last), 0, now),
        last + ChronoDuration::minutes(1),
        "interval 下限为 1 分钟"
    );
    assert_eq!(
        compute_next_run_at(None, 60, now),
        now + ChronoDuration::seconds(STARTUP_DELAY_SECONDS)
    );
    assert_eq!(STARTUP_DELAY_SECONDS, 60);

    assert_eq!(MAX_RETRIES, 3);
    assert_eq!(RETRY_DELAY_MINUTES, [1, 5, 15]);
    assert_eq!(retry_delay(1), Some(ChronoDuration::minutes(1)));
    assert_eq!(retry_delay(2), Some(ChronoDuration::minutes(5)));
    assert_eq!(retry_delay(3), Some(ChronoDuration::minutes(15)));
    assert_eq!(retry_delay(0), None);
    assert_eq!(retry_delay(4), None);
    assert_eq!(retry_delay(-1), None);

    for retryable in [
        "CLOUD_LOCKED: 资源锁定",
        "CLOUD_RATE_LIMITED: 429",
        "CLOUD_TIMEOUT: 超时",
        "CLOUD_UNREACHABLE: 不可达",
        "NETWORK_UNAVAILABLE: 网络不可用",
        "UNKNOWN: request timed out while connecting",
        "UNKNOWN: dns lookup failed",
        "UNKNOWN: tls handshake error",
        "UNKNOWN: connection reset by peer",
        "UNKNOWN: connection refused",
        "UNKNOWN: temporary failure in name resolution",
    ] {
        assert!(is_retryable_error(retryable), "应可重试：{retryable}");
    }
    for non_retryable in [
        "CLOUD_AUTH_FAILED: 401",
        "CLOUD_QUOTA_EXCEEDED: 507",
        "CLOUD_PATH_INVALID: 404",
        "CLOUD_CONFLICT: 409",
        "SNAPSHOT_CORRUPTED: 损坏",
        "ENCRYPTION_FAILED: 加密失败",
        "PASSPHRASE_INVALID: 口令错误",
        "PASSPHRASE_REQUIRED: 缺口令",
        "CREDENTIAL_NOT_FOUND: 缺凭据",
        "VALIDATION_FAILED: 参数错误",
        "CANCELLED: 已取消",
        "CLOUD_BACKUP_NOT_CONFIGURED: 未配置",
        "CLOUD_500: 服务端错误",
    ] {
        assert!(!is_retryable_error(non_retryable), "不应重试：{non_retryable}");
    }
}

#[test]
fn tick_respects_startup_delay_then_runs_schedule_and_skips_unchanged() {
    let t0 = fixed_now();
    let env = TestEnv::folder_with_now(t0);
    tick(&env.service, TRIGGER_STARTUP, true).expect("首次调度检查失败");
    let status = env.status().expect("应写入下次运行时间");
    assert_eq!(
        status.next_run_at.as_deref(),
        Some(format_timestamp(t0 + ChronoDuration::seconds(60)).as_str())
    );
    assert_eq!(status.last_success_at, None);
    assert!(env.runs().is_empty(), "启动延迟内不应执行备份");
    let status_event = env.last_status_event();
    assert!(status_event.enabled);
    assert_eq!(status_event.credential_state, "ok");
    assert_eq!(status_event.message, "下次自动备份时间已更新");

    env.clock.set(t0 + ChronoDuration::seconds(30));
    tick(&env.service, TRIGGER_STARTUP, true).expect("未到期检查失败");
    assert!(env.runs().is_empty(), "未到期不应执行备份");

    env.clock.set(t0 + ChronoDuration::seconds(60));
    tick(&env.service, TRIGGER_STARTUP, true).expect("到期启动检查失败");
    let runs = env.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].trigger, TRIGGER_STARTUP);
    assert_eq!(runs[0].status, "succeeded");
    let first_success = env.status().unwrap().last_success_at.clone();
    assert!(first_success.is_some());
    let first_next = next_run_from_status(&env);
    assert_eq!(
        first_next,
        t0 + ChronoDuration::seconds(60) + ChronoDuration::minutes(60)
    );
    let snapshot_keys = env
        .memory
        .keys_with_prefix(&format!(
            "{}/devices",
            "kgn-test"
        ))
        .into_iter()
        .filter(|key| key.ends_with(".db.age"))
        .count();
    assert_eq!(snapshot_keys, 1);

    // 未到期时调度检查不应执行
    env.clock.set(first_next - ChronoDuration::minutes(1));
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("未到期检查失败");
    assert_eq!(env.runs().len(), 1);

    // 到期但内容未变化：跳过
    env.clock.set(first_next);
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("到期调度检查失败");
    let runs = env.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].trigger, TRIGGER_SCHEDULE);
    assert_eq!(runs[0].status, "skipped");
    let status = env.status().unwrap();
    assert_eq!(status.last_success_at, first_success, "跳过不改变最近成功时间");
    let second_next = next_run_from_status(&env);
    assert_eq!(second_next, first_next + ChronoDuration::minutes(60));
    let snapshot_count = env
        .memory
        .keys_with_prefix("kgn-test/devices")
        .into_iter()
        .filter(|key| key.ends_with(".db.age"))
        .count();
    assert_eq!(snapshot_count, 1, "跳过不应新增远端快照");

    // 修改数据后到期：成功备份
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n-sched', 'kp1', '新笔记', '内容', '2026-03-01T00:00:00Z', '2026-03-01T00:00:00Z')",
            [],
        )
        .expect("写入笔记失败");
    }
    env.clock.set(second_next);
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("第三次调度检查失败");
    let runs = env.runs();
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0].trigger, TRIGGER_SCHEDULE);
    assert_eq!(runs[0].status, "succeeded");
    let snapshot_count = env
        .memory
        .keys_with_prefix("kgn-test/devices")
        .into_iter()
        .filter(|key| key.ends_with(".db.age"))
        .count();
    assert_eq!(snapshot_count, 2);
    assert_eq!(env.status().unwrap().retry_count, 0);
}

#[test]
fn tick_retries_retryable_failures_with_backoff_then_resets_after_success() {
    let t0 = fixed_now();
    let env = TestEnv::folder_with_now(t0);
    tick(&env.service, TRIGGER_STARTUP, true).expect("首次调度检查失败");

    // 第 1 次失败（schedule）：重试计数 1，下次 +1 分钟
    env.clock.set(next_run_from_status(&env));
    env.memory.fail_next_write_containing(".db.age");
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("第 1 次失败调度应吸收错误");
    let status = env.status().unwrap();
    let runs = env.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, "failed");
    assert_eq!(runs[0].trigger, TRIGGER_SCHEDULE);
    assert_eq!(status.retry_count, 1);
    assert_eq!(
        parse_timestamp(status.next_run_at.as_deref().unwrap()).unwrap(),
        env.clock.now() + ChronoDuration::minutes(1)
    );
    assert!(status.last_success_at.is_none());
    assert!(status.last_error.as_deref().unwrap().starts_with("CLOUD_LOCKED:"));

    // 第 2 次失败（retry）：重试计数 2，下次 +5 分钟
    env.clock.set(next_run_from_status(&env));
    env.memory.fail_next_write_containing(".db.age");
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("第 2 次失败调度应吸收错误");
    let status = env.status().unwrap();
    assert_eq!(env.runs()[0].trigger, TRIGGER_RETRY);
    assert_eq!(status.retry_count, 2);
    assert_eq!(
        parse_timestamp(status.next_run_at.as_deref().unwrap()).unwrap(),
        env.clock.now() + ChronoDuration::minutes(5)
    );

    // 第 3 次失败（retry）：重试计数 3，下次 +15 分钟
    env.clock.set(next_run_from_status(&env));
    env.memory.fail_next_write_containing(".db.age");
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("第 3 次失败调度应吸收错误");
    let status = env.status().unwrap();
    assert_eq!(env.runs()[0].trigger, TRIGGER_RETRY);
    assert_eq!(status.retry_count, 3);
    assert_eq!(
        parse_timestamp(status.next_run_at.as_deref().unwrap()).unwrap(),
        env.clock.now() + ChronoDuration::minutes(15)
    );

    // 第 4 次失败：重试耗尽，计数重置为 0，下次回到正常间隔
    env.clock.set(next_run_from_status(&env));
    env.memory.fail_next_write_containing(".db.age");
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("第 4 次失败调度应吸收错误");
    let status = env.status().unwrap();
    assert_eq!(env.runs()[0].trigger, TRIGGER_RETRY);
    assert_eq!(env.runs()[0].status, "failed");
    assert_eq!(status.retry_count, 0, "重试耗尽后应重置计数");
    assert_eq!(
        parse_timestamp(status.next_run_at.as_deref().unwrap()).unwrap(),
        env.clock.now() + ChronoDuration::minutes(60),
        "重试耗尽后按正常间隔安排"
    );

    // 下一次成功：重试计数归零并恢复 schedule 触发
    env.clock.set(next_run_from_status(&env));
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("恢复后调度检查失败");
    let runs = env.runs();
    assert_eq!(runs.len(), 5);
    assert_eq!(runs[0].status, "succeeded");
    assert_eq!(runs[0].trigger, TRIGGER_SCHEDULE);
    let status = env.status().unwrap();
    assert_eq!(status.retry_count, 0);
    assert!(status.last_success_at.is_some());
    assert_eq!(status.last_error, None);
    assert_eq!(
        parse_timestamp(status.next_run_at.as_deref().unwrap()).unwrap(),
        parse_timestamp(status.last_success_at.as_deref().unwrap()).unwrap()
            + ChronoDuration::minutes(60)
    );
}

#[test]
fn manual_retryable_failure_on_disabled_config_does_not_schedule_or_wait() {
    let t0 = fixed_now();
    let env = TestEnv::folder_with_now(t0);
    {
        let conn = env.open_db();
        config::set_config_enabled(&conn, &env.config_id, false).expect("暂停配置失败");
    }
    env.memory.fail_next_write_containing(".db.age");
    let started = Instant::now();
    let error = env
        .service
        .run_backup_blocking(&env.config_id, "manual", false, None)
        .expect_err("模拟锁定应失败");
    assert!(error.starts_with("CLOUD_LOCKED:"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "手动备份失败不应等待退避时间"
    );
    let status = env.status().unwrap();
    assert_eq!(status.retry_count, 1);
    assert_eq!(status.next_run_at, None, "禁用配置不应安排自动重试");
    assert_eq!(env.runs().len(), 1);

    env.clock.advance(ChronoDuration::days(1));
    tick(&env.service, TRIGGER_SCHEDULE, true).expect("禁用配置调度检查失败");
    assert_eq!(env.runs().len(), 1, "禁用配置不应被调度执行");
}

#[test]
fn tick_pauses_config_when_passphrase_or_password_missing() {
    let t0 = fixed_now();
    let env = TestEnv::folder_with_now(t0);
    let config = env.config();
    let passphrase_ref = config.passphrase_ref.clone().expect("应有口令引用");
    env.store
        .delete_secret(&passphrase_ref)
        .expect("删除口令失败");
    tick(&env.service, TRIGGER_STARTUP, true).expect("凭据缺失检查应成功");
    assert!(!env.config().enabled, "缺口令应暂停自动备份");
    let status = env.status().expect("应写入状态");
    assert_eq!(status.next_run_at, None);
    assert_eq!(status.last_error.as_deref(), Some(PASSPHRASE_REQUIRED_ERROR));
    let event = env.last_status_event();
    assert!(!event.enabled);
    assert_eq!(event.credential_state, "passphrase_missing");
    assert_eq!(event.next_run_at, None);
    assert_eq!(event.message, "缺少加密口令，已暂停自动备份，请前往设置重新填写");
    assert!(env.runs().is_empty());
    assert!(env.memory.file_keys().is_empty());
    drop(env);

    let env = TestEnv::webdav_with_now(t0);
    let password_ref = env.config().password_ref.clone().expect("应有密码引用");
    env.store
        .delete_secret(&password_ref)
        .expect("删除密码失败");
    tick(&env.service, TRIGGER_STARTUP, true).expect("凭据缺失检查应成功");
    assert!(!env.config().enabled, "缺密码应暂停自动备份");
    let status = env.status().expect("应写入状态");
    assert_eq!(status.next_run_at, None);
    assert_eq!(status.last_error.as_deref(), Some(CREDENTIAL_NOT_FOUND_ERROR));
    let event = env.last_status_event();
    assert!(!event.enabled);
    assert_eq!(event.credential_state, "password_missing");
    assert_eq!(event.message, "缺少云端备份密码，已暂停自动备份，请前往设置重新填写");
    assert!(env.runs().is_empty());
}

#[test]
fn startup_recovery_handles_interrupted_runs_temp_files_remote_tmp_and_next_run() {
    let now = fixed_now();
    let env = TestEnv::folder_with_now(now);
    let config = env.config();
    let device_id = config::read_device_id(&env.open_db())
        .unwrap()
        .expect("设备 ID 应存在");
    let last_success = now - ChronoDuration::hours(2);
    {
        let conn = env.open_db();
        conn.execute(
            "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
             VALUES ('interrupted', ?1, 'schedule', 'running', ?2)",
            rusqlite::params![env.config_id, format_timestamp(now - ChronoDuration::minutes(5))],
        )
        .expect("写入中断运行记录失败");
        save_status(
            &conn,
            &CloudBackupStatus {
                config_id: env.config_id.clone(),
                last_attempt_at: Some(format_timestamp(now - ChronoDuration::minutes(5))),
                last_success_at: Some(format_timestamp(last_success)),
                last_fingerprint: Some("fp-before".to_string()),
                last_error: Some("旧错误".to_string()),
                next_run_at: Some(format_timestamp(now - ChronoDuration::minutes(1))),
                retry_count: 1,
                updated_at: format_timestamp(last_success),
            },
        )
        .expect("写入旧状态失败");
    }
    let work_root = env.cache_dir.join("cloud-backup");
    fs::create_dir_all(work_root.join("tmp-abc")).unwrap();
    fs::create_dir_all(work_root.join("crypto-def")).unwrap();
    fs::create_dir_all(work_root.join("restore-ghi")).unwrap();
    fs::create_dir_all(work_root.join("other")).unwrap();
    fs::write(work_root.join("other").join("keep.txt"), b"keep").unwrap();
    let prefix = layout::device_prefix(&config.remote_path, &device_id).unwrap();
    let old_tmp = format!("{prefix}/snapshots/old.db.age.tmp");
    let recent_tmp = format!("{prefix}/snapshots/recent.db.age.tmp");
    let normal_file = format!("{prefix}/snapshots/keep.txt");
    env.memory
        .insert_file(&old_tmp, b"old", now - ChronoDuration::hours(25))
        .unwrap();
    env.memory
        .insert_file(&recent_tmp, b"recent", now - ChronoDuration::hours(1))
        .unwrap();
    env.memory
        .insert_file(&normal_file, b"normal", now - ChronoDuration::hours(48))
        .unwrap();

    startup_recovery(&env.service).expect("启动恢复失败");

    let runs = env.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id, "interrupted");
    assert_eq!(runs[0].status, "failed");
    assert_eq!(runs[0].error.as_deref(), Some(RUN_INTERRUPTED_ERROR));
    assert_eq!(runs[0].finished_at.as_deref(), Some(format_timestamp(now).as_str()));
    assert_eq!(runs[0].duration_ms, Some(5 * 60 * 1000));
    assert_eq!(runs[0].snapshot_id, None);
    assert!(!runs[0].error.as_deref().unwrap().contains("口令"));
    assert!(!work_root.join("tmp-abc").exists());
    assert!(!work_root.join("crypto-def").exists());
    assert!(!work_root.join("restore-ghi").exists());
    assert!(work_root.join("other").join("keep.txt").exists());
    assert!(!env.memory.has_file(&old_tmp), "超过 24 小时的孤立 tmp 应删除");
    assert!(env.memory.has_file(&recent_tmp), "24 小时内 tmp 不应删除");
    assert!(env.memory.has_file(&normal_file), "正常文件不应删除");

    let status = env.status().unwrap();
    assert_eq!(status.last_success_at.as_deref(), Some(format_timestamp(last_success).as_str()));
    assert_eq!(status.last_fingerprint.as_deref(), Some("fp-before"));
    assert_eq!(status.last_error.as_deref(), Some("旧错误"));
    assert_eq!(status.retry_count, 1);
    assert_eq!(
        status.next_run_at.as_deref(),
        Some(format_timestamp(last_success + ChronoDuration::minutes(config.interval_minutes)).as_str())
    );
    let event = env.last_status_event();
    assert!(event.enabled);
    assert_eq!(event.credential_state, "ok");
    assert_eq!(event.next_run_at, status.next_run_at);
    assert_eq!(event.message, "下次自动备份时间已更新");
    assert!(env.sink.finished_events().is_empty(), "启动恢复不应启动备份");
    assert!(!env.service.is_busy());
}

#[test]
fn startup_recovery_pauses_enabled_configs_with_missing_or_unavailable_credentials() {
    let now = fixed_now();
    // 缺口令
    let env = TestEnv::folder_with_now(now);
    let passphrase_ref = env.config().passphrase_ref.clone().unwrap();
    env.store.delete_secret(&passphrase_ref).unwrap();
    startup_recovery(&env.service).expect("启动恢复失败");
    assert!(!env.config().enabled);
    let status = env.status().expect("应写入状态");
    assert_eq!(status.last_error.as_deref(), Some(PASSPHRASE_REQUIRED_ERROR));
    assert_eq!(status.next_run_at, None);
    let event = env.last_status_event();
    assert!(!event.enabled);
    assert_eq!(event.credential_state, "passphrase_missing");
    assert_eq!(event.next_run_at, None);
    assert_eq!(event.message, "缺少加密口令，已暂停自动备份，请前往设置重新填写");
    assert!(env.runs().is_empty());
    drop(env);

    // 缺 WebDAV 密码
    let env = TestEnv::webdav_with_now(now);
    let password_ref = env.config().password_ref.clone().unwrap();
    env.store.delete_secret(&password_ref).unwrap();
    startup_recovery(&env.service).expect("启动恢复失败");
    assert!(!env.config().enabled);
    let status = env.status().expect("应写入状态");
    assert_eq!(status.last_error.as_deref(), Some(CREDENTIAL_NOT_FOUND_ERROR));
    assert_eq!(status.next_run_at, None);
    let event = env.last_status_event();
    assert!(!event.enabled);
    assert_eq!(event.credential_state, "password_missing");
    assert_eq!(event.message, "缺少云端备份密码，已暂停自动备份，请前往设置重新填写");
    drop(env);

    // 系统凭据库故障
    let env = TestEnv::folder_with_now(now);
    env.store.inject_fault(MemoryFault::Exists);
    startup_recovery(&env.service).expect("启动恢复失败");
    assert!(!env.config().enabled);
    let status = env.status().expect("应写入状态");
    assert_eq!(status.last_error.as_deref(), Some(CREDENTIAL_STORE_FAILED_ERROR));
    assert_eq!(status.next_run_at, None);
    let event = env.last_status_event();
    assert!(!event.enabled);
    assert_eq!(event.credential_state, "password_missing");
    assert_eq!(
        event.message,
        "系统凭据库不可用，已暂停自动备份，请检查系统凭据服务"
    );
    drop(env);

    // 已禁用配置：清理陈旧的 next_run_at，但保持禁用且不启动
    let env = TestEnv::folder_with_now(now);
    {
        let conn = env.open_db();
        config::set_config_enabled(&conn, &env.config_id, false).unwrap();
        save_status(
            &conn,
            &CloudBackupStatus {
                config_id: env.config_id.clone(),
                last_attempt_at: None,
                last_success_at: None,
                last_fingerprint: None,
                last_error: None,
                next_run_at: Some(format_timestamp(now + ChronoDuration::minutes(5))),
                retry_count: 0,
                updated_at: format_timestamp(now),
            },
        )
        .unwrap();
    }
    startup_recovery(&env.service).expect("启动恢复失败");
    assert!(!env.config().enabled);
    assert_eq!(env.status().unwrap().next_run_at, None);
    assert!(env.runs().is_empty());
}

#[test]
fn state_survives_application_restart_and_does_not_auto_start_backup() {
    let t0 = fixed_now();
    let env = TestEnv::folder_with_now(t0);
    tick(&env.service, TRIGGER_STARTUP, true).expect("首次调度失败");
    env.clock.set(next_run_from_status(&env));
    tick(&env.service, TRIGGER_STARTUP, true).expect("首次备份失败");
    let baseline_runs = env.runs();
    assert_eq!(baseline_runs.len(), 1);
    assert_eq!(baseline_runs[0].status, "succeeded");
    let baseline_status = env.status().unwrap();
    let baseline_next = baseline_status.next_run_at.clone();

    // 模拟应用重启：同一 DB / 缓存目录构造新的服务实例与事件接收器
    let restarted_sink = std::sync::Arc::new(
        crate::cloud_backup::service::RecordingCloudBackupEventSink::new(),
    );
    let restarted_clock = std::sync::Arc::new(crate::cloud_backup::clock::MockClock::new(
        t0 + ChronoDuration::seconds(60),
    ));
    let restarted = env.build_service_with_events_and_clock(restarted_sink.clone(), restarted_clock);
    startup_recovery(&restarted).expect("重启恢复失败");
    let after_runs = env.runs();
    assert_eq!(after_runs.len(), 1, "重启恢复不应自动开始备份");
    assert_eq!(after_runs[0].id, baseline_runs[0].id);
    assert_eq!(after_runs[0].status, "succeeded");
    let after_status = env.status().unwrap();
    let expected_next = format_timestamp(
        parse_timestamp(after_status.last_success_at.as_deref().unwrap()).unwrap()
            + ChronoDuration::minutes(60),
    );
    assert_eq!(after_status.next_run_at.as_deref(), Some(expected_next.as_str()));
    assert_eq!(baseline_next.as_deref(), Some(expected_next.as_str()));
    let events = restarted_sink.status_events();
    assert_eq!(events.len(), 1);
    assert!(events[0].enabled);
    assert_eq!(events[0].credential_state, "ok");
    assert_eq!(events[0].message, "下次自动备份时间已更新");
    assert!(restarted_sink.finished_events().is_empty());
    assert!(!restarted.is_busy());
}

#[test]
fn scheduler_handle_stops_promptly_without_starting_backup() {
    let t0 = fixed_now();
    let env = TestEnv::folder_with_now(t0);
    let started = Instant::now();
    let handle = SchedulerHandle::spawn(env.service.clone());
    handle.stop();
    drop(handle);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "调度线程应可快速停止，不应等待真实 60 秒"
    );
    assert!(env.runs().is_empty(), "启动延迟内不应自动执行备份");
    assert!(!env.service.is_busy());
}

#[test]
fn tick_recomputes_missing_next_run_and_supports_startup_trigger() {
    let t0 = fixed_now();
    let env = TestEnv::folder_with_now(t0);
    // 手动清除 last_success 并写入一个未来/缺失 next_run_at 的场景
    {
        let conn = env.open_db();
        save_status(
            &conn,
            &CloudBackupStatus {
                config_id: env.config_id.clone(),
                last_attempt_at: None,
                last_success_at: None,
                last_fingerprint: None,
                last_error: None,
                next_run_at: None,
                retry_count: 0,
                updated_at: format_timestamp(t0),
            },
        )
        .unwrap();
    }
    tick(&env.service, TRIGGER_STARTUP, true).expect("补算下次时间失败");
    assert_eq!(
        env.status().unwrap().next_run_at.as_deref(),
        Some(format_timestamp(t0 + ChronoDuration::seconds(60)).as_str())
    );
    assert!(env.runs().is_empty());
    assert_eq!(
        env.last_status_event().message,
        "下次自动备份时间已更新"
    );
}
