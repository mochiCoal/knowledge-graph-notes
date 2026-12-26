use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};

use crate::models::notes::{ParentIdChoice, TrashSubtreeRestoreOptions};
use crate::review::subtree_trash::*;
use crate::review::sync::sync_note_cards;

fn at(value: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(value)
        .expect("时间格式应合法")
        .with_timezone(&Utc)
}

fn now() -> DateTime<Utc> {
    at("2026-12-21T02:00:00Z")
}

fn conn() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("开启外键失败");
    crate::db::run_migrations(&conn).expect("执行迁移失败");
    conn
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
        .expect("统计表失败")
}

fn insert_course(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO courses (id, name, description, created_at, updated_at)
         VALUES (?1, ?2, '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, name],
    )
    .expect("插入课程失败");
}

fn insert_point(conn: &Connection, id: &str, course_id: &str, parent_id: Option<&str>, title: &str) {
    conn.execute(
        "INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, course_id, parent_id, title],
    )
    .expect("插入知识点失败");
}

fn insert_note(conn: &Connection, id: &str, point_id: &str, title: &str, content: &str) {
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, '2026-01-01T00:00:00Z', '2026-01-02T00:00:00Z')",
        params![id, point_id, title, content],
    )
    .expect("插入笔记失败");
}

fn seed_rich_subtree(conn: &Connection) {
    insert_course(conn, "c1", "数据结构");
    insert_course(conn, "c2", "操作系统");
    insert_point(conn, "p1", "c1", None, "线性结构");
    insert_point(conn, "p2", "c1", Some("p1"), "链表");
    insert_point(conn, "p3", "c1", None, "树");
    insert_point(conn, "p9", "c2", None, "进程");

    insert_note(
        conn,
        "n1",
        "p1",
        "线性结构笔记",
        "链表插入复杂度？ :: O(1) #card",
    );
    insert_note(
        conn,
        "n2",
        "p2",
        "已回收笔记",
        "栈的特点？ :: 后进先出 #card",
    );
    sync_note_cards(conn, "n1", "链表插入复杂度？ :: O(1) #card", now())
        .expect("同步笔记一卡片失败");
    sync_note_cards(conn, "n2", "栈的特点？ :: 后进先出 #card", now())
        .expect("同步笔记二卡片失败");

    for note_id in ["n1", "n2"] {
        let card_id: String = conn
            .query_row(
                "SELECT id FROM review_cards WHERE note_id = ?1",
                [note_id],
                |row| row.get(0),
            )
            .expect("读取卡片失败");
        conn.execute(
            "UPDATE review_states
             SET phase = 'review', due_at = '2026-12-22T00:00:00Z',
                 last_reviewed_at = '2026-12-20T00:00:00Z',
                 stability = 5.0, stability_fast = 5.0, difficulty = 5.0,
                 interval_days = 2, reps = 2, lapses = 1,
                 updated_at = '2026-12-20T00:00:00Z'
             WHERE card_id = ?1",
            [&card_id],
        )
        .expect("更新复习状态失败");
        conn.execute(
            "INSERT INTO review_logs
                (id, card_id, request_id, rating, phase_before, phase_after,
                 reviewed_at, day_key, state_after, model_version, parameters_hash)
             VALUES (?1, ?2, ?3, 3, 'review', 'review',
                     '2026-12-20T00:00:00Z', '2026-12-20', '{}', 'fsrs-7', 'hash')",
            params![format!("log-{note_id}"), card_id, format!("req-{note_id}")],
        )
        .expect("写入评分日志失败");
    }
    conn.execute(
        "INSERT INTO tags (id, name) VALUES ('t1', '重点')",
        [],
    )
    .expect("插入标签失败");
    conn.execute(
        "INSERT INTO note_tags (note_id, tag_id) VALUES ('n1', 't1')",
        [],
    )
    .expect("插入标签关联失败");
    conn.execute(
        "INSERT INTO note_trash (note_id, deleted_at, expire_at)
         VALUES ('n2', '2026-12-19T02:00:00Z', '2027-01-18T02:00:00Z')",
        [],
    )
    .expect("写入回收站标记失败");
    crate::review::history::write_snapshot(
        conn,
        "n1",
        "线性结构笔记",
        "旧版内容",
        crate::models::notes::NoteVersionSource::Manual,
        Some("初稿"),
        now(),
    )
    .expect("写入历史版本失败");
    conn.execute_batch(
        "
        INSERT INTO knowledge_relations
            (id, source_id, target_id, relation_type, description, created_at)
        VALUES ('r-in', 'p1', 'p2', 'contains', '', '2026-01-01T00:00:00Z'),
               ('r-ext', 'p2', 'p9', 'related', '', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("写入关联失败");
}

#[test]
fn captured_point_snapshot_physically_deletes_and_restores_full_state() {
    let conn = conn();
    seed_rich_subtree(&conn);

    let capture = capture_and_delete_point(&conn, "p1", now()).expect("删除子树失败");
    assert_eq!(capture.deletion.deleted_points, 2);
    assert_eq!(capture.deletion.deleted_notes, 2);
    assert_eq!(capture.point_ids, vec!["p1", "p2"]);
    assert_eq!(capture.note_ids.len(), 2);
    assert_eq!(count(&conn, "trash_subtrees"), 1);
    assert_eq!(count(&conn, "knowledge_points"), 2, "仅剩 p3 与 p9");
    assert_eq!(count(&conn, "notes"), 0);
    assert_eq!(count(&conn, "review_cards"), 0);
    assert_eq!(count(&conn, "review_states"), 0);
    assert_eq!(count(&conn, "review_logs"), 0);
    assert_eq!(count(&conn, "note_versions"), 0);
    assert_eq!(count(&conn, "note_trash"), 0);
    assert_eq!(count(&conn, "note_tags"), 0);
    assert_eq!(count(&conn, "knowledge_relations"), 0);

    let items = list_trash_subtrees_at(&conn, now()).expect("读取列表失败");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].entity_type, "knowledge_point");
    assert_eq!(items[0].root_title, "线性结构");
    assert_eq!(items[0].course_name.as_deref(), Some("数据结构"));
    assert_eq!(items[0].note_count, 2);
    assert_eq!(items[0].card_count, 2);
    assert_eq!(items[0].relation_count, 2);

    let preview =
        get_trash_subtree_restore_preview_at(&conn, &capture.batch_id).expect("预览失败");
    assert!(preview.course_exists);
    assert!(preview.original_parent_exists);
    assert_eq!(preview.duplicate_titles, Vec::<String>::new());
    assert_eq!(preview.relation_total, 2);
    assert_eq!(preview.internal_relation_count, 1);
    assert_eq!(preview.external_valid_count, 1);
    assert_eq!(preview.missing_relation_count, 0);
    assert_eq!(preview.tags_missing_count, 0);
    assert_eq!(preview.note_count, 2);
    assert_eq!(preview.card_count, 2);

    let outcome = restore_trash_subtree_at(
        &conn,
        &capture.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .expect("恢复子树失败");
    assert_eq!(outcome.result.restored_points, 2);
    assert_eq!(outcome.result.restored_notes, 2);
    assert_eq!(outcome.result.restored_cards, 2);
    assert_eq!(outcome.result.restored_relations, 2);
    assert_eq!(outcome.result.skipped_relations, 0);
    assert!(!outcome.result.renamed_root);
    assert_eq!(outcome.result.root_id, "p1");
    assert_eq!(count(&conn, "trash_subtrees"), 0);

    let child_parent: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM knowledge_points WHERE id = 'p2'",
            [],
            |row| row.get(0),
        )
        .expect("读取恢复后的父子关系失败");
    assert_eq!(child_parent.as_deref(), Some("p1"));
    let (phase, reps, lapses): (String, i64, i64) = conn
        .query_row(
            "SELECT rs.phase, rs.reps, rs.lapses
             FROM review_states rs JOIN review_cards rc ON rc.id = rs.card_id
             WHERE rc.note_id = 'n1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("读取恢复后的复习状态失败");
    assert_eq!((phase.as_str(), reps, lapses), ("review", 2, 1));
    assert_eq!(count(&conn, "review_logs"), 2);
    assert_eq!(count(&conn, "note_versions"), 1);
    assert_eq!(count(&conn, "note_tags"), 1);
    assert_eq!(count(&conn, "note_trash"), 1, "回收站标记随快照恢复");
    assert_eq!(count(&conn, "knowledge_relations"), 2);

    let again = restore_trash_subtree_at(
        &conn,
        &capture.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    );
    assert!(again.unwrap_err().starts_with("TRASH_ITEM_NOT_FOUND:"));
}

#[test]
fn restore_preview_and_conflict_options_follow_locked_rules() {
    let conn = conn();
    seed_rich_subtree(&conn);

    // 同级重名：默认保持原名
    let first = capture_and_delete_point(&conn, "p1", now()).expect("删除失败");
    insert_point(&conn, "p-dup", "c1", None, "线性结构");
    let preview = get_trash_subtree_restore_preview_at(&conn, &first.batch_id).expect("预览失败");
    assert_eq!(preview.duplicate_titles, vec!["线性结构".to_string()]);

    let keep = restore_trash_subtree_at(
        &conn,
        &first.batch_id,
        &TrashSubtreeRestoreOptions {
            parent_id: ParentIdChoice::Unset,
            on_duplicate_title: None,
        },
        now(),
    )
    .expect("保留重名恢复应成功");
    assert!(!keep.result.renamed_root);
    let same_title_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM knowledge_points
             WHERE course_id = 'c1' AND parent_id IS NULL AND title = '线性结构'",
            [],
            |row| row.get(0),
        )
        .expect("统计同名知识点失败");
    assert_eq!(same_title_count, 2);

    // 自动改名：（已恢复）→（已恢复 2）
    let second = capture_and_delete_point(&conn, "p1", now()).expect("再次删除失败");
    let renamed = restore_trash_subtree_at(
        &conn,
        &second.batch_id,
        &TrashSubtreeRestoreOptions {
            parent_id: ParentIdChoice::Unset,
            on_duplicate_title: Some("rename".into()),
        },
        now(),
    )
    .expect("改名恢复应成功");
    assert!(renamed.result.renamed_root);
    let title_one: String = conn
        .query_row(
            "SELECT title FROM knowledge_points WHERE id = 'p1'",
            [],
            |row| row.get(0),
        )
        .expect("读取改名结果失败");
    assert_eq!(title_one, "线性结构（已恢复）");

    conn.execute(
        "UPDATE knowledge_points SET title = '线性结构' WHERE id = 'p1'",
        [],
    )
    .expect("恢复原始标题失败");
    insert_point(&conn, "p-dup-2", "c1", None, "线性结构（已恢复）");
    let third = capture_and_delete_point(&conn, "p1", now()).expect("第三次删除失败");
    let renamed_again = restore_trash_subtree_at(
        &conn,
        &third.batch_id,
        &TrashSubtreeRestoreOptions {
            parent_id: ParentIdChoice::Unset,
            on_duplicate_title: Some("rename".into()),
        },
        now(),
    )
    .expect("第二次改名恢复应成功");
    assert!(renamed_again.result.renamed_root);
    let title_two: String = conn
        .query_row(
            "SELECT title FROM knowledge_points WHERE id = 'p1'",
            [],
            |row| row.get(0),
        )
        .expect("读取第二次改名结果失败");
    assert_eq!(title_two, "线性结构（已恢复 2）");

    // 原父节点缺失：未传 parentId 返回冲突；显式 null 恢复为根
    insert_point(&conn, "p-parent", "c1", None, "父节点");
    insert_point(&conn, "p-child", "c1", Some("p-parent"), "子节点");
    insert_note(&conn, "n-child", "p-child", "子笔记", "子内容");
    let child_batch = capture_and_delete_point(&conn, "p-child", now()).expect("删除子节点失败");
    capture_and_delete_point(&conn, "p-parent", now()).expect("删除父节点失败");
    let err = restore_trash_subtree_at(
        &conn,
        &child_batch.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .unwrap_err();
    assert!(err.starts_with("TRASH_RESTORE_CONFLICT:"), "{err}");
    assert!(err.contains("原父节点已不存在"), "{err}");
    let as_root = restore_trash_subtree_at(
        &conn,
        &child_batch.batch_id,
        &TrashSubtreeRestoreOptions {
            parent_id: ParentIdChoice::Root,
            on_duplicate_title: None,
        },
        now(),
    )
    .expect("恢复为根节点应成功");
    assert_eq!(as_root.result.restored_points, 1);
    let parent: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM knowledge_points WHERE id = 'p-child'",
            [],
            |row| row.get(0),
        )
        .expect("读取父节点失败");
    assert_eq!(parent, None);

    // 指定新父节点必须存在且在相同课程、不在本次恢复快照内
    insert_point(&conn, "p-other-course", "c2", None, "其它课程点");
    let child_batch2 = capture_and_delete_point(&conn, "p-child", now()).expect("再次删除失败");
    let wrong_course = restore_trash_subtree_at(
        &conn,
        &child_batch2.batch_id,
        &TrashSubtreeRestoreOptions {
            parent_id: ParentIdChoice::Existing("p-other-course".into()),
            on_duplicate_title: None,
        },
        now(),
    )
    .unwrap_err();
    assert!(wrong_course.starts_with("TRASH_RESTORE_CONFLICT:"));
    let bad_title = restore_trash_subtree_at(
        &conn,
        &child_batch2.batch_id,
        &TrashSubtreeRestoreOptions {
            parent_id: ParentIdChoice::Unset,
            on_duplicate_title: Some("merge".into()),
        },
        now(),
    )
    .unwrap_err();
    assert!(bad_title.starts_with("TRASH_RESTORE_CONFLICT:"));

    // 原课程缺失阻断，且课程恢复后再恢复知识点
    let point_batch = capture_and_delete_point(&conn, "p9", now()).expect("删除进程点失败");
    let course_batch = capture_and_delete_course(&conn, "c2", now()).expect("删除课程失败");
    for options in [
        TrashSubtreeRestoreOptions::default(),
        TrashSubtreeRestoreOptions {
            parent_id: ParentIdChoice::Root,
            on_duplicate_title: None,
        },
    ] {
        let err = restore_trash_subtree_at(&conn, &point_batch.batch_id, &options, now())
            .unwrap_err();
        assert_eq!(
            err,
            "TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点"
        );
    }
    let restored_course = restore_trash_subtree_at(
        &conn,
        &course_batch.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .expect("恢复课程失败");
    assert_eq!(restored_course.result.restored_points, 1);
    assert_eq!(restored_course.result.root_id, "c2");
    restore_trash_subtree_at(
        &conn,
        &point_batch.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .expect("课程恢复后应能恢复知识点");
}

#[test]
fn course_snapshot_and_orphan_point_snapshot_interact_and_expire() {
    let conn = conn();
    seed_rich_subtree(&conn);

    // p2 先单独入回收站，课程快照不应包含它
    let point_batch = capture_and_delete_point(&conn, "p2", now()).expect("删除子知识点失败");
    let course_batch = capture_and_delete_course(&conn, "c1", now()).expect("删除课程失败");
    assert_eq!(count(&conn, "courses"), 1, "仅剩 c2");
    assert_eq!(count(&conn, "knowledge_points"), 1, "仅剩 c2 下的 p9");
    assert_eq!(count(&conn, "notes"), 0);
    assert_eq!(count(&conn, "trash_subtrees"), 2);

    let items = list_trash_subtrees_at(&conn, now()).expect("读取列表失败");
    let course_item = items
        .iter()
        .find(|item| item.batch_id == course_batch.batch_id)
        .expect("课程快照应存在");
    assert_eq!(course_item.entity_type, "course");
    assert_eq!(course_item.root_title, "数据结构");
    assert_eq!(course_item.note_count, 1, "已单独回收的 p2 笔记不进入课程快照");
    assert_eq!(course_item.card_count, 1);

    // 单点快照因原课程缺失无法恢复
    let err = restore_trash_subtree_at(
        &conn,
        &point_batch.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .unwrap_err();
    assert_eq!(
        err,
        "TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点"
    );

    // 恢复课程后再恢复单点，原 ID / 卡片 / 状态 / 日志完整
    let restored_course = restore_trash_subtree_at(
        &conn,
        &course_batch.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .expect("恢复课程失败");
    assert_eq!(restored_course.result.restored_points, 2);
    assert_eq!(restored_course.result.restored_notes, 1);
    assert_eq!(restored_course.result.restored_cards, 1);
    assert_eq!(restored_course.result.restored_relations, 0);
    assert_eq!(restored_course.result.skipped_relations, 0, "关联已随单独删除的 p2 级联移除");

    restore_trash_subtree_at(
        &conn,
        &point_batch.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .expect("恢复单点失败");
    assert_eq!(count(&conn, "knowledge_points"), 4, "p1 p2 p3 p9");
    assert_eq!(count(&conn, "review_states"), 2);
    assert_eq!(count(&conn, "review_logs"), 2);
    assert_eq!(count(&conn, "note_versions"), 1);

    // 关联外部端点缺失时预览计数并实际跳过
    let batch = capture_and_delete_point(&conn, "p1", now()).expect("删除 p1 失败");
    conn.execute("DELETE FROM courses WHERE id = 'c2'", [])
        .expect("删除外部课程失败");
    let preview = get_trash_subtree_restore_preview_at(&conn, &batch.batch_id).expect("预览失败");
    assert_eq!(preview.missing_relation_count, 1);
    assert_eq!(preview.internal_relation_count, 1);
    let restored = restore_trash_subtree_at(
        &conn,
        &batch.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .expect("恢复失败");
    assert_eq!(restored.result.restored_relations, 1);
    assert_eq!(restored.result.skipped_relations, 1);

    // 过期与彻底删除
    let expiring = capture_and_delete_point(&conn, "p1", now()).expect("删除失败");
    conn.execute(
        "UPDATE trash_subtrees
         SET deleted_at = '2026-12-19T00:00:00Z', expire_at = '2026-12-20T00:00:00Z'
         WHERE id = ?1",
        [&expiring.batch_id],
    )
    .expect("修改到期时间失败");
    let err = restore_trash_subtree_at(
        &conn,
        &expiring.batch_id,
        &TrashSubtreeRestoreOptions::default(),
        now(),
    )
    .unwrap_err();
    assert!(err.starts_with("TRASH_ITEM_NOT_FOUND:"));
    let purged = crate::review::trash::purge_expired_trash(&conn, now()).expect("清理过期失败");
    assert_eq!(purged.subtrees_purged, 1);
    assert!(purge_trash_subtree_at(&conn, &expiring.batch_id)
        .unwrap_err()
        .starts_with("TRASH_ITEM_NOT_FOUND:"));

    let missing = get_trash_subtree_restore_preview_at(&conn, "missing");
    assert!(missing.unwrap_err().starts_with("TRASH_ITEM_NOT_FOUND:"));
}

#[test]
fn parent_id_option_json_distinguishes_missing_null_and_value() {
    let missing: TrashSubtreeRestoreOptions = serde_json::from_str("{}").expect("解析缺省失败");
    assert_eq!(missing.parent_id, ParentIdChoice::Unset);
    let root: TrashSubtreeRestoreOptions =
        serde_json::from_str(r#"{"parentId":null,"onDuplicateTitle":"rename"}"#)
            .expect("解析 null 失败");
    assert_eq!(root.parent_id, ParentIdChoice::Root);
    assert_eq!(root.on_duplicate_title.as_deref(), Some("rename"));
    let existing: TrashSubtreeRestoreOptions =
        serde_json::from_str(r#"{"parentId":" kp-1 "}"#).expect("解析 ID 失败");
    assert_eq!(existing.parent_id, ParentIdChoice::Existing("kp-1".into()));
}
