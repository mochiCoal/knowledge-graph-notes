//! Chat 传输层与 SSE 解析（A4 / §5.7 / §4.3–4.5）。
//!
//! 约定：
//! 1. 请求体仅包含 `model / messages / stream / tools?`；
//! 2. 解析器按行读取并容忍跨 chunk 的 JSON / UTF-8、CRLF、注释与未知帧；
//! 3. 错误映射与脱敏遵循 A0 冻结文案，不向错误串或日志输出 API Key、提示词与响应正文；
//! 4. 取消在下一分片 / 行到达或空闲超时兜底时生效，保留已生成内容并标记 `Cancelled`。

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::io::{self, BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::assistant::gate::ResolvedChatProvider;
use crate::assistant::prompt::PromptMessage;
use crate::rag::credentials::{CREDENTIAL_NOT_FOUND, CredentialStore};

pub const DEFAULT_OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
pub const MAX_ERROR_BODY_BYTES: u64 = 64 * 1024;
pub const MAX_ERROR_DETAIL_CHARS: usize = 200;

pub const CHAT_TIMEOUT_CODE: &str = "CHAT_TIMEOUT";
pub const CHAT_AUTH_FAILED_CODE: &str = "CHAT_AUTH_FAILED";
pub const CHAT_RATE_LIMITED_CODE: &str = "CHAT_RATE_LIMITED";
pub const CHAT_UNAVAILABLE_CODE: &str = "CHAT_UNAVAILABLE";
pub const CHAT_RESPONSE_INVALID_CODE: &str = "CHAT_RESPONSE_INVALID";
pub const VALIDATION_FAILED_CODE: &str = "VALIDATION_FAILED";

pub const TIMEOUT_MESSAGE: &str = "模型服务响应超时，请稍后重试";
pub const UNAVAILABLE_CONNECT_MESSAGE: &str = "无法连接模型服务，请检查网络或服务地址";
pub const UNAVAILABLE_READ_MESSAGE: &str = "读取模型响应失败，请检查网络连接";
pub const RESPONSE_INVALID_UNPARSABLE_MESSAGE: &str = "模型返回内容无法解析";
pub const RESPONSE_INVALID_EARLY_EOF_MESSAGE: &str = "模型响应流提前结束";
pub const RESPONSE_INVALID_NO_CONTENT_MESSAGE: &str = "模型未返回可用内容";

fn validation_error(message: impl AsRef<str>) -> String {
    format!("{VALIDATION_FAILED_CODE}: 参数不合法：{}", message.as_ref())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTransportError {
    code: &'static str,
    message: String,
}

impl ChatTransportError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn formatted(&self) -> String {
        self.to_string()
    }

    fn validation(message: impl Into<String>) -> Self {
        Self::new(VALIDATION_FAILED_CODE, message)
    }

    pub fn timeout() -> Self {
        Self::new(CHAT_TIMEOUT_CODE, TIMEOUT_MESSAGE)
    }

    pub fn unavailable_connect() -> Self {
        Self::new(CHAT_UNAVAILABLE_CODE, UNAVAILABLE_CONNECT_MESSAGE)
    }

    pub fn unavailable_read() -> Self {
        Self::new(CHAT_UNAVAILABLE_CODE, UNAVAILABLE_READ_MESSAGE)
    }

    fn response_invalid(message: &'static str) -> Self {
        Self::new(CHAT_RESPONSE_INVALID_CODE, message)
    }

    fn stream_error(detail: Option<&str>) -> Self {
        Self::new(
            CHAT_UNAVAILABLE_CODE,
            append_detail("模型服务返回错误".to_string(), detail),
        )
    }
}

impl fmt::Display for ChatTransportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ChatTransportError {}

impl From<ChatTransportError> for String {
    fn from(error: ChatTransportError) -> Self {
        error.to_string()
    }
}

fn append_detail(base: String, detail: Option<&str>) -> String {
    match detail.filter(|value| !value.is_empty()) {
        Some(detail) => format!("{base}：{detail}"),
        None => base,
    }
}

/// 发送给提供方的流式请求；`Debug` 输出对凭据与消息正文脱敏。
#[derive(Clone)]
pub struct ChatTransportRequest {
    pub url: String,
    pub bearer: Option<String>,
    pub model: String,
    pub messages: Vec<PromptMessage>,
    pub tools: Option<Vec<Value>>,
    pub timeout_ms: u64,
    pub cancel: Arc<AtomicBool>,
    pub disable_proxy: bool,
    pub output_limit: Option<(&'static str, usize)>,
    pub include_usage: bool,
    pub disable_thinking: bool,
}

impl fmt::Debug for ChatTransportRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChatTransportRequest")
            .field("url", &self.url)
            .field(
                "bearer",
                &self.bearer.as_ref().map(|_| "<redacted>"),
            )
            .field("model", &self.model)
            .field(
                "messages",
                &format_args!("<{} messages redacted>", self.messages.len()),
            )
            .field("tools", &self.tools.as_ref().map(Vec::len))
            .field("timeout_ms", &self.timeout_ms)
            .field("cancel", &"<cancel flag>")
            .field("disable_proxy", &self.disable_proxy)
            .finish()
    }
}

impl ChatTransportRequest {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        url: impl Into<String>,
        bearer: Option<String>,
        model: impl Into<String>,
        messages: Vec<PromptMessage>,
        tools: Option<Vec<Value>>,
        timeout_ms: u64,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            url: url.into(),
            bearer,
            model: model.into(),
            messages,
            tools,
            timeout_ms,
            cancel,
            disable_proxy: false,
            output_limit: None,
            include_usage: false,
            disable_thinking: false,
        }
    }

    pub fn with_disable_proxy(mut self, disable_proxy: bool) -> Self {
        self.disable_proxy = disable_proxy;
        self
    }

    /// 按 D2 构造端点并从 `CredentialStore` 读取云端对话提供方 Bearer（Ollama 不携带）。
    pub fn from_resolved_provider(
        provider: &ResolvedChatProvider,
        store: &dyn CredentialStore,
        messages: Vec<PromptMessage>,
        tools: Option<Vec<Value>>,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let url = build_chat_endpoint(&provider.kind, &provider.base_url)?;
        let model = provider.model.trim();
        if model.is_empty() {
            return Err(validation_error("model 不能为空"));
        }
        let bearer = match provider.kind.as_str() {
            "openai_compatible" => {
                let key_ref = provider
                    .credential_key
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| CREDENTIAL_NOT_FOUND.to_string())?;
                let secret = store
                    .get_secret(key_ref)?
                    .ok_or_else(|| CREDENTIAL_NOT_FOUND.to_string())?;
                if secret.trim().is_empty() {
                    return Err(CREDENTIAL_NOT_FOUND.to_string());
                }
                Some(secret)
            }
            "ollama" => None,
            other => {
                return Err(validation_error(format!(
                    "不支持的对话提供方类型：{other}"
                )));
            }
        };
        Ok(Self {
            url,
            bearer,
            model: model.to_string(),
            messages,
            tools,
            timeout_ms: provider.timeout_ms.max(1),
            cancel,
            disable_proxy: provider.kind == "ollama",
            output_limit: None,
            include_usage: false,
            disable_thinking: false,
        })
    }
}

pub fn build_chat_endpoint(kind: &str, base_url: &str) -> Result<String, String> {
    let raw = base_url.trim();
    let normalized = match kind {
        "openai_compatible" => raw.trim_end_matches('/').to_string(),
        "ollama" => {
            let base = if raw.is_empty() {
                DEFAULT_OLLAMA_BASE_URL
            } else {
                raw
            };
            let trimmed = base.trim_end_matches('/');
            if trimmed.ends_with("/v1") {
                trimmed.to_string()
            } else {
                format!("{trimmed}/v1")
            }
        }
        other => {
            return Err(validation_error(format!(
                "不支持的对话提供方类型：{other}"
            )));
        }
    };
    validate_base_url(&normalized)?;
    Ok(format!("{normalized}/chat/completions"))
}

fn validate_base_url(base: &str) -> Result<(), String> {
    let lower = base.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(validation_error("base_url 必须以 http:// 或 https:// 开头"));
    }
    let parsed = base
        .parse::<ureq::http::Uri>()
        .map_err(|_| validation_error("base_url 不是合法地址"))?;
    if parsed.host().map(str::is_empty).unwrap_or(true) {
        return Err(validation_error("base_url 缺少主机名"));
    }
    Ok(())
}

#[derive(Serialize)]
struct ChatRequestBody<'a> {
    model: &'a str,
    messages: &'a [PromptMessage],
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<&'a [Value]>,
}

fn serialize_request_body(request: &ChatTransportRequest) -> Result<String, ChatTransportError> {
    let body = ChatRequestBody {
        model: &request.model,
        messages: &request.messages,
        stream: true,
        tools: request.tools.as_deref(),
    };
    if request.output_limit.is_some() || request.include_usage || request.disable_thinking {
        let mut json = serde_json::to_value(body)
            .map_err(|_| ChatTransportError::validation("请求序列化失败"))?;
        if let Some((field, limit)) = request.output_limit {
            if !matches!(field, "max_tokens" | "max_completion_tokens") {
                return Err(ChatTransportError::validation("输出参数无效"));
            }
            json[field] = serde_json::json!(limit);
        }
        if request.include_usage {
            json["stream_options"] = serde_json::json!({"include_usage":true});
        }
        if request.disable_thinking {
            json["thinking"] = serde_json::json!({"type": "disabled"});
        }
        return Ok(json.to_string());
    }
    serde_json::to_string(&body).map_err(|_| ChatTransportError::validation("请求内容无法序列化"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatStreamStatus {
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatToolCall {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamOutcome {
    pub status: ChatStreamStatus,
    pub content: String,
    pub tool_calls: Vec<ChatToolCall>,
    pub finish_reason: Option<String>,
    pub usage: Option<(u64, u64)>,
    pub saw_done: bool,
    pub valid_frames: usize,
    pub skipped_lines: usize,
}

impl Default for StreamOutcome {
    fn default() -> Self {
        Self {
            status: ChatStreamStatus::Completed,
            content: String::new(),
            tool_calls: Vec::new(),
            finish_reason: None,
            usage: None,
            saw_done: false,
            valid_frames: 0,
            skipped_lines: 0,
        }
    }
}

pub trait ChatStream {
    /// 返回下一个非空正文增量；流结束或取消后返回 `None`。
    ///
    /// 失败时返回错误，已聚合的部分结果仍可通过 [`ChatStream::snapshot`] 读取。
    fn next_delta(&mut self) -> Result<Option<String>, ChatTransportError>;
    /// 结束流并执行冻结的终止校验；取消返回 `status = Cancelled` 而非错误。
    fn finish(&mut self) -> Result<StreamOutcome, ChatTransportError>;
    /// 当前已聚合结果快照（取消 / 错误时保留已生成内容与工具调用）。
    fn snapshot(&self) -> StreamOutcome;
}

pub trait ChatTransport: Send + Sync {
    fn stream_chat(
        &self,
        request: &ChatTransportRequest,
    ) -> Result<Box<dyn ChatStream>, ChatTransportError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParserState {
    Reading,
    Done,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Default)]
struct ToolCallAccumulator {
    index: usize,
    id: String,
    name: String,
    arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFeed {
    pub deltas: Vec<String>,
    pub error: Option<ChatTransportError>,
}

/// 独立 SSE 解析器：按字节增量输入，按 `\n` 分行并重组跨 chunk JSON / UTF-8。
pub struct SseParser {
    pending: Vec<u8>,
    content: String,
    tool_calls: BTreeMap<usize, ToolCallAccumulator>,
    finish_reason: Option<String>,
    usage: Option<(u64, u64)>,
    saw_done: bool,
    valid_frames: usize,
    skipped_lines: usize,
    state: ParserState,
    error: Option<ChatTransportError>,
    api_key: Option<String>,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    pub fn new() -> Self {
        Self::with_api_key(None)
    }

    pub fn with_api_key(api_key: Option<String>) -> Self {
        Self {
            pending: Vec::new(),
            content: String::new(),
            tool_calls: BTreeMap::new(),
            finish_reason: None,
            usage: None,
            saw_done: false,
            valid_frames: 0,
            skipped_lines: 0,
            state: ParserState::Reading,
            error: None,
            api_key,
        }
    }

    pub fn feed_bytes(&mut self, bytes: &[u8], cancel: &AtomicBool) -> SseFeed {
        let mut deltas = Vec::new();
        if let Some(error) = self.error.clone() {
            return SseFeed {
                deltas,
                error: Some(error),
            };
        }
        if matches!(self.state, ParserState::Done | ParserState::Cancelled) {
            return SseFeed {
                deltas,
                error: None,
            };
        }
        if cancel.load(Ordering::SeqCst) {
            self.mark_cancelled();
            return SseFeed {
                deltas,
                error: None,
            };
        }
        self.pending.extend_from_slice(bytes);
        loop {
            if cancel.load(Ordering::SeqCst) {
                self.mark_cancelled();
                return SseFeed {
                    deltas,
                    error: None,
                };
            }
            let Some(newline) = self.pending.iter().position(|byte| *byte == b'\n') else {
                break;
            };
            let mut line: Vec<u8> = self.pending.drain(..=newline).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if cancel.load(Ordering::SeqCst) {
                self.mark_cancelled();
                return SseFeed {
                    deltas,
                    error: None,
                };
            }
            match self.process_line(&line) {
                Ok(Some(delta)) => deltas.push(delta),
                Ok(None) => {}
                Err(error) => {
                    self.pending.clear();
                    return SseFeed {
                        deltas,
                        error: Some(error),
                    };
                }
            }
            if self.state != ParserState::Reading {
                self.pending.clear();
                break;
            }
        }
        SseFeed {
            deltas,
            error: None,
        }
    }

    pub fn finish(&mut self, cancel: &AtomicBool) -> Result<StreamOutcome, ChatTransportError> {
        if let Some(error) = self.error.clone() {
            return Err(error);
        }
        if cancel.load(Ordering::SeqCst) {
            self.mark_cancelled();
            return Ok(self.snapshot());
        }
        if self.state == ParserState::Cancelled {
            return Ok(self.snapshot());
        }
        if self.state == ParserState::Reading && !self.pending.is_empty() {
            let mut line = std::mem::take(&mut self.pending);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if let Err(error) = self.process_line(&line) {
                return Err(error);
            }
        }
        if self.valid_frames == 0 {
            let error = ChatTransportError::response_invalid(RESPONSE_INVALID_UNPARSABLE_MESSAGE);
            self.state = ParserState::Failed;
            self.error = Some(error.clone());
            return Err(error);
        }
        if !self.saw_done && self.finish_reason.is_none() {
            let error = ChatTransportError::response_invalid(RESPONSE_INVALID_EARLY_EOF_MESSAGE);
            self.state = ParserState::Failed;
            self.error = Some(error.clone());
            return Err(error);
        }
        if self.content.is_empty() && self.tool_calls.is_empty() {
            let error = ChatTransportError::response_invalid(RESPONSE_INVALID_NO_CONTENT_MESSAGE);
            self.state = ParserState::Failed;
            self.error = Some(error.clone());
            return Err(error);
        }
        self.state = ParserState::Done;
        Ok(self.snapshot())
    }

    pub fn snapshot(&self) -> StreamOutcome {
        StreamOutcome {
            status: if self.state == ParserState::Cancelled {
                ChatStreamStatus::Cancelled
            } else {
                ChatStreamStatus::Completed
            },
            content: self.content.clone(),
            tool_calls: self
                .tool_calls
                .values()
                .map(|item| ChatToolCall {
                    index: item.index,
                    id: item.id.clone(),
                    name: item.name.clone(),
                    arguments: item.arguments.clone(),
                })
                .collect(),
            finish_reason: self.finish_reason.clone(),
            usage: self.usage,
            saw_done: self.saw_done,
            valid_frames: self.valid_frames,
            skipped_lines: self.skipped_lines,
        }
    }

    pub fn mark_cancelled(&mut self) {
        if self.state != ParserState::Failed {
            self.state = ParserState::Cancelled;
        }
        self.pending.clear();
    }

    pub fn is_done(&self) -> bool {
        self.state == ParserState::Done
    }

    pub fn is_cancelled(&self) -> bool {
        self.state == ParserState::Cancelled
    }

    fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    fn process_line(&mut self, line_bytes: &[u8]) -> Result<Option<String>, ChatTransportError> {
        let line = match std::str::from_utf8(line_bytes) {
            Ok(line) => line,
            Err(_) => {
                self.skipped_lines += 1;
                return Ok(None);
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(':') {
            return Ok(None);
        }
        let Some(rest) = trimmed.strip_prefix("data:") else {
            return Ok(None);
        };
        let payload = rest.trim();
        if payload.is_empty() {
            return Ok(None);
        }
        if payload == "[DONE]" {
            self.saw_done = true;
            self.state = ParserState::Done;
            return Ok(None);
        }
        let value: Value = match serde_json::from_str(payload) {
            Ok(value) => value,
            Err(_) => {
                self.skipped_lines += 1;
                return Ok(None);
            }
        };
        let Some(object) = value.as_object() else {
            self.skipped_lines += 1;
            return Ok(None);
        };
        if let Some(usage) = object.get("usage") {
            if let (Some(input), Some(output)) = (
                usage["prompt_tokens"].as_u64(),
                usage["completion_tokens"].as_u64(),
            ) {
                self.usage = Some((input, output));
            }
        }
        if let Some(Value::Array(choices)) = object.get("choices") {
            self.valid_frames += 1;
            let mut delta_out = None;
            if let Some(Value::Object(choice)) = choices.first() {
                if let Some(Value::Object(delta)) = choice.get("delta") {
                    if let Some(Value::String(content)) = delta.get("content") {
                        if !content.is_empty() {
                            self.content.push_str(content);
                            delta_out = Some(content.clone());
                        }
                    }
                    if let Some(Value::Array(tool_calls)) = delta.get("tool_calls") {
                        for (position, item) in tool_calls.iter().enumerate() {
                            if let Some(item) = item.as_object() {
                                self.accumulate_tool_call(item, position);
                            }
                        }
                    }
                }
                if let Some(Value::String(reason)) = choice.get("finish_reason") {
                    if !reason.is_empty() {
                        self.finish_reason = Some(reason.clone());
                    }
                }
            }
            return Ok(delta_out);
        }
        if object.contains_key("error") {
            let detail = extract_error_detail(&value)
                .map(|raw| sanitize_detail(&raw, self.api_key.as_deref()))
                .filter(|detail| !detail.is_empty());
            let error = ChatTransportError::stream_error(detail.as_deref());
            self.state = ParserState::Failed;
            self.error = Some(error.clone());
            return Err(error);
        }
        self.skipped_lines += 1;
        Ok(None)
    }

    fn accumulate_tool_call(&mut self, item: &serde_json::Map<String, Value>, position: usize) {
        let index = item
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(position);
        let accumulator = self
            .tool_calls
            .entry(index)
            .or_insert_with(|| ToolCallAccumulator {
                index,
                ..Default::default()
            });
        if accumulator.id.is_empty() {
            if let Some(id) = item.get("id").and_then(Value::as_str) {
                if !id.is_empty() {
                    accumulator.id = id.to_string();
                }
            }
        }
        let Some(function) = item.get("function").and_then(Value::as_object) else {
            return;
        };
        if let Some(incoming) = function.get("name").and_then(Value::as_str) {
            merge_tool_name(&mut accumulator.name, incoming);
        }
        match function.get("arguments") {
            Some(Value::String(fragment)) if !fragment.is_empty() => {
                accumulator.arguments.push_str(fragment);
            }
            Some(argument @ Value::Object(_)) => {
                if let Ok(compact) = serde_json::to_string(argument) {
                    accumulator.arguments.push_str(&compact);
                }
            }
            _ => {}
        }
    }
}

fn merge_tool_name(current: &mut String, incoming: &str) {
    if incoming.is_empty() || current == incoming {
        return;
    }
    if current.is_empty() {
        *current = incoming.to_string();
    } else if incoming.starts_with(current.as_str()) {
        *current = incoming.to_string();
    } else if current.ends_with(incoming) {
        return;
    } else {
        current.push_str(incoming);
    }
}

fn extract_error_detail(value: &Value) -> Option<String> {
    if let Some(error) = value.get("error") {
        if let Some(message) = error.get("message").and_then(Value::as_str) {
            return Some(message.to_string());
        }
        if let Some(message) = error.as_str() {
            return Some(message.to_string());
        }
    }
    value
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn extract_error_detail_from_body(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    extract_error_detail(&value)
}

pub fn sanitize_detail(detail: &str, api_key: Option<&str>) -> String {
    let mut text = match api_key.filter(|key| !key.is_empty()) {
        Some(key) => detail.replace(key, "***"),
        None => detail.to_string(),
    };
    text = mask_bearer_tokens(&text);
    text = mask_sk_like_tokens(&text);
    let cleaned: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let collapsed = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate_error_detail(&collapsed)
}

fn mask_bearer_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        let is_bearer = cursor + 6 <= bytes.len()
            && bytes[cursor..cursor + 6].eq_ignore_ascii_case(b"bearer");
        if is_bearer {
            let previous_ok = if cursor == 0 {
                true
            } else {
                input[..cursor]
                    .chars()
                    .next_back()
                    .map(|ch| !ch.is_ascii_alphanumeric() && ch != '_')
                    .unwrap_or(true)
            };
            if previous_ok {
                let mut token_start = cursor + 6;
                let mut saw_whitespace = false;
                while token_start < bytes.len() {
                    let ch = input[token_start..].chars().next().expect("字符边界");
                    if ch.is_whitespace() {
                        saw_whitespace = true;
                        token_start += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if saw_whitespace && token_start < bytes.len() {
                    let mut token_end = token_start;
                    while token_end < bytes.len() {
                        let ch = input[token_end..].chars().next().expect("字符边界");
                        if ch.is_whitespace() {
                            break;
                        }
                        token_end += ch.len_utf8();
                    }
                    if token_end > token_start {
                        output.push_str("Bearer ***");
                        cursor = token_end;
                        continue;
                    }
                }
            }
        }
        let ch = input[cursor..].chars().next().expect("字符边界");
        output.push(ch);
        cursor += ch.len_utf8();
    }
    output
}

fn mask_sk_like_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        let is_sk = cursor + 3 <= bytes.len()
            && bytes[cursor].eq_ignore_ascii_case(&b's')
            && bytes[cursor + 1].eq_ignore_ascii_case(&b'k')
            && bytes[cursor + 2] == b'-';
        if is_sk {
            let previous_ok = if cursor == 0 {
                true
            } else {
                input[..cursor]
                    .chars()
                    .next_back()
                    .map(|ch| !ch.is_ascii_alphanumeric())
                    .unwrap_or(true)
            };
            if previous_ok {
                let mut end = cursor + 3;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric()
                        || bytes[end] == b'_'
                        || bytes[end] == b'-')
                {
                    end += 1;
                }
                if end - (cursor + 3) >= 8 {
                    output.push_str("sk-***");
                    cursor = end;
                    continue;
                }
            }
        }
        let ch = input[cursor..].chars().next().expect("字符边界");
        output.push(ch);
        cursor += ch.len_utf8();
    }
    output
}

fn truncate_error_detail(text: &str) -> String {
    if text.chars().count() <= MAX_ERROR_DETAIL_CHARS {
        return text.to_string();
    }
    let mut truncated: String = text.chars().take(MAX_ERROR_DETAIL_CHARS - 1).collect();
    truncated.push('…');
    truncated
}

fn map_send_error(error: ureq::Error) -> ChatTransportError {
    match error {
        ureq::Error::Timeout(_) => ChatTransportError::timeout(),
        _ => ChatTransportError::unavailable_connect(),
    }
}

fn map_body_read_error(error: &io::Error) -> ChatTransportError {
    if let Some(inner) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<ureq::Error>())
    {
        if matches!(inner, ureq::Error::Timeout(_)) {
            return ChatTransportError::timeout();
        }
    }
    if matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) {
        return ChatTransportError::timeout();
    }
    ChatTransportError::unavailable_read()
}

fn map_http_error(status: u16, body: &str, api_key: Option<&str>) -> ChatTransportError {
    let detail = extract_error_detail_from_body(body)
        .map(|raw| sanitize_detail(&raw, api_key))
        .filter(|detail| !detail.is_empty());
    let detail_ref = detail.as_deref();
    match status {
        401 | 403 => ChatTransportError::new(
            CHAT_AUTH_FAILED_CODE,
            append_detail(
                format!("模型服务认证失败，请检查 API Key（HTTP {status}）"),
                detail_ref,
            ),
        ),
        429 => ChatTransportError::new(
            CHAT_RATE_LIMITED_CODE,
            append_detail(
                "模型服务限流，请稍后重试（HTTP 429）".to_string(),
                detail_ref,
            ),
        ),
        _ => ChatTransportError::new(
            CHAT_UNAVAILABLE_CODE,
            append_detail(format!("模型服务返回错误（HTTP {status}）"), detail_ref),
        ),
    }
}

pub(crate) fn build_chat_agent(timeout_ms: u64, disable_proxy: bool) -> ureq::Agent {
    let tls_config = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let timeout = Some(Duration::from_millis(timeout_ms.max(1)));
    let mut builder = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .tls_config(tls_config)
        .timeout_resolve(timeout)
        .timeout_connect(timeout)
        .timeout_send_request(timeout)
        .timeout_send_body(timeout)
        .timeout_recv_response(timeout)
        .timeout_per_read(timeout)
        .timeout_per_write(timeout);
    if disable_proxy {
        builder = builder.proxy(None);
    }
    let config = builder.build();
    ureq::Agent::new_with_config(config)
}

#[derive(Debug, Default, Clone, Copy)]
pub struct UreqChatTransport;

impl UreqChatTransport {
    pub fn new() -> Self {
        Self
    }
}

struct UreqChatStream {
    parser: SseParser,
    reader: Option<BufReader<ureq::BodyReader<'static>>>,
    cancel: Arc<AtomicBool>,
    queue: VecDeque<String>,
    conclusion: Option<StreamConclusion>,
    line_buf: Vec<u8>,
}

#[derive(Debug, Clone)]
enum StreamConclusion {
    Outcome(StreamOutcome),
    Error(ChatTransportError),
}

fn conclusion_result(
    conclusion: &StreamConclusion,
) -> Result<StreamOutcome, ChatTransportError> {
    match conclusion {
        StreamConclusion::Outcome(outcome) => Ok(outcome.clone()),
        StreamConclusion::Error(error) => Err(error.clone()),
    }
}

impl UreqChatStream {
    fn new(
        parser: SseParser,
        reader: BufReader<ureq::BodyReader<'static>>,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            parser,
            reader: Some(reader),
            cancel,
            queue: VecDeque::new(),
            conclusion: None,
            line_buf: Vec::new(),
        }
    }

    fn finish_with_parser(&mut self) {
        if self.conclusion.is_some() {
            return;
        }
        self.conclusion = Some(match self.parser.finish(self.cancel.as_ref()) {
            Ok(outcome) => StreamConclusion::Outcome(outcome),
            Err(error) => StreamConclusion::Error(error),
        });
    }
}

impl ChatStream for UreqChatStream {
    fn next_delta(&mut self) -> Result<Option<String>, ChatTransportError> {
        loop {
            if let Some(delta) = self.queue.pop_front() {
                return Ok(Some(delta));
            }
            if let Some(conclusion) = &self.conclusion {
                return match conclusion {
                    StreamConclusion::Outcome(_) => Ok(None),
                    StreamConclusion::Error(error) => Err(error.clone()),
                };
            }
            if self.cancel.load(Ordering::SeqCst) {
                self.reader = None;
                self.parser.mark_cancelled();
                self.finish_with_parser();
                continue;
            }
            let Some(reader) = self.reader.as_mut() else {
                self.finish_with_parser();
                continue;
            };
            self.line_buf.clear();
            match reader.read_until(b'\n', &mut self.line_buf) {
                Ok(0) => {
                    self.reader = None;
                    if self.parser.has_pending() {
                        let feed = self.parser.feed_bytes(b"\n", self.cancel.as_ref());
                        self.queue.extend(feed.deltas);
                        if let Some(error) = feed.error {
                            self.conclusion = Some(StreamConclusion::Error(error));
                            continue;
                        }
                    }
                    self.finish_with_parser();
                }
                Err(error) => {
                    self.reader = None;
                    if self.cancel.load(Ordering::SeqCst) {
                        self.parser.mark_cancelled();
                        self.finish_with_parser();
                    } else {
                        self.conclusion =
                            Some(StreamConclusion::Error(map_body_read_error(&error)));
                    }
                }
                Ok(_) => {
                    if self.cancel.load(Ordering::SeqCst) {
                        self.reader = None;
                        self.parser.mark_cancelled();
                        self.finish_with_parser();
                        continue;
                    }
                    let feed = self.parser.feed_bytes(&self.line_buf, self.cancel.as_ref());
                    self.queue.extend(feed.deltas);
                    if let Some(error) = feed.error {
                        self.reader = None;
                        self.conclusion = Some(StreamConclusion::Error(error));
                        continue;
                    }
                    if self.parser.is_done() || self.parser.is_cancelled() {
                        self.reader = None;
                        self.finish_with_parser();
                    }
                }
            }
        }
    }

    fn finish(&mut self) -> Result<StreamOutcome, ChatTransportError> {
        if let Some(conclusion) = &self.conclusion {
            return conclusion_result(conclusion);
        }
        self.reader = None;
        if self.cancel.load(Ordering::SeqCst) {
            self.parser.mark_cancelled();
        }
        self.finish_with_parser();
        conclusion_result(self.conclusion.as_ref().expect("已完成终结"))
    }

    fn snapshot(&self) -> StreamOutcome {
        self.parser.snapshot()
    }
}

impl ChatTransport for UreqChatTransport {
    fn stream_chat(
        &self,
        request: &ChatTransportRequest,
    ) -> Result<Box<dyn ChatStream>, ChatTransportError> {
        let body = serialize_request_body(request)?;
        let agent = build_chat_agent(request.timeout_ms, request.disable_proxy);
        let mut builder = agent
            .post(request.url.as_str())
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream");
        if let Some(bearer) = request
            .bearer
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            builder = builder.header("Authorization", format!("Bearer {bearer}"));
        }
        let mut response = builder.send(body.as_bytes()).map_err(map_send_error)?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let error_body = response
                .body_mut()
                .with_config()
                .limit(MAX_ERROR_BODY_BYTES)
                .read_to_string()
                .unwrap_or_default();
            return Err(map_http_error(
                status,
                &error_body,
                request.bearer.as_deref(),
            ));
        }
        let reader = BufReader::new(response.into_body().into_reader());
        let parser = SseParser::with_api_key(request.bearer.clone());
        Ok(Box::new(UreqChatStream::new(
            parser,
            reader,
            request.cancel.clone(),
        )))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptedReadError {
    Timeout,
    Network,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptedStep {
    Chunk { bytes: Vec<u8>, delay_ms: u64 },
    Frame { data: String, delay_ms: u64 },
    ReadError(ScriptedReadError),
}

impl ScriptedStep {
    pub fn raw(text: impl AsRef<str>) -> Self {
        Self::Chunk {
            bytes: text.as_ref().as_bytes().to_vec(),
            delay_ms: 0,
        }
    }

    pub fn delayed_raw(text: impl AsRef<str>, delay_ms: u64) -> Self {
        Self::Chunk {
            bytes: text.as_ref().as_bytes().to_vec(),
            delay_ms,
        }
    }

    pub fn frame(data: impl Into<String>) -> Self {
        Self::Frame {
            data: data.into(),
            delay_ms: 0,
        }
    }

    pub fn delayed_frame(data: impl Into<String>, delay_ms: u64) -> Self {
        Self::Frame {
            data: data.into(),
            delay_ms,
        }
    }

    pub fn timeout() -> Self {
        Self::ReadError(ScriptedReadError::Timeout)
    }

    pub fn network_error() -> Self {
        Self::ReadError(ScriptedReadError::Network)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptedResponse {
    Stream(Vec<ScriptedStep>),
    HttpError { status: u16, body: String },
    TransportError(ChatTransportError),
}

/// 测试用脚本化传输：按顺序返回预设 SSE 帧、HTTP 错误、超时与延迟。
#[derive(Default)]
pub struct ScriptedChatTransport {
    responses: Mutex<VecDeque<ScriptedResponse>>,
    requests: Mutex<Vec<ChatTransportRequest>>,
}

impl ScriptedChatTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_response(&self, response: ScriptedResponse) {
        self.responses
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(response);
    }

    pub fn requests(&self) -> Vec<ChatTransportRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn last_request(&self) -> Option<ChatTransportRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .last()
            .cloned()
    }
}

fn wait_for_delay(delay_ms: u64, cancel: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_millis(delay_ms);
    loop {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let remaining = deadline.duration_since(now);
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

struct ScriptedChatStream {
    parser: SseParser,
    steps: VecDeque<ScriptedStep>,
    cancel: Arc<AtomicBool>,
    queue: VecDeque<String>,
    conclusion: Option<StreamConclusion>,
}

impl ScriptedChatStream {
    fn new(cancel: Arc<AtomicBool>, api_key: Option<String>, steps: Vec<ScriptedStep>) -> Self {
        Self {
            parser: SseParser::with_api_key(api_key),
            steps: steps.into(),
            cancel,
            queue: VecDeque::new(),
            conclusion: None,
        }
    }

    fn finish_with_parser(&mut self) {
        if self.conclusion.is_some() {
            return;
        }
        self.conclusion = Some(match self.parser.finish(self.cancel.as_ref()) {
            Ok(outcome) => StreamConclusion::Outcome(outcome),
            Err(error) => StreamConclusion::Error(error),
        });
    }

    fn apply_feed(&mut self, feed: SseFeed) {
        self.queue.extend(feed.deltas);
        if let Some(error) = feed.error {
            self.steps.clear();
            self.conclusion = Some(StreamConclusion::Error(error));
        } else if self.parser.is_cancelled() {
            self.steps.clear();
            self.finish_with_parser();
        } else if self.parser.is_done() {
            self.steps.clear();
            self.finish_with_parser();
        }
    }
}

impl ChatStream for ScriptedChatStream {
    fn next_delta(&mut self) -> Result<Option<String>, ChatTransportError> {
        loop {
            if let Some(delta) = self.queue.pop_front() {
                return Ok(Some(delta));
            }
            if let Some(conclusion) = &self.conclusion {
                return match conclusion {
                    StreamConclusion::Outcome(_) => Ok(None),
                    StreamConclusion::Error(error) => Err(error.clone()),
                };
            }
            if self.cancel.load(Ordering::SeqCst) {
                self.steps.clear();
                self.parser.mark_cancelled();
                self.finish_with_parser();
                continue;
            }
            let Some(step) = self.steps.pop_front() else {
                self.finish_with_parser();
                continue;
            };
            match step {
                ScriptedStep::Chunk { bytes, delay_ms } => {
                    if !wait_for_delay(delay_ms, self.cancel.as_ref()) {
                        self.steps.clear();
                        self.parser.mark_cancelled();
                        self.finish_with_parser();
                        continue;
                    }
                    let feed = self.parser.feed_bytes(&bytes, self.cancel.as_ref());
                    self.apply_feed(feed);
                }
                ScriptedStep::Frame { data, delay_ms } => {
                    if !wait_for_delay(delay_ms, self.cancel.as_ref()) {
                        self.steps.clear();
                        self.parser.mark_cancelled();
                        self.finish_with_parser();
                        continue;
                    }
                    let frame = format!("data: {data}\n\n");
                    let feed = self.parser.feed_bytes(frame.as_bytes(), self.cancel.as_ref());
                    self.apply_feed(feed);
                }
                ScriptedStep::ReadError(kind) => {
                    self.steps.clear();
                    let error = match kind {
                        ScriptedReadError::Timeout => ChatTransportError::timeout(),
                        ScriptedReadError::Network => ChatTransportError::unavailable_read(),
                    };
                    self.conclusion = Some(StreamConclusion::Error(error));
                }
            }
        }
    }

    fn finish(&mut self) -> Result<StreamOutcome, ChatTransportError> {
        if let Some(conclusion) = &self.conclusion {
            return conclusion_result(conclusion);
        }
        if self.cancel.load(Ordering::SeqCst) {
            self.parser.mark_cancelled();
        }
        self.finish_with_parser();
        conclusion_result(self.conclusion.as_ref().expect("已完成终结"))
    }

    fn snapshot(&self) -> StreamOutcome {
        self.parser.snapshot()
    }
}

impl ChatTransport for ScriptedChatTransport {
    fn stream_chat(
        &self,
        request: &ChatTransportRequest,
    ) -> Result<Box<dyn ChatStream>, ChatTransportError> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(request.clone());
        let response = self
            .responses
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
            .unwrap_or(ScriptedResponse::TransportError(
                ChatTransportError::unavailable_connect(),
            ));
        match response {
            ScriptedResponse::Stream(steps) => Ok(Box::new(ScriptedChatStream::new(
                request.cancel.clone(),
                request.bearer.clone(),
                steps,
            ))),
            ScriptedResponse::HttpError { status, body } => Err(map_http_error(
                status,
                &body,
                request.bearer.as_deref(),
            )),
            ScriptedResponse::TransportError(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::gate::ToolCallingMode;
    use crate::rag::credentials::MemoryCredentialStore;
    use serde_json::json;

    fn fake_key() -> &'static str {
        "sk-test-DUMMY-1234567890"
    }

    fn cancel_flag() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    fn prompt_message(role: &str, content: &str) -> PromptMessage {
        PromptMessage::new(role, content)
    }

    #[test]
    fn material_limits_and_usage_do_not_change_default_chat() {
        let mut request = make_request(None);
        assert!(
            !serialize_request_body(&request)
                .unwrap()
                .contains("stream_options")
        );
        request.include_usage = true;
        request.output_limit = Some(("max_completion_tokens", 555));
        let data: Value = serde_json::from_str(&serialize_request_body(&request).unwrap()).unwrap();
        assert!(data.get("thinking").is_none());
        request.disable_thinking = true;
        let explicit: Value =
            serde_json::from_str(&serialize_request_body(&request).unwrap()).unwrap();
        assert_eq!(explicit["thinking"]["type"], "disabled");
        assert_eq!(data["max_completion_tokens"], 555);
        assert_eq!(data["stream_options"]["include_usage"], true);
        let mut parser = SseParser::new();
        parser.feed_bytes(b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":30}}\n\n",&AtomicBool::new(false));
        assert_eq!(parser.snapshot().usage, Some((100, 30)));
        assert!(parser.snapshot().content.is_empty());
    }

    fn make_request(bearer: Option<&str>) -> ChatTransportRequest {
        ChatTransportRequest::new(
            "https://api.example.com/v1/chat/completions",
            bearer.map(str::to_string),
            "test-model",
            vec![
                prompt_message("system", "系统提示"),
                prompt_message("user", "你好"),
            ],
            None,
            60000,
            cancel_flag(),
        )
    }

    fn data_line(value: Value) -> String {
        format!("data: {value}\n\n")
    }

    fn feed_in_chunks(
        parser: &mut SseParser,
        bytes: &[u8],
        sizes: &[usize],
    ) -> (Vec<String>, Option<ChatTransportError>) {
        let cancel = AtomicBool::new(false);
        let mut deltas = Vec::new();
        let mut offset = 0;
        let mut round = 0;
        while offset < bytes.len() {
            let size = sizes[round % sizes.len()].max(1);
            let end = (offset + size).min(bytes.len());
            let feed = parser.feed_bytes(&bytes[offset..end], &cancel);
            deltas.extend(feed.deltas);
            if feed.error.is_some() {
                return (deltas, feed.error);
            }
            offset = end;
            round += 1;
        }
        (deltas, None)
    }

    fn finish_parser(parser: &mut SseParser) -> Result<StreamOutcome, ChatTransportError> {
        let cancel = AtomicBool::new(false);
        parser.finish(&cancel)
    }

    #[test]
    fn sse_parser_reassembles_split_json_and_utf8() {
        let stream = format!(
            ": keep-alive\n\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            data_line(json!({"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]})),
            data_line(json!({"choices":[{"index":0,"delta":{"reasoning_content":"内部推理","content":null},"finish_reason":null}]})),
            data_line(json!({"choices":[{"index":0,"delta":{"content":"你好，世界"},"finish_reason":null}]})),
            data_line(json!({"choices":[]})),
            data_line(json!({"choices":[{"index":0,"delta":{"content":"！"},"finish_reason":null}]})),
            data_line(json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})),
            "data: [DONE]\n",
        );
        let mut parser = SseParser::new();
        let (deltas, error) = feed_in_chunks(&mut parser, stream.as_bytes(), &[1, 2, 3, 5, 7]);
        assert!(error.is_none());
        assert_eq!(deltas, vec!["你好，世界".to_string(), "！".to_string()]);
        let outcome = finish_parser(&mut parser).unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Completed);
        assert_eq!(outcome.content, "你好，世界！");
        assert_eq!(outcome.finish_reason.as_deref(), Some("stop"));
        assert!(outcome.saw_done);
        assert_eq!(outcome.valid_frames, 6);
        assert_eq!(outcome.skipped_lines, 0);
    }

    #[test]
    fn sse_parser_tolerates_crlf_ollama_fields_and_last_finish_reason() {
        let raw = concat!(
            ": comment\r\n",
            "event: message\r\n",
            "id: 1\r\n",
            "retry: 1000\r\n",
            "data:{\"choices\":[{\"delta\":{\"content\":\"Ol\"}}],\"done\":false,\"created\":1}\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lama\"},\"finish_reason\":null}],\"model\":\"m\",\"system_fingerprint\":\"fp\"}\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"done\":true,\"done_reason\":\"stop\"}\r\n\r\n",
            "data: [DONE]\r\n"
        );
        let cancel = AtomicBool::new(false);
        let mut parser = SseParser::new();
        let feed = parser.feed_bytes(raw.as_bytes(), &cancel);
        assert!(feed.error.is_none());
        assert_eq!(feed.deltas, vec!["Ol".to_string(), "lama".to_string()]);
        let outcome = finish_parser(&mut parser).unwrap();
        assert_eq!(outcome.content, "Ollama");
        assert_eq!(outcome.finish_reason.as_deref(), Some("stop"));
        assert!(outcome.saw_done);
        assert_eq!(outcome.valid_frames, 3);
        assert_eq!(outcome.skipped_lines, 0);
    }

    #[test]
    fn sse_parser_skips_bad_and_unknown_frames() {
        let mut raw: Vec<u8> = Vec::new();
        raw.extend_from_slice(b": comment\n\n");
        raw.extend_from_slice(b"event: message\nid: 1\nretry: 5\n");
        raw.extend_from_slice(b"data:\n");
        raw.extend_from_slice(b"data:     \n");
        raw.extend_from_slice(b"data: not-json\n");
        raw.extend_from_slice(b"data: {\"unknown\":true}\n");
        raw.extend_from_slice(b"data: {\"choices\":\"not-array\"}\n");
        raw.extend_from_slice(b"data: \xFF\xFE\n");
        raw.extend_from_slice(
            format!(
                "data: {}\n",
                json!({"choices":[{"delta":{"content":"OK!"}}]})
            )
            .as_bytes(),
        );
        raw.extend_from_slice(
            format!(
                "data: {}\n",
                json!({"choices":[{"delta":{},"finish_reason":"stop"}]})
            )
            .as_bytes(),
        );
        raw.extend_from_slice(b"data: [DONE]\n");
        let cancel = AtomicBool::new(false);
        let mut parser = SseParser::new();
        let feed = parser.feed_bytes(&raw, &cancel);
        assert!(feed.error.is_none());
        assert_eq!(feed.deltas, vec!["OK!".to_string()]);
        let outcome = finish_parser(&mut parser).unwrap();
        assert_eq!(outcome.content, "OK!");
        assert_eq!(outcome.valid_frames, 2);
        assert_eq!(outcome.skipped_lines, 4);
    }

    #[test]
    fn sse_parser_aggregates_tool_calls_by_index_and_variants() {
        let raw = format!(
            "{}{}{}{}{}{}{}",
            data_line(json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"search_notes","arguments":""}}]}}]})),
            data_line(json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_2","type":"function","function":{"name":"get_note","arguments":""}}]}}]})),
            data_line(json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"query\":\""}}]}}]})),
            data_line(json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"function":{"arguments":"{\"note_id\":\"n-1\"}"}}]}}]})),
            data_line(json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"图谱\"}"}}]}}]})),
            data_line(json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]})),
            "data: [DONE]\n"
        );
        let cancel = AtomicBool::new(false);
        let mut parser = SseParser::new();
        let feed = parser.feed_bytes(raw.as_bytes(), &cancel);
        assert!(feed.error.is_none());
        assert!(feed.deltas.is_empty());
        let outcome = finish_parser(&mut parser).unwrap();
        assert_eq!(
            outcome.tool_calls,
            vec![
                ChatToolCall {
                    index: 0,
                    id: "call_1".to_string(),
                    name: "search_notes".to_string(),
                    arguments: "{\"query\":\"图谱\"}".to_string(),
                },
                ChatToolCall {
                    index: 1,
                    id: "call_2".to_string(),
                    name: "get_note".to_string(),
                    arguments: "{\"note_id\":\"n-1\"}".to_string(),
                },
            ]
        );
        assert_eq!(outcome.finish_reason.as_deref(), Some("tool_calls"));

        let tolerance = format!(
            "{}{}{}{}{}",
            data_line(json!({"choices":[{"delta":{"tool_calls":[{"id":"call_tol","type":"function","function":{"name":"get_"}}]}}]})),
            data_line(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"get_note","arguments":{"note_id":"n-9"}}}]}}]})),
            data_line(json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_other","function":{"name":"note","arguments":""}},{"index":1,"function":{"name":"ping","arguments":{}}}]}}]})),
            data_line(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]})),
            "data: [DONE]\n"
        );
        let mut parser = SseParser::new();
        let feed = parser.feed_bytes(tolerance.as_bytes(), &cancel);
        assert!(feed.error.is_none());
        let outcome = finish_parser(&mut parser).unwrap();
        assert_eq!(
            outcome.tool_calls,
            vec![
                ChatToolCall {
                    index: 0,
                    id: "call_tol".to_string(),
                    name: "get_note".to_string(),
                    arguments: "{\"note_id\":\"n-9\"}".to_string(),
                },
                ChatToolCall {
                    index: 1,
                    id: String::new(),
                    name: "ping".to_string(),
                    arguments: "{}".to_string(),
                },
            ]
        );
    }

    #[test]
    fn stream_error_frame_is_sanitized_and_keeps_partial_content() {
        let key = fake_key();
        let mut raw = data_line(json!({"choices":[{"delta":{"content":"部分回答"}}]}));
        raw.push_str(&format!(
            "data: {}\n",
            json!({"error":{"message": format!("upstream failed for {key}; Authorization: Bearer {key}\nline2")}})
        ));
        raw.push_str("data: [DONE]\n");
        let cancel = AtomicBool::new(false);
        let mut parser = SseParser::with_api_key(Some(key.to_string()));
        let feed = parser.feed_bytes(raw.as_bytes(), &cancel);
        let error = feed.error.expect("错误帧应返回错误");
        assert_eq!(error.code(), CHAT_UNAVAILABLE_CODE);
        assert!(error.message().starts_with("模型服务返回错误："));
        assert!(error.message().contains("***"));
        assert!(error.message().contains("Bearer ***"));
        assert!(!error.to_string().contains(key));
        assert!(!format!("{error:?}").contains(key));
        assert_eq!(parser.snapshot().content, "部分回答");
        assert_eq!(parser.snapshot().valid_frames, 1);

        let later = parser.feed_bytes(
            data_line(json!({"choices":[{"delta":{"content":"不应覆盖"}}]})).as_bytes(),
            &cancel,
        );
        assert!(later.deltas.is_empty());
        assert_eq!(later.error.unwrap().code(), CHAT_UNAVAILABLE_CODE);
        assert_eq!(parser.snapshot().content, "部分回答");
        assert_eq!(parser.finish(&cancel).unwrap_err().code(), CHAT_UNAVAILABLE_CODE);

        let mut ollama_parser = SseParser::new();
        let feed = ollama_parser.feed_bytes(
            b"data: {\"error\":\"model not found\"}\n",
            &cancel,
        );
        assert_eq!(
            feed.error.unwrap().to_string(),
            "CHAT_UNAVAILABLE: 模型服务返回错误：model not found"
        );
    }

    #[test]
    fn terminal_validation_matches_frozen_messages() {
        let mut empty = SseParser::new();
        let error = finish_parser(&mut empty).unwrap_err();
        assert_eq!(
            error.to_string(),
            "CHAT_RESPONSE_INVALID: 模型返回内容无法解析"
        );

        let cancel = AtomicBool::new(false);
        let mut truncated = SseParser::new();
        truncated.feed_bytes(
            data_line(json!({"choices":[{"delta":{"content":"半截"}}]})).as_bytes(),
            &cancel,
        );
        let error = finish_parser(&mut truncated).unwrap_err();
        assert_eq!(
            error.to_string(),
            "CHAT_RESPONSE_INVALID: 模型响应流提前结束"
        );
        assert_eq!(truncated.snapshot().content, "半截");

        let mut done_only = SseParser::new();
        done_only.feed_bytes(b"data: [DONE]\n", &cancel);
        assert_eq!(
            finish_parser(&mut done_only).unwrap_err().to_string(),
            "CHAT_RESPONSE_INVALID: 模型返回内容无法解析"
        );

        let mut no_content = SseParser::new();
        no_content.feed_bytes(
            data_line(json!({"choices":[{"delta":{},"finish_reason":"stop"}]})).as_bytes(),
            &cancel,
        );
        assert_eq!(
            finish_parser(&mut no_content).unwrap_err().to_string(),
            "CHAT_RESPONSE_INVALID: 模型未返回可用内容"
        );

        let mut finish_without_done = SseParser::new();
        finish_without_done.feed_bytes(
            format!(
                "data: {}\n",
                json!({"choices":[{"delta":{"content":"完整回答"},"finish_reason":"stop"}]})
            )
            .as_bytes(),
            &cancel,
        );
        let outcome = finish_parser(&mut finish_without_done).unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Completed);
        assert_eq!(outcome.content, "完整回答");
        assert_eq!(outcome.finish_reason.as_deref(), Some("stop"));
        assert!(!outcome.saw_done);

        let mut length_cut = SseParser::new();
        length_cut.feed_bytes(
            format!(
                "data: {}\n",
                json!({"choices":[{"delta":{"content":"被截断但可用"},"finish_reason":"length"}]})
            )
            .as_bytes(),
            &cancel,
        );
        let outcome = finish_parser(&mut length_cut).unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Completed);
        assert_eq!(outcome.finish_reason.as_deref(), Some("length"));
        assert_eq!(outcome.content, "被截断但可用");
    }

    #[test]
    fn sse_parser_cancel_between_lines_preserves_partial_content() {
        let cancel = AtomicBool::new(false);
        let mut parser = SseParser::new();
        let first = data_line(json!({"choices":[{"delta":{"content":"第一段"}}]}));
        let feed = parser.feed_bytes(first.as_bytes(), &cancel);
        assert_eq!(feed.deltas, vec!["第一段".to_string()]);

        cancel.store(true, Ordering::SeqCst);
        let second = data_line(json!({
            "choices":[{"delta":{"content":"不应出现"},"finish_reason":"stop"}]
        }));
        let feed = parser.feed_bytes(second.as_bytes(), &cancel);
        assert!(feed.deltas.is_empty());
        assert!(feed.error.is_none());
        assert!(parser.is_cancelled());
        let outcome = finish_parser(&mut parser).unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Cancelled);
        assert_eq!(outcome.content, "第一段");
        assert_eq!(outcome.finish_reason, None);

        let cancelled = AtomicBool::new(true);
        let mut cancelled_parser = SseParser::new();
        let feed = cancelled_parser.feed_bytes(b"data: [DONE]\n", &cancelled);
        assert!(feed.deltas.is_empty());
        let outcome = cancelled_parser.finish(&cancelled).unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Cancelled);
    }

    #[test]
    fn error_detail_sanitization_follows_frozen_rules() {
        let key = "sk-probe-DUMMY-123456";
        let raw = format!("Incorrect API key provided: {key}\nAuthorization: Bearer {key}");
        assert_eq!(
            sanitize_detail(&raw, Some(key)),
            "Incorrect API key provided: *** Authorization: Bearer ***"
        );
        assert_eq!(
            sanitize_detail(
                "invalid key sk-probe-DUMMY-123456 Authorization: Bearer sk-probe-DUMMY-123456\nline2",
                None
            ),
            "invalid key sk-*** Authorization: Bearer *** line2"
        );
        assert_eq!(
            sanitize_detail("BEARER abc.def\tnext", None),
            "Bearer *** next"
        );
        assert_eq!(
            sanitize_detail(
                "xsk-12345678 ask-12345678 sk-short sk-12345678",
                None
            ),
            "xsk-12345678 ask-12345678 sk-short sk-***"
        );
        assert_eq!(
            sanitize_detail("failed exact-secret", Some("exact-secret")),
            "failed ***"
        );
        assert_eq!(sanitize_detail(" \r\n\t ", None), "");

        let long_ascii = "a".repeat(230);
        let sanitized_ascii = sanitize_detail(&long_ascii, None);
        assert_eq!(sanitized_ascii.chars().count(), 200);
        assert_eq!(
            sanitized_ascii.chars().filter(|ch| *ch == 'a').count(),
            199
        );
        assert!(sanitized_ascii.ends_with('…'));

        let long_cjk = "汉".repeat(210);
        let sanitized_cjk = sanitize_detail(&long_cjk, None);
        assert_eq!(sanitized_cjk.chars().count(), 200);
        assert!(sanitized_cjk.ends_with('…'));
    }

    #[test]
    fn scripted_http_errors_map_to_frozen_codes_and_redact_keys() {
        let key = fake_key();
        let transport = ScriptedChatTransport::new();
        let call = |status: u16, body: String| {
            transport.push_response(ScriptedResponse::HttpError { status, body });
            transport
                .stream_chat(&make_request(Some(key)))
                .err()
                .expect("HTTP 错误应直接失败")
        };

        let error = call(
            401,
            json!({"error":{"message": format!("Incorrect API key provided: {key}\nAuthorization: Bearer {key}")}}).to_string(),
        );
        assert_eq!(error.code(), CHAT_AUTH_FAILED_CODE);
        assert!(error.message().starts_with(
            "模型服务认证失败，请检查 API Key（HTTP 401）：Incorrect API key provided: *** Authorization: Bearer ***"
        ));
        assert!(!error.to_string().contains(key));
        assert!(!format!("{error:?}").contains(key));

        let error = call(
            403,
            json!({"message": format!("Forbidden token {key}")}).to_string(),
        );
        assert_eq!(error.code(), CHAT_AUTH_FAILED_CODE);
        assert_eq!(
            error.message(),
            "模型服务认证失败，请检查 API Key（HTTP 403）：Forbidden token ***"
        );

        let error = call(
            429,
            json!({"error":{"message":"Rate limit reached"}}).to_string(),
        );
        assert_eq!(error.code(), CHAT_RATE_LIMITED_CODE);
        assert_eq!(
            error.message(),
            "模型服务限流，请稍后重试（HTTP 429）：Rate limit reached"
        );

        let error = call(
            404,
            json!({"error":"model 'test-model' not found"}).to_string(),
        );
        assert_eq!(error.code(), CHAT_UNAVAILABLE_CODE);
        assert_eq!(
            error.message(),
            "模型服务返回错误（HTTP 404）：model 'test-model' not found"
        );

        let error = call(400, json!({"message":"bad request"}).to_string());
        assert_eq!(error.code(), CHAT_UNAVAILABLE_CODE);
        assert_eq!(
            error.message(),
            "模型服务返回错误（HTTP 400）：bad request"
        );

        let error = call(500, "<html>secret stack trace</html>".to_string());
        assert_eq!(error.code(), CHAT_UNAVAILABLE_CODE);
        assert_eq!(error.message(), "模型服务返回错误（HTTP 500）");
        assert!(!error.to_string().contains("html"));

        let long_detail = "x".repeat(230);
        let error = call(
            502,
            json!({"error":{"message": long_detail}}).to_string(),
        );
        assert_eq!(error.code(), CHAT_UNAVAILABLE_CODE);
        let base = "模型服务返回错误（HTTP 502）：";
        let detail = error.message().strip_prefix(base).unwrap();
        assert_eq!(detail.chars().count(), 200);
        assert!(detail.ends_with('…'));

        let error = call(302, String::new());
        assert_eq!(error.code(), CHAT_UNAVAILABLE_CODE);
        assert_eq!(error.message(), "模型服务返回错误（HTTP 302）");

        assert_eq!(transport.requests().len(), 8);
    }

    #[test]
    fn scripted_transport_streams_qa_flow_and_records_request() {
        let transport = ScriptedChatTransport::new();
        let stream = format!(
            ": ping\n\n{}data: {}\ndata: [DONE]\n",
            data_line(json!({"choices":[{"delta":{"content":"知识点"}}]})),
            json!({"choices":[{"delta":{"content":"图谱"},"finish_reason":"stop"}]})
        );
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::raw(&stream[..8]),
            ScriptedStep::delayed_raw(&stream[8..], 1),
        ]));
        let request = make_request(None);
        let mut chat = transport.stream_chat(&request).unwrap();
        let mut deltas = Vec::new();
        while let Some(delta) = chat.next_delta().unwrap() {
            deltas.push(delta);
        }
        let outcome = chat.finish().unwrap();
        assert_eq!(deltas, vec!["知识点".to_string(), "图谱".to_string()]);
        assert_eq!(outcome.status, ChatStreamStatus::Completed);
        assert_eq!(outcome.content, "知识点图谱");
        assert_eq!(outcome.finish_reason.as_deref(), Some("stop"));
        assert!(outcome.saw_done);
        assert_eq!(outcome.valid_frames, 2);
        assert_eq!(chat.snapshot(), outcome);

        let requests = transport.requests();
        assert_eq!(requests.len(), 1);
        let recorded = transport.last_request().unwrap();
        assert_eq!(recorded.url, request.url);
        assert_eq!(recorded.model, request.model);
        assert_eq!(recorded.messages, request.messages);
        assert_eq!(recorded.bearer, None);
    }

    #[test]
    fn scripted_transport_aggregates_tool_calls_without_content() {
        let transport = ScriptedChatTransport::new();
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::frame(
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"list_","arguments":""}}]}}]}).to_string(),
            ),
            ScriptedStep::frame(
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"list_tags","arguments":"{\"limit\":"}}]}}]}).to_string(),
            ),
            ScriptedStep::frame(
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"5}"}}]}}]}).to_string(),
            ),
            ScriptedStep::frame(
                json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}).to_string(),
            ),
        ]));
        let mut chat = transport.stream_chat(&make_request(None)).unwrap();
        assert_eq!(chat.next_delta().unwrap(), None);
        let outcome = chat.finish().unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Completed);
        assert!(outcome.content.is_empty());
        assert_eq!(outcome.finish_reason.as_deref(), Some("tool_calls"));
        assert!(!outcome.saw_done);
        assert_eq!(
            outcome.tool_calls,
            vec![ChatToolCall {
                index: 0,
                id: "call_1".to_string(),
                name: "list_tags".to_string(),
                arguments: "{\"limit\":5}".to_string(),
            }]
        );
        assert_eq!(chat.snapshot(), outcome);
    }

    #[test]
    fn scripted_transport_maps_errors_and_preserves_partial_content() {
        let transport = ScriptedChatTransport::new();
        transport.push_response(ScriptedResponse::TransportError(
            ChatTransportError::timeout(),
        ));
        let error = transport
            .stream_chat(&make_request(None))
            .err()
            .unwrap();
        assert_eq!(
            error.to_string(),
            "CHAT_TIMEOUT: 模型服务响应超时，请稍后重试"
        );

        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::raw(&data_line(json!({"choices":[{"delta":{"content":"部分"}}]}))),
            ScriptedStep::timeout(),
        ]));
        let mut chat = transport.stream_chat(&make_request(None)).unwrap();
        assert_eq!(chat.next_delta().unwrap(), Some("部分".to_string()));
        let timeout = chat.next_delta().unwrap_err();
        assert_eq!(
            timeout.to_string(),
            "CHAT_TIMEOUT: 模型服务响应超时，请稍后重试"
        );
        assert_eq!(chat.snapshot().content, "部分");
        assert_eq!(chat.finish().unwrap_err(), timeout);

        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::raw(&data_line(json!({"choices":[{"delta":{"content":"先到"}}]}))),
            ScriptedStep::network_error(),
        ]));
        let mut chat = transport.stream_chat(&make_request(None)).unwrap();
        assert_eq!(chat.next_delta().unwrap(), Some("先到".to_string()));
        let error = chat.next_delta().unwrap_err();
        assert_eq!(
            error.to_string(),
            "CHAT_UNAVAILABLE: 读取模型响应失败，请检查网络连接"
        );
        assert_eq!(chat.snapshot().content, "先到");

        transport.push_response(ScriptedResponse::Stream(vec![]));
        let mut chat = transport.stream_chat(&make_request(None)).unwrap();
        let error = chat.next_delta().unwrap_err();
        assert_eq!(error.code(), CHAT_RESPONSE_INVALID_CODE);
        assert_eq!(error.message(), RESPONSE_INVALID_UNPARSABLE_MESSAGE);

        let transport = ScriptedChatTransport::new();
        let error = transport
            .stream_chat(&make_request(None))
            .err()
            .unwrap();
        assert_eq!(
            error.to_string(),
            "CHAT_UNAVAILABLE: 无法连接模型服务，请检查网络或服务地址"
        );
    }

    #[test]
    fn scripted_transport_cancels_between_frames_and_during_delay() {
        let transport = ScriptedChatTransport::new();
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::frame(
                json!({"choices":[{"delta":{"content":"第一段"}}]}).to_string(),
            ),
            ScriptedStep::frame(
                json!({"choices":[{"delta":{"content":"不应出现"},"finish_reason":"stop"}]})
                    .to_string(),
            ),
            ScriptedStep::frame("[DONE]".to_string()),
        ]));
        let cancel = cancel_flag();
        let mut request = make_request(None);
        request.cancel = cancel.clone();
        let mut chat = transport.stream_chat(&request).unwrap();
        assert_eq!(chat.next_delta().unwrap(), Some("第一段".to_string()));
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(chat.next_delta().unwrap(), None);
        let outcome = chat.finish().unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Cancelled);
        assert_eq!(outcome.content, "第一段");
        assert_eq!(outcome.finish_reason, None);

        let transport = ScriptedChatTransport::new();
        transport.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::delayed_frame(
                json!({"choices":[{"delta":{"content":"延迟内容"},"finish_reason":"stop"}]})
                    .to_string(),
                600,
            ),
        ]));
        let cancel = cancel_flag();
        let mut request = make_request(None);
        request.cancel = cancel.clone();
        let mut chat = transport.stream_chat(&request).unwrap();
        let cancel_clone = cancel.clone();
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            cancel_clone.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let delta = chat.next_delta().unwrap();
        let elapsed = started.elapsed();
        handle.join().unwrap();
        assert_eq!(delta, None);
        assert!(
            elapsed < Duration::from_millis(500),
            "取消应在延迟期间尽快生效: {elapsed:?}"
        );
        let outcome = chat.finish().unwrap();
        assert_eq!(outcome.status, ChatStreamStatus::Cancelled);
        assert!(outcome.content.is_empty());
    }

    #[test]
    fn chat_endpoint_matches_d2_examples() {
        assert_eq!(
            build_chat_endpoint("openai_compatible", "https://api.deepseek.com/v1").unwrap(),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("openai_compatible", "https://api.example.com/v1/").unwrap(),
            "https://api.example.com/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("openai_compatible", "  https://api.example.com/v1//  ").unwrap(),
            "https://api.example.com/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("ollama", "").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("ollama", "   ").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("ollama", "http://127.0.0.1:11434").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("ollama", "http://127.0.0.1:11434/").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("ollama", "http://host:11434/v1").unwrap(),
            "http://host:11434/v1/chat/completions"
        );
        assert_eq!(
            build_chat_endpoint("ollama", "http://host:11434/v1/").unwrap(),
            "http://host:11434/v1/chat/completions"
        );
        for (kind, base) in [
            ("openai_compatible", "ftp://api.example.com"),
            ("openai_compatible", "api.example.com"),
            ("ollama", "localhost:11434"),
            ("unknown", "http://127.0.0.1:11434"),
        ] {
            let error = build_chat_endpoint(kind, base).unwrap_err();
            assert!(
                error.starts_with("VALIDATION_FAILED: 参数不合法："),
                "{kind} {base}: {error}"
            );
        }
    }

    fn resolved_provider(
        kind: &str,
        base_url: &str,
        credential_key: Option<&str>,
    ) -> ResolvedChatProvider {
        ResolvedChatProvider {
            provider_id: "p1".to_string(),
            provider_label: "P1".to_string(),
            kind: kind.to_string(),
            base_url: base_url.to_string(),
            model: " test-model ".to_string(),
            timeout_ms: 0,
            context_window: 8192,
            tool_calling: ToolCallingMode::Native,
            credential_key: credential_key.map(str::to_string),
        }
    }

    #[test]
    fn request_from_resolved_provider_loads_credentials_and_redacts_debug() {
        let key = fake_key();
        let store = MemoryCredentialStore::new().with_secret("provider:chat", key);
        let provider = resolved_provider(
            "openai_compatible",
            "https://api.example.com/v1/",
            Some("provider:chat"),
        );
        let messages = vec![
            prompt_message("system", "秘密系统提示"),
            prompt_message("user", "秘密问题"),
        ];
        let tools = Some(vec![json!({
            "type":"function",
            "function":{"name":"list_tags"}
        })]);
        let request = ChatTransportRequest::from_resolved_provider(
            &provider,
            &store,
            messages.clone(),
            tools.clone(),
            cancel_flag(),
        )
        .unwrap();
        assert_eq!(request.url, "https://api.example.com/v1/chat/completions");
        assert_eq!(request.bearer.as_deref(), Some(key));
        assert_eq!(request.model, "test-model");
        assert_eq!(request.timeout_ms, 1);
        assert!(!request.disable_proxy);
        assert_eq!(request.messages, messages);
        assert_eq!(request.tools, tools);
        let debug = format!("{request:?}");
        assert!(!debug.contains(key));
        assert!(!debug.contains("秘密系统提示"));
        assert!(!debug.contains("秘密问题"));
        assert!(debug.contains("<redacted>"));

        let missing = ChatTransportRequest::from_resolved_provider(
            &provider,
            &MemoryCredentialStore::new(),
            vec![],
            None,
            cancel_flag(),
        )
        .unwrap_err();
        assert_eq!(missing, CREDENTIAL_NOT_FOUND);

        let blank_secret = ChatTransportRequest::from_resolved_provider(
            &provider,
            &MemoryCredentialStore::new().with_secret("provider:chat", "   "),
            vec![],
            None,
            cancel_flag(),
        )
        .unwrap_err();
        assert_eq!(blank_secret, CREDENTIAL_NOT_FOUND);

        let ollama = resolved_provider("ollama", "http://127.0.0.1:11434", None);
        let request = ChatTransportRequest::from_resolved_provider(
            &ollama,
            &MemoryCredentialStore::new(),
            vec![],
            None,
            cancel_flag(),
        )
        .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(request.bearer, None);
        assert!(request.disable_proxy);
        assert_eq!(request.timeout_ms, 1);

        let invalid = ChatTransportRequest::from_resolved_provider(
            &resolved_provider("openai_compatible", "ftp://bad", Some("provider:chat")),
            &store,
            vec![],
            None,
            cancel_flag(),
        )
        .unwrap_err();
        assert!(invalid.starts_with("VALIDATION_FAILED: 参数不合法："));
        assert!(!invalid.contains(key));
    }

    #[test]
    fn request_body_contains_only_agreed_fields() {
        let request = make_request(Some(fake_key()));
        let body = serialize_request_body(&request).unwrap();
        assert!(!body.contains(fake_key()));
        let value: Value = serde_json::from_str(&body).unwrap();
        let object = value.as_object().unwrap();
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["messages", "model", "stream"]);
        assert_eq!(object["model"], "test-model");
        assert_eq!(object["stream"], true);
        for message in object["messages"].as_array().unwrap() {
            let mut message_keys: Vec<&str> = message
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            message_keys.sort_unstable();
            assert_eq!(message_keys, vec!["content", "role"]);
        }
        for forbidden in ["temperature", "max_tokens", "tool_choice", "stream_options"] {
            assert!(!object.contains_key(forbidden));
        }

        let mut with_tools = request.clone();
        let tools = vec![json!({
            "type":"function",
            "function":{"name":"list_tags","description":"列出标签","parameters":{"type":"object"}}
        })];
        with_tools.tools = Some(tools.clone());
        let value: Value = serde_json::from_str(&serialize_request_body(&with_tools).unwrap()).unwrap();
        let object = value.as_object().unwrap();
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["messages", "model", "stream", "tools"]);
        assert_eq!(object["tools"], Value::Array(tools));
    }

    #[test]
    fn transport_error_helpers_follow_frozen_messages() {
        let timeout = map_send_error(ureq::Error::Timeout(ureq::Timeout::Connect));
        assert_eq!(
            timeout.to_string(),
            "CHAT_TIMEOUT: 模型服务响应超时，请稍后重试"
        );
        let connect = map_send_error(ureq::Error::ConnectionFailed);
        assert_eq!(
            connect.to_string(),
            "CHAT_UNAVAILABLE: 无法连接模型服务，请检查网络或服务地址"
        );
        let io_timeout = io::Error::other(ureq::Error::Timeout(ureq::Timeout::PerRead));
        assert_eq!(
            map_body_read_error(&io_timeout).to_string(),
            "CHAT_TIMEOUT: 模型服务响应超时，请稍后重试"
        );
        let io_network = io::Error::new(io::ErrorKind::ConnectionReset, "reset");
        assert_eq!(
            map_body_read_error(&io_network).to_string(),
            "CHAT_UNAVAILABLE: 读取模型响应失败，请检查网络连接"
        );
        let _agent = build_chat_agent(0, true);
    }
}
