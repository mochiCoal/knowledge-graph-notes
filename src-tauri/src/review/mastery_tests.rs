use chrono::DateTime;
use rusqlite::{Connection, params};

use crate::models::mastery::{MasteryScope, MasteryStatus};
use crate::review::mastery::{
    MASTERY_CARD_LIST_LIMIT, MASTERY_WINDOW_DAYS, evaluate_mastery_status,
    get_course_mastery, get_point_mastery_detail, mastery_thresholds,
};
use crate::test_support::{
    FIXTURE_CARD_A_DUE, FIXTURE_CARD_A_FUTURE, FIXTURE_COURSE_DS, FIXTURE_COURSE_OS,
    FIXTURE_KP_ARRAY, FIXTURE_KP_LINEAR, FIXTURE_KP_LINKED, FIXTURE_KP_PROCESS, FIXTURE_NOTE_A,
    FIXTURE_NOTE_TRASH, FIXTURE_WINDOW_DAYS, fixture_day_key, fixture_now, fixture_timezone,
    seed_standard_fixture,
};

fn fixture_conn() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    seed_standard_fixture(&conn).expect("写入标准夹具失败");
    conn
}

fn insert_extra_card(
    conn: &Connection,
    id: &str,
    note_id: &str,
    phase: &str,
    due_at: Option<&str>,
    block_index: i64,
) {
    conn.execute(
        "INSERT INTO review_cards
            (id, note_id, kind, cloze_index, block_index, heading_path,
             front_md, back_md, content_hash, front_hash, status, orphaned_at,
             created_at, updated_at)
         VALUES (?1, ?2, 'basic', 0, ?6, '', ?3, '答案', ?4, ?5, 'active', NULL,
                 '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
        params![
            id,
            note_id,
            format!("正面-{id}"),
            format!("ch-{id}"),
            format!("fh-{id}"),
            block_index
        ],
    )
    .expect("插入额外卡片失败");
    let params_vec: Vec<Option<f64>> = if phase == "new" {
        vec![None, None, None]
    } else {
        vec![Some(1.0), Some(1.0), Some(5.0)]
    };
    let last_reviewed = if phase == "new" {
        None
    } else {
        due_at
    };
    let reps = if phase == "new" { 0 } else { 1 };
    let stability = params_vec[0];
    let stability_fast = params_vec[1];
    let difficulty = params_vec[2];
    conn.execute(
        "INSERT INTO review_states
            (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
             difficulty, interval_days, reps, lapses, model_version, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1.0, ?8, 0, 'fsrs-7',
                 '2026-12-01T00:00:00Z')",
        params![
            id,
            phase,
            due_at,
            last_reviewed,
            stability,
            stability_fast,
            difficulty,
            reps
        ],
    )
    .expect("插入额外卡片状态失败");
}

fn insert_extra_log(
    conn: &Connection,
    id: &str,
    card_id: &str,
    rating: i64,
    reviewed_at: &str,
) {
    let day_key = fixture_day_key(reviewed_at).expect("计算测试日志日 key 失败");
    conn.execute(
        "INSERT INTO review_logs
            (id, card_id, request_id, session_id, rating, phase_before, phase_after,
             reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
             state_before, state_after, model_version, parameters_hash)
         VALUES (?1, ?2, ?3, NULL, ?4, 'review', 'review', ?5, ?6, 1.0, 1.0, 1000,
                 NULL, '{}', 'fsrs-7', 'hash')",
        params![id, card_id, format!("req-{id}"), rating, reviewed_at, day_key],
    )
    .expect("插入额外日志失败");
}

#[test]
fn status_priority_and_threshold_boundaries_are_frozen() {
    let t = mastery_thresholds();
    assert_eq!(t.min_reviews_for_stable, 6);
    assert_eq!(t.recent_again_min, 2);
    assert_eq!(t.recent_again_force, 3);
    assert!((t.recent_again_ratio - 0.25).abs() < f64::EPSILON);
    assert_eq!(t.window_days, MASTERY_WINDOW_DAYS);

    // 1. 无卡片优先于一切
    assert_eq!(evaluate_mastery_status(0, 5, 100, 50, 10, &t), MasteryStatus::NoCards);
    // 2. 忘记 2/2 与 2/8（占比恰为 0.25）均需巩固；2/9 不足 25%
    assert_eq!(evaluate_mastery_status(1, 0, 2, 2, 2, &t), MasteryStatus::NeedsConsolidation);
    assert_eq!(evaluate_mastery_status(1, 0, 8, 8, 2, &t), MasteryStatus::NeedsConsolidation);
    assert_eq!(evaluate_mastery_status(1, 0, 9, 9, 2, &t), MasteryStatus::Stable);
    // 忘记 3 次强制巩固（即使占比不足 25%）
    assert_eq!(
        evaluate_mastery_status(1, 0, 20, 20, 3, &t),
        MasteryStatus::NeedsConsolidation
    );
    // 巩固优先于到期
    assert_eq!(
        evaluate_mastery_status(1, 1, 8, 8, 2, &t),
        MasteryStatus::NeedsConsolidation
    );
    // 3. 到期优先于样本不足
    assert_eq!(evaluate_mastery_status(1, 1, 0, 0, 0, &t), MasteryStatus::Due);
    // 4. 数据不足：活跃卡但总评分 < 6
    assert_eq!(evaluate_mastery_status(1, 0, 0, 0, 0, &t), MasteryStatus::Insufficient);
    assert_eq!(evaluate_mastery_status(1, 0, 5, 5, 1, &t), MasteryStatus::Insufficient);
    // 5. 稳定：总评分 >= 6、无到期、无近期遗忘阈值
    assert_eq!(evaluate_mastery_status(1, 0, 6, 6, 0, &t), MasteryStatus::Stable);
    assert_eq!(evaluate_mastery_status(1, 0, 6, 0, 0, &t), MasteryStatus::Stable);
}

#[test]
fn course_mastery_direct_and_subtree_use_unique_active_cards() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();

    let direct = get_course_mastery(&conn, FIXTURE_COURSE_DS, false, now, tz)
        .expect("查询直属课程掌握度失败");
    assert_eq!(direct.scope, MasteryScope::Direct);
    assert_eq!(direct.window_days, MASTERY_WINDOW_DAYS);
    assert_eq!(direct.computed_at, now.to_rfc3339());
    let ids: Vec<&str> = direct.points.iter().map(|p| p.point_id.as_str()).collect();
    assert_eq!(ids, vec![FIXTURE_KP_LINEAR, FIXTURE_KP_ARRAY, FIXTURE_KP_LINKED]);

    let linear = &direct.points[0];
    assert_eq!(linear.status, MasteryStatus::NoCards);
    assert_eq!(linear.evidence.active_card_count, 0);
    assert_eq!(linear.evidence.window_start_day, FIXTURE_WINDOW_DAYS[0]);
    assert_eq!(linear.evidence.window_end_day, FIXTURE_WINDOW_DAYS[6]);

    let array = &direct.points[1];
    assert_eq!(array.status, MasteryStatus::NoCards);
    assert_eq!(array.evidence.active_card_count, 0);
    assert_eq!(array.evidence.total_reviews, 0);

    let linked = &direct.points[2];
    assert_eq!(linked.status, MasteryStatus::NeedsConsolidation);
    assert_eq!(linked.depth, 1);
    assert_eq!(linked.evidence.active_card_count, 3);
    assert_eq!(linked.evidence.due_card_count, 1);
    assert_eq!(linked.evidence.new_card_count, 1);
    assert_eq!(linked.evidence.reviewed_card_count, 2);
    // 孤儿卡（2 条日志）与回收站卡片日志均不计入
    assert_eq!(linked.evidence.total_reviews, 8);
    assert_eq!(linked.evidence.recent_reviews, 7);
    assert_eq!(linked.evidence.recent_again_count, 2);
    assert!((linked.evidence.recent_again_rate - 2.0 / 7.0).abs() < 1e-9);
    assert_eq!(
        linked.evidence.last_reviewed_at.as_deref(),
        Some("2026-12-20T02:00:00Z")
    );

    let subtree = get_course_mastery(&conn, FIXTURE_COURSE_DS, true, now, tz)
        .expect("查询子树课程掌握度失败");
    assert_eq!(subtree.scope, MasteryScope::Subtree);
    let subtree_ids: Vec<&str> = subtree.points.iter().map(|p| p.point_id.as_str()).collect();
    assert_eq!(subtree_ids, ids);
    let root = &subtree.points[0];
    assert_eq!(root.status, MasteryStatus::NeedsConsolidation);
    // 线性表自身无卡 + 子树卡片恰好 3 张，不重复计数
    assert_eq!(root.evidence.active_card_count, 3);
    assert_eq!(root.evidence.total_reviews, 8);
    assert_eq!(&subtree.points[2], linked);

    let os = get_course_mastery(&conn, FIXTURE_COURSE_OS, false, now, tz)
        .expect("查询 OS 课程掌握度失败");
    assert_eq!(os.points.len(), 1);
    assert_eq!(os.points[0].point_id, FIXTURE_KP_PROCESS);
    assert_eq!(os.points[0].status, MasteryStatus::Insufficient);
    assert_eq!(os.points[0].evidence.active_card_count, 1);
    assert_eq!(os.points[0].evidence.new_card_count, 1);
    assert_eq!(os.points[0].evidence.total_reviews, 0);
}

#[test]
fn course_mastery_errors_and_trash_restore_take_effect() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();

    let missing_course = get_course_mastery(&conn, "missing-course", false, now, tz)
        .expect_err("不存在的课程应报错");
    assert!(missing_course.starts_with("COURSE_NOT_FOUND:"), "{missing_course}");

    let before = get_point_mastery_detail(&conn, FIXTURE_KP_ARRAY, false, now, tz)
        .expect("查询数组详情失败");
    assert_eq!(before.summary.status, MasteryStatus::NoCards);
    assert_eq!(before.summary.evidence.active_card_count, 0);
    assert_eq!(before.weak_cards.len(), 0);
    assert_eq!(before.due_cards.len(), 0);

    // 从回收站恢复笔记后，笔记下卡片重新进入掌握度统计
    conn.execute("DELETE FROM note_trash WHERE note_id = ?1", params![FIXTURE_NOTE_TRASH])
        .expect("移除回收站标记失败");
    let after = get_point_mastery_detail(&conn, FIXTURE_KP_ARRAY, false, now, tz)
        .expect("恢复后查询数组详情失败");
    assert_eq!(after.summary.evidence.active_card_count, 1);
    assert_eq!(after.summary.evidence.total_reviews, 2);
    assert_eq!(after.summary.evidence.recent_reviews, 2);
    assert_eq!(after.summary.evidence.recent_again_count, 1);
    assert_eq!(after.summary.status, MasteryStatus::Due);
    assert_eq!(after.due_cards.len(), 1);
    assert_eq!(after.weak_cards.len(), 1);
}

#[test]
fn point_detail_evidence_daily_trend_and_card_lists_match_fixture() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();

    let detail = get_point_mastery_detail(&conn, FIXTURE_KP_LINKED, false, now, tz)
        .expect("查询链表详情失败");
    assert_eq!(detail.scope, MasteryScope::Direct);
    assert_eq!(detail.computed_at, now.to_rfc3339());
    assert_eq!(detail.summary.point_id, FIXTURE_KP_LINKED);
    assert_eq!(detail.summary.status, MasteryStatus::NeedsConsolidation);
    assert_eq!(detail.summary.evidence.window_start_day, "2026-12-15");
    assert_eq!(detail.summary.evidence.window_end_day, "2026-12-21");
    assert_eq!(detail.summary.evidence.active_card_count, 3);
    assert_eq!(detail.summary.evidence.due_card_count, 1);
    assert_eq!(detail.summary.evidence.new_card_count, 1);
    assert_eq!(detail.summary.evidence.reviewed_card_count, 2);
    assert_eq!(detail.summary.evidence.total_reviews, 8);
    assert_eq!(detail.summary.evidence.recent_reviews, 7);
    assert_eq!(detail.summary.evidence.recent_again_count, 2);

    let daily: Vec<(&str, i64, i64)> = detail
        .daily
        .iter()
        .map(|d| (d.day_key.as_str(), d.total, d.again))
        .collect();
    assert_eq!(
        daily,
        vec![
            ("2026-12-15", 1, 0),
            ("2026-12-16", 1, 0),
            ("2026-12-17", 1, 0),
            ("2026-12-18", 1, 1),
            ("2026-12-19", 2, 1),
            ("2026-12-20", 1, 0),
            ("2026-12-21", 0, 0),
        ]
    );

    // 错卡仅包含窗口内至少 1 次 rating=1 的活跃卡（孤儿卡与回收站卡被排除）
    assert_eq!(detail.weak_cards.len(), 1);
    let weak = &detail.weak_cards[0];
    assert_eq!(weak.card_id, FIXTURE_CARD_A_DUE);
    assert_eq!(weak.note_id, FIXTURE_NOTE_A);
    assert_eq!(weak.knowledge_point_id, FIXTURE_KP_LINKED);
    assert_eq!(weak.knowledge_point_title, "链表");
    assert_eq!(weak.note_title, "链表笔记（旧版）");
    assert!(weak.front_md.contains("链表节点包含数据域与指针域"));
    assert_eq!(weak.phase, "review");
    assert_eq!(weak.due_at.as_deref(), Some("2026-12-20T10:00:00Z"));
    assert_eq!(weak.recent_again_count, 2);
    assert_eq!(weak.recent_reviews, 4);
    assert_eq!(weak.total_reviews, 5);
    assert_eq!(weak.last_reviewed_at.as_deref(), Some("2026-12-20T02:00:00Z"));

    assert_eq!(detail.due_cards.len(), 1);
    assert_eq!(detail.due_cards[0].card_id, FIXTURE_CARD_A_DUE);
    assert_eq!(detail.due_cards[0].recent_again_count, 2);
    assert_eq!(detail.due_cards[0].total_reviews, 5);
}

#[test]
fn point_detail_subtree_and_root_own_cards_do_not_duplicate() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();

    let direct = get_point_mastery_detail(&conn, FIXTURE_KP_LINEAR, false, now, tz)
        .expect("查询线性表直属详情失败");
    assert_eq!(direct.scope, MasteryScope::Direct);
    assert_eq!(direct.summary.status, MasteryStatus::NoCards);
    assert_eq!(direct.summary.evidence.active_card_count, 0);
    assert!(direct.daily.iter().all(|d| d.total == 0 && d.again == 0));
    assert_eq!(direct.weak_cards.len(), 0);
    assert_eq!(direct.due_cards.len(), 0);

    let subtree = get_point_mastery_detail(&conn, FIXTURE_KP_LINEAR, true, now, tz)
        .expect("查询线性表子树详情失败");
    assert_eq!(subtree.scope, MasteryScope::Subtree);
    assert_eq!(subtree.summary.status, MasteryStatus::NeedsConsolidation);
    assert_eq!(subtree.summary.evidence.active_card_count, 3);
    assert_eq!(subtree.summary.evidence.total_reviews, 8);
    assert_eq!(subtree.weak_cards.len(), 1);
    assert_eq!(subtree.due_cards.len(), 1);
    // 子树 daily 与直属子节点相同
    let linked = get_point_mastery_detail(&conn, FIXTURE_KP_LINKED, false, now, tz)
        .expect("查询链表详情失败");
    assert_eq!(subtree.daily, linked.daily);

    // 父节点自身新增 1 张卡：子树计数为 4（唯一去重），直属计数为 1
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES ('fx-note-linear', ?1, '线性表笔记', '', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
        params![FIXTURE_KP_LINEAR],
    )
    .expect("插入父节点笔记失败");
    insert_extra_card(&conn, "fx-card-linear-new", "fx-note-linear", "new", None, 90);
    let direct_after = get_point_mastery_detail(&conn, FIXTURE_KP_LINEAR, false, now, tz)
        .expect("查询新增后直属详情失败");
    assert_eq!(direct_after.summary.evidence.active_card_count, 1);
    assert_eq!(direct_after.summary.status, MasteryStatus::Insufficient);
    let subtree_after = get_point_mastery_detail(&conn, FIXTURE_KP_LINEAR, true, now, tz)
        .expect("查询新增后子树详情失败");
    assert_eq!(subtree_after.summary.evidence.active_card_count, 4);
    assert_eq!(subtree_after.summary.evidence.new_card_count, 2);
    assert_eq!(subtree_after.summary.evidence.total_reviews, 8);
}

#[test]
fn point_detail_daily_zero_fill_and_window_cutoff_timezone() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();

    // 无评分日志的知识点补零 7 天
    let os = get_point_mastery_detail(&conn, FIXTURE_KP_PROCESS, false, now, tz)
        .expect("查询进程管理详情失败");
    assert_eq!(os.scope, MasteryScope::Direct);
    assert_eq!(
        os.daily.iter().map(|d| d.day_key.as_str()).collect::<Vec<_>>(),
        FIXTURE_WINDOW_DAYS.to_vec()
    );
    assert!(os.daily.iter().all(|d| d.total == 0 && d.again == 0));

    // 日切小时 4：本地 03:30 属于前一日（窗口外），本地 04:00 属于 12-15（窗口内）
    insert_extra_log(
        &conn,
        "fx-log-cutoff-out",
        FIXTURE_CARD_A_FUTURE,
        1,
        "2026-12-14T19:30:00Z",
    );
    insert_extra_log(
        &conn,
        "fx-log-cutoff-in",
        FIXTURE_CARD_A_FUTURE,
        1,
        "2026-12-14T20:00:00Z",
    );
    let detail = get_point_mastery_detail(&conn, FIXTURE_KP_LINKED, false, now, tz)
        .expect("查询窗口边界详情失败");
    assert_eq!(detail.summary.evidence.recent_reviews, 8);
    assert_eq!(detail.summary.evidence.recent_again_count, 3);
    assert_eq!(detail.daily[0].day_key, "2026-12-15");
    assert_eq!(detail.daily[0].total, 2);
    assert_eq!(detail.daily[0].again, 1);
    assert_eq!(
        detail.summary.evidence.last_reviewed_at.as_deref(),
        Some("2026-12-20T02:00:00Z")
    );

    // 不同时区/时刻：窗口随 now 平移
    let earlier = DateTime::parse_from_rfc3339("2026-12-10T02:00:00Z")
        .expect("解析测试时间失败")
        .with_timezone(&chrono::Utc);
    let early = get_point_mastery_detail(&conn, FIXTURE_KP_LINKED, false, earlier, tz)
        .expect("查询较早时刻详情失败");
    assert_eq!(early.summary.evidence.window_start_day, "2026-12-04");
    assert_eq!(early.summary.evidence.window_end_day, "2026-12-10");
    let early_daily: Vec<(&str, i64, i64)> = early
        .daily
        .iter()
        .map(|d| (d.day_key.as_str(), d.total, d.again))
        .collect();
    assert_eq!(
        early_daily,
        vec![
            ("2026-12-04", 0, 0),
            ("2026-12-05", 0, 0),
            ("2026-12-06", 0, 0),
            ("2026-12-07", 0, 0),
            ("2026-12-08", 0, 0),
            ("2026-12-09", 1, 0),
            ("2026-12-10", 0, 0),
        ]
    );
    assert_eq!(early.summary.evidence.recent_reviews, 1);
    assert_eq!(early.summary.evidence.recent_again_count, 0);
    assert_eq!(early.summary.status, MasteryStatus::Stable);
    assert_eq!(early.summary.evidence.total_reviews, 10);
}

#[test]
fn point_detail_card_lists_sort_and_truncate_to_top_20() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();

    // 在链表知识点下新增 25 张到期卡，忘记次数从 25 递减到 1
    for index in 1..=25 {
        let card_id = format!("fx-extra-{index:02}");
        let due_at = if index <= 19 {
            format!("2026-12-19T{:02}:00:00Z", index)
        } else {
            format!("2026-12-20T{:02}:00:00Z", index - 8)
        };
        insert_extra_card(
            &conn,
            &card_id,
            FIXTURE_NOTE_A,
            "review",
            Some(&due_at),
            100 + index as i64,
        );
        for again_index in 0..index {
            let reviewed_at = format!("2026-12-20T{:02}:{:02}:00Z", again_index.min(23), index);
            insert_extra_log(
                &conn,
                &format!("fx-extra-log-{index:02}-{again_index}"),
                &card_id,
                1,
                &reviewed_at,
            );
        }
    }

    let detail = get_point_mastery_detail(&conn, FIXTURE_KP_LINKED, false, now, tz)
        .expect("查询错卡/到期卡排序失败");
    assert_eq!(detail.weak_cards.len(), MASTERY_CARD_LIST_LIMIT);
    assert_eq!(detail.due_cards.len(), MASTERY_CARD_LIST_LIMIT);
    // 错卡忘记次数降序：前 20 为 extra-25..extra-06（夹具 A_DUE 只有 2 次）
    let weak_counts: Vec<i64> = detail.weak_cards.iter().map(|c| c.recent_again_count).collect();
    assert_eq!(weak_counts, (6..=25).rev().collect::<Vec<_>>());
    assert_eq!(detail.weak_cards[0].card_id, "fx-extra-25");
    // 到期卡按 due_at 升序取前 20：extra-01..extra-19 最早，A_DUE 10:00 排第 20
    let due_first = &detail.due_cards[0];
    assert_eq!(due_first.card_id, "fx-extra-01");
    assert!(detail.due_cards.windows(2).all(|pair| {
        let left = pair[0].due_at.as_deref().unwrap_or("");
        let right = pair[1].due_at.as_deref().unwrap_or("");
        left <= right
    }));
    assert!(detail.due_cards.iter().any(|card| card.card_id == "fx-card-a-due"));
}

#[test]
fn point_detail_rejects_missing_point() {
    let conn = fixture_conn();
    let now = fixture_now();
    let tz = fixture_timezone();
    let error = get_point_mastery_detail(&conn, "missing-point", false, now, tz)
        .expect_err("不存在的知识点应报错");
    assert_eq!(error, "MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除");
}
