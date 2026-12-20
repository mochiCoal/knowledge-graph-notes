use chrono::{DateTime, Duration, FixedOffset, Utc};
use rusqlite::{Connection, params};

use crate::db::run_migrations;
use crate::models::review::ReviewSettingsRow;
use crate::review::queue::load_review_settings_row;
use crate::review::scheduler::TimeZoneSpec;
use crate::review::stats::{
    compute_streak_days, get_review_overview, get_review_stats, resolve_stats_days,
};

fn fixed_tz() -> TimeZoneSpec {
    TimeZoneSpec::Fixed(FixedOffset::east_opt(8 * 3600).expect("构造时区失败"))
}

fn utc(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .expect("构造测试时间失败")
        .with_timezone(&Utc)
}

fn base_conn() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    run_migrations(&conn).expect("执行迁移失败");
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp1', 'c1', NULL, '链表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('n1', 'kp1', '笔记一', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("初始化基础数据失败");
    conn
}

fn default_settings(conn: &Connection) -> ReviewSettingsRow {
    load_review_settings_row(conn).expect("读取默认设置失败")
}

fn insert_card_with_state(
    conn: &Connection,
    id: &str,
    block_index: i64,
    phase: &str,
    due_at: Option<DateTime<Utc>>,
    status: &str,
) {
    conn.execute(
        "INSERT INTO review_cards
            (id, note_id, kind, cloze_index, block_index, heading_path,
             front_md, back_md, content_hash, front_hash, status, orphaned_at,
             created_at, updated_at)
         VALUES (?1, 'n1', 'basic', 0, ?2, '', ?3, '背面', ?4, ?5, ?6, ?7,
                 '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
        params![
            id,
            block_index,
            format!("正面-{id}"),
            format!("ch-{id}"),
            format!("fh-{id}"),
            status,
            (status == "orphaned").then_some("2026-12-01T00:00:00Z"),
        ],
    )
    .expect("插入卡片失败");
    let due_text = due_at.map(|value| value.to_rfc3339());
    let (last_reviewed, stability, stability_fast, difficulty, interval_days, reps, lapses) =
        if phase == "new" {
            (None, None, None, None, 0.0, 0, 0)
        } else {
            (
                Some(
                    due_at
                        .map(|value| (value - Duration::hours(1)).to_rfc3339())
                        .unwrap_or_else(|| utc("2026-12-19T00:00:00Z").to_rfc3339()),
                ),
                Some(3.0),
                Some(4.0),
                Some(5.0),
                1.0,
                1,
                0,
            )
        };
    conn.execute(
        "INSERT INTO review_states
            (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
             difficulty, interval_days, reps, lapses, model_version, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'fsrs-7', '2026-12-01T00:00:00Z')",
        params![
            id,
            phase,
            due_text,
            last_reviewed,
            stability,
            stability_fast,
            difficulty,
            interval_days,
            reps,
            lapses
        ],
    )
    .expect("插入状态失败");
}

#[allow(clippy::too_many_arguments)]
fn insert_log(
    conn: &Connection,
    id: &str,
    card_id: &str,
    rating: i64,
    phase_before: &str,
    day_key: &str,
) {
    conn.execute(
        "INSERT INTO review_logs
            (id, card_id, request_id, session_id, rating, phase_before, phase_after,
             reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
             state_before, state_after, model_version, parameters_hash)
         VALUES (?1, ?2, ?3, NULL, ?4, ?5, 'review', ?6, ?7, 0.0, 1.0, 1000,
                 NULL, '{}', 'fsrs-7', 'hash')",
        params![
            id,
            card_id,
            format!("req-{id}"),
            rating,
            phase_before,
            format!("{day_key}T12:00:00+00:00"),
            day_key
        ],
    )
    .expect("插入日志失败");
}

#[test]
fn streak_scenarios() {
    let conn = base_conn();
    insert_card_with_state(&conn, "c1", 0, "new", None, "active");

    assert_eq!(compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"), 0);

    insert_log(&conn, "l-today", "c1", 3, "new", "2026-12-20");
    assert_eq!(compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"), 1);

    insert_log(&conn, "l-yesterday", "c1", 3, "review", "2026-12-19");
    assert_eq!(compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"), 2);

    insert_log(&conn, "l-day2", "c1", 3, "review", "2026-12-18");
    assert_eq!(compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"), 3);

    conn.execute("DELETE FROM review_logs WHERE day_key = '2026-12-19'", [])
        .expect("删除日志失败");
    assert_eq!(
        compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"),
        1,
        "两日中断后只从今日起算"
    );

    conn.execute("DELETE FROM review_logs WHERE day_key = '2026-12-20'", [])
        .expect("删除日志失败");
    assert_eq!(
        compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"),
        0,
        "今日与昨日均无日志时为 0"
    );

    insert_log(&conn, "l-yesterday-only", "c1", 3, "review", "2026-12-19");
    insert_log(&conn, "l-day2-only", "c1", 3, "review", "2026-12-18");
    assert_eq!(
        compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"),
        2,
        "今日无日志但昨日有日志时从昨日起算"
    );

    conn.execute("DELETE FROM review_logs WHERE day_key = '2026-12-19'", [])
        .expect("删除日志失败");
    assert_eq!(
        compute_streak_days(&conn, "2026-12-20").expect("计算连续天数失败"),
        0,
        "仅有前日日志且今日昨日为空时为 0"
    );
}

#[test]
fn stats_empty_data_defaults_and_forecast_shape() {
    let conn = base_conn();
    let settings = default_settings(&conn);
    let now = utc("2026-12-20T04:00:00Z");
    let stats = get_review_stats(&conn, &settings, None, now, fixed_tz()).expect("查询统计失败");

    assert_eq!(stats.days, 30);
    assert_eq!(stats.daily.len(), 30);
    assert_eq!(stats.daily.first().expect("缺少首日").day_key, "2026-11-21");
    assert_eq!(stats.daily.last().expect("缺少末日").day_key, "2026-12-20");
    assert!(stats.daily.iter().all(|day| {
        day.reviewed_total == 0
            && day.new_learned == 0
            && day.review_done == 0
            && day.learning_reviews == 0
            && day.again_count == 0
            && day.again_rate.is_none()
    }));
    let keys: Vec<&str> = stats.forecast.iter().map(|day| day.day_key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "2026-12-20",
            "2026-12-21",
            "2026-12-22",
            "2026-12-23",
            "2026-12-24",
            "2026-12-25",
            "2026-12-26",
        ]
    );
    assert!(stats.forecast.iter().all(|day| day.due_count == 0));
    assert_eq!(stats.phase_counts.new, 0);
    assert_eq!(stats.phase_counts.learning, 0);
    assert_eq!(stats.phase_counts.relearning, 0);
    assert_eq!(stats.phase_counts.review, 0);
    assert_eq!(stats.phase_counts.orphaned, 0);
}

#[test]
fn daily_stats_fill_missing_dates_and_aggregate_phase_totals() {
    let conn = base_conn();
    let settings = default_settings(&conn);
    let now = utc("2026-12-20T04:00:00Z");
    insert_card_with_state(
        &conn,
        "c1",
        0,
        "review",
        Some(now - Duration::days(1)),
        "active",
    );

    insert_log(&conn, "d-start", "c1", 3, "new", "2026-12-14");
    insert_log(&conn, "d-new", "c1", 3, "new", "2026-12-20");
    insert_log(&conn, "d-review-again", "c1", 1, "review", "2026-12-20");
    insert_log(&conn, "d-learning", "c1", 2, "learning", "2026-12-20");
    insert_log(&conn, "d-relearning-again", "c1", 1, "relearning", "2026-12-20");

    let stats =
        get_review_stats(&conn, &settings, Some(7), now, fixed_tz()).expect("查询统计失败");
    assert_eq!(stats.days, 7);
    assert_eq!(stats.daily.len(), 7);
    let keys: Vec<&str> = stats.daily.iter().map(|day| day.day_key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "2026-12-14",
            "2026-12-15",
            "2026-12-16",
            "2026-12-17",
            "2026-12-18",
            "2026-12-19",
            "2026-12-20",
        ]
    );

    let start = &stats.daily[0];
    assert_eq!(start.reviewed_total, 1);
    assert_eq!(start.new_learned, 1);
    assert_eq!(start.review_done, 0);
    assert_eq!(start.learning_reviews, 0);
    assert_eq!(start.again_count, 0);
    assert_eq!(start.again_rate, Some(0.0));

    for day in &stats.daily[1..6] {
        assert_eq!(day.reviewed_total, 0);
        assert_eq!(day.again_rate, None);
    }

    let today = stats.daily.last().expect("缺少今日");
    assert_eq!(today.reviewed_total, 4);
    assert_eq!(today.new_learned, 1);
    assert_eq!(today.review_done, 1);
    assert_eq!(today.learning_reviews, 2);
    assert_eq!(today.again_count, 2);
    assert_eq!(today.again_rate, Some(0.5));
}

#[test]
fn forecast_buckets_overdue_into_today_and_excludes_new_and_orphans() {
    let conn = base_conn();
    let settings = default_settings(&conn);
    let now = utc("2026-12-20T04:00:00Z");

    insert_card_with_state(
        &conn,
        "overdue",
        0,
        "review",
        Some(utc("2026-12-18T00:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "today",
        1,
        "review",
        Some(utc("2026-12-19T21:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "tomorrow",
        2,
        "review",
        Some(utc("2026-12-20T20:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "learning-tomorrow",
        3,
        "learning",
        Some(utc("2026-12-20T21:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "relearning-overdue",
        4,
        "relearning",
        Some(utc("2026-12-19T00:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "day6",
        5,
        "review",
        Some(utc("2026-12-25T20:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "day7",
        6,
        "review",
        Some(utc("2026-12-26T20:00:00Z")),
        "active",
    );
    insert_card_with_state(&conn, "new-card", 7, "new", None, "active");
    insert_card_with_state(
        &conn,
        "orphan",
        8,
        "review",
        Some(utc("2026-12-19T21:00:00Z")),
        "orphaned",
    );

    let stats =
        get_review_stats(&conn, &settings, Some(7), now, fixed_tz()).expect("查询统计失败");
    let counts: Vec<i64> = stats.forecast.iter().map(|day| day.due_count).collect();
    assert_eq!(counts, vec![3, 2, 0, 0, 0, 0, 1]);

    assert_eq!(stats.phase_counts.new, 1);
    assert_eq!(stats.phase_counts.learning, 1);
    assert_eq!(stats.phase_counts.relearning, 1);
    assert_eq!(stats.phase_counts.review, 5);
    assert_eq!(stats.phase_counts.orphaned, 1);

    let overview = get_review_overview(&conn, &settings, now, fixed_tz()).expect("查询概览失败");
    assert_eq!(overview.totals.active_cards, 8);
    assert_eq!(overview.totals.new_cards, 1);
    assert_eq!(overview.totals.orphaned_cards, 1);
}

#[test]
fn stats_days_boundaries_and_invalid_values() {
    let conn = base_conn();
    let settings = default_settings(&conn);
    let now = utc("2026-12-20T04:00:00Z");

    let seven =
        get_review_stats(&conn, &settings, Some(7), now, fixed_tz()).expect("7 天统计失败");
    assert_eq!(seven.days, 7);
    assert_eq!(seven.daily.len(), 7);
    assert_eq!(seven.daily.first().expect("缺少首日").day_key, "2026-12-14");

    let max =
        get_review_stats(&conn, &settings, Some(365), now, fixed_tz()).expect("365 天统计失败");
    assert_eq!(max.days, 365);
    assert_eq!(max.daily.len(), 365);
    assert_eq!(max.daily.first().expect("缺少首日").day_key, "2025-12-21");
    assert_eq!(max.daily.last().expect("缺少末日").day_key, "2026-12-20");

    for invalid in [-1_i64, 0, 6, 366, 1000] {
        let error = get_review_stats(&conn, &settings, Some(invalid), now, fixed_tz())
            .expect_err("非法 days 必须失败");
        assert!(
            error.starts_with("REVIEW_VALIDATION_FAILED:"),
            "非法 days={invalid} 错误前缀不正确：{error}"
        );
    }
    assert_eq!(resolve_stats_days(None).expect("默认 days 失败"), 30);
    assert_eq!(resolve_stats_days(Some(7)).expect("边界 7 失败"), 7);
    assert_eq!(resolve_stats_days(Some(365)).expect("边界 365 失败"), 365);
}

#[test]
fn overview_streak_and_next_due_use_injected_clock() {
    let conn = base_conn();
    let mut settings = default_settings(&conn);
    settings.day_cutoff_hour = 4;
    let now = utc("2026-12-20T04:00:00Z");
    insert_card_with_state(
        &conn,
        "future",
        0,
        "review",
        Some(utc("2026-12-21T04:00:00Z")),
        "active",
    );
    insert_card_with_state(&conn, "new-card", 1, "new", None, "active");
    insert_log(&conn, "l1", "future", 3, "new", "2026-12-19");
    insert_log(&conn, "l2", "future", 3, "review", "2026-12-20");

    let overview = get_review_overview(&conn, &settings, now, fixed_tz()).expect("查询概览失败");
    assert_eq!(overview.today.day_key, "2026-12-20");
    assert_eq!(overview.today.new_done, 0);
    assert_eq!(overview.today.review_done, 1);
    assert_eq!(overview.streak_days, 2);
    assert_eq!(
        overview.next_due_at.as_deref(),
        Some("2026-12-21T04:00:00+00:00")
    );
}
