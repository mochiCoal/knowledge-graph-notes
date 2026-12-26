//! E5 掌握度命令 / 队列集成与 100 / 500 节点查询耗时抽样。

use std::time::Instant;

use chrono::{Duration, Utc};
use rusqlite::{Connection, params};
use serde_json::json;

use crate::commands::review::{
    get_course_mastery_at, get_point_mastery_detail_at, get_review_queue_scoped_at,
};
use crate::db::run_migrations;
use crate::models::mastery::{
    GetCourseMasteryInput, GetPointMasteryDetailInput, MasteryScope, MasteryStatus,
};
use crate::models::review::GetReviewQueueInput;
use crate::test_support::{
    FIXTURE_CARD_A_DUE, FIXTURE_CARD_B_NEW, FIXTURE_CARD_OS_NEW, FIXTURE_COURSE_DS,
    FIXTURE_KP_LINEAR, FIXTURE_KP_LINKED, FIXTURE_WINDOW_DAYS, fixture_now, fixture_timezone,
    seed_standard_fixture,
};

fn fixture_conn() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    seed_standard_fixture(&conn).expect("写入标准夹具失败");
    conn
}

#[test]
fn command_mastery_and_scoped_queue_integration() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();

    let course = get_course_mastery_at(&conn, FIXTURE_COURSE_DS, false, now, tz)
        .expect("课程掌握度查询失败");
    assert_eq!(course.scope, MasteryScope::Direct);
    assert_eq!(course.points.len(), 3);
    let linked = course
        .points
        .iter()
        .find(|p| p.point_id == FIXTURE_KP_LINKED)
        .expect("缺少链表摘要");
    assert_eq!(linked.status, MasteryStatus::NeedsConsolidation);
    assert_eq!(linked.evidence.active_card_count, 3);
    assert_eq!(linked.evidence.due_card_count, 1);
    assert_eq!(linked.evidence.total_reviews, 8);
    assert_eq!(linked.evidence.recent_reviews, 7);
    assert_eq!(linked.evidence.recent_again_count, 2);

    let detail = get_point_mastery_detail_at(&conn, FIXTURE_KP_LINKED, false, now, tz)
        .expect("知识点掌握度详情查询失败");
    assert_eq!(detail.summary.point_id, FIXTURE_KP_LINKED);
    assert_eq!(detail.summary.status, MasteryStatus::NeedsConsolidation);
    assert_eq!(
        detail.daily.iter().map(|d| d.day_key.as_str()).collect::<Vec<_>>(),
        FIXTURE_WINDOW_DAYS.to_vec()
    );
    assert_eq!(detail.weak_cards.len(), 1);
    assert_eq!(detail.weak_cards[0].recent_again_count, 2);
    assert_eq!(detail.due_cards.len(), 1);
    assert_eq!(detail.due_cards[0].card_id, FIXTURE_CARD_A_DUE);

    // 子树详情：根节点合并子节点卡片且不重复计数
    let root_detail = get_point_mastery_detail_at(&conn, FIXTURE_KP_LINEAR, true, now, tz)
        .expect("子树详情查询失败");
    assert_eq!(root_detail.summary.evidence.active_card_count, 3);
    assert_eq!(root_detail.summary.evidence.total_reviews, 8);
    assert_eq!(root_detail.summary.status, MasteryStatus::NeedsConsolidation);
    assert_eq!(root_detail.due_cards.len(), 1);

    // 全局队列保持原样
    let global = get_review_queue_scoped_at(&conn, Some(50), None, false, now, tz)
        .expect("全局队列查询失败");
    let global_ids: Vec<&str> = global.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(
        global_ids,
        vec![FIXTURE_CARD_A_DUE, FIXTURE_CARD_OS_NEW, FIXTURE_CARD_B_NEW]
    );
    assert_eq!(global.counts.due_review, 1);
    assert_eq!(global.counts.new_available, 2);
    assert!(global.scope.is_none());

    // 直属作用域
    let linked_queue = get_review_queue_scoped_at(
        &conn,
        Some(50),
        Some(FIXTURE_KP_LINKED),
        false,
        now,
        tz,
    )
    .expect("知识点作用域队列查询失败");
    let linked_ids: Vec<&str> = linked_queue.items.iter().map(|item| item.card_id.as_str()).collect();
    assert_eq!(linked_ids, vec![FIXTURE_CARD_A_DUE, FIXTURE_CARD_B_NEW]);
    assert_eq!(linked_queue.counts.due_review, 1);
    assert_eq!(linked_queue.counts.new_available, 1);
    let scope = linked_queue.scope.expect("缺少作用域回显");
    assert_eq!(scope.knowledge_point_id, FIXTURE_KP_LINKED);
    assert!(!scope.include_descendants);

    // 子树作用域（线性表根）与直属作用域隔离
    let linear_subtree = get_review_queue_scoped_at(
        &conn,
        Some(50),
        Some(FIXTURE_KP_LINEAR),
        true,
        now,
        tz,
    )
    .expect("子树作用域队列查询失败");
    let subtree_ids: Vec<&str> = linear_subtree
        .items
        .iter()
        .map(|item| item.card_id.as_str())
        .collect();
    assert_eq!(subtree_ids, vec![FIXTURE_CARD_A_DUE, FIXTURE_CARD_B_NEW]);
    assert!(linear_subtree.scope.expect("缺少作用域回显").include_descendants);
    let linear_direct = get_review_queue_scoped_at(
        &conn,
        Some(50),
        Some(FIXTURE_KP_LINEAR),
        false,
        now,
        tz,
    )
    .expect("直属作用域队列查询失败");
    assert!(linear_direct.items.is_empty());
    assert!(linear_direct.next_due_at.is_none());

    // 错误分支
    let missing_course =
        get_course_mastery_at(&conn, "missing-course", false, now, tz).expect_err("缺失课程应报错");
    assert_eq!(missing_course, "COURSE_NOT_FOUND: 课程不存在或已删除");
    let missing_detail = get_point_mastery_detail_at(&conn, "missing-point", false, now, tz)
        .expect_err("缺失知识点应报错");
    assert_eq!(missing_detail, "MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除");
    let missing_scope =
        get_review_queue_scoped_at(&conn, None, Some("missing-point"), false, now, tz)
            .expect_err("缺失知识点作用域应报错");
    assert_eq!(missing_scope, "MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除");
    let invalid_scope =
        get_review_queue_scoped_at(&conn, None, None, true, now, tz).expect_err("非法作用域应报错");
    assert!(invalid_scope.starts_with("REVIEW_SCOPE_INVALID:"));
}

#[test]
fn mastery_inputs_use_camel_case_and_reject_unknown_fields() {
    let course: GetCourseMasteryInput =
        serde_json::from_value(json!({ "courseId": "c1", "includeDescendants": true, "now": "2026-12-21T02:00:00Z" }))
            .expect("解析课程掌握度入参失败");
    assert_eq!(course.course_id, "c1");
    assert_eq!(course.include_descendants, Some(true));
    assert_eq!(course.now.as_deref(), Some("2026-12-21T02:00:00Z"));
    assert!(serde_json::from_value::<GetCourseMasteryInput>(json!({ "courseId": "c1", "unknown": 1 })).is_err());

    let detail: GetPointMasteryDetailInput =
        serde_json::from_value(json!({ "pointId": "p1" })).expect("解析详情入参失败");
    assert_eq!(detail.point_id, "p1");
    assert_eq!(detail.include_descendants, None);
    assert!(serde_json::from_value::<GetPointMasteryDetailInput>(json!({ "point_id": "p1" })).is_err());

    let queue: GetReviewQueueInput = serde_json::from_value(
        json!({ "limit": 20, "knowledgePointId": "p1", "includeDescendants": true }),
    )
    .expect("解析队列入参失败");
    assert_eq!(queue.limit, Some(20));
    assert_eq!(queue.knowledge_point_id.as_deref(), Some("p1"));
    assert_eq!(queue.include_descendants, Some(true));
    assert!(serde_json::from_value::<GetReviewQueueInput>(json!({ "limit": 20, "bad": 1 })).is_err());
}

fn seed_scale_fixture(conn: &mut Connection, node_count: usize) {
    run_migrations(conn).expect("执行迁移失败");
    conn.execute(
        "INSERT INTO courses (id, name, description, created_at, updated_at)
         VALUES ('perf-course', '掌握度性能课程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    )
    .expect("插入性能课程失败");

    let tx = conn.transaction().expect("开启性能种子事务失败");
    {
        let mut point_stmt = tx
            .prepare(
                "INSERT INTO knowledge_points
                    (id, course_id, parent_id, title, description, created_at, updated_at)
                 VALUES (?1, 'perf-course', ?2, ?3, '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .expect("准备知识点插入失败");
        let mut note_stmt = tx
            .prepare(
                "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
                 VALUES (?1, ?2, ?3, '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .expect("准备笔记插入失败");
        let mut card_stmt = tx
            .prepare(
                "INSERT INTO review_cards
                    (id, note_id, kind, cloze_index, block_index, heading_path,
                     front_md, back_md, content_hash, front_hash, status, orphaned_at,
                     created_at, updated_at)
                 VALUES (?1, ?2, 'basic', 0, ?3, '', ?4, '答案', ?5, ?6, 'active', NULL,
                         '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            )
            .expect("准备卡片插入失败");
        let mut state_stmt = tx
            .prepare(
                "INSERT INTO review_states
                    (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
                     difficulty, interval_days, reps, lapses, model_version, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1.0, ?8, 0, 'fsrs-7', '2026-01-01T00:00:00Z')",
            )
            .expect("准备状态插入失败");
        let mut log_stmt = tx
            .prepare(
                "INSERT INTO review_logs
                    (id, card_id, request_id, session_id, rating, phase_before, phase_after,
                     reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                     state_before, state_after, model_version, parameters_hash)
                 VALUES (?1, ?2, ?3, NULL, ?4, 'review', 'review', ?5, ?6, 1.0, 1.0, 800,
                         NULL, '{}', 'fsrs-7', 'hash')",
            )
            .expect("准备日志插入失败");

        let now = Utc::now();
        for index in 0..node_count {
            let point_id = format!("kp-{index}");
            let parent_id = if index == 0 { None } else { Some("kp-0".to_string()) };
            point_stmt
                .execute(params![point_id, parent_id, format!("知识点 {index}")])
                .expect("插入性能知识点失败");

            let note_id = format!("note-{index}");
            note_stmt
                .execute(params![note_id, point_id, format!("笔记 {index}")])
                .expect("插入性能笔记失败");

            for card_offset in 0..3 {
                let card_id = format!("card-{index}-{card_offset}");
                let phase = if card_offset == 0 { "new" } else { "review" };
                let due_at = if phase == "new" {
                    None
                } else {
                    Some((now - Duration::hours(card_offset as i64)).to_rfc3339())
                };
                card_stmt
                    .execute(params![
                        card_id,
                        note_id,
                        card_offset as i64,
                        format!("问题 {index}-{card_offset}"),
                        format!("ch-{card_id}"),
                        format!("fh-{card_id}"),
                    ])
                    .expect("插入性能卡片失败");
                state_stmt
                    .execute(params![
                        card_id,
                        phase,
                        due_at,
                        if phase == "new" { None } else { due_at.clone() },
                        if phase == "new" { None } else { Some(3.0_f64) },
                        if phase == "new" { None } else { Some(4.0_f64) },
                        if phase == "new" { None } else { Some(5.0_f64) },
                        if phase == "new" { 0_i64 } else { 1_i64 },
                    ])
                    .expect("插入性能卡片状态失败");

                if phase != "new" {
                    for log_offset in 0..8 {
                        let reviewed = now - Duration::days((log_offset + 1) as i64);
                        let day_key = reviewed.format("%Y-%m-%d").to_string();
                        let rating = if log_offset % 4 == 0 { 1 } else { 3 };
                        log_stmt
                            .execute(params![
                                format!("log-{card_id}-{log_offset}"),
                                card_id,
                                format!("req-{card_id}-{log_offset}"),
                                rating,
                                reviewed.to_rfc3339(),
                                day_key,
                            ])
                            .expect("插入性能日志失败");
                    }
                }
            }
        }
    }
    tx.commit().expect("提交性能种子事务失败");
}

fn sample_query_timings(node_count: usize) {
    let mut conn = Connection::open_in_memory().expect("打开性能内存库失败");
    seed_scale_fixture(&mut conn, node_count);
    let now = Utc::now();
    let tz = fixture_timezone();

    let warm = get_course_mastery_at(&conn, "perf-course", true, now, tz)
        .expect("预热课程掌握度失败");
    assert_eq!(warm.points.len(), node_count);

    let course_start = Instant::now();
    let course = get_course_mastery_at(&conn, "perf-course", true, now, tz)
        .expect("子树课程掌握度查询失败");
    let course_ms = course_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(course.points.len(), node_count);
    assert_eq!(course.points[0].evidence.active_card_count, node_count as i64 * 3);

    let direct_start = Instant::now();
    let direct = get_course_mastery_at(&conn, "perf-course", false, now, tz)
        .expect("直属课程掌握度查询失败");
    let direct_ms = direct_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(direct.points.len(), node_count);

    let detail_start = Instant::now();
    let detail = get_point_mastery_detail_at(&conn, "kp-0", true, now, tz)
        .expect("子树详情查询失败");
    let detail_ms = detail_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(detail.summary.evidence.active_card_count, node_count as i64 * 3);
    assert_eq!(detail.daily.len(), 7);

    let own_detail_start = Instant::now();
    let own_detail = get_point_mastery_detail_at(&conn, "kp-0", false, now, tz)
        .expect("直属详情查询失败");
    let own_detail_ms = own_detail_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(own_detail.summary.evidence.active_card_count, 3);

    let queue_start = Instant::now();
    let scoped_queue = get_review_queue_scoped_at(&conn, Some(50), Some("kp-0"), true, now, tz)
        .expect("作用域队列查询失败");
    let queue_ms = queue_start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(scoped_queue.items.len(), 50);
    assert!(scoped_queue.counts.due_review > 0);
    assert_eq!(
        scoped_queue.scope.expect("缺少作用域回显").knowledge_point_id,
        "kp-0"
    );

    println!(
        "[mastery-perf] nodes={node_count} course_subtree={course_ms:.2}ms \
         course_direct={direct_ms:.2}ms point_subtree_detail={detail_ms:.2}ms \
         point_direct_detail={own_detail_ms:.2}ms scoped_queue={queue_ms:.2}ms"
    );
}

#[test]
fn mastery_query_perf_samples_100_and_500_nodes() {
    sample_query_timings(100);
    sample_query_timings(500);
}
