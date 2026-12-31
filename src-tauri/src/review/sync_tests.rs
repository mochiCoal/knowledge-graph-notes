use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::{Connection, params};

use crate::db::{initialize_database_at, open_connection, run_migrations};
use crate::models::review::{ReviewCardRow, ReviewStateRow, ReviewSyncSummary};
use crate::review::sync::*;
use crate::review::retention::{DEFAULT_DAYS, ORPHAN_CARDS, TRASH};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("kgn-review-sync-{}-{}", std::process::id(), seq));
        fs::create_dir_all(&path).expect("创建临时目录失败");
        Self { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn utc_time(year: i32, month: u32, day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, 12, 0, 0)
        .single()
        .expect("构造时间失败")
}

fn day_time(day: u32) -> DateTime<Utc> {
    utc_time(2026, 1, day)
}

fn seed_base_data(conn: &Connection) {
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

        INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp1', 'c1', NULL, '链表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("写入基础测试数据失败");
}

fn base_connection() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    run_migrations(&conn).expect("执行迁移失败");
    seed_base_data(&conn);
    conn
}

fn insert_note(conn: &Connection, note_id: &str, content: &str) {
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, 'kp1', ?1, ?2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![note_id, content],
    )
    .expect("写入测试笔记失败");
}

fn connection_with_note(content: &str) -> Connection {
    let conn = base_connection();
    insert_note(&conn, "n1", content);
    conn
}

fn map_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewCardRow> {
    Ok(ReviewCardRow {
        id: row.get(0)?,
        note_id: row.get(1)?,
        kind: row.get(2)?,
        cloze_index: row.get(3)?,
        block_index: row.get(4)?,
        heading_path: row.get(5)?,
        front_md: row.get(6)?,
        back_md: row.get(7)?,
        content_hash: row.get(8)?,
        front_hash: row.get(9)?,
        status: row.get(10)?,
        orphaned_at: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}

fn load_cards(conn: &Connection, note_id: &str) -> Vec<ReviewCardRow> {
    let mut statement = conn
        .prepare(
            "SELECT id, note_id, kind, cloze_index, block_index, heading_path,
                    front_md, back_md, content_hash, front_hash, status, orphaned_at,
                    created_at, updated_at
             FROM review_cards
             WHERE note_id = ?1
             ORDER BY block_index ASC, kind ASC, cloze_index ASC, id ASC",
        )
        .expect("准备卡片查询失败");
    let rows = statement
        .query_map(params![note_id], map_card)
        .expect("查询卡片失败");
    rows.map(Result::unwrap).collect()
}

fn load_card(conn: &Connection, card_id: &str) -> ReviewCardRow {
    conn.query_row(
        "SELECT id, note_id, kind, cloze_index, block_index, heading_path,
                front_md, back_md, content_hash, front_hash, status, orphaned_at,
                created_at, updated_at
         FROM review_cards
         WHERE id = ?1",
        params![card_id],
        map_card,
    )
    .expect("读取卡片失败")
}

fn card_exists(conn: &Connection, card_id: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM review_cards WHERE id = ?1)",
        params![card_id],
        |row| row.get(0),
    )
    .expect("查询卡片存在性失败")
}

fn map_state(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewStateRow> {
    Ok(ReviewStateRow {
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
}

fn load_state(conn: &Connection, card_id: &str) -> ReviewStateRow {
    conn.query_row(
        "SELECT card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
                difficulty, interval_days, reps, lapses, model_version, updated_at
         FROM review_states
         WHERE card_id = ?1",
        params![card_id],
        map_state,
    )
    .expect("读取复习状态失败")
}

fn state_exists(conn: &Connection, card_id: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM review_states WHERE card_id = ?1)",
        params![card_id],
        |row| row.get(0),
    )
    .expect("查询复习状态存在性失败")
}

fn state_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM review_states", [], |row| row.get(0))
        .expect("统计复习状态失败")
}

fn log_count(conn: &Connection, card_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM review_logs WHERE card_id = ?1",
        params![card_id],
        |row| row.get(0),
    )
    .expect("统计复习日志失败")
}

fn seed_review_progress(conn: &Connection, card_id: &str) -> ReviewStateRow {
    conn.execute(
        "UPDATE review_states
         SET phase = 'review', due_at = ?1, last_reviewed_at = ?2, stability = 3.5,
             stability_fast = 4.0, difficulty = 5.5, interval_days = 3.0,
             reps = 2, lapses = 1, updated_at = ?1
         WHERE card_id = ?3",
        params![
            "2025-12-18T12:00:00+00:00",
            "2025-12-15T12:00:00+00:00",
            card_id
        ],
    )
    .expect("更新复习状态失败");

    conn.execute(
        "INSERT INTO review_logs
            (id, card_id, request_id, session_id, rating, phase_before, phase_after,
             reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
             state_before, state_after, model_version, parameters_hash)
         VALUES (?1, ?2, ?3, NULL, 3, 'new', 'review', ?4, '2025-12-15', 0.0, 3.0, 1000,
                 NULL, ?5, 'fsrs-7', 'hash')",
        params![
            format!("log-{card_id}"),
            card_id,
            format!("req-{card_id}"),
            "2025-12-15T12:00:00+00:00",
            r#"{"phase":"review"}"#,
        ],
    )
    .expect("写入复习日志失败");

    load_state(conn, card_id)
}

fn sync(conn: &Connection, note_id: &str, content: &str, now: DateTime<Utc>) -> ReviewSyncSummary {
    sync_note_cards_with_transaction(conn, note_id, content, now).expect("同步卡片失败")
}

#[allow(clippy::too_many_arguments)]
fn insert_card_row(
    conn: &Connection,
    id: &str,
    note_id: &str,
    heading_path: &str,
    status: &str,
    created_at: &str,
    orphaned_at: Option<&str>,
) {
    conn.execute(
        "INSERT INTO review_cards
            (id, note_id, kind, cloze_index, block_index, heading_path,
             front_md, back_md, content_hash, front_hash, status, orphaned_at,
             created_at, updated_at)
         VALUES (?1, ?2, 'basic', 0, 0, ?3, '旧正面', '旧背面', ?4, ?5, ?6, ?7, ?8, ?8)",
        params![
            id,
            note_id,
            heading_path,
            format!("old-content-{id}"),
            format!("old-front-{id}"),
            status,
            orphaned_at,
            created_at,
        ],
    )
    .expect("插入测试卡片失败");
}

#[test]
fn first_sync_creates_cards_and_new_states() {
    let content = "# 栈\n\n栈的特点？ :: 后进先出 #card\n\n## 复杂度\n\n入栈时间复杂度 {{c1::O(1)}}，出栈 {{c2::O(1)}} #card/cloze";
    let conn = connection_with_note(content);
    let now = day_time(1);

    let summary = sync(&conn, "n1", content, now);
    assert_eq!(
        summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 3,
            cards_updated: 0,
            cards_orphaned: 0,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );

    let expected = crate::review::markdown::parse_note_cards(content);
    assert_eq!(expected.cards.len(), 3);

    let cards = load_cards(&conn, "n1");
    assert_eq!(cards.len(), 3);
    assert!(cards.iter().all(|card| card.status == "active"));
    assert!(cards.iter().all(|card| card.orphaned_at.is_none()));
    assert!(cards.iter().all(|card| card.created_at == now.to_rfc3339()));
    assert!(cards.iter().all(|card| card.updated_at == now.to_rfc3339()));

    for parsed in &expected.cards {
        let row = cards
            .iter()
            .find(|card| {
                card.kind == parsed.kind.as_str()
                    && card.cloze_index == parsed.cloze_index
                    && card.block_index == parsed.block_index
            })
            .expect("缺失解析对应的卡片");
        assert_eq!(row.heading_path, parsed.heading_path);
        assert_eq!(row.front_md, parsed.front_md);
        assert_eq!(row.back_md, parsed.back_md);
        assert_eq!(row.content_hash, parsed.content_hash);
        assert_eq!(row.front_hash, parsed.prefix_hash);
    }

    assert_eq!(state_count(&conn), 3);
    for card in &cards {
        let state = load_state(&conn, &card.id);
        assert_eq!(state.phase, "new");
        assert_eq!(state.due_at, None);
        assert_eq!(state.last_reviewed_at, None);
        assert_eq!(state.stability, None);
        assert_eq!(state.stability_fast, None);
        assert_eq!(state.difficulty, None);
        assert_eq!(state.interval_days, 0.0);
        assert_eq!(state.reps, 0);
        assert_eq!(state.lapses, 0);
        assert_eq!(state.model_version, "fsrs-7");
        assert_eq!(state.updated_at, now.to_rfc3339());
    }
}

#[test]
fn new_cards_use_current_model_version_setting() {
    let conn = connection_with_note("问题 :: 答案 #card");
    conn.execute(
        "UPDATE review_settings SET model_version = 'fsrs-6' WHERE id = 1",
        [],
    )
    .expect("更新模型版本失败");

    sync(&conn, "n1", "问题 :: 答案 #card", day_time(1));
    let card = &load_cards(&conn, "n1")[0];
    let state = load_state(&conn, &card.id);
    assert_eq!(state.model_version, "fsrs-6");
}

#[test]
fn repeat_sync_is_idempotent_and_preserves_progress() {
    let content = "问题一 :: 答案一 #card\n\n问题二 {{c1::答案二}} #card/cloze";
    let conn = connection_with_note(content);
    let first = sync(&conn, "n1", content, day_time(1));
    assert_eq!(first.cards_created, 2);

    let cards_before = load_cards(&conn, "n1");
    let tracked_id = cards_before[0].id.clone();
    let state_before = seed_review_progress(&conn, &tracked_id);
    let log_count_before = log_count(&conn, &tracked_id);

    let second_now = day_time(2);
    let second = sync(&conn, "n1", content, second_now);
    assert_eq!(
        second,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 2,
            cards_orphaned: 0,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );

    let cards_after = load_cards(&conn, "n1");
    assert_eq!(cards_after.len(), cards_before.len());
    for before in &cards_before {
        let after = cards_after
            .iter()
            .find(|card| card.id == before.id)
            .expect("重复同步后卡片 ID 丢失");
        assert_eq!(after.note_id, before.note_id);
        assert_eq!(after.kind, before.kind);
        assert_eq!(after.cloze_index, before.cloze_index);
        assert_eq!(after.block_index, before.block_index);
        assert_eq!(after.heading_path, before.heading_path);
        assert_eq!(after.front_md, before.front_md);
        assert_eq!(after.back_md, before.back_md);
        assert_eq!(after.content_hash, before.content_hash);
        assert_eq!(after.front_hash, before.front_hash);
        assert_eq!(after.status, before.status);
        assert_eq!(after.orphaned_at, before.orphaned_at);
        assert_eq!(after.created_at, before.created_at);
        assert_eq!(after.updated_at, second_now.to_rfc3339());
    }

    assert_eq!(load_state(&conn, &tracked_id), state_before);
    assert_eq!(log_count(&conn, &tracked_id), log_count_before);

    let third = sync(&conn, "n1", content, second_now);
    assert_eq!(third.cards_updated, 2);
    assert_eq!(load_cards(&conn, "n1"), cards_after);
    assert_eq!(load_state(&conn, &tracked_id), state_before);
}

#[test]
fn editing_back_keeps_card_id_and_progress() {
    let original = "问题一 :: 原答案 #card";
    let conn = connection_with_note(original);
    sync(&conn, "n1", original, day_time(1));

    let card_before = load_cards(&conn, "n1").remove(0);
    let state_before = seed_review_progress(&conn, &card_before.id);
    let log_count_before = log_count(&conn, &card_before.id);

    let edited = "问题一 :: 新答案 #card";
    let summary = sync(&conn, "n1", edited, day_time(2));
    assert_eq!(
        summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 1,
            cards_orphaned: 0,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );

    let card_after = load_card(&conn, &card_before.id);
    assert_eq!(card_after.front_md, "问题一");
    assert_eq!(card_after.back_md, "新答案");
    assert_eq!(card_after.status, "active");
    assert_eq!(card_after.orphaned_at, None);
    assert_eq!(card_after.front_hash, card_before.front_hash);
    assert_ne!(card_after.content_hash, card_before.content_hash);
    assert_eq!(card_after.created_at, card_before.created_at);
    assert_eq!(card_after.updated_at, day_time(2).to_rfc3339());
    assert_eq!(load_cards(&conn, "n1").len(), 1);

    assert_eq!(load_state(&conn, &card_before.id), state_before);
    assert_eq!(log_count(&conn, &card_before.id), log_count_before);
}

#[test]
fn editing_front_at_same_block_keeps_card_id_and_progress() {
    let original = "原题干 :: 原答案 #card";
    let conn = connection_with_note(original);
    sync(&conn, "n1", original, day_time(1));

    let card_before = load_cards(&conn, "n1").remove(0);
    let state_before = seed_review_progress(&conn, &card_before.id);
    let log_count_before = log_count(&conn, &card_before.id);

    let edited = "新题干（改错字） :: 原答案 #card";
    let summary = sync(&conn, "n1", edited, day_time(2));
    assert_eq!(summary.cards_created, 0);
    assert_eq!(summary.cards_updated, 1);
    assert_eq!(summary.cards_orphaned, 0);
    assert_eq!(summary.cards_restored, 0);

    let card_after = load_card(&conn, &card_before.id);
    assert_eq!(card_after.front_md, "新题干（改错字）");
    assert_eq!(card_after.back_md, "原答案");
    assert_ne!(card_after.front_hash, card_before.front_hash);
    assert_ne!(card_after.content_hash, card_before.content_hash);
    assert_eq!(card_after.status, "active");
    assert_eq!(card_after.orphaned_at, None);
    assert_eq!(load_state(&conn, &card_before.id), state_before);
    assert_eq!(log_count(&conn, &card_before.id), log_count_before);
}

#[test]
fn insert_delete_and_reorder_multiple_cards_keeps_identity_without_slot_conflict() {
    let initial = "A 问题 :: A 答案 #card\n\nB 问题 :: B 答案 #card\n\nC 问题 :: C 答案 #card";
    let conn = connection_with_note(initial);
    sync(&conn, "n1", initial, day_time(1));

    let initial_cards = load_cards(&conn, "n1");
    let card_a = initial_cards
        .iter()
        .find(|card| card.front_md == "A 问题")
        .expect("缺少 A 卡")
        .clone();
    let card_b = initial_cards
        .iter()
        .find(|card| card.front_md == "B 问题")
        .expect("缺少 B 卡")
        .clone();
    let card_c = initial_cards
        .iter()
        .find(|card| card.front_md == "C 问题")
        .expect("缺少 C 卡")
        .clone();

    let state_a = seed_review_progress(&conn, &card_a.id);
    let state_b = seed_review_progress(&conn, &card_b.id);
    let state_c = seed_review_progress(&conn, &card_c.id);

    let updated = "C 问题 :: C 答案 #card\n\nA 问题 :: A 答案 #card\n\nD 问题 :: D 答案 #card";
    let now = day_time(2);
    let summary = sync(&conn, "n1", updated, now);
    assert_eq!(
        summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 1,
            cards_updated: 2,
            cards_orphaned: 1,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );

    let cards = load_cards(&conn, "n1");
    assert_eq!(cards.len(), 4);

    let after_a = load_card(&conn, &card_a.id);
    assert_eq!(after_a.block_index, 1);
    assert_eq!(after_a.status, "active");

    let after_c = load_card(&conn, &card_c.id);
    assert_eq!(after_c.block_index, 0);
    assert_eq!(after_c.status, "active");

    let after_b = load_card(&conn, &card_b.id);
    assert_eq!(after_b.status, "orphaned");
    assert_eq!(after_b.orphaned_at, Some(now.to_rfc3339()));

    let card_d = cards
        .iter()
        .find(|card| card.front_md == "D 问题")
        .expect("缺少新建 D 卡");
    assert_eq!(card_d.block_index, 2);
    assert_eq!(card_d.status, "active");
    assert_ne!(card_d.id, card_a.id);
    assert_ne!(card_d.id, card_b.id);
    assert_ne!(card_d.id, card_c.id);
    assert_eq!(load_state(&conn, &card_d.id).phase, "new");

    assert_eq!(load_state(&conn, &card_a.id), state_a);
    assert_eq!(load_state(&conn, &card_b.id), state_b);
    assert_eq!(load_state(&conn, &card_c.id), state_c);

    let active_slots: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (
                SELECT kind, cloze_index, block_index
                FROM review_cards
                WHERE note_id = 'n1' AND status = 'active'
                GROUP BY kind, cloze_index, block_index
                HAVING COUNT(*) > 1
            )",
            [],
            |row| row.get(0),
        )
        .expect("检查活动槽冲突失败");
    assert_eq!(active_slots, 0);
}

#[test]
fn removing_tag_orphans_card_and_restoring_within_grace_reuses_original() {
    let tagged = "问 :: 答 #card";
    let conn = connection_with_note(tagged);
    sync(&conn, "n1", tagged, day_time(1));

    let original = load_cards(&conn, "n1").remove(0);
    let state_before = seed_review_progress(&conn, &original.id);
    let log_count_before = log_count(&conn, &original.id);

    let now = day_time(2);
    let orphan_summary = sync(&conn, "n1", "只剩普通正文", now);
    assert_eq!(
        orphan_summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 0,
            cards_orphaned: 1,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );

    let orphaned = load_card(&conn, &original.id);
    assert_eq!(orphaned.status, "orphaned");
    assert_eq!(orphaned.orphaned_at, Some(now.to_rfc3339()));
    assert_eq!(orphaned.front_md, original.front_md);
    assert_eq!(orphaned.back_md, original.back_md);
    assert_eq!(load_state(&conn, &original.id), state_before);
    assert_eq!(log_count(&conn, &original.id), log_count_before);

    let second_plain = sync(&conn, "n1", "普通正文又改了", now + Duration::hours(1));
    assert_eq!(second_plain.cards_orphaned, 0);
    assert_eq!(
        load_card(&conn, &original.id).orphaned_at,
        Some(now.to_rfc3339())
    );

    let restore_now = day_time(3);
    let restore_summary = sync(&conn, "n1", tagged, restore_now);
    assert_eq!(
        restore_summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 1,
            cards_orphaned: 0,
            cards_restored: 1,
            orphans_purged: 0,
        }
    );

    let restored = load_card(&conn, &original.id);
    assert_eq!(restored.status, "active");
    assert_eq!(restored.orphaned_at, None);
    assert_eq!(restored.updated_at, restore_now.to_rfc3339());
    assert_eq!(load_cards(&conn, "n1").len(), 1);
    assert_eq!(load_state(&conn, &original.id), state_before);
    assert_eq!(log_count(&conn, &original.id), log_count_before);
}

#[test]
fn sync_uses_saved_orphan_retention_without_changing_trash_expiry() {
    let tagged = "问 :: 答 #card";
    let conn = connection_with_note(tagged);
    sync(&conn, "n1", tagged, day_time(1));
    sync(&conn, "n1", "", day_time(2));
    assert_eq!(ORPHAN_CARDS.read(&conn).unwrap(), 30);
    TRASH.save(&conn, 90, day_time(2)).unwrap();
    ORPHAN_CARDS.save(&conn, 7, day_time(2)).unwrap();
    for invalid in [-1, 0, 366] {
        assert!(ORPHAN_CARDS.save(&conn, invalid, day_time(2)).is_err());
    }
    assert_eq!(TRASH.read(&conn).unwrap(), 90);
    assert_eq!(ORPHAN_CARDS.read(&conn).unwrap(), 7);
    assert_eq!(sync(&conn, "n1", "", day_time(9)).orphans_purged, 0);
    assert_eq!(sync(&conn, "n1", "", day_time(10)).orphans_purged, 1);
}

#[test]
fn expired_orphans_are_purged_only_after_grace_period_with_cascade() {
    let initial = "A 问题 :: A 答案 #card\n\nB 问题 :: B 答案 #card";
    let conn = connection_with_note(initial);
    sync(&conn, "n1", initial, day_time(1));

    let cards = load_cards(&conn, "n1");
    let card_a = cards
        .iter()
        .find(|card| card.front_md == "A 问题")
        .expect("缺少 A 卡")
        .clone();
    let card_b = cards
        .iter()
        .find(|card| card.front_md == "B 问题")
        .expect("缺少 B 卡")
        .clone();
    let state_a = seed_review_progress(&conn, &card_a.id);
    let _state_b = seed_review_progress(&conn, &card_b.id);
    assert_eq!(log_count(&conn, &card_b.id), 1);

    let only_a = "A 问题 :: A 答案 #card";
    let orphan_now = day_time(2);
    let summary = sync(&conn, "n1", only_a, orphan_now);
    assert_eq!(summary.cards_orphaned, 1);
    assert_eq!(summary.cards_updated, 1);
    assert_eq!(
        load_card(&conn, &card_b.id).orphaned_at,
        Some(orphan_now.to_rfc3339())
    );

    let boundary = orphan_now + Duration::days(DEFAULT_DAYS);
    let boundary_summary = sync(&conn, "n1", only_a, boundary);
    assert_eq!(boundary_summary.orphans_purged, 0);
    assert!(card_exists(&conn, &card_b.id));
    assert_eq!(
        load_card(&conn, &card_b.id).orphaned_at,
        Some(orphan_now.to_rfc3339())
    );
    assert_eq!(log_count(&conn, &card_b.id), 1);

    let after_boundary = boundary + Duration::seconds(1);
    let purge_summary = sync(&conn, "n1", only_a, after_boundary);
    assert_eq!(purge_summary.orphans_purged, 1);
    assert_eq!(purge_summary.cards_updated, 1);
    assert_eq!(purge_summary.cards_created, 0);
    assert_eq!(purge_summary.cards_orphaned, 0);
    assert_eq!(purge_summary.cards_restored, 0);

    assert!(!card_exists(&conn, &card_b.id));
    assert!(!state_exists(&conn, &card_b.id));
    assert_eq!(log_count(&conn, &card_b.id), 0);

    let active_a = load_card(&conn, &card_a.id);
    assert_eq!(active_a.status, "active");
    assert_eq!(active_a.orphaned_at, None);
    assert_eq!(load_state(&conn, &card_a.id), state_a);
}

#[test]
fn duplicate_identical_paragraphs_pair_deterministically() {
    let content = "重复问题 :: 重复答案 #card\n\n重复问题 :: 重复答案 #card";
    let conn = connection_with_note(content);

    let first = sync(&conn, "n1", content, day_time(1));
    assert_eq!(first.cards_created, 2);
    let cards_first = load_cards(&conn, "n1");
    assert_eq!(cards_first.len(), 2);
    assert_eq!(cards_first[0].block_index, 0);
    assert_eq!(cards_first[1].block_index, 1);
    assert_ne!(cards_first[0].id, cards_first[1].id);

    let second = sync(&conn, "n1", content, day_time(2));
    assert_eq!(second.cards_created, 0);
    assert_eq!(second.cards_updated, 2);
    let cards_second = load_cards(&conn, "n1");
    assert_eq!(cards_second.len(), 2);
    let mut ids_second: Vec<String> = cards_second.iter().map(|card| card.id.clone()).collect();
    ids_second.sort();
    let mut ids_first: Vec<String> = cards_first.iter().map(|card| card.id.clone()).collect();
    ids_first.sort();
    assert_eq!(ids_second, ids_first);
    let mapping_second: Vec<(i64, String)> = cards_second
        .iter()
        .map(|card| (card.block_index, card.id.clone()))
        .collect();

    let third = sync(&conn, "n1", content, day_time(3));
    assert_eq!(third.cards_created, 0);
    assert_eq!(third.cards_updated, 2);
    let cards_third = load_cards(&conn, "n1");
    let mapping_third: Vec<(i64, String)> = cards_third
        .iter()
        .map(|card| (card.block_index, card.id.clone()))
        .collect();
    assert_eq!(mapping_third, mapping_second);
    assert_eq!(load_cards(&conn, "n1").len(), 2);
}

#[test]
fn block_matching_prefers_same_heading_then_active() {
    let conn = base_connection();
    insert_note(&conn, "n1", "");
    insert_note(&conn, "n2", "");
    let orphaned_at = "2026-01-01T00:00:00Z";

    insert_card_row(
        &conn,
        "a-h2",
        "n1",
        "H2",
        "active",
        "2025-11-01T00:00:00Z",
        None,
    );
    insert_card_row(
        &conn,
        "o-h1",
        "n1",
        "H1",
        "orphaned",
        "2025-12-01T00:00:00Z",
        Some(orphaned_at),
    );

    let now = day_time(2);
    let heading_summary = sync(&conn, "n1", "# H1\n\n新问题 :: 新答案 #card", now);
    assert_eq!(
        heading_summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 1,
            cards_orphaned: 1,
            cards_restored: 1,
            orphans_purged: 0,
        }
    );
    let matched = load_card(&conn, "o-h1");
    assert_eq!(matched.status, "active");
    assert_eq!(matched.heading_path, "H1");
    assert_eq!(matched.front_md, "新问题");
    let displaced = load_card(&conn, "a-h2");
    assert_eq!(displaced.status, "orphaned");
    assert_eq!(displaced.orphaned_at, Some(now.to_rfc3339()));

    insert_card_row(
        &conn,
        "o-h1-early",
        "n2",
        "H1",
        "orphaned",
        "2025-11-01T00:00:00Z",
        Some(orphaned_at),
    );
    insert_card_row(
        &conn,
        "a-h1-late",
        "n2",
        "H1",
        "active",
        "2025-12-01T00:00:00Z",
        None,
    );

    let active_summary = sync(&conn, "n2", "# H1\n\n新问题 :: 新答案 #card", now);
    assert_eq!(
        active_summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 1,
            cards_orphaned: 0,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );
    let active_matched = load_card(&conn, "a-h1-late");
    assert_eq!(active_matched.status, "active");
    assert_eq!(active_matched.front_md, "新问题");
    let untouched_orphan = load_card(&conn, "o-h1-early");
    assert_eq!(untouched_orphan.status, "orphaned");
    assert_eq!(untouched_orphan.orphaned_at, Some(orphaned_at.to_string()));
}

#[test]
fn sync_is_isolated_across_notes() {
    let comparable = "问题一 :: 答案一 #card";
    let conn = base_connection();
    insert_note(&conn, "n1", comparable);
    insert_note(&conn, "n2", comparable);

    let first = sync(&conn, "n1", comparable, day_time(1));
    assert_eq!(first.cards_created, 1);
    let card_n1 = load_cards(&conn, "n1").remove(0);

    let second = sync(&conn, "n2", comparable, day_time(2));
    assert_eq!(second.cards_created, 1);
    let card_n2 = load_cards(&conn, "n2").remove(0);
    assert_ne!(card_n1.id, card_n2.id);
    assert_eq!(card_n2.updated_at, day_time(2).to_rfc3339());
    let state_n2 = seed_review_progress(&conn, &card_n2.id);

    let third = sync(&conn, "n1", "", day_time(3));
    assert_eq!(third.cards_orphaned, 1);

    let orphan_n1 = load_card(&conn, &card_n1.id);
    assert_eq!(orphan_n1.status, "orphaned");
    assert_eq!(orphan_n1.orphaned_at, Some(day_time(3).to_rfc3339()));

    let untouched_n2 = load_card(&conn, &card_n2.id);
    assert_eq!(untouched_n2.status, "active");
    assert_eq!(untouched_n2.orphaned_at, None);
    assert_eq!(untouched_n2.front_md, comparable_front(comparable));
    assert_eq!(untouched_n2.updated_at, day_time(2).to_rfc3339());
    assert_eq!(load_state(&conn, &card_n2.id), state_n2);
}

fn comparable_front(content: &str) -> String {
    content.split(" :: ").next().expect("缺少正面").to_string()
}

#[test]
fn empty_content_orphans_all_cards_and_keeps_state() {
    let content = "A 问题 :: A 答案 #card\n\nB 问题 :: B 答案 #card";
    let conn = connection_with_note(content);
    sync(&conn, "n1", content, day_time(1));
    let cards = load_cards(&conn, "n1");
    assert_eq!(cards.len(), 2);

    let now = day_time(2);
    let summary = sync(&conn, "n1", "", now);
    assert_eq!(
        summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 0,
            cards_orphaned: 2,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );

    for card in &cards {
        let orphaned = load_card(&conn, &card.id);
        assert_eq!(orphaned.status, "orphaned");
        assert_eq!(orphaned.orphaned_at, Some(now.to_rfc3339()));
        assert!(state_exists(&conn, &card.id));
    }
}

#[test]
fn core_sync_participates_in_caller_transaction() {
    let conn = connection_with_note("问题 :: 答案 #card");
    conn.execute_batch("BEGIN IMMEDIATE")
        .expect("开启外部事务失败");

    let summary =
        sync_note_cards(&conn, "n1", "问题 :: 答案 #card", day_time(1)).expect("核心同步失败");
    assert_eq!(summary.cards_created, 1);
    assert_eq!(load_cards(&conn, "n1").len(), 1);

    conn.execute_batch("ROLLBACK").expect("回滚外部事务失败");
    assert!(load_cards(&conn, "n1").is_empty());
    assert_eq!(state_count(&conn), 0);
}

#[test]
fn sync_failure_rolls_back_whole_transaction() {
    let original = "旧问 :: 旧答 #card";
    let conn = connection_with_note(original);
    sync(&conn, "n1", original, day_time(1));

    let old_card = load_cards(&conn, "n1").remove(0);
    let old_state = seed_review_progress(&conn, &old_card.id);
    let old_logs = log_count(&conn, &old_card.id);

    conn.execute_batch(
        "CREATE TRIGGER fail_review_state_insert
         BEFORE INSERT ON review_states
         BEGIN
             SELECT RAISE(ABORT, 'forced failure');
         END;",
    )
    .expect("创建失败触发器失败");

    let result = sync_note_cards_with_transaction(
        &conn,
        "n1",
        "新挖空 {{c1::新答案}} #card/cloze",
        day_time(2),
    );
    assert!(result.is_err());

    let cards = load_cards(&conn, "n1");
    assert_eq!(cards.len(), 1);
    let unchanged = load_card(&conn, &old_card.id);
    assert_eq!(unchanged, old_card);
    assert_eq!(unchanged.status, "active");
    assert_eq!(unchanged.orphaned_at, None);
    assert_eq!(load_state(&conn, &old_card.id), old_state);
    assert_eq!(log_count(&conn, &old_card.id), old_logs);
}

#[test]
fn malformed_card_diagnostics_do_not_fail_sync_or_backfill() {
    let malformed = "没有分隔符 #card";
    let conn = connection_with_note(malformed);
    let summary = sync(&conn, "n1", malformed, day_time(1));
    assert_eq!(
        summary,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 0,
            cards_orphaned: 0,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );
    assert!(load_cards(&conn, "n1").is_empty());

    let backfill_conn = connection_with_note(malformed);
    backfill_if_needed(&backfill_conn).expect("畸形标签不应阻断回填");
    assert!(load_cards(&backfill_conn, "n1").is_empty());
    let marker: String = backfill_conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![BACKFILL_SETTING_KEY],
            |row| row.get(0),
        )
        .expect("读取回填标记失败");
    assert_eq!(marker, "1");
}

#[test]
fn resync_all_scans_all_or_selected_notes_without_resetting_progress() {
    let conn = base_connection();
    insert_note(&conn, "n1", "问题一 :: 答案一 #card");
    insert_note(&conn, "n2", "问题二 :: 答案二 #card");

    sync(&conn, "n1", "问题一 :: 答案一 #card", day_time(1));
    let card_n1 = load_cards(&conn, "n1").remove(0);
    let state_n1 = seed_review_progress(&conn, &card_n1.id);

    let all = resync_all(&conn, None, day_time(2)).expect("全量重建失败");
    assert_eq!(
        all,
        ReviewSyncSummary {
            notes_scanned: 2,
            cards_created: 1,
            cards_updated: 1,
            cards_orphaned: 0,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );
    assert_eq!(load_state(&conn, &card_n1.id), state_n1);
    assert_eq!(
        load_card(&conn, &card_n1.id).updated_at,
        day_time(2).to_rfc3339()
    );

    let card_n2 = load_cards(&conn, "n2").remove(0);
    assert_eq!(load_state(&conn, &card_n2.id).phase, "new");
    assert_eq!(card_n2.updated_at, day_time(2).to_rfc3339());

    let selected = vec!["n1".to_string()];
    let partial = resync_all(&conn, Some(&selected), day_time(3)).expect("指定笔记重建失败");
    assert_eq!(
        partial,
        ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 0,
            cards_updated: 1,
            cards_orphaned: 0,
            cards_restored: 0,
            orphans_purged: 0,
        }
    );
    assert_eq!(load_state(&conn, &card_n1.id), state_n1);
    assert_eq!(
        load_card(&conn, &card_n1.id).updated_at,
        day_time(3).to_rfc3339()
    );
    assert_eq!(
        load_card(&conn, &card_n2.id).updated_at,
        day_time(2).to_rfc3339()
    );
}

fn run_legacy_migrations(conn: &Connection) {
    for sql in [
        include_str!("../../migrations/001_initial.sql"),
        include_str!("../../migrations/002_relations.sql"),
        include_str!("../../migrations/003_rag_backend.sql"),
        include_str!("../../migrations/004_cloud_backup.sql"),
    ] {
        conn.execute_batch(sql).expect("执行旧版迁移失败");
    }
}

#[test]
fn initialize_backfills_legacy_notes_once_and_skips_after_marker() {
    let dir = TempDir::new();
    let db_path = dir.join("knowledge_graph.db");

    {
        let conn = Connection::open(&db_path).expect("创建旧库失败");
        run_legacy_migrations(&conn);
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '课程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '知识点', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '正常笔记', '# 标题

问题一 :: 答案一 #card',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n2', 'kp1', '畸形笔记', '畸形段落 #card',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入旧库数据失败");
    }

    initialize_database_at(&db_path).expect("旧库初始化失败");

    {
        let conn = open_connection(&db_path).expect("打开初始化后的数据库失败");
        let cards = load_cards(&conn, "n1");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].status, "active");
        assert_eq!(cards[0].front_md, "问题一");
        assert_eq!(load_state(&conn, &cards[0].id).phase, "new");
        assert!(load_cards(&conn, "n2").is_empty());

        let (value, marker_updated_at): (String, String) = conn
            .query_row(
                "SELECT value, updated_at FROM app_settings WHERE key = ?1",
                params![BACKFILL_SETTING_KEY],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("缺少回填标记");
        assert_eq!(value, "1");
        assert!(!marker_updated_at.is_empty());
        assert_eq!(crate::db::current_schema_version(), 15);

        conn.execute(
            "UPDATE review_cards SET back_md = '保留值', updated_at = 'sentinel' WHERE id = ?1",
            params![cards[0].id],
        )
        .expect("写入二次初始化哨兵失败");
    }

    initialize_database_at(&db_path).expect("重复初始化失败");

    {
        let conn = open_connection(&db_path).expect("再次打开数据库失败");
        let cards = load_cards(&conn, "n1");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].back_md, "保留值");
        assert_eq!(cards[0].updated_at, "sentinel");
        let marker: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![BACKFILL_SETTING_KEY],
                |row| row.get(0),
            )
            .expect("读取回填标记失败");
        assert_eq!(marker, "1");
    }
}

#[test]
fn backfill_missing_marker_with_existing_cards_does_not_duplicate() {
    let content = "问题 :: 答案 #card";
    let conn = connection_with_note(content);
    let created = sync(&conn, "n1", content, day_time(1));
    assert_eq!(created.cards_created, 1);
    let card = load_cards(&conn, "n1").remove(0);
    let state_before = seed_review_progress(&conn, &card.id);
    let logs_before = log_count(&conn, &card.id);

    let marker_before: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM app_settings WHERE key = ?1",
            params![BACKFILL_SETTING_KEY],
            |row| row.get(0),
        )
        .expect("查询回填标记失败");
    assert_eq!(marker_before, 0);

    backfill_if_needed(&conn).expect("回填失败");

    let cards = load_cards(&conn, "n1");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].id, card.id);
    assert_eq!(load_state(&conn, &card.id), state_before);
    assert_eq!(log_count(&conn, &card.id), logs_before);
    let marker: String = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![BACKFILL_SETTING_KEY],
            |row| row.get(0),
        )
        .expect("读取回填标记失败");
    assert_eq!(marker, "1");
}

#[test]
fn backfill_failure_propagates_and_rolls_back_initialization() {
    let dir = TempDir::new();
    let db_path = dir.join("knowledge_graph.db");

    {
        let conn = open_connection(&db_path).expect("打开数据库失败");
        run_migrations(&conn).expect("执行迁移失败");
        seed_base_data(&conn);
        insert_note(&conn, "n1", "问题 :: 答案 #card");
        conn.execute_batch(
            "CREATE TRIGGER fail_review_state_insert
             BEFORE INSERT ON review_states
             BEGIN
                 SELECT RAISE(ABORT, 'forced failure');
             END;",
        )
        .expect("创建失败触发器失败");
    }

    let result = initialize_database_at(&db_path);
    assert!(result.is_err(), "回填失败应向上传播");

    let conn = open_connection(&db_path).expect("打开回滚后的数据库失败");
    let cards: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_cards", [], |row| row.get(0))
        .expect("统计卡片失败");
    let marker: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM app_settings WHERE key = ?1",
            params![BACKFILL_SETTING_KEY],
            |row| row.get(0),
        )
        .expect("统计回填标记失败");
    assert_eq!(cards, 0);
    assert_eq!(marker, 0);
}
