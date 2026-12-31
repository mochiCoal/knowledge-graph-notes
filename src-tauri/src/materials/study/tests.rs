use super::*;
use crate::{rag::materials::Scope, test_support::*};
use std::sync::atomic::AtomicBool;

pub(super) fn seed(c: &Connection, n: usize, size: usize, window: i64) -> plan::Input {
    insert_fixture_ollama_provider(c).unwrap();
    c.execute("UPDATE inference_providers SET capabilities=?1 WHERE id=?2",params![serde_json::json!({"context_window":window,"material_study":{"execution_location":"local"}}).to_string(),FIXTURE_OLLAMA_PROVIDER]).unwrap();
    for i in 1..=n {
        let id = format!("m{i:03}");
        c.execute("INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at) VALUES(?1,?2,?1,?1,'pdf',1,'key','t','t')",params![id,FIXTURE_COURSE_DS]).unwrap();
        let text = format!(
            "开头{i}{}{}尾句{i}",
            "字".repeat(size),
            if i == 12 { "拓扑排序" } else { "😀" }
        );
        reading::write_index(
            c,
            &id,
            vec![reading::SectionInput {
                locator: "page:1".into(),
                title: "标题".into(),
                content: text,
            }],
            Some(reading::Extraction {
                digest: "key".into(),
                total: 1,
                visited: 1,
            }),
        )
        .unwrap();
    }
    plan::Input {
        query: Query {
            scope: Scope::Course(FIXTURE_COURSE_DS.into()),
            mode: Mode::Summary,
            question: "重点总结拓扑排序".into(),
        },
        partial: false,
        per_step: false,
        question_count: 3,
        batch_limit: None,
    }
}
#[test]
fn complete_course_and_variable_capacity() {
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    for (window, count) in [(4096, 13), (8192, 13), (32768, 1)] {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let input = seed(&c, 13, 1100, window);
        let p = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
        assert_eq!(p.problem, None);
        assert_eq!(p.reads, count);
        assert_eq!(p.coverage.len(), 13);
        assert!(p.pieces.iter().all(|s| {
            inventory::read(&c, &p.refs, s)
                .unwrap()
                .excerpt
                .contains("尾句")
        }));
        if count > 1 {
            assert!(p.nodes.len() > 13)
        }
    }
}
#[test]
fn split_and_join_unicode_exactly() {
    let f = open_fixture_db();
    let c = f.open_connection().unwrap();
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    let q = seed(&c, 1, 35000, 4096);
    let p = plan::build(&c, &store, q, &AtomicBool::new(false)).unwrap();
    assert_eq!(p.problem, None);
    assert!(p.reads > 2);
    let all = p
        .pieces
        .iter()
        .map(|s| inventory::read(&c, &p.refs, s).unwrap().excerpt)
        .collect::<String>();
    assert_eq!(all, format!("开头1{}😀尾句1", "字".repeat(35000)));
    assert!(
        p.nodes
            .iter()
            .enumerate()
            .all(|(i, n)| n.children.iter().all(|j| *j < i))
    );
}
#[test]
fn ticket_is_single_use_and_quiz_needs_evidence() {
    let nonce = issue("window", "hash".into()).unwrap();
    assert_eq!(consume("window", &nonce).unwrap(), "hash");
    assert!(consume("window", &nonce).is_err());
    let f = open_fixture_db();
    let c = f.open_connection().unwrap();
    let mut q = seed(&c, 3, 180, 8192).query;
    q.mode = Mode::Quiz;
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    let transport = crate::assistant::transport::ScriptedChatTransport::new();
    let token = prepare(&c, &store, &q).unwrap().0.token.unwrap();
    transport.push_response(fixture_text_stream(r#"[{"question":"甲","answer":"乙","topic":"考点","sources":[1]},{"question":"无答案","topic":"考点","sources":[1]},{"question":"无依据","answer":"乙","topic":"B","sources":[99]}]"#));
    let out = generate(
        &c,
        &store,
        &transport,
        &q,
        true,
        &token,
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    assert_eq!(out.answer.len(), 1);
    assert!(out.answer[0].text.contains("参考答案"));
}

#[test]
fn gaps_are_blocking_and_oversized_index_leaves_previous_revision_intact() {
    let f = open_fixture_db();
    let c = f.open_connection().unwrap();
    let mut input = seed(&c, 13, 15, 8192);
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    let before = inventory::stamp(&c, &input.query).unwrap().1;
    for (n, size) in [(20001, 1), (1, 524289), (33, 524288)] {
        let rows = (0..n)
            .map(|i| reading::SectionInput {
                locator: format!("page:{}", i + 1),
                content: "a".repeat(size),
                title: String::new(),
            })
            .collect();
        assert!(reading::write_index(&c, "m001", rows, None).is_err());
        assert_eq!(inventory::stamp(&c, &input.query).unwrap().1, before);
    }
    for id in ["m001", "m013"] {
        reading::clear_sections(&c, id).unwrap();
    }
    let build = |q| plan::build(&c, &store, q, &AtomicBool::new(false)).unwrap();
    let blocked = build(input.clone());
    assert_eq!(blocked.coverage.iter().filter(|f| f.chars > 0).count(), 11);
    assert!(blocked.problem.is_some());
    input.partial = true;
    assert!(build(input.clone()).problem.is_none());
    input.batch_limit = Some(90);
    assert!(build(input).problem.is_some());
}

#[test]
fn tiers_and_escaped_text_fit_budget() {
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    for (window, n) in [(8192, 13), (4096, 35), (32768, 13), (128000, 13), (256, 1)] {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let input = seed(&c, n, 1100, window);
        let p = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
        if window == 256 {
            assert!(p.problem.is_some());
            continue;
        }
        assert!(p.problem.is_none());
        if window == 8192 {
            assert_eq!(p.nodes.len(), 17);
        }
        if window == 4096 {
            let mut depths = vec![0; p.nodes.len()];
            for (i, n) in p.nodes.iter().enumerate() {
                depths[i] = n.children.iter().map(|&k| depths[k] + 1).max().unwrap_or(0)
            }
            assert!(*depths.last().unwrap() >= 3);
        }
        let mut results = vec![];
        for i in 0..p.nodes.len() {
            let req = evidence::request(&c, &p, &results, i).unwrap();
            assert!(budget::count(&req.messages).unwrap() <= p.capacity.input(req.last));
            results.push(vec![Paragraph {
                text: "章节结论".into(),
                sources: vec![1],
            }]);
        }
    }
    let f = open_fixture_db();
    let c = f.open_connection().unwrap();
    let q = seed(&c, 1, 12, 8192);
    let text = "\n标题🌲\tA\\\"𠮷".repeat(6000);
    reading::write_index(
        &c,
        "m001",
        vec![reading::SectionInput {
            locator: "page:1".into(),
            content: text.clone(),
            title: "标题".repeat(150),
        }],
        Some(reading::Extraction {
            digest: "key".into(),
            total: 1,
            visited: 1,
        }),
    )
    .unwrap();
    let p = plan::build(&c, &store, q, &AtomicBool::new(false)).unwrap();
    assert_eq!(p.problem, None);
    assert_eq!(
        p.pieces
            .iter()
            .map(|s| inventory::read(&c, &p.refs, s).unwrap().excerpt)
            .collect::<String>(),
        text.trim()
    );
    for i in 0..p.reads {
        let r = evidence::request(&c, &p, &[], i).unwrap();
        assert!(budget::count(&r.messages).unwrap() <= p.capacity.input(r.last));
    }
}

#[test]
#[ignore = "独立运行长文和 101 份课程规划基准"]
fn study_large_plans() {
    use std::time::Instant;
    let store = crate::rag::credentials::MemoryCredentialStore::new();
    for (files, parts, size) in [(13, 50, 1380), (101, 1, 4000), (1, 32, 174750)] {
        let db = open_fixture_db();
        let c = db.open_connection().unwrap();
        let q = seed(&c, files, 10, 8192);
        for i in 1..=files {
            let rows = (1..=parts)
                .map(|k| reading::SectionInput {
                    locator: format!("page:{k}"),
                    title: format!("第{k}页"),
                    content: "中".repeat(size),
                })
                .collect();
            reading::write_index(
                &c,
                &format!("m{i:03}"),
                rows,
                Some(reading::Extraction {
                    digest: "key".into(),
                    total: parts,
                    visited: parts,
                }),
            )
            .unwrap();
        }
        for _ in 0..3 {
            let start = Instant::now();
            let plan = plan::build(&c, &store, q.clone(), &AtomicBool::new(false)).unwrap();
            let built = start.elapsed();
            assert_eq!(plan.problem, None);
            assert_eq!(
                plan.pieces.iter().map(|p| p.chars).sum::<usize>(),
                files * parts * size
            );
            assert_eq!(plan.refs.len(), files);
            let job = execute::Job::new("test".into(), plan, execute::Work::default());
            let dto = serde_json::to_string(&job.overview().unwrap()).unwrap();
            assert!(!dto.contains("中中中"));
            let _ = evidence::request(&c, &job.plan, &[], 0).unwrap();
            let first = start.elapsed();
            let t = Instant::now();
            for _ in 0..10 {
                assert_eq!(inventory::stamp(&c, &q.query).unwrap().1, job.plan.stamp);
            }
            println!(
                "PERF files={files} chars={} plan={:?} first={:?} check={:?} overview={}B nodes={} reads={}",
                files * parts * size,
                built,
                first,
                t.elapsed() / 10,
                dto.len(),
                job.plan.nodes.len(),
                job.plan.reads
            );
        }
    }
}
