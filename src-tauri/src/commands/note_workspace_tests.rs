use crate::test_support::{
    FIXTURE_KP_ARRAY as Q, FIXTURE_KP_LINKED as P, FIXTURE_NOTE_B as B, FixtureDb, fixture_now,
    open_fixture_db,
};

const C: &str = "18c842fb-f9ba-4093-a2d1-4cc8226fc072";
const BODY: &str = "问题 :: 答案 #card\n\n条件 {{c1::小于等于}} #card/cloze";

fn payload(point: &str, text: &str) -> SaveNotePayload {
    SaveNotePayload {
        note_id: None,
        knowledge_point_id: point.into(),
        title: " 复盘 ".into(),
        content: text.into(),
    }
}

fn originals(conn: &Connection) -> Vec<Vec<rusqlite::types::Value>> {
    let mut result = vec![];
    for from in [
        "notes WHERE id IN ('fx-note-a','fx-note-b')",
        "note_tags",
        "note_versions",
        "note_trash",
        "review_cards WHERE note_id IN ('fx-note-a','fx-note-b')",
        "review_states WHERE card_id IN (SELECT id FROM review_cards WHERE note_id IN ('fx-note-a','fx-note-b'))",
        "review_logs",
    ] {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM {from} ORDER BY 1,2"))
            .unwrap();
        let n = stmt.column_count();
        for row in stmt
            .query_map([], |r| {
                (0..n)
                    .map(|i| r.get(i))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap()
        {
            result.push(row.unwrap());
        }
    }
    result
}

#[test]
fn workspace_create_replay_and_conflicts_preserve_both_originals() {
    let (db, conn) = workspace_fixture();
    let before = originals(&conn);
    assert!(matches!(
        check_creation(&conn, P, C).unwrap(),
        CreationState::Missing
    ));
    let other = db.open_connection().unwrap();
    let worker =
        std::thread::spawn(move || create_unique(&other, C, payload(P, BODY), None).unwrap());
    let note = create_unique(&conn, C, payload(P, BODY), None).unwrap();
    assert_eq!(worker.join().unwrap().updated_at, note.updated_at);
    assert_eq!(
        (
            note.id.as_str(),
            note.knowledge_point_id.as_str(),
            note.title.as_str(),
            note.content.as_str()
        ),
        (C, P, "复盘", BODY)
    );
    assert!(matches!(
        check_creation(&conn, P, C).unwrap(),
        CreationState::Saved(_)
    ));
    assert!(matches!(
        check_creation(&conn, Q, C).unwrap(),
        CreationState::Invalid
    ));
    for _ in 0..2 {
        assert_eq!(
            create_unique(&conn, C, payload(P, BODY), None)
                .unwrap()
                .updated_at,
            note.updated_at
        );
    }
    assert_eq!(point_note_titles(&conn, P).unwrap().len(), 3);
    assert_eq!(
        count(
            &conn,
            &format!("review_cards WHERE note_id='{C}' AND kind IN ('basic','cloze')")
        ),
        2
    );
    for (id, point, body) in [
        (C, Q, BODY),
        (C, P, "变化"),
        ("bad", P, BODY),
        ("00000000-0000-1000-8000-000000000000", P, BODY),
        (C, "absent", BODY),
    ] {
        assert!(create_unique(&conn, id, payload(point, body), None).is_err());
    }
    let mut long = payload(P, BODY);
    long.title = "字".repeat(201);
    assert!(create_unique(&conn, &Uuid::new_v4().to_string(), long, None).is_err());
    assert_eq!(originals(&conn), before);
    delete_note_with_hooks(&conn, C, None).unwrap();
    assert!(matches!(
        check_creation(&conn, P, C).unwrap(),
        CreationState::Invalid
    ));
    assert!(create_unique(&conn, C, payload(P, BODY), None).is_err());
    assert_eq!(point_note_titles(&conn, P).unwrap().len(), 2);
}

#[test]
fn workspace_question_preserves_selected_lines_and_emoji() {
    let (_db, conn) = workspace_fixture();
    let selected = "闭区间 🔍\n左右端点都可能是答案。";
    let text = format!("{selected}\n\n边界条件是什么？ :: {selected} #card");
    create_unique(&conn, C, payload(P, &text), None).unwrap();
    let answer: String = conn
        .query_row(
            "SELECT back_md FROM review_cards WHERE note_id=?1 AND kind='basic'",
            [C],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(answer, selected);
    assert_eq!(find_note(&conn, C).unwrap().unwrap().content, text);
}

#[test]
fn workspace_cards_rollback_and_index_after_commit() {
    let (_db, conn) = workspace_fixture();
    conn.execute_batch("
        INSERT INTO embedding_profiles (id, provider_id, label, model, dim, normalize, chunk_size, chunk_overlap, scope, created_at, updated_at)
        VALUES ('hook','builtin-local-onnx','测试','bge-small-zh-v1.5',512,1,400,50,'all','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');
        INSERT INTO rag_index_status (profile_id,status,active_generation,chunk_count,updated_at)
        VALUES ('hook','ready',1,0,'2026-01-01T00:00:00Z');
        CREATE TRIGGER fail_card BEFORE INSERT ON review_cards WHEN NEW.kind='cloze'
        BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    let n = count(&conn, "review_cards");
    assert!(create_unique(&conn, C, payload(P, BODY), None).is_err());
    assert!(find_note(&conn, C).unwrap().is_none());
    assert_eq!(count(&conn, "review_cards"), n);
    assert_eq!(count(&conn, "rag_dirty_sources"), 0);
    conn.execute_batch("DROP TRIGGER fail_card").unwrap();
    create_unique(&conn, C, payload(P, BODY), None).unwrap();
    assert_eq!(
        count(&conn, &format!("rag_dirty_sources WHERE source_id='{C}'")),
        1
    );
    conn.execute_batch("CREATE TRIGGER fail_hook BEFORE INSERT ON rag_dirty_sources BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    let id = Uuid::new_v4().to_string();
    for _ in 0..2 {
        create_unique(&conn, &id, payload(P, BODY), None).unwrap();
    }
    assert_eq!(count(&conn, "review_cards"), n + 4);
}

#[test]
fn workspace_guard_checks_original_even_at_same_timestamp() {
    let (_db, conn) = workspace_fixture();
    let old = load_note(&conn, B).unwrap();
    let mut p = payload(Q, "覆盖");
    p.note_id = Some(B.into());
    assert!(
        save_note_with_history_and_hooks(&conn, p, fixture_now(), HistoryPolicy::Auto, None)
            .is_err()
    );
    let mut p = payload(P, "覆盖");
    p.note_id = Some(B.into());
    let mut guard = NotePreview {
        title: old.title.clone(),
        content: "过期".into(),
        updated_at: old.updated_at.clone(),
        append: false,
    };
    assert!(guarded_save(&conn, p, HistoryPolicy::Auto, Some(guard), None).is_err());
    guard = NotePreview {
        title: old.title.clone(),
        content: old.content.clone(),
        updated_at: old.updated_at.clone(),
        append: true,
    };
    let mut p = payload(P, "丢失前缀");
    p.note_id = Some(B.into());
    assert!(guarded_save(&conn, p, HistoryPolicy::Auto, Some(guard), None).is_err());
    assert_eq!(load_note(&conn, B).unwrap().content, old.content);
}

fn workspace_fixture() -> (FixtureDb, Connection) {
    let db = open_fixture_db();
    let conn = db.open_connection().unwrap();
    conn.execute_batch(
        "
        UPDATE knowledge_points SET title='查找' WHERE id='fx-kp-linear';
        UPDATE knowledge_points SET title='二分查找' WHERE id IN ('fx-kp-linked','fx-kp-process');
        UPDATE knowledge_points SET title='排序' WHERE id='fx-kp-array';
        UPDATE notes SET knowledge_point_id='fx-kp-linked' WHERE id='fx-note-trash';
        UPDATE notes SET title='课堂笔记' WHERE id='fx-note-a';
        UPDATE tags SET name='考试' WHERE id='fx-tag-focus';
        INSERT INTO tags (id,name) VALUES ('practice','习题');
        INSERT INTO note_tags (note_id,tag_id) VALUES ('fx-note-b','practice');
    ",
    )
    .unwrap();
    crate::review::history::write_snapshot(
        &conn,
        "fx-note-a",
        "课堂笔记",
        "历史正文",
        NoteVersionSource::ImportOverwrite,
        None,
        fixture_now(),
    )
    .unwrap();
    save_note_with_history_and_hooks(
        &conn,
        SaveNotePayload {
            note_id: Some(B.into()),
            knowledge_point_id: P.into(),
            title: "错题复盘".into(),
            content: "闭区间的比较条件是 {{c1::小于等于}}。 #card/cloze".into(),
        },
        fixture_now(),
        HistoryPolicy::None,
        None,
    )
    .unwrap();
    (db, conn)
}

#[test]
fn workspace_legacy_save_targets_b() {
    let (_db, conn) = workspace_fixture();
    assert_eq!(
        point_note_titles(&conn, P).unwrap(),
        vec![
            (B.into(), "错题复盘".into()),
            ("fx-note-a".into(), "课堂笔记".into())
        ]
    );
    assert!(point_note_titles(&conn, Q).unwrap().is_empty());
    let note =
        save_note_with_hooks(&conn, None, P.into(), "测试".into(), "旧入口".into(), None).unwrap();
    assert_eq!(note.id, B);
    assert_eq!(point_note_titles(&conn, P).unwrap().len(), 2);
}
