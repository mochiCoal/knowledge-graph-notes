use std::sync::{Arc, Barrier};
use std::thread;

use chrono::{DateTime, Duration, FixedOffset, Utc};
use rusqlite::{Connection, params};
use uuid::Uuid;

use super::review::*;
use crate::db::{open_connection, run_migrations};
use crate::models::note::Note;
use crate::models::review::{
    CardKind, GetReviewQueueInput, GetReviewStatsInput, ListReviewCardsInput,
    PreviewNoteCardsInput, PreviewReviewInput, PurgeOrphanedReviewCardsInput,
    ResyncReviewCardsInput, ReviewQueueCounts, ReviewQueueItem, ReviewQueueResult,
    ReviewSettingsView, ReviewStateSnapshot, SubmitReviewInput, SubmitReviewResult,
    TodayReviewCounts, UpdateReviewSettingsInput,
};
use crate::review::queue::load_review_settings_row;
use crate::review::retention::ORPHAN_CARDS;
use crate::review::scheduler::TimeZoneSpec;
use crate::review::sync::sync_note_cards;

fn fixed_tz() -> TimeZoneSpec {
    TimeZoneSpec::Fixed(FixedOffset::east_opt(8 * 3600).expect("构造时区失败"))
}

fn utc(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .expect("构造测试时间失败")
        .with_timezone(&Utc)
}

fn now() -> DateTime<Utc> {
    utc("2026-12-20T04:00:00Z")
}

fn base_conn() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    run_migrations(&conn).expect("执行迁移失败");
    seed_base(&conn);
    conn
}

fn seed_base(conn: &Connection) {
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
}

fn insert_note(conn: &Connection, id: &str, content: &str) {
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, 'kp1', '笔记', ?2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, content],
    )
    .expect("插入笔记失败");
}

fn insert_note_at(
    conn: &Connection,
    id: &str,
    knowledge_point_id: &str,
    title: &str,
    content: &str,
) {
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, knowledge_point_id, title, content],
    )
    .expect("插入笔记失败");
}

fn insert_log(conn: &Connection, log_id: &str, card_id: &str, request_id: &str) {
    conn.execute(
        "INSERT INTO review_logs
            (id, card_id, request_id, session_id, rating, phase_before, phase_after,
             reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
             state_before, state_after, model_version, parameters_hash)
         VALUES (?1, ?2, ?3, NULL, 3, 'new', 'review', '2026-12-01T00:00:00Z',
                 '2026-12-01', 0.0, 1.0, NULL, NULL, '{}', 'fsrs-7', 'hash')",
        params![log_id, card_id, request_id],
    )
    .expect("插入复习日志失败");
}

fn card_exists(conn: &Connection, card_id: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM review_cards WHERE id = ?1)",
        params![card_id],
        |row| row.get(0),
    )
    .expect("查询卡片存在性失败")
}

fn state_exists(conn: &Connection, card_id: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM review_states WHERE card_id = ?1)",
        params![card_id],
        |row| row.get(0),
    )
    .expect("查询状态存在性失败")
}

fn log_exists(conn: &Connection, card_id: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM review_logs WHERE card_id = ?1)",
        params![card_id],
        |row| row.get(0),
    )
    .expect("查询日志存在性失败")
}

#[allow(clippy::too_many_arguments)]
fn insert_card_with_state(
    conn: &Connection,
    id: &str,
    note_id: &str,
    kind: &str,
    cloze_index: i64,
    block_index: i64,
    phase: &str,
    due_at: Option<DateTime<Utc>>,
    model_version: &str,
    status: &str,
) {
    let (front, back) = if kind == "basic" {
        (format!("正面-{id}"), format!("背面-{id}"))
    } else {
        (format!("挖空正面-{id} {{c1::[]}}"), format!("背面-{id}"))
    };
    conn.execute(
        "INSERT INTO review_cards
            (id, note_id, kind, cloze_index, block_index, heading_path,
             front_md, back_md, content_hash, front_hash, status, orphaned_at,
             created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8, ?9, ?10, ?11,
                 '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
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
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, '2026-12-01T00:00:00Z')",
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
            model_version
        ],
    )
    .expect("插入状态失败");
}

fn active_new_card(conn: &Connection, id: &str, note_id: &str, block_index: i64) {
    insert_card_with_state(
        conn,
        id,
        note_id,
        "basic",
        0,
        block_index,
        "new",
        None,
        "fsrs-7",
        "active",
    );
}

fn submit_input(card_id: &str, rating: i64, request_id: &str) -> SubmitReviewInput {
    SubmitReviewInput {
        card_id: card_id.to_string(),
        rating,
        request_id: request_id.to_string(),
        session_id: Some("session-1".to_string()),
        duration_ms: Some(1234),
    }
}

fn count_logs(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM review_logs", [], |row| row.get(0))
        .expect("统计日志失败")
}

fn load_state(conn: &Connection, card_id: &str) -> crate::models::review::ReviewStateRow {
    conn.query_row(
        "SELECT card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
                difficulty, interval_days, reps, lapses, model_version, updated_at
         FROM review_states WHERE card_id = ?1",
        params![card_id],
        |row| {
            Ok(crate::models::review::ReviewStateRow {
                card_id: row.get(0)?,
                phase: row.get(1)?,
                due_at: row.get(2)?,
                last_reviewed_at: row.get(3)?,
                stability: row.get(4)?,
                stability_fast: row.get(5)?,
                difficulty: row.get(6)?,
                interval_days: row.get(7)?,
                reps: row.get(8)?,
                lapses: row.get(9)?,
                model_version: row.get(10)?,
                updated_at: row.get(11)?,
            })
        },
    )
    .expect("读取状态失败")
}

#[test]
fn preview_note_cards_parses_without_database_and_includes_line() {
    let content = "# 标题\n\n问题 :: 答案 #card\n\nTCP {{c1::可靠}} {{c2::面向连接}} #card/cloze\n\n坏 #card 后";
    let result = preview_note_cards_service(content, Some("ignored-note"));
    assert_eq!(result.counts.basic, 1);
    assert_eq!(result.counts.cloze, 2);
    assert_eq!(result.counts.total, 3);
    assert_eq!(result.cards.len(), 3);

    let basic = &result.cards[0];
    assert_eq!(basic.kind, "basic");
    assert_eq!(basic.cloze_index, 0);
    assert_eq!(basic.block_index, 0);
    assert_eq!(basic.heading_path, "标题");
    assert_eq!(basic.front_md, "问题");
    assert_eq!(basic.back_md, "答案");
    assert_eq!(basic.line, 3);

    let cloze1 = &result.cards[1];
    let cloze2 = &result.cards[2];
    assert_eq!(cloze1.kind, "cloze");
    assert_eq!(cloze1.cloze_index, 1);
    assert_eq!(cloze2.cloze_index, 2);
    assert_eq!(cloze1.line, 5);
    assert_eq!(cloze2.line, 5);
    assert!(cloze1.front_md.contains("[…]"));
    assert!(cloze1.front_md.contains("面向连接"));
    assert!(cloze1.back_md.contains("**可靠**"));

    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "CARD_TAG_NOT_AT_END" && item.line == 7),
        "应产生第 7 行诊断：{:?}",
        result.diagnostics
    );

    let without_note = preview_note_cards_service(content, None);
    assert_eq!(without_note.cards, result.cards);
    assert_eq!(without_note.counts, result.counts);
}

#[test]
fn note_review_summary_counts_and_diagnostics() {
    let conn = base_conn();
    let content = "问题 :: 答案 #card\n\nTCP {{c1::可靠}} #card/cloze\n\n坏卡片 #card 后面";
    insert_note(&conn, "n1", content);
    sync_note_cards(&conn, "n1", content, now()).expect("同步卡片失败");

    let basic_id: String = conn
        .query_row(
            "SELECT id FROM review_cards WHERE note_id = 'n1' AND kind = 'basic' AND status = 'active'",
            [],
            |row| row.get(0),
        )
        .expect("读取基本卡失败");
    conn.execute(
        "UPDATE review_states
         SET phase = 'review', due_at = ?1, last_reviewed_at = ?2,
             stability = 3.0, stability_fast = 4.0, difficulty = 5.0,
             interval_days = 1.0, reps = 1, lapses = 0
         WHERE card_id = ?3",
        params![
            (now() - Duration::hours(1)).to_rfc3339(),
            (now() - Duration::days(2)).to_rfc3339(),
            basic_id
        ],
    )
    .expect("更新基本卡状态失败");
    insert_card_with_state(
        &conn,
        "orphan",
        "n1",
        "basic",
        0,
        50,
        "new",
        None,
        "fsrs-7",
        "orphaned",
    );

    let summary = get_note_review_summary_at(&conn, "n1", now()).expect("读取摘要失败");
    assert_eq!(summary.note_id, "n1");
    assert_eq!(summary.active_count, 2);
    assert_eq!(summary.basic_count, 1);
    assert_eq!(summary.cloze_count, 1);
    assert_eq!(summary.orphaned_count, 1);
    assert_eq!(summary.due_count, 1);
    assert_eq!(summary.new_count, 1);
    assert!(
        summary
            .diagnostics
            .iter()
            .any(|item| item.code == "CARD_TAG_NOT_AT_END"),
        "诊断应来自当前已保存正文"
    );

    let missing = get_note_review_summary_at(&conn, "missing", now()).expect_err("应找不到笔记");
    assert!(missing.starts_with("REVIEW_NOTE_NOT_FOUND:"));
}

#[test]
fn preview_review_returns_four_ordered_ratings_without_writes() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let before_state = load_state(&conn, "c1");

    let preview = preview_review_at(&conn, "c1", now(), fixed_tz()).expect("预览失败");
    assert_eq!(preview.card_id, "c1");
    assert_eq!(preview.note_id, "n1");
    assert_eq!(preview.phase, "new");
    assert_eq!(preview.front_md, "正面-c1");
    assert_eq!(preview.back_md, "背面-c1");
    let ratings: Vec<i64> = preview.ratings.iter().map(|item| item.rating).collect();
    assert_eq!(ratings, vec![1, 2, 3, 4]);
    let labels: Vec<&str> = preview.ratings.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, vec!["忘记", "困难", "良好", "简单"]);
    assert_eq!(preview.ratings[0].interval_label, "10 分钟后");
    assert!(
        preview.ratings[1].interval_label.contains("分钟")
            || preview.ratings[1].interval_label.contains("小时")
    );
    assert!(!preview.ratings[1].interval_label.is_empty());
    assert!(preview.ratings[1].due_at.ends_with("+00:00"));
    assert_eq!(load_state(&conn, "c1"), before_state);
    assert_eq!(count_logs(&conn), 0);

    let missing = preview_review_at(&conn, "missing", now(), fixed_tz()).expect_err("应缺少卡片");
    assert!(missing.starts_with("REVIEW_CARD_NOT_FOUND:"));

    insert_card_with_state(
        &conn,
        "orphan",
        "n1",
        "basic",
        0,
        1,
        "new",
        None,
        "fsrs-7",
        "orphaned",
    );
    let orphan = preview_review_at(&conn, "orphan", now(), fixed_tz()).expect_err("孤儿应拒绝");
    assert!(orphan.starts_with("REVIEW_CARD_ORPHANED:"));
}

#[test]
fn submit_review_success_matches_preview_and_writes_full_log() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let settings_before = get_review_settings_view(&conn).expect("读取设置失败");
    let preview = preview_review_at(&conn, "c1", now(), fixed_tz()).expect("预览失败");
    let expected = &preview.ratings[2];

    let request_id = Uuid::new_v4().to_string();
    let mut input = submit_input("c1", 3, &request_id);
    input.session_id = Some("session-abc".to_string());
    input.duration_ms = Some(9_999_999);

    let result = submit_review_at(&conn, &input, now(), fixed_tz()).expect("提交失败");
    assert!(!result.already_applied);
    assert_eq!(result.card_id, "c1");
    assert_eq!(result.phase, "review");
    assert_eq!(result.due_at, expected.due_at);
    assert_eq!(result.interval_days, expected.interval_days);
    assert_eq!(result.today.new_done, 1);
    assert_eq!(result.today.review_done, 0);
    assert_eq!(result.today.new_remaining, 19);
    assert_eq!(result.today.review_remaining, 200);

    let state = load_state(&conn, "c1");
    assert_eq!(state.phase, "review");
    assert_eq!(state.due_at.as_deref(), Some(result.due_at.as_str()));
    assert_eq!(state.last_reviewed_at.as_deref(), Some(now().to_rfc3339().as_str()));
    assert_eq!(state.interval_days, result.interval_days);
    assert_eq!(state.reps, 1);
    assert_eq!(state.lapses, 0);
    assert_eq!(state.model_version, "fsrs-7");
    assert!(state.stability.expect("缺少 stability") > 0.0);
    assert!(state.stability_fast.expect("缺少 stability_fast") > 0.0);

    let log = conn
        .query_row(
            "SELECT card_id, request_id, session_id, rating, phase_before, phase_after,
                    reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                    state_before, state_after, model_version, parameters_hash
             FROM review_logs WHERE request_id = ?1",
            params![request_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, f64>(8)?,
                    row.get::<_, f64>(9)?,
                    row.get::<_, Option<i64>>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, String>(14)?,
                ))
            },
        )
        .expect("读取日志失败");
    assert_eq!(log.0, "c1");
    assert_eq!(log.1, request_id);
    assert_eq!(log.2.as_deref(), Some("session-abc"));
    assert_eq!(log.3, 3);
    assert_eq!(log.4, "new");
    assert_eq!(log.5, "review");
    assert_eq!(log.6, now().to_rfc3339());
    assert_eq!(log.7, "2026-12-20");
    assert_eq!(log.8, 0.0);
    assert_eq!(log.9, result.interval_days);
    assert_eq!(log.10, Some(600_000));
    assert_eq!(log.11, None);
    assert_eq!(log.13, "fsrs-7");
    assert_eq!(log.14, settings_before.parameters_hash);

    let snapshot = ReviewStateSnapshot::from_json(&log.12).expect("解析状态快照失败");
    assert_eq!(snapshot.phase, "review");
    assert_eq!(snapshot.due_at.as_deref(), Some(result.due_at.as_str()));
    assert_eq!(snapshot.last_reviewed_at.as_deref(), Some(now().to_rfc3339().as_str()));
    assert_eq!(snapshot.interval_days, result.interval_days);
    assert_eq!(snapshot.reps, 1);
    assert_eq!(snapshot.lapses, 0);
    assert_eq!(snapshot.stability, state.stability);
    assert_eq!(snapshot.stability_fast, state.stability_fast);
    assert_eq!(snapshot.difficulty, state.difficulty);
}

#[test]
fn submit_review_duration_negative_is_clamped_to_zero() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let request_id = Uuid::new_v4().to_string();
    let mut input = submit_input("c1", 1, &request_id);
    input.duration_ms = Some(-100);
    input.session_id = None;
    let result = submit_review_at(&conn, &input, now(), fixed_tz()).expect("提交失败");
    assert_eq!(result.phase, "learning");
    let duration: Option<i64> = conn
        .query_row(
            "SELECT duration_ms FROM review_logs WHERE request_id = ?1",
            params![request_id],
            |row| row.get(0),
        )
        .expect("读取日志失败");
    assert_eq!(duration, Some(0));
}

#[test]
fn submit_review_validates_inputs_and_card_states() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    insert_card_with_state(
        &conn,
        "orphan",
        "n1",
        "basic",
        0,
        1,
        "new",
        None,
        "fsrs-7",
        "orphaned",
    );
    insert_card_with_state(
        &conn,
        "mismatch",
        "n1",
        "basic",
        0,
        2,
        "new",
        None,
        "fsrs-6",
        "active",
    );

    let mut empty_card = submit_input("  ", 3, &Uuid::new_v4().to_string());
    empty_card.rating = 3;
    let error = submit_review_at(&conn, &empty_card, now(), fixed_tz()).expect_err("卡片为空应失败");
    assert!(error.starts_with("REVIEW_REQUEST_INVALID:"), "{error}");

    let bad_rating = submit_input("c1", 5, &Uuid::new_v4().to_string());
    let error = submit_review_at(&conn, &bad_rating, now(), fixed_tz()).expect_err("评分非法应失败");
    assert!(error.starts_with("REVIEW_INVALID_RATING:"), "{error}");

    let bad_request = submit_input("c1", 3, "not-a-uuid");
    let error =
        submit_review_at(&conn, &bad_request, now(), fixed_tz()).expect_err("requestId 非法应失败");
    assert!(error.starts_with("REVIEW_REQUEST_INVALID:"), "{error}");

    let missing = submit_input("missing", 3, &Uuid::new_v4().to_string());
    let error = submit_review_at(&conn, &missing, now(), fixed_tz()).expect_err("卡片缺失应失败");
    assert!(error.starts_with("REVIEW_CARD_NOT_FOUND:"), "{error}");

    let orphan = submit_input("orphan", 3, &Uuid::new_v4().to_string());
    let error = submit_review_at(&conn, &orphan, now(), fixed_tz()).expect_err("孤儿应失败");
    assert!(error.starts_with("REVIEW_CARD_ORPHANED:"), "{error}");

    let before = load_state(&conn, "mismatch");
    let mismatch = submit_input("mismatch", 3, &Uuid::new_v4().to_string());
    let error = submit_review_at(&conn, &mismatch, now(), fixed_tz()).expect_err("模型不一致应失败");
    assert!(error.starts_with("REVIEW_MODEL_MISMATCH:"), "{error}");
    assert_eq!(count_logs(&conn), 0, "失败不得写入日志");
    assert_eq!(load_state(&conn, "mismatch"), before, "失败不得更新状态");
    assert_eq!(load_state(&conn, "c1").phase, "new");
}

#[test]
fn submit_review_idempotent_replay_conflict_and_orphan_replay() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    active_new_card(&conn, "c2", "n1", 1);
    let request_id = Uuid::new_v4().to_string();
    let input = submit_input("c1", 3, &request_id);

    let first = submit_review_at(&conn, &input, now(), fixed_tz()).expect("首次提交失败");
    assert!(!first.already_applied);
    let state_after_first = load_state(&conn, "c1");

    let replay = submit_review_at(&conn, &input, now(), fixed_tz()).expect("幂等重放失败");
    assert!(replay.already_applied);
    assert_eq!(replay.card_id, "c1");
    assert_eq!(replay.phase, first.phase);
    assert_eq!(replay.due_at, first.due_at);
    assert_eq!(replay.interval_days, first.interval_days);
    assert_eq!(replay.today, first.today);
    assert_eq!(count_logs(&conn), 1, "重复点击不得写第二条日志");
    assert_eq!(load_state(&conn, "c1"), state_after_first, "重复点击不得二次更新状态");

    let mut conflict_rating = input.clone();
    conflict_rating.rating = 4;
    let error = submit_review_at(&conn, &conflict_rating, now(), fixed_tz())
        .expect_err("同请求不同评分应冲突");
    assert!(error.starts_with("REVIEW_REQUEST_CONFLICT:"), "{error}");

    let mut conflict_card = input.clone();
    conflict_card.card_id = "c2".to_string();
    let error = submit_review_at(&conn, &conflict_card, now(), fixed_tz())
        .expect_err("同请求不同卡片应冲突");
    assert!(error.starts_with("REVIEW_REQUEST_CONFLICT:"), "{error}");
    assert_eq!(load_state(&conn, "c2").phase, "new");
    assert_eq!(count_logs(&conn), 1);

    conn.execute(
        "UPDATE review_cards SET status = 'orphaned', orphaned_at = ?1 WHERE id = 'c1'",
        params![now().to_rfc3339()],
    )
    .expect("孤儿化卡片失败");
    let replay_after_orphan =
        submit_review_at(&conn, &input, now(), fixed_tz()).expect("孤儿后幂等重放应成功");
    assert!(replay_after_orphan.already_applied);
    assert_eq!(replay_after_orphan.phase, first.phase);
    assert_eq!(replay_after_orphan.due_at, first.due_at);
    assert_eq!(load_state(&conn, "c1"), state_after_first);

    let orphan_new_request = submit_input("c1", 3, &Uuid::new_v4().to_string());
    let error = submit_review_at(&conn, &orphan_new_request, now(), fixed_tz())
        .expect_err("孤儿新请求应拒绝");
    assert!(error.starts_with("REVIEW_CARD_ORPHANED:"), "{error}");
}

#[test]
fn submit_review_concurrent_duplicate_requests_apply_once() {
    let temp_dir = std::env::temp_dir().join(format!(
        "kgn-review-command-{}-{}",
        std::process::id(),
        Uuid::new_v4()
    ));
    std::fs::create_dir_all(&temp_dir).expect("创建临时目录失败");
    let db_path = temp_dir.join("review.db");

    {
        let setup = open_connection(&db_path).expect("打开初始化库失败");
        run_migrations(&setup).expect("执行迁移失败");
        seed_base(&setup);
        insert_note(&setup, "n1", "");
        active_new_card(&setup, "c1", "n1", 0);
    }

    let conn_a = open_connection(&db_path).expect("打开连接 A 失败");
    let conn_b = open_connection(&db_path).expect("打开连接 B 失败");
    let request_id = Uuid::new_v4().to_string();
    let barrier = Arc::new(Barrier::new(2));

    let input_a = submit_input("c1", 3, &request_id);
    let barrier_a = barrier.clone();
    let handle_a = thread::spawn(move || {
        barrier_a.wait();
        submit_review_at(&conn_a, &input_a, now(), fixed_tz())
    });

    let input_b = submit_input("c1", 3, &request_id);
    let barrier_b = barrier.clone();
    let handle_b = thread::spawn(move || {
        barrier_b.wait();
        submit_review_at(&conn_b, &input_b, now(), fixed_tz())
    });

    let result_a = handle_a.join().expect("线程 A panic");
    let result_b = handle_b.join().expect("线程 B panic");
    let check = open_connection(&db_path).expect("打开校验连接失败");
    let _ = std::fs::remove_dir_all(&temp_dir);

    let (result_a, result_b) = match (result_a, result_b) {
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => panic!("并发提交失败：a={:?}, b={:?}", a.err(), b.err()),
    };
    assert!(
        result_a.already_applied ^ result_b.already_applied,
        "并发双击只允许一次真实应用，另一次幂等返回"
    );
    assert_eq!(count_logs(&check), 1);
    assert_eq!(load_state(&check, "c1").reps, 1);
}

#[test]
fn preview_review_rejects_model_mismatch() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    insert_card_with_state(
        &conn,
        "c1",
        "n1",
        "basic",
        0,
        0,
        "new",
        None,
        "fsrs-6",
        "active",
    );
    let error = preview_review_at(&conn, "c1", now(), fixed_tz()).expect_err("模型不一致应失败");
    assert!(error.starts_with("REVIEW_MODEL_MISMATCH:"), "{error}");
}

#[test]
fn settings_defaults_and_boundary_updates() {
    let conn = base_conn();
    let defaults = get_review_settings_view(&conn).expect("读取默认设置失败");
    assert_eq!(defaults.desired_retention, 0.9);
    assert_eq!(defaults.daily_new_limit, 20);
    assert_eq!(defaults.daily_review_limit, 200);
    assert_eq!(defaults.day_cutoff_hour, 4);
    assert_eq!(defaults.again_delay_minutes, 10);
    assert_eq!(defaults.max_interval_days, 36500);
    assert_eq!(defaults.model_version, "fsrs-7");
    assert!(defaults.uses_default_parameters);
    assert_eq!(
        defaults.parameters_hash,
        "c961e18d99268aa00d55c4744ce65396f670709522e008d1fff6e6ed500d6cc2"
    );
    assert_eq!(defaults.updated_at, "2026-01-01T00:00:00Z");

    let min_input = UpdateReviewSettingsInput {
        desired_retention: 0.70,
        daily_new_limit: 0,
        daily_review_limit: 0,
        day_cutoff_hour: 0,
        again_delay_minutes: 1,
        max_interval_days: 1,
    };
    let updated =
        update_review_settings_at(&conn, &min_input, now()).expect("边界最小值更新失败");
    assert_eq!(updated.desired_retention, 0.70);
    assert_eq!(updated.daily_new_limit, 0);
    assert_eq!(updated.daily_review_limit, 0);
    assert_eq!(updated.day_cutoff_hour, 0);
    assert_eq!(updated.again_delay_minutes, 1);
    assert_eq!(updated.max_interval_days, 1);
    assert_eq!(updated.updated_at, now().to_rfc3339());
    assert!(updated.uses_default_parameters);
    assert_eq!(get_review_settings_view(&conn).expect("读取设置失败"), updated);

    let max_input = UpdateReviewSettingsInput {
        desired_retention: 0.97,
        daily_new_limit: 100_000,
        daily_review_limit: 100_000,
        day_cutoff_hour: 23,
        again_delay_minutes: 180,
        max_interval_days: 36500,
    };
    let updated_max =
        update_review_settings_at(&conn, &max_input, now()).expect("边界最大值更新失败");
    assert_eq!(updated_max.desired_retention, 0.97);
    assert_eq!(updated_max.daily_new_limit, 100_000);
    assert_eq!(updated_max.daily_review_limit, 100_000);
    assert_eq!(updated_max.day_cutoff_hour, 23);
    assert_eq!(updated_max.again_delay_minutes, 180);
    assert_eq!(updated_max.max_interval_days, 36500);
}

#[test]
fn settings_invalid_values_leave_all_fields_unchanged() {
    let conn = base_conn();
    let baseline = get_review_settings_view(&conn).expect("读取设置失败");
    let valid = UpdateReviewSettingsInput {
        desired_retention: 0.9,
        daily_new_limit: 20,
        daily_review_limit: 200,
        day_cutoff_hour: 4,
        again_delay_minutes: 10,
        max_interval_days: 36500,
    };

    let invalid_inputs = vec![
        UpdateReviewSettingsInput {
            desired_retention: 0.69,
            daily_new_limit: 1,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            desired_retention: 0.98,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            desired_retention: f64::NAN,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            desired_retention: f64::INFINITY,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            daily_new_limit: -1,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            daily_new_limit: 100_001,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            daily_review_limit: -1,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            daily_review_limit: 100_001,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            day_cutoff_hour: -1,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            day_cutoff_hour: 24,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            again_delay_minutes: 0,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            again_delay_minutes: 181,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            max_interval_days: 0,
            ..valid.clone()
        },
        UpdateReviewSettingsInput {
            max_interval_days: 36_501,
            ..valid.clone()
        },
    ];

    for input in invalid_inputs {
        let error = update_review_settings_at(&conn, &input, now()).expect_err("非法设置应失败");
        assert!(
            error.starts_with("REVIEW_SETTINGS_INVALID:"),
            "错误前缀不正确：{error}"
        );
        assert_eq!(
            get_review_settings_view(&conn).expect("读取设置失败"),
            baseline,
            "校验失败不得修改任何字段"
        );
    }
}

#[test]
fn review_dtos_accept_camel_case_input_and_reject_unknown_fields() {
    let preview_input: PreviewNoteCardsInput =
        serde_json::from_str(r#"{"content":"x","noteId":"n1"}"#).expect("解析预览入参失败");
    assert_eq!(preview_input.content, "x");
    assert_eq!(preview_input.note_id.as_deref(), Some("n1"));
    let preview_minimal: PreviewNoteCardsInput =
        serde_json::from_str(r#"{"content":"x"}"#).expect("解析预览最小入参失败");
    assert_eq!(preview_minimal.note_id, None);
    assert!(serde_json::from_str::<PreviewNoteCardsInput>(r#"{"content":"x","extra":1}"#).is_err());
    assert!(
        serde_json::from_str::<PreviewNoteCardsInput>(r#"{"content":"x","note_id":"n1"}"#).is_err()
    );

    let queue_input: GetReviewQueueInput =
        serde_json::from_str(r#"{"limit":50}"#).expect("解析队列入参失败");
    assert_eq!(queue_input.limit, Some(50));
    assert_eq!(
        serde_json::from_str::<GetReviewQueueInput>("{}")
            .expect("解析空队列入参失败")
            .limit,
        None
    );
    assert!(
        serde_json::from_str::<GetReviewQueueInput>(r#"{"limit":10,"extra":true}"#).is_err()
    );

    let preview_review: PreviewReviewInput =
        serde_json::from_str(r#"{"cardId":"c1"}"#).expect("解析预览复习入参失败");
    assert_eq!(preview_review.card_id, "c1");
    assert!(serde_json::from_str::<PreviewReviewInput>(r#"{"card_id":"c1"}"#).is_err());
    assert!(serde_json::from_str::<PreviewReviewInput>(r#"{"cardId":"c1","x":1}"#).is_err());

    let submit: SubmitReviewInput = serde_json::from_str(
        r#"{"cardId":"c1","rating":3,"requestId":"11111111-1111-4111-8111-111111111111","sessionId":"s1","durationMs":1200}"#,
    )
    .expect("解析评介入参失败");
    assert_eq!(submit.card_id, "c1");
    assert_eq!(submit.rating, 3);
    assert_eq!(
        submit.request_id,
        "11111111-1111-4111-8111-111111111111"
    );
    assert_eq!(submit.session_id.as_deref(), Some("s1"));
    assert_eq!(submit.duration_ms, Some(1200));
    let submit_optional: SubmitReviewInput = serde_json::from_str(
        r#"{"cardId":"c1","rating":3,"requestId":"11111111-1111-4111-8111-111111111111"}"#,
    )
    .expect("解析可缺省字段失败");
    assert_eq!(submit_optional.session_id, None);
    assert_eq!(submit_optional.duration_ms, None);
    assert!(serde_json::from_str::<SubmitReviewInput>(
        r#"{"cardId":"c1","rating":3,"requestId":"11111111-1111-4111-8111-111111111111","extra":1}"#
    )
    .is_err());
    assert!(serde_json::from_str::<SubmitReviewInput>(
        r#"{"card_id":"c1","rating":3,"requestId":"11111111-1111-4111-8111-111111111111"}"#
    )
    .is_err());

    let update: UpdateReviewSettingsInput = serde_json::from_str(
        r#"{"desiredRetention":0.9,"dailyNewLimit":20,"dailyReviewLimit":200,"dayCutoffHour":4,"againDelayMinutes":10,"maxIntervalDays":36500}"#,
    )
    .expect("解析设置入参失败");
    assert_eq!(update.desired_retention, 0.9);
    assert_eq!(update.daily_new_limit, 20);
    assert_eq!(update.daily_review_limit, 200);
    assert_eq!(update.day_cutoff_hour, 4);
    assert_eq!(update.again_delay_minutes, 10);
    assert_eq!(update.max_interval_days, 36500);
    assert!(serde_json::from_str::<UpdateReviewSettingsInput>(
        r#"{"desiredRetention":0.9,"dailyNewLimit":20,"dailyReviewLimit":200,"dayCutoffHour":4,"againDelayMinutes":10,"maxIntervalDays":36500,"modelVersion":"fsrs-6"}"#
    )
    .is_err());
    assert!(serde_json::from_str::<UpdateReviewSettingsInput>(
        r#"{"desiredRetention":0.9,"dailyNewLimit":20,"dailyReviewLimit":200,"dayCutoffHour":4,"againDelayMinutes":10}"#
    )
    .is_err());
    assert!(serde_json::from_str::<UpdateReviewSettingsInput>(
        r#"{"desired_retention":0.9,"dailyNewLimit":20,"dailyReviewLimit":200,"dayCutoffHour":4,"againDelayMinutes":10,"maxIntervalDays":36500}"#
    )
    .is_err());

    let stats_input: GetReviewStatsInput =
        serde_json::from_str(r#"{"days":7}"#).expect("解析统计入参失败");
    assert_eq!(stats_input.days, Some(7));
    assert!(serde_json::from_str::<GetReviewStatsInput>(r#"{"days":7,"extra":1}"#).is_err());
}

#[test]
fn review_output_dtos_serialize_as_snake_case() {
    let today = TodayReviewCounts {
        day_key: "2026-12-20".to_string(),
        new_done: 1,
        new_limit: 20,
        new_remaining: 19,
        new_available: 5,
        due_learning: 1,
        due_review: 2,
        review_done: 3,
        review_limit: 200,
        review_remaining: 197,
        next_reset_at: "2026-12-20T20:00:00+00:00".to_string(),
    };
    let value = serde_json::to_value(&today).expect("序列化今日计数失败");
    let object = value.as_object().expect("应为对象");
    assert!(object.contains_key("day_key"));
    assert!(object.contains_key("new_done"));
    assert!(object.contains_key("new_available"));
    assert!(object.contains_key("review_remaining"));
    assert!(object.contains_key("next_reset_at"));
    assert!(!object.contains_key("dayKey"));
    assert!(!object.contains_key("newDone"));

    let queue = ReviewQueueResult {
        items: vec![ReviewQueueItem {
            card_id: "c1".to_string(),
            note_id: "n1".to_string(),
            knowledge_point_id: "kp1".to_string(),
            course_id: "c1".to_string(),
            note_title: "笔记".to_string(),
            knowledge_point_title: "链表".to_string(),
            course_name: "数据结构".to_string(),
            kind: "basic".to_string(),
            cloze_index: 0,
            front_md: "正面".to_string(),
            heading_path: String::new(),
            phase: "new".to_string(),
            due_at: None,
            is_new: true,
        }],
        counts: ReviewQueueCounts {
            due_learning: 0,
            due_review: 0,
            new_available: 1,
        },
        next_due_at: None,
        scope: None,
    };
    let value = serde_json::to_value(&queue).expect("序列化队列失败");
    let item = &value["items"][0];
    assert!(item.get("card_id").is_some());
    assert!(item.get("knowledge_point_title").is_some());
    assert!(item.get("due_at").expect("缺少 due_at").is_null());
    assert!(item.get("is_new").is_some());
    assert!(value["counts"].get("new_available").is_some());

    let submit = SubmitReviewResult {
        card_id: "c1".to_string(),
        phase: "review".to_string(),
        due_at: "2026-12-21T04:00:00+00:00".to_string(),
        interval_days: 1.0,
        already_applied: false,
        today: today.clone(),
    };
    let value = serde_json::to_value(&submit).expect("序列化提交结果失败");
    assert!(value.get("already_applied").is_some());
    assert!(value["today"].get("review_done").is_some());

    let settings = ReviewSettingsView {
        desired_retention: 0.9,
        daily_new_limit: 20,
        daily_review_limit: 200,
        day_cutoff_hour: 4,
        again_delay_minutes: 10,
        max_interval_days: 36500,
        model_version: "fsrs-7".to_string(),
        uses_default_parameters: true,
        parameters_hash: "hash".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let value = serde_json::to_value(&settings).expect("序列化设置失败");
    assert!(value.get("desired_retention").is_some());
    assert!(value.get("uses_default_parameters").is_some());
    assert!(value.get("parameters_hash").is_some());
    assert!(value.get("model_version").is_some());
    assert!(value.get("updated_at").is_some());

    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let preview = preview_review_at(&conn, "c1", now(), fixed_tz()).expect("预览失败");
    let value = serde_json::to_value(&preview).expect("序列化预览失败");
    assert!(value.get("card_id").is_some());
    assert!(value.get("note_id").is_some());
    assert!(value.get("front_md").is_some());
    assert!(value.get("back_md").is_some());
    assert!(value["ratings"][0].get("interval_days").is_some());
    assert!(value["ratings"][0].get("interval_label").is_some());
    assert!(value["ratings"][0].get("due_at").is_some());
}

#[test]
fn save_note_command_core_still_returns_note_and_syncs_cards() {
    let conn = base_conn();
    let note = crate::commands::note::save_note_with_hooks(
        &conn,
        None,
        "kp1".to_string(),
        "测试笔记".to_string(),
        "问题 :: 答案 #card".to_string(),
        None,
    )
    .expect("保存笔记失败");
    let typed: Note = note;
    assert_eq!(typed.knowledge_point_id, "kp1");
    assert_eq!(typed.title, "测试笔记");
    let card_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM review_cards WHERE note_id = ?1",
            params![typed.id],
            |row| row.get(0),
        )
        .expect("统计卡片失败");
    assert_eq!(card_count, 1);
}

#[test]
fn settings_view_roundtrip_helpers_and_kind() {
    let state = ReviewStateSnapshot::new("fsrs-7");
    assert_eq!(state.phase, "new");
    assert_eq!(CardKind::Basic.as_str(), "basic");
    let conn = base_conn();
    assert_eq!(
        load_review_settings_row(&conn).expect("读取设置失败").id,
        1
    );
}

#[test]
fn list_review_cards_filters_paginates_searches_and_sorts_stably() {
    let conn = base_conn();
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c2', '操作系统', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES
            ('kp1_child', 'c1', 'kp1', '双链表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
            ('kp2', 'c2', NULL, '进程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("初始化扩展数据失败");
    insert_note_at(&conn, "n1", "kp1", "网络笔记", "");
    insert_note_at(&conn, "n2", "kp1_child", "子节点笔记", "");
    insert_note_at(&conn, "n3", "kp2", "OS 笔记", "");

    insert_card_with_state(
        &conn,
        "card-a",
        "n1",
        "basic",
        0,
        0,
        "new",
        None,
        "fsrs-7",
        "active",
    );
    insert_card_with_state(
        &conn,
        "card-b",
        "n1",
        "basic",
        0,
        1,
        "review",
        Some(now()),
        "fsrs-7",
        "active",
    );
    insert_card_with_state(
        &conn,
        "card-c",
        "n2",
        "basic",
        0,
        0,
        "new",
        None,
        "fsrs-7",
        "orphaned",
    );
    conn.execute(
        "UPDATE review_cards SET orphaned_at = '2026-12-10T00:00:00Z' WHERE id = 'card-c'",
        [],
    )
    .expect("更新孤儿时间失败");
    insert_card_with_state(
        &conn,
        "card-d",
        "n3",
        "cloze",
        1,
        0,
        "learning",
        Some(now()),
        "fsrs-7",
        "active",
    );
    conn.execute_batch(
        "
        UPDATE review_cards SET front_md = 'TCP Handshake 三次握手', back_md = '可靠传输', heading_path = '传输层' WHERE id = 'card-a';
        UPDATE review_cards SET front_md = 'HTTP 状态码', back_md = '200 OK', heading_path = '应用层' WHERE id = 'card-b';
        UPDATE review_cards SET front_md = '孤儿 handshake', back_md = '旧答案', heading_path = '传输层' WHERE id = 'card-c';
        UPDATE review_cards SET front_md = '进程 100% {{c1::[]}}', back_md = '调度', heading_path = '操作系统' WHERE id = 'card-d';
        ",
    )
    .expect("更新卡片文本失败");

    let all = list_review_cards_at(&conn, &ListReviewCardsInput::default()).expect("列出全部失败");
    assert_eq!(all.total, 4);
    assert_eq!(all.items.len(), 4);

    let first_page = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            limit: Some(2),
            offset: Some(0),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("第一页失败");
    let first_repeat = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            limit: Some(2),
            offset: Some(0),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("重复第一页失败");
    assert_eq!(first_page.total, 4);
    assert_eq!(first_page.items, first_repeat.items, "排序必须稳定");
    let second_page = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            limit: Some(2),
            offset: Some(2),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("第二页失败");
    assert_eq!(second_page.total, 4);
    assert_eq!(second_page.items.len(), 2);
    let mut ids: Vec<String> = first_page
        .items
        .iter()
        .chain(second_page.items.iter())
        .map(|item| item.card_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, vec!["card-a", "card-b", "card-c", "card-d"]);

    let clamped = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            limit: Some(0),
            offset: Some(-5),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("极限分页参数失败");
    assert_eq!(clamped.total, 4);
    assert_eq!(clamped.items.len(), 1);
    assert_eq!(clamped.items[0].card_id, first_page.items[0].card_id);

    let active = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            status: Some(" active ".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("状态过滤失败");
    assert_eq!(active.total, 3);
    assert!(active.items.iter().all(|item| item.status == "active"));

    let orphaned = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            status: Some("orphaned".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("孤儿过滤失败");
    assert_eq!(orphaned.total, 1);
    let orphan = &orphaned.items[0];
    assert_eq!(orphan.card_id, "card-c");
    assert_eq!(orphan.orphaned_at.as_deref(), Some("2026-12-10T00:00:00Z"));
    assert_eq!(orphan.phase, "new");
    assert_eq!(orphan.due_at, None);
    assert_eq!(orphan.interval_days, 0.0);
    assert_eq!(orphan.reps, 0);
    assert_eq!(orphan.lapses, 0);
    assert_eq!(orphan.course_name, "数据结构");
    assert_eq!(orphan.knowledge_point_title, "双链表");
    assert_eq!(orphan.note_title, "子节点笔记");
    assert_eq!(orphan.front_md, "孤儿 handshake");

    let review_phase = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            phase: Some("review".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("阶段过滤失败");
    assert_eq!(review_phase.total, 1);
    assert_eq!(review_phase.items[0].card_id, "card-b");
    assert_eq!(review_phase.items[0].due_at, Some(now().to_rfc3339()));
    assert_eq!(review_phase.items[0].reps, 1);

    let course_filtered = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            course_id: Some("c2".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("课程过滤失败");
    assert_eq!(course_filtered.total, 1);
    assert_eq!(course_filtered.items[0].card_id, "card-d");
    assert_eq!(course_filtered.items[0].kind, "cloze");
    assert_eq!(course_filtered.items[0].cloze_index, 1);

    let point_filtered = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            knowledge_point_id: Some("kp1".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("知识点过滤失败");
    assert_eq!(point_filtered.total, 3, "知识点过滤应包含后代知识点");
    assert!(point_filtered
        .items
        .iter()
        .all(|item| item.course_id == "c1"));

    let note_filtered = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            note_id: Some("n3".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("笔记过滤失败");
    assert_eq!(note_filtered.total, 1);
    assert_eq!(note_filtered.items[0].card_id, "card-d");

    let keyword_filtered = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            keyword: Some("HANDSHAKE".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("关键字过滤失败");
    assert_eq!(keyword_filtered.total, 2, "关键字应 ASCII 大小写不敏感");
    let mut keyword_ids: Vec<&str> = keyword_filtered
        .items
        .iter()
        .map(|item| item.card_id.as_str())
        .collect();
    keyword_ids.sort();
    assert_eq!(keyword_ids, vec!["card-a", "card-c"]);

    let trimmed_keyword = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            keyword: Some("  handshake  ".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("关键字 trim 失败");
    assert_eq!(trimmed_keyword.total, 2);

    let blank_keyword = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            keyword: Some("   ".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("空白关键字忽略失败");
    assert_eq!(blank_keyword.total, 4);

    let percent_keyword = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            keyword: Some("100%".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("特殊字符关键字失败");
    assert_eq!(percent_keyword.total, 1);
    assert_eq!(percent_keyword.items[0].card_id, "card-d");

    let combined = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            status: Some("active".to_string()),
            phase: Some("new".to_string()),
            course_id: Some("c1".to_string()),
            note_id: Some("n1".to_string()),
            keyword: Some("handshake".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect("组合过滤失败");
    assert_eq!(combined.total, 1);
    assert_eq!(combined.items[0].card_id, "card-a");

    let bad_status = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            status: Some("deleted".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect_err("非法状态应失败");
    assert!(bad_status.starts_with("REVIEW_REQUEST_INVALID:"));

    let bad_phase = list_review_cards_at(
        &conn,
        &ListReviewCardsInput {
            phase: Some("suspended".to_string()),
            ..ListReviewCardsInput::default()
        },
    )
    .expect_err("非法阶段应失败");
    assert!(bad_phase.starts_with("REVIEW_REQUEST_INVALID:"));
}

#[test]
fn resync_review_cards_scans_all_or_single_note_and_preserves_progress() {
    let conn = base_conn();
    insert_note(&conn, "n1", "问题一 :: 答案一 #card");
    insert_note(&conn, "n2", "问题二 :: 答案二 #card");

    let first = resync_review_cards_at(&conn, &ResyncReviewCardsInput::default(), now())
        .expect("全量重建失败");
    assert_eq!(first.note_id, None);
    assert_eq!(first.notes_scanned, 2);
    assert_eq!(first.cards_created, 2);
    assert_eq!(first.cards_updated, 0);
    assert_eq!(first.cards_orphaned, 0);
    assert_eq!(first.cards_restored, 0);
    assert_eq!(first.orphans_purged, 0);

    let card1: String = conn
        .query_row(
            "SELECT id FROM review_cards WHERE note_id = 'n1' AND status = 'active'",
            [],
            |row| row.get(0),
        )
        .expect("读取卡片失败");
    let card2: String = conn
        .query_row(
            "SELECT id FROM review_cards WHERE note_id = 'n2' AND status = 'active'",
            [],
            |row| row.get(0),
        )
        .expect("读取卡片失败");
    conn.execute(
        "UPDATE review_states
         SET phase = 'review', due_at = ?1, last_reviewed_at = ?2,
             stability = 3.0, stability_fast = 4.0, difficulty = 5.0,
             interval_days = 4.0, reps = 7, lapses = 2
         WHERE card_id = ?3",
        params![
            (now() + Duration::days(4)).to_rfc3339(),
            (now() - Duration::days(1)).to_rfc3339(),
            card1
        ],
    )
    .expect("设置进度失败");
    let state1_before = load_state(&conn, &card1);
    let state2_before = load_state(&conn, &card2);

    let full_again = resync_review_cards_at(&conn, &ResyncReviewCardsInput::default(), now())
        .expect("重复全量重建失败");
    assert_eq!(full_again.note_id, None);
    assert_eq!(full_again.notes_scanned, 2);
    assert_eq!(full_again.cards_created, 0);
    assert_eq!(full_again.cards_updated, 2);
    assert_eq!(full_again.cards_orphaned, 0);
    assert_eq!(full_again.cards_restored, 0);
    assert_eq!(load_state(&conn, &card1), state1_before, "重建不得重置进度");
    assert_eq!(load_state(&conn, &card2), state2_before);

    let single = resync_review_cards_at(
        &conn,
        &ResyncReviewCardsInput {
            note_id: Some("  n2  ".to_string()),
        },
        now(),
    )
    .expect("单笔记重建失败");
    assert_eq!(single.note_id.as_deref(), Some("n2"));
    assert_eq!(single.notes_scanned, 1);
    assert_eq!(single.cards_created, 0);
    assert_eq!(single.cards_updated, 1);
    assert_eq!(single.cards_orphaned, 0);
    assert_eq!(single.cards_restored, 0);
    assert_eq!(load_state(&conn, &card1), state1_before);
    assert_eq!(load_state(&conn, &card2), state2_before);

    let blank_note = resync_review_cards_at(
        &conn,
        &ResyncReviewCardsInput {
            note_id: Some("   ".to_string()),
        },
        now(),
    )
    .expect("空白 noteId 应按全量处理");
    assert_eq!(blank_note.note_id, None);
    assert_eq!(blank_note.notes_scanned, 2);
}

#[test]
fn purge_orphaned_review_cards_handles_retention_zero_and_cascade() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    insert_card_with_state(
        &conn,
        "active",
        "n1",
        "basic",
        0,
        0,
        "review",
        Some(now()),
        "fsrs-7",
        "active",
    );
    insert_card_with_state(
        &conn,
        "recent",
        "n1",
        "basic",
        0,
        1,
        "new",
        None,
        "fsrs-7",
        "orphaned",
    );
    insert_card_with_state(
        &conn,
        "old",
        "n1",
        "basic",
        0,
        2,
        "new",
        None,
        "fsrs-7",
        "orphaned",
    );
    conn.execute(
        "UPDATE review_cards SET orphaned_at = ?1 WHERE id = 'recent'",
        params![(now() - Duration::days(10)).to_rfc3339()],
    )
    .expect("设置近期孤儿时间失败");
    conn.execute(
        "UPDATE review_cards SET orphaned_at = ?1 WHERE id = 'old'",
        params![(now() - Duration::days(31)).to_rfc3339()],
    )
    .expect("设置过期孤儿时间失败");
    insert_log(&conn, "log-active", "active", "req-active");
    insert_log(&conn, "log-old", "old", "req-old");

    ORPHAN_CARDS.save(&conn, 60, now()).unwrap();
    let extended =
        purge_orphaned_review_cards_at(&conn, &PurgeOrphanedReviewCardsInput::default(), now())
            .expect("自定义期限清理失败");
    assert_eq!(extended.purged_cards, 0);
    assert!(card_exists(&conn, "old"));
    ORPHAN_CARDS.save(&conn, 30, now()).unwrap();

    let default_purge =
        purge_orphaned_review_cards_at(&conn, &PurgeOrphanedReviewCardsInput::default(), now())
            .expect("默认清理失败");
    assert_eq!(default_purge.purged_cards, 1);
    assert!(!card_exists(&conn, "old"));
    assert!(!state_exists(&conn, "old"));
    assert!(!log_exists(&conn, "old"));
    assert!(card_exists(&conn, "recent"));
    assert!(state_exists(&conn, "recent"));
    assert!(card_exists(&conn, "active"));
    assert!(state_exists(&conn, "active"));
    assert!(log_exists(&conn, "active"));
    assert_eq!(load_state(&conn, "active").reps, 1);

    let invalid = purge_orphaned_review_cards_at(
        &conn,
        &PurgeOrphanedReviewCardsInput {
            older_than_days: Some(-1),
        },
        now(),
    )
    .expect_err("负天数应失败");
    assert!(invalid.starts_with("REVIEW_REQUEST_INVALID:"));
    assert!(card_exists(&conn, "recent"));
    assert!(card_exists(&conn, "active"));

    let explicit_30 = purge_orphaned_review_cards_at(
        &conn,
        &PurgeOrphanedReviewCardsInput {
            older_than_days: Some(30),
        },
        now(),
    )
    .expect("显式 30 天清理失败");
    assert_eq!(explicit_30.purged_cards, 0);
    assert!(card_exists(&conn, "recent"));

    let purge_all = purge_orphaned_review_cards_at(
        &conn,
        &PurgeOrphanedReviewCardsInput {
            older_than_days: Some(0),
        },
        now(),
    )
    .expect("清理全部孤儿失败");
    assert_eq!(purge_all.purged_cards, 1);
    assert!(!card_exists(&conn, "recent"));
    assert!(!state_exists(&conn, "recent"));
    assert!(card_exists(&conn, "active"));
    assert!(state_exists(&conn, "active"));
    assert!(log_exists(&conn, "active"));

    let remaining_orphans: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM review_cards WHERE status = 'orphaned'",
            [],
            |row| row.get(0),
        )
        .expect("统计剩余孤儿失败");
    assert_eq!(remaining_orphans, 0);
    let remaining_cards: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_cards", [], |row| row.get(0))
        .expect("统计剩余卡片失败");
    assert_eq!(remaining_cards, 1);
    let remaining_states: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_states", [], |row| row.get(0))
        .expect("统计剩余状态失败");
    assert_eq!(remaining_states, 1);
    let remaining_logs: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_logs", [], |row| row.get(0))
        .expect("统计剩余日志失败");
    assert_eq!(remaining_logs, 1);
}

#[test]
fn maintenance_dtos_use_camel_case_inputs_and_reject_unknown_fields() {
    let list_input: ListReviewCardsInput = serde_json::from_str(
        r#"{"status":"active","phase":"review","courseId":"c1","knowledgePointId":"kp1","noteId":"n1","keyword":"tcp","limit":20,"offset":40}"#,
    )
    .expect("解析卡片列表入参失败");
    assert_eq!(list_input.status.as_deref(), Some("active"));
    assert_eq!(list_input.phase.as_deref(), Some("review"));
    assert_eq!(list_input.course_id.as_deref(), Some("c1"));
    assert_eq!(list_input.knowledge_point_id.as_deref(), Some("kp1"));
    assert_eq!(list_input.note_id.as_deref(), Some("n1"));
    assert_eq!(list_input.keyword.as_deref(), Some("tcp"));
    assert_eq!(list_input.limit, Some(20));
    assert_eq!(list_input.offset, Some(40));
    assert_eq!(
        serde_json::from_str::<ListReviewCardsInput>("{}")
            .expect("解析空列表入参失败")
            .limit,
        None
    );
    assert!(
        serde_json::from_str::<ListReviewCardsInput>(r#"{"course_id":"c1"}"#).is_err()
    );
    assert!(
        serde_json::from_str::<ListReviewCardsInput>(r#"{"status":"active","extra":1}"#).is_err()
    );

    let resync: ResyncReviewCardsInput =
        serde_json::from_str(r#"{"noteId":"n1"}"#).expect("解析重建入参失败");
    assert_eq!(resync.note_id.as_deref(), Some("n1"));
    assert_eq!(
        serde_json::from_str::<ResyncReviewCardsInput>("{}")
            .expect("解析空重建入参失败")
            .note_id,
        None
    );
    assert!(
        serde_json::from_str::<ResyncReviewCardsInput>(r#"{"note_id":"n1"}"#).is_err()
    );
    assert!(
        serde_json::from_str::<ResyncReviewCardsInput>(r#"{"noteId":"n1","extra":1}"#).is_err()
    );

    let purge: PurgeOrphanedReviewCardsInput =
        serde_json::from_str(r#"{"olderThanDays":30}"#).expect("解析清理入参失败");
    assert_eq!(purge.older_than_days, Some(30));
    assert_eq!(
        serde_json::from_str::<PurgeOrphanedReviewCardsInput>("{}")
            .expect("解析空清理入参失败")
            .older_than_days,
        None
    );
    assert!(serde_json::from_str::<PurgeOrphanedReviewCardsInput>(
        r#"{"older_than_days":30}"#
    )
    .is_err());
    assert!(serde_json::from_str::<PurgeOrphanedReviewCardsInput>(
        r#"{"olderThanDays":30,"extra":1}"#
    )
    .is_err());
}

fn insert_log_row(
    conn: &Connection,
    log_id: &str,
    card_id: &str,
    request_id: &str,
    rating: i64,
    phase_before: &str,
    reviewed_at: &str,
    day_key: &str,
    state_before: Option<&str>,
) {
    conn.execute(
        "INSERT INTO review_logs
            (id, card_id, request_id, session_id, rating, phase_before, phase_after,
             reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
             state_before, state_after, model_version, parameters_hash)
         VALUES (?1, ?2, ?3, NULL, ?4, ?5, 'review', ?6, ?7, 0.0, 1.0, NULL,
                 ?8, '{}', 'fsrs-7', 'hash')",
        params![
            log_id,
            card_id,
            request_id,
            rating,
            phase_before,
            reviewed_at,
            day_key,
            state_before
        ],
    )
    .expect("插入完整复习日志失败");
}

#[test]
fn get_review_stats_command_returns_filled_daily_forecast_phase_counts_and_validates_days() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    insert_card_with_state(
        &conn,
        "c2",
        "n1",
        "basic",
        0,
        1,
        "review",
        Some(utc("2026-12-20T02:00:00Z")),
        "fsrs-7",
        "active",
    );
    insert_card_with_state(
        &conn,
        "c3",
        "n1",
        "basic",
        0,
        2,
        "learning",
        Some(utc("2026-12-21T02:00:00Z")),
        "fsrs-7",
        "active",
    );
    insert_card_with_state(
        &conn,
        "c4",
        "n1",
        "basic",
        0,
        3,
        "relearning",
        Some(utc("2026-12-26T04:00:00Z")),
        "fsrs-7",
        "active",
    );
    insert_card_with_state(
        &conn,
        "c5",
        "n1",
        "basic",
        0,
        4,
        "review",
        Some(utc("2026-12-20T02:00:00Z")),
        "fsrs-7",
        "orphaned",
    );
    active_new_card(&conn, "c6", "n1", 5);

    insert_log_row(
        &conn,
        "l1",
        "c2",
        "r1",
        3,
        "new",
        "2026-12-20T03:00:00Z",
        "2026-12-20",
        None,
    );
    insert_log_row(
        &conn,
        "l2",
        "c2",
        "r2",
        1,
        "review",
        "2026-12-20T03:10:00Z",
        "2026-12-20",
        None,
    );
    insert_log_row(
        &conn,
        "l3",
        "c3",
        "r3",
        2,
        "learning",
        "2026-12-20T03:20:00Z",
        "2026-12-20",
        None,
    );
    insert_log_row(
        &conn,
        "l4",
        "c4",
        "r4",
        4,
        "review",
        "2026-12-18T03:00:00Z",
        "2026-12-18",
        None,
    );
    insert_log_row(
        &conn,
        "l5",
        "c4",
        "r5",
        1,
        "review",
        "2026-12-10T03:00:00Z",
        "2026-12-10",
        None,
    );

    let stats = get_review_stats_at(&conn, None, now(), fixed_tz()).expect("读取统计失败");
    assert_eq!(stats.days, 30);
    assert_eq!(stats.daily.len(), 30);
    assert_eq!(stats.daily.first().expect("缺少首日").day_key, "2026-11-21");
    assert_eq!(stats.daily.last().expect("缺少末日").day_key, "2026-12-20");
    let today = stats.daily.last().expect("缺少末日");
    assert_eq!(today.reviewed_total, 3);
    assert_eq!(today.new_learned, 1);
    assert_eq!(today.review_done, 1);
    assert_eq!(today.learning_reviews, 1);
    assert_eq!(today.again_count, 1);
    assert_eq!(today.again_rate, Some(1.0 / 3.0));

    let older = stats
        .daily
        .iter()
        .find(|item| item.day_key == "2026-12-10")
        .expect("30 天区间缺少 12-10");
    assert_eq!(older.reviewed_total, 1);
    assert_eq!(older.again_count, 1);
    assert_eq!(older.again_rate, Some(1.0));
    let empty_day = stats
        .daily
        .iter()
        .find(|item| item.day_key == "2026-12-19")
        .expect("30 天区间缺少 12-19");
    assert_eq!(empty_day.reviewed_total, 0);
    assert_eq!(empty_day.again_rate, None);

    let forecast_keys: Vec<&str> = stats.forecast.iter().map(|d| d.day_key.as_str()).collect();
    assert_eq!(
        forecast_keys,
        vec![
            "2026-12-20",
            "2026-12-21",
            "2026-12-22",
            "2026-12-23",
            "2026-12-24",
            "2026-12-25",
            "2026-12-26"
        ]
    );
    let forecast_counts: Vec<i64> = stats.forecast.iter().map(|d| d.due_count).collect();
    assert_eq!(forecast_counts, vec![1, 1, 0, 0, 0, 0, 1]);
    assert_eq!(stats.phase_counts.new, 2);
    assert_eq!(stats.phase_counts.learning, 1);
    assert_eq!(stats.phase_counts.relearning, 1);
    assert_eq!(stats.phase_counts.review, 1);
    assert_eq!(stats.phase_counts.orphaned, 1);

    let week = get_review_stats_at(&conn, Some(7), now(), fixed_tz()).expect("读取 7 天统计失败");
    assert_eq!(week.days, 7);
    assert_eq!(week.daily.len(), 7);
    assert_eq!(week.daily.first().expect("缺少首日").day_key, "2026-12-14");
    assert_eq!(
        week.daily
            .iter()
            .filter(|item| item.day_key == "2026-12-10")
            .count(),
        0
    );
    let year =
        get_review_stats_at(&conn, Some(365), now(), fixed_tz()).expect("读取 365 天统计失败");
    assert_eq!(year.days, 365);
    assert_eq!(year.daily.len(), 365);
    assert_eq!(year.daily.first().expect("缺少首日").day_key, "2025-12-21");

    for invalid in [-1_i64, 0, 6, 366, 1000] {
        let error = get_review_stats_at(&conn, Some(invalid), now(), fixed_tz())
            .expect_err("非法 days 应报错");
        assert!(
            error.starts_with("REVIEW_VALIDATION_FAILED:"),
            "unexpected error for {invalid}: {error}"
        );
    }

    let json = serde_json::to_value(&stats).expect("序列化统计结果失败");
    let today_json = &json["daily"][29];
    assert!(today_json.get("day_key").is_some());
    assert!(today_json.get("reviewed_total").is_some());
    assert!(today_json.get("again_rate").is_some());
    assert!(today_json.get("dayKey").is_none());
    assert!(json["forecast"][0].get("due_count").is_some());
    assert!(json["phase_counts"].get("orphaned").is_some());
    assert!(json["phase_counts"].get("learning").is_some());

    let input: GetReviewStatsInput =
        serde_json::from_str(r#"{"days":90}"#).expect("解析统计入参失败");
    assert_eq!(input.days, Some(90));
    assert_eq!(
        serde_json::from_str::<GetReviewStatsInput>("{}")
            .expect("解析默认统计入参失败")
            .days,
        None
    );
    assert!(serde_json::from_str::<GetReviewStatsInput>(r#"{"days":7,"extra":1}"#).is_err());
}

#[test]
fn undo_restores_review_snapshot_keeps_earlier_log_and_rolls_back_today_counts() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let t0 = now();
    let first_request = Uuid::new_v4().to_string();
    let first = submit_review_at(&conn, &submit_input("c1", 3, &first_request), t0, fixed_tz())
        .expect("首次提交失败");
    assert_eq!(first.phase, "review");
    let state_after_first = load_state(&conn, "c1");

    let t1 = t0 + Duration::seconds(30);
    let second_request = Uuid::new_v4().to_string();
    let second =
        submit_review_at(&conn, &submit_input("c1", 4, &second_request), t1, fixed_tz())
            .expect("第二次提交失败");
    assert_eq!(second.phase, "review");
    assert_eq!(second.today.new_done, 1);
    assert_eq!(second.today.review_done, 1);
    assert_eq!(count_logs(&conn), 2);
    let state_after_second = load_state(&conn, "c1");
    assert_eq!(state_after_second.reps, 2);

    let undo_at = t1 + Duration::seconds(10);
    let undo = undo_last_review_at(&conn, "c1", undo_at, fixed_tz()).expect("撤销失败");
    assert_eq!(undo.card_id, "c1");
    assert_eq!(undo.phase, "review");
    assert_eq!(undo.due_at, state_after_first.due_at);
    assert_eq!(undo.today.new_done, 1);
    assert_eq!(undo.today.review_done, 0);
    assert_eq!(undo.today.new_remaining, 19);
    assert_eq!(undo.today.review_remaining, 200);

    let restored = load_state(&conn, "c1");
    assert_eq!(restored.phase, state_after_first.phase);
    assert_eq!(restored.due_at, state_after_first.due_at);
    assert_eq!(restored.last_reviewed_at, state_after_first.last_reviewed_at);
    assert_eq!(restored.stability, state_after_first.stability);
    assert_eq!(restored.stability_fast, state_after_first.stability_fast);
    assert_eq!(restored.difficulty, state_after_first.difficulty);
    assert_eq!(restored.interval_days, state_after_first.interval_days);
    assert_eq!(restored.reps, 1);
    assert_eq!(restored.lapses, state_after_first.lapses);
    assert_eq!(restored.model_version, state_after_first.model_version);
    assert_eq!(restored.updated_at, undo_at.to_rfc3339());

    assert_eq!(count_logs(&conn), 1);
    let remaining_request: String = conn
        .query_row("SELECT request_id FROM review_logs", [], |row| row.get(0))
        .expect("读取剩余日志失败");
    assert_eq!(remaining_request, first_request);

    let overview = get_review_overview_at(&conn, undo_at, fixed_tz()).expect("读取概览失败");
    assert_eq!(overview.today.new_done, 1);
    assert_eq!(overview.today.review_done, 0);
}

#[test]
fn undo_restores_learning_snapshot_without_touching_earlier_logs() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let t0 = now();
    let first_request = Uuid::new_v4().to_string();
    let first = submit_review_at(&conn, &submit_input("c1", 1, &first_request), t0, fixed_tz())
        .expect("Again 提交失败");
    assert_eq!(first.phase, "learning");
    let learning_state = load_state(&conn, "c1");
    assert_eq!(learning_state.phase, "learning");

    let t1 = t0 + Duration::seconds(20);
    let second_request = Uuid::new_v4().to_string();
    let second =
        submit_review_at(&conn, &submit_input("c1", 3, &second_request), t1, fixed_tz())
            .expect("学习卡提交失败");
    assert_eq!(second.phase, "review");
    assert_eq!(count_logs(&conn), 2);

    let undo = undo_last_review_at(&conn, "c1", t1 + Duration::seconds(5), fixed_tz())
        .expect("撤销学习卡失败");
    assert_eq!(undo.phase, "learning");
    assert_eq!(undo.due_at, learning_state.due_at);
    assert_eq!(undo.today.new_done, 1);
    assert_eq!(undo.today.review_done, 0);

    let restored = load_state(&conn, "c1");
    assert_eq!(restored.phase, "learning");
    assert_eq!(restored.due_at, learning_state.due_at);
    assert_eq!(restored.last_reviewed_at, learning_state.last_reviewed_at);
    assert_eq!(restored.stability, learning_state.stability);
    assert_eq!(restored.stability_fast, learning_state.stability_fast);
    assert_eq!(restored.difficulty, learning_state.difficulty);
    assert_eq!(restored.interval_days, learning_state.interval_days);
    assert_eq!(restored.reps, 1);
    assert_eq!(restored.model_version, "fsrs-7");

    assert_eq!(count_logs(&conn), 1);
    let remaining_request: String = conn
        .query_row("SELECT request_id FROM review_logs", [], |row| row.get(0))
        .expect("读取剩余日志失败");
    assert_eq!(remaining_request, first_request);
}

#[test]
fn undo_with_null_state_before_restores_empty_new_state() {
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let t0 = now();
    let request = Uuid::new_v4().to_string();
    let submitted = submit_review_at(&conn, &submit_input("c1", 3, &request), t0, fixed_tz())
        .expect("提交失败");
    assert_eq!(submitted.phase, "review");
    assert_eq!(submitted.today.new_done, 1);

    let undo_at = t0 + Duration::seconds(300);
    let undo = undo_last_review_at(&conn, "c1", undo_at, fixed_tz()).expect("边界撤销失败");
    assert_eq!(undo.card_id, "c1");
    assert_eq!(undo.phase, "new");
    assert_eq!(undo.due_at, None);
    assert_eq!(undo.today.new_done, 0);
    assert_eq!(undo.today.new_remaining, 20);
    assert_eq!(undo.today.new_available, 1);
    assert_eq!(undo.today.review_done, 0);

    let restored = load_state(&conn, "c1");
    assert_eq!(restored.phase, "new");
    assert_eq!(restored.due_at, None);
    assert_eq!(restored.last_reviewed_at, None);
    assert_eq!(restored.stability, None);
    assert_eq!(restored.stability_fast, None);
    assert_eq!(restored.difficulty, None);
    assert_eq!(restored.interval_days, 0.0);
    assert_eq!(restored.reps, 0);
    assert_eq!(restored.lapses, 0);
    assert_eq!(restored.model_version, "fsrs-7");
    assert_eq!(restored.updated_at, undo_at.to_rfc3339());
    assert_eq!(count_logs(&conn), 0);
}

#[test]
fn undo_rejects_timeout_orphan_missing_card_no_log_and_corrupt_snapshot() {
    // 超时 300001ms：拒绝且状态、日志、今日计数不变。
    let conn = base_conn();
    insert_note(&conn, "n1", "");
    active_new_card(&conn, "c1", "n1", 0);
    let t0 = now();
    let request = Uuid::new_v4().to_string();
    submit_review_at(&conn, &submit_input("c1", 3, &request), t0, fixed_tz())
        .expect("提交失败");
    let state_before_timeout = load_state(&conn, "c1");
    let error = undo_last_review_at(
        &conn,
        "c1",
        t0 + Duration::milliseconds(300_001),
        fixed_tz(),
    )
    .expect_err("超过 300 秒应拒绝");
    assert_eq!(error, "REVIEW_UNDO_NOT_ALLOWED: 仅可撤销 5 分钟内最近一次评分");
    assert_eq!(count_logs(&conn), 1);
    assert_eq!(load_state(&conn, "c1").phase, "review");
    assert_eq!(load_state(&conn, "c1").updated_at, state_before_timeout.updated_at);
    let overview = get_review_overview_at(&conn, t0 + Duration::seconds(301), fixed_tz())
        .expect("读取概览失败");
    assert_eq!(overview.today.new_done, 1);

    // 未来时间也拒绝。
    let future_error = undo_last_review_at(&conn, "c1", t0 - Duration::seconds(1), fixed_tz())
        .expect_err("评分时间晚于 now 应拒绝");
    assert!(future_error.starts_with("REVIEW_UNDO_NOT_ALLOWED:"));

    // 孤儿卡拒绝。
    conn.execute(
        "UPDATE review_cards SET status = 'orphaned', orphaned_at = '2026-12-20T04:00:01Z' WHERE id = 'c1'",
        [],
    )
    .expect("更新孤儿状态失败");
    let orphan_error =
        undo_last_review_at(&conn, "c1", t0 + Duration::seconds(1), fixed_tz())
            .expect_err("孤儿卡应拒绝");
    assert!(orphan_error.starts_with("REVIEW_CARD_ORPHANED:"));
    assert_eq!(count_logs(&conn), 1);

    // 不存在的卡。
    let missing_error =
        undo_last_review_at(&conn, "missing", t0, fixed_tz()).expect_err("不存在卡应拒绝");
    assert!(missing_error.starts_with("REVIEW_CARD_NOT_FOUND:"));
    let empty_error = undo_last_review_at(&conn, "   ", t0, fixed_tz()).expect_err("空 ID 应拒绝");
    assert!(empty_error.starts_with("REVIEW_REQUEST_INVALID:"));

    // 无日志的 active 卡。
    active_new_card(&conn, "c2", "n1", 1);
    let no_log_error =
        undo_last_review_at(&conn, "c2", t0 + Duration::seconds(1), fixed_tz())
            .expect_err("无日志应拒绝");
    assert_eq!(
        no_log_error,
        "REVIEW_UNDO_NOT_ALLOWED: 仅可撤销 5 分钟内最近一次评分"
    );

    // JSON 快照损坏拒绝，不部分恢复、不删日志。
    active_new_card(&conn, "c3", "n1", 2);
    conn.execute(
        "UPDATE review_states
         SET phase = 'review', due_at = '2026-12-21T04:00:00+00:00',
             last_reviewed_at = '2026-12-20T04:00:00+00:00',
             stability = 3.0, stability_fast = 4.0, difficulty = 5.0,
             interval_days = 1.0, reps = 1, lapses = 0
         WHERE card_id = 'c3'",
        [],
    )
    .expect("构造 review 状态失败");
    insert_log_row(
        &conn,
        "bad-log",
        "c3",
        "req-bad",
        3,
        "review",
        "2026-12-20T04:00:00+00:00",
        "2026-12-20",
        Some("{not-json"),
    );
    let corrupt_error =
        undo_last_review_at(&conn, "c3", t0 + Duration::seconds(5), fixed_tz())
            .expect_err("损坏快照应拒绝");
    assert!(corrupt_error.starts_with("REVIEW_UNDO_NOT_ALLOWED:"), "{corrupt_error}");
    assert!(corrupt_error.contains("快照损坏"), "{corrupt_error}");
    assert_eq!(load_state(&conn, "c3").phase, "review");
    assert_eq!(load_state(&conn, "c3").reps, 1);
    let bad_log_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM review_logs WHERE id = 'bad-log')",
            [],
            |row| row.get(0),
        )
        .expect("查询坏日志失败");
    assert!(bad_log_exists);

    // 语义损坏（缺字段但 JSON 合法）同样拒绝。
    conn.execute(
        "UPDATE review_logs SET state_before = '{\"phase\":\"review\"}' WHERE id = 'bad-log'",
        [],
    )
    .expect("更新坏快照失败");
    let semantic_error =
        undo_last_review_at(&conn, "c3", t0 + Duration::seconds(5), fixed_tz())
            .expect_err("字段缺失快照应拒绝");
    assert!(semantic_error.starts_with("REVIEW_UNDO_NOT_ALLOWED:"), "{semantic_error}");
    assert_eq!(count_logs(&conn), 2);
}
