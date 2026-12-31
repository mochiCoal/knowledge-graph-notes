use chrono::{Duration, Utc};
use rusqlite::Connection;

use crate::commands::note::{
    SaveNotePayload, delete_note_at_with_hooks, ensure_note_exportable,
    history_policy_for_save_reason, purge_note_with_hooks, restore_note_version_with_hooks,
    restore_note_with_hooks, save_note_with_history_and_hooks, trash_note_at_in_transaction,
};
use crate::commands::note_trash::{empty_trash_with_hooks, list_trash_notes_at};
use crate::models::notes::{HistoryPolicy, NoteVersionSource, TrashSubtreeRestoreOptions};
use crate::models::review::ListReviewCardsInput;
use crate::test_support::{
    FIXTURE_CARD_A_DUE, FIXTURE_CARD_TRASH, FIXTURE_NOTE_A, FIXTURE_NOTE_B, FIXTURE_NOTE_TRASH,
    fixture_now, fixture_timezone, seed_standard_fixture,
};

fn fixed_at(value: &str) -> chrono::DateTime<Utc> {
    chrono::DateTime::parse_from_rfc3339(value)
        .expect("时间格式应合法")
        .with_timezone(&Utc)
}

fn conn() -> Connection {
    let conn = Connection::open_in_memory().expect("打开内存数据库失败");
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("开启外键失败");
    seed_standard_fixture(&conn).expect("写入标准夹具失败");
    conn
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
        .expect("统计表失败")
}

#[test]
fn migration_007_008_upgrade_v6_replay_and_startup_cleanup() {
    let dir = tempfile::tempdir().expect("创建临时目录失败");
    let path = dir.path().join("v6.db");
    let report =
        crate::test_support::create_v6_database_at(&path).expect("创建 v6 数据库失败");
    assert_eq!(report.schema_version, 6);
    assert!(!report.note_versions_table_exists);
    assert!(!report.note_trash_table_exists);
    assert!(!report.trash_subtrees_table_exists);
    assert!(!report.ai_card_proposals_table_exists);

    {
        let conn = Connection::open(&path).expect("打开 v6 失败");
        conn.execute_batch("PRAGMA foreign_keys = ON;").expect("开启外键失败");
        crate::db::run_migrations(&conn).expect("升级到最新迁移失败");
        assert_eq!(crate::db::current_schema_version(), 15);
        assert!(crate::test_support::table_exists(&conn, "note_versions"));
        assert!(crate::test_support::table_exists(&conn, "note_trash"));
        assert!(crate::test_support::table_exists(&conn, "trash_subtrees"));
        assert!(crate::test_support::table_exists(&conn, "ai_card_proposals"));
        assert!(crate::test_support::table_exists(&conn, "chat_message_mentions"));
        let retention: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'trash.retention_days'",
                [],
                |row| row.get(0),
            )
            .expect("读取默认保留期限失败");
        assert_eq!(retention, "30");

        // 修改设置后重放迁移应保留用户值
        crate::review::trash::update_trash_settings(&conn, 7, fixture_now()).expect("更新设置失败");
        conn.execute_batch(include_str!("../../migrations/007_note_history_trash.sql"))
            .expect("重放 007 失败");
        crate::db::run_migrations(&conn).expect("重放全部迁移失败");
        let retention_after: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'trash.retention_days'",
                [],
                |row| row.get(0),
            )
            .expect("读取重放后的设置失败");
        assert_eq!(retention_after, "7");

        conn.execute(
            "INSERT INTO note_trash (note_id, deleted_at, expire_at)
             VALUES (?1, '1999-12-01T00:00:00Z', '2000-01-01T00:00:00Z')",
            [FIXTURE_NOTE_TRASH],
        )
        .expect("写入过期回收站标记失败");
        conn.execute(
            "INSERT INTO ai_card_proposals
                (id, note_id, knowledge_point_id, selection_start, selection_end,
                 selected_text, card_kind, requested_count, base_content_hash,
                 base_updated_at, candidates_json, status, created_at, updated_at)
             VALUES ('p-old', ?1, 'fx-kp-linked', 0, 4, '测试', 'basic', 1, 'h',
                     '2026-12-01T00:00:00Z', '[]', 'pending',
                     '2000-01-01T00:00:00Z', '2000-01-01T00:00:00Z')",
            [FIXTURE_NOTE_A],
        )
        .expect("写入过期提案失败");
    }

    crate::db::initialize_database_at(&path).expect("启动初始化失败");
    let conn = Connection::open(&path).expect("重新打开数据库失败");
    conn.execute_batch("PRAGMA foreign_keys = ON;").expect("开启外键失败");
    assert_eq!(
        crate::review::trash::note_state(&conn, FIXTURE_NOTE_TRASH)
            .expect("读取笔记状态失败"),
        crate::review::trash::NoteState::Missing
    );
    assert_eq!(count(&conn, "notes"), 3, "过期回收站笔记已物理清理，其余数据保留");
    let proposal_status: String = conn
        .query_row(
            "SELECT status FROM ai_card_proposals WHERE id = 'p-old'",
            [],
            |row| row.get(0),
        )
        .expect("读取提案状态失败");
    assert_eq!(proposal_status, "expired");
    assert_eq!(count(&conn, "review_cards"), 5, "过期笔记的卡片级联清理");
}

#[test]
fn history_snapshot_dedupe_merge_trim_and_query_rules() {
    let conn = conn();
    let now = fixed_at("2026-12-21T02:00:00Z");

    // 手动版本：去重、标签校验
    let created = crate::review::history::create_manual_version(
        &conn,
        FIXTURE_NOTE_A,
        Some(" 重要版本 "),
        now,
    )
    .expect("创建手动版本失败");
    assert_eq!(created.source, "manual");
    assert_eq!(created.label.as_deref(), Some("重要版本"));
    let again = crate::review::history::create_manual_version(
        &conn,
        FIXTURE_NOTE_A,
        Some("第二次"),
        now + Duration::minutes(1),
    )
    .expect("重复创建应复用最新版本");
    assert_eq!(again.id, created.id, "相同内容不重复写快照");
    let long_label = "长".repeat(41);
    let err = crate::review::history::create_manual_version(
        &conn,
        FIXTURE_NOTE_A,
        Some(&long_label),
        now,
    )
    .unwrap_err();
    assert!(err.starts_with("NOTE_VERSION_INVALID:"), "{err}");

    // 自动保存 10 分钟合并、强制来源不合并
    assert!(crate::review::history::write_snapshot(
        &conn,
        FIXTURE_NOTE_A,
        "标题",
        "内容一",
        NoteVersionSource::Auto,
        None,
        now + Duration::minutes(20),
    )
    .expect("写入自动版本失败")
    .is_some());
    assert!(crate::review::history::write_snapshot(
        &conn,
        FIXTURE_NOTE_A,
        "标题",
        "内容一",
        NoteVersionSource::Auto,
        None,
        now + Duration::minutes(21),
    )
    .expect("去重失败")
    .is_none());
    assert!(crate::review::history::write_snapshot(
        &conn,
        FIXTURE_NOTE_A,
        "标题",
        "内容二",
        NoteVersionSource::Auto,
        None,
        now + Duration::minutes(25),
    )
    .expect("合并失败")
    .is_none());
    assert!(crate::review::history::write_snapshot(
        &conn,
        FIXTURE_NOTE_A,
        "标题",
        "内容三",
        NoteVersionSource::Auto,
        None,
        now + Duration::minutes(31),
    )
    .expect("超过窗口写入失败")
    .is_some());
    assert!(crate::review::history::write_snapshot(
        &conn,
        FIXTURE_NOTE_A,
        "标题",
        "内容四",
        NoteVersionSource::ImportOverwrite,
        None,
        now + Duration::minutes(32),
    )
    .expect("强制版本失败")
    .is_some());
    assert!(crate::review::history::write_snapshot(
        &conn,
        FIXTURE_NOTE_A,
        "标题",
        "内容四",
        NoteVersionSource::AiUpdate,
        None,
        now + Duration::minutes(33),
    )
    .expect("强制来源同内容应去重失败")
    .is_none());

    // 列表仅活跃笔记可读；回收站中可直接读取单个版本
    let versions = crate::review::history::list_versions(&conn, FIXTURE_NOTE_A, None, None)
        .expect("读取版本列表失败");
    assert!(versions.len() >= 4);
    assert_eq!(versions[0].source, "import_overwrite", "最新版本排在最前");
    let detail = crate::review::history::get_version(&conn, &created.id).expect("读取详情失败");
    assert_eq!(detail.note_id, FIXTURE_NOTE_A);
    assert_eq!(detail.label.as_deref(), Some("重要版本"));

    conn.execute(
        "INSERT INTO note_trash (note_id, deleted_at, expire_at)
         VALUES (?1, '2026-12-19T02:00:00Z', '2027-01-18T02:00:00Z')",
        [FIXTURE_NOTE_A],
    )
    .expect("移入回收站失败");
    let err = crate::review::history::list_versions(&conn, FIXTURE_NOTE_A, None, None)
        .unwrap_err();
    assert!(err.starts_with("NOTE_TRASHED:"), "{err}");
    let err = crate::review::history::create_manual_version(&conn, FIXTURE_NOTE_A, None, now)
        .unwrap_err();
    assert!(err.starts_with("NOTE_TRASHED:"), "{err}");
    assert!(
        crate::review::history::get_version(&conn, &created.id).is_ok(),
        "回收站笔记的历史版本详情仍可读"
    );
    let missing = crate::review::history::list_versions(&conn, "missing", None, None).unwrap_err();
    assert!(missing.starts_with("NOTE_NOT_FOUND:"), "{missing}");
    let missing_version = crate::review::history::get_version(&conn, "missing").unwrap_err();
    assert!(missing_version.starts_with("NOTE_VERSION_NOT_FOUND:"));

    // 裁剪：超过 50 条优先删除最旧 auto，其次删除最旧版本
    conn.execute(
        "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES ('n-trim', 'fx-kp-linked', '裁剪', 'v0',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    )
    .expect("插入裁剪笔记失败");
    let base = fixed_at("2026-01-02T00:00:00Z");
    for index in 0..50 {
        crate::review::history::write_snapshot(
            &conn,
            "n-trim",
            "裁剪",
            &format!("manual-{index}"),
            NoteVersionSource::Manual,
            None,
            base + Duration::minutes(index),
        )
        .expect("写入手动版本失败");
    }
    assert_eq!(
        count_versions(&conn, "n-trim"),
        50,
        "达到上限前不应裁剪"
    );
    let auto_id = crate::review::history::write_snapshot(
        &conn,
        "n-trim",
        "裁剪",
        "auto-newest",
        NoteVersionSource::Auto,
        None,
        base + Duration::minutes(200),
    )
    .expect("写入自动版本失败")
    .expect("应返回新版本");
    assert_eq!(count_versions(&conn, "n-trim"), 50);
    assert!(
        !version_exists(&conn, &auto_id),
        "超限时优先删除 auto 版本，即使它是最新时间"
    );
    crate::review::history::write_snapshot(
        &conn,
        "n-trim",
        "裁剪",
        "manual-extra",
        NoteVersionSource::Manual,
        None,
        base + Duration::minutes(201),
    )
    .expect("写入额外手动版本失败");
    assert_eq!(count_versions(&conn, "n-trim"), 50);
    let oldest_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM note_versions WHERE note_id = 'n-trim' AND content = 'manual-0')",
            [],
            |row| row.get(0),
        )
        .expect("检查最旧版本失败");
    assert!(!oldest_exists, "没有 auto 后删除最旧整体版本");
}

fn count_versions(conn: &Connection, note_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM note_versions WHERE note_id = ?1",
        [note_id],
        |row| row.get(0),
    )
    .expect("统计版本失败")
}

fn version_exists(conn: &Connection, version_id: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM note_versions WHERE id = ?1)",
        [version_id],
        |row| row.get::<_, i64>(0),
    )
    .expect("检查版本失败")
        != 0
}

fn insert_rag_hook_profile(conn: &Connection) {
    conn.execute_batch(
        "
        INSERT INTO embedding_profiles
            (id, provider_id, label, model, dim, normalize, chunk_size, chunk_overlap,
             scope, created_at, updated_at)
        VALUES ('p-hook', 'builtin-local-onnx', '钩子测试配置', 'bge-small-zh-v1.5', 512, 1,
                400, 50, 'all', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO rag_index_status
            (profile_id, status, active_generation, chunk_count, updated_at)
        VALUES ('p-hook', 'ready', 1, 0, '2026-01-01T00:00:00Z');
        ",
    )
    .expect("写入索引配置失败");
}

fn save_a(
    conn: &Connection,
    note_id: Option<&str>,
    content: &str,
    now: chrono::DateTime<Utc>,
    policy: HistoryPolicy,
) -> crate::models::note::Note {
    save_note_with_history_and_hooks(
        conn,
        SaveNotePayload {
            note_id: note_id.map(str::to_string),
            knowledge_point_id: "fx-kp-array".to_string(),
            title: "A 笔记".to_string(),
            content: content.to_string(),
        },
        now,
        policy,
        None,
    )
    .expect("保存笔记失败")
    .0
}

#[test]
fn save_core_snapshots_restore_version_only_changes_a_and_triggers_hooks() {
    let conn = conn();
    insert_rag_hook_profile(&conn);
    let base = fixed_at("2026-12-21T02:00:00Z");

    assert_eq!(
        history_policy_for_save_reason(None).unwrap(),
        HistoryPolicy::Auto
    );
    assert_eq!(
        history_policy_for_save_reason(Some("auto")).unwrap(),
        HistoryPolicy::Auto
    );
    assert_eq!(
        history_policy_for_save_reason(Some("import")).unwrap(),
        HistoryPolicy::Forced(NoteVersionSource::ImportOverwrite)
    );
    let invalid = history_policy_for_save_reason(Some("manual")).unwrap_err();
    assert!(invalid.starts_with("NOTE_SAVE_REASON_INVALID:"), "{invalid}");

    // 新建笔记不写快照
    let original = "# A\n\nQ1 :: O(1) #card\n\nQ2 :: O(n) #card";
    let note_a = save_a(&conn, None, original, base, HistoryPolicy::Auto);
    assert_eq!(count_versions(&conn, &note_a.id), 0);
    let note_b = save_note_with_history_and_hooks(
        &conn,
        SaveNotePayload {
            note_id: None,
            knowledge_point_id: "fx-kp-linear".to_string(),
            title: "B 笔记".to_string(),
            content: "QB :: B #card".to_string(),
        },
        base,
        HistoryPolicy::Auto,
        None,
    )
    .expect("保存 B 失败")
    .0;
    assert_eq!(count_versions(&conn, &note_b.id), 0);

    // 普通保存写 auto 旧稿；10 分钟内继续合并且不新增
    save_a(
        &conn,
        Some(&note_a.id),
        "# A\n\nQ1 :: O(2) #card\n\nQ2 :: O(n) #card",
        base + Duration::minutes(1),
        HistoryPolicy::Auto,
    );
    save_a(
        &conn,
        Some(&note_a.id),
        "# A\n\nQ1 :: O(2b) #card\n\nQ2 :: O(n) #card",
        base + Duration::minutes(5),
        HistoryPolicy::Auto,
    );
    assert_eq!(count_versions(&conn, &note_a.id), 1);
    let auto_version = crate::review::history::list_versions(&conn, &note_a.id, None, None)
        .expect("读取版本失败")[0]
        .clone();
    assert_eq!(auto_version.source, "auto");
    let auto_detail = crate::review::history::get_version(&conn, &auto_version.id).unwrap();
    assert_eq!(auto_detail.content, original);

    // 导入覆盖强制写 import_overwrite，即使处于 auto 窗口内
    save_a(
        &conn,
        Some(&note_a.id),
        "# A\n\nQ1 :: O(3) #card\n\nQ2 :: O(n) #card",
        base + Duration::minutes(6),
        HistoryPolicy::Forced(NoteVersionSource::ImportOverwrite),
    );
    let imported = crate::review::history::list_versions(&conn, &note_a.id, None, None)
        .expect("读取版本失败")[0]
        .clone();
    assert_eq!(imported.source, "import_overwrite");
    assert_eq!(
        crate::review::history::get_version(&conn, &imported.id)
            .unwrap()
            .content,
        "# A\n\nQ1 :: O(2b) #card\n\nQ2 :: O(n) #card"
    );

    // AI 改写与撤销（pre_restore）来源
    save_a(
        &conn,
        Some(&note_a.id),
        "# A\n\nQ1 :: O(4) #card\n\nQ2 :: O(n) #card",
        base + Duration::minutes(7),
        HistoryPolicy::Forced(NoteVersionSource::AiUpdate),
    );
    let ai_version = crate::review::history::list_versions(&conn, &note_a.id, None, None)
        .expect("读取版本失败")[0]
        .clone();
    assert_eq!(ai_version.source, "ai_update");
    save_a(
        &conn,
        Some(&note_a.id),
        "# A\n\nQ1 :: O(3) #card\n\nQ2 :: O(n) #card",
        base + Duration::minutes(8),
        HistoryPolicy::Forced(NoteVersionSource::PreRestore),
    );
    let pre_restore = crate::review::history::list_versions(&conn, &note_a.id, None, None)
        .expect("读取版本失败")[0]
        .clone();
    assert_eq!(pre_restore.source, "pre_restore");

    // B 的新修改
    save_note_with_history_and_hooks(
        &conn,
        SaveNotePayload {
            note_id: Some(note_b.id.clone()),
            knowledge_point_id: "fx-kp-linear".to_string(),
            title: "B 笔记（新）".to_string(),
            content: "QB :: B2 #card".to_string(),
        },
        base + Duration::minutes(9),
        HistoryPolicy::Forced(NoteVersionSource::ImportOverwrite),
        None,
    )
    .expect("更新 B 失败");
    let b_versions_before = count_versions(&conn, &note_b.id);
    let b_before = crate::commands::note::find_note(&conn, &note_b.id)
        .unwrap()
        .unwrap();

    // 清空脏源，验证恢复版本触发保存钩子
    conn.execute("DELETE FROM rag_dirty_sources", []).expect("清理脏源失败");

    let before_restore: String = conn
        .query_row(
            "SELECT content FROM notes WHERE id = ?1",
            [&note_a.id],
            |row| row.get(0),
        )
        .expect("读取恢复前内容失败");
    let restored = restore_note_version_with_hooks(
        &conn,
        &note_a.id,
        &auto_version.id,
        base + Duration::minutes(20),
        None,
    )
    .expect("恢复版本失败");
    assert_eq!(restored.note.id, note_a.id);
    assert_eq!(restored.note.title, auto_version.title);
    assert_eq!(restored.note.content, original);
    let pre_id = restored
        .pre_restore_version_id
        .expect("应写入恢复前快照");
    let pre_detail = crate::review::history::get_version(&conn, &pre_id).expect("读取前快照失败");
    assert_eq!(pre_detail.source, "pre_restore");
    assert_eq!(pre_detail.content, before_restore);
    let active_cards: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM review_cards WHERE note_id = ?1 AND status = 'active'",
            [&note_a.id],
            |row| row.get(0),
        )
        .expect("统计活跃卡片失败");
    assert_eq!(active_cards, 2, "恢复后卡片按版本内容同步");
    let fronts: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT front_md FROM review_cards WHERE note_id = ?1 AND status = 'active'")
            .expect("准备查询失败");
        let rows = stmt
            .query_map([&note_a.id], |row| row.get(0))
            .expect("查询卡片失败")
            .collect::<Result<Vec<String>, _>>()
            .expect("读取卡片失败");
        rows
    };
    assert!(fronts.iter().any(|front| front == "Q1"), "{fronts:?}");
    assert!(fronts.iter().any(|front| front == "Q2"), "{fronts:?}");
    let dirty: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM rag_dirty_sources
             WHERE profile_id = 'p-hook' AND source_kind = 'note' AND source_id = ?1",
            [&note_a.id],
            |row| row.get(0),
        )
        .expect("查询脏源失败");
    assert_eq!(dirty, 1, "恢复版本后应触发 RAG 保存钩子");

    // 只影响 A，不改变 B
    let b_after = crate::commands::note::find_note(&conn, &note_b.id)
        .unwrap()
        .unwrap();
    assert_eq!(b_after.title, b_before.title);
    assert_eq!(b_after.content, b_before.content);
    assert_eq!(count_versions(&conn, &note_b.id), b_versions_before);

    // 错误：版本不属于笔记、回收站笔记、回收站笔记不可创建版本
    let foreign = restore_note_version_with_hooks(
        &conn,
        &note_b.id,
        &auto_version.id,
        base + Duration::minutes(21),
        None,
    )
    .unwrap_err();
    assert!(foreign.starts_with("NOTE_VERSION_NOT_FOUND:"), "{foreign}");
    delete_note_at_with_hooks(&conn, &note_a.id, base + Duration::minutes(22), None)
        .expect("移入回收站失败");
    let trashed = restore_note_version_with_hooks(
        &conn,
        &note_a.id,
        &auto_version.id,
        base + Duration::minutes(23),
        None,
    )
    .unwrap_err();
    assert!(trashed.starts_with("NOTE_TRASHED:"), "{trashed}");
}

#[test]
fn trash_settings_lifecycle_purge_and_empty_behavior() {
    let conn = conn();
    let now = fixture_now();

    assert_eq!(
        crate::review::trash::get_trash_settings(&conn)
            .expect("读取设置失败")
            .retention_days,
        30
    );
    for bad in [0, 366, -1] {
        let err = crate::review::trash::update_trash_settings(&conn, bad, now).unwrap_err();
        assert!(err.starts_with("TRASH_SETTING_INVALID:"), "{err}");
    }
    assert_eq!(
        crate::review::trash::update_trash_settings(&conn, 365, now)
            .expect("更新 365 失败")
            .retention_days,
        365
    );
    assert_eq!(
        crate::review::trash::update_trash_settings(&conn, 7, now)
            .expect("更新 7 失败")
            .retention_days,
        7
    );
    let untouched_expire: String = conn
        .query_row(
            "SELECT expire_at FROM note_trash WHERE note_id = ?1",
            [FIXTURE_NOTE_TRASH],
            |row| row.get(0),
        )
        .expect("读取旧回收站条失败");
    assert_eq!(untouched_expire, crate::test_support::FIXTURE_TRASH_EXPIRE_AT);

    // 损坏设置值回退默认 30，但保留期限不改变旧行
    conn.execute(
        "UPDATE app_settings SET value = 'abc' WHERE key = 'trash.retention_days'",
        [],
    )
    .expect("写入损坏设置失败");
    assert_eq!(
        crate::review::trash::get_trash_settings(&conn)
            .expect("读取损坏设置失败")
            .retention_days,
        30
    );
    crate::review::trash::update_trash_settings(&conn, 7, now).expect("恢复设置失败");

    // 删除 A：新期限 7 天，保留卡片/状态/日志
    let cards_a_before: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM review_cards WHERE note_id = ?1",
            [FIXTURE_NOTE_A],
            |row| row.get(0),
        )
        .expect("统计卡片失败");
    let states_before = count(&conn, "review_states");
    let logs_before = count(&conn, "review_logs");
    let tags_before = count(&conn, "note_tags");
    delete_note_at_with_hooks(&conn, FIXTURE_NOTE_A, now, None).expect("移入回收站失败");
    let (deleted_at, expire_at): (String, String) = conn
        .query_row(
            "SELECT deleted_at, expire_at FROM note_trash WHERE note_id = ?1",
            [FIXTURE_NOTE_A],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取回收站行失败");
    assert_eq!(deleted_at, crate::review::trash::format_utc(now));
    assert_eq!(
        expire_at,
        crate::review::trash::format_utc(now + Duration::days(7))
    );
    assert_eq!(count(&conn, "notes"), 4);
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM review_cards WHERE note_id = ?1",
            [FIXTURE_NOTE_A],
            |row| row.get::<_, i64>(0)
        )
        .expect("统计卡片失败"),
        cards_a_before
    );
    assert_eq!(count(&conn, "review_states"), states_before);
    assert_eq!(count(&conn, "review_logs"), logs_before);
    assert_eq!(count(&conn, "note_tags"), tags_before);
    assert!(ensure_note_exportable(&conn, FIXTURE_NOTE_A).unwrap_err().starts_with("NOTE_TRASHED:"));

    // 重复删除幂等，不修改原到期时间
    delete_note_at_with_hooks(&conn, FIXTURE_NOTE_A, now + Duration::days(1), None)
        .expect("重复删除应幂等");
    let expire_again: String = conn
        .query_row(
            "SELECT expire_at FROM note_trash WHERE note_id = ?1",
            [FIXTURE_NOTE_A],
            |row| row.get(0),
        )
        .expect("读回到期时间失败");
    assert_eq!(expire_again, expire_at);
    let missing_delete =
        delete_note_at_with_hooks(&conn, "missing", now, None).unwrap_err();
    assert!(missing_delete.starts_with("NOTE_NOT_FOUND:"));

    // 列表
    let items = list_trash_notes_at(&conn, now, None).expect("读取回收站列表失败");
    assert_eq!(items.len(), 2);
    let item_a = items
        .iter()
        .find(|item| item.note_id == FIXTURE_NOTE_A)
        .expect("回收站应包含 A");
    assert_eq!(item_a.course_id, "fx-course-ds");
    assert_eq!(item_a.knowledge_point_id, "fx-kp-linked");
    assert_eq!(item_a.remaining_days, 7);
    assert_eq!(item_a.active_card_count, 2);
    assert!(!item_a.excerpt.is_empty());

    // 恢复 A，不重新同步卡片，进度与日志保留
    let restored = restore_note_with_hooks(&conn, FIXTURE_NOTE_A, None).expect("恢复失败");
    assert_eq!(restored.id, FIXTURE_NOTE_A);
    let again_restore = restore_note_with_hooks(&conn, FIXTURE_NOTE_A, None).unwrap_err();
    assert!(again_restore.starts_with("TRASH_ITEM_NOT_FOUND:"));
    let active_restore = restore_note_with_hooks(&conn, FIXTURE_NOTE_B, None).unwrap_err();
    assert!(active_restore.starts_with("TRASH_ITEM_NOT_FOUND:"));
    let active_purge = purge_note_with_hooks(&conn, FIXTURE_NOTE_B, None).unwrap_err();
    assert!(active_purge.starts_with("TRASH_ITEM_NOT_FOUND:"));
    assert_eq!(count(&conn, "review_states"), states_before);
    assert_eq!(count(&conn, "review_logs"), logs_before);
    let reps: i64 = conn
        .query_row(
            "SELECT reps FROM review_states WHERE card_id = ?1",
            [FIXTURE_CARD_A_DUE],
            |row| row.get(0),
        )
        .expect("读取恢复后的状态失败");
    assert_eq!(reps, 5);

    // 彻底删除：级联清理版本、标签、卡片、状态、日志
    crate::review::history::write_snapshot(
        &conn,
        FIXTURE_NOTE_A,
        "版本",
        "内容",
        NoteVersionSource::Manual,
        None,
        now,
    )
    .expect("写入版本失败");
    delete_note_at_with_hooks(&conn, FIXTURE_NOTE_A, now, None).expect("再次移入失败");
    purge_note_with_hooks(&conn, FIXTURE_NOTE_A, None).expect("彻底删除失败");
    assert_eq!(
        crate::review::trash::note_state(&conn, FIXTURE_NOTE_A).unwrap(),
        crate::review::trash::NoteState::Missing
    );
    for query in [
        "SELECT COUNT(*) FROM notes WHERE id = 'fx-note-a'",
        "SELECT COUNT(*) FROM note_trash WHERE note_id = 'fx-note-a'",
        "SELECT COUNT(*) FROM review_cards WHERE note_id = 'fx-note-a'",
        "SELECT COUNT(*) FROM note_versions WHERE note_id = 'fx-note-a'",
        "SELECT COUNT(*) FROM note_tags WHERE note_id = 'fx-note-a'",
    ] {
        let value: i64 = conn.query_row(query, [], |row| row.get(0)).expect("统计失败");
        assert_eq!(value, 0, "{query}");
    }
    let _ = (
        FIXTURE_CARD_TRASH,
        FIXTURE_CARD_A_DUE,
        TrashSubtreeRestoreOptions::default(),
    );
}

#[test]
fn empty_trash_and_expired_purge_clear_notes_and_subtrees() {
    let conn = conn();
    let now = fixture_now();

    // 过期回收站 A（修改时间为过去）由 purge_expired_trash 清理
    conn.execute(
        "UPDATE note_trash
         SET deleted_at = '2026-01-01T00:00:00Z', expire_at = '2026-01-02T00:00:00Z'
         WHERE note_id = ?1",
        [FIXTURE_NOTE_TRASH],
    )
    .expect("修改过期时间失败");
    let outcome = crate::review::trash::purge_expired_trash(&conn, now).expect("清理过期失败");
    assert_eq!(outcome.notes_purged, 1);
    assert!(outcome.purged_note_ids.contains(&FIXTURE_NOTE_TRASH.to_string()));
    assert_eq!(
        crate::review::trash::note_state(&conn, FIXTURE_NOTE_TRASH).unwrap(),
        crate::review::trash::NoteState::Missing
    );

    // 再移入两篇笔记并写入子树快照，清空全部
    delete_note_at_with_hooks(&conn, FIXTURE_NOTE_A, now, None).expect("移入 A 失败");
    delete_note_at_with_hooks(&conn, FIXTURE_NOTE_B, now, None).expect("移入 B 失败");
    conn.execute(
        "INSERT INTO trash_subtrees
            (id, entity_type, root_id, course_id, parent_id, root_title,
             deleted_at, expire_at, format_version, snapshot_json, created_at)
         VALUES ('batch-1', 'knowledge_point', 'fx-kp-array', 'fx-course-ds', NULL,
                 '数组', '2026-12-20T00:00:00Z', '2027-01-19T00:00:00Z', 1, '{}',
                 '2026-12-20T00:00:00Z')",
        [],
    )
    .expect("写入子树快照失败");

    let result = empty_trash_with_hooks(&conn, now, None).expect("清空回收站失败");
    assert_eq!(result.notes_purged, 2);
    assert_eq!(result.subtrees_purged, 1);
    assert_eq!(count(&conn, "note_trash"), 0);
    assert_eq!(count(&conn, "trash_subtrees"), 0);
    assert_eq!(
        crate::review::trash::note_state(&conn, FIXTURE_NOTE_A).unwrap(),
        crate::review::trash::NoteState::Missing
    );
    assert_eq!(count(&conn, "notes"), 1, "仅剩未入回收站的 OS 笔记");
}

#[test]
fn trashed_notes_hidden_across_lists_search_dashboard_review_and_restore_back() {
    let conn = conn();
    let now = fixture_now();

    // 列表 / 搜索 / 知识点精确跳转
    let summaries = crate::commands::note::list_summaries(&conn, None, None)
        .expect("列表失败");
    assert!(summaries.iter().all(|item| item.id != FIXTURE_NOTE_TRASH));
    assert_eq!(summaries.len(), 3);
    let searched = crate::commands::note::list_summaries(&conn, Some("均摊"), None)
        .expect("搜索失败");
    assert!(searched.is_empty());
    let titles = crate::commands::note::point_note_titles(&conn, "fx-kp-array")
        .expect("读取直属笔记失败");
    assert!(titles.is_empty());
    let err = crate::commands::note::resolve_point_note(
        &conn,
        "fx-kp-array",
        Some(FIXTURE_NOTE_TRASH),
    )
    .unwrap_err();
    assert_eq!(err, "来源笔记已失效或已被删除，请刷新后重试");
    assert!(
        crate::commands::note::resolve_point_note(&conn, "fx-kp-array", None)
            .expect("解析失败")
            .is_none()
    );
    assert!(crate::commands::note::find_active_note(&conn, FIXTURE_NOTE_TRASH)
        .expect("读取失败")
        .is_none());

    // 全局搜索与首页概览
    let search = crate::commands::search::search_all(&conn, "动态数组").expect("全局搜索失败");
    assert!(search.notes.is_empty());
    let overview = crate::commands::dashboard::dashboard_overview(&conn).expect("概览失败");
    assert_eq!(overview.stats.note_count, 3);
    assert!(overview.recent_notes.iter().all(|note| note.id != FIXTURE_NOTE_TRASH));
    let array_point = overview
        .recent_points
        .iter()
        .find(|point| point.id == "fx-kp-array")
        .expect("最近知识点应包含数组");
    assert_eq!(array_point.note_count, 0);

    // 复习队列 / 概览 / 卡片列表 / 预览 / 摘要
    let queue =
        crate::commands::review::get_review_queue_at(&conn, None, now, fixture_timezone())
            .expect("读取队列失败");
    assert!(queue.items.iter().all(|item| item.card_id != FIXTURE_CARD_TRASH));
    assert!(
        queue.items.iter().any(|item| item.card_id == FIXTURE_CARD_A_DUE),
        "活跃到期卡仍应入队"
    );
    let next_due = crate::review::queue::next_due_at(&conn, now).expect("读取下次到期失败");
    assert_eq!(next_due.as_deref(), Some("2026-12-28T02:00:00Z"));
    let review_overview =
        crate::commands::review::get_review_overview_at(&conn, now, fixture_timezone())
            .expect("读取复习概览失败");
    assert_eq!(review_overview.totals.active_cards, 4);
    assert_eq!(review_overview.totals.orphaned_cards, 1);
    let cards = crate::commands::review::list_review_cards_at(
        &conn,
        &ListReviewCardsInput::default(),
    )
    .expect("读取卡片列表失败");
    assert_eq!(cards.total, 5);
    assert!(cards.items.iter().all(|card| card.card_id != FIXTURE_CARD_TRASH));
    let preview = crate::commands::review::preview_review_at(
        &conn,
        FIXTURE_CARD_TRASH,
        now,
        fixture_timezone(),
    )
    .unwrap_err();
    assert!(preview.contains("REVIEW_"), "{preview}");
    let summary =
        crate::commands::review::get_note_review_summary_at(&conn, FIXTURE_NOTE_TRASH, now)
            .unwrap_err();
    assert!(summary.contains("REVIEW_NOTE_NOT_FOUND"), "{summary}");

    // 恢复后全部可见，卡片状态与日志原样保留
    restore_note_with_hooks(&conn, FIXTURE_NOTE_TRASH, None).expect("恢复失败");
    let summaries = crate::commands::note::list_summaries(&conn, None, None)
        .expect("列表失败");
    assert!(summaries.iter().any(|item| item.id == FIXTURE_NOTE_TRASH));
    assert_eq!(
        crate::commands::dashboard::dashboard_overview(&conn)
            .expect("概览失败")
            .stats
            .note_count,
        4
    );
    let queue =
        crate::commands::review::get_review_queue_at(&conn, None, now, fixture_timezone())
            .expect("读取队列失败");
    assert!(queue.items.iter().any(|item| item.card_id == FIXTURE_CARD_TRASH));
    assert!(
        crate::commands::review::get_note_review_summary_at(&conn, FIXTURE_NOTE_TRASH, now)
            .is_ok()
    );
    let state: (String, i64, i64) = conn
        .query_row(
            "SELECT phase, reps, lapses FROM review_states WHERE card_id = ?1",
            [FIXTURE_CARD_TRASH],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("读取状态失败");
    assert_eq!(state, ("review".to_string(), 2, 1));
    let logs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM review_logs WHERE card_id = ?1",
            [FIXTURE_CARD_TRASH],
            |row| row.get(0),
        )
        .expect("统计日志失败");
    assert_eq!(logs, 2);
}

#[test]
fn trash_note_at_transaction_checks_state_and_retention() {
    let conn = conn();
    let now = fixture_now();
    let inserted = trash_note_at_in_transaction(&conn, FIXTURE_NOTE_B, now).expect("移入失败");
    assert!(inserted);
    let inserted_again =
        trash_note_at_in_transaction(&conn, FIXTURE_NOTE_B, now).expect("重复移入失败");
    assert!(!inserted_again);
    let expire: String = conn
        .query_row(
            "SELECT expire_at FROM note_trash WHERE note_id = ?1",
            [FIXTURE_NOTE_B],
            |row| row.get(0),
        )
        .expect("读回到期失败");
    assert_eq!(
        expire,
        crate::review::trash::format_utc(now + Duration::days(30))
    );
    let missing = trash_note_at_in_transaction(&conn, "missing", now).unwrap_err();
    assert!(missing.starts_with("NOTE_NOT_FOUND:"));
    let _ = (
        FIXTURE_CARD_A_DUE,
        TrashSubtreeRestoreOptions::default(),
    );
}
