use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, params};
use serde_json::json;
use uuid::Uuid;

use super::assistant::{
    get_chat_conversation_in_conn, list_chat_conversations_in_conn,
    rename_chat_conversation_in_conn,
};
use crate::assistant::service::{
    AssistantEventSink, AssistantService, CHAT_RUN_ACTIVE, CHAT_RUN_NOT_FOUND,
    RecordedAssistantEvent, RecordingAssistantEventSink,
};
use crate::assistant::transport::{
    ChatTransport, ScriptedChatTransport, ScriptedResponse, ScriptedStep,
};
use crate::db;
use crate::models::assistant::{ChatRunOptions, ChatSource};
use crate::models::rag::CreateEmbeddingProfileInput;
use crate::rag::credentials::{CredentialStore, MemoryCredentialStore};
use crate::rag::embedding::{
    EmbeddingEngine, EmbeddingEngineRegistry, SharedEmbeddingEngine,
};
use crate::rag::indexer::{DbOpener, IndexService, NoopEventSink};
use crate::rag::profiles::create_embedding_profile;
use crate::rag::settings::ensure_defaults;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("kgn-assistant-cmd-{}", Uuid::new_v4()));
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

fn setup_db() -> (TempDir, PathBuf) {
    let dir = TempDir::new();
    let db_path = dir.join("test.db");
    let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
    db::run_migrations(&conn).expect("执行迁移失败");
    ensure_defaults(&conn).expect("初始化默认设置失败");
    (dir, db_path)
}

fn insert_conversation(conn: &Connection, id: &str, title: &str, updated_at: &str) {
    conn.execute(
        "INSERT INTO chat_conversations (id, title, provider_id, created_at, updated_at)
         VALUES (?1, ?2, 'p-ollama', '2026-01-01T00:00:00Z', ?3)",
        params![id, title, updated_at],
    )
    .expect("写入测试会话失败");
}

#[allow(clippy::too_many_arguments)]
fn insert_message(
    conn: &Connection,
    id: &str,
    conversation_id: &str,
    role: &str,
    content: &str,
    status: &str,
    created_at: &str,
    sources_json: Option<&str>,
) {
    conn.execute(
        "INSERT INTO chat_messages
            (id, conversation_id, role, mode, content, status,
             provider_id, model, retrieval_status, sources_json, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'qa', ?4, ?5, 'p-ollama', 'qwen2.5:7b',
                 'ok', ?6, ?7, ?7)",
        params![
            id,
            conversation_id,
            role,
            content,
            status,
            sources_json,
            created_at
        ],
    )
    .expect("写入测试消息失败");
}

fn insert_action(
    conn: &Connection,
    id: &str,
    conversation_id: &str,
    message_id: &str,
    status: &str,
    created_at: &str,
) {
    conn.execute(
        "INSERT INTO chat_actions
            (id, conversation_id, message_id, action_type, title,
             input_json, preview_json, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'update_note', '改写笔记：链表笔记',
                 ?4, ?5, ?6, ?7, ?7)",
        params![
            id,
            conversation_id,
            message_id,
            json!({ "note_id": "n1", "content": "新内容" }).to_string(),
            json!({ "before": { "title": "旧标题" }, "after": { "title": "新标题" } })
                .to_string(),
            status,
            created_at
        ],
    )
    .expect("写入测试动作失败");
}

fn count_rows(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .expect("统计数据表失败")
}

fn insert_ollama_provider(conn: &Connection) {
    conn.execute(
        "INSERT INTO inference_providers
            (id, kind, label, base_url, model, api_key_ref, capabilities,
             timeout_ms, enabled, is_builtin, created_at, updated_at)
         VALUES ('p-ollama', 'ollama', '本地 Ollama', 'http://127.0.0.1:11434',
                 'qwen2.5:7b', NULL, '{}', 60000, 1, 0,
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    )
    .expect("写入 Ollama 提供方失败");
}

fn missing_registry() -> Arc<EmbeddingEngineRegistry> {
    Arc::new(EmbeddingEngineRegistry::with_env_override(
        Some(PathBuf::from(format!(
            "kgn-assistant-cmd-missing-{}",
            Uuid::new_v4()
        ))),
        None,
        None,
    ))
}

fn create_test_service(
    db_path: &Path,
) -> (
    AssistantService,
    Arc<ScriptedChatTransport>,
    Arc<RecordingAssistantEventSink>,
) {
    let transport = Arc::new(ScriptedChatTransport::new());
    let sink = Arc::new(RecordingAssistantEventSink::new());
    let transport_trait: Arc<dyn ChatTransport> = transport.clone();
    let sink_trait: Arc<dyn AssistantEventSink> = sink.clone();
    let credentials: Arc<dyn CredentialStore> = Arc::new(MemoryCredentialStore::new());
    let service = AssistantService::new(
        db_path.to_path_buf(),
        missing_registry(),
        credentials,
        transport_trait,
        sink_trait,
    );
    (service, transport, sink)
}

fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn list_conversations_orders_by_updated_at_and_builds_summaries() {
    let (_dir, db_path) = setup_db();
    let conn = db::open_connection(&db_path).expect("打开测试数据库失败");

    insert_conversation(&conn, "c-old", "旧会话", "2026-01-01T00:00:00Z");
    insert_conversation(&conn, "c-mid", "空会话", "2026-01-02T00:00:00Z");
    insert_conversation(&conn, "c-new", "新会话", "2026-01-03T00:00:00Z");

    insert_message(
        &conn,
        "m-old",
        "c-old",
        "user",
        "旧消息",
        "complete",
        "2026-01-01T00:00:01Z",
        None,
    );
    insert_action(
        &conn,
        "a-old-pending",
        "c-old",
        "m-old",
        "pending",
        "2026-01-01T00:00:02Z",
    );
    insert_action(
        &conn,
        "a-old-rejected",
        "c-old",
        "m-old",
        "rejected",
        "2026-01-01T00:00:03Z",
    );

    insert_message(
        &conn,
        "m-new-1",
        "c-new",
        "user",
        "第一问",
        "complete",
        "2026-01-03T00:00:01Z",
        None,
    );
    insert_message(
        &conn,
        "m-new-2",
        "c-new",
        "assistant",
        "中间回答",
        "complete",
        "2026-01-03T00:00:02Z",
        None,
    );
    let long_content = format!("最新  消息\n第二行 {}", "字".repeat(80));
    insert_message(
        &conn,
        "m-new-3",
        "c-new",
        "assistant",
        &long_content,
        "complete",
        "2026-01-03T00:00:03Z",
        Some("[]"),
    );
    insert_action(
        &conn,
        "a-new-1",
        "c-new",
        "m-new-3",
        "pending",
        "2026-01-03T00:00:04Z",
    );
    insert_action(
        &conn,
        "a-new-2",
        "c-new",
        "m-new-3",
        "pending",
        "2026-01-03T00:00:05Z",
    );
    insert_action(
        &conn,
        "a-new-3",
        "c-new",
        "m-new-3",
        "applied",
        "2026-01-03T00:00:06Z",
    );

    let summaries = list_chat_conversations_in_conn(&conn).expect("读取会话列表失败");
    let ids: Vec<&str> = summaries
        .iter()
        .map(|summary| summary.conversation.id.as_str())
        .collect();
    assert_eq!(ids, vec!["c-new", "c-mid", "c-old"]);

    let newest = &summaries[0];
    assert_eq!(newest.message_count, 3);
    assert_eq!(newest.pending_action_count, 2);
    let preview = newest.last_message_preview.as_deref().expect("应有最近消息预览");
    assert!(!preview.contains('\n'), "预览应为单行：{preview}");
    assert_eq!(preview.chars().count(), 60);
    let expected_preview: String = long_content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(60)
        .collect();
    assert_eq!(preview, expected_preview);

    let middle = &summaries[1];
    assert_eq!(middle.conversation.title, "空会话");
    assert_eq!(middle.message_count, 0);
    assert_eq!(middle.last_message_preview, None);
    assert_eq!(middle.pending_action_count, 0);

    let oldest = &summaries[2];
    assert_eq!(oldest.message_count, 1);
    assert_eq!(oldest.last_message_preview.as_deref(), Some("旧消息"));
    assert_eq!(oldest.pending_action_count, 1);
}

#[test]
fn conversation_detail_orders_messages_parses_sources_and_attaches_actions() {
    let (_dir, db_path) = setup_db();
    let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
    insert_conversation(&conn, "c-detail", "详情会话", "2026-01-02T00:00:00Z");

    let source = ChatSource {
        index: 1,
        chunk_id: "chunk-1".to_string(),
        note_id: Some("n1".to_string()),
        knowledge_point_id: Some("kp1".to_string()),
        course_id: Some("course-1".to_string()),
        heading: "第一章".to_string(),
        label: "数据结构 / 线性表 / 链表笔记 · 第一章".to_string(),
        snippet: "链表片段".to_string(),
        stale: true,
    };
    let sources_json = serde_json::to_string(&vec![source.clone()]).expect("序列化来源失败");

    // 故意乱序插入，验证按 created_at 升序组装
    insert_message(
        &conn,
        "m-2",
        "c-detail",
        "assistant",
        "回答内容",
        "complete",
        "2026-01-02T00:00:02Z",
        Some(&sources_json),
    );
    insert_message(
        &conn,
        "m-1",
        "c-detail",
        "user",
        "问题内容",
        "complete",
        "2026-01-02T00:00:01Z",
        None,
    );
    insert_action(
        &conn,
        "a-2",
        "c-detail",
        "m-2",
        "applied",
        "2026-01-02T00:00:03Z",
    );
    insert_action(
        &conn,
        "a-1",
        "c-detail",
        "m-1",
        "pending",
        "2026-01-02T00:00:01Z",
    );

    let detail =
        get_chat_conversation_in_conn(&conn, " c-detail ").expect("读取会话详情失败");
    assert_eq!(detail.conversation.id, "c-detail");
    assert_eq!(detail.conversation.title, "详情会话");
    let message_ids: Vec<&str> = detail.messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(message_ids, vec!["m-1", "m-2"]);

    let user_message = &detail.messages[0];
    assert_eq!(user_message.sources, None);
    assert_eq!(user_message.actions.len(), 1);
    assert_eq!(user_message.actions[0].id, "a-1");

    let assistant_message = &detail.messages[1];
    assert_eq!(assistant_message.sources, Some(vec![source]));
    assert_eq!(assistant_message.actions.len(), 1);
    let action = &assistant_message.actions[0];
    assert_eq!(action.id, "a-2");
    assert_eq!(action.status, "applied");
    assert_eq!(action.input["note_id"], json!("n1"));
    assert_eq!(action.preview["before"]["title"], json!("旧标题"));
    assert_eq!(action.result, serde_json::Value::Null);
    assert_eq!(action.undo, serde_json::Value::Null);

    let all_action_ids: Vec<&str> = detail.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(all_action_ids, vec!["a-1", "a-2"]);

    for invalid in ["", "   "] {
        let error = get_chat_conversation_in_conn(&conn, invalid)
            .expect_err("空会话 id 应被拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    }
    let missing =
        get_chat_conversation_in_conn(&conn, "missing").expect_err("不存在的会话应返回错误");
    assert!(missing.starts_with("VALIDATION_FAILED:"), "{missing}");
    assert!(missing.contains("会话不存在"), "{missing}");
}

#[test]
fn rename_validates_title_and_conversation_id() {
    let (_dir, db_path) = setup_db();
    let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
    insert_conversation(&conn, "c-rename", "旧标题", "2026-01-01T00:00:00Z");

    for invalid_id in ["", "   "] {
        let error = rename_chat_conversation_in_conn(&conn, invalid_id, "新标题")
            .expect_err("空会话 id 应被拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    }
    for invalid_title in ["", "   \n\t ", &"题".repeat(61)] {
        let error = rename_chat_conversation_in_conn(&conn, "c-rename", invalid_title)
            .expect_err("非法标题应被拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    }
    let missing = rename_chat_conversation_in_conn(&conn, "missing", "新标题")
        .expect_err("不存在的会话应返回错误");
    assert!(missing.starts_with("VALIDATION_FAILED:"), "{missing}");
    assert!(missing.contains("会话不存在"), "{missing}");

    let (title, updated_at): (String, String) = conn
        .query_row(
            "SELECT title, updated_at FROM chat_conversations WHERE id = 'c-rename'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取原会话失败");
    assert_eq!(title, "旧标题", "失败的重命名不应修改数据");
    assert_eq!(updated_at, "2026-01-01T00:00:00Z");

    let max_title = "题".repeat(60);
    let renamed = rename_chat_conversation_in_conn(&conn, " c-rename ", &max_title)
        .expect("60 字标题应允许");
    assert_eq!(renamed.id, "c-rename");
    assert_eq!(renamed.title, max_title);
    assert_ne!(renamed.updated_at, updated_at);
    assert_eq!(renamed.provider_id.as_deref(), Some("p-ollama"));

    let trimmed = rename_chat_conversation_in_conn(&conn, "c-rename", "  新标题  ")
        .expect("合法标题应允许");
    assert_eq!(trimmed.title, "新标题");
    let stored: String = conn
        .query_row(
            "SELECT title FROM chat_conversations WHERE id = 'c-rename'",
            [],
            |row| row.get(0),
        )
        .expect("读取重命名结果失败");
    assert_eq!(stored, "新标题");
}

#[test]
fn delete_cascades_and_rejects_invalid_missing_active_and_cancel_unknown() {
    let (_dir, db_path) = setup_db();
    {
        let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
        insert_ollama_provider(&conn);
        insert_conversation(&conn, "c-delete", "待删除会话", "2026-01-01T00:00:00Z");
        insert_message(
            &conn,
            "m-delete-1",
            "c-delete",
            "user",
            "问题",
            "complete",
            "2026-01-01T00:00:01Z",
            None,
        );
        insert_message(
            &conn,
            "m-delete-2",
            "c-delete",
            "assistant",
            "回答",
            "complete",
            "2026-01-01T00:00:02Z",
            None,
        );
        insert_action(
            &conn,
            "a-delete",
            "c-delete",
            "m-delete-2",
            "pending",
            "2026-01-01T00:00:03Z",
        );
    }

    let (service, transport, sink) = create_test_service(&db_path);

    let empty_error = service
        .delete_chat_conversation("   ")
        .expect_err("空会话 id 应被拒绝");
    assert!(empty_error.starts_with("VALIDATION_FAILED:"), "{empty_error}");
    let missing_error = service
        .delete_chat_conversation("missing")
        .expect_err("不存在的会话应返回错误");
    assert!(missing_error.starts_with("VALIDATION_FAILED:"), "{missing_error}");

    service
        .delete_chat_conversation("c-delete")
        .expect("删除会话失败");
    {
        let conn = db::open_connection(&db_path).expect("重新打开数据库失败");
        assert_eq!(count_rows(&conn, "chat_conversations"), 0);
        assert_eq!(count_rows(&conn, "chat_messages"), 0);
        assert_eq!(count_rows(&conn, "chat_actions"), 0);
    }

    for invalid_run in ["", "   ", "missing-run"] {
        assert_eq!(
            service.cancel_chat_run(invalid_run).unwrap_err(),
            CHAT_RUN_NOT_FOUND
        );
    }

    transport.push_response(ScriptedResponse::Stream(vec![
        ScriptedStep::delayed_frame(
            json!({"choices": [{"delta": {"content": "运行中"}}]}).to_string(),
            10_000,
        ),
        ScriptedStep::frame("[DONE]"),
    ]));
    let options = ChatRunOptions {
        use_retrieval: false,
        ..ChatRunOptions::default()
    };
    let started = service
        .start_chat_run(None, "运行中删除测试", &options)
        .expect("启动运行失败");
    assert_eq!(
        service
            .delete_chat_conversation(&started.conversation_id)
            .unwrap_err(),
        CHAT_RUN_ACTIVE
    );
    {
        let conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM chat_conversations WHERE id = ?1",
                params![started.conversation_id],
                |row| row.get::<_, i64>(0),
            )
            .expect("查询运行中会话失败"),
            1,
            "运行中拒绝删除不应移除会话"
        );
        assert_eq!(count_rows(&conn, "chat_messages"), 2);
    }

    service
        .cancel_chat_run(&started.run_id)
        .expect("取消运行失败");
    assert!(
        wait_for(Duration::from_secs(2), || {
            sink.finished_events().len() == 1
        }),
        "等待 run-finished 超时"
    );
    service
        .delete_chat_conversation(&started.conversation_id)
        .expect("运行结束后应允许删除");
    let conn = db::open_connection(&db_path).expect("重新打开数据库失败");
    assert_eq!(count_rows(&conn, "chat_conversations"), 0);
    assert_eq!(count_rows(&conn, "chat_messages"), 0);
}

struct FixedEmbeddingEngine {
    model_id: String,
    dimension: usize,
    vector: Vec<f32>,
}

impl EmbeddingEngine for FixedEmbeddingEngine {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        Ok(vec![self.vector.clone(); texts.len()])
    }

    fn embed_query(&mut self, _query: &str) -> Result<Vec<f32>, String> {
        Ok(self.vector.clone())
    }
}

#[test]
fn end_to_end_mock_index_build_run_stream_events_and_restore_detail() {
    let dir = TempDir::new();
    let db_path = dir.join("assistant-e2e.db");

    let profile = {
        let mut conn = db::open_connection(&db_path).expect("打开测试数据库失败");
        db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("初始化默认设置失败");
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '课程简介', '2026-01-01T00:00:01Z', '2026-01-01T00:00:01Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性表', '线性表定义', '2026-01-01T00:00:02Z', '2026-01-01T00:00:02Z');
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记',
                    '链表插入的时间复杂度为 O(1)，已知前驱节点时删除节点的时间复杂度也是 O(1)。',
                    '2026-01-01T00:00:03Z', '2026-01-01T00:00:03Z');
            ",
        )
        .expect("写入测试业务数据失败");
        insert_ollama_provider(&conn);
        create_embedding_profile(
            &mut conn,
            &CreateEmbeddingProfileInput {
                label: "Mock 本地索引".to_string(),
                provider_id: None,
                model: Some("mock-local".to_string()),
                normalize: Some(true),
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Ok(512),
        )
        .expect("创建索引配置失败")
        .profile
    };

    let registry = Arc::new(EmbeddingEngineRegistry::with_env_override(
        Some(dir.join("missing-model")),
        None,
        None,
    ));
    let mut vector = vec![0.0f32; 512];
    vector[0] = 1.0;
    let engine: SharedEmbeddingEngine = Arc::new(Mutex::new(Box::new(FixedEmbeddingEngine {
        model_id: profile.model.clone(),
        dimension: 512,
        vector,
    })));
    registry
        .register_engine(&profile, engine)
        .expect("注册 Mock 嵌入引擎失败");

    {
        let path = db_path.clone();
        let opener: DbOpener = Arc::new(move || {
            crate::db::open_connection(&path).map_err(|error| format!("打开测试数据库失败：{error}"))
        });
        let index_service = IndexService::with_opener(
            opener,
            Arc::clone(&registry),
            Arc::new(NoopEventSink),
            Duration::ZERO,
        )
        .expect("创建索引服务失败");
        let task = index_service
            .start_index_build(&profile.id, "full")
            .expect("启动索引构建失败");
        assert_eq!(task.profile_id, profile.id);
        assert!(
            index_service.wait_until_idle(Duration::from_secs(10)),
            "等待 Mock 索引构建完成超时"
        );
        index_service.shutdown();

        let conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let (status, chunk_count): (String, i64) = conn
            .query_row(
                "SELECT status, chunk_count FROM rag_index_status WHERE profile_id = ?1",
                params![profile.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取 Mock 索引状态失败");
        assert_eq!(status, "ready");
        assert!(chunk_count > 0, "Mock 索引应生成可检索分块");
        let settings = crate::rag::settings::get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(profile.id.as_str())
        );
    }

    let transport = Arc::new(ScriptedChatTransport::new());
    let sink = Arc::new(RecordingAssistantEventSink::new());
    let credentials: Arc<dyn CredentialStore> = Arc::new(MemoryCredentialStore::new());
    let transport_trait: Arc<dyn ChatTransport> = transport.clone();
    let sink_trait: Arc<dyn AssistantEventSink> = sink.clone();
    let service = AssistantService::new(
        db_path.clone(),
        Arc::clone(&registry),
        credentials,
        transport_trait,
        sink_trait,
    );

    let answer = "根据笔记，链表插入的时间复杂度为 O(1)[1]。";
    transport.push_response(ScriptedResponse::Stream(vec![
        ScriptedStep::frame(
            json!({"choices": [{"delta": {"content": "根据笔记，"}}]}).to_string(),
        ),
        ScriptedStep::frame(
            json!({"choices": [{"delta": {"content": "链表插入的时间复杂度为 O(1)"}}]})
                .to_string(),
        ),
        ScriptedStep::frame(json!({"choices": [{"delta": {"content": "[1]。"}}]}).to_string()),
        ScriptedStep::frame("[DONE]"),
    ]));

    let question = "链表的插入时间复杂度是多少？";
    let result = service
        .start_chat_run(None, question, &ChatRunOptions::default())
        .expect("启动问答运行失败");
    assert!(
        wait_for(Duration::from_secs(5), || sink.finished_events().len() == 1),
        "等待问答运行结束超时"
    );

    let events = sink.events();
    assert!(events.len() >= 5, "事件数量不足：{events:?}");
    let started = match &events[0] {
        RecordedAssistantEvent::RunStarted(event) => event.clone(),
        other => panic!("首个事件应为 run-started：{other:?}"),
    };
    assert_eq!(started.run_id, result.run_id);
    assert_eq!(started.conversation_id, result.conversation_id);
    assert_eq!(started.user_message_id, result.user_message_id);
    assert_eq!(started.assistant_message_id, result.assistant_message_id);
    assert_eq!(started.provider_id, "p-ollama");
    assert_eq!(started.provider_label, "本地 Ollama");
    assert_eq!(started.model, "qwen2.5:7b");
    assert_eq!(started.retrieval_status, "ok");
    assert!(!started.sources.is_empty(), "应检索到 Mock 索引来源");
    let note_source = started
        .sources
        .iter()
        .find(|source| source.note_id.as_deref() == Some("n1"))
        .expect("来源应包含笔记分块");
    assert_eq!(note_source.knowledge_point_id.as_deref(), Some("kp1"));
    assert_eq!(note_source.course_id.as_deref(), Some("c1"));
    assert!(note_source.label.contains("数据结构 / 线性表 / 链表笔记"));
    assert!(!note_source.snippet.is_empty());
    assert!(note_source.snippet.chars().count() <= 200);
    assert!(!note_source.stale, "刚构建完成的索引来源不应标记 stale");
    assert!(started.sources.iter().any(|source| source.index == 1));

    assert!(
        events[1..events.len() - 1]
            .iter()
            .all(|event| matches!(event, RecordedAssistantEvent::Delta(_))),
        "开始事件与结束事件之间应全部为增量事件：{events:?}"
    );
    let streamed: String = events[1..events.len() - 1]
        .iter()
        .map(|event| match event {
            RecordedAssistantEvent::Delta(delta) => delta.delta.as_str(),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(streamed, answer);
    let finished = match events.last() {
        Some(RecordedAssistantEvent::RunFinished(event)) => event.clone(),
        other => panic!("末个事件应为 run-finished：{other:?}"),
    };
    assert_eq!(finished.run_id, result.run_id);
    assert_eq!(finished.message_id, result.assistant_message_id);
    assert_eq!(finished.status, "complete");
    assert_eq!(finished.error_code, None);
    assert_eq!(finished.error_message, None);
    assert!(finished.action_ids.is_empty());

    let request = transport.last_request().expect("应记录模型请求");
    assert_eq!(request.url, "http://127.0.0.1:11434/v1/chat/completions");
    assert_eq!(request.model, "qwen2.5:7b");
    assert_eq!(request.bearer, None);
    assert_eq!(request.messages.len(), 2);
    assert_eq!(request.messages[0].role, "system");
    assert!(request.messages[0].content.contains("【参考资料】"));
    assert!(request.messages[0].content.contains("链表"));
    assert_eq!(request.messages[1].role, "user");
    assert_eq!(request.messages[1].content, question);

    let conn = db::open_connection(&db_path).expect("重新打开数据库模拟重启失败");
    let detail =
        get_chat_conversation_in_conn(&conn, &result.conversation_id).expect("读取会话详情失败");
    assert_eq!(detail.conversation.id, result.conversation_id);
    assert_eq!(detail.conversation.title, question);
    assert_eq!(detail.conversation.provider_id.as_deref(), Some("p-ollama"));
    assert!(detail.actions.is_empty());
    assert_eq!(detail.messages.len(), 2);
    let user_message = &detail.messages[0];
    assert_eq!(user_message.id, result.user_message_id);
    assert_eq!(user_message.role, "user");
    assert_eq!(user_message.mode, "qa");
    assert_eq!(user_message.content, question);
    assert_eq!(user_message.status, "complete");
    assert_eq!(user_message.sources, None);
    assert!(user_message.actions.is_empty());
    let assistant_message = &detail.messages[1];
    assert_eq!(assistant_message.id, result.assistant_message_id);
    assert_eq!(assistant_message.role, "assistant");
    assert_eq!(assistant_message.mode, "qa");
    assert_eq!(assistant_message.content, answer);
    assert_eq!(assistant_message.status, "complete");
    assert_eq!(assistant_message.provider_id.as_deref(), Some("p-ollama"));
    assert_eq!(assistant_message.model.as_deref(), Some("qwen2.5:7b"));
    assert_eq!(assistant_message.retrieval_status.as_deref(), Some("ok"));
    assert_eq!(assistant_message.sources, Some(started.sources.clone()));
    assert_eq!(assistant_message.error_code, None);
    assert_eq!(assistant_message.error_message, None);
    assert_eq!(assistant_message.updated_at, finished.finished_at);
    assert!(assistant_message.actions.is_empty());

    let summaries = list_chat_conversations_in_conn(&conn).expect("读取会话列表失败");
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].conversation.id, result.conversation_id);
    assert_eq!(summaries[0].message_count, 2);
    assert_eq!(
        summaries[0].last_message_preview.as_deref(),
        Some(answer)
    );
    assert_eq!(summaries[0].pending_action_count, 0);
}
