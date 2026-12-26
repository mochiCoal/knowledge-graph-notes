//! 学习助手运行编排与事件（A5 / §3.2 / D10 / D13）。
//!
//! `start_chat_run` 在同步阶段完成输入校验、闸门校验、会话懒创建与
//! user / assistant 占位消息的短事务写入；后台 worker 使用独立数据库连接
//! 完成检索、提示词组装、流式请求、终态落库与 `chat://*` 事件发送。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::assistant::actions::{self, ProposalOutcome};
use crate::assistant::gate::{ResolvedChatProvider, ToolCallingMode, resolve_chat_provider};
use crate::assistant::mentions::{ResolvedMention, validate_and_resolve_mentions};
use crate::assistant::prompt::{
    HistoryMessage, PromptMessage, PromptToolCall, PromptToolFunction, QA_MENTION_SCOPE_NOTE,
    QA_USER_INPUT_MAX_CHARS, QaContext, RETRIEVAL_STATUS_OK,
    build_agent_json_system_prompt_for_input_with_mentions,
    build_agent_system_prompt_for_input_with_mentions, build_agent_messages,
    build_qa_context_with_top_k, build_qa_messages, truncate_chars,
};
use crate::assistant::tools::{
    ToolContext, ToolRegistry, ToolTier, serialize_error_json,
};
use crate::assistant::transport::{
    ChatStreamStatus, ChatToolCall, ChatTransport, ChatTransportError, ChatTransportRequest,
};
use crate::db;
use crate::models::assistant::{
    ChatDeltaEvent, ChatRunFinishedEvent, ChatRunOptions, ChatRunStartResult,
    ChatRunStartedEvent, ChatStepEvent,
};
use crate::models::rag::{BackendSettings, RetrievalFilters};
use crate::rag::credentials::CredentialStore;
use crate::rag::embedding::EmbeddingEngineRegistry;
use crate::rag::settings::get_backend_settings;

pub const CHAT_RUN_STARTED_EVENT: &str = "chat://run-started";
pub const CHAT_DELTA_EVENT: &str = "chat://delta";
pub const CHAT_STEP_EVENT: &str = "chat://step";
pub const CHAT_RUN_FINISHED_EVENT: &str = "chat://run-finished";

pub const CHAT_RUN_ACTIVE: &str = "CHAT_RUN_ACTIVE: 当前会话已有运行中的回答";
pub const CHAT_RUN_NOT_FOUND: &str = "CHAT_RUN_NOT_FOUND: 运行不存在或已结束";

const STATUS_COMPLETE: &str = "complete";
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_ERROR: &str = "error";

const MAX_CHAT_TOP_K: i64 = 20;
const AGENT_MAX_STEPS: usize = 8;
const AGENT_JSON_PARSE_RETRY_LIMIT: usize = 1;
const MAX_STEP_SUMMARY_CHARS: usize = 120;
const MAX_STEP_NAME_CHARS: usize = 80;
const AGENT_JSON_INVALID_DECISION_MESSAGE: &str =
    "TOOL_CALLING_UNSUPPORTED: 模型返回的 JSON 工具决策无法解析且重试后仍无效，请重试或切换支持工具调用的模型";

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn format_timestamp(time: chrono::DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn now_timestamp() -> String {
    format_timestamp(Utc::now())
}

/// 会话默认标题：去空白后取首行前 30 字（§4.2）。
fn default_conversation_title(content: &str) -> String {
    let trimmed = content.trim();
    let first_line = trimmed.lines().next().unwrap_or("").trim();
    let title: String = first_line.chars().take(30).collect();
    if title.is_empty() {
        "新对话".to_string()
    } else {
        title
    }
}

/// 新建会话标题：有明确目标 / 提及按 D16 生成，否则沿用首行前 30 字。
fn conversation_title_with_mentions(
    content: &str,
    mode: &str,
    mentions: &[ResolvedMention],
) -> String {
    if mode == "agent" {
        if let Some(target) = mentions.iter().find(|mention| mention.role == "target") {
            return truncate_chars(&format!("整理：{}", target.note_title), 30);
        }
    } else if mode == "qa" {
        if let Some(first) = mentions.first() {
            return truncate_chars(&format!("问答：{}", first.note_title), 30);
        }
    }
    default_conversation_title(content)
}

fn validate_content(content: &str) -> Result<String, String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(validation_error("消息内容不能为空"));
    }
    if trimmed.chars().count() > QA_USER_INPUT_MAX_CHARS {
        return Err(validation_error(format!(
            "消息内容不能超过 {QA_USER_INPUT_MAX_CHARS} 字"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_options(options: &ChatRunOptions) -> Result<(), String> {
    if !matches!(options.mode.as_str(), "qa" | "agent") {
        return Err(validation_error(format!(
            "mode 只能是 qa 或 agent：{}",
            options.mode
        )));
    }
    if let Some(top_k) = options.top_k
        && !(1..=MAX_CHAT_TOP_K).contains(&top_k)
    {
        return Err(validation_error(format!(
            "top_k 必须在 1 到 {MAX_CHAT_TOP_K} 之间"
        )));
    }
    Ok(())
}

fn parse_error_code(message: &str) -> String {
    if let Some((code, _)) = message.split_once(':') {
        let code = code.trim();
        if !code.is_empty()
            && code
                .chars()
                .all(|ch| ch.is_ascii_uppercase() || ch == '_' || ch.is_ascii_digit())
        {
            return code.to_string();
        }
    }
    "CHAT_UNAVAILABLE".to_string()
}

/// `chat://*` 事件接收端（生产使用 [`TauriAssistantEventSink`]，测试使用记录实现）。
pub trait AssistantEventSink: Send + Sync {
    fn emit_run_started(&self, event: &ChatRunStartedEvent);
    fn emit_delta(&self, event: &ChatDeltaEvent);
    fn emit_step(&self, event: &ChatStepEvent);
    fn emit_run_finished(&self, event: &ChatRunFinishedEvent);
}

pub struct NoopAssistantEventSink;

impl AssistantEventSink for NoopAssistantEventSink {
    fn emit_run_started(&self, _event: &ChatRunStartedEvent) {}
    fn emit_delta(&self, _event: &ChatDeltaEvent) {}
    fn emit_step(&self, _event: &ChatStepEvent) {}
    fn emit_run_finished(&self, _event: &ChatRunFinishedEvent) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedAssistantEvent {
    RunStarted(ChatRunStartedEvent),
    Delta(ChatDeltaEvent),
    Step(ChatStepEvent),
    RunFinished(ChatRunFinishedEvent),
}

#[derive(Default)]
pub struct RecordingAssistantEventSink {
    events: Mutex<Vec<RecordedAssistantEvent>>,
}

impl RecordingAssistantEventSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> Vec<RecordedAssistantEvent> {
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn started_events(&self) -> Vec<ChatRunStartedEvent> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                RecordedAssistantEvent::RunStarted(event) => Some(event),
                _ => None,
            })
            .collect()
    }

    pub fn delta_events(&self) -> Vec<ChatDeltaEvent> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                RecordedAssistantEvent::Delta(event) => Some(event),
                _ => None,
            })
            .collect()
    }

    pub fn step_events(&self) -> Vec<ChatStepEvent> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                RecordedAssistantEvent::Step(event) => Some(event),
                _ => None,
            })
            .collect()
    }

    pub fn finished_events(&self) -> Vec<ChatRunFinishedEvent> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                RecordedAssistantEvent::RunFinished(event) => Some(event),
                _ => None,
            })
            .collect()
    }
}

impl AssistantEventSink for RecordingAssistantEventSink {
    fn emit_run_started(&self, event: &ChatRunStartedEvent) {
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(RecordedAssistantEvent::RunStarted(event.clone()));
    }

    fn emit_delta(&self, event: &ChatDeltaEvent) {
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(RecordedAssistantEvent::Delta(event.clone()));
    }

    fn emit_step(&self, event: &ChatStepEvent) {
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(RecordedAssistantEvent::Step(event.clone()));
    }

    fn emit_run_finished(&self, event: &ChatRunFinishedEvent) {
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(RecordedAssistantEvent::RunFinished(event.clone()));
    }
}

pub struct TauriAssistantEventSink {
    app: AppHandle,
}

impl TauriAssistantEventSink {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl AssistantEventSink for TauriAssistantEventSink {
    fn emit_run_started(&self, event: &ChatRunStartedEvent) {
        let _ = self.app.emit(CHAT_RUN_STARTED_EVENT, event);
    }

    fn emit_delta(&self, event: &ChatDeltaEvent) {
        let _ = self.app.emit(CHAT_DELTA_EVENT, event);
    }

    fn emit_step(&self, event: &ChatStepEvent) {
        let _ = self.app.emit(CHAT_STEP_EVENT, event);
    }

    fn emit_run_finished(&self, event: &ChatRunFinishedEvent) {
        let _ = self.app.emit(CHAT_RUN_FINISHED_EVENT, event);
    }
}

struct ActiveRun {
    cancel: Arc<AtomicBool>,
    conversation_id: String,
}

#[derive(Default)]
struct RunRegistryState {
    runs: HashMap<String, ActiveRun>,
    conversations: HashMap<String, String>,
}

#[derive(Default)]
struct RunRegistry {
    state: Mutex<RunRegistryState>,
}

impl RunRegistry {
    fn new() -> Self {
        Self::default()
    }

    fn reserve(
        &self,
        conversation_id: &str,
        run_id: &str,
        cancel: Arc<AtomicBool>,
    ) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.conversations.contains_key(conversation_id) {
            return Err(CHAT_RUN_ACTIVE.to_string());
        }
        state.runs.insert(
            run_id.to_string(),
            ActiveRun {
                cancel,
                conversation_id: conversation_id.to_string(),
            },
        );
        state
            .conversations
            .insert(conversation_id.to_string(), run_id.to_string());
        Ok(())
    }

    fn release(&self, run_id: &str) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(active) = state.runs.remove(run_id)
            && state
                .conversations
                .get(&active.conversation_id)
                .map(String::as_str)
                == Some(run_id)
        {
            state.conversations.remove(&active.conversation_id);
        }
    }

    fn cancel(&self, run_id: &str) -> Result<(), String> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match state.runs.get(run_id) {
            Some(active) => {
                active.cancel.store(true, Ordering::SeqCst);
                Ok(())
            }
            None => Err(CHAT_RUN_NOT_FOUND.to_string()),
        }
    }

    fn is_conversation_active(&self, conversation_id: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .conversations
            .contains_key(conversation_id)
    }
}

struct RunGuard {
    registry: Arc<RunRegistry>,
    run_id: String,
    released: bool,
}

impl RunGuard {
    fn new(registry: Arc<RunRegistry>, run_id: String) -> Self {
        Self {
            registry,
            run_id,
            released: false,
        }
    }

    fn release(&mut self) {
        if !self.released {
            self.registry.release(&self.run_id);
            self.released = true;
        }
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// 学习助手服务：由 `lib.rs` setup 构造并 `manage`，克隆成本低（内部共享状态）。
#[derive(Clone)]
pub struct AssistantService {
    db_path: PathBuf,
    registry: Arc<EmbeddingEngineRegistry>,
    credentials: Arc<dyn CredentialStore>,
    transport: Arc<dyn ChatTransport>,
    events: Arc<dyn AssistantEventSink>,
    runs: Arc<RunRegistry>,
}

impl AssistantService {
    pub fn new(
        db_path: PathBuf,
        registry: Arc<EmbeddingEngineRegistry>,
        credentials: Arc<dyn CredentialStore>,
        transport: Arc<dyn ChatTransport>,
        events: Arc<dyn AssistantEventSink>,
    ) -> Self {
        Self {
            db_path,
            registry,
            credentials,
            transport,
            events,
            runs: Arc::new(RunRegistry::new()),
        }
    }

    pub fn ensure_conversation_idle(&self, conversation_id: &str) -> Result<(), String> {
        let id = conversation_id.trim();
        if !id.is_empty() && self.runs.is_conversation_active(id) {
            Err(CHAT_RUN_ACTIVE.to_string())
        } else {
            Ok(())
        }
    }

    /// 删除会话（A6 `delete_chat_conversation` 的核心入口）；运行中拒绝删除。
    pub fn delete_chat_conversation(&self, conversation_id: &str) -> Result<(), String> {
        let id = conversation_id.trim();
        if id.is_empty() {
            return Err(validation_error("conversationId 不能为空"));
        }
        let state = self
            .runs
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.conversations.contains_key(id) {
            return Err(CHAT_RUN_ACTIVE.to_string());
        }
        let conn = db::open_connection(&self.db_path)?;
        let affected = conn
            .execute(
                "DELETE FROM chat_conversations WHERE id = ?1",
                params![id],
            )
            .map_err(|error| format!("删除会话失败：{error}"))?;
        if affected == 0 {
            return Err(validation_error(format!("会话不存在：{id}")));
        }
        Ok(())
    }

    pub fn cancel_chat_run(&self, run_id: &str) -> Result<(), String> {
        let id = run_id.trim();
        if id.is_empty() {
            return Err(CHAT_RUN_NOT_FOUND.to_string());
        }
        self.runs.cancel(id)
    }

    /// 同步完成校验、闸门、会话懒创建与占位消息写入，随后启动后台 worker。
    pub fn start_chat_run(
        &self,
        conversation_id: Option<&str>,
        content: &str,
        options: &ChatRunOptions,
    ) -> Result<ChatRunStartResult, String> {
        let content = validate_content(content)?;
        validate_options(options)?;

        let mut conn = db::open_connection(&self.db_path)?;
        let resolved_mentions =
            validate_and_resolve_mentions(&conn, &content, &options.mode, &options.mentions)?;
        let resolved = resolve_chat_provider(
            &conn,
            self.credentials.as_ref(),
            options.provider_id.as_deref(),
            &options.mode,
        )?;
        let model = resolved.model.trim().to_string();
        if model.is_empty() {
            return Err(validation_error("model 不能为空"));
        }

        let existing_conversation_id = match conversation_id {
            Some(raw) => {
                let id = raw.trim();
                if id.is_empty() {
                    return Err(validation_error("conversationId 不能为空"));
                }
                let exists: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM chat_conversations WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| format!("查询会话失败：{error}"))?;
                if exists.is_none() {
                    return Err(validation_error(format!("会话不存在：{id}")));
                }
                Some(id.to_string())
            }
            None => None,
        };

        let run_id = Uuid::new_v4().to_string();
        let conversation_id = existing_conversation_id
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let user_message_id = Uuid::new_v4().to_string();
        let assistant_message_id = Uuid::new_v4().to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        self.runs
            .reserve(&conversation_id, &run_id, Arc::clone(&cancel))?;

        let persisted = persist_run_start(
            &mut conn,
            existing_conversation_id.as_deref(),
            &conversation_id,
            &user_message_id,
            &assistant_message_id,
            &content,
            &resolved_mentions,
            options,
            &resolved,
            &model,
        );
        if let Err(error) = persisted {
            self.runs.release(&run_id);
            return Err(error);
        }

        let start_result = ChatRunStartResult {
            run_id: run_id.clone(),
            conversation_id: conversation_id.clone(),
            user_message_id: user_message_id.clone(),
            assistant_message_id: assistant_message_id.clone(),
        };
        let spawn_provider_id = resolved.provider_id.clone();
        let spawn_model = model.clone();

        let worker_context = WorkerContext {
            db_path: self.db_path.clone(),
            registry: Arc::clone(&self.registry),
            credentials: Arc::clone(&self.credentials),
            transport: Arc::clone(&self.transport),
            events: Arc::clone(&self.events),
            runs: Arc::clone(&self.runs),
            run_id: run_id.clone(),
            conversation_id: conversation_id.clone(),
            user_message_id: user_message_id.clone(),
            assistant_message_id: assistant_message_id.clone(),
            content,
            options: options.clone(),
            mentions: resolved_mentions,
            provider: resolved,
            model,
            cancel,
        };

        let spawn_result = thread::Builder::new()
            .name(format!("chat-run-{run_id}"))
            .spawn(move || run_chat_worker(worker_context));
        if let Err(error) = spawn_result {
            self.runs.release(&run_id);
            let finished_at = now_timestamp();
            let message = format!("CHAT_UNAVAILABLE: 无法启动回答线程：{error}");
            if let Ok(mut conn) = db::open_connection(&self.db_path) {
                let _ = update_assistant_terminal(
                    &mut conn,
                    &assistant_message_id,
                    &conversation_id,
                    "",
                    STATUS_ERROR,
                    None,
                    None,
                    &spawn_provider_id,
                    &spawn_model,
                    Some("CHAT_UNAVAILABLE"),
                    Some(&message),
                    &finished_at,
                );
            }
            self.events.emit_run_finished(&ChatRunFinishedEvent {
                run_id,
                conversation_id,
                message_id: assistant_message_id,
                status: STATUS_ERROR.to_string(),
                error_code: Some("CHAT_UNAVAILABLE".to_string()),
                error_message: Some(message.clone()),
                action_ids: Vec::new(),
                finished_at,
            });
            return Err(message);
        }

        Ok(start_result)
    }
}

#[derive(Default)]
struct TerminalOutcome {
    status: &'static str,
    content: String,
    error_code: Option<String>,
    error_message: Option<String>,
}

impl TerminalOutcome {
    fn complete(content: String) -> Self {
        Self {
            status: STATUS_COMPLETE,
            content,
            error_code: None,
            error_message: None,
        }
    }

    fn cancelled(content: String) -> Self {
        Self {
            status: STATUS_CANCELLED,
            content,
            error_code: None,
            error_message: None,
        }
    }

    fn from_transport_error(content: String, error: ChatTransportError) -> Self {
        Self {
            status: STATUS_ERROR,
            content,
            error_code: Some(error.code().to_string()),
            error_message: Some(error.formatted()),
        }
    }

    fn from_error_message(content: String, message: String) -> Self {
        let code = parse_error_code(&message);
        Self {
            status: STATUS_ERROR,
            content,
            error_code: Some(code),
            error_message: Some(message),
        }
    }
}

struct WorkerContext {
    db_path: PathBuf,
    registry: Arc<EmbeddingEngineRegistry>,
    credentials: Arc<dyn CredentialStore>,
    transport: Arc<dyn ChatTransport>,
    events: Arc<dyn AssistantEventSink>,
    runs: Arc<RunRegistry>,
    run_id: String,
    conversation_id: String,
    user_message_id: String,
    assistant_message_id: String,
    content: String,
    options: ChatRunOptions,
    mentions: Vec<ResolvedMention>,
    provider: ResolvedChatProvider,
    model: String,
    cancel: Arc<AtomicBool>,
}

fn load_history(
    conn: &Connection,
    conversation_id: &str,
    user_message_id: &str,
    assistant_message_id: &str,
) -> Result<Vec<HistoryMessage>, String> {
    let mut statement = conn
        .prepare(
            "SELECT role, content, status
             FROM chat_messages
             WHERE conversation_id = ?1
               AND id NOT IN (?2, ?3)
             ORDER BY created_at ASC, rowid ASC",
        )
        .map_err(|error| format!("读取对话历史失败：{error}"))?;
    let rows = statement
        .query_map(
            params![conversation_id, user_message_id, assistant_message_id],
            |row| {
                Ok(HistoryMessage::new(
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .map_err(|error| format!("读取对话历史失败：{error}"))?;
    let mut history = Vec::new();
    for row in rows {
        history.push(row.map_err(|error| format!("读取对话历史失败：{error}"))?);
    }
    Ok(history)
}

fn run_chat_worker(context: WorkerContext) {
    let mut guard = RunGuard::new(Arc::clone(&context.runs), context.run_id.clone());
    let mut conn = match db::open_connection(&context.db_path) {
        Ok(conn) => conn,
        Err(error) => {
            let finished_at = now_timestamp();
            let message = format!("CHAT_UNAVAILABLE: 无法打开数据库连接：{error}");
            guard.release();
            context.events.emit_run_finished(&ChatRunFinishedEvent {
                run_id: context.run_id,
                conversation_id: context.conversation_id,
                message_id: context.assistant_message_id,
                status: STATUS_ERROR.to_string(),
                error_code: Some("CHAT_UNAVAILABLE".to_string()),
                error_message: Some(message),
                action_ids: Vec::new(),
                finished_at,
            });
            return;
        }
    };

    let history = load_history(
        &conn,
        &context.conversation_id,
        &context.user_message_id,
        &context.assistant_message_id,
    )
    .unwrap_or_default();

    let is_agent = context.options.mode == "agent";
    let qa_mention_note_ids: Vec<String> = if is_agent {
        Vec::new()
    } else {
        let mut seen: HashSet<String> = HashSet::new();
        context
            .mentions
            .iter()
            .filter_map(|mention| {
                if seen.insert(mention.note_id.clone()) {
                    Some(mention.note_id.clone())
                } else {
                    None
                }
            })
            .collect()
    };
    let qa_context = if is_agent {
        QaContext::skipped()
    } else if context.options.use_retrieval {
        let filters = if qa_mention_note_ids.is_empty() {
            None
        } else {
            Some(RetrievalFilters {
                note_ids: qa_mention_note_ids.clone(),
                ..RetrievalFilters::default()
            })
        };
        let mut qa_context = build_qa_context_with_top_k(
            &conn,
            &context.registry,
            &context.content,
            filters.as_ref(),
            context.options.top_k,
        );
        if !qa_mention_note_ids.is_empty() && qa_context.retrieval_status == RETRIEVAL_STATUS_OK {
            qa_context.system_prompt.push_str("\n\n");
            qa_context.system_prompt.push_str(QA_MENTION_SCOPE_NOTE);
        }
        qa_context
    } else {
        QaContext::skipped()
    };

    let messages = if is_agent {
        let focus_point_id = context
            .options
            .context
            .as_ref()
            .and_then(|run_context| run_context.knowledge_point_id.as_deref());
        let system_prompt = if context.provider.tool_calling == ToolCallingMode::Json {
            let tool_schemas = ToolRegistry::new().schemas();
            build_agent_json_system_prompt_for_input_with_mentions(
                &conn,
                focus_point_id,
                &context.content,
                &context.mentions,
                &tool_schemas,
            )
        } else {
            build_agent_system_prompt_for_input_with_mentions(
                &conn,
                focus_point_id,
                &context.content,
                &context.mentions,
            )
        };
        build_agent_messages(&context.content, &history, &system_prompt)
    } else {
        build_qa_messages(&context.content, &history, &qa_context)
    };
    let started_event = ChatRunStartedEvent {
        run_id: context.run_id.clone(),
        conversation_id: context.conversation_id.clone(),
        user_message_id: context.user_message_id.clone(),
        assistant_message_id: context.assistant_message_id.clone(),
        mode: context.options.mode.clone(),
        provider_id: context.provider.provider_id.clone(),
        provider_label: context.provider.provider_label.clone(),
        model: context.model.clone(),
        retrieval_status: qa_context.retrieval_status.clone(),
        sources: qa_context.sources.clone(),
    };
    context.events.emit_run_started(&started_event);

    let (outcome, action_ids) = if context.cancel.load(Ordering::SeqCst) {
        (TerminalOutcome::cancelled(String::new()), Vec::new())
    } else if is_agent {
        let result = if context.provider.tool_calling == ToolCallingMode::Json {
            execute_agent_json_loop(&context, &conn, messages)
        } else {
            execute_agent_loop(&context, &conn, messages)
        };
        (result.outcome, result.action_ids)
    } else {
        (execute_chat_stream(&context, messages), Vec::new())
    };

    let finished_at = now_timestamp();
    let sources_json = serde_json::to_string(&qa_context.sources).unwrap_or_else(|_| "[]".to_string());
    let persist_result = update_assistant_terminal(
        &mut conn,
        &context.assistant_message_id,
        &context.conversation_id,
        &outcome.content,
        outcome.status,
        Some(&qa_context.retrieval_status),
        Some(&sources_json),
        &context.provider.provider_id,
        &context.model,
        outcome.error_code.as_deref(),
        outcome.error_message.as_deref(),
        &finished_at,
    );

    let (status, error_code, error_message) = if persist_result.is_ok() {
        (outcome.status, outcome.error_code, outcome.error_message)
    } else {
        (
            STATUS_ERROR,
            Some("CHAT_UNAVAILABLE".to_string()),
            Some("CHAT_UNAVAILABLE: 保存回答失败".to_string()),
        )
    };

    // 先释放会话占用再广播终态事件，保证前端在收到 run-finished 后可立即重试。
    guard.release();
    context.events.emit_run_finished(&ChatRunFinishedEvent {
        run_id: context.run_id,
        conversation_id: context.conversation_id,
        message_id: context.assistant_message_id,
        status: status.to_string(),
        error_code,
        error_message,
        action_ids,
        finished_at,
    });
}

fn execute_chat_stream(
    context: &WorkerContext,
    messages: Vec<crate::assistant::prompt::PromptMessage>,
) -> TerminalOutcome {
    let request = match ChatTransportRequest::from_resolved_provider(
        &context.provider,
        context.credentials.as_ref(),
        messages,
        None,
        Arc::clone(&context.cancel),
    ) {
        Ok(request) => request,
        Err(error) => return TerminalOutcome::from_error_message(String::new(), error),
    };

    let mut stream = match context.transport.stream_chat(&request) {
        Ok(stream) => stream,
        Err(error) => return TerminalOutcome::from_transport_error(String::new(), error),
    };

    let mut generated = String::new();
    let mut stream_error: Option<ChatTransportError> = None;
    loop {
        match stream.next_delta() {
            Ok(Some(delta)) => {
                if delta.is_empty() {
                    continue;
                }
                generated.push_str(&delta);
                context.events.emit_delta(&ChatDeltaEvent {
                    run_id: context.run_id.clone(),
                    conversation_id: context.conversation_id.clone(),
                    message_id: context.assistant_message_id.clone(),
                    delta,
                });
            }
            Ok(None) => break,
            Err(error) => {
                stream_error = Some(error);
                break;
            }
        }
    }

    if let Some(error) = stream_error {
        return TerminalOutcome::from_transport_error(generated, error);
    }

    match stream.finish() {
        Ok(outcome) => match outcome.status {
            ChatStreamStatus::Completed => TerminalOutcome::complete(generated),
            ChatStreamStatus::Cancelled => TerminalOutcome::cancelled(generated),
        },
        Err(error) => TerminalOutcome::from_transport_error(generated, error),
    }
}

struct AgentRunResult {
    outcome: TerminalOutcome,
    action_ids: Vec<String>,
}

struct PreparedToolCall {
    call: ChatToolCall,
    call_id: String,
    signature: String,
}

fn sanitize_step_text(text: &str, max_chars: usize) -> String {
    let mut cleaned = String::new();
    let mut last_space = false;
    for ch in text.chars() {
        let ch = if ch.is_control() || ch.is_whitespace() {
            ' '
        } else {
            ch
        };
        if ch == ' ' {
            if cleaned.is_empty() || last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        cleaned.push(ch);
    }
    truncate_chars(cleaned.trim(), max_chars)
}

fn replay_tool_arguments(raw: &str) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(_)) => raw.to_string(),
        _ => "{}".to_string(),
    }
}

fn loop_call_signature(name: &str, raw_arguments: &str) -> String {
    let replay = replay_tool_arguments(raw_arguments);
    let canonical = serde_json::from_str::<Value>(&replay)
        .map(|value| actions::canonical_json(&value))
        .unwrap_or(replay);
    format!("{}\u{1f}{}", name.trim(), canonical)
}

fn detect_tool_error_code(content: &str) -> Option<String> {
    let value: Value = serde_json::from_str(content).ok()?;
    value
        .get("error")?
        .get("code")?
        .as_str()
        .map(str::to_string)
}

fn emit_step_event(
    context: &WorkerContext,
    step_index: usize,
    kind: &str,
    name: &str,
    status: &str,
    summary: &str,
    action_id: Option<&str>,
) {
    context.events.emit_step(&ChatStepEvent {
        run_id: context.run_id.clone(),
        conversation_id: context.conversation_id.clone(),
        message_id: context.assistant_message_id.clone(),
        step_index: step_index as i64,
        kind: kind.to_string(),
        name: sanitize_step_text(name, MAX_STEP_NAME_CHARS),
        status: status.to_string(),
        summary: sanitize_step_text(summary, MAX_STEP_SUMMARY_CHARS),
        action_id: action_id.map(str::to_string),
    });
}

#[derive(Debug, Clone, PartialEq)]
enum JsonAgentDecision {
    Tool { name: String, arguments: Value },
    Final { content: String },
}

fn parse_json_agent_decision(raw: &str) -> Result<JsonAgentDecision, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("响应为空");
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|_| "响应不是合法 JSON")?;
    let object = value.as_object().ok_or("响应必须是 JSON 对象")?;
    let has_tool = object.contains_key("tool");
    let has_final = object.contains_key("final");
    match (has_tool, has_final) {
        (true, true) => Err("不能同时包含 tool 与 final 字段"),
        (false, false) => Err("缺少 tool 或 final 字段"),
        (true, false) => {
            if object.keys().any(|key| key != "tool" && key != "arguments") {
                return Err("tool 决策包含未知字段");
            }
            let name = object
                .get("tool")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or("tool 必须是非空字符串")?;
            let arguments = match object.get("arguments") {
                Some(Value::Object(map)) => Value::Object(map.clone()),
                Some(_) => return Err("arguments 必须是 JSON 对象"),
                None => Value::Object(serde_json::Map::new()),
            };
            Ok(JsonAgentDecision::Tool {
                name: name.to_string(),
                arguments,
            })
        }
        (false, true) => {
            if object.keys().any(|key| key != "final") {
                return Err("final 决策包含未知字段");
            }
            let content = object
                .get("final")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or("final 必须是非空字符串")?;
            Ok(JsonAgentDecision::Final {
                content: content.to_string(),
            })
        }
    }
}

fn json_tool_result_message(tool_name: &str, content: &str) -> PromptMessage {
    PromptMessage::new(
        "user",
        format!("【工具结果】\n工具：{tool_name}\n结果：\n{content}"),
    )
}

fn execute_prepared_agent_tool_call(
    context: &WorkerContext,
    conn: &Connection,
    tool_registry: &ToolRegistry,
    settings: &BackendSettings,
    step_index: usize,
    tool_name: &str,
    raw_arguments: &str,
    created_proposals: &mut usize,
    action_ids: &mut Vec<String>,
) -> String {
    let tier = tool_registry.get(tool_name).map(|tool| tool.tier);
    let target_note_id = context
        .mentions
        .iter()
        .find(|mention| mention.role == "target")
        .map(|mention| mention.note_id.trim())
        .filter(|id| !id.is_empty());
    let tool_context = ToolContext {
        conn,
        registry: &context.registry,
        settings,
        target_note_id,
    };
    match tier {
        Some(ToolTier::Proposal) => {
            let safe_name = sanitize_step_text(tool_name, MAX_STEP_NAME_CHARS);
            emit_step_event(
                context,
                step_index,
                "proposal",
                tool_name,
                "running",
                &format!("正在生成待确认操作：{safe_name}"),
                None,
            );
            let arguments = match tool_registry.validate_call(tool_name, raw_arguments) {
                Ok((_, arguments)) => arguments,
                Err(error) => {
                    let code = error.code;
                    let content = serialize_error_json(&error);
                    emit_step_event(
                        context,
                        step_index,
                        "proposal",
                        tool_name,
                        "failed",
                        &format!("提案参数无效：{code}"),
                        None,
                    );
                    return content;
                }
            };
            if let Err(error) = tool_context.ensure_proposal_target_allowed(tool_name, &arguments) {
                let code = error.code;
                let content = json!({
                    "status": "rejected_by_validation",
                    "error": { "code": code, "message": error.message }
                })
                .to_string();
                emit_step_event(
                    context,
                    step_index,
                    "proposal",
                    tool_name,
                    "failed",
                    &format!("提案未创建：{code}"),
                    None,
                );
                return content;
            }
            let Some(action_type) = actions::action_type_for_tool(tool_name) else {
                emit_step_event(
                    context,
                    step_index,
                    "proposal",
                    tool_name,
                    "failed",
                    "提案类型无效",
                    None,
                );
                return json!({
                    "error": {
                        "code": "INTERNAL_ERROR",
                        "message": "工具执行失败，请稍后重试"
                    }
                })
                .to_string();
            };
            match actions::create_pending_action(
                conn,
                &context.conversation_id,
                &context.assistant_message_id,
                action_type,
                &arguments,
                created_proposals,
            ) {
                ProposalOutcome::Pending {
                    action_id,
                    created,
                } => {
                    let summary = if created {
                        format!("已生成待确认操作：{action_id}")
                    } else {
                        format!("已存在待确认操作：{action_id}")
                    };
                    emit_step_event(
                        context,
                        step_index,
                        "proposal",
                        tool_name,
                        "done",
                        &summary,
                        Some(action_id.as_str()),
                    );
                    if !action_ids.iter().any(|existing| existing == &action_id) {
                        action_ids.push(action_id.clone());
                    }
                    json!({
                        "action_id": action_id,
                        "status": "pending_user_confirmation"
                    })
                    .to_string()
                }
                ProposalOutcome::Rejected { code, message } => {
                    let content = json!({
                        "status": "rejected_by_validation",
                        "error": { "code": code, "message": message }
                    })
                    .to_string();
                    emit_step_event(
                        context,
                        step_index,
                        "proposal",
                        tool_name,
                        "failed",
                        &format!("提案未创建：{code}"),
                        None,
                    );
                    content
                }
                ProposalOutcome::Failed => {
                    emit_step_event(
                        context,
                        step_index,
                        "proposal",
                        tool_name,
                        "failed",
                        "提案保存失败，请稍后重试",
                        None,
                    );
                    json!({
                        "error": {
                            "code": "INTERNAL_ERROR",
                            "message": "工具执行失败，请稍后重试"
                        }
                    })
                    .to_string()
                }
            }
        }
        Some(ToolTier::Read) | None => {
            let safe_name = sanitize_step_text(tool_name, MAX_STEP_NAME_CHARS);
            emit_step_event(
                context,
                step_index,
                "tool_call",
                tool_name,
                "running",
                &format!("正在调用工具：{safe_name}"),
                None,
            );
            let result = tool_registry.execute(tool_name, raw_arguments, &tool_context);
            let error_code = detect_tool_error_code(&result);
            match error_code {
                Some(code) => emit_step_event(
                    context,
                    step_index,
                    "tool_result",
                    tool_name,
                    "failed",
                    &format!("工具调用失败：{code}"),
                    None,
                ),
                None => emit_step_event(
                    context,
                    step_index,
                    "tool_result",
                    tool_name,
                    "done",
                    &format!("工具调用完成：{safe_name}"),
                    None,
                ),
            }
            result
        }
    }
}

fn execute_agent_loop(
    context: &WorkerContext,
    conn: &Connection,
    mut messages: Vec<PromptMessage>,
) -> AgentRunResult {
    let tool_registry = ToolRegistry::new();
    let tool_schemas = tool_registry.schemas();
    let settings = get_backend_settings(conn).unwrap_or_default();
    let mut generated = String::new();
    let mut action_ids: Vec<String> = Vec::new();
    let mut created_proposals = 0usize;
    let mut previous_signatures: HashSet<String> = HashSet::new();

    for step_index in 1..=AGENT_MAX_STEPS {
        if context.cancel.load(Ordering::SeqCst) {
            return AgentRunResult {
                outcome: TerminalOutcome::cancelled(generated),
                action_ids,
            };
        }
        let request = match ChatTransportRequest::from_resolved_provider(
            &context.provider,
            context.credentials.as_ref(),
            messages.clone(),
            Some(tool_schemas.clone()),
            Arc::clone(&context.cancel),
        ) {
            Ok(request) => request,
            Err(error) => {
                return AgentRunResult {
                    outcome: TerminalOutcome::from_error_message(generated, error),
                    action_ids,
                };
            }
        };
        let mut stream = match context.transport.stream_chat(&request) {
            Ok(stream) => stream,
            Err(error) => {
                return AgentRunResult {
                    outcome: TerminalOutcome::from_transport_error(generated, error),
                    action_ids,
                };
            }
        };
        let mut stream_error: Option<ChatTransportError> = None;
        loop {
            match stream.next_delta() {
                Ok(Some(delta)) => {
                    if delta.is_empty() {
                        continue;
                    }
                    generated.push_str(&delta);
                    context.events.emit_delta(&ChatDeltaEvent {
                        run_id: context.run_id.clone(),
                        conversation_id: context.conversation_id.clone(),
                        message_id: context.assistant_message_id.clone(),
                        delta,
                    });
                }
                Ok(None) => break,
                Err(error) => {
                    stream_error = Some(error);
                    break;
                }
            }
        }
        if let Some(error) = stream_error {
            return AgentRunResult {
                outcome: TerminalOutcome::from_transport_error(generated, error),
                action_ids,
            };
        }
        let outcome = match stream.finish() {
            Ok(outcome) => outcome,
            Err(error) => {
                return AgentRunResult {
                    outcome: TerminalOutcome::from_transport_error(generated, error),
                    action_ids,
                };
            }
        };
        match outcome.status {
            ChatStreamStatus::Cancelled => {
                return AgentRunResult {
                    outcome: TerminalOutcome::cancelled(generated),
                    action_ids,
                };
            }
            ChatStreamStatus::Completed => {}
        }
        if outcome.tool_calls.is_empty() {
            return AgentRunResult {
                outcome: TerminalOutcome::complete(generated),
                action_ids,
            };
        }
        if context.cancel.load(Ordering::SeqCst) {
            return AgentRunResult {
                outcome: TerminalOutcome::cancelled(generated),
                action_ids,
            };
        }

        let mut calls = outcome.tool_calls.clone();
        calls.sort_by_key(|call| call.index);
        let mut replay_calls = Vec::with_capacity(calls.len());
        let mut prepared_calls = Vec::with_capacity(calls.len());
        for call in calls {
            let raw_id = call.id.trim();
            let call_id = if raw_id.is_empty() {
                format!("call_s{step_index}_t{}", call.index)
            } else {
                raw_id.to_string()
            };
            let replay_arguments = replay_tool_arguments(&call.arguments);
            let signature = loop_call_signature(&call.name, &call.arguments);
            replay_calls.push(PromptToolCall {
                id: call_id.clone(),
                kind: "function".to_string(),
                function: PromptToolFunction {
                    name: call.name.clone(),
                    arguments: replay_arguments.clone(),
                },
            });
            prepared_calls.push(PreparedToolCall {
                call,
                call_id,
                signature,
            });
        }
        messages.push(PromptMessage::assistant_with_tools(
            outcome.content.clone(),
            replay_calls,
        ));

        let mut current_signatures = HashSet::new();
        for prepared in prepared_calls {
            current_signatures.insert(prepared.signature.clone());
            if previous_signatures.contains(&prepared.signature) {
                let safe_name = sanitize_step_text(&prepared.call.name, MAX_STEP_NAME_CHARS);
                let hint = json!({
                    "notice": "LOOP_HINT",
                    "message": format!(
                        "循环提示：检测到连续 2 步重复调用相同工具（{safe_name}）与相同参数，已跳过重复执行；请基于已有结果继续或调整调用。"
                    )
                })
                .to_string();
                emit_step_event(
                    context,
                    step_index,
                    "notice",
                    &prepared.call.name,
                    "done",
                    &format!("检测到连续重复调用，已返回循环提示：{safe_name}"),
                    None,
                );
                messages.push(PromptMessage::tool(prepared.call_id, hint));
                continue;
            }

            let content = execute_prepared_agent_tool_call(
                context,
                conn,
                &tool_registry,
                &settings,
                step_index,
                &prepared.call.name,
                &prepared.call.arguments,
                &mut created_proposals,
                &mut action_ids,
            );
            messages.push(PromptMessage::tool(prepared.call_id, content));
        }
        previous_signatures = current_signatures;
    }

    if generated.trim().is_empty() {
        emit_step_event(
            context,
            AGENT_MAX_STEPS,
            "notice",
            "agent_loop",
            "failed",
            &format!("已达到最大步骤数（{AGENT_MAX_STEPS}），未能生成最终答复"),
            None,
        );
        AgentRunResult {
            outcome: TerminalOutcome::from_error_message(
                generated,
                format!(
                    "AGENT_STEP_LIMIT: 已达到最大步骤数（{AGENT_MAX_STEPS}），未能生成最终答复"
                ),
            ),
            action_ids,
        }
    } else {
        emit_step_event(
            context,
            AGENT_MAX_STEPS,
            "notice",
            "agent_loop",
            "done",
            &format!("已达到最大步骤数（{AGENT_MAX_STEPS}），已保留当前正文作为最终答复"),
            None,
        );
        AgentRunResult {
            outcome: TerminalOutcome::complete(generated),
            action_ids,
        }
    }
}

fn execute_agent_json_loop(
    context: &WorkerContext,
    conn: &Connection,
    mut messages: Vec<PromptMessage>,
) -> AgentRunResult {
    let tool_registry = ToolRegistry::new();
    let settings = get_backend_settings(conn).unwrap_or_default();
    let mut action_ids: Vec<String> = Vec::new();
    let mut created_proposals = 0usize;
    let mut previous_signatures: HashSet<String> = HashSet::new();

    for step_index in 1..=AGENT_MAX_STEPS {
        if context.cancel.load(Ordering::SeqCst) {
            return AgentRunResult {
                outcome: TerminalOutcome::cancelled(String::new()),
                action_ids,
            };
        }

        let mut retries_used = 0usize;
        let decision = loop {
            if context.cancel.load(Ordering::SeqCst) {
                return AgentRunResult {
                    outcome: TerminalOutcome::cancelled(String::new()),
                    action_ids,
                };
            }
            let request = match ChatTransportRequest::from_resolved_provider(
                &context.provider,
                context.credentials.as_ref(),
                messages.clone(),
                None,
                Arc::clone(&context.cancel),
            ) {
                Ok(request) => request,
                Err(error) => {
                    return AgentRunResult {
                        outcome: TerminalOutcome::from_error_message(String::new(), error),
                        action_ids,
                    };
                }
            };
            let mut stream = match context.transport.stream_chat(&request) {
                Ok(stream) => stream,
                Err(error) => {
                    return AgentRunResult {
                        outcome: TerminalOutcome::from_transport_error(String::new(), error),
                        action_ids,
                    };
                }
            };
            let mut raw = String::new();
            let mut stream_error: Option<ChatTransportError> = None;
            loop {
                match stream.next_delta() {
                    Ok(Some(delta)) => {
                        if !delta.is_empty() {
                            raw.push_str(&delta);
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        stream_error = Some(error);
                        break;
                    }
                }
            }
            if let Some(error) = stream_error {
                return AgentRunResult {
                    outcome: TerminalOutcome::from_transport_error(String::new(), error),
                    action_ids,
                };
            }
            let outcome = match stream.finish() {
                Ok(outcome) => outcome,
                Err(error) => {
                    return AgentRunResult {
                        outcome: TerminalOutcome::from_transport_error(String::new(), error),
                        action_ids,
                    };
                }
            };
            match outcome.status {
                ChatStreamStatus::Cancelled => {
                    return AgentRunResult {
                        outcome: TerminalOutcome::cancelled(String::new()),
                        action_ids,
                    };
                }
                ChatStreamStatus::Completed => {}
            }
            if context.cancel.load(Ordering::SeqCst) {
                return AgentRunResult {
                    outcome: TerminalOutcome::cancelled(String::new()),
                    action_ids,
                };
            }
            match parse_json_agent_decision(&raw) {
                Ok(decision) => break decision,
                Err(reason) => {
                    if retries_used >= AGENT_JSON_PARSE_RETRY_LIMIT {
                        emit_step_event(
                            context,
                            step_index,
                            "notice",
                            "json_decision",
                            "failed",
                            &format!(
                                "JSON 决策解析失败（已重试 {AGENT_JSON_PARSE_RETRY_LIMIT} 次）：{reason}"
                            ),
                            None,
                        );
                        return AgentRunResult {
                            outcome: TerminalOutcome::from_error_message(
                                String::new(),
                                AGENT_JSON_INVALID_DECISION_MESSAGE.to_string(),
                            ),
                            action_ids,
                        };
                    }
                    retries_used += 1;
                    emit_step_event(
                        context,
                        step_index,
                        "notice",
                        "json_decision",
                        "failed",
                        &format!(
                            "JSON 决策解析失败，正在重试（{retries_used}/{AGENT_JSON_PARSE_RETRY_LIMIT}）：{reason}"
                        ),
                        None,
                    );
                    if !raw.trim().is_empty() {
                        messages.push(PromptMessage::new("assistant", raw));
                    }
                    messages.push(PromptMessage::new(
                        "user",
                        format!(
                            "上次输出无法解析为合法的工具决策 JSON（原因：{reason}）。请只输出一个 JSON 对象：{{\"tool\":\"工具名\",\"arguments\":{{...}}}} 或 {{\"final\":\"...\"}}，不要输出 Markdown 代码块、注释、其他字段或 JSON 之外的文字。"
                        ),
                    ));
                }
            }
        };

        match decision {
            JsonAgentDecision::Final { content } => {
                context.events.emit_delta(&ChatDeltaEvent {
                    run_id: context.run_id.clone(),
                    conversation_id: context.conversation_id.clone(),
                    message_id: context.assistant_message_id.clone(),
                    delta: content.clone(),
                });
                return AgentRunResult {
                    outcome: TerminalOutcome::complete(content),
                    action_ids,
                };
            }
            JsonAgentDecision::Tool { name, arguments } => {
                let raw_arguments = arguments.to_string();
                let signature = loop_call_signature(&name, &raw_arguments);
                let replay_decision = json!({
                    "tool": name,
                    "arguments": arguments
                })
                .to_string();
                messages.push(PromptMessage::new("assistant", replay_decision));

                let mut current_signatures = HashSet::new();
                current_signatures.insert(signature.clone());
                if previous_signatures.contains(&signature) {
                    let safe_name = sanitize_step_text(&name, MAX_STEP_NAME_CHARS);
                    let hint = json!({
                        "notice": "LOOP_HINT",
                        "message": format!(
                            "循环提示：检测到连续 2 步重复调用相同工具（{safe_name}）与相同参数，已跳过重复执行；请基于已有结果继续或调整调用。"
                        )
                    })
                    .to_string();
                    emit_step_event(
                        context,
                        step_index,
                        "notice",
                        &name,
                        "done",
                        &format!("检测到连续重复调用，已返回循环提示：{safe_name}"),
                        None,
                    );
                    messages.push(json_tool_result_message(&name, &hint));
                    previous_signatures = current_signatures;
                    continue;
                }

                let content = execute_prepared_agent_tool_call(
                    context,
                    conn,
                    &tool_registry,
                    &settings,
                    step_index,
                    &name,
                    &raw_arguments,
                    &mut created_proposals,
                    &mut action_ids,
                );
                messages.push(json_tool_result_message(&name, &content));
                previous_signatures = current_signatures;
            }
        }
    }

    emit_step_event(
        context,
        AGENT_MAX_STEPS,
        "notice",
        "agent_loop",
        "failed",
        &format!("已达到最大步骤数（{AGENT_MAX_STEPS}），未能生成最终答复"),
        None,
    );
    AgentRunResult {
        outcome: TerminalOutcome::from_error_message(
            String::new(),
            format!(
                "AGENT_STEP_LIMIT: 已达到最大步骤数（{AGENT_MAX_STEPS}），未能生成最终答复"
            ),
        ),
        action_ids,
    }
}

#[allow(clippy::too_many_arguments)]
fn persist_run_start(
    conn: &mut Connection,
    existing_conversation_id: Option<&str>,
    conversation_id: &str,
    user_message_id: &str,
    assistant_message_id: &str,
    content: &str,
    mentions: &[ResolvedMention],
    options: &ChatRunOptions,
    resolved: &ResolvedChatProvider,
    model: &str,
) -> Result<(), String> {
    let transaction = conn
        .transaction()
        .map_err(|error| format!("创建对话运行失败：{error}"))?;
    let now = Utc::now();
    let user_timestamp = format_timestamp(now);
    let assistant_timestamp = format_timestamp(now + chrono::Duration::nanoseconds(1));

    if existing_conversation_id.is_some() {
        let updated = transaction
            .execute(
                "UPDATE chat_conversations
                 SET provider_id = ?1, updated_at = ?2
                 WHERE id = ?3",
                params![resolved.provider_id, user_timestamp, conversation_id],
            )
            .map_err(|error| format!("更新会话失败：{error}"))?;
        if updated == 0 {
            return Err(validation_error(format!("会话不存在：{conversation_id}")));
        }
    } else {
        let title = conversation_title_with_mentions(content, &options.mode, mentions);
        transaction
            .execute(
                "INSERT INTO chat_conversations
                    (id, title, provider_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    conversation_id,
                    title,
                    resolved.provider_id,
                    user_timestamp,
                    user_timestamp
                ],
            )
            .map_err(|error| format!("创建会话失败：{error}"))?;
    }

    transaction
        .execute(
            "INSERT INTO chat_messages
                (id, conversation_id, role, mode, content, status, created_at, updated_at)
             VALUES (?1, ?2, 'user', ?3, ?4, 'complete', ?5, ?6)",
            params![
                user_message_id,
                conversation_id,
                options.mode,
                content,
                user_timestamp,
                user_timestamp
            ],
        )
        .map_err(|error| format!("写入用户消息失败：{error}"))?;

    for mention in mentions {
        transaction
            .execute(
                "INSERT INTO chat_message_mentions
                    (id, message_id, conversation_id, note_id, note_title,
                     role, start_offset, end_offset, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    mention.id,
                    user_message_id,
                    conversation_id,
                    mention.note_id,
                    mention.note_title,
                    mention.role,
                    mention.start_offset,
                    mention.end_offset,
                    user_timestamp
                ],
            )
            .map_err(|error| format!("写入消息提及失败：{error}"))?;
    }

    transaction
        .execute(
            "INSERT INTO chat_messages
                (id, conversation_id, role, mode, content, status,
                 provider_id, model, created_at, updated_at)
             VALUES (?1, ?2, 'assistant', ?3, '', 'streaming', ?4, ?5, ?6, ?7)",
            params![
                assistant_message_id,
                conversation_id,
                options.mode,
                resolved.provider_id,
                model,
                assistant_timestamp,
                assistant_timestamp
            ],
        )
        .map_err(|error| format!("写入助手占位消息失败：{error}"))?;

    transaction
        .commit()
        .map_err(|error| format!("提交对话运行失败：{error}"))
}

#[allow(clippy::too_many_arguments)]
fn update_assistant_terminal(
    conn: &mut Connection,
    assistant_message_id: &str,
    conversation_id: &str,
    content: &str,
    status: &str,
    retrieval_status: Option<&str>,
    sources_json: Option<&str>,
    provider_id: &str,
    model: &str,
    error_code: Option<&str>,
    error_message: Option<&str>,
    finished_at: &str,
) -> Result<(), String> {
    let transaction = conn
        .transaction()
        .map_err(|error| format!("更新助手消息失败：{error}"))?;
    transaction
        .execute(
            "UPDATE chat_messages
             SET content = ?1,
                 status = ?2,
                 retrieval_status = ?3,
                 sources_json = ?4,
                 provider_id = ?5,
                 model = ?6,
                 error_code = ?7,
                 error_message = ?8,
                 updated_at = ?9
             WHERE id = ?10
               AND conversation_id = ?11
               AND status = 'streaming'",
            params![
                content,
                status,
                retrieval_status,
                sources_json,
                provider_id,
                model,
                error_code,
                error_message,
                finished_at,
                assistant_message_id,
                conversation_id
            ],
        )
        .map_err(|error| format!("更新助手消息失败：{error}"))?;
    transaction
        .execute(
            "UPDATE chat_conversations SET updated_at = ?1 WHERE id = ?2",
            params![finished_at, conversation_id],
        )
        .map_err(|error| format!("更新会话时间失败：{error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("提交助手消息失败：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use rusqlite::params;
    use serde_json::json;

    use crate::assistant::gate::CHAT_PROVIDER_REQUIRED_NOT_CONFIGURED;
    use crate::assistant::prompt::{
        AGENT_JSON_PROTOCOL_PROMPT, AGENT_PRESET_ORGANIZE_NOTE, AGENT_PRESET_SUGGEST_RELATIONS,
        AGENT_PRESET_SUPPLEMENT_TAGS, AGENT_SYSTEM_PROMPT, QA_MENTION_SCOPE_NOTE,
        QA_NO_REFERENCE_INSTRUCTION, QA_SYSTEM_PROMPT,
    };
    use crate::assistant::transport::{
        ScriptedChatTransport, ScriptedResponse, ScriptedStep,
    };
    use crate::models::assistant::{ChatMentionInput, ChatRunContext, ChatSource};
    use crate::models::rag::{CreateEmbeddingProfileInput, EmbeddingProfile, UpsertInferenceProviderInput};
    use crate::rag::credentials::{CredentialStore, MemoryCredentialStore};
    use crate::rag::embedding::{
        EmbeddingEngine, EmbeddingEngineRegistry, SharedEmbeddingEngine, encode_embedding_blob,
    };
    use crate::rag::profiles::create_embedding_profile;
    use crate::rag::providers::upsert_inference_provider;
    use crate::rag::settings::{
        ensure_defaults, grant_cloud_consent, update_backend_settings, write_managed_embedding_state,
    };

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("kgn-chat-{}", Uuid::new_v4()));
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

    fn setup_file_db() -> (TempDir, PathBuf, Connection) {
        let dir = TempDir::new();
        let db_path = dir.join("test.db");
        let conn = db::open_connection(&db_path).expect("打开测试数据库失败");
        db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("初始化默认设置失败");
        (dir, db_path, conn)
    }

    fn seed_note(conn: &Connection) {
        conn.execute_batch(
            "
            UPDATE inference_providers
               SET capabilities = '{\"embedding_dim\":4}'
             WHERE id = 'builtin-local-onnx';
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '课程简介', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性表', '线性表定义', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记', '链表正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入测试数据失败");
    }

    fn insert_ollama_provider(conn: &Connection) -> String {
        let id = "p-ollama".to_string();
        conn.execute(
            "INSERT INTO inference_providers
                (id, kind, label, base_url, model, api_key_ref, capabilities,
                 timeout_ms, enabled, is_builtin, created_at, updated_at)
             VALUES (?1, 'ollama', '本地 Ollama', 'http://127.0.0.1:11434', 'qwen2.5:7b',
                     NULL, '{}', 60000, 1, 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            params![id],
        )
        .expect("写入 Ollama 提供方失败");
        id
    }

    fn set_ollama_capabilities(conn: &Connection, capabilities: Value) {
        conn.execute(
            "UPDATE inference_providers SET capabilities = ?1 WHERE id = 'p-ollama'",
            params![capabilities.to_string()],
        )
        .expect("更新 Ollama 能力失败");
    }

    fn missing_registry() -> Arc<EmbeddingEngineRegistry> {
        Arc::new(EmbeddingEngineRegistry::with_env_override(
            Some(PathBuf::from(format!(
                "kgn-chat-missing-{}",
                Uuid::new_v4()
            ))),
            None,
            None,
        ))
    }

    struct RecordingEngine {
        model_id: String,
        dimension: usize,
        query_vector: Vec<f32>,
        last_query: Arc<Mutex<Option<String>>>,
    }

    impl EmbeddingEngine for RecordingEngine {
        fn model_id(&self) -> &str {
            &self.model_id
        }

        fn dimension(&self) -> usize {
            self.dimension
        }

        fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            Ok(vec![self.query_vector.clone(); texts.len()])
        }

        fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, String> {
            *self
                .last_query
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(query.to_string());
            Ok(self.query_vector.clone())
        }
    }

    fn create_profile(conn: &mut Connection, label: &str, model: &str, dim: i64) -> EmbeddingProfile {
        create_embedding_profile(
            conn,
            &CreateEmbeddingProfileInput {
                label: label.to_string(),
                provider_id: None,
                model: Some(model.to_string()),
                normalize: Some(true),
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Ok(dim),
        )
        .expect("创建索引配置失败")
        .profile
    }

    fn install_index(conn: &mut Connection) -> (EmbeddingProfile, EmbeddingEngineRegistry) {
        let profile = create_profile(conn, "测试索引", "mock-local", 4);
        conn.execute(
            "UPDATE rag_index_status
             SET status = 'stale', active_generation = 1, building_generation = NULL,
                 chunk_count = 1, last_indexed_at = '2026-01-02T00:00:00Z',
                 last_error = NULL, updated_at = '2026-01-02T00:00:00Z'
             WHERE profile_id = ?1",
            params![profile.id],
        )
        .expect("强制写入索引状态失败");
        write_managed_embedding_state(conn, Some(&profile.id), "local")
            .expect("设置生效索引失败");
        let registry = EmbeddingEngineRegistry::with_env_override(
            Some(PathBuf::from(format!(
                "kgn-chat-index-missing-{}",
                Uuid::new_v4()
            ))),
            None,
            None,
        );
        (profile, registry)
    }

    fn insert_note_chunk(
        conn: &Connection,
        profile_id: &str,
        chunk_id: &str,
        content: &str,
        vector: &[f32],
    ) {
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id,
                 knowledge_point_id, course_id, chunk_index, heading, content,
                 content_hash, embedding, token_count, updated_at)
             VALUES (?1, ?2, 1, 'note', 'n1', 'n1', 'kp1', 'c1', 0, '第一章', ?3,
                     ?4, ?5, 1, '2026-01-02T00:00:00Z')",
            params![
                chunk_id,
                profile_id,
                content,
                format!("hash-{chunk_id}"),
                encode_embedding_blob(vector)
            ],
        )
        .expect("写入测试索引块失败");
    }

    fn register_recording_engine(
        registry: &EmbeddingEngineRegistry,
        profile: &EmbeddingProfile,
        query_vector: Vec<f32>,
    ) -> Arc<Mutex<Option<String>>> {
        let last_query = Arc::new(Mutex::new(None));
        let engine = RecordingEngine {
            model_id: profile.model.clone(),
            dimension: 4,
            query_vector,
            last_query: Arc::clone(&last_query),
        };
        let boxed: SharedEmbeddingEngine =
            Arc::new(Mutex::new(Box::new(engine) as Box<dyn EmbeddingEngine>));
        registry
            .register_engine(profile, boxed)
            .expect("注册测试引擎失败");
        last_query
    }

    fn create_test_service(
        db_path: &Path,
        registry: Arc<EmbeddingEngineRegistry>,
        credentials: Arc<dyn CredentialStore>,
    ) -> (
        AssistantService,
        Arc<ScriptedChatTransport>,
        Arc<RecordingAssistantEventSink>,
    ) {
        let transport = Arc::new(ScriptedChatTransport::new());
        let sink = Arc::new(RecordingAssistantEventSink::new());
        let transport_trait: Arc<dyn ChatTransport> = transport.clone();
        let sink_trait: Arc<dyn AssistantEventSink> = sink.clone();
        let service = AssistantService::new(
            db_path.to_path_buf(),
            registry,
            credentials,
            transport_trait,
            sink_trait,
        );
        (service, transport, sink)
    }

    fn memory_credentials() -> Arc<dyn CredentialStore> {
        Arc::new(MemoryCredentialStore::new())
    }

    fn delta_frame(content: &str) -> String {
        json!({"choices": [{"delta": {"content": content}}]}).to_string()
    }

    fn stream_response(deltas: &[&str]) -> ScriptedResponse {
        let mut steps: Vec<ScriptedStep> = deltas
            .iter()
            .map(|delta| ScriptedStep::frame(delta_frame(delta)))
            .collect();
        steps.push(ScriptedStep::frame("[DONE]"));
        ScriptedResponse::Stream(steps)
    }

    fn tool_call_frame(index: usize, id: Option<&str>, name: &str, arguments: &str) -> String {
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

    fn agent_stream_response(
        deltas: &[&str],
        calls: &[(usize, Option<&str>, &str, &str)],
    ) -> ScriptedResponse {
        let mut steps: Vec<ScriptedStep> = deltas
            .iter()
            .map(|delta| ScriptedStep::frame(delta_frame(delta)))
            .collect();
        for (index, id, name, arguments) in calls {
            steps.push(ScriptedStep::frame(tool_call_frame(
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

    fn agent_options(focus_point_id: Option<&str>) -> ChatRunOptions {
        ChatRunOptions {
            mode: "agent".to_string(),
            use_retrieval: true,
            context: focus_point_id.map(|id| ChatRunContext {
                knowledge_point_id: Some(id.to_string()),
            }),
            ..ChatRunOptions::default()
        }
    }

    fn load_action_row(
        conn: &Connection,
        id: &str,
    ) -> (String, String, String, String, String, String, String) {
        conn.query_row(
            "SELECT conversation_id, message_id, action_type, title, input_json, status, preview_json
             FROM chat_actions WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get::<_, Option<String>>(6)?.unwrap_or_default(),
                ))
            },
        )
        .expect("读取动作失败")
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

    fn wait_for_finished(
        sink: &RecordingAssistantEventSink,
        count: usize,
    ) -> Vec<ChatRunFinishedEvent> {
        assert!(
            wait_for(Duration::from_secs(5), || {
                sink.finished_events().len() >= count
            }),
            "等待 {count} 个 run-finished 事件超时"
        );
        sink.finished_events()
    }

    struct StoredMessage {
        role: String,
        mode: String,
        content: String,
        status: String,
        provider_id: Option<String>,
        model: Option<String>,
        retrieval_status: Option<String>,
        sources_json: Option<String>,
        error_code: Option<String>,
        error_message: Option<String>,
        updated_at: String,
    }

    fn load_message(conn: &Connection, id: &str) -> StoredMessage {
        conn.query_row(
            "SELECT role, mode, content, status, provider_id, model,
                    retrieval_status, sources_json, error_code, error_message, updated_at
             FROM chat_messages WHERE id = ?1",
            params![id],
            |row| {
                Ok(StoredMessage {
                    role: row.get(0)?,
                    mode: row.get(1)?,
                    content: row.get(2)?,
                    status: row.get(3)?,
                    provider_id: row.get(4)?,
                    model: row.get(5)?,
                    retrieval_status: row.get(6)?,
                    sources_json: row.get(7)?,
                    error_code: row.get(8)?,
                    error_message: row.get(9)?,
                    updated_at: row.get(10)?,
                })
            },
        )
        .expect("读取消息失败")
    }

    fn load_messages(conn: &Connection, conversation_id: &str) -> Vec<(String, StoredMessage)> {
        let mut statement = conn
            .prepare(
                "SELECT id, role, mode, content, status, provider_id, model,
                        retrieval_status, sources_json, error_code, error_message, updated_at
                 FROM chat_messages
                 WHERE conversation_id = ?1
                 ORDER BY created_at ASC, rowid ASC",
            )
            .expect("准备消息查询失败");
        let rows = statement
            .query_map(params![conversation_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    StoredMessage {
                        role: row.get(1)?,
                        mode: row.get(2)?,
                        content: row.get(3)?,
                        status: row.get(4)?,
                        provider_id: row.get(5)?,
                        model: row.get(6)?,
                        retrieval_status: row.get(7)?,
                        sources_json: row.get(8)?,
                        error_code: row.get(9)?,
                        error_message: row.get(10)?,
                        updated_at: row.get(11)?,
                    },
                ))
            })
            .expect("查询消息失败");
        rows.map(|row| row.expect("读取消息行失败")).collect()
    }

    fn load_conversation(
        conn: &Connection,
        conversation_id: &str,
    ) -> (String, Option<String>, String) {
        conn.query_row(
            "SELECT title, provider_id, updated_at FROM chat_conversations WHERE id = ?1",
            params![conversation_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("读取会话失败")
    }

    fn count_rows(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("统计表行数失败")
    }

    fn serialized_event(event: &RecordedAssistantEvent) -> String {
        match event {
            RecordedAssistantEvent::RunStarted(event) => {
                serde_json::to_string(event).expect("序列化 run-started 失败")
            }
            RecordedAssistantEvent::Delta(event) => {
                serde_json::to_string(event).expect("序列化 delta 失败")
            }
            RecordedAssistantEvent::Step(event) => {
                serde_json::to_string(event).expect("序列化 step 失败")
            }
            RecordedAssistantEvent::RunFinished(event) => {
                serde_json::to_string(event).expect("序列化 run-finished 失败")
            }
        }
    }

    #[test]
    fn full_qa_loop_emits_events_persists_messages_and_sources() {
        let (_dir, db_path, mut conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        let (profile, registry) = install_index(&mut conn);
        insert_note_chunk(
            &conn,
            &profile.id,
            "chunk-1",
            "链表插入的时间复杂度为 O(1)",
            &[1.0, 0.0, 0.0, 0.0],
        );
        let last_query = register_recording_engine(&registry, &profile, vec![1.0, 0.0, 0.0, 0.0]);
        let registry = Arc::new(registry);
        drop(conn);

        let (service, transport, sink) =
            create_test_service(&db_path, registry, memory_credentials());
        transport.push_response(stream_response(&["根据资料", "，复杂度为 O(1) [1]"]));

        let result = service
            .start_chat_run(
                None,
                "  什么是链表复杂度？\n第二行  ",
                &ChatRunOptions::default(),
            )
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].run_id, result.run_id);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].message_id, result.assistant_message_id);
        assert_eq!(finished[0].error_code, None);
        assert_eq!(finished[0].error_message, None);
        assert!(finished[0].action_ids.is_empty());

        let events = sink.events();
        assert!(events.len() >= 4, "事件数量不足：{events:?}");
        let started = match &events[0] {
            RecordedAssistantEvent::RunStarted(event) => event.clone(),
            other => panic!("首个事件应为 run-started：{other:?}"),
        };
        assert!(
            events[1..events.len() - 1]
                .iter()
                .all(|event| matches!(event, RecordedAssistantEvent::Delta(_))),
            "首个增量前应只有 run-started，结束前应为 delta：{events:?}"
        );
        assert!(matches!(
            events.last(),
            Some(RecordedAssistantEvent::RunFinished(_))
        ));
        assert_eq!(
            events[1..events.len() - 1]
                .iter()
                .map(|event| match event {
                    RecordedAssistantEvent::Delta(delta) => delta.delta.as_str(),
                    _ => unreachable!(),
                })
                .collect::<String>(),
            "根据资料，复杂度为 O(1) [1]"
        );
        assert_eq!(started.run_id, result.run_id);
        assert_eq!(started.conversation_id, result.conversation_id);
        assert_eq!(started.user_message_id, result.user_message_id);
        assert_eq!(started.assistant_message_id, result.assistant_message_id);
        assert_eq!(started.mode, "qa");
        assert_eq!(started.provider_id, "p-ollama");
        assert_eq!(started.provider_label, "本地 Ollama");
        assert_eq!(started.model, "qwen2.5:7b");
        assert_eq!(started.retrieval_status, "ok");
        assert_eq!(started.sources.len(), 1);
        assert_eq!(started.sources[0].chunk_id, "chunk-1");
        assert_eq!(started.sources[0].index, 1);
        assert_eq!(
            started.sources[0].label,
            "数据结构 / 线性表 / 链表笔记 · 第一章"
        );
        assert_eq!(started.sources[0].snippet, "链表插入的时间复杂度为 O(1)");
        assert!(started.sources[0].stale);
        assert_eq!(
            *last_query
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
            Some("什么是链表复杂度？\n第二行".to_string())
        );

        let request = transport.last_request().expect("应记录传输请求");
        assert_eq!(
            request.url,
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(request.model, "qwen2.5:7b");
        assert_eq!(request.bearer, None);
        assert_eq!(request.messages.len(), 2);
        assert_eq!(request.messages[0].role, "system");
        assert!(request.messages[0].content.contains(QA_SYSTEM_PROMPT));
        assert!(request.messages[0].content.contains(
            "[1] 数据结构 / 线性表 / 链表笔记 · 第一章\n链表插入的时间复杂度为 O(1)"
        ));
        assert_eq!(request.messages[1].role, "user");
        assert_eq!(request.messages[1].content, "什么是链表复杂度？\n第二行");

        let conn = db::open_connection(&db_path).expect("重新打开数据库失败");
        let (title, provider_id, _updated_at) = load_conversation(&conn, &result.conversation_id);
        assert_eq!(title, "什么是链表复杂度？");
        assert_eq!(provider_id.as_deref(), Some("p-ollama"));
        let messages = load_messages(&conn, &result.conversation_id);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].0, result.user_message_id);
        assert_eq!(messages[0].1.role, "user");
        assert_eq!(messages[0].1.mode, "qa");
        assert_eq!(messages[0].1.content, "什么是链表复杂度？\n第二行");
        assert_eq!(messages[0].1.status, "complete");
        assert_eq!(messages[0].1.retrieval_status, None);
        assert_eq!(messages[1].0, result.assistant_message_id);
        assert_eq!(messages[1].1.role, "assistant");
        assert_eq!(messages[1].1.mode, "qa");
        assert_eq!(messages[1].1.content, "根据资料，复杂度为 O(1) [1]");
        assert_eq!(messages[1].1.status, "complete");
        assert_eq!(messages[1].1.provider_id.as_deref(), Some("p-ollama"));
        assert_eq!(messages[1].1.model.as_deref(), Some("qwen2.5:7b"));
        assert_eq!(messages[1].1.retrieval_status.as_deref(), Some("ok"));
        assert_eq!(messages[1].1.error_code, None);
        assert_eq!(messages[1].1.error_message, None);
        assert_eq!(messages[1].1.updated_at, finished[0].finished_at);
        let persisted_sources: Vec<ChatSource> = serde_json::from_str(
            messages[1]
                .1
                .sources_json
                .as_deref()
                .expect("应写入 sources_json"),
        )
        .expect("sources_json 应可解析");
        assert_eq!(persisted_sources, started.sources);
    }

    #[test]
    fn cancel_preserves_generated_content_and_does_not_write_per_delta() {
        let (_dir, db_path, conn) = setup_file_db();
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::frame(delta_frame("已生成的内容")),
            ScriptedStep::delayed_frame(delta_frame("不应出现"), 10_000),
            ScriptedStep::frame("[DONE]"),
        ]));
        let options = ChatRunOptions {
            use_retrieval: false,
            ..ChatRunOptions::default()
        };
        let result = service
            .start_chat_run(None, "取消测试", &options)
            .expect("启动运行失败");
        assert!(wait_for(Duration::from_secs(2), || {
            sink.delta_events().len() == 1
        }));

        {
            let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
            let placeholder = load_message(&check_conn, &result.assistant_message_id);
            assert_eq!(placeholder.status, "streaming");
            assert_eq!(placeholder.content, "", "运行期间不应逐片写入消息内容");
        }

        service
            .cancel_chat_run(&result.run_id)
            .expect("取消运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "cancelled");
        assert_eq!(finished[0].error_code, None);
        assert_eq!(finished[0].error_message, None);
        assert_eq!(
            service.cancel_chat_run(&result.run_id).unwrap_err(),
            CHAT_RUN_NOT_FOUND
        );

        let events = sink.events();
        let deltas: Vec<&ChatDeltaEvent> = events
            .iter()
            .filter_map(|event| match event {
                RecordedAssistantEvent::Delta(delta) => Some(delta),
                _ => None,
            })
            .collect();
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].delta, "已生成的内容");

        let check_conn = db::open_connection(&db_path).expect("重新打开数据库失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.content, "已生成的内容");
        assert_eq!(assistant.status, "cancelled");
        assert_eq!(assistant.error_code, None);
        assert_eq!(assistant.error_message, None);
        assert_eq!(assistant.retrieval_status.as_deref(), Some("skipped"));
        assert_eq!(assistant.sources_json.as_deref(), Some("[]"));
        assert_eq!(assistant.updated_at, finished[0].finished_at);
    }

    #[test]
    fn transport_error_preserves_generated_content_and_records_error() {
        let (_dir, db_path, conn) = setup_file_db();
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::frame(delta_frame("部分内容")),
            ScriptedStep::timeout(),
        ]));
        let options = ChatRunOptions {
            use_retrieval: false,
            ..ChatRunOptions::default()
        };
        let result = service
            .start_chat_run(None, "错误测试", &options)
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "error");
        assert_eq!(finished[0].error_code.as_deref(), Some("CHAT_TIMEOUT"));
        assert_eq!(
            finished[0].error_message.as_deref(),
            Some("CHAT_TIMEOUT: 模型服务响应超时，请稍后重试")
        );
        assert_eq!(
            service.cancel_chat_run(&result.run_id).unwrap_err(),
            CHAT_RUN_NOT_FOUND
        );

        let events = sink.events();
        assert!(matches!(
            events.first(),
            Some(RecordedAssistantEvent::RunStarted(_))
        ));
        assert!(matches!(
            events.last(),
            Some(RecordedAssistantEvent::RunFinished(_))
        ));
        let persisted_deltas: String = sink
            .delta_events()
            .iter()
            .map(|event| event.delta.as_str())
            .collect();
        assert_eq!(persisted_deltas, "部分内容");

        let check_conn = db::open_connection(&db_path).expect("重新打开数据库失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.content, "部分内容");
        assert_eq!(assistant.status, "error");
        assert_eq!(assistant.error_code.as_deref(), Some("CHAT_TIMEOUT"));
        assert_eq!(
            assistant.error_message.as_deref(),
            Some("CHAT_TIMEOUT: 模型服务响应超时，请稍后重试")
        );
        assert_eq!(assistant.updated_at, finished[0].finished_at);
    }

    #[test]
    fn two_conversations_run_in_parallel_independently() {
        let (_dir, db_path, conn) = setup_file_db();
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        let options = ChatRunOptions {
            use_retrieval: false,
            ..ChatRunOptions::default()
        };

        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::frame(delta_frame("A1")),
            ScriptedStep::delayed_frame(delta_frame("A2"), 600),
            ScriptedStep::frame("[DONE]"),
        ]));
        let first = service
            .start_chat_run(None, "会话一", &options)
            .expect("启动第一个运行失败");
        assert!(wait_for(Duration::from_secs(2), || {
            sink.delta_events()
                .iter()
                .any(|event| event.run_id == first.run_id)
        }));

        transport.push_response(stream_response(&["B1", "B2"]));
        let second = service
            .start_chat_run(None, "会话二", &options)
            .expect("启动第二个运行失败");
        assert_ne!(first.conversation_id, second.conversation_id);
        assert!(
            wait_for(Duration::from_millis(400), || {
                sink.finished_events()
                    .iter()
                    .any(|event| event.run_id == second.run_id)
            }),
            "第二个会话应在第一个会话延迟期间独立完成"
        );

        let finished = wait_for_finished(&sink, 2);
        assert_eq!(
            finished
                .iter()
                .filter(|event| event.status == "complete")
                .count(),
            2
        );
        assert_eq!(transport.requests().len(), 2);

        let check_conn = db::open_connection(&db_path).expect("重新打开数据库失败");
        let first_messages = load_messages(&check_conn, &first.conversation_id);
        let second_messages = load_messages(&check_conn, &second.conversation_id);
        assert_eq!(first_messages.len(), 2);
        assert_eq!(second_messages.len(), 2);
        assert_eq!(first_messages[1].1.content, "A1A2");
        assert_eq!(second_messages[1].1.content, "B1B2");
        assert_eq!(first_messages[1].1.status, "complete");
        assert_eq!(second_messages[1].1.status, "complete");

        let first_deltas: String = sink
            .delta_events()
            .iter()
            .filter(|event| event.run_id == first.run_id)
            .map(|event| event.delta.as_str())
            .collect();
        let second_deltas: String = sink
            .delta_events()
            .iter()
            .filter(|event| event.run_id == second.run_id)
            .map(|event| event.delta.as_str())
            .collect();
        assert_eq!(first_deltas, "A1A2");
        assert_eq!(second_deltas, "B1B2");
    }

    #[test]
    fn active_conversation_rejects_second_start_and_deletion() {
        let (_dir, db_path, conn) = setup_file_db();
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::frame(delta_frame("第一段")),
            ScriptedStep::delayed_frame(delta_frame("第二段"), 10_000),
            ScriptedStep::frame("[DONE]"),
        ]));
        let options = ChatRunOptions {
            use_retrieval: false,
            ..ChatRunOptions::default()
        };
        let first = service
            .start_chat_run(None, "第一问", &options)
            .expect("启动运行失败");

        assert_eq!(
            service
                .start_chat_run(Some(&first.conversation_id), "第二问", &options)
                .unwrap_err(),
            CHAT_RUN_ACTIVE
        );
        assert_eq!(
            service
                .ensure_conversation_idle(&first.conversation_id)
                .unwrap_err(),
            CHAT_RUN_ACTIVE
        );
        assert_eq!(
            service
                .delete_chat_conversation(&first.conversation_id)
                .unwrap_err(),
            CHAT_RUN_ACTIVE
        );

        {
            let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
            assert_eq!(
                count_rows(&check_conn, "chat_messages"),
                2,
                "被拒绝的启动不应写入任何消息"
            );
            assert_eq!(count_rows(&check_conn, "chat_conversations"), 1);
        }

        assert!(wait_for(Duration::from_secs(2), || {
            sink.delta_events().len() == 1
        }));
        service
            .cancel_chat_run(&first.run_id)
            .expect("取消运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "cancelled");
        assert_eq!(
            service.cancel_chat_run(&first.run_id).unwrap_err(),
            CHAT_RUN_NOT_FOUND
        );
        assert!(service.ensure_conversation_idle(&first.conversation_id).is_ok());
        service
            .delete_chat_conversation(&first.conversation_id)
            .expect("运行结束后应允许删除会话");
        let check_conn = db::open_connection(&db_path).expect("重新打开数据库失败");
        assert_eq!(count_rows(&check_conn, "chat_conversations"), 0);
        assert_eq!(count_rows(&check_conn, "chat_messages"), 0);
    }

    #[test]
    fn input_options_and_gate_failures_write_no_messages() {
        let (_dir, db_path, conn) = setup_file_db();
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        for content in ["", "   \n\t ", &"字".repeat(4001)] {
            let error = service
                .start_chat_run(None, content, &ChatRunOptions::default())
                .expect_err("非法内容应被拒绝");
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        }

        let error = service
            .start_chat_run(None, "你好", &ChatRunOptions::default())
            .expect_err("未配置提供方应被闸门拒绝");
        assert_eq!(error, CHAT_PROVIDER_REQUIRED_NOT_CONFIGURED);

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_conversations"), 0);
        assert_eq!(count_rows(&check_conn, "chat_messages"), 0);
        insert_ollama_provider(&check_conn);
        drop(check_conn);

        let invalid_mode = ChatRunOptions {
            mode: "chat".to_string(),
            ..ChatRunOptions::default()
        };
        let error = service
            .start_chat_run(None, "你好", &invalid_mode)
            .expect_err("非法模式应被拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        assert!(error.contains("mode"), "{error}");

        for top_k in [0, -1, 21] {
            let bad_options = ChatRunOptions {
                top_k: Some(top_k),
                ..ChatRunOptions::default()
            };
            let error = service
                .start_chat_run(None, "你好", &bad_options)
                .expect_err("非法 top_k 应被拒绝");
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
            assert!(error.contains("top_k"), "{error}");
        }

        let missing_conversation = service
            .start_chat_run(Some("missing-conversation"), "你好", &ChatRunOptions::default())
            .expect_err("不存在的会话 id 应返回 VALIDATION_FAILED");
        assert!(missing_conversation.starts_with("VALIDATION_FAILED:"));
        let missing_provider_options = ChatRunOptions {
            provider_id: Some("missing-provider".to_string()),
            ..ChatRunOptions::default()
        };
        let missing_provider = service
            .start_chat_run(None, "你好", &missing_provider_options)
            .expect_err("不存在的提供方应返回 VALIDATION_FAILED");
        assert!(missing_provider.starts_with("VALIDATION_FAILED:"));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_conversations"), 0);
        assert_eq!(count_rows(&check_conn, "chat_messages"), 0);
        drop(check_conn);
        assert!(transport.requests().is_empty());
        assert!(sink.events().is_empty());

        transport.push_response(stream_response(&["好的"]));
        let long_content = "a".repeat(QA_USER_INPUT_MAX_CHARS);
        let options = ChatRunOptions {
            use_retrieval: false,
            ..ChatRunOptions::default()
        };
        let result = service
            .start_chat_run(None, &long_content, &options)
            .expect("4000 字输入应被接受");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let messages = load_messages(&check_conn, &result.conversation_id);
        assert_eq!(messages[0].1.content.chars().count(), QA_USER_INPUT_MAX_CHARS);
        let (title, _, _) = load_conversation(&check_conn, &result.conversation_id);
        assert_eq!(title, "a".repeat(30));
        let started = sink.started_events();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].retrieval_status, "skipped");
        assert!(started[0].sources.is_empty());
        let request = transport.last_request().expect("应记录请求");
        assert!(
            request.messages[0]
                .content
                .contains(QA_NO_REFERENCE_INSTRUCTION)
        );
    }

    #[test]
    fn events_and_errors_never_contain_api_key() {
        let (_dir, db_path, mut conn) = setup_file_db();
        let secret = "sk-test-LEAK-1234567890";
        let key_ref = "kgn:provider:service-key-test";
        let provider = upsert_inference_provider(
            &conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "openai_compatible".to_string(),
                label: "云端模型".to_string(),
                base_url: "https://api.example.invalid/v1".to_string(),
                model: "gpt-test".to_string(),
                api_key_ref: Some(key_ref.to_string()),
                timeout_ms: Some(60_000),
                capabilities: Some(json!({})),
            },
        )
        .expect("创建云端提供方失败");
        grant_cloud_consent(&mut conn).expect("授权云端失败");
        update_backend_settings(&mut conn, &json!({"chat": {"cloud_enabled": true}}))
            .expect("启用云端失败");
        drop(conn);

        let credentials: Arc<dyn CredentialStore> =
            Arc::new(MemoryCredentialStore::new().with_secret(key_ref, secret));
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), credentials);
        let body = json!({
            "error": {
                "message": format!("invalid key {secret}; Authorization: Bearer {secret}")
            }
        })
        .to_string();
        transport.push_response(ScriptedResponse::HttpError { status: 401, body });
        let options = ChatRunOptions {
            use_retrieval: false,
            provider_id: Some(provider.id.clone()),
            ..ChatRunOptions::default()
        };
        let result = service
            .start_chat_run(None, "鉴权测试", &options)
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "error");
        assert_eq!(finished[0].error_code.as_deref(), Some("CHAT_AUTH_FAILED"));
        let error_message = finished[0]
            .error_message
            .as_deref()
            .expect("失败应有错误文案");
        assert!(error_message.starts_with("CHAT_AUTH_FAILED:"), "{error_message}");
        assert!(!error_message.contains(secret), "{error_message}");

        for event in sink.events() {
            let serialized = serialized_event(&event);
            assert!(!serialized.contains(secret), "事件泄露 API Key：{serialized}");
        }
        let request = transport.last_request().expect("应记录请求");
        assert_eq!(request.bearer.as_deref(), Some(secret));
        assert!(!format!("{request:?}").contains(secret), "请求 Debug 不得泄露密钥");

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "error");
        assert_eq!(assistant.error_code.as_deref(), Some("CHAT_AUTH_FAILED"));
        assert_eq!(assistant.error_message.as_deref(), Some(error_message));
        assert!(!assistant.error_message.unwrap_or_default().contains(secret));
        assert_eq!(assistant.model.as_deref(), Some("gpt-test"));
        assert_eq!(assistant.provider_id.as_deref(), Some(provider.id.as_str()));
    }

    #[test]
    fn retrieval_unavailable_degrades_and_still_completes() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(stream_response(&["未基于笔记库的通用回答"]));
        let result = service
            .start_chat_run(None, "没有索引时怎么办", &ChatRunOptions::default())
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);

        let started = sink.started_events();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].retrieval_status, "unavailable");
        assert!(started[0].sources.is_empty());

        let request = transport.last_request().expect("应记录请求");
        assert!(
            request.messages[0]
                .content
                .contains(QA_NO_REFERENCE_INSTRUCTION)
        );

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(assistant.content, "未基于笔记库的通用回答");
        assert_eq!(assistant.retrieval_status.as_deref(), Some("unavailable"));
        assert_eq!(assistant.sources_json.as_deref(), Some("[]"));
        assert_eq!(assistant.error_code, None);
        assert_eq!(assistant.error_message, None);
    }

    #[test]
    fn restart_recovery_marks_interrupted_and_new_run_can_continue() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        conn.execute_batch(
            "
            INSERT INTO chat_conversations (id, title, provider_id, created_at, updated_at)
            VALUES ('conv-restart', '重启前的会话', 'p-ollama',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO chat_messages
                (id, conversation_id, role, mode, content, status, created_at, updated_at)
            VALUES ('msg-user-old', 'conv-restart', 'user', 'qa', '之前的问题', 'complete',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO chat_messages
                (id, conversation_id, role, mode, content, status, provider_id, model,
                 created_at, updated_at)
            VALUES ('msg-assistant-old', 'conv-restart', 'assistant', 'qa', '已生成的部分',
                    'streaming', 'p-ollama', 'qwen2.5:7b',
                    '2026-01-01T00:00:01Z', '2026-01-01T00:00:01Z');
            ",
        )
        .expect("写入中断前数据失败");
        drop(conn);

        db::initialize_database_at(&db_path).expect("模拟应用重启初始化失败");
        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let interrupted = load_message(&check_conn, "msg-assistant-old");
        assert_eq!(interrupted.status, "interrupted");
        assert_eq!(interrupted.error_code.as_deref(), Some("APP_RESTARTED"));
        assert_eq!(
            interrupted.error_message.as_deref(),
            Some("应用重启，生成已中断")
        );
        assert_eq!(interrupted.content, "已生成的部分");
        drop(check_conn);

        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(stream_response(&["恢复后的回答"]));
        let options = ChatRunOptions {
            use_retrieval: false,
            ..ChatRunOptions::default()
        };
        let result = service
            .start_chat_run(Some("conv-restart"), "继续问", &options)
            .expect("重启后应可继续发起运行");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        let request = transport.last_request().expect("应记录请求");
        assert_eq!(request.messages.len(), 3);
        assert_eq!(request.messages[0].role, "system");
        assert_eq!(request.messages[1].role, "user");
        assert_eq!(request.messages[1].content, "之前的问题");
        assert_eq!(request.messages[2].role, "user");
        assert_eq!(request.messages[2].content, "继续问");

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let old = load_message(&check_conn, "msg-assistant-old");
        assert_eq!(old.status, "interrupted");
        let current = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(current.content, "恢复后的回答");
        assert_eq!(current.status, "complete");
    }

    #[test]
    fn agent_read_proposal_final_loop_emits_steps_and_persists_visible_messages() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        let update_args = json!({
            "note_id": "n1",
            "title": "链表笔记（整理）",
            "content": "链表正文（整理版）",
            "reason": "整理结构"
        })
        .to_string();
        transport.push_response(agent_stream_response(
            &[],
            &[(
                0,
                Some("call_read_1"),
                "get_note",
                r#"{"note_id":"n1"}"#,
            )],
        ));
        transport.push_response(agent_stream_response(
            &[],
            &[(0, None, "propose_update_note", update_args.as_str())],
        ));
        transport.push_response(stream_response(&[
            "已生成 1 项待确认操作",
            "，请在下方卡片中确认。",
        ]));

        let result = service
            .start_chat_run(None, "请整理当前知识点笔记", &agent_options(Some("kp1")))
            .expect("启动整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);
        assert_eq!(finished[0].action_ids.len(), 1);
        let action_id = finished[0].action_ids[0].clone();

        let started = sink.started_events();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].mode, "agent");
        assert_eq!(started[0].retrieval_status, "skipped");
        assert!(started[0].sources.is_empty());

        let events = sink.events();
        assert!(matches!(events[0], RecordedAssistantEvent::RunStarted(_)));
        assert!(matches!(events.last(), Some(RecordedAssistantEvent::RunFinished(_))));
        let sequence: Vec<&'static str> = events
            .iter()
            .map(|event| match event {
                RecordedAssistantEvent::RunStarted(_) => "started",
                RecordedAssistantEvent::Delta(_) => "delta",
                RecordedAssistantEvent::Step(_) => "step",
                RecordedAssistantEvent::RunFinished(_) => "finished",
            })
            .collect();
        assert_eq!(
            sequence,
            vec![
                "started", "step", "step", "step", "step", "delta", "delta", "finished"
            ]
        );

        let steps = sink.step_events();
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0].step_index, 1);
        assert_eq!(steps[0].kind, "tool_call");
        assert_eq!(steps[0].name, "get_note");
        assert_eq!(steps[0].status, "running");
        assert_eq!(steps[0].action_id, None);
        assert_eq!(steps[1].step_index, 1);
        assert_eq!(steps[1].kind, "tool_result");
        assert_eq!(steps[1].name, "get_note");
        assert_eq!(steps[1].status, "done");
        assert_eq!(steps[1].action_id, None);
        assert_eq!(steps[2].step_index, 2);
        assert_eq!(steps[2].kind, "proposal");
        assert_eq!(steps[2].name, "propose_update_note");
        assert_eq!(steps[2].status, "running");
        assert_eq!(steps[2].action_id, None);
        assert_eq!(steps[3].step_index, 2);
        assert_eq!(steps[3].kind, "proposal");
        assert_eq!(steps[3].name, "propose_update_note");
        assert_eq!(steps[3].status, "done");
        assert_eq!(steps[3].action_id.as_deref(), Some(action_id.as_str()));
        for step in &steps {
            assert!(step.summary.chars().count() <= 120, "摘要超长：{}", step.summary);
            assert!(!step.summary.contains('\n'), "摘要应为单行：{}", step.summary);
            assert!(!step.summary.contains('\r'), "摘要应为单行：{}", step.summary);
            assert_eq!(step.message_id, result.assistant_message_id);
            assert_eq!(step.conversation_id, result.conversation_id);
            assert_eq!(step.run_id, result.run_id);
            if step.kind != "proposal" {
                assert_eq!(step.action_id, None);
            }
        }
        assert!(steps[3].summary.contains(&action_id), "摘要应包含 action_id");

        let requests = transport.requests();
        assert_eq!(requests.len(), 3);
        for request in &requests {
            let tools = request.tools.as_ref().expect("agent 请求应携带工具列表");
            assert_eq!(tools.len(), 13);
        }

        let first_messages = &requests[0].messages;
        assert_eq!(first_messages.len(), 2);
        assert_eq!(first_messages[0].role, "system");
        assert!(first_messages[0].content.contains(AGENT_SYSTEM_PROMPT));
        assert!(first_messages[0].content.contains(AGENT_PRESET_ORGANIZE_NOTE));
        assert!(first_messages[0].content.contains("数据结构 / 线性表"));
        assert!(first_messages[0].content.contains("knowledge_point_id=kp1"));
        assert!(first_messages[0].content.contains("其笔记：n1"));
        assert_eq!(first_messages[1].role, "user");

        let second_messages = &requests[1].messages;
        assert_eq!(second_messages.len(), 4);
        assert_eq!(second_messages[2].role, "assistant");
        assert_eq!(second_messages[2].content, "");
        let replay_calls = second_messages[2]
            .tool_calls
            .as_ref()
            .expect("应回放 assistant.tool_calls");
        assert_eq!(replay_calls.len(), 1);
        assert_eq!(replay_calls[0].id, "call_read_1");
        assert_eq!(replay_calls[0].kind, "function");
        assert_eq!(replay_calls[0].function.name, "get_note");
        assert_eq!(replay_calls[0].function.arguments, r#"{"note_id":"n1"}"#);
        assert_eq!(second_messages[2].tool_call_id, None);
        assert_eq!(second_messages[3].role, "tool");
        assert_eq!(second_messages[3].tool_call_id.as_deref(), Some("call_read_1"));
        assert_eq!(second_messages[3].tool_calls, None);
        let read_result: Value = serde_json::from_str(&second_messages[3].content)
            .expect("读工具结果应为 JSON");
        assert_eq!(read_result["id"], json!("n1"));

        let third_messages = &requests[2].messages;
        assert_eq!(third_messages.len(), 6);
        assert_eq!(third_messages[4].role, "assistant");
        let proposal_calls = third_messages[4]
            .tool_calls
            .as_ref()
            .expect("应回放提案 tool_calls");
        assert_eq!(proposal_calls[0].id, "call_s2_t0");
        assert_eq!(proposal_calls[0].function.name, "propose_update_note");
        let replayed_args: Value = serde_json::from_str(&proposal_calls[0].function.arguments)
            .expect("回放参数应为合法 JSON");
        assert_eq!(replayed_args["note_id"], json!("n1"));
        assert_eq!(third_messages[5].role, "tool");
        assert_eq!(
            third_messages[5].tool_call_id.as_deref(),
            Some("call_s2_t0")
        );
        let receipt: Value =
            serde_json::from_str(&third_messages[5].content).expect("提案回执应为 JSON");
        let receipt_object = receipt.as_object().expect("回执应为对象");
        assert_eq!(receipt_object.len(), 2, "提案回执仅两个字段：{receipt:?}");
        assert_eq!(receipt["action_id"], json!(action_id));
        assert_eq!(receipt["status"], json!("pending_user_confirmation"));
        assert_eq!(
            third_messages[5].content,
            json!({
                "action_id": action_id,
                "status": "pending_user_confirmation"
            })
            .to_string()
        );

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let messages = load_messages(&check_conn, &result.conversation_id);
        assert_eq!(messages.len(), 2, "中间工具消息不应落库");
        assert_eq!(messages[0].1.role, "user");
        assert_eq!(messages[1].1.role, "assistant");
        assert_eq!(messages[1].1.mode, "agent");
        assert_eq!(
            messages[1].1.content,
            "已生成 1 项待确认操作，请在下方卡片中确认。"
        );
        assert_eq!(messages[1].1.status, "complete");
        assert_eq!(messages[1].1.retrieval_status.as_deref(), Some("skipped"));
        assert_eq!(messages[1].1.sources_json.as_deref(), Some("[]"));
        assert_eq!(count_rows(&check_conn, "chat_messages"), 2);

        let (conversation_id, message_id, action_type, title, input_json, status, preview_json) =
            load_action_row(&check_conn, &action_id);
        assert_eq!(conversation_id, result.conversation_id);
        assert_eq!(message_id, result.assistant_message_id);
        assert_eq!(action_type, "update_note");
        assert_eq!(title, "改写笔记：链表笔记（整理）");
        assert_eq!(status, "pending");
        let stored_preview: Value =
            serde_json::from_str(&preview_json).expect("动作 preview_json 应为 JSON");
        assert_eq!(
            stored_preview,
            json!({
                "before": { "title": "链表笔记", "content": "链表正文" },
                "after": { "title": "链表笔记（整理）", "content": "链表正文（整理版）" }
            })
        );
        let stored_input: Value =
            serde_json::from_str(&input_json).expect("动作 input_json 应为 JSON");
        assert_eq!(stored_input["note_id"], json!("n1"));
        assert_eq!(stored_input["title"], json!("链表笔记（整理）"));
        assert_eq!(stored_input["content"], json!("链表正文（整理版）"));
        assert_eq!(stored_input["reason"], json!("整理结构"));

        let (note_title, note_content): (String, String) = check_conn
            .query_row(
                "SELECT title, content FROM notes WHERE id = 'n1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取笔记失败");
        assert_eq!(note_title, "链表笔记", "提案不得直接修改业务表");
        assert_eq!(note_content, "链表正文");
    }

    #[test]
    fn agent_step_limit_errors_without_content_and_completes_with_content() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        let mut call_args = Vec::new();
        for step in 0..8 {
            call_args.push(json!({ "query": format!("q{step}") }).to_string());
        }
        for (index, args) in call_args.iter().enumerate() {
            let id = format!("call_{index}");
            transport.push_response(agent_stream_response(
                &[],
                &[(0, Some(id.as_str()), "search_notes", args.as_str())],
            ));
        }

        let first = service
            .start_chat_run(None, "一直调用工具", &agent_options(None))
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "error");
        assert_eq!(finished[0].error_code.as_deref(), Some("AGENT_STEP_LIMIT"));
        let error_message = finished[0].error_message.as_deref().unwrap_or("");
        assert!(error_message.starts_with("AGENT_STEP_LIMIT:"), "{error_message}");
        assert_eq!(transport.requests().len(), 8, "agent 循环上限应为 8 步");
        let first_steps = sink.step_events();
        let last = first_steps.last().expect("应产生步骤事件");
        assert_eq!(last.kind, "notice");
        assert_eq!(last.status, "failed");
        assert_eq!(last.step_index, 8);
        assert!(last.summary.contains("最大步骤数"));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &first.assistant_message_id);
        assert_eq!(assistant.status, "error");
        assert_eq!(assistant.error_code.as_deref(), Some("AGENT_STEP_LIMIT"));
        assert_eq!(assistant.content, "");
        assert_eq!(count_rows(&check_conn, "chat_messages"), 2);
        drop(check_conn);

        for (index, args) in call_args.iter().enumerate() {
            let id = format!("content_call_{index}");
            let deltas: &[&str] = if index == 0 { &["阶段正文"] } else { &[] };
            transport.push_response(agent_stream_response(
                deltas,
                &[(0, Some(id.as_str()), "search_notes", args.as_str())],
            ));
        }
        let second = service
            .start_chat_run(None, "带正文连续调用", &agent_options(None))
            .expect("启动第二次运行失败");
        let finished = wait_for_finished(&sink, 2);
        assert_eq!(finished[1].status, "complete");
        assert_eq!(finished[1].error_code, None);
        assert_eq!(
            transport.requests().len(),
            16,
            "第二次运行同样最多 8 步请求"
        );
        let second_steps: Vec<ChatStepEvent> = sink
            .step_events()
            .into_iter()
            .filter(|event| event.run_id == second.run_id)
            .collect();
        assert!(second_steps.last().unwrap().kind == "notice");
        assert_eq!(second_steps.last().unwrap().status, "done");

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &second.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(assistant.content, "阶段正文");
        assert_eq!(assistant.error_code, None);
    }

    #[test]
    fn agent_detects_repeated_tool_call_and_returns_loop_hint() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(agent_stream_response(
            &[],
            &[(0, Some("call_1"), "get_note", r#"{"note_id":"n1"}"#)],
        ));
        transport.push_response(agent_stream_response(
            &[],
            &[(0, Some("call_2"), "get_note", r#"{"note_id":"n1"}"#)],
        ));
        transport.push_response(stream_response(&["已根据已有笔记完成整理"]));

        let result = service
            .start_chat_run(None, "整理笔记", &agent_options(Some("kp1")))
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(transport.requests().len(), 3);

        let steps = sink.step_events();
        assert_eq!(
            steps
                .iter()
                .filter(|step| step.kind == "tool_call" && step.name == "get_note")
                .count(),
            1,
            "重复调用不应再次执行"
        );
        assert_eq!(
            steps
                .iter()
                .filter(|step| step.kind == "tool_result" && step.status == "done")
                .count(),
            1
        );
        let notices: Vec<&ChatStepEvent> = steps
            .iter()
            .filter(|step| step.kind == "notice")
            .collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].step_index, 2);
        assert_eq!(notices[0].status, "done");
        assert_eq!(notices[0].name, "get_note");
        assert_eq!(notices[0].action_id, None);
        assert!(notices[0].summary.contains("循环提示"));

        let requests = transport.requests();
        let third_messages = &requests[2].messages;
        assert_eq!(third_messages.len(), 6);
        assert_eq!(third_messages[5].role, "tool");
        assert_eq!(third_messages[5].tool_call_id.as_deref(), Some("call_2"));
        let hint: Value =
            serde_json::from_str(&third_messages[5].content).expect("循环提示应为 JSON");
        assert_eq!(hint["notice"], json!("LOOP_HINT"));
        assert!(
            hint["message"]
                .as_str()
                .unwrap_or("")
                .contains("循环提示")
        );

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(assistant.content, "已根据已有笔记完成整理");
    }

    #[test]
    fn agent_tool_error_is_returned_to_model_and_can_recover() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(agent_stream_response(
            &[],
            &[(
                0,
                Some("call_err"),
                "get_note",
                r#"{"note_id":"missing-note"}"#,
            )],
        ));
        transport.push_response(stream_response(&["未找到指定笔记，已说明情况"]));

        let result = service
            .start_chat_run(None, "读取不存在的笔记", &agent_options(None))
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);

        let steps = sink.step_events();
        let result_step = steps
            .iter()
            .find(|step| step.kind == "tool_result")
            .expect("应有 tool_result 事件");
        assert_eq!(result_step.status, "failed");
        assert_eq!(result_step.name, "get_note");
        assert!(result_step.summary.contains("NOT_FOUND"));
        assert!(result_step.summary.chars().count() <= 120);

        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        let tool_message = &requests[1].messages[3];
        assert_eq!(tool_message.role, "tool");
        assert_eq!(tool_message.tool_call_id.as_deref(), Some("call_err"));
        let error_value: Value =
            serde_json::from_str(&tool_message.content).expect("错误信封应为 JSON");
        assert_eq!(error_value["error"]["code"], json!("NOT_FOUND"));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(assistant.content, "未找到指定笔记，已说明情况");
        assert_eq!(assistant.error_code, None);
    }

    #[test]
    fn agent_cancel_mid_loop_keeps_created_proposal_pending() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        let update_args = json!({
            "note_id": "n1",
            "content": "取消前生成的整理正文"
        })
        .to_string();
        transport.push_response(agent_stream_response(
            &[],
            &[(
                0,
                Some("call_prop"),
                "propose_update_note",
                update_args.as_str(),
            )],
        ));
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::delayed_frame(delta_frame("慢响应"), 10_000),
            ScriptedStep::frame("[DONE]"),
        ]));

        let result = service
            .start_chat_run(None, "整理并等待确认", &agent_options(Some("kp1")))
            .expect("启动运行失败");
        assert!(
            wait_for(Duration::from_secs(5), || {
                sink.step_events()
                    .iter()
                    .any(|step| step.kind == "proposal" && step.action_id.is_some())
            }),
            "等待提案步骤完成超时"
        );
        let action_id = sink
            .step_events()
            .into_iter()
            .find_map(|step| step.action_id)
            .expect("应记录提案 action_id");
        service
            .cancel_chat_run(&result.run_id)
            .expect("取消运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "cancelled");
        assert_eq!(finished[0].error_code, None);
        assert_eq!(finished[0].action_ids, vec![action_id.clone()]);

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let action_status: String = check_conn
            .query_row(
                "SELECT status FROM chat_actions WHERE id = ?1",
                params![action_id],
                |row| row.get(0),
            )
            .expect("读取动作状态失败");
        assert_eq!(action_status, "pending", "取消运行不应改变动作状态");
        let note_content: String = check_conn
            .query_row(
                "SELECT content FROM notes WHERE id = 'n1'",
                [],
                |row| row.get(0),
            )
            .expect("读取笔记失败");
        assert_eq!(note_content, "链表正文");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "cancelled");
        assert_eq!(assistant.content, "");
        assert_eq!(count_rows(&check_conn, "chat_messages"), 2);
    }

    #[test]
    fn agent_mode_with_tool_calling_none_is_rejected_without_writes() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        conn.execute(
            "UPDATE inference_providers
             SET capabilities = '{\"tool_calling\":\"none\"}'
             WHERE id = 'p-ollama'",
            [],
        )
        .expect("更新能力失败");
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        let options = ChatRunOptions {
            provider_id: Some("p-ollama".to_string()),
            ..agent_options(None)
        };
        let error = service
            .start_chat_run(None, "整理笔记", &options)
            .expect_err("不支持工具调用的模型应被拒绝");
        assert!(error.starts_with("TOOL_CALLING_UNSUPPORTED"), "{error}");

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_conversations"), 0);
        assert_eq!(count_rows(&check_conn, "chat_messages"), 0);
        assert_eq!(count_rows(&check_conn, "chat_actions"), 0);
        assert!(transport.requests().is_empty());
        assert!(sink.events().is_empty());
    }

    #[test]
    fn agent_json_mode_read_tool_then_final_loop_without_tools_payload() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        set_ollama_capabilities(&conn, json!({"tool_calling": "json"}));
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        let read_decision = r#"{"tool":"get_note","arguments":{"note_id":"n1"}}"#;
        transport.push_response(stream_response(&[read_decision]));
        transport.push_response(stream_response(&[r#"{"final":"已读取笔记并整理完成"}"#]));

        let result = service
            .start_chat_run(None, "请整理当前知识点笔记", &agent_options(Some("kp1")))
            .expect("启动 JSON 整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);
        assert!(finished[0].action_ids.is_empty());

        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        for request in &requests {
            assert!(request.tools.is_none(), "JSON 模式请求不得携带 tools 字段");
            for message in &request.messages {
                assert!(message.tool_calls.is_none(), "JSON 模式不得回放 tool_calls");
                assert!(message.tool_call_id.is_none(), "JSON 模式不得回放 tool_call_id");
                assert_ne!(message.role, "tool");
            }
        }
        let system_prompt = &requests[0].messages[0].content;
        assert!(system_prompt.contains(AGENT_SYSTEM_PROMPT));
        assert!(system_prompt.contains(AGENT_JSON_PROTOCOL_PROMPT));
        assert!(system_prompt.contains(AGENT_PRESET_ORGANIZE_NOTE));
        assert!(system_prompt.contains("get_note"));
        assert!(system_prompt.contains("arguments"));
        assert!(system_prompt.contains("knowledge_point_id=kp1"));
        assert_eq!(requests[0].messages.len(), 2);
        assert_eq!(requests[0].messages[1].content, "请整理当前知识点笔记");

        let second_messages = &requests[1].messages;
        assert_eq!(second_messages.len(), 4);
        assert_eq!(second_messages[2].role, "assistant");
        let replayed_read_decision: Value =
            serde_json::from_str(&second_messages[2].content).expect("回放决策应为 JSON");
        let expected_read_decision: Value =
            serde_json::from_str(read_decision).expect("测试决策应为 JSON");
        assert_eq!(replayed_read_decision, expected_read_decision);
        assert_eq!(second_messages[3].role, "user");
        assert!(second_messages[3].content.contains("【工具结果】"));
        assert!(second_messages[3].content.contains("工具：get_note"));
        assert!(second_messages[3].content.contains("\"id\":\"n1\""));
        assert!(second_messages[3].content.contains("链表正文"));

        let steps = sink.step_events();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].kind, "tool_call");
        assert_eq!(steps[0].name, "get_note");
        assert_eq!(steps[0].status, "running");
        assert_eq!(steps[0].step_index, 1);
        assert_eq!(steps[1].kind, "tool_result");
        assert_eq!(steps[1].name, "get_note");
        assert_eq!(steps[1].status, "done");
        assert_eq!(steps[1].step_index, 1);

        let deltas = sink.delta_events();
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].delta, "已读取笔记并整理完成");

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let messages = load_messages(&check_conn, &result.conversation_id);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].1.content, "已读取笔记并整理完成");
        assert_eq!(messages[1].1.status, "complete");
        assert_eq!(messages[1].1.mode, "agent");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 0);
    }

    #[test]
    fn agent_json_mode_parse_failure_retries_once_then_succeeds() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        set_ollama_capabilities(&conn, json!({"tool_calling": "json"}));
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        transport.push_response(stream_response(&["这不是合法 JSON"]));
        transport.push_response(stream_response(&[r#"{"final":"重试后成功"}"#]));

        let result = service
            .start_chat_run(None, "请整理当前笔记", &agent_options(None))
            .expect("启动 JSON 整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);
        assert!(finished[0].action_ids.is_empty());

        let requests = transport.requests();
        assert_eq!(requests.len(), 2, "解析失败应重试 1 次");
        assert!(requests.iter().all(|request| request.tools.is_none()));
        let retry_messages = &requests[1].messages;
        assert_eq!(retry_messages.len(), 4);
        assert_eq!(retry_messages[2].role, "assistant");
        assert_eq!(retry_messages[2].content, "这不是合法 JSON");
        assert_eq!(retry_messages[3].role, "user");
        assert!(retry_messages[3].content.contains("无法解析"));
        assert!(retry_messages[3].content.contains("\"tool\""));
        assert!(retry_messages[3].content.contains("\"final\""));

        let notices: Vec<ChatStepEvent> = sink
            .step_events()
            .into_iter()
            .filter(|step| step.kind == "notice")
            .collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].step_index, 1);
        assert_eq!(notices[0].name, "json_decision");
        assert_eq!(notices[0].status, "failed");
        assert!(notices[0].summary.contains("重试"));

        let deltas = sink.delta_events();
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].delta, "重试后成功");
        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let messages = load_messages(&check_conn, &result.conversation_id);
        assert_eq!(messages[1].1.content, "重试后成功");
        assert_eq!(messages[1].1.status, "complete");
    }

    #[test]
    fn agent_json_mode_second_parse_failure_returns_tool_calling_unsupported() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        set_ollama_capabilities(&conn, json!({"tool_calling": "json"}));
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        transport.push_response(stream_response(&["不是 JSON"]));
        transport.push_response(stream_response(&[
            r#"{"tool":"get_note","arguments":"not-an-object"}"#,
        ]));

        let result = service
            .start_chat_run(None, "请整理当前笔记", &agent_options(None))
            .expect("启动 JSON 整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "error");
        assert_eq!(
            finished[0].error_code.as_deref(),
            Some("TOOL_CALLING_UNSUPPORTED")
        );
        assert_eq!(
            finished[0].error_message.as_deref(),
            Some(AGENT_JSON_INVALID_DECISION_MESSAGE)
        );
        assert!(finished[0].action_ids.is_empty());
        assert_eq!(transport.requests().len(), 2, "二次失败后不得继续请求");
        assert!(sink.delta_events().is_empty(), "非法 JSON 不得作为正文输出");
        assert!(sink
            .step_events()
            .iter()
            .filter(|step| step.kind == "notice" && step.status == "failed")
            .count()
            >= 2);

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let messages = load_messages(&check_conn, &result.conversation_id);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].1.status, "error");
        assert_eq!(messages[1].1.content, "");
        assert_eq!(
            messages[1].1.error_code.as_deref(),
            Some("TOOL_CALLING_UNSUPPORTED")
        );
        assert_eq!(count_rows(&check_conn, "chat_actions"), 0);
        assert_eq!(count_rows(&check_conn, "chat_messages"), 2);
    }

    #[test]
    fn agent_json_mode_proposal_loop_reuses_pending_action_path() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        set_ollama_capabilities(&conn, json!({"tool_calling": "json"}));
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        let decision_value = json!({
            "tool": "propose_update_note",
            "arguments": {
                "note_id": "n1",
                "title": "链表笔记（JSON整理）",
                "content": "JSON 整理后的正文",
                "reason": "整理结构"
            }
        });
        let decision = decision_value.to_string();
        transport.push_response(stream_response(&[decision.as_str()]));
        transport.push_response(stream_response(&[
            r#"{"final":"已生成 1 项待确认操作，请在下方卡片中确认。"}"#,
        ]));

        let result = service
            .start_chat_run(None, "请整理当前笔记", &agent_options(Some("kp1")))
            .expect("启动 JSON 整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);
        assert_eq!(finished[0].action_ids.len(), 1);
        let action_id = finished[0].action_ids[0].clone();

        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|request| request.tools.is_none()));
        let second_messages = &requests[1].messages;
        assert_eq!(second_messages.len(), 4);
        assert_eq!(second_messages[2].role, "assistant");
        let replayed: Value =
            serde_json::from_str(&second_messages[2].content).expect("回放决策应为 JSON");
        assert_eq!(replayed, decision_value);
        assert!(second_messages[2].tool_calls.is_none());
        assert_eq!(second_messages[3].role, "user");
        assert!(second_messages[3].content.contains("【工具结果】"));
        assert!(second_messages[3]
            .content
            .contains(&format!("\"action_id\":\"{action_id}\"")));
        assert!(second_messages[3]
            .content
            .contains("\"status\":\"pending_user_confirmation\""));

        let proposal_steps: Vec<ChatStepEvent> = sink
            .step_events()
            .into_iter()
            .filter(|step| step.kind == "proposal")
            .collect();
        assert_eq!(proposal_steps.len(), 2);
        assert_eq!(proposal_steps[0].status, "running");
        assert_eq!(proposal_steps[0].name, "propose_update_note");
        assert_eq!(proposal_steps[0].step_index, 1);
        assert_eq!(proposal_steps[0].action_id, None);
        assert_eq!(proposal_steps[1].status, "done");
        assert_eq!(
            proposal_steps[1].action_id.as_deref(),
            Some(action_id.as_str())
        );
        assert!(proposal_steps[1].summary.contains(&action_id));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 1);
        let (conversation_id, message_id, action_type, title, _input_json, status, _preview_json) =
            load_action_row(&check_conn, &action_id);
        assert_eq!(conversation_id, result.conversation_id);
        assert_eq!(message_id, result.assistant_message_id);
        assert_eq!(action_type, "update_note");
        assert_eq!(title, "改写笔记：链表笔记（JSON整理）");
        assert_eq!(status, "pending");
        let (note_title, note_content): (String, String) = check_conn
            .query_row(
                "SELECT title, content FROM notes WHERE id = 'n1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取笔记失败");
        assert_eq!(note_title, "链表笔记", "提案不得直接修改业务表");
        assert_eq!(note_content, "链表正文");
        let messages = load_messages(&check_conn, &result.conversation_id);
        assert_eq!(messages.len(), 2);
        assert_eq!(
            messages[1].1.content,
            "已生成 1 项待确认操作，请在下方卡片中确认。"
        );
        assert_eq!(messages[1].1.status, "complete");
    }

    #[test]
    fn agent_multiple_tool_calls_execute_by_index_and_sanitize_replay_arguments() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        transport.push_response(agent_stream_response(
            &[],
            &[
                (1, Some("call_bad"), "get_note", "{not-json"),
                (0, Some("call_ok"), "list_courses", "{}"),
            ],
        ));
        transport.push_response(stream_response(&["多工具调用已处理"]));

        let result = service
            .start_chat_run(None, "同时调用两个工具", &agent_options(None))
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(transport.requests().len(), 2);

        let steps = sink.step_events();
        let names: Vec<(&str, &str, &str)> = steps
            .iter()
            .map(|step| (step.kind.as_str(), step.name.as_str(), step.status.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("tool_call", "list_courses", "running"),
                ("tool_result", "list_courses", "done"),
                ("tool_call", "get_note", "running"),
                ("tool_result", "get_note", "failed"),
            ],
            "应按 index 升序执行并配对事件"
        );
        assert!(steps[3].summary.contains("INVALID_ARGUMENTS"));

        let requests = transport.requests();
        let second_messages = &requests[1].messages;
        assert_eq!(second_messages.len(), 5);
        let assistant = &second_messages[2];
        assert_eq!(assistant.role, "assistant");
        let replay_calls = assistant
            .tool_calls
            .as_ref()
            .expect("应回放全部 tool_calls");
        assert_eq!(replay_calls.len(), 2);
        assert_eq!(replay_calls[0].id, "call_ok");
        assert_eq!(replay_calls[0].function.arguments, "{}");
        assert_eq!(replay_calls[1].id, "call_bad");
        assert_eq!(replay_calls[1].function.arguments, "{}");
        assert_eq!(second_messages[3].role, "tool");
        assert_eq!(second_messages[3].tool_call_id.as_deref(), Some("call_ok"));
        assert_eq!(second_messages[4].role, "tool");
        assert_eq!(second_messages[4].tool_call_id.as_deref(), Some("call_bad"));
        let broken_args_error: Value =
            serde_json::from_str(&second_messages[4].content).expect("错误信封应为 JSON");
        assert_eq!(
            broken_args_error["error"]["code"],
            json!("INVALID_ARGUMENTS")
        );

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(assistant.content, "多工具调用已处理");
    }

    #[test]
    fn agent_proposal_dedupe_reuses_pending_and_conflicts_with_applied() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        let proposal_args = json!({
            "note_id": "n1",
            "content": "去重后的整理正文",
            "reason": "第一次"
        })
        .to_string();
        let proposal_args_reason_changed = json!({
            "note_id": "n1",
            "content": "去重后的整理正文",
            "reason": "不同理由"
        })
        .to_string();
        transport.push_response(agent_stream_response(
            &[],
            &[
                (
                    0,
                    Some("call_p1"),
                    "propose_update_note",
                    proposal_args.as_str(),
                ),
                (
                    1,
                    Some("call_p2"),
                    "propose_update_note",
                    proposal_args_reason_changed.as_str(),
                ),
            ],
        ));
        transport.push_response(stream_response(&["已生成 1 项待确认操作"]));

        let first = service
            .start_chat_run(None, "整理并去重", &agent_options(Some("kp1")))
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].action_ids.len(), 1);
        let action_id = finished[0].action_ids[0].clone();
        let proposal_steps: Vec<ChatStepEvent> = sink
            .step_events()
            .into_iter()
            .filter(|step| step.kind == "proposal" && step.status == "done")
            .collect();
        assert_eq!(proposal_steps.len(), 2);
        assert_eq!(proposal_steps[0].action_id.as_deref(), Some(action_id.as_str()));
        assert_eq!(proposal_steps[1].action_id.as_deref(), Some(action_id.as_str()));
        assert!(proposal_steps[0].summary.contains("已生成"));
        assert!(proposal_steps[1].summary.contains("已存在"));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 1);
        check_conn
            .execute(
                "UPDATE chat_actions SET status = 'applied' WHERE id = ?1",
                params![action_id],
            )
            .expect("模拟动作已应用失败");
        drop(check_conn);

        transport.push_response(agent_stream_response(
            &[],
            &[(
                0,
                Some("call_p3"),
                "propose_update_note",
                proposal_args.as_str(),
            )],
        ));
        transport.push_response(stream_response(&["相同提案已应用"]));
        let second = service
            .start_chat_run(
                Some(&first.conversation_id),
                "再次整理",
                &agent_options(Some("kp1")),
            )
            .expect("启动第二次运行失败");
        let finished = wait_for_finished(&sink, 2);
        assert_eq!(finished[1].status, "complete");
        assert!(finished[1].action_ids.is_empty());

        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        let conflict_tool_message = requests[3]
            .messages
            .last()
            .expect("应有 tool 消息");
        assert_eq!(conflict_tool_message.role, "tool");
        let conflict: Value =
            serde_json::from_str(&conflict_tool_message.content).expect("拒绝信封应为 JSON");
        assert_eq!(conflict["status"], json!("rejected_by_validation"));
        assert_eq!(conflict["error"]["code"], json!("CONFLICT"));

        let failed_step = sink
            .step_events()
            .into_iter()
            .filter(|step| step.run_id == second.run_id && step.kind == "proposal")
            .find(|step| step.status == "failed")
            .expect("应有失败提案步骤");
        assert!(failed_step.summary.contains("CONFLICT"));
        assert_eq!(failed_step.action_id, None);

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 1);
    }

    #[test]
    fn agent_scripted_suggest_relations_scenario_creates_pending_relation_action() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        conn.execute_batch(
            "
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp2', 'c1', NULL, '树', '树结构',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入测试知识点失败");
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        transport.push_response(agent_stream_response(
            &[],
            &[(
                0,
                Some("call_points"),
                "list_knowledge_points",
                r#"{"course_id":"c1"}"#,
            )],
        ));
        transport.push_response(agent_stream_response(
            &[],
            &[(0, Some("call_types"), "list_relation_types", "{}")],
        ));
        let relation_args = json!({
            "source_point_id": "kp1",
            "target_point_id": "kp2",
            "relation_type": "related",
            "description": "线性表与树同属数据结构基础"
        })
        .to_string();
        transport.push_response(agent_stream_response(
            &[],
            &[(0, None, "propose_create_relation", relation_args.as_str())],
        ));
        transport.push_response(stream_response(&[
            "已生成 1 项待确认操作，请在下方卡片中确认。",
        ]));

        let result = service
            .start_chat_run(None, "建议知识点关联", &agent_options(Some("kp1")))
            .expect("启动关联整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].action_ids.len(), 1);
        let action_id = finished[0].action_ids[0].clone();

        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        let system_prompt = &requests[0].messages[0].content;
        assert!(system_prompt.contains(AGENT_SYSTEM_PROMPT));
        assert!(system_prompt.contains(AGENT_PRESET_SUGGEST_RELATIONS));
        assert!(system_prompt.contains("knowledge_point_id=kp1"));
        assert!(system_prompt.contains("其笔记：n1"));
        assert_eq!(requests[0].messages[1].content, "建议知识点关联");

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let (conversation_id, message_id, action_type, title, input_json, status, preview_json) =
            load_action_row(&check_conn, &action_id);
        assert_eq!(conversation_id, result.conversation_id);
        assert_eq!(message_id, result.assistant_message_id);
        assert_eq!(action_type, "create_relation");
        assert_eq!(title, "新建关联：线性表 → 相关知识 → 树");
        assert_eq!(status, "pending");
        let preview: Value = serde_json::from_str(&preview_json).expect("关联预览应为 JSON");
        assert_eq!(
            preview,
            json!({
                "source": { "id": "kp1", "title": "线性表" },
                "target": { "id": "kp2", "title": "树" },
                "relation_type": "related",
                "relation_label": "相关知识",
                "description": "线性表与树同属数据结构基础"
            })
        );
        let stored_input: Value = serde_json::from_str(&input_json).expect("关联入参应为 JSON");
        assert_eq!(stored_input["relation_type"], json!("related"));
        assert_eq!(count_rows(&check_conn, "knowledge_relations"), 0);
    }

    #[test]
    fn agent_scripted_supplement_tags_scenario_creates_pending_tag_action() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        conn.execute_batch(
            "INSERT INTO tags (id, name) VALUES ('t1', '考研');",
        )
        .expect("写入测试标签失败");
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        transport.push_response(agent_stream_response(
            &[],
            &[(0, Some("call_note"), "get_note", r#"{"note_id":"n1"}"#)],
        ));
        transport.push_response(agent_stream_response(
            &[],
            &[(0, Some("call_tags"), "list_tags", "{}")],
        ));
        transport.push_response(agent_stream_response(
            &[],
            &[(
                0,
                None,
                "propose_attach_tag",
                r#"{"note_id":"n1","tag_id":"t1"}"#,
            )],
        ));
        transport.push_response(stream_response(&[
            "已生成 1 项待确认操作，请在下方卡片中确认。",
        ]));

        let result = service
            .start_chat_run(None, "补充标签", &agent_options(Some("kp1")))
            .expect("启动标签整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].action_ids.len(), 1);
        let action_id = finished[0].action_ids[0].clone();

        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        let system_prompt = &requests[0].messages[0].content;
        assert!(system_prompt.contains(AGENT_SYSTEM_PROMPT));
        assert!(system_prompt.contains(AGENT_PRESET_SUPPLEMENT_TAGS));
        assert!(system_prompt.contains("knowledge_point_id=kp1"));
        assert_eq!(requests[0].messages[1].content, "补充标签");

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let (conversation_id, message_id, action_type, title, input_json, status, preview_json) =
            load_action_row(&check_conn, &action_id);
        assert_eq!(conversation_id, result.conversation_id);
        assert_eq!(message_id, result.assistant_message_id);
        assert_eq!(action_type, "attach_tag");
        assert_eq!(title, "给笔记「链表笔记」贴标签：考研");
        assert_eq!(status, "pending");
        let stored_input: Value = serde_json::from_str(&input_json).expect("标签入参应为 JSON");
        assert_eq!(stored_input, json!({ "note_id": "n1", "tag_id": "t1" }));
        let preview: Value = serde_json::from_str(&preview_json).expect("标签预览应为 JSON");
        assert_eq!(
            preview,
            json!({
                "note": { "id": "n1", "title": "链表笔记" },
                "tag": { "id": "t1", "name": "考研" },
                "tag_will_be_created": false
            })
        );
        assert_eq!(count_rows(&check_conn, "note_tags"), 0);
        assert_eq!(count_rows(&check_conn, "tags"), 1);
    }

    #[test]
    fn agent_proposal_limit_allows_ten_new_actions_per_run() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());
        let mut args_list = Vec::new();
        let mut ids = Vec::new();
        for index in 0..11 {
            args_list.push(
                json!({
                    "note_id": "n1",
                    "content": format!("整理正文 {index}")
                })
                .to_string(),
            );
            ids.push(format!("call_{index}"));
        }
        let calls: Vec<(usize, Option<&str>, &str, &str)> = args_list
            .iter()
            .enumerate()
            .map(|(index, args)| {
                (
                    index,
                    Some(ids[index].as_str()),
                    "propose_update_note",
                    args.as_str(),
                )
            })
            .collect();
        transport.push_response(agent_stream_response(&[], &calls));
        transport.push_response(stream_response(&["已生成 10 项待确认操作"]));

        let result = service
            .start_chat_run(None, "批量提案", &agent_options(None))
            .expect("启动运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].action_ids.len(), 10);

        let proposal_steps: Vec<ChatStepEvent> = sink
            .step_events()
            .into_iter()
            .filter(|step| step.kind == "proposal")
            .collect();
        let done_steps: Vec<&ChatStepEvent> = proposal_steps
            .iter()
            .filter(|step| step.status == "done")
            .collect();
        let failed_steps: Vec<&ChatStepEvent> = proposal_steps
            .iter()
            .filter(|step| step.status == "failed")
            .collect();
        assert_eq!(done_steps.len(), 10);
        assert_eq!(failed_steps.len(), 1);
        assert!(failed_steps[0].summary.contains("LIMIT_EXCEEDED"));
        let done_action_ids: Vec<String> = done_steps
            .iter()
            .filter_map(|step| step.action_id.clone())
            .collect();
        assert_eq!(finished[0].action_ids, done_action_ids);

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 10);
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(assistant.content, "已生成 10 项待确认操作");
    }

    fn seed_newer_other_note(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES
                ('n2', 'kp1', '较新笔记B', 'OTHER_B_UNIQUE 正文',
                 '2026-02-01T00:00:00Z', '2026-02-01T00:00:00Z');
            ",
        )
        .expect("写入较新对照笔记失败");
    }

    fn target_mention_options(target_id: &str, title: &str, end_offset: i64) -> ChatRunOptions {
        ChatRunOptions {
            mentions: vec![ChatMentionInput {
                note_id: target_id.to_string(),
                title: title.to_string(),
                start_offset: 0,
                end_offset,
            }],
            ..agent_options(Some("kp1"))
        }
    }

    #[test]
    fn agent_target_guard_rejects_newer_note_proposal_in_native_loop() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        seed_newer_other_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        let content = "@链表笔记 整理当前笔记";
        let update_args = json!({
            "note_id": "n2",
            "content": "试图改写非目标笔记 B",
            "reason": "错误目标"
        })
        .to_string();
        transport.push_response(agent_stream_response(
            &[],
            &[(0, Some("call_wrong_target"), "propose_update_note", update_args.as_str())],
        ));
        transport.push_response(stream_response(&["目标保护已生效，未创建改写 B 的提案。"]));

        let options = target_mention_options("n1", "链表笔记", 5);
        let result = service
            .start_chat_run(None, content, &options)
            .expect("启动整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);
        assert!(finished[0].action_ids.is_empty());

        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        let system_prompt = &requests[0].messages[0].content;
        assert!(system_prompt.contains("【明确目标】"));
        assert!(system_prompt.contains("note_id=n1"));
        assert!(system_prompt.contains("标题=链表笔记"));
        assert!(
            system_prompt.chars().count() <= 2200,
            "提示词超出预算：{}",
            system_prompt.chars().count()
        );
        assert!(!system_prompt.contains("其笔记：n2"));
        assert!(!system_prompt.contains("note_id=n2"));
        assert!(!system_prompt.contains("OTHER_B_UNIQUE"));
        assert!(
            requests[1]
                .messages
                .iter()
                .any(|message| message.content.contains("\"status\":\"rejected_by_validation\"")
                    && message
                        .content
                        .contains("当前整理目标为 @链表笔记，只能改写目标笔记")),
            "工具结果应返回目标保护拒绝：{:?}",
            requests[1].messages
        );

        let steps: Vec<ChatStepEvent> = sink
            .step_events()
            .into_iter()
            .filter(|step| step.kind == "proposal")
            .collect();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].status, "running");
        assert_eq!(steps[1].status, "failed");
        assert!(steps[1].summary.contains("VALIDATION_FAILED"));
        assert!(!steps[1].summary.contains("链表笔记"));
        assert_eq!(steps[1].action_id, None);

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 0);
        let (note_title, note_content): (String, String) = check_conn
            .query_row(
                "SELECT title, content FROM notes WHERE id = 'n2'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取 B 笔记失败");
        assert_eq!(note_title, "较新笔记B");
        assert_eq!(note_content, "OTHER_B_UNIQUE 正文");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
    }

    #[test]
    fn agent_target_guard_rejects_newer_note_proposal_in_json_loop() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        seed_newer_other_note(&conn);
        insert_ollama_provider(&conn);
        set_ollama_capabilities(&conn, json!({"tool_calling": "json"}));
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        let decision = json!({
            "tool": "propose_update_note",
            "arguments": {
                "note_id": "n2",
                "content": "JSON 试图改写 B",
                "reason": "错误目标"
            }
        })
        .to_string();
        transport.push_response(stream_response(&[decision.as_str()]));
        transport.push_response(stream_response(&[
            r#"{"final":"目标保护已生效，未创建改写 B 的提案。"}"#,
        ]));

        let options = target_mention_options("n1", "链表笔记", 5);
        let result = service
            .start_chat_run(None, "@链表笔记 整理当前笔记", &options)
            .expect("启动 JSON 整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);
        assert!(finished[0].action_ids.is_empty());

        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|request| request.tools.is_none()));
        let system_prompt = &requests[0].messages[0].content;
        assert!(system_prompt.contains("【明确目标】"));
        assert!(system_prompt.contains("note_id=n1"));
        assert!(!system_prompt.contains("其笔记：n2"));
        assert!(!system_prompt.contains("note_id=n2"));
        assert!(requests[1].messages.iter().any(|message| {
            message.content.contains("\"status\":\"rejected_by_validation\"")
                && message
                    .content
                    .contains("当前整理目标为 @链表笔记，只能改写目标笔记")
        }));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 0);
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(
            assistant.content,
            "目标保护已生效，未创建改写 B 的提案。"
        );
    }

    #[test]
    fn agent_target_guard_allows_proposal_to_target_note() {
        let (_dir, db_path, conn) = setup_file_db();
        seed_note(&conn);
        seed_newer_other_note(&conn);
        insert_ollama_provider(&conn);
        drop(conn);
        let (service, transport, sink) =
            create_test_service(&db_path, missing_registry(), memory_credentials());

        let update_args = json!({
            "note_id": "n1",
            "content": "目标笔记整理后的正文",
            "reason": "整理目标笔记"
        })
        .to_string();
        transport.push_response(agent_stream_response(
            &[],
            &[(0, Some("call_target"), "propose_update_note", update_args.as_str())],
        ));
        transport.push_response(stream_response(&["已为目标笔记生成待确认提案。"]));

        let options = target_mention_options("n1", "链表笔记", 5);
        let result = service
            .start_chat_run(None, "@链表笔记 整理当前笔记", &options)
            .expect("启动整理运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);
        assert_eq!(finished[0].action_ids.len(), 1);

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        assert_eq!(count_rows(&check_conn, "chat_actions"), 1);
        let (_conversation_id, _message_id, action_type, title, input_json, status, _preview_json) =
            load_action_row(&check_conn, &finished[0].action_ids[0]);
        assert_eq!(action_type, "update_note");
        assert_eq!(title, "改写笔记：链表笔记");
        assert_eq!(status, "pending");
        let stored_input: Value =
            serde_json::from_str(&input_json).expect("动作 input_json 应为 JSON");
        assert_eq!(stored_input["note_id"], json!("n1"));
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
    }

    #[test]
    fn qa_mentions_limit_retrieval_to_selected_notes_before_top_k() {
        let (_dir, db_path, mut conn) = setup_file_db();
        seed_note(&conn);
        seed_newer_other_note(&conn);
        insert_ollama_provider(&conn);
        let (profile, registry) = install_index(&mut conn);
        insert_note_chunk(
            &conn,
            &profile.id,
            "chunk-a",
            "A_UNIQUE 链表复杂度为 O(n)",
            &[0.8, 0.6, 0.0, 0.0],
        );
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id,
                 knowledge_point_id, course_id, chunk_index, heading, content,
                 content_hash, embedding, token_count, updated_at)
             VALUES ('chunk-b', ?1, 1, 'note', 'n2', 'n2', 'kp1', 'c1', 0,
                     '第二章', 'B_UNIQUE 不应命中的内容', 'hash-chunk-b', ?2, 1,
                     '2026-01-02T00:00:00Z')",
            params![
                profile.id,
                encode_embedding_blob(&[1.0, 0.0, 0.0, 0.0])
            ],
        )
        .expect("写入 B 索引块失败");
        register_recording_engine(&registry, &profile, vec![1.0, 0.0, 0.0, 0.0]);
        let registry = Arc::new(registry);
        drop(conn);

        let (service, transport, sink) =
            create_test_service(&db_path, registry, memory_credentials());
        transport.push_response(stream_response(&["根据 A 笔记回答 [1]"]));

        let options = ChatRunOptions {
            mode: "qa".to_string(),
            top_k: Some(1),
            mentions: vec![ChatMentionInput {
                note_id: "n1".to_string(),
                title: "链表笔记".to_string(),
                start_offset: 0,
                end_offset: 5,
            }],
            ..ChatRunOptions::default()
        };
        let result = service
            .start_chat_run(None, "@链表笔记 比较链表", &options)
            .expect("启动问答运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);

        let started = sink.started_events();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].retrieval_status, "ok");
        assert_eq!(started[0].sources.len(), 1);
        assert_eq!(started[0].sources[0].chunk_id, "chunk-a");
        assert_eq!(started[0].sources[0].note_id.as_deref(), Some("n1"));
        assert_eq!(
            started[0].sources[0].snippet,
            "A_UNIQUE 链表复杂度为 O(n)"
        );
        assert!(!started[0].sources[0].snippet.contains("B_UNIQUE"));
        assert_eq!(finished[0].action_ids.len(), 0);

        let request = transport.last_request().expect("应记录传输请求");
        let system_prompt = &request.messages[0].content;
        assert!(system_prompt.contains(QA_SYSTEM_PROMPT));
        assert!(system_prompt.contains("A_UNIQUE 链表复杂度为 O(n)"));
        assert!(system_prompt.contains(QA_MENTION_SCOPE_NOTE));
        assert!(!system_prompt.contains("B_UNIQUE"));
        assert!(!system_prompt.contains("较新笔记B"));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.status, "complete");
        assert_eq!(assistant.retrieval_status.as_deref(), Some("ok"));
        let sources: Vec<ChatSource> = serde_json::from_str(
            assistant.sources_json.as_deref().expect("应写入 sources_json"),
        )
        .expect("sources_json 应可解析");
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].chunk_id, "chunk-a");
    }

    #[test]
    fn qa_mention_scope_empty_does_not_fallback_to_unselected_notes() {
        let (_dir, db_path, mut conn) = setup_file_db();
        seed_note(&conn);
        seed_newer_other_note(&conn);
        conn.execute(
            "INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n3', 'kp1', '无索引笔记', '未建立索引的正文',
                     '2026-01-03T00:00:00Z', '2026-01-03T00:00:00Z')",
            [],
        )
        .expect("写入无索引笔记失败");
        insert_ollama_provider(&conn);
        let (profile, registry) = install_index(&mut conn);
        insert_note_chunk(
            &conn,
            &profile.id,
            "chunk-a",
            "A_UNIQUE 不应回退命中的内容",
            &[1.0, 0.0, 0.0, 0.0],
        );
        register_recording_engine(&registry, &profile, vec![1.0, 0.0, 0.0, 0.0]);
        let registry = Arc::new(registry);
        drop(conn);

        let (service, transport, sink) =
            create_test_service(&db_path, registry, memory_credentials());
        transport.push_response(stream_response(&["笔记中未找到相关内容"]));

        let options = ChatRunOptions {
            mode: "qa".to_string(),
            mentions: vec![ChatMentionInput {
                note_id: "n3".to_string(),
                title: "无索引笔记".to_string(),
                start_offset: 0,
                end_offset: 6,
            }],
            ..ChatRunOptions::default()
        };
        let result = service
            .start_chat_run(None, "@无索引笔记 提问", &options)
            .expect("启动问答运行失败");
        let finished = wait_for_finished(&sink, 1);
        assert_eq!(finished[0].status, "complete");
        assert_eq!(finished[0].error_code, None);

        let started = sink.started_events();
        assert_eq!(started[0].retrieval_status, "empty");
        assert!(started[0].sources.is_empty());

        let request = transport.last_request().expect("应记录传输请求");
        let system_prompt = &request.messages[0].content;
        assert!(system_prompt.contains(QA_NO_REFERENCE_INSTRUCTION));
        assert!(!system_prompt.contains("A_UNIQUE"));
        assert!(!system_prompt.contains(QA_MENTION_SCOPE_NOTE));

        let check_conn = db::open_connection(&db_path).expect("打开检查连接失败");
        let assistant = load_message(&check_conn, &result.assistant_message_id);
        assert_eq!(assistant.retrieval_status.as_deref(), Some("empty"));
        assert_eq!(assistant.sources_json.as_deref(), Some("[]"));
    }
}
