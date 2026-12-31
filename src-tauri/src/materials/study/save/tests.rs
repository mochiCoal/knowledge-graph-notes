use super::*;
use crate::rag::materials::{FileRef, Scope};
use crate::test_support::*;

fn result(c: &Connection, owner: &str) -> String {
    let ids = ["m1", "m2"];
    for id in ids {
        c.execute("INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at)
            VALUES(?1,?2,?1,?1,'pdf',1,'digest','t','t')",params![id,FIXTURE_COURSE_DS]).unwrap();
    }
    links::link_material_point(c, "m1", FIXTURE_KP_LINKED, Some("page:2"), Some("page:4")).unwrap();
    let query = Query {
        question: "层序遍历".into(),
        mode: Mode::Summary,
        scope: Scope::Files(
            ids.into_iter()
                .map(|id| FileRef {
                    id: id.into(),
                    course_id: FIXTURE_COURSE_DS.into(),
                })
                .collect(),
        ),
    };
    let sources = [("m1", 12), ("m2", 8), ("m1", 13)]
        .into_iter()
        .map(|(id, p)| Source {
            id: id.into(),
            course_id: FIXTURE_COURSE_DS.into(),
            name: id.into(),
            kind: "pdf".into(),
            locator: format!("page:{p}"),
            ocr: p == 8,
            excerpt: String::new(),
            title: String::new(),
            selection: "sample",
        })
        .collect();
    let answer = (1..=3)
        .map(|n| Paragraph {
            text: format!("第{n}段"),
            sources: vec![n],
        })
        .collect();
    let stamp = inventory::stamp(c, &query).unwrap().1;
    remember(
        owner,
        Snapshot {
            query,
            stamp,
            answer,
            sources,
            scope_label: "快速抽样",
        },
    )
    .unwrap()
    .result_id
}
fn draft(result_id: String) -> Draft {
    Draft {
        result_id,
        course_id: FIXTURE_COURSE_DS.into(),
        target: Target::AppendNote {
            point_id: FIXTURE_KP_LINKED.into(),
            note_id: FIXTURE_NOTE_A.into(),
            heading: "层序遍历".into(),
        },
        parts: vec![
            Part {
                index: 0,
                text: "按层".into(),
                sources: vec![1],
            },
            Part {
                index: 1,
                text: "队列".into(),
                sources: vec![2],
            },
        ],
        reference_only: vec![],
    }
}

#[test]
fn append_and_replay() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    let cards = || {
        c.prepare(
            "SELECT c.id, c.front_md, c.back_md, c.status, s.phase, s.due_at,
                    s.reps, s.lapses, s.stability, s.difficulty, s.last_reviewed_at
             FROM review_cards c LEFT JOIN review_states s ON c.id=s.card_id
             WHERE c.note_id=?1 ORDER BY c.id",
        )
        .unwrap()
        .query_map([FIXTURE_NOTE_A], |row| {
            (0..11)
                .map(|i| row.get::<_, rusqlite::types::Value>(i))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
    };
    let original = cards();
    assert!(!original.is_empty());
    let d = draft(result(&c, "append"));
    let p = preview(&c, "append", d).unwrap();
    let id = p["preview_id"].as_str().unwrap();
    assert!(apply(&c, "append", id, false, None).is_err());
    let r = apply(&c, "append", id, true, None).unwrap();
    assert_eq!(r.note_id, FIXTURE_NOTE_A);
    assert_eq!((r.linked, r.retained), (1, 1));
    assert_eq!(
        apply(&c, "append", id, true, None).unwrap().note_id,
        r.note_id
    );
    let n = note::find_active_note(&c, FIXTURE_NOTE_A).unwrap().unwrap();
    assert!(n.content.starts_with(FIXTURE_NOTE_A_CONTENT));
    assert_eq!(n.content.matches("material://m1#page:12").count(), 1);
    assert!(
        !n.content.contains("page:13")
            && n.content.contains("OCR")
            && n.content.contains("快速抽样")
    );
    assert_eq!(n.content, p["content"]);
    assert_eq!(cards(), original);
    assert_eq!(
        links::list_material_links(&c, "m1").unwrap()[0]
            .end_locator
            .as_deref(),
        Some("page:4")
    );
}

#[test]
fn full_final_mapping_not_limited_to_first_page() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    let input = super::super::checks::seed(&c, 13, 1100, 8192);
    let plan = plan::build(
        &c,
        &crate::rag::credentials::MemoryCredentialStore::new(),
        input,
        &AtomicBool::new(false),
    )
    .unwrap();
    let pending = execute::Job::new("full".into(), plan.clone(), execute::Work::default());
    let id = pending.id.clone();
    execute::register(pending).unwrap();
    assert!(context(&c, "full", &id).is_err());
    let indices = (0..13)
        .rev()
        .map(|file| plan.pieces.iter().position(|p| p.file == file).unwrap() + 1)
        .collect::<Vec<_>>();
    let mut work = execute::Work::default();
    work.results.resize(plan.nodes.len() - 1, vec![]);
    work.results.push(vec![Paragraph {
        text: "跨页".into(),
        sources: indices,
    }]);
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    let seed_job = execute::Job::new("full".into(), plan, execute::Work::default());
    let final_step = work.results.pop().unwrap();
    checkpoint::save(&db.db_path, &store, &seed_job, &work).unwrap();
    let (plan, mut work) = checkpoint::restore(&db.db_path, &store, &seed_job.id).unwrap();
    work.results.push(final_step);
    let job = execute::Job::new("full".into(), plan, work);
    let id = job.id.clone();
    execute::register(job).unwrap();
    let ctx = context(&c, "full", &id).unwrap();
    assert_eq!(ctx["sources"][12]["id"], "m001");
    let mut d = draft(id);
    d.parts = vec![Part {
        index: 0,
        text: "跨页".into(),
        sources: vec![1, 13],
    }];
    let p = preview(&c, "full", d.clone()).unwrap();
    assert!(
        p["content"]
            .as_str()
            .unwrap()
            .contains("material://m001#page:1")
    );
    assert!(
        p["content"]
            .as_str()
            .unwrap()
            .contains("material://m013#page:1")
    );
    let saved = submit(&c, "full", d);
    assert_eq!(saved.linked, 2);
    release_window("full");
    assert!(apply(&c, "full", p["preview_id"].as_str().unwrap(), true, None).is_err());
}

#[test]
fn privacy_across_courses_and_restricted_tags() {
    let db = open_fixture_db();
    let mut c = db.open_connection().unwrap();
    let id = result(&c, "mixed");
    let s = snapshot(&c, "mixed", &id).unwrap();
    release_result("mixed", &id);
    let mut s = Arc::try_unwrap(s).unwrap();
    c.execute(
        "UPDATE materials SET course_id=?1 WHERE id='m2'",
        [FIXTURE_COURSE_OS],
    )
    .unwrap();
    let Scope::Files(files) = &mut s.query.scope else {
        unreachable!()
    };
    files[1].course_id = FIXTURE_COURSE_OS.into();
    s.sources[1].course_id = FIXTURE_COURSE_OS.into();
    links::add_material_tag_link(&c, "m2", FIXTURE_TAG_FOCUS).unwrap();
    s.stamp = inventory::stamp(&c, &s.query).unwrap().1;
    let d = draft(remember("mixed", s).unwrap().result_id);
    let p = preview(&c, "mixed", d.clone()).unwrap();
    assert_eq!(p["links"][1]["action"], "cross");
    assert!(p["content"].as_str().unwrap().contains("material://m2"));
    crate::rag::settings::update_backend_settings(
        &mut c,
        &json!({"privacy":{"local_only_tag_ids":[FIXTURE_TAG_FOCUS]}}),
    )
    .unwrap();
    let mut unprotected = d.clone();
    unprotected.target = create(None);
    unprotected.parts.pop();
    assert!(
        preview(&c, "mixed", unprotected)
            .unwrap_err()
            .contains("仅本地")
    );
    crate::rag::settings::update_backend_settings(
        &mut c,
        &json!({"privacy":{"local_only_course_ids":[FIXTURE_COURSE_DS]}}),
    )
    .unwrap();
    let receipt = submit(&c, "mixed", d);
    assert_eq!(receipt.linked, 0);
    assert!(links::list_material_links(&c, "m2").unwrap().is_empty());
}

#[test]
fn link_limit_preserves_inline_references_and_fences() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    let mut d = draft(result(&c, "limit"));
    c.execute_batch("WITH RECURSIVE nums(v) AS (VALUES(1) UNION ALL SELECT v+1 FROM nums WHERE v<200)
      INSERT INTO knowledge_points SELECT 'limit'||v,'fx-course-ds',NULL,'p'||v,'','t','t' FROM nums;
      INSERT INTO material_knowledge_points SELECT 'm2',id,NULL,NULL,'t' FROM knowledge_points WHERE id LIKE 'limit%';").unwrap();
    let p = preview(&c, "limit", d.clone()).unwrap();
    assert!(p.get("preview_id").is_none());
    d.reference_only.push("m2".into());
    d.parts.push(Part {
        index: 2,
        text: "第十三页".into(),
        sources: vec![3],
    });
    d.target = create(None);
    let p = preview(&c, "limit", d.clone()).unwrap();
    assert!(p["links"][0]["locator"].is_null());
    assert_eq!(p["links"][1]["action"], "only");
    let r = submit(&c, "limit", d.clone());
    assert_eq!(r.linked, 1);
    assert!(
        note::find_active_note(&c, &r.note_id)
            .unwrap()
            .unwrap()
            .content
            .contains("material://m2")
    );
    let append = draft(d.result_id);
    for old in [
        "",
        "中文\n\n",
        "| 编号 |\n| --- |\n| 1 |",
        "```rust\nlet x=1;\n```\n",
        "a\r\n\r\n",
    ] {
        c.execute(
            "UPDATE notes SET content=?1 WHERE id=?2",
            params![old, FIXTURE_NOTE_A],
        )
        .unwrap();
        let p = preview(&c, "limit", append.clone()).unwrap();
        assert!(p["content"].as_str().unwrap().starts_with(old));
    }
    c.execute(
        "UPDATE notes SET content='```js' WHERE id=?1",
        [FIXTURE_NOTE_A],
    )
    .unwrap();
    assert!(preview(&c, "limit", append).unwrap_err().contains("未闭合"));
}

fn create(parent: Option<&str>) -> Target {
    Target::CreatePoint {
        parent_id: parent.map(str::to_owned),
        name: "层序遍历".into(),
        description: "逐层".into(),
        title: "遍历法".into(),
    }
}

fn submit(c: &Connection, owner: &str, d: Draft) -> Receipt {
    let p = preview(c, owner, d).unwrap();
    apply(c, owner, p["preview_id"].as_str().unwrap(), true, None).unwrap()
}

fn count(c: &Connection, table: &str) -> i64 {
    c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn tracked(c: &Connection) {
    c.execute_batch("INSERT INTO embedding_profiles
        (id,provider_id,label,model,dim,normalize,chunk_size,chunk_overlap,scope,created_at,updated_at)
        VALUES('study-hook','builtin-local-onnx','测试','bge-small-zh-v1.5',512,1,400,50,'all','t','t');
        INSERT INTO rag_index_status(profile_id,status,active_generation,chunk_count,updated_at)
        VALUES('study-hook','ready',1,0,'t');").unwrap();
}

#[test]
fn create_point_independent_notes_and_history() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    tracked(&c);
    let mut d = draft(result(&c, "new"));
    let ctx = context(&c, "new", &d.result_id).unwrap();
    assert_eq!(ctx["linked"]["m1"][0], FIXTURE_KP_LINKED);
    let old = notes(&c, FIXTURE_KP_LINKED).unwrap();
    assert_eq!(old.len(), 2);
    let original_b = note::find_active_note(&c, FIXTURE_NOTE_B).unwrap().unwrap();
    let before = count(&c, "notes");
    d.target = Target::CreateNote {
        point_id: FIXTURE_KP_LINKED.into(),
        title: FIXTURE_NOTE_B_TITLE.into(),
    };
    d.parts[0].text = "**答案** x :: y #card\n\n{{c1::x}} #card/cloze".into();
    let cards = count(&c, "review_cards");
    let r = submit(&c, "new", d.clone());
    assert_ne!(r.note_id, FIXTURE_NOTE_B);
    assert_ne!(r.note_id, FIXTURE_NOTE_A);
    assert_eq!(count(&c, "notes"), before + 1);
    assert_eq!(count(&c, "review_cards"), cards);
    let after = note::find_active_note(&c, FIXTURE_NOTE_B).unwrap().unwrap();
    assert_eq!(
        (after.title, after.content, after.updated_at),
        (original_b.title, original_b.content, original_b.updated_at)
    );
    assert!(
        note::find_active_note(&c, FIXTURE_NOTE_TRASH)
            .unwrap()
            .is_none()
    );
    assert!(count(&c, "rag_dirty_sources") > 0);
    for parent in [None, Some(FIXTURE_KP_LINKED)] {
        d.target = create(parent);
        let r = submit(&c, "new", d.clone());
        assert!(r.created_point && !r.appended);
        assert_eq!(
            kp::find_point(&c, &r.point_id)
                .unwrap()
                .unwrap()
                .parent_id
                .as_deref(),
            parent
        );
        assert_eq!(notes(&c, &r.point_id).unwrap().len(), 1);
        assert!(preview(&c, "new", d.clone()).unwrap_err().contains("同名"));
    }
    d.target = Target::CreateNote {
        point_id: FIXTURE_KP_ARRAY.into(),
        title: "首篇".into(),
    };
    assert!(notes(&c, FIXTURE_KP_ARRAY).unwrap().is_empty());
    submit(&c, "new", d.clone());
    assert_eq!(notes(&c, FIXTURE_KP_ARRAY).unwrap().len(), 1);
    let n = submit(&c, "new", draft(d.result_id));
    let version: String = c
        .query_row(
            "SELECT id FROM note_versions WHERE note_id=?1 AND content=?2",
            params![n.note_id, FIXTURE_NOTE_A_CONTENT],
            |r| r.get(0),
        )
        .unwrap();
    let restored =
        note::restore_note_version_with_hooks(&c, &n.note_id, &version, chrono::Utc::now(), None)
            .unwrap();
    assert_eq!(restored.note.content, FIXTURE_NOTE_A_CONTENT);
}

#[test]
fn validation_ownership_editing_and_no_network() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    let d = draft(result(&c, "edit"));
    assert!(context(&c, "elsewhere", &d.result_id).is_err());
    let mut bad = d.clone();
    bad.parts[0].sources = vec![2];
    assert!(preview(&c, "edit", bad.clone()).is_err());
    bad.parts[0].sources = vec![1, 1];
    assert!(preview(&c, "edit", bad.clone()).is_err());
    bad.parts[0].index = 99;
    assert!(preview(&c, "edit", bad.clone()).is_err());
    bad.parts.clear();
    assert!(preview(&c, "edit", bad).is_err());
    for target in [
        create(Some(FIXTURE_KP_PROCESS)),
        Target::CreateNote {
            point_id: FIXTURE_KP_PROCESS.into(),
            title: "x".into(),
        },
        Target::AppendNote {
            point_id: FIXTURE_KP_ARRAY.into(),
            note_id: FIXTURE_NOTE_A.into(),
            heading: String::new(),
        },
        Target::AppendNote {
            point_id: FIXTURE_KP_LINKED.into(),
            note_id: FIXTURE_NOTE_TRASH.into(),
            heading: String::new(),
        },
    ] {
        let mut bad = d.clone();
        bad.target = target;
        assert!(preview(&c, "edit", bad).is_err());
    }
    for (n, desc, title, ok) in [
        (80, 1000, 200, true),
        (81, 1, 1, false),
        (1, 1001, 1, false),
        (1, 1, 201, false),
        (0, 0, 1, false),
        (1, 0, 0, false),
    ] {
        let mut trial = d.clone();
        trial.target = Target::CreatePoint {
            parent_id: None,
            name: "😀".repeat(n),
            description: "字".repeat(desc),
            title: "树".repeat(title),
        };
        assert_eq!(preview(&c, "edit", trial).is_ok(), ok);
    }
    let mut plain = d.clone();
    plain.parts.truncate(1);
    plain.parts[0].sources.clear();
    plain.parts[0].text =
        "![图](https://example.test/a) <img src=x> [假](material://evil#page:1)".into();
    let p = preview(&c, "edit", plain).unwrap();
    let content = p["content"].as_str().unwrap();
    assert!(!content.contains("<img") && !content.contains("://") && p["links"] == json!([]));
    let p = preview(&c, "edit", d.clone()).unwrap();
    let id = p["preview_id"].as_str().unwrap();
    assert!(apply(&c, "wrong", id, true, None).is_err());
    release_result("edit", &d.result_id);
    assert!(apply(&c, "edit", id, true, None).is_err());
    assert!(context(&c, "edit", &d.result_id).is_err());
}

#[test]
fn refuse_changed_targets_and_moved_or_deleted_materials() {
    for change in [
        "UPDATE notes SET title='已改名' WHERE id='fx-note-a'",
        "UPDATE notes SET knowledge_point_id='fx-kp-array' WHERE id='fx-note-a'",
        "INSERT INTO note_trash(note_id,deleted_at,expire_at) VALUES('fx-note-a','t','u')",
        "UPDATE materials SET course_id='fx-course-os' WHERE id='m2'",
        "DELETE FROM materials WHERE id='m2'",
        "INSERT INTO knowledge_points VALUES('other','fx-course-ds',NULL,'层序遍历','','t','t')",
    ] {
        let db = open_fixture_db();
        let c = db.open_connection().unwrap();
        let second = db.open_connection().unwrap();
        let mut d = draft(result(&c, "moved"));
        if change.contains("INSERT INTO knowledge_points") {
            d.target = create(None);
        }
        let p = preview(&c, "moved", d).unwrap();
        assert_eq!(second.execute(change, []).unwrap(), 1);
        let counts = || {
            [
                "knowledge_points",
                "notes",
                "note_versions",
                "material_knowledge_points",
            ]
            .map(|table| count(&c, table))
        };
        let before = counts();
        assert!(
            apply(&c, "moved", p["preview_id"].as_str().unwrap(), true, None).is_err(),
            "{change}"
        );
        assert_eq!(counts(), before);
    }
}

#[test]
fn stale_note_sources_and_concurrent_confirmation() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    let second = db.open_connection().unwrap();
    let d = draft(result(&c, "race"));
    let p = preview(&c, "race", d.clone()).unwrap();
    second
        .execute(
            "UPDATE notes SET content='新修改' WHERE id=?1",
            [FIXTURE_NOTE_A],
        )
        .unwrap();
    assert!(apply(&c, "race", p["preview_id"].as_str().unwrap(), true, None).is_err());
    assert_eq!(
        note::find_active_note(&c, FIXTURE_NOTE_A)
            .unwrap()
            .unwrap()
            .content,
        "新修改"
    );
    let p = preview(&c, "race", d.clone()).unwrap();
    let id = p["preview_id"].as_str().unwrap();
    let (a, b) = std::thread::scope(|thread| {
        let a = thread.spawn(move || apply(&second, "race", id, true, None).unwrap());
        let b = apply(&c, "race", id, true, None).unwrap();
        (a.join().unwrap(), b)
    });
    assert_eq!(a.note_id, b.note_id);
    assert_eq!(
        note::find_active_note(&c, FIXTURE_NOTE_A)
            .unwrap()
            .unwrap()
            .content
            .matches("按层")
            .count(),
        1
    );
    let p = preview(&c, "race", d.clone()).unwrap();
    c.execute("UPDATE materials SET updated_at='new' WHERE id='m1'", [])
        .unwrap();
    assert!(apply(&c, "race", p["preview_id"].as_str().unwrap(), true, None).is_err());
    assert!(preview(&c, "race", d).is_err());
}

#[test]
fn committed_note_survives_failed_index_wakeup_and_lost_reply() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    let d = draft(result(&c, "wake"));
    tracked(&c);
    let p = preview(&c, "wake", d).unwrap();
    let id = p["preview_id"].as_str().unwrap();
    let outcome = apply_with_wake(&c, "wake", id, true, || {
        let reader = db.open_connection().unwrap();
        assert!(count(&reader, "rag_dirty_sources") > 0);
        assert_eq!(
            note::find_active_note(&reader, FIXTURE_NOTE_A)
                .unwrap()
                .unwrap()
                .content,
            p["content"]
        );
        Err("模拟后台调度失败".into())
    })
    .unwrap();
    assert!(outcome.index_pending);
    let replay = apply_with_wake(&c, "wake", id, true, || panic!("重复唤醒")).unwrap();
    assert_eq!(replay.note_id, outcome.note_id);
    assert!(replay.index_pending);
}

#[test]
fn single_batch_partial_and_untrusted_markdown() {
    let db = open_fixture_db();
    let c = db.open_connection().unwrap();
    let input = super::super::checks::seed(&c, 1, 64, 8192);
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    c.execute(
        "UPDATE materials SET name=?1 WHERE id='m001'",
        ["[课件]_例子](fake)\n![图]"],
    )
    .unwrap();
    let mut plan = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
    assert_eq!(plan.nodes.len(), 1);
    plan.coverage[0].problems.push("缺字".into());
    let mut work = execute::Work::default();
    work.results.push(vec![Paragraph {
        text: "示例".into(),
        sources: vec![1],
    }]);
    let job = execute::Job::new("direct".into(), plan, work);
    let id = job.id.clone();
    execute::register(job).unwrap();
    let mut d = draft(id);
    d.parts.truncate(1);
    d.parts[0].text = "示例\n    ~~~\n![图片](https://example.test/x)\n    ~~~".into();
    let p = preview(&c, "direct", d).unwrap();
    let body = p["content"].as_str().unwrap();
    assert!(body.contains("仅处理已有文字") && body.contains("material://m001#page:1"));
    assert!(!body.contains("![") && !body.contains("](fake)") && !body.contains("https://"));
    let outcome = apply(&c, "direct", p["preview_id"].as_str().unwrap(), true, None).unwrap();
    assert_eq!(outcome.linked, 1);
    release_window("direct");
}

#[test]
fn transaction_rolls_back_at_each_stage() {
    for (i, when) in [
        "BEFORE INSERT ON notes",
        "AFTER INSERT ON notes",
        "BEFORE INSERT ON material_knowledge_points WHEN NEW.material_id='m2'",
        "BEFORE INSERT ON rag_dirty_sources",
        "BEFORE UPDATE ON notes",
    ]
    .iter()
    .enumerate()
    {
        let db = open_fixture_db();
        let c = db.open_connection().unwrap();
        tracked(&c);
        let mut d = draft(result(&c, "fail"));
        if i != 4 {
            d.target = create(None);
        }
        let counts = || {
            [
                "knowledge_points",
                "notes",
                "material_knowledge_points",
                "note_versions",
                "review_cards",
                "rag_dirty_sources",
            ]
            .map(|table| count(&c, table))
        };
        let before = counts();
        let p = preview(&c, "fail", d).unwrap();
        c.execute_batch(&format!(
            "CREATE TRIGGER fail {when} BEGIN SELECT RAISE(ABORT,'injected');END;"
        ))
        .unwrap();
        let fail = apply(&c, "fail", p["preview_id"].as_str().unwrap(), true, None).unwrap_err();
        assert!(fail.contains("injected"), "{fail}");
        assert_eq!(counts(), before);
        assert_eq!(
            note::find_active_note(&c, FIXTURE_NOTE_A)
                .unwrap()
                .unwrap()
                .content,
            FIXTURE_NOTE_A_CONTENT
        );
    }
}
