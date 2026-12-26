use chrono::{DateTime, Duration, FixedOffset, Utc};
use rusqlite::{Connection, params};

use crate::db::run_migrations;
use crate::models::review::ReviewSettingsRow;
use crate::review::queue::{
    clamp_queue_limit, get_review_queue, get_review_queue_scoped, load_review_settings_row,
    next_due_at, today_review_counts,
};
use crate::review::scheduler::TimeZoneSpec;
use crate::review::stats::get_review_overview;
use crate::test_support::{
    FIXTURE_CARD_A_DUE, FIXTURE_CARD_B_NEW, FIXTURE_CARD_OS_NEW, FIXTURE_KP_ARRAY,
    FIXTURE_KP_LINEAR, FIXTURE_KP_LINKED, fixture_now, fixture_timezone, seed_standard_fixture,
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
        ",
    )
    .expect("初始化基础数据失败");
    conn
}

fn insert_note(conn: &Connection, id: &str, title: &str) {
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, 'kp1', ?2, '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, title],
    )
    .expect("插入笔记失败");
}

fn default_settings(conn: &Connection) -> ReviewSettingsRow {
    load_review_settings_row(conn).expect("读取默认设置失败")
}

fn insert_card(
    conn: &Connection,
    id: &str,
    note_id: &str,
    kind: &str,
    cloze_index: i64,
    block_index: i64,
    created_at: &str,
) {
    let (front, back) = if kind == "basic" {
        (format!("Q-{id}"), format!("A-{id}"))
    } else {
        (
            format!("F-{id} {}", "{{c1::[]}}"),
            format!("B-{id}"),
        )
    };
    conn.execute(
        "INSERT INTO review_cards
            (id, note_id, kind, cloze_index, block_index, heading_path,
             front_md, back_md, content_hash, front_hash, status, orphaned_at,
             created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, '章节', ?6, ?7, ?8, ?9, 'active', NULL, ?10, ?10)",
        params![
            id,
            note_id,
            kind,
            cloze_index,
            block_index,
            front,
            back,
            format!("ch-{id}"),
            format!("fh-{id}"),
            created_at
        ],
    )
    .expect("插入卡片失败");
}

fn insert_card_with_state(
    conn: &Connection,
    id: &str,
    note_id: &str,
    kind: &str,
    cloze_index: i64,
    block_index: i64,
    created_at: &str,
    phase: &str,
    due_at: Option<DateTime<Utc>>,
    status: &str,
) {
    insert_card(conn, id, note_id, kind, cloze_index, block_index, created_at);
    let orphaned_at = (status == "orphaned").then_some(created_at);
    conn.execute(
        "UPDATE review_cards SET status = ?1, orphaned_at = ?2 WHERE id = ?3",
        params![status, orphaned_at, id],
    )
    .expect("更新卡片状态失败");

    let due_text = due_at.map(|value| value.to_rfc3339());
    let (last_reviewed, stability, stability_fast, difficulty, interval_days, reps, lapses) =
        if phase == "new" {
            (None, None, None, None, 0.0, 0, 0)
        } else {
            let last = due_at
                .map(|value| (value - Duration::hours(1)).to_rfc3339())
                .unwrap_or_else(|| utc("2026-12-19T00:00:00Z").to_rfc3339());
            (
                Some(last),
                Some(3.0),
                Some(4.0),
                Some(5.0),
                1.0,
                1,
                if phase == "relearning" { 1 } else { 0 },
            )
        };
    conn.execute(
        "INSERT INTO review_states
            (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
             difficulty, interval_days, reps, lapses, model_version, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'fsrs-7', ?11)",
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
            lapses,
            created_at
        ],
    )
    .expect("插入复习状态失败");
}

#[allow(clippy::too_many_arguments)]
fn insert_log(
    conn: &Connection,
    id: &str,
    card_id: &str,
    request_id: &str,
    rating: i64,
    phase_before: &str,
    reviewed_at: DateTime<Utc>,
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
            request_id,
            rating,
            phase_before,
            reviewed_at.to_rfc3339(),
            day_key
        ],
    )
    .expect("插入复习日志失败");
}

#[test]
fn queue_assembles_priority_and_internal_order() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    insert_note(&conn, "n2", "笔记二");
    let now = utc("2026-12-20T04:00:00Z");
    let settings = default_settings(&conn);

    insert_card_with_state(
        &conn,
        "c-learn-b",
        "n1",
        "basic",
        0,
        0,
        "2026-12-01T00:00:00Z",
        "learning",
        Some(utc("2026-12-20T02:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "c-learn-a",
        "n1",
        "basic",
        0,
        1,
        "2026-12-01T00:00:01Z",
        "learning",
        Some(utc("2026-12-20T02:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "c-relearn",
        "n1",
        "cloze",
        1,
        2,
        "2026-12-01T00:00:02Z",
        "relearning",
        Some(utc("2026-12-20T01:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "r-b",
        "n1",
        "basic",
        0,
        3,
        "2026-12-01T00:00:03Z",
        "review",
        Some(utc("2026-12-20T03:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "r-a",
        "n1",
        "basic",
        0,
        4,
        "2026-12-01T00:00:04Z",
        "review",
        Some(utc("2026-12-20T03:00:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "r-now",
        "n1",
        "basic",
        0,
        5,
        "2026-12-01T00:00:05Z",
        "review",
        Some(now),
        "active",
    );
    insert_card_with_state(
        &conn,
        "l-future",
        "n1",
        "basic",
        0,
        6,
        "2026-12-01T00:00:06Z",
        "learning",
        Some(utc("2026-12-20T04:30:00Z")),
        "active",
    );
    insert_card_with_state(
        &conn,
        "orphan-future",
        "n1",
        "basic",
        0,
        7,
        "2026-12-01T00:00:07Z",
        "review",
        Some(utc("2026-12-20T04:10:00Z")),
        "orphaned",
    );
    insert_card_with_state(
        &conn,
        "orphan-due",
        "n1",
        "basic",
        0,
        8,
        "2026-12-01T00:00:08Z",
        "review",
        Some(utc("2026-12-20T01:00:00Z")),
        "orphaned",
    );

    let created = "2026-12-01T00:00:00Z";
    insert_card_with_state(&conn, "n1-b1", "n1", "basic", 0, 20, created, "new", None, "active");
    insert_card_with_state(&conn, "n1-b1-c1", "n1", "cloze", 1, 20, created, "new", None, "active");
    insert_card_with_state(&conn, "n1-b2", "n1", "basic", 0, 21, created, "new", None, "active");
    insert_card_with_state(&conn, "n2-b0", "n2", "basic", 0, 0, created, "new", None, "active");
    insert_card_with_state(
        &conn,
        "n1-later",
        "n1",
        "basic",
        0,
        10,
        "2026-12-02T00:00:00Z",
        "new",
        None,
        "active",
    );

    let result = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = result.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "c-relearn",
            "c-learn-a",
            "c-learn-b",
            "r-a",
            "r-b",
            "r-now",
            "n1-b1",
            "n1-b1-c1",
            "n1-b2",
            "n2-b0",
            "n1-later",
        ]
    );
    assert_eq!(result.counts.due_learning, 3);
    assert_eq!(result.counts.due_review, 3);
    assert_eq!(result.counts.new_available, 5);
    assert_eq!(
        result.next_due_at.as_deref(),
        Some("2026-12-20T04:30:00+00:00")
    );

    let new_item = result
        .items
        .iter()
        .find(|item| item.card_id == "n1-b1")
        .expect("缺少新卡");
    assert_eq!(new_item.phase, "new");
    assert!(new_item.is_new);
    assert_eq!(new_item.due_at, None);
    assert_eq!(new_item.note_title, "笔记一");
    assert_eq!(new_item.knowledge_point_title, "链表");
    assert_eq!(new_item.course_name, "数据结构");
    assert_eq!(new_item.note_id, "n1");
    assert_eq!(new_item.knowledge_point_id, "kp1");
    assert_eq!(new_item.course_id, "c1");
}

#[test]
fn queue_limit_truncates_items_but_counts_reflect_quota_eligible() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    let mut settings = default_settings(&conn);
    settings.daily_new_limit = 10;
    settings.daily_review_limit = 10;

    for index in 0..2 {
        insert_card_with_state(
            &conn,
            &format!("l-{index}"),
            "n1",
            "basic",
            0,
            index,
            "2026-12-01T00:00:00Z",
            "learning",
            Some(utc("2026-12-20T01:00:00Z") + Duration::seconds(index as i64)),
            "active",
        );
    }
    for index in 0..3 {
        insert_card_with_state(
            &conn,
            &format!("r-{index}"),
            "n1",
            "basic",
            0,
            10 + index,
            "2026-12-01T00:00:00Z",
            "review",
            Some(utc("2026-12-20T02:00:00Z") + Duration::seconds(index as i64)),
            "active",
        );
    }
    for index in 0..4 {
        insert_card_with_state(
            &conn,
            &format!("new-{index}"),
            "n1",
            "basic",
            0,
            20 + index,
            &format!("2026-12-01T00:00:0{}Z", index),
            "new",
            None,
            "active",
        );
    }

    let result =
        get_review_queue(&conn, &settings, Some(4), now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = result.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(ids, vec!["l-0", "l-1", "r-0", "r-1"]);
    assert_eq!(result.counts.due_learning, 2);
    assert_eq!(result.counts.due_review, 3);
    assert_eq!(result.counts.new_available, 4);

    assert_eq!(clamp_queue_limit(None), 50);
    assert_eq!(clamp_queue_limit(Some(0)), 1);
    assert_eq!(clamp_queue_limit(Some(999)), 200);

    let one = get_review_queue(&conn, &settings, Some(0), now, fixed_tz()).expect("查询队列失败");
    assert_eq!(one.items.len(), 1);
    assert_eq!(one.items[0].card_id, "l-0");
}

#[test]
fn due_at_equal_now_is_included_and_future_is_excluded() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    let settings = default_settings(&conn);

    insert_card_with_state(
        &conn,
        "l-eq",
        "n1",
        "basic",
        0,
        0,
        "2026-12-01T00:00:00Z",
        "learning",
        Some(now),
        "active",
    );
    insert_card_with_state(
        &conn,
        "r-eq",
        "n1",
        "basic",
        0,
        1,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now),
        "active",
    );
    insert_card_with_state(
        &conn,
        "l-future",
        "n1",
        "basic",
        0,
        2,
        "2026-12-01T00:00:00Z",
        "learning",
        Some(now + Duration::seconds(1)),
        "active",
    );
    insert_card_with_state(
        &conn,
        "r-future",
        "n1",
        "basic",
        0,
        3,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now + Duration::seconds(2)),
        "active",
    );

    let result = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = result.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(ids, vec!["l-eq", "r-eq"]);
    assert_eq!(result.counts.due_learning, 1);
    assert_eq!(result.counts.due_review, 1);
    assert_eq!(
        result.next_due_at.as_deref(),
        Some("2026-12-20T04:00:01+00:00")
    );
}

#[test]
fn zero_limits_hide_new_and_review_but_keep_due_learning() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    let mut settings = default_settings(&conn);
    settings.daily_new_limit = 0;
    settings.daily_review_limit = 0;

    insert_card_with_state(
        &conn,
        "l1",
        "n1",
        "basic",
        0,
        0,
        "2026-12-01T00:00:00Z",
        "learning",
        Some(now - Duration::minutes(1)),
        "active",
    );
    insert_card_with_state(
        &conn,
        "r1",
        "n1",
        "basic",
        0,
        1,
        "2026-12-01T00:00:00Z",
        "relearning",
        Some(now - Duration::minutes(2)),
        "active",
    );
    insert_card_with_state(
        &conn,
        "review1",
        "n1",
        "basic",
        0,
        2,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now - Duration::hours(1)),
        "active",
    );
    insert_card_with_state(
        &conn,
        "new1",
        "n1",
        "basic",
        0,
        3,
        "2026-12-01T00:00:00Z",
        "new",
        None,
        "active",
    );

    let result = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = result.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(ids, vec!["r1", "l1"]);
    assert_eq!(result.counts.due_learning, 2);
    assert_eq!(result.counts.due_review, 0);
    assert_eq!(result.counts.new_available, 0);

    let today = today_review_counts(&conn, &settings, now, fixed_tz()).expect("统计今日失败");
    assert_eq!(today.new_remaining, 0);
    assert_eq!(today.new_available, 0);
    assert_eq!(today.review_remaining, 0);
    assert_eq!(today.due_learning, 2);
    assert_eq!(today.due_review, 1);
}

#[test]
fn daily_limits_use_today_logs_and_ignore_learning_reviews() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    let mut settings = default_settings(&conn);
    settings.daily_new_limit = 2;
    settings.daily_review_limit = 2;

    for index in 0..5 {
        insert_card_with_state(
            &conn,
            &format!("new-{index}"),
            "n1",
            "basic",
            0,
            index,
            "2026-12-01T00:00:00Z",
            "new",
            None,
            "active",
        );
        insert_card_with_state(
            &conn,
            &format!("rev-{index}"),
            "n1",
            "cloze",
            1,
            10 + index,
            "2026-12-01T00:00:00Z",
            "review",
            Some(now - Duration::hours(1) + Duration::seconds(index as i64)),
            "active",
        );
    }
    insert_card_with_state(
        &conn,
        "learn-0",
        "n1",
        "basic",
        0,
        30,
        "2026-12-03T00:00:00Z",
        "learning",
        Some(now - Duration::minutes(5)),
        "active",
    );

    insert_log(
        &conn,
        "log-new",
        "new-0",
        "req-new",
        3,
        "new",
        now - Duration::minutes(10),
        "2026-12-20",
    );
    insert_log(
        &conn,
        "log-review",
        "rev-0",
        "req-review",
        1,
        "review",
        now - Duration::minutes(9),
        "2026-12-20",
    );
    insert_log(
        &conn,
        "log-learning",
        "learn-0",
        "req-learning",
        3,
        "learning",
        now - Duration::minutes(8),
        "2026-12-20",
    );
    insert_log(
        &conn,
        "log-relearning",
        "learn-0",
        "req-relearning",
        2,
        "relearning",
        now - Duration::minutes(7),
        "2026-12-20",
    );
    insert_log(
        &conn,
        "log-yesterday-new",
        "new-1",
        "req-yesterday-new",
        3,
        "new",
        utc("2026-12-19T12:00:00Z"),
        "2026-12-19",
    );
    insert_log(
        &conn,
        "log-yesterday-review",
        "rev-1",
        "req-yesterday-review",
        3,
        "review",
        utc("2026-12-19T12:00:00Z"),
        "2026-12-19",
    );

    let today = today_review_counts(&conn, &settings, now, fixed_tz()).expect("统计今日失败");
    assert_eq!(today.new_done, 1);
    assert_eq!(today.review_done, 1);
    assert_eq!(today.new_remaining, 1);
    assert_eq!(today.review_remaining, 1);
    assert_eq!(today.new_available, 1);
    assert_eq!(today.due_review, 5);
    assert_eq!(today.due_learning, 1);

    let result = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = result.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(ids, vec!["learn-0", "rev-0", "new-0"]);
    assert_eq!(result.counts.due_learning, 1);
    assert_eq!(result.counts.due_review, 1);
    assert_eq!(result.counts.new_available, 1);
}

#[test]
fn overdue_cards_advance_by_limit_without_compensating_quota() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    let mut settings = default_settings(&conn);
    settings.daily_review_limit = 2;

    for index in 0..3 {
        insert_card_with_state(
            &conn,
            &format!("r-{index}"),
            "n1",
            "basic",
            0,
            index,
            "2026-12-01T00:00:00Z",
            "review",
            Some(utc("2026-12-18T00:00:00Z") + Duration::minutes(index as i64)),
            "active",
        );
    }
    insert_log(
        &conn,
        "log-old-review",
        "r-0",
        "req-old-review",
        3,
        "review",
        utc("2026-12-19T12:00:00Z"),
        "2026-12-19",
    );

    let first = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = first.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(ids, vec!["r-0", "r-1"]);
    assert_eq!(first.counts.due_review, 2);

    let today = today_review_counts(&conn, &settings, now, fixed_tz()).expect("统计今日失败");
    assert_eq!(today.due_review, 3, "概览 due_review 不按额度截断");
    assert_eq!(today.review_remaining, 2, "昨日未学不补发今日额度");

    insert_log(
        &conn,
        "log-today-review",
        "r-0",
        "req-today-review",
        1,
        "review",
        now - Duration::minutes(1),
        "2026-12-20",
    );
    let second = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = second.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(ids, vec!["r-0"]);
    assert_eq!(second.counts.due_review, 1);

    let stored_due: String = conn
        .query_row(
            "SELECT due_at FROM review_states WHERE card_id = 'r-2'",
            [],
            |row| row.get(0),
        )
        .expect("读取逾期卡到期时间失败");
    assert_eq!(stored_due, "2026-12-18T00:02:00+00:00");
}

#[test]
fn cutoff_flips_today_counts_and_next_reset_at() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let mut settings = default_settings(&conn);
    settings.day_cutoff_hour = 4;
    insert_card_with_state(
        &conn,
        "new-1",
        "n1",
        "basic",
        0,
        0,
        "2026-12-01T00:00:00Z",
        "new",
        None,
        "active",
    );

    insert_log(
        &conn,
        "log-19-review",
        "new-1",
        "req-19-review",
        3,
        "review",
        utc("2026-12-19T10:00:00Z"),
        "2026-12-19",
    );
    insert_log(
        &conn,
        "log-20-new",
        "new-1",
        "req-20-new",
        3,
        "new",
        utc("2026-12-19T21:00:00Z"),
        "2026-12-20",
    );

    let before = utc("2026-12-19T19:59:00Z");
    let at = utc("2026-12-19T20:00:00Z");

    let before_counts =
        today_review_counts(&conn, &settings, before, fixed_tz()).expect("统计今日失败");
    assert_eq!(before_counts.day_key, "2026-12-19");
    assert_eq!(before_counts.new_done, 0);
    assert_eq!(before_counts.review_done, 1);
    assert_eq!(before_counts.new_available, 1);
    assert_eq!(before_counts.next_reset_at, "2026-12-19T20:00:00+00:00");

    let at_counts = today_review_counts(&conn, &settings, at, fixed_tz()).expect("统计今日失败");
    assert_eq!(at_counts.day_key, "2026-12-20");
    assert_eq!(at_counts.new_done, 1);
    assert_eq!(at_counts.review_done, 0);
    assert_eq!(at_counts.next_reset_at, "2026-12-20T20:00:00+00:00");

    let settings_limit_one = ReviewSettingsRow {
        daily_new_limit: 1,
        ..settings
    };
    let before_queue =
        get_review_queue(&conn, &settings_limit_one, None, before, fixed_tz()).expect("查询队列失败");
    let at_queue =
        get_review_queue(&conn, &settings_limit_one, None, at, fixed_tz()).expect("查询队列失败");
    assert_eq!(before_queue.counts.new_available, 1);
    assert_eq!(at_queue.counts.new_available, 0);
}

#[test]
fn next_due_at_returns_earliest_future_or_null() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    insert_card_with_state(
        &conn,
        "new-1",
        "n1",
        "basic",
        0,
        0,
        "2026-12-01T00:00:00Z",
        "new",
        None,
        "active",
    );
    insert_card_with_state(
        &conn,
        "orphan",
        "n1",
        "basic",
        0,
        1,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now + Duration::minutes(1)),
        "orphaned",
    );
    insert_card_with_state(
        &conn,
        "past",
        "n1",
        "basic",
        0,
        2,
        "2026-12-01T00:00:00Z",
        "learning",
        Some(now - Duration::minutes(1)),
        "active",
    );
    insert_card_with_state(
        &conn,
        "equal",
        "n1",
        "basic",
        0,
        3,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now),
        "active",
    );
    assert_eq!(next_due_at(&conn, now).expect("读取下次到期失败"), None);

    insert_card_with_state(
        &conn,
        "future",
        "n1",
        "basic",
        0,
        4,
        "2026-12-01T00:00:00Z",
        "relearning",
        Some(now + Duration::minutes(5)),
        "active",
    );
    assert_eq!(
        next_due_at(&conn, now).expect("读取下次到期失败").as_deref(),
        Some("2026-12-20T04:05:00+00:00")
    );
}

#[test]
fn deleting_logs_rolls_back_counts_and_queue_availability() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    let mut settings = default_settings(&conn);
    settings.daily_new_limit = 1;
    settings.daily_review_limit = 1;
    insert_card_with_state(
        &conn,
        "new-1",
        "n1",
        "basic",
        0,
        0,
        "2026-12-01T00:00:00Z",
        "new",
        None,
        "active",
    );
    insert_card_with_state(
        &conn,
        "rev-1",
        "n1",
        "basic",
        0,
        1,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now - Duration::minutes(1)),
        "active",
    );
    insert_log(
        &conn,
        "log-new",
        "new-1",
        "req-new",
        3,
        "new",
        now - Duration::minutes(2),
        "2026-12-20",
    );
    insert_log(
        &conn,
        "log-review",
        "rev-1",
        "req-review",
        3,
        "review",
        now - Duration::minutes(1),
        "2026-12-20",
    );

    let before = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    assert!(before.items.is_empty());
    assert_eq!(before.counts.new_available, 0);
    assert_eq!(before.counts.due_review, 0);

    conn.execute("DELETE FROM review_logs WHERE id = 'log-new'", [])
        .expect("删除新卡日志失败");
    let after_new =
        get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    assert_eq!(after_new.counts.new_available, 1);
    assert_eq!(after_new.items.len(), 1);
    assert_eq!(after_new.items[0].card_id, "new-1");

    conn.execute("DELETE FROM review_logs WHERE id = 'log-review'", [])
        .expect("删除复习日志失败");
    let after_both =
        get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    assert_eq!(after_both.counts.due_review, 1);
    assert_eq!(after_both.items.len(), 2);
    let today = today_review_counts(&conn, &settings, now, fixed_tz()).expect("统计今日失败");
    assert_eq!(today.new_done, 0);
    assert_eq!(today.review_done, 0);
}

#[test]
fn orphaned_cards_are_excluded_from_queue_and_active_overview_totals() {
    let conn = base_conn();
    insert_note(&conn, "n1", "笔记一");
    let now = utc("2026-12-20T04:00:00Z");
    let settings = default_settings(&conn);
    insert_card_with_state(
        &conn,
        "active-new",
        "n1",
        "basic",
        0,
        0,
        "2026-12-01T00:00:00Z",
        "new",
        None,
        "active",
    );
    insert_card_with_state(
        &conn,
        "active-due",
        "n1",
        "cloze",
        1,
        1,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now - Duration::minutes(1)),
        "active",
    );
    insert_card_with_state(
        &conn,
        "orphan-new",
        "n1",
        "basic",
        0,
        2,
        "2026-12-01T00:00:00Z",
        "new",
        None,
        "orphaned",
    );
    insert_card_with_state(
        &conn,
        "orphan-due",
        "n1",
        "basic",
        0,
        3,
        "2026-12-01T00:00:00Z",
        "review",
        Some(now - Duration::hours(1)),
        "orphaned",
    );

    let queue = get_review_queue(&conn, &settings, None, now, fixed_tz()).expect("查询队列失败");
    let ids: Vec<&str> = queue.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(ids, vec!["active-due", "active-new"]);
    assert_eq!(queue.counts.due_review, 1);
    assert_eq!(queue.counts.new_available, 1);

    let overview = get_review_overview(&conn, &settings, now, fixed_tz()).expect("查询概览失败");
    assert_eq!(overview.totals.active_cards, 2);
    assert_eq!(overview.totals.new_cards, 1);
    assert_eq!(overview.totals.orphaned_cards, 2);
    assert_eq!(overview.today.due_review, 1);
    assert_eq!(overview.today.new_available, 1);
}

#[test]
fn queue_queries_use_expected_indexes() {
    let conn = base_conn();
    let mut log_plan = conn
        .prepare("EXPLAIN QUERY PLAN SELECT COUNT(*) FROM review_logs WHERE day_key = ?1")
        .expect("准备日志计划失败");
    let log_details: Vec<String> = log_plan
        .query_map(params!["2026-12-20"], |row| row.get::<_, String>(3))
        .expect("查询日志计划失败")
        .map(Result::unwrap)
        .collect();
    assert!(
        log_details.iter().any(|detail| detail.contains("idx_review_logs_day_phase")),
        "日志日聚合应使用 idx_review_logs_day_phase：{:?}",
        log_details
    );

    let mut due_plan = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT rc.id
             FROM review_states rs
             JOIN review_cards rc ON rc.id = rs.card_id
             WHERE rc.status = 'active'
               AND rs.phase = 'review'
               AND rs.due_at IS NOT NULL
               AND rs.due_at <= ?1
             ORDER BY rs.due_at ASC, rc.id ASC
             LIMIT ?2",
        )
        .expect("准备到期计划失败");
    let due_details: Vec<String> = due_plan
        .query_map(params!["2026-12-20T04:00:00+00:00", 50_i64], |row| {
            row.get::<_, String>(3)
        })
        .expect("查询到期计划失败")
        .map(Result::unwrap)
        .collect();
    assert!(
        due_details.iter().any(|detail| detail.contains("idx_review_states_phase_due")),
        "到期队列应使用 idx_review_states_phase_due：{:?}",
        due_details
    );
}

fn fixture_conn() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    seed_standard_fixture(&conn).expect("写入标准夹具失败");
    conn
}

#[test]
fn scoped_queue_filters_points_and_preserves_global_queue() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();
    let settings = load_review_settings_row(&conn).expect("读取设置失败");

    let global =
        get_review_queue_scoped(&conn, &settings, Some(50), None, false, now, tz)
            .expect("全局队列失败");
    let global_ids: Vec<&str> = global.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(
        global_ids,
        vec![FIXTURE_CARD_A_DUE, FIXTURE_CARD_OS_NEW, FIXTURE_CARD_B_NEW]
    );
    assert_eq!(global.counts.due_learning, 0);
    assert_eq!(global.counts.due_review, 1);
    assert_eq!(global.counts.new_available, 2);
    assert!(global.scope.is_none());
    assert_eq!(
        global.next_due_at.as_deref(),
        Some("2026-12-28T02:00:00Z")
    );
    let legacy = get_review_queue(&conn, &settings, Some(50), now, tz).expect("旧队列失败");
    assert_eq!(legacy, global);
    let global_json = serde_json::to_value(&global).expect("序列化全局队列失败");
    assert!(global_json["scope"].is_null());

    let linked = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINKED),
        false,
        now,
        tz,
    )
    .expect("直属链表队列失败");
    let linked_ids: Vec<&str> = linked.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(linked_ids, vec![FIXTURE_CARD_A_DUE, FIXTURE_CARD_B_NEW]);
    assert_eq!(linked.counts.due_learning, 0);
    assert_eq!(linked.counts.due_review, 1);
    assert_eq!(linked.counts.new_available, 1);
    let scope = linked.scope.as_ref().expect("缺少作用域回显");
    assert_eq!(scope.knowledge_point_id, FIXTURE_KP_LINKED);
    assert!(!scope.include_descendants);
    let scoped_json = serde_json::to_value(scope).expect("序列化作用域失败");
    assert_eq!(
        scoped_json,
        serde_json::json!({
            "knowledge_point_id": FIXTURE_KP_LINKED,
            "include_descendants": false
        })
    );
    assert_eq!(
        linked.next_due_at.as_deref(),
        Some("2026-12-28T02:00:00Z")
    );

    let array = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_ARRAY),
        false,
        now,
        tz,
    )
    .expect("直属数组队列失败");
    assert!(array.items.is_empty());
    assert_eq!(array.counts.due_review, 0);
    assert_eq!(array.counts.new_available, 0);
    assert_eq!(array.next_due_at, None);

    let linear_direct = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINEAR),
        false,
        now,
        tz,
    )
    .expect("直属线性表队列失败");
    assert!(linear_direct.items.is_empty());
    assert_eq!(linear_direct.counts.new_available, 0);
    assert_eq!(linear_direct.next_due_at, None);

    let linear_subtree = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINEAR),
        true,
        now,
        tz,
    )
    .expect("子树线性表队列失败");
    let subtree_ids: Vec<&str> = linear_subtree
        .items
        .iter()
        .map(|item| item.card_id.as_str())
        .collect();
    assert_eq!(subtree_ids, vec![FIXTURE_CARD_A_DUE, FIXTURE_CARD_B_NEW]);
    assert_eq!(linear_subtree.counts.due_review, 1);
    assert_eq!(linear_subtree.counts.new_available, 1);
    assert_eq!(
        linear_subtree.next_due_at.as_deref(),
        Some("2026-12-28T02:00:00Z")
    );
    assert!(linear_subtree.scope.as_ref().expect("缺少子树作用域").include_descendants);

    let linked_subtree = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINKED),
        true,
        now,
        tz,
    )
    .expect("子树链表队列失败");
    let s = linked_subtree.scope.as_ref().expect("缺少子树作用域");
    assert_eq!(s.knowledge_point_id, FIXTURE_KP_LINKED);
    assert!(s.include_descendants);
    assert_eq!(linked_subtree.items, linked.items);
    assert_eq!(linked_subtree.counts, linked.counts);
    assert_eq!(linked_subtree.next_due_at, linked.next_due_at);
}

#[test]
fn scoped_queue_shares_global_daily_quota_and_counts() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();
    let base = load_review_settings_row(&conn).expect("读取设置失败");
    let settings = ReviewSettingsRow {
        daily_new_limit: 1,
        daily_review_limit: 1,
        ..base
    };
    let day_key = "2026-12-21";

    insert_log(
        &conn,
        "fx-log-today-review",
        FIXTURE_CARD_A_DUE,
        "req-today-review",
        3,
        "review",
        now - Duration::minutes(5),
        day_key,
    );

    // 全局已完成 1 次复习，复习额度耗尽：链表作用域内到期卡被额度截断
    let linked_review_full = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINKED),
        false,
        now,
        tz,
    )
    .expect("复习额度耗尽队列失败");
    assert_eq!(linked_review_full.counts.due_review, 0);
    assert_eq!(linked_review_full.counts.new_available, 1);
    let ids: Vec<&str> = linked_review_full
        .items
        .iter()
        .map(|item| item.card_id.as_str())
        .collect();
    assert_eq!(ids, vec![FIXTURE_CARD_B_NEW]);

    // 再完成 1 张新卡，全局新额度也耗尽
    insert_log(
        &conn,
        "fx-log-today-new",
        FIXTURE_CARD_OS_NEW,
        "req-today-new",
        3,
        "new",
        now - Duration::minutes(4),
        day_key,
    );
    let linked_empty = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINKED),
        false,
        now,
        tz,
    )
    .expect("额度全部耗尽队列失败");
    assert!(linked_empty.items.is_empty());
    assert_eq!(linked_empty.counts.due_review, 0);
    assert_eq!(linked_empty.counts.new_available, 0);
    assert_eq!(
        linked_empty.next_due_at.as_deref(),
        Some("2026-12-28T02:00:00Z"),
        "额度耗尽不影响下次到期时间"
    );

    let global_empty =
        get_review_queue(&conn, &settings, Some(50), now, tz).expect("全局队列失败");
    assert!(global_empty.items.is_empty());
    assert_eq!(global_empty.counts.due_review, 0);
    assert_eq!(global_empty.counts.new_available, 0);

    // 作用域外卡片日志同样计入全局今日额度
    let scope_before = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_ARRAY),
        false,
        now,
        tz,
    )
    .expect("数组作用域队列失败");
    assert!(scope_before.items.is_empty());
    assert_eq!(scope_before.counts.due_review, 0);
    assert_eq!(scope_before.counts.new_available, 0);
}

#[test]
fn scoped_queue_parent_own_cards_merge_without_duplicates_and_scope_limit() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();
    let settings = load_review_settings_row(&conn).expect("读取设置失败");

    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES ('fx-note-linear', ?1, '线性表笔记', '', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
        params![FIXTURE_KP_LINEAR],
    )
    .expect("插入父节点笔记失败");
    conn.execute(
        "INSERT INTO review_cards
            (id, note_id, kind, cloze_index, block_index, heading_path,
             front_md, back_md, content_hash, front_hash, status, orphaned_at,
             created_at, updated_at)
         VALUES ('fx-card-linear-new', 'fx-note-linear', 'basic', 0, 0, '',
                 '父节点新卡', '答案', 'ch-linear', 'fh-linear', 'active', NULL,
                 '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z')",
        [],
    )
    .expect("插入父节点卡片失败");
    conn.execute(
        "INSERT INTO review_states
            (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
             difficulty, interval_days, reps, lapses, model_version, updated_at)
         VALUES ('fx-card-linear-new', 'new', NULL, NULL, NULL, NULL, NULL, 0.0, 0, 0,
                 'fsrs-7', '2026-12-02T00:00:00Z')",
        [],
    )
    .expect("插入父节点卡片状态失败");

    let direct = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINEAR),
        false,
        now,
        tz,
    )
    .expect("直属线性表队列失败");
    let direct_ids: Vec<&str> = direct.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(direct_ids, vec!["fx-card-linear-new"]);
    assert_eq!(direct.counts.new_available, 1);

    let subtree = get_review_queue_scoped(
        &conn,
        &settings,
        Some(50),
        Some(FIXTURE_KP_LINEAR),
        true,
        now,
        tz,
    )
    .expect("子树线性表队列失败");
    let subtree_ids: Vec<&str> = subtree.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(
        subtree_ids,
        vec![FIXTURE_CARD_A_DUE, "fx-card-linear-new", FIXTURE_CARD_B_NEW]
    );
    assert_eq!(subtree.counts.new_available, 2);

    let limited = get_review_queue_scoped(
        &conn,
        &settings,
        Some(2),
        Some(FIXTURE_KP_LINEAR),
        true,
        now,
        tz,
    )
    .expect("限额子树队列失败");
    assert_eq!(limited.items.len(), 2);
    assert_eq!(limited.items[0].card_id, FIXTURE_CARD_A_DUE);
    assert_eq!(limited.items[1].card_id, "fx-card-linear-new");
    assert_eq!(limited.counts.new_available, 2);
}

#[test]
fn scoped_queue_rejects_invalid_or_missing_scope() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();
    let settings = load_review_settings_row(&conn).expect("读取设置失败");

    let invalid_combo =
        get_review_queue_scoped(&conn, &settings, None, None, true, now, tz)
            .expect_err("未指定知识点却包含子树应失败");
    assert_eq!(
        invalid_combo,
        "REVIEW_SCOPE_INVALID: 未指定知识点时不能包含子知识点"
    );

    let blank = get_review_queue_scoped(&conn, &settings, None, Some("   "), false, now, tz)
        .expect_err("空白知识点应失败");
    assert_eq!(blank, "REVIEW_SCOPE_INVALID: 知识点作用域参数无效");

    let missing = get_review_queue_scoped(
        &conn,
        &settings,
        None,
        Some("missing-point"),
        false,
        now,
        tz,
    )
    .expect_err("不存在知识点应失败");
    assert_eq!(missing, "MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除");
}
