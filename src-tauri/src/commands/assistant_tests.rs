use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, params};
use serde_json::json;
use uuid::Uuid;

use super::assistant::{
    apply_chat_action_in_conn, get_chat_conversation_in_conn, list_chat_conversations_in_conn,
    reject_chat_action_in_conn, rename_chat_conversation_in_conn, undo_chat_action_in_conn,
};
use crate::assistant::service::{
    AssistantEventSink, AssistantService, CHAT_RUN_ACTIVE, CHAT_RUN_NOT_FOUND,
    RecordedAssistantEvent, RecordingAssistantEventSink,
};
use crate::assistant::transport::{
    ChatTransport, ScriptedChatTransport, ScriptedResponse, ScriptedStep,
};
use crate::db;
use crate::models::assistant::{ChatMentionInput, ChatRunContext, ChatRunOptions, ChatSource};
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

#[allow(clippy::too_many_arguments)]
fn insert_full_action(
    conn: &Connection,
    id: &str,
    conversation_id: &str,
    message_id: &str,
    action_type: &str,
    title: &str,
    input: serde_json::Value,
    preview: serde_json::Value,
    created_at: &str,
) {
    conn.execute(
        "INSERT INTO chat_actions
            (id, conversation_id, message_id, action_type, title,
             input_json, preview_json, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8, ?8)",
        params![
            id,
            conversation_id,
            message_id,
            action_type,
            title,
            input.to_string(),
            preview.to_string(),
            created_at
        ],
    )
    .expect("写入测试动作失败");
}

#[test]
fn apply_and_reject_action_core_updates_detail_and_enforces_state_machine() {
    let (_dir, db_path) = setup_db();
    let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp1', 'c1', NULL, '线性表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('n1', 'kp1', '旧标题', '旧内容', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO tags (id, name) VALUES ('t1', '考研');
        ",
    )
    .expect("写入测试业务数据失败");
    insert_conversation(&conn, "c-act", "动作会话", "2026-01-01T00:00:00Z");
    insert_message(
        &conn,
        "m-act",
        "c-act",
        "assistant",
        "提案回复",
        "complete",
        "2026-01-01T00:00:01Z",
        None,
    );
    insert_full_action(
        &conn,
        "a-apply",
        "c-act",
        "m-act",
        "update_note",
        "改写笔记：新标题",
        json!({ "note_id": "n1", "title": "新标题", "content": "新内容" }),
        json!({
            "before": { "title": "旧标题", "content": "旧内容" },
            "after": { "title": "新标题", "content": "新内容" }
        }),
        "2026-01-01T00:00:02Z",
    );
    insert_full_action(
        &conn,
        "a-reject",
        "c-act",
        "m-act",
        "attach_tag",
        "给笔记「旧标题」贴标签：考研",
        json!({ "note_id": "n1", "tag_id": "t1" }),
        json!({
            "note": { "id": "n1", "title": "旧标题" },
            "tag": { "id": "t1", "name": "考研" },
            "tag_will_be_created": false
        }),
        "2026-01-01T00:00:03Z",
    );
    insert_full_action(
        &conn,
        "a-conflict",
        "c-act",
        "m-act",
        "update_note",
        "改写笔记：另一标题",
        json!({ "note_id": "n1", "title": "另一标题", "content": "另一正文" }),
        json!({
            "before": { "title": "旧标题", "content": "旧内容" },
            "after": { "title": "另一标题", "content": "另一正文" }
        }),
        "2026-01-01T00:00:04Z",
    );

    let applied = apply_chat_action_in_conn(&conn, "a-apply", None).expect("应用动作失败");
    assert_eq!(applied.status, "applied");
    assert_eq!(applied.result, json!({ "note_id": "n1" }));
    assert_eq!(applied.undo["before"], json!({ "title": "旧标题", "content": "旧内容" }));
    assert_eq!(applied.undo["after"], json!({ "title": "新标题", "content": "新内容" }));
    assert!(applied.decided_at.is_some());
    assert_eq!(applied.error_message, None);
    let (title, content): (String, String) = conn
        .query_row(
            "SELECT title, content FROM notes WHERE id = 'n1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取笔记失败");
    assert_eq!((title.as_str(), content.as_str()), ("新标题", "新内容"));

    let rejected = reject_chat_action_in_conn(&conn, "a-reject").expect("拒绝动作失败");
    assert_eq!(rejected.status, "rejected");
    assert_eq!(rejected.result, serde_json::Value::Null);
    assert_eq!(rejected.undo, serde_json::Value::Null);
    assert!(rejected.decided_at.is_some());
    assert_eq!(count_rows(&conn, "note_tags"), 0);

    let error = apply_chat_action_in_conn(&conn, "a-conflict", None)
        .expect_err("快照不一致应冲突");
    assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");

    let error = apply_chat_action_in_conn(&conn, "a-apply", None)
        .expect_err("已应用动作不可重复应用");
    assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
    let error = reject_chat_action_in_conn(&conn, "a-apply")
        .expect_err("已应用动作不可拒绝");
    assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
    let error = reject_chat_action_in_conn(&conn, "a-reject")
        .expect_err("已拒绝动作不可重复拒绝");
    assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
    for missing in ["missing", "  "] {
        assert!(
            apply_chat_action_in_conn(&conn, missing, None)
                .expect_err("不存在应报错")
                .starts_with("ACTION_NOT_FOUND:")
        );
        assert!(
            reject_chat_action_in_conn(&conn, missing)
                .expect_err("不存在应报错")
                .starts_with("ACTION_NOT_FOUND:")
        );
    }

    let detail =
        get_chat_conversation_in_conn(&conn, "c-act").expect("读取会话详情失败");
    let action_ids: Vec<&str> = detail.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(action_ids, vec!["a-apply", "a-reject", "a-conflict"]);
    let message = &detail.messages[0];
    assert_eq!(message.id, "m-act");
    assert_eq!(message.actions.len(), 3);

    let applied_action = &message.actions[0];
    assert_eq!(applied_action.id, "a-apply");
    assert_eq!(applied_action.status, "applied");
    assert_eq!(applied_action.result, json!({ "note_id": "n1" }));
    assert_eq!(applied_action.undo["note_id"], json!("n1"));
    assert!(applied_action.decided_at.is_some());
    assert_eq!(applied_action.error_message, None);

    let rejected_action = &message.actions[1];
    assert_eq!(rejected_action.id, "a-reject");
    assert_eq!(rejected_action.status, "rejected");
    assert_eq!(rejected_action.result, serde_json::Value::Null);
    assert_eq!(rejected_action.undo, serde_json::Value::Null);
    assert!(rejected_action.decided_at.is_some());

    let conflict_action = &message.actions[2];
    assert_eq!(conflict_action.id, "a-conflict");
    assert_eq!(conflict_action.status, "pending");
    assert_eq!(conflict_action.decided_at, None);
    assert!(
        conflict_action
            .error_message
            .as_deref()
            .is_some_and(|message| message.contains("笔记内容已发生变化")),
        "{:?}",
        conflict_action.error_message
    );
    assert_eq!(conflict_action.result, serde_json::Value::Null);
    assert_eq!(conflict_action.undo, serde_json::Value::Null);

    let summaries = list_chat_conversations_in_conn(&conn).expect("读取会话列表失败");
    assert_eq!(summaries[0].pending_action_count, 1);
}

#[test]
fn undo_action_core_restores_snapshot_preserves_action_and_enforces_state_machine() {
    let (_dir, db_path) = setup_db();
    let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp1', 'c1', NULL, '线性表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('n1', 'kp1', '旧标题', '旧内容', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        ",
    )
    .expect("写入测试业务数据失败");
    insert_conversation(&conn, "c-undo", "撤销会话", "2026-01-01T00:00:00Z");
    insert_message(
        &conn,
        "m-undo",
        "c-undo",
        "assistant",
        "提案回复",
        "complete",
        "2026-01-01T00:00:01Z",
        None,
    );
    insert_full_action(
        &conn,
        "a-undo",
        "c-undo",
        "m-undo",
        "update_note",
        "改写笔记：新标题",
        json!({ "note_id": "n1", "title": "新标题", "content": "新内容" }),
        json!({
            "before": { "title": "旧标题", "content": "旧内容" },
            "after": { "title": "新标题", "content": "新内容" }
        }),
        "2026-01-01T00:00:02Z",
    );
    insert_full_action(
        &conn,
        "a-pending",
        "c-undo",
        "m-undo",
        "update_note",
        "改写笔记：其他标题",
        json!({ "note_id": "n1", "title": "其他标题", "content": "其他内容" }),
        json!({
            "before": { "title": "旧标题", "content": "旧内容" },
            "after": { "title": "其他标题", "content": "其他内容" }
        }),
        "2026-01-01T00:00:03Z",
    );

    let pending_error = undo_chat_action_in_conn(&conn, "a-pending", None)
        .expect_err("pending 动作不可撤销");
    assert!(
        pending_error.starts_with("ACTION_ALREADY_DECIDED:"),
        "{pending_error}"
    );
    for missing in ["missing", "  "] {
        assert!(
            undo_chat_action_in_conn(&conn, missing, None)
                .expect_err("不存在应报错")
                .starts_with("ACTION_NOT_FOUND:")
        );
    }

    let applied = apply_chat_action_in_conn(&conn, "a-undo", None).expect("应用动作失败");
    conn.execute("UPDATE notes SET content = '外部修改' WHERE id = 'n1'", [])
        .expect("模拟外部修改失败");
    let conflict = undo_chat_action_in_conn(&conn, "a-undo", None)
        .expect_err("快照不一致应冲突");
    assert!(conflict.starts_with("ACTION_CONFLICT:"), "{conflict}");
    let still_applied =
        get_chat_conversation_in_conn(&conn, "c-undo").expect("读取会话详情失败");
    let conflict_action = still_applied
        .actions
        .iter()
        .find(|action| action.id == "a-undo")
        .expect("动作应存在");
    assert_eq!(conflict_action.status, "applied");
    assert_eq!(conflict_action.result, applied.result);
    assert_eq!(conflict_action.undo, applied.undo);
    assert_eq!(conflict_action.error_message, None);

    conn.execute_batch(
        "UPDATE notes SET title = '新标题', content = '新内容' WHERE id = 'n1';",
    )
    .expect("恢复应用后内容失败");
    let undone = undo_chat_action_in_conn(&conn, "a-undo", None).expect("撤销动作失败");
    assert_eq!(undone.status, "undone");
    assert!(undone.decided_at.is_some());
    assert_eq!(undone.updated_at, undone.decided_at.clone().unwrap());
    assert_eq!(undone.result, applied.result);
    assert_eq!(undone.undo, applied.undo);
    assert_eq!(undone.error_message, None);
    let (title, content): (String, String) = conn
        .query_row(
            "SELECT title, content FROM notes WHERE id = 'n1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取笔记失败");
    assert_eq!((title.as_str(), content.as_str()), ("旧标题", "旧内容"));

    let error = undo_chat_action_in_conn(&conn, "a-undo", None)
        .expect_err("undone 不可重复撤销");
    assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
    assert_eq!(count_rows(&conn, "chat_actions"), 2);

    let detail = get_chat_conversation_in_conn(&conn, "c-undo").expect("读取会话详情失败");
    let undone_action = detail
        .actions
        .iter()
        .find(|action| action.id == "a-undo")
        .expect("动作应存在");
    assert_eq!(undone_action.status, "undone");
    assert_eq!(undone_action.result, applied.result);
    assert_eq!(undone_action.undo, applied.undo);
    assert_eq!(undone_action.decided_at, undone.decided_at);
    let message_action = detail.messages[0]
        .actions
        .iter()
        .find(|action| action.id == "a-undo")
        .expect("消息应关联动作");
    assert_eq!(message_action.status, "undone");
    assert_eq!(message_action.undo, applied.undo);

    let summaries = list_chat_conversations_in_conn(&conn).expect("读取会话列表失败");
    assert_eq!(summaries[0].pending_action_count, 1);
}

fn e2e_delta_frame(content: &str) -> String {
    json!({ "choices": [{ "index": 0, "delta": { "content": content } }] }).to_string()
}

fn e2e_tool_call_frame(index: usize, id: Option<&str>, name: &str, arguments: &str) -> String {
    let mut call = json!({
        "index": index,
        "type": "function",
        "function": { "name": name, "arguments": arguments }
    });
    if let Some(id) = id {
        call["id"] = json!(id);
    }
    json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [call] } }] }).to_string()
}

fn e2e_stream_response(
    deltas: &[&str],
    calls: &[(usize, Option<&str>, &str, &str)],
) -> ScriptedResponse {
    let mut steps: Vec<ScriptedStep> = deltas
        .iter()
        .map(|delta| ScriptedStep::frame(e2e_delta_frame(delta)))
        .collect();
    for (index, id, name, arguments) in calls {
        steps.push(ScriptedStep::frame(e2e_tool_call_frame(
            *index, *id, name, arguments,
        )));
    }
    let finish_reason = if calls.is_empty() { "stop" } else { "tool_calls" };
    steps.push(ScriptedStep::frame(
        json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": finish_reason }] })
            .to_string(),
    ));
    steps.push(ScriptedStep::frame("[DONE]"));
    ScriptedResponse::Stream(steps)
}

fn active_cards_for_note(conn: &Connection, note_id: &str) -> Vec<(String, String)> {
    let mut stmt = conn
        .prepare(
            "SELECT front_md, back_md FROM review_cards
             WHERE note_id = ?1 AND status = 'active'
             ORDER BY block_index, kind, cloze_index",
        )
        .expect("准备卡片查询失败");
    let rows = stmt
        .query_map(params![note_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("查询卡片失败");
    rows.map(|row| row.expect("读取卡片失败")).collect()
}

#[test]
fn end_to_end_mock_qa_and_agent_organize_apply_hooks_and_undo() {
    let dir = TempDir::new();
    let db_path = dir.join("assistant-p2-e2e.db");
    let old_content = "旧问题 :: 旧答案 #card";
    let new_title = "链表笔记（整理）";
    let new_content = "链表是什么？ :: 线性结构 #card";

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
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记', '旧问题 :: 旧答案 #card',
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

    {
        let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
        crate::review::sync::sync_note_cards(&conn, "n1", old_content, chrono::Utc::now())
            .expect("同步初始复习卡片失败");
        assert_eq!(
            active_cards_for_note(&conn, "n1"),
            vec![("旧问题".to_string(), "旧答案".to_string())]
        );
    }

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

    let opener: DbOpener = {
        let path = db_path.clone();
        Arc::new(move || {
            crate::db::open_connection(&path).map_err(|error| format!("打开测试数据库失败：{error}"))
        })
    };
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
    {
        let conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let (status, chunk_count): (String, i64) = conn
            .query_row(
                "SELECT status, chunk_count FROM rag_index_status WHERE profile_id = ?1",
                params![profile.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取索引状态失败");
        assert_eq!(status, "ready");
        assert!(chunk_count > 0);
        assert_eq!(count_rows(&conn, "rag_dirty_sources"), 0);
        conn.execute(
            "UPDATE app_settings SET value = 'false' WHERE key = 'embedding.auto_update'",
            [],
        )
        .expect("关闭自动增量更新失败");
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

    let qa_answer = "链表笔记中的旧问题答案是旧答案[1]。";
    transport.push_response(e2e_stream_response(
        &["链表笔记中的旧问题", "答案是旧答案", "[1]。"],
        &[],
    ));
    let qa_question = "链表笔记里的旧问题是什么？";
    let qa_result = service
        .start_chat_run(None, qa_question, &ChatRunOptions::default())
        .expect("启动问答运行失败");
    assert!(
        wait_for(Duration::from_secs(5), || sink.finished_events().len() == 1),
        "等待问答运行结束超时"
    );
    {
        let events = sink.events();
        let started = match &events[0] {
            RecordedAssistantEvent::RunStarted(event) => event.clone(),
            other => panic!("首个事件应为 run-started：{other:?}"),
        };
        assert_eq!(started.mode, "qa");
        assert_eq!(started.retrieval_status, "ok");
        assert!(!started.sources.is_empty());
        let note_source = started
            .sources
            .iter()
            .find(|source| source.note_id.as_deref() == Some("n1"))
            .expect("问答来源应包含目标笔记");
        assert!(!note_source.stale);
        let streamed: String = events[1..events.len() - 1]
            .iter()
            .map(|event| match event {
                RecordedAssistantEvent::Delta(delta) => delta.delta.as_str(),
                other => panic!("问答事件应为增量：{other:?}"),
            })
            .collect();
        assert_eq!(streamed, qa_answer);
        let finished = match events.last() {
            Some(RecordedAssistantEvent::RunFinished(event)) => event.clone(),
            other => panic!("末个事件应为 run-finished：{other:?}"),
        };
        assert_eq!(finished.status, "complete");
        assert_eq!(finished.run_id, qa_result.run_id);
        assert!(finished.action_ids.is_empty());
    }
    {
        let requests = transport.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].messages.len(), 2);
        assert!(requests[0].messages[0].content.contains("【参考资料】"));
        assert!(requests[0].messages[0].content.contains("旧问题"));
        assert!(requests[0].tools.is_none());
    }

    let update_args = json!({
        "note_id": "n1",
        "title": new_title,
        "content": new_content,
        "reason": "整理结构并补充卡片"
    })
    .to_string();
    transport.push_response(e2e_stream_response(
        &[],
        &[(
            0,
            Some("call_read_1"),
            "get_note",
            r#"{"note_id":"n1"}"#,
        )],
    ));
    transport.push_response(e2e_stream_response(
        &[],
        &[(0, None, "propose_update_note", update_args.as_str())],
    ));
    transport.push_response(e2e_stream_response(
        &["已生成 1 项待确认操作", "，请在下方卡片中确认。"],
        &[],
    ));

    let agent_options = ChatRunOptions {
        mode: "agent".to_string(),
        use_retrieval: true,
        context: Some(ChatRunContext {
            knowledge_point_id: Some("kp1".to_string()),
        }),
        ..ChatRunOptions::default()
    };
    let agent_result = service
        .start_chat_run(None, "请整理当前笔记", &agent_options)
        .expect("启动整理运行失败");
    assert!(
        wait_for(Duration::from_secs(5), || sink.finished_events().len() == 2),
        "等待整理运行结束超时"
    );

    let action_id = {
        let finished_events = sink.finished_events();
        let finished = finished_events[1].clone();
        assert_eq!(finished.run_id, agent_result.run_id);
        assert_eq!(finished.status, "complete");
        assert_eq!(finished.error_code, None);
        assert_eq!(finished.action_ids.len(), 1);
        finished.action_ids[0].clone()
    };
    {
        let events = sink.events();
        let started = events
            .iter()
            .filter_map(|event| match event {
                RecordedAssistantEvent::RunStarted(event)
                    if event.run_id == agent_result.run_id =>
                {
                    Some(event)
                }
                _ => None,
            })
            .next()
            .expect("缺少整理运行开始事件");
        assert_eq!(started.mode, "agent");
        assert_eq!(started.retrieval_status, "skipped");
        assert!(started.sources.is_empty());
    }
    {
        let steps = sink.step_events();
        let agent_steps: Vec<_> = steps
            .iter()
            .filter(|step| step.run_id == agent_result.run_id)
            .collect();
        let sequence: Vec<(&str, &str, &str)> = agent_steps
            .iter()
            .map(|step| (step.kind.as_str(), step.name.as_str(), step.status.as_str()))
            .collect();
        assert_eq!(
            sequence,
            vec![
                ("tool_call", "get_note", "running"),
                ("tool_result", "get_note", "done"),
                ("proposal", "propose_update_note", "running"),
                ("proposal", "propose_update_note", "done"),
            ]
        );
        let proposal = agent_steps
            .iter()
            .find(|step| step.kind == "proposal" && step.status == "done")
            .expect("缺少提案完成事件");
        assert_eq!(proposal.action_id.as_deref(), Some(action_id.as_str()));
        assert!(proposal.summary.chars().count() <= 120);
        assert!(proposal.summary.contains(&action_id));
    }
    {
        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        for request in &requests[1..] {
            let tools = request.tools.as_ref().expect("agent 请求应携带工具列表");
            assert_eq!(tools.len(), 13);
        }
        let system = &requests[1].messages[0].content;
        assert!(system.contains("【场景引导｜整理当前笔记】"));
        assert!(system.contains("数据结构 / 线性表"));
        assert!(system.contains("knowledge_point_id=kp1"));
        assert!(system.contains("其笔记：n1"));
        assert_eq!(requests[1].messages.len(), 2);
    }

    {
        let conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let detail = get_chat_conversation_in_conn(&conn, &agent_result.conversation_id)
            .expect("读取整理会话详情失败");
        assert_eq!(detail.messages.len(), 2, "工具消息不应落库");
        assert_eq!(detail.messages[0].role, "user");
        assert_eq!(detail.messages[0].mode, "agent");
        assert_eq!(detail.messages[0].content, "请整理当前笔记");
        assert_eq!(detail.messages[1].role, "assistant");
        assert_eq!(detail.messages[1].mode, "agent");
        assert_eq!(
            detail.messages[1].content,
            "已生成 1 项待确认操作，请在下方卡片中确认。"
        );
        assert_eq!(detail.actions.len(), 1);
        let action = &detail.actions[0];
        assert_eq!(action.id, action_id);
        assert_eq!(action.status, "pending");
        assert_eq!(action.action_type, "update_note");
        assert_eq!(action.title, "改写笔记：链表笔记（整理）");
        assert_eq!(
            action.preview,
            json!({
                "before": { "title": "链表笔记", "content": old_content },
                "after": { "title": new_title, "content": new_content }
            })
        );
        assert_eq!(detail.messages[1].actions.len(), 1);
        assert_eq!(detail.messages[1].actions[0].id, action_id);
        let summaries = list_chat_conversations_in_conn(&conn).expect("读取会话列表失败");
        assert_eq!(summaries.len(), 2);
        let agent_summary = summaries
            .iter()
            .find(|summary| summary.conversation.id == agent_result.conversation_id)
            .expect("缺少整理会话摘要");
        assert_eq!(agent_summary.pending_action_count, 1);
        assert_eq!(agent_summary.message_count, 2);
        let qa_summary = summaries
            .iter()
            .find(|summary| summary.conversation.id == qa_result.conversation_id)
            .expect("缺少问答会话摘要");
        assert_eq!(qa_summary.pending_action_count, 0);
        assert_eq!(qa_summary.message_count, 2);

        let (title, content): (String, String) = conn
            .query_row(
                "SELECT title, content FROM notes WHERE id = 'n1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取笔记失败");
        assert_eq!((title.as_str(), content.as_str()), ("链表笔记", old_content));
        assert_eq!(
            active_cards_for_note(&conn, "n1"),
            vec![("旧问题".to_string(), "旧答案".to_string())]
        );
        assert_eq!(count_rows(&conn, "rag_dirty_sources"), 0);
        let status: String = conn
            .query_row(
                "SELECT status FROM rag_index_status WHERE profile_id = ?1",
                params![profile.id],
                |row| row.get(0),
            )
            .expect("读取索引状态失败");
        assert_eq!(status, "ready");
    }

    let conn = db::open_connection(&db_path).expect("打开应用连接失败");
    let applied = apply_chat_action_in_conn(&conn, &action_id, Some(&index_service))
        .expect("应用整理动作失败");
    assert_eq!(applied.status, "applied");
    assert_eq!(applied.result, json!({ "note_id": "n1" }));
    assert_eq!(
        applied.undo,
        json!({
            "note_id": "n1",
            "before": { "title": "链表笔记", "content": old_content },
            "after": { "title": new_title, "content": new_content }
        })
    );
    assert!(applied.decided_at.is_some());
    assert_eq!(applied.error_message, None);

    let (title, content): (String, String) = conn
        .query_row(
            "SELECT title, content FROM notes WHERE id = 'n1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取更新后的笔记失败");
    assert_eq!((title.as_str(), content.as_str()), (new_title, new_content));
    assert_eq!(
        active_cards_for_note(&conn, "n1"),
        vec![("链表是什么？".to_string(), "线性结构".to_string())]
    );
    let (dirty_kind, dirty_id): (String, String) = conn
        .query_row(
            "SELECT source_kind, source_id FROM rag_dirty_sources WHERE profile_id = ?1",
            params![profile.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("应用后应写入笔记脏源");
    assert_eq!((dirty_kind.as_str(), dirty_id.as_str()), ("note", "n1"));
    let status: String = conn
        .query_row(
            "SELECT status FROM rag_index_status WHERE profile_id = ?1",
            params![profile.id],
            |row| row.get(0),
        )
        .expect("读取索引状态失败");
    assert_eq!(status, "stale");

    let detail = get_chat_conversation_in_conn(&conn, &agent_result.conversation_id)
        .expect("读取会话详情失败");
    assert_eq!(detail.actions.len(), 1);
    assert_eq!(detail.actions[0].status, "applied");
    assert_eq!(detail.actions[0].result, json!({ "note_id": "n1" }));
    let message_action = detail
        .messages
        .iter()
        .flat_map(|message| message.actions.iter())
        .find(|action| action.id == action_id)
        .expect("消息应关联已应用动作");
    assert_eq!(message_action.status, "applied");
    let summaries = list_chat_conversations_in_conn(&conn).expect("读取会话列表失败");
    let agent_summary = summaries
        .iter()
        .find(|summary| summary.conversation.id == agent_result.conversation_id)
        .expect("缺少整理会话摘要");
    assert_eq!(agent_summary.pending_action_count, 0);

    conn.execute_batch("DELETE FROM rag_dirty_sources;")
        .expect("清理脏源失败");
    conn.execute(
        "UPDATE rag_index_status SET status = 'ready' WHERE profile_id = ?1",
        params![profile.id],
    )
    .expect("重置索引状态失败");
    let undone = undo_chat_action_in_conn(&conn, &action_id, Some(&index_service))
        .expect("撤销整理动作失败");
    assert_eq!(undone.status, "undone");
    assert_eq!(undone.result, applied.result);
    assert_eq!(undone.undo, applied.undo);
    assert_eq!(undone.error_message, None);

    let (title, content): (String, String) = conn
        .query_row(
            "SELECT title, content FROM notes WHERE id = 'n1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取撤销后的笔记失败");
    assert_eq!((title.as_str(), content.as_str()), ("链表笔记", old_content));
    assert_eq!(
        active_cards_for_note(&conn, "n1"),
        vec![("旧问题".to_string(), "旧答案".to_string())]
    );
    let (dirty_kind, dirty_id): (String, String) = conn
        .query_row(
            "SELECT source_kind, source_id FROM rag_dirty_sources WHERE profile_id = ?1",
            params![profile.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("撤销后应重新写入笔记脏源");
    assert_eq!((dirty_kind.as_str(), dirty_id.as_str()), ("note", "n1"));
    let status: String = conn
        .query_row(
            "SELECT status FROM rag_index_status WHERE profile_id = ?1",
            params![profile.id],
            |row| row.get(0),
        )
        .expect("读取索引状态失败");
    assert_eq!(status, "stale");

    let detail = get_chat_conversation_in_conn(&conn, &agent_result.conversation_id)
        .expect("读取会话详情失败");
    assert_eq!(detail.actions[0].status, "undone");
    assert_eq!(detail.actions[0].result, applied.result);
    assert_eq!(detail.actions[0].undo, applied.undo);
    assert!(detail.actions[0].decided_at.is_some());
    let summaries = list_chat_conversations_in_conn(&conn).expect("读取会话列表失败");
    let agent_summary = summaries
        .iter()
        .find(|summary| summary.conversation.id == agent_result.conversation_id)
        .expect("缺少整理会话摘要");
    assert_eq!(agent_summary.pending_action_count, 0);

    let qa_detail = get_chat_conversation_in_conn(&conn, &qa_result.conversation_id)
        .expect("读取问答会话详情失败");
    assert_eq!(qa_detail.messages.len(), 2);
    assert_eq!(qa_detail.messages[0].role, "user");
    assert_eq!(qa_detail.messages[0].content, qa_question);
    assert_eq!(qa_detail.messages[1].role, "assistant");
    assert_eq!(qa_detail.messages[1].content, qa_answer);
    assert_eq!(qa_detail.messages[1].status, "complete");
    assert_eq!(qa_detail.messages[1].retrieval_status.as_deref(), Some("ok"));
    let qa_sources = qa_detail.messages[1]
        .sources
        .as_ref()
        .expect("问答消息应保存来源");
    assert!(!qa_sources.is_empty());
    assert!(qa_sources
        .iter()
        .any(|source| source.note_id.as_deref() == Some("n1")));
    assert!(qa_detail.actions.is_empty());

    let auto_new_content = "自动索引问题 :: 自动索引答案 #card";
    insert_conversation(&conn, "conv-auto", "自动索引动作会话", "2026-01-01T00:00:10Z");
    insert_message(
        &conn,
        "msg-auto",
        "conv-auto",
        "assistant",
        "提案回复",
        "complete",
        "2026-01-01T00:00:11Z",
        None,
    );
    insert_full_action(
        &conn,
        "act-auto",
        "conv-auto",
        "msg-auto",
        "update_note",
        "改写笔记：链表笔记",
        json!({
            "note_id": "n1",
            "title": "链表笔记",
            "content": auto_new_content,
            "reason": "验证自动增量更新开启时的动作钩子"
        }),
        json!({
            "before": { "title": "链表笔记", "content": old_content },
            "after": { "title": "链表笔记", "content": auto_new_content }
        }),
        "2026-01-01T00:00:12Z",
    );
    conn.execute_batch(
        "DELETE FROM rag_dirty_sources;
         UPDATE rag_index_status SET status = 'ready';
         UPDATE app_settings SET value = 'true' WHERE key = 'embedding.auto_update';",
    )
    .expect("重置自动索引基线失败");
    let auto_applied = apply_chat_action_in_conn(&conn, "act-auto", Some(&index_service))
        .expect("开启自动增量更新后应用动作应触发提交后唤醒而非锁库");
    assert_eq!(auto_applied.status, "applied");
    assert!(
        index_service.wait_until_idle(Duration::from_secs(10)),
        "等待自动增量索引完成超时"
    );
    let (title, content): (String, String) = conn
        .query_row(
            "SELECT title, content FROM notes WHERE id = 'n1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取自动索引后的笔记失败");
    assert_eq!((title.as_str(), content.as_str()), ("链表笔记", auto_new_content));
    assert_eq!(
        active_cards_for_note(&conn, "n1"),
        vec![("自动索引问题".to_string(), "自动索引答案".to_string())]
    );
    assert_eq!(count_rows(&conn, "rag_dirty_sources"), 0);
    let status: String = conn
        .query_row(
            "SELECT status FROM rag_index_status WHERE profile_id = ?1",
            params![profile.id],
            |row| row.get(0),
        )
        .expect("读取自动索引状态失败");
    assert_eq!(status, "ready");

    let auto_undone = undo_chat_action_in_conn(&conn, "act-auto", Some(&index_service))
        .expect("开启自动增量更新后撤销动作应触发提交后唤醒而非锁库");
    assert_eq!(auto_undone.status, "undone");
    assert!(
        index_service.wait_until_idle(Duration::from_secs(10)),
        "等待撤销后的自动增量索引完成超时"
    );
    let (title, content): (String, String) = conn
        .query_row(
            "SELECT title, content FROM notes WHERE id = 'n1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取撤销并自动索引后的笔记失败");
    assert_eq!((title.as_str(), content.as_str()), ("链表笔记", old_content));
    assert_eq!(
        active_cards_for_note(&conn, "n1"),
        vec![("旧问题".to_string(), "旧答案".to_string())]
    );
    assert_eq!(count_rows(&conn, "rag_dirty_sources"), 0);
    let status: String = conn
        .query_row(
            "SELECT status FROM rag_index_status WHERE profile_id = ?1",
            params![profile.id],
            |row| row.get(0),
        )
        .expect("读取撤销后自动索引状态失败");
    assert_eq!(status, "ready");

    drop(conn);
    index_service.shutdown();
}

fn push_plain_response(transport: &ScriptedChatTransport, text: &str) {
    transport.push_response(ScriptedResponse::Stream(vec![
        ScriptedStep::frame(
            json!({ "choices": [{ "delta": { "content": text } }] }).to_string(),
        ),
        ScriptedStep::frame("[DONE]"),
    ]));
}

fn seed_mention_notes(conn: &Connection) {
    conn.execute_batch(
        "
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO knowledge_points
            (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('kp1', 'c1', NULL, '线性表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES
            ('n1', 'kp1', '链表笔记', '链表正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
            ('n2', 'kp1', '数据库标题', '数据库正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
            ('n3', 'kp1', '回收站笔记', '回收站正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
        INSERT INTO note_trash (note_id, deleted_at, expire_at)
        VALUES ('n3', '2026-01-02T00:00:00Z', '2026-02-01T00:00:00Z');
        ",
    )
    .expect("写入提及测试业务数据失败");
}

#[test]
fn mentions_persist_with_roles_offsets_titles_and_note_status_roundtrip() {
    let (_dir, db_path) = setup_db();
    {
        let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
        seed_mention_notes(&conn);
        insert_ollama_provider(&conn);
    }
    let (service, transport, sink) = create_test_service(&db_path);
    push_plain_response(&transport, "已整理");
    let options = ChatRunOptions {
        mode: "agent".to_string(),
        use_retrieval: false,
        mentions: vec![
            ChatMentionInput {
                note_id: "n1".to_string(),
                title: "链表笔记".to_string(),
                start_offset: 0,
                end_offset: 5,
            },
            ChatMentionInput {
                note_id: "n2".to_string(),
                title: "旧快照标题".to_string(),
                start_offset: 6,
                end_offset: 12,
            },
        ],
        ..ChatRunOptions::default()
    };
    let result = service
        .start_chat_run(None, "  @链表笔记 @旧快照标题 整理目标  ", &options)
        .expect("带提及的运行应启动成功");
    assert!(
        wait_for(Duration::from_secs(5), || sink.finished_events().len() == 1),
        "等待首次运行结束超时"
    );

    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    let (title, content): (String, String) = conn
        .query_row(
            "SELECT (SELECT title FROM chat_conversations WHERE id = ?1),
                    (SELECT content FROM chat_messages WHERE id = ?2)",
            params![result.conversation_id, result.user_message_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取会话标题与用户消息失败");
    assert_eq!(title, "整理：链表笔记");
    assert_eq!(content, "@链表笔记 @旧快照标题 整理目标");

    let detail = get_chat_conversation_in_conn(&conn, &result.conversation_id)
        .expect("读取会话详情失败");
    assert_eq!(detail.conversation.title, "整理：链表笔记");
    let user = &detail.messages[0];
    assert_eq!(user.id, result.user_message_id);
    assert_eq!(user.mentions.len(), 2);
    assert_eq!(user.mentions[0].note_id, "n1");
    assert_eq!(user.mentions[0].note_title, "链表笔记");
    assert_eq!(user.mentions[0].role, "target");
    assert_eq!(
        (user.mentions[0].start_offset, user.mentions[0].end_offset),
        (0, 5)
    );
    assert_eq!(user.mentions[0].message_id, result.user_message_id);
    assert_eq!(user.mentions[0].note_status, "available");
    assert!(!user.mentions[0].id.is_empty());
    assert_eq!(user.mentions[1].note_id, "n2");
    assert_eq!(user.mentions[1].note_title, "旧快照标题");
    assert_eq!(user.mentions[1].role, "reference");
    assert_eq!(
        (user.mentions[1].start_offset, user.mentions[1].end_offset),
        (6, 12)
    );
    assert_eq!(user.mentions[1].note_status, "available");
    assert!(detail.messages[1].mentions.is_empty());
    drop(conn);

    // 在同一会话再次提及同一 note_id 应允许（唯一约束按 message_id）
    push_plain_response(&transport, "再整理");
    let second_options = ChatRunOptions {
        mode: "agent".to_string(),
        use_retrieval: false,
        mentions: vec![ChatMentionInput {
            note_id: "n1".to_string(),
            title: "链表笔记".to_string(),
            start_offset: 0,
            end_offset: 5,
        }],
        ..ChatRunOptions::default()
    };
    let second = service
        .start_chat_run(
            Some(&result.conversation_id),
            "@链表笔记 再整理",
            &second_options,
        )
        .expect("同一会话第二次提及应成功");
    assert!(
        wait_for(Duration::from_secs(5), || sink.finished_events().len() == 2),
        "等待第二次运行结束超时"
    );

    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    assert_eq!(
        conn.query_row(
            "SELECT title FROM chat_conversations WHERE id = ?1",
            params![result.conversation_id],
            |row| row.get::<_, String>(0),
        )
        .expect("读取会话标题失败"),
        "整理：链表笔记",
        "已有会话后续消息不自动改名"
    );
    assert_eq!(count_rows(&conn, "chat_message_mentions"), 3);
    let detail = get_chat_conversation_in_conn(&conn, &result.conversation_id)
        .expect("读取第二次会话详情失败");
    let second_user = detail
        .messages
        .iter()
        .find(|message| message.id == second.user_message_id)
        .expect("应存在第二次用户消息");
    assert_eq!(second_user.mentions.len(), 1);
    assert_eq!(second_user.mentions[0].role, "target");

    // 历史快照保留；回收站 / 物理删除后实时计算 note_status
    conn.execute(
        "INSERT INTO note_trash (note_id, deleted_at, expire_at)
         VALUES ('n1', '2026-01-03T00:00:00Z', '2026-02-02T00:00:00Z')",
        [],
    )
    .expect("移入回收站失败");
    conn.execute("DELETE FROM notes WHERE id = 'n2'", [])
        .expect("物理删除笔记失败");
    let detail = get_chat_conversation_in_conn(&conn, &result.conversation_id)
        .expect("读取失效状态详情失败");
    let first_user = detail
        .messages
        .iter()
        .find(|message| message.id == result.user_message_id)
        .expect("应存在首次用户消息");
    assert_eq!(first_user.mentions[0].note_status, "trashed");
    assert_eq!(first_user.mentions[0].note_title, "链表笔记");
    assert_eq!(first_user.mentions[1].note_status, "missing");
    assert_eq!(first_user.mentions[1].note_title, "旧快照标题");
    drop(conn);

    service
        .delete_chat_conversation(&result.conversation_id)
        .expect("删除会话失败");
    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    assert_eq!(count_rows(&conn, "chat_message_mentions"), 0);
    assert_eq!(count_rows(&conn, "chat_messages"), 0);
    assert_eq!(count_rows(&conn, "chat_conversations"), 0);
}

#[test]
fn legacy_messages_without_mentions_return_empty_and_message_delete_cascades() {
    let (_dir, db_path) = setup_db();
    let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
    seed_mention_notes(&conn);
    insert_conversation(&conn, "c-legacy", "旧会话", "2026-01-01T00:00:00Z");
    insert_message(
        &conn,
        "m-legacy",
        "c-legacy",
        "user",
        "旧消息",
        "complete",
        "2026-01-01T00:00:01Z",
        None,
    );

    let detail = get_chat_conversation_in_conn(&conn, "c-legacy").expect("读取旧会话失败");
    assert!(detail.messages[0].mentions.is_empty());

    conn.execute(
        "INSERT INTO chat_message_mentions
            (id, message_id, conversation_id, note_id, note_title, role,
             start_offset, end_offset, created_at)
         VALUES ('mt-1', 'm-legacy', 'c-legacy', 'n1', '链表笔记', 'reference',
                 0, 5, '2026-01-01T00:00:01Z')",
        [],
    )
    .expect("写入测试提及失败");
    let detail = get_chat_conversation_in_conn(&conn, "c-legacy").expect("读取含提及会话失败");
    assert_eq!(detail.messages[0].mentions.len(), 1);
    assert_eq!(detail.messages[0].mentions[0].note_status, "available");

    conn.execute("DELETE FROM chat_messages WHERE id = 'm-legacy'", [])
        .expect("删除消息失败");
    assert_eq!(count_rows(&conn, "chat_message_mentions"), 0);
}

#[test]
fn invalid_mentions_and_shortcut_fail_before_any_writes_or_provider_requests() {
    let (_dir, db_path) = setup_db();
    {
        let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
        seed_mention_notes(&conn);
        insert_ollama_provider(&conn);
    }
    let (service, transport, sink) = create_test_service(&db_path);

    let invalid_cases = [
        (
            "@链表笔记",
            ChatRunOptions {
                mode: "agent".to_string(),
                mentions: vec![ChatMentionInput {
                    note_id: "missing".to_string(),
                    title: "链表笔记".to_string(),
                    start_offset: 0,
                    end_offset: 5,
                }],
                ..ChatRunOptions::default()
            },
        ),
        (
            "@回收站笔记",
            ChatRunOptions {
                mode: "agent".to_string(),
                mentions: vec![ChatMentionInput {
                    note_id: "n3".to_string(),
                    title: "回收站笔记".to_string(),
                    start_offset: 0,
                    end_offset: 6,
                }],
                ..ChatRunOptions::default()
            },
        ),
        (
            "@链表笔记 @链表笔记",
            ChatRunOptions {
                mode: "qa".to_string(),
                mentions: vec![
                    ChatMentionInput {
                        note_id: "n1".to_string(),
                        title: "链表笔记".to_string(),
                        start_offset: 0,
                        end_offset: 5,
                    },
                    ChatMentionInput {
                        note_id: "n1".to_string(),
                        title: "链表笔记".to_string(),
                        start_offset: 6,
                        end_offset: 11,
                    },
                ],
                ..ChatRunOptions::default()
            },
        ),
    ];
    for (content, options) in invalid_cases {
        let error = service
            .start_chat_run(None, content, &options)
            .expect_err("非法提及应被拒绝");
        assert_eq!(
            error,
            "CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择"
        );
    }

    let shortcut_options = ChatRunOptions {
        mode: "agent".to_string(),
        ..ChatRunOptions::default()
    };
    let error = service
        .start_chat_run(None, " 整理当前笔记 ", &shortcut_options)
        .expect_err("无目标快捷整理应被拒绝");
    assert_eq!(error, "CHAT_MENTION_REQUIRED: 请先输入 @ 选择要整理的笔记");

    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    assert_eq!(count_rows(&conn, "chat_conversations"), 0);
    assert_eq!(count_rows(&conn, "chat_messages"), 0);
    assert_eq!(count_rows(&conn, "chat_message_mentions"), 0);
    assert!(transport.requests().is_empty());
    assert!(sink.events().is_empty());
}

#[test]
fn conversation_title_uses_target_or_first_mention_and_respects_truncation() {
    let (_dir, db_path) = setup_db();
    {
        let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
        seed_mention_notes(&conn);
        insert_ollama_provider(&conn);
    }
    let (service, transport, sink) = create_test_service(&db_path);
    for _ in 0..5 {
        push_plain_response(&transport, "好");
    }

    // qa 有提及：问答：首个提及快照标题
    let qa_mention = ChatRunOptions {
        mode: "qa".to_string(),
        use_retrieval: false,
        mentions: vec![ChatMentionInput {
            note_id: "n1".to_string(),
            title: "链表笔记".to_string(),
            start_offset: 0,
            end_offset: 5,
        }],
        ..ChatRunOptions::default()
    };
    let result = service
        .start_chat_run(None, "@链表笔记 问题", &qa_mention)
        .expect("qa 提及运行失败");
    assert!(wait_for(Duration::from_secs(5), || sink.finished_events().len() == 1));
    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    let title: String = conn
        .query_row(
            "SELECT title FROM chat_conversations WHERE id = ?1",
            params![result.conversation_id],
            |row| row.get(0),
        )
        .expect("读取标题失败");
    assert_eq!(title, "问答：链表笔记");
    drop(conn);

    // qa 无提及沿用默认标题
    let qa_plain = ChatRunOptions {
        mode: "qa".to_string(),
        use_retrieval: false,
        ..ChatRunOptions::default()
    };
    let result = service
        .start_chat_run(None, "第一行标题\n第二行内容", &qa_plain)
        .expect("qa 无提及运行失败");
    assert!(wait_for(Duration::from_secs(5), || sink.finished_events().len() == 2));
    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    let title: String = conn
        .query_row(
            "SELECT title FROM chat_conversations WHERE id = ?1",
            params![result.conversation_id],
            |row| row.get(0),
        )
        .expect("读取标题失败");
    assert_eq!(title, "第一行标题");
    drop(conn);

    // agent 有目标：整理：目标快照标题，总长 30 字符截断
    let long_snapshot = "长".repeat(200);
    let agent_long = ChatRunOptions {
        mode: "agent".to_string(),
        use_retrieval: false,
        mentions: vec![ChatMentionInput {
            note_id: "n1".to_string(),
            title: long_snapshot.clone(),
            start_offset: 0,
            end_offset: 201,
        }],
        ..ChatRunOptions::default()
    };
    let content = format!("@{long_snapshot} 整理");
    let result = service
        .start_chat_run(None, &content, &agent_long)
        .expect("agent 长标题运行失败");
    assert!(wait_for(Duration::from_secs(5), || sink.finished_events().len() == 3));
    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    let title: String = conn
        .query_row(
            "SELECT title FROM chat_conversations WHERE id = ?1",
            params![result.conversation_id],
            |row| row.get(0),
        )
        .expect("读取标题失败");
    let expected: String = format!("整理：{long_snapshot}").chars().take(30).collect();
    assert_eq!(title, expected);
    assert_eq!(title.chars().count(), 30);
    assert!(title.starts_with("整理："));
    drop(conn);

    // agent 无提及普通文本沿用默认标题
    let agent_plain = ChatRunOptions {
        mode: "agent".to_string(),
        use_retrieval: false,
        ..ChatRunOptions::default()
    };
    let result = service
        .start_chat_run(None, "帮我总结一下", &agent_plain)
        .expect("agent 无提及运行失败");
    assert!(wait_for(Duration::from_secs(5), || sink.finished_events().len() == 4));
    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    let title: String = conn
        .query_row(
            "SELECT title FROM chat_conversations WHERE id = ?1",
            params![result.conversation_id],
            |row| row.get(0),
        )
        .expect("读取标题失败");
    assert_eq!(title, "帮我总结一下");
    drop(conn);

    // 已有会话后续带提及消息不改名
    let followup = ChatRunOptions {
        mode: "agent".to_string(),
        use_retrieval: false,
        mentions: vec![ChatMentionInput {
            note_id: "n1".to_string(),
            title: "链表笔记".to_string(),
            start_offset: 0,
            end_offset: 5,
        }],
        ..ChatRunOptions::default()
    };
    service
        .start_chat_run(Some(&result.conversation_id), "@链表笔记 继续", &followup)
        .expect("已有会话继续发送失败");
    assert!(wait_for(Duration::from_secs(5), || sink.finished_events().len() == 5));
    let conn = db::open_connection(&db_path).expect("打开检查连接失败");
    let title: String = conn
        .query_row(
            "SELECT title FROM chat_conversations WHERE id = ?1",
            params![result.conversation_id],
            |row| row.get(0),
        )
        .expect("读取标题失败");
    assert_eq!(title, "帮我总结一下");
}
