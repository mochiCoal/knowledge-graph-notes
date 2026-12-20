//! T13 性能基准（默认忽略，使用 `cargo test --release review_perf -- --ignored --nocapture` 运行）。
//!
//! 固定数据规模：50,000 张 active 卡片与 1,000,000 条复习日志，测量队列、概览、统计、
//! 评分提交与典型笔记同步耗时，并与设计 §8.3 目标比较。

use std::time::Instant;

use chrono::{DateTime, Days, Duration, FixedOffset, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, params};
use tempfile::TempDir;
use uuid::Uuid;

use crate::commands::note::save_note_with_hooks;
use crate::commands::review::{
    get_review_overview_at, get_review_queue_at, get_review_stats_at, submit_review_at,
};
use crate::db::{open_connection, run_migrations};
use crate::models::review::SubmitReviewInput;
use crate::review::scheduler::TimeZoneSpec;

const CARD_COUNT: usize = 50_000;
const LOG_COUNT: usize = 1_000_000;
const NOTE_COUNT: i64 = 500;
const LOG_DAYS: i64 = 365;
const QUEUE_TARGET_MS: f64 = 100.0;
const OVERVIEW_TARGET_MS: f64 = 200.0;
const SUBMIT_TARGET_MS: f64 = 50.0;
const NOTE_SYNC_TARGET_MS: f64 = 20.0;

struct Timings {
    min_ms: f64,
    avg_ms: f64,
    max_ms: f64,
}

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 20, 4, 0, 0).unwrap()
}

fn fixed_tz() -> TimeZoneSpec {
    TimeZoneSpec::Fixed(FixedOffset::east_opt(8 * 3600).unwrap())
}

fn seed_database(conn: &mut Connection) {
    let now = fixed_now();
    let now_text = now.to_rfc3339();
    let today = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();

    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('course-perf', '性能基准课程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp-perf', 'course-perf', NULL, '性能基准知识点', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("初始化基础数据失败");

    let tx = conn.transaction().expect("开启种子事务失败");
    {
        let mut note_stmt = tx
            .prepare(
                "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
                 VALUES (?1, 'kp-perf', ?2, '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .expect("准备笔记插入语句失败");
        for index in 0..NOTE_COUNT {
            note_stmt
                .execute(params![format!("note-perf-{index}"), format!("笔记 {index}")])
                .expect("插入基准笔记失败");
        }
    }

    {
        let mut card_stmt = tx
            .prepare(
                "INSERT INTO review_cards
                    (id, note_id, kind, cloze_index, block_index, heading_path,
                     front_md, back_md, content_hash, front_hash, status, orphaned_at,
                     created_at, updated_at)
                 VALUES (?1, ?2, 'basic', 0, ?3, '章节',
                         ?4, ?5, ?6, ?7, 'active', NULL,
                         '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .expect("准备卡片插入语句失败");
        let mut state_stmt = tx
            .prepare(
                "INSERT INTO review_states
                    (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
                     difficulty, interval_days, reps, lapses, model_version, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'fsrs-7', '2026-01-01T00:00:00Z')",
            )
            .expect("准备状态插入语句失败");

        for index in 0..CARD_COUNT {
            let card_id = format!("card-{index}");
            let note_index = index as i64 / 100;
            let block_index = index as i64 % 100;
            let phase = if index < 10_000 {
                "new"
            } else if index < 15_000 {
                "learning"
            } else if index < 20_000 {
                "relearning"
            } else {
                "review"
            };

            let due_at = match phase {
                "new" => None,
                "learning" | "relearning" => {
                    Some(now - Duration::minutes(((index % 120) + 1) as i64))
                }
                _ => {
                    if index % 3 == 0 {
                        Some(now - Duration::hours(((index % 72) + 1) as i64))
                    } else {
                        Some(now + Duration::hours(((index % 240) + 1) as i64))
                    }
                }
            };

            let front = format!("问题 {index}");
            let back = format!("答案 {index}");
            card_stmt
                .execute(params![
                    card_id,
                    format!("note-perf-{note_index}"),
                    block_index,
                    front,
                    back,
                    format!("content-hash-{index}"),
                    format!("front-hash-{index}"),
                ])
                .expect("插入基准卡片失败");

            let due_text = due_at.map(|value| value.to_rfc3339());
            let is_new = phase == "new";
            state_stmt
                .execute(params![
                    card_id,
                    phase,
                    due_text,
                    if is_new {
                        None
                    } else {
                        Some((due_at.unwrap() - Duration::hours(1)).to_rfc3339())
                    },
                    if is_new { None } else { Some(3.0_f64) },
                    if is_new { None } else { Some(4.0_f64) },
                    if is_new { None } else { Some(5.0_f64) },
                    if is_new { 0.0_f64 } else { 1.0_f64 },
                    if is_new { 0_i64 } else { 1_i64 },
                    if is_new { 0_i64 } else { 0_i64 },
                ])
                .expect("插入基准状态失败");
        }
    }

    {
        let mut log_stmt = tx
            .prepare(
                "INSERT INTO review_logs
                    (id, card_id, request_id, session_id, rating, phase_before, phase_after,
                     reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                     state_before, state_after, model_version, parameters_hash)
                 VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7, ?8, 0.0, 1.0, NULL,
                         NULL, '{}', 'fsrs-7', 'hash')",
            )
            .expect("准备日志插入语句失败");
        for index in 0..LOG_COUNT {
            let card_id = format!("card-{}", index % CARD_COUNT);
            let day_offset = (index as i64) % LOG_DAYS;
            let day_key = today
                .checked_sub_days(Days::new(day_offset as u64))
                .unwrap()
                .format("%Y-%m-%d")
                .to_string();
            let reviewed_at = (now
                - Duration::days(day_offset)
                - Duration::seconds((index % 86_400) as i64))
            .to_rfc3339();
            let phase_before = match index % 10 {
                0 | 1 => "new",
                2 => "learning",
                3 => "relearning",
                _ => "review",
            };
            let phase_after = match phase_before {
                "new" | "learning" => "learning",
                "relearning" => "relearning",
                _ => "review",
            };
            let rating = (index % 4 + 1) as i64;
            log_stmt
                .execute(params![
                    format!("log-{index}"),
                    card_id,
                    format!("req-{index}"),
                    rating,
                    phase_before,
                    phase_after,
                    reviewed_at,
                    day_key,
                ])
                .expect("插入基准日志失败");
        }
    }

    tx.commit().expect("提交种子事务失败");

    let counts: (i64, i64, i64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM review_cards WHERE status = 'active'),
                    (SELECT COUNT(*) FROM review_logs),
                    (SELECT COUNT(*) FROM review_states)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("统计基准数据失败");
    assert_eq!(counts, (CARD_COUNT as i64, LOG_COUNT as i64, CARD_COUNT as i64));
    println!(
        "[perf] seed ready: active_cards={} logs={} now={now_text}",
        counts.0, counts.1
    );
}

fn measure<F>(label: &str, iterations: usize, mut operation: F) -> Timings
where
    F: FnMut(),
{
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let start = Instant::now();
        operation();
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let min_ms = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let max_ms = samples.iter().copied().fold(0.0_f64, f64::max);
    let avg_ms = samples.iter().sum::<f64>() / samples.len() as f64;
    println!(
        "[perf] {label}: min={min_ms:.2}ms avg={avg_ms:.2}ms max={max_ms:.2}ms (n={iterations})"
    );
    Timings {
        min_ms,
        avg_ms,
        max_ms,
    }
}

fn assert_target(label: &str, timings: &Timings, target_ms: f64) {
    let status = if timings.avg_ms < target_ms {
        "PASS"
    } else {
        "FAIL"
    };
    println!(
        "[perf] {label}: avg={:.2}ms target<{:.0}ms -> {status}",
        timings.avg_ms, target_ms
    );
    assert!(
        timings.avg_ms < target_ms,
        "{label} 平均耗时 {:.2}ms 超过目标 {:.0}ms（min {:.2}ms, max {:.2}ms）",
        timings.avg_ms,
        target_ms,
        timings.min_ms,
        timings.max_ms
    );
}

#[test]
#[ignore = "T13 性能基准：cargo test --release review_perf -- --ignored --nocapture"]
fn review_perf_benchmark_50k_cards_1m_logs() {
    let seed_start = Instant::now();
    let temp_dir = TempDir::new().expect("创建临时目录失败");
    let db_path = temp_dir.path().join("perf.db");
    let mut conn = open_connection(&db_path).expect("打开基准数据库失败");
    run_migrations(&conn).expect("执行迁移失败");
    seed_database(&mut conn);
    println!(
        "[perf] seed_database elapsed: {:.2}s",
        seed_start.elapsed().as_secs_f64()
    );

    let now = fixed_now();
    let tz = fixed_tz();

    // 预热查询并校验数据规模
    let queue_warm = get_review_queue_at(&conn, Some(50), now, tz).expect("预热队列失败");
    assert_eq!(queue_warm.items.len(), 50);
    let overview_warm = get_review_overview_at(&conn, now, tz).expect("预热概览失败");
    assert_eq!(overview_warm.totals.active_cards, CARD_COUNT as i64);
    assert_eq!(overview_warm.today.due_learning, 10_000);
    assert_eq!(overview_warm.today.due_review, 10_000);
    assert_eq!(overview_warm.streak_days, LOG_DAYS);
    assert!(overview_warm.next_due_at.is_some());

    let stats30_warm = get_review_stats_at(&conn, Some(30), now, tz).expect("预热统计失败");
    assert_eq!(stats30_warm.daily.len(), 30);
    assert_eq!(stats30_warm.forecast.len(), 7);
    assert_eq!(stats30_warm.phase_counts.new, 10_000);
    assert_eq!(stats30_warm.phase_counts.learning, 5_000);
    assert_eq!(stats30_warm.phase_counts.relearning, 5_000);
    assert_eq!(stats30_warm.phase_counts.review, 30_000);

    let queue_timings = measure("get_review_queue(limit=50)", 30, || {
        let result = get_review_queue_at(&conn, Some(50), now, tz).expect("队列查询失败");
        assert_eq!(result.items.len(), 50);
    });
    let overview_timings = measure("get_review_overview", 15, || {
        let result = get_review_overview_at(&conn, now, tz).expect("概览查询失败");
        assert_eq!(result.totals.active_cards, CARD_COUNT as i64);
    });
    let stats30_timings = measure("get_review_stats(days=30)", 10, || {
        let result = get_review_stats_at(&conn, Some(30), now, tz).expect("统计查询失败");
        assert_eq!(result.daily.len(), 30);
    });
    let stats365_timings = measure("get_review_stats(days=365)", 5, || {
        let result = get_review_stats_at(&conn, Some(365), now, tz).expect("年度统计查询失败");
        assert_eq!(result.daily.len(), 365);
    });

    let warm_input = SubmitReviewInput {
        card_id: "card-500".to_string(),
        rating: 3,
        request_id: Uuid::new_v4().to_string(),
        session_id: Some("perf-session".to_string()),
        duration_ms: Some(1200),
    };
    submit_review_at(&conn, &warm_input, now, tz).expect("预热提交失败");

    let mut submit_card_index = 501_usize;
    let submit_timings = measure("submit_review", 10, || {
        let input = SubmitReviewInput {
            card_id: format!("card-{submit_card_index}"),
            rating: 3,
            request_id: Uuid::new_v4().to_string(),
            session_id: Some("perf-session".to_string()),
            duration_ms: Some(1200),
        };
        submit_card_index += 1;
        let result = submit_review_at(&conn, &input, now, tz).expect("提交评分失败");
        assert!(!result.already_applied);
    });

    let sync_content = |revision: usize| {
        format!(
            "# 性能同步\n\n问题一（第 {revision} 版） :: 答案一 #card\n\n问题二 :: 答案二 #card\n\n问题三 :: 答案三 #card\n"
        )
    };
    let created_note = save_note_with_hooks(
        &conn,
        None,
        "kp-perf".to_string(),
        "性能同步笔记".to_string(),
        sync_content(0),
        None,
    )
    .expect("创建同步基准笔记失败");
    let sync_note_id = created_note.id.clone();
    let mut sync_revision = 1_usize;
    let note_sync_timings = measure("save_note_with_hooks(sync)", 20, || {
        let saved = save_note_with_hooks(
            &conn,
            Some(sync_note_id.clone()),
            "kp-perf".to_string(),
            "性能同步笔记".to_string(),
            sync_content(sync_revision),
            None,
        )
        .expect("保存性能笔记失败");
        assert_eq!(saved.id, sync_note_id);
        sync_revision += 1;
    });

    assert_target("get_review_queue", &queue_timings, QUEUE_TARGET_MS);
    assert_target("get_review_overview", &overview_timings, OVERVIEW_TARGET_MS);
    assert_target("submit_review", &submit_timings, SUBMIT_TARGET_MS);
    assert_target("note_sync", &note_sync_timings, NOTE_SYNC_TARGET_MS);
    println!(
        "[perf] stats summary: days=30 avg={:.2}ms max={:.2}ms; days=365 avg={:.2}ms max={:.2}ms",
        stats30_timings.avg_ms,
        stats30_timings.max_ms,
        stats365_timings.avg_ms,
        stats365_timings.max_ms
    );
}
