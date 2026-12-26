//! 学习助手（对话 / 来源 / 动作 / 事件）数据模型。
//!
//! 约定：
//! 1. 输出 DTO 与 `chat://*` 事件负载维持 `snake_case`（与 `models/rag.rs` 一致）；
//! 2. 命令入参 `ChatRunOptions` / `ChatRunContext` 使用 `camelCase` 并拒绝未知字段；
//! 3. `ChatMessage.sources` 由数据库 `sources_json` 解析为 [`ChatSource`] 列表，
//!    不向输出暴露原始 JSON 字符串；`ChatAction` 的 `input / preview / result / undo`
//!    对应 `input_json / preview_json / result_json / undo_json`，反序列化为 JSON 值。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 会话（`chat_conversations` 行）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatConversation {
    pub id: String,
    pub title: String,
    pub provider_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 会话列表摘要（会话字段扁平展开 + 消息数 / 最近消息预览 / 待确认动作数）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatConversationSummary {
    #[serde(flatten)]
    pub conversation: ChatConversation,
    pub message_count: i64,
    pub last_message_preview: Option<String>,
    pub pending_action_count: i64,
}

/// 会话详情：会话 + 消息（升序，含解析后的来源与关联动作）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatConversationDetail {
    pub conversation: ChatConversation,
    pub messages: Vec<ChatMessage>,
    pub actions: Vec<ChatAction>,
}

/// 消息（`chat_messages` 行字段直出；`sources_json` 解析为 `sources`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub conversation_id: String,
    pub role: String,
    pub mode: String,
    pub content: String,
    pub status: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub retrieval_status: Option<String>,
    pub sources: Option<Vec<ChatSource>>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub actions: Vec<ChatAction>,
    pub mentions: Vec<ChatMessageMention>,
}

/// 消息内的结构化笔记提及（`chat_message_mentions` 行 + 读取时计算的 `note_status`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessageMention {
    pub id: String,
    pub message_id: String,
    pub note_id: String,
    pub note_title: String,
    pub role: String,
    pub start_offset: i64,
    pub end_offset: i64,
    pub note_status: String,
}

/// 发送时的提及入参（`camelCase`，由后端计算角色）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatMentionInput {
    pub note_id: String,
    pub title: String,
    pub start_offset: i64,
    pub end_offset: i64,
}

/// 回答来源（`chat_messages.sources_json` 中的单项，仅展示所需字段）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSource {
    pub index: i64,
    pub chunk_id: String,
    pub note_id: Option<String>,
    pub knowledge_point_id: Option<String>,
    pub course_id: Option<String>,
    pub heading: String,
    pub label: String,
    pub snippet: String,
    pub stale: bool,
}

/// 待确认动作（`chat_actions` 行；JSON 列映射为 `input / preview / result / undo`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatAction {
    pub id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub action_type: String,
    pub title: String,
    pub input: Value,
    pub preview: Value,
    pub status: String,
    pub result: Value,
    pub undo: Value,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub decided_at: Option<String>,
}

/// `start_chat_run` 的 `options` 入参（`camelCase`，缺省 `mode = qa`、`use_retrieval = true`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatRunOptions {
    #[serde(default = "default_chat_mode")]
    pub mode: String,
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default = "default_true")]
    pub use_retrieval: bool,
    #[serde(default)]
    pub top_k: Option<i64>,
    #[serde(default)]
    pub context: Option<ChatRunContext>,
    #[serde(default)]
    pub mentions: Vec<ChatMentionInput>,
}

impl Default for ChatRunOptions {
    fn default() -> Self {
        Self {
            mode: default_chat_mode(),
            provider_id: None,
            use_retrieval: true,
            top_k: None,
            context: None,
            mentions: Vec::new(),
        }
    }
}

/// `options.context`（P2 焦点上下文；`knowledgePointId` 仅 agent 模式生效）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatRunContext {
    #[serde(default)]
    pub knowledge_point_id: Option<String>,
}

/// `start_chat_run` 立即返回的运行标识
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRunStartResult {
    pub run_id: String,
    pub conversation_id: String,
    pub user_message_id: String,
    pub assistant_message_id: String,
}

/// `chat://run-started` 事件负载
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRunStartedEvent {
    pub run_id: String,
    pub conversation_id: String,
    pub user_message_id: String,
    pub assistant_message_id: String,
    pub mode: String,
    pub provider_id: String,
    pub provider_label: String,
    pub model: String,
    pub retrieval_status: String,
    pub sources: Vec<ChatSource>,
}

/// `chat://delta` 事件负载
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatDeltaEvent {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub delta: String,
}

/// `chat://step` 事件负载（P2 工具步骤变化）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatStepEvent {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub step_index: i64,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub summary: String,
    pub action_id: Option<String>,
}

/// `chat://run-finished` 事件负载
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRunFinishedEvent {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub status: String,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub action_ids: Vec<String>,
    pub finished_at: String,
}

fn default_chat_mode() -> String {
    "qa".to_string()
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_source() -> ChatSource {
        ChatSource {
            index: 1,
            chunk_id: "chunk-1".to_string(),
            note_id: Some("note-1".to_string()),
            knowledge_point_id: Some("kp-1".to_string()),
            course_id: Some("course-1".to_string()),
            heading: "第一章 / 线性表".to_string(),
            label: "数据结构 / 线性表 / 链表笔记 · 第一章".to_string(),
            snippet: "链表插入的时间复杂度为 O(1)".to_string(),
            stale: false,
        }
    }

    fn sample_action() -> ChatAction {
        ChatAction {
            id: "action-1".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-assistant".to_string(),
            action_type: "update_note".to_string(),
            title: "改写笔记：链表笔记".to_string(),
            input: json!({ "note_id": "note-1", "content": "新内容" }),
            preview: json!({
                "before": { "title": "链表笔记", "content": "旧内容" },
                "after": { "title": "链表笔记", "content": "新内容" }
            }),
            status: "pending".to_string(),
            result: Value::Null,
            undo: Value::Null,
            error_message: None,
            created_at: "2026-12-20T10:00:00Z".to_string(),
            updated_at: "2026-12-20T10:00:00Z".to_string(),
            decided_at: None,
        }
    }

    fn sample_message() -> ChatMessage {
        ChatMessage {
            id: "msg-assistant".to_string(),
            conversation_id: "conv-1".to_string(),
            role: "assistant".to_string(),
            mode: "qa".to_string(),
            content: "根据资料，复杂度为 O(1) [1]".to_string(),
            status: "complete".to_string(),
            provider_id: Some("p-ollama".to_string()),
            model: Some("qwen2.5:7b".to_string()),
            retrieval_status: Some("ok".to_string()),
            sources: Some(vec![sample_source()]),
            error_code: None,
            error_message: None,
            created_at: "2026-12-20T10:00:00Z".to_string(),
            updated_at: "2026-12-20T10:00:05Z".to_string(),
            actions: Vec::new(),
            mentions: Vec::new(),
        }
    }

    fn sample_mention() -> ChatMessageMention {
        ChatMessageMention {
            id: "mention-1".to_string(),
            message_id: "msg-user".to_string(),
            note_id: "note-1".to_string(),
            note_title: "链表笔记".to_string(),
            role: "target".to_string(),
            start_offset: 0,
            end_offset: 5,
            note_status: "available".to_string(),
        }
    }

    fn sample_conversation() -> ChatConversation {
        ChatConversation {
            id: "conv-1".to_string(),
            title: "链表复杂度是什么".to_string(),
            provider_id: Some("p-ollama".to_string()),
            created_at: "2026-12-20T10:00:00Z".to_string(),
            updated_at: "2026-12-20T10:00:05Z".to_string(),
        }
    }

    fn assert_exact_keys(value: &Value, expected: &[&str]) {
        let object = value.as_object().expect("应序列化为 JSON 对象");
        assert_eq!(object.len(), expected.len(), "字段数量不符：{object:?}");
        for key in expected {
            assert!(object.contains_key(*key), "缺少字段：{key}");
        }
    }

    #[test]
    fn chat_conversation_and_summary_serialize_snake_case() {
        let conversation = sample_conversation();
        let value = serde_json::to_value(&conversation).expect("序列化会话失败");
        assert_exact_keys(
            &value,
            &["id", "title", "provider_id", "created_at", "updated_at"],
        );
        assert_eq!(value["provider_id"], json!("p-ollama"));
        assert_eq!(
            serde_json::from_value::<ChatConversation>(value).expect("反序列化会话失败"),
            conversation
        );

        let summary = ChatConversationSummary {
            conversation: sample_conversation(),
            message_count: 4,
            last_message_preview: Some("根据资料，复杂度为 O(1)".to_string()),
            pending_action_count: 1,
        };
        let value = serde_json::to_value(&summary).expect("序列化会话摘要失败");
        assert_exact_keys(
            &value,
            &[
                "id",
                "title",
                "provider_id",
                "created_at",
                "updated_at",
                "message_count",
                "last_message_preview",
                "pending_action_count",
            ],
        );
        assert_eq!(value["id"], json!("conv-1"));
        assert_eq!(value["message_count"], json!(4));
        assert_eq!(value["pending_action_count"], json!(1));
        assert_eq!(
            serde_json::from_value::<ChatConversationSummary>(value)
                .expect("反序列化会话摘要失败"),
            summary
        );

        let empty_summary = ChatConversationSummary {
            conversation: sample_conversation(),
            message_count: 0,
            last_message_preview: None,
            pending_action_count: 0,
        };
        let value = serde_json::to_value(&empty_summary).expect("序列化空摘要失败");
        assert!(value["last_message_preview"].is_null());
    }

    #[test]
    fn chat_message_and_source_serialize_snake_case_with_parsed_sources() {
        let message = sample_message();
        let value = serde_json::to_value(&message).expect("序列化消息失败");
        assert_exact_keys(
            &value,
            &[
                "id",
                "conversation_id",
                "role",
                "mode",
                "content",
                "status",
                "provider_id",
                "model",
                "retrieval_status",
                "sources",
                "error_code",
                "error_message",
                "created_at",
                "updated_at",
                "actions",
                "mentions",
            ],
        );
        assert!(
            !value.as_object().unwrap().contains_key("sources_json"),
            "输出不应暴露 sources_json 原始字段"
        );
        assert_eq!(value["sources"][0]["index"], json!(1));
        assert!(value["sources"][0]["stale"] == json!(false));
        assert_eq!(value["error_code"], Value::Null);
        assert_eq!(value["actions"], json!([]));

        let source_value = serde_json::to_value(sample_source()).expect("序列化来源失败");
        assert_exact_keys(
            &source_value,
            &[
                "index",
                "chunk_id",
                "note_id",
                "knowledge_point_id",
                "course_id",
                "heading",
                "label",
                "snippet",
                "stale",
            ],
        );
        assert_eq!(source_value["chunk_id"], json!("chunk-1"));
        assert_eq!(source_value["note_id"], json!("note-1"));
        assert_eq!(source_value["knowledge_point_id"], json!("kp-1"));
        assert_eq!(source_value["course_id"], json!("course-1"));

        assert_eq!(
            serde_json::from_value::<ChatMessage>(value).expect("反序列化消息失败"),
            message
        );

        let mut no_sources = sample_message();
        no_sources.sources = None;
        let value = serde_json::to_value(&no_sources).expect("序列化无来源消息失败");
        assert!(value["sources"].is_null());

        let mut with_mention = sample_message();
        with_mention.mentions = vec![sample_mention()];
        let value = serde_json::to_value(&with_mention).expect("序列化含提及消息失败");
        assert_exact_keys(
            &value["mentions"][0],
            &[
                "id",
                "message_id",
                "note_id",
                "note_title",
                "role",
                "start_offset",
                "end_offset",
                "note_status",
            ],
        );
        assert_eq!(value["mentions"][0]["start_offset"], json!(0));
        assert_eq!(value["mentions"][0]["end_offset"], json!(5));
        assert_eq!(value["mentions"][0]["note_status"], json!("available"));
        assert_eq!(
            serde_json::from_value::<ChatMessage>(value).expect("反序列化含提及消息失败"),
            with_mention
        );
    }

    #[test]
    fn chat_action_maps_json_columns_to_value_fields() {
        let action = sample_action();
        let value = serde_json::to_value(&action).expect("序列化动作失败");
        assert_exact_keys(
            &value,
            &[
                "id",
                "conversation_id",
                "message_id",
                "action_type",
                "title",
                "input",
                "preview",
                "status",
                "result",
                "undo",
                "error_message",
                "created_at",
                "updated_at",
                "decided_at",
            ],
        );
        for key in ["input_json", "preview_json", "result_json", "undo_json"] {
            assert!(
                !value.as_object().unwrap().contains_key(key),
                "输出不应暴露原始列：{key}"
            );
        }
        assert_eq!(value["input"]["note_id"], json!("note-1"));
        assert_eq!(value["preview"]["before"]["title"], json!("链表笔记"));
        assert!(value["result"].is_null());
        assert!(value["undo"].is_null());
        assert!(value["decided_at"].is_null());
        assert_eq!(
            serde_json::from_value::<ChatAction>(value).expect("反序列化动作失败"),
            action
        );

        let mut applied = sample_action();
        applied.status = "applied".to_string();
        applied.result = json!({ "note_id": "note-1" });
        applied.undo = json!({ "title": "链表笔记", "content": "旧内容" });
        applied.decided_at = Some("2026-12-20T10:01:00Z".to_string());
        let value = serde_json::to_value(&applied).expect("序列化已应用动作失败");
        assert_eq!(value["result"]["note_id"], json!("note-1"));
        assert_eq!(value["undo"]["content"], json!("旧内容"));
        assert_eq!(value["decided_at"], json!("2026-12-20T10:01:00Z"));
    }

    #[test]
    fn conversation_detail_contains_conversation_messages_and_actions() {
        let mut message = sample_message();
        message.actions = vec![sample_action()];
        let detail = ChatConversationDetail {
            conversation: sample_conversation(),
            messages: vec![message],
            actions: vec![sample_action()],
        };
        let value = serde_json::to_value(&detail).expect("序列化会话详情失败");
        assert_exact_keys(&value, &["conversation", "messages", "actions"]);
        assert_eq!(value["conversation"]["id"], json!("conv-1"));
        assert_eq!(value["messages"][0]["id"], json!("msg-assistant"));
        assert_eq!(value["messages"][0]["actions"][0]["id"], json!("action-1"));
        assert_eq!(value["actions"][0]["id"], json!("action-1"));
        assert_eq!(
            serde_json::from_value::<ChatConversationDetail>(value)
                .expect("反序列化会话详情失败"),
            detail
        );
    }

    #[test]
    fn chat_run_options_use_camel_case_with_defaults_and_reject_unknown() {
        let options: ChatRunOptions =
            serde_json::from_value(json!({})).expect("缺省选项应可反序列化");
        assert_eq!(options, ChatRunOptions::default());
        assert_eq!(options.mode, "qa");
        assert!(options.use_retrieval);
        assert!(options.provider_id.is_none());
        assert!(options.top_k.is_none());
        assert!(options.context.is_none());
        assert!(options.mentions.is_empty());

        let options: ChatRunOptions = serde_json::from_value(json!({
            "mode": "agent",
            "providerId": "p-ollama",
            "useRetrieval": false,
            "topK": 4,
            "context": { "knowledgePointId": "kp-1" },
            "mentions": [
                { "noteId": "n1", "title": "链表笔记", "startOffset": 0, "endOffset": 5 }
            ]
        }))
        .expect("完整 camelCase 选项应可反序列化");
        assert_eq!(options.mode, "agent");
        assert_eq!(options.provider_id.as_deref(), Some("p-ollama"));
        assert!(!options.use_retrieval);
        assert_eq!(options.top_k, Some(4));
        assert_eq!(
            options.context,
            Some(ChatRunContext {
                knowledge_point_id: Some("kp-1".to_string()),
            })
        );
        assert_eq!(
            options.mentions,
            vec![ChatMentionInput {
                note_id: "n1".to_string(),
                title: "链表笔记".to_string(),
                start_offset: 0,
                end_offset: 5,
            }]
        );
        assert!(
            serde_json::from_value::<ChatRunOptions>(json!({
                "mentions": [
                    { "note_id": "n1", "title": "链表笔记", "startOffset": 0, "endOffset": 5 }
                ]
            }))
            .is_err(),
            "mentions 入参字段必须为 camelCase"
        );
        assert!(
            serde_json::from_value::<ChatRunOptions>(json!({
                "mentions": [
                    {
                        "noteId": "n1",
                        "title": "链表笔记",
                        "startOffset": 0,
                        "endOffset": 5,
                        "role": "target"
                    }
                ]
            }))
            .is_err(),
            "mentions 不应接受前端传入 role 或未知字段"
        );

        let context: ChatRunContext =
            serde_json::from_value(json!({})).expect("缺省焦点上下文应可反序列化");
        assert_eq!(context, ChatRunContext::default());
        assert!(context.knowledge_point_id.is_none());

        assert!(
            serde_json::from_value::<ChatRunOptions>(json!({ "use_retrieval": true })).is_err(),
            "snake_case 选项键应被拒绝（入参为 camelCase）"
        );
        assert!(
            serde_json::from_value::<ChatRunOptions>(json!({ "unknownOption": 1 })).is_err(),
            "未知选项字段应被拒绝"
        );
        assert!(
            serde_json::from_value::<ChatRunOptions>(json!({
                "context": { "knowledge_point_id": "kp-1" }
            }))
            .is_err(),
            "context 未知字段应被拒绝"
        );

        // 序列化形式同样保持 camelCase，便于测试与调试
        let value = serde_json::to_value(&options).expect("序列化选项失败");
        assert_exact_keys(
            &value,
            &[
                "mode",
                "providerId",
                "useRetrieval",
                "topK",
                "context",
                "mentions",
            ],
        );
        assert_eq!(value["context"]["knowledgePointId"], json!("kp-1"));
        assert_eq!(value["mentions"][0]["noteId"], json!("n1"));
        assert_eq!(value["mentions"][0]["startOffset"], json!(0));
        assert_eq!(value["mentions"][0]["endOffset"], json!(5));
    }

    #[test]
    fn chat_run_start_result_and_events_use_snake_case_payloads() {
        let start = ChatRunStartResult {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            user_message_id: "msg-user".to_string(),
            assistant_message_id: "msg-assistant".to_string(),
        };
        let value = serde_json::to_value(&start).expect("序列化启动结果失败");
        assert_exact_keys(
            &value,
            &[
                "run_id",
                "conversation_id",
                "user_message_id",
                "assistant_message_id",
            ],
        );

        let started = ChatRunStartedEvent {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            user_message_id: "msg-user".to_string(),
            assistant_message_id: "msg-assistant".to_string(),
            mode: "qa".to_string(),
            provider_id: "p-ollama".to_string(),
            provider_label: "本地 Ollama".to_string(),
            model: "qwen2.5:7b".to_string(),
            retrieval_status: "ok".to_string(),
            sources: vec![sample_source()],
        };
        let value = serde_json::to_value(&started).expect("序列化 run-started 失败");
        assert_exact_keys(
            &value,
            &[
                "run_id",
                "conversation_id",
                "user_message_id",
                "assistant_message_id",
                "mode",
                "provider_id",
                "provider_label",
                "model",
                "retrieval_status",
                "sources",
            ],
        );
        assert_eq!(value["sources"][0]["chunk_id"], json!("chunk-1"));

        let delta = ChatDeltaEvent {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-assistant".to_string(),
            delta: "增量".to_string(),
        };
        let value = serde_json::to_value(&delta).expect("序列化 delta 失败");
        assert_exact_keys(&value, &["run_id", "conversation_id", "message_id", "delta"]);
        assert_eq!(value["message_id"], json!("msg-assistant"));

        let step = ChatStepEvent {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-assistant".to_string(),
            step_index: 2,
            kind: "proposal".to_string(),
            name: "propose_update_note".to_string(),
            status: "done".to_string(),
            summary: "生成待确认操作：改写笔记".to_string(),
            action_id: Some("action-1".to_string()),
        };
        let value = serde_json::to_value(&step).expect("序列化 step 失败");
        assert_exact_keys(
            &value,
            &[
                "run_id",
                "conversation_id",
                "message_id",
                "step_index",
                "kind",
                "name",
                "status",
                "summary",
                "action_id",
            ],
        );
        assert_eq!(value["step_index"], json!(2));
        assert_eq!(value["action_id"], json!("action-1"));

        let mut non_proposal_step = step.clone();
        non_proposal_step.action_id = None;
        let value = serde_json::to_value(&non_proposal_step).expect("序列化 step 失败");
        assert!(value["action_id"].is_null());

        let finished = ChatRunFinishedEvent {
            run_id: "run-1".to_string(),
            conversation_id: "conv-1".to_string(),
            message_id: "msg-assistant".to_string(),
            status: "complete".to_string(),
            error_code: None,
            error_message: None,
            action_ids: vec!["action-1".to_string()],
            finished_at: "2026-12-20T10:00:05Z".to_string(),
        };
        let value = serde_json::to_value(&finished).expect("序列化 run-finished 失败");
        assert_exact_keys(
            &value,
            &[
                "run_id",
                "conversation_id",
                "message_id",
                "status",
                "error_code",
                "error_message",
                "action_ids",
                "finished_at",
            ],
        );
        assert!(value["error_code"].is_null());
        assert!(value["error_message"].is_null());
        assert_eq!(value["action_ids"], json!(["action-1"]));

        let failed = ChatRunFinishedEvent {
            status: "error".to_string(),
            error_code: Some("CHAT_TIMEOUT".to_string()),
            error_message: Some("CHAT_TIMEOUT: 模型响应超时，请稍后重试".to_string()),
            action_ids: Vec::new(),
            ..finished
        };
        let value = serde_json::to_value(&failed).expect("序列化失败结束事件失败");
        assert_eq!(value["status"], json!("error"));
        assert_eq!(value["error_code"], json!("CHAT_TIMEOUT"));
        assert_eq!(value["action_ids"], json!([]));
    }
}
