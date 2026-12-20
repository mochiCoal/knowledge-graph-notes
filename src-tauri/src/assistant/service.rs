//! 学习助手运行编排与事件（A5 / §3.2 / D10 / D13）。
//!
//! `start_chat_run` 在同步阶段完成输入校验、闸门校验、会话懒创建与
//! user / assistant 占位消息的短事务写入；后台 worker 使用独立数据库连接
//! 完成检索、提示词组装、流式请求、终态落库与 `chat://*` 事件发送。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

use crate::assistant::gate::{ResolvedChatProvider, resolve_chat_provider};
use crate::assistant::prompt::{
    HistoryMessage, QA_USER_INPUT_MAX_CHARS, QaContext, build_qa_context_with_top_k,
    build_qa_messages,
};
use crate::assistant::transport::{
    ChatStreamStatus, ChatTransport, ChatTransportError, ChatTransportRequest,
};
use crate::db;
use crate::models::assistant::{
    ChatDeltaEvent, ChatRunFinishedEvent, ChatRunOptions, ChatRunStartResult,
    ChatRunStartedEvent,
};
use crate::rag::credentials::CredentialStore;
use crate::rag::embedding::EmbeddingEngineRegistry;

pub const CHAT_RUN_STARTED_EVENT: &str = "chat://run-started";
pub const CHAT_DELTA_EVENT: &str = "chat://delta";
pub const CHAT_RUN_FINISHED_EVENT: &str = "chat://run-finished";

pub const CHAT_RUN_ACTIVE: &str = "CHAT_RUN_ACTIVE: 当前会话已有运行中的回答";
pub const CHAT_RUN_NOT_FOUND: &str = "CHAT_RUN_NOT_FOUND: 运行不存在或已结束";

const STATUS_COMPLETE: &str = "complete";
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_ERROR: &str = "error";

const MAX_CHAT_TOP_K: i64 = 20;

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

fn validate_content(content: &str) -> Result<String, String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(validation_error("消息内容不能为空"));
    }
    if content.chars().count() > QA_USER_INPUT_MAX_CHARS {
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
    fn emit_run_finished(&self, event: &ChatRunFinishedEvent);
}

pub struct NoopAssistantEventSink;

impl AssistantEventSink for NoopAssistantEventSink {
    fn emit_run_started(&self, _event: &ChatRunStartedEvent) {}
    fn emit_delta(&self, _event: &ChatDeltaEvent) {}
    fn emit_run_finished(&self, _event: &ChatRunFinishedEvent) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedAssistantEvent {
    RunStarted(ChatRunStartedEvent),
    Delta(ChatDeltaEvent),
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
        let resolved = resolve_chat_provider(
            &conn,
            self.credentials.as_ref(),
            options.provider_id.as_deref(),
            &options.mode,
        )?;
        if options.mode != "qa" {
            return Err(validation_error("当前版本仅支持 qa 模式"));
        }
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

    let qa_context = if context.options.use_retrieval {
        build_qa_context_with_top_k(
            &conn,
            &context.registry,
            &context.content,
            None,
            context.options.top_k,
        )
    } else {
        QaContext::skipped()
    };

    let messages = build_qa_messages(&context.content, &history, &qa_context);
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

    let outcome = if context.cancel.load(Ordering::SeqCst) {
        TerminalOutcome::cancelled(String::new())
    } else {
        execute_chat_stream(&context, messages)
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
        action_ids: Vec::new(),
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

#[allow(clippy::too_many_arguments)]
fn persist_run_start(
    conn: &mut Connection,
    existing_conversation_id: Option<&str>,
    conversation_id: &str,
    user_message_id: &str,
    assistant_message_id: &str,
    content: &str,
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
        let title = default_conversation_title(content);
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
    use crate::assistant::prompt::{QA_NO_REFERENCE_INSTRUCTION, QA_SYSTEM_PROMPT};
    use crate::assistant::transport::{
        ScriptedChatTransport, ScriptedResponse, ScriptedStep,
    };
    use crate::models::assistant::ChatSource;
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
}
