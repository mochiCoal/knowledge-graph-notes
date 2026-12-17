use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ureq::http::Uri;

use crate::models::rag::InferenceProvider;
use crate::rag::credentials::{CREDENTIAL_NOT_FOUND, CredentialStore};
use crate::rag::embedding::{
    EmbeddingEngine, MockPauseGate, l2_normalize, validate_embedding_dimension,
};
use crate::rag::settings::get_backend_settings;

pub const BUILD_CANCELLED_SENTINEL: &str = "INDEX_BUILD_CANCELLED: 构建已取消，可继续构建";
pub const PROBE_TEXT: &str = "dimension probe";
pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;
pub const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
const BACKOFF_SLICE_MS: u64 = 50;

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

pub fn is_build_cancelled_error(error: &str) -> bool {
    error.starts_with("INDEX_BUILD_CANCELLED:")
}

fn cancelled_error() -> String {
    BUILD_CANCELLED_SENTINEL.to_string()
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        Err(cancelled_error())
    } else {
        Ok(())
    }
}

fn wait_cancellable(duration_ms: u64, cancel: &AtomicBool) -> Result<(), String> {
    let mut remaining = duration_ms;
    loop {
        check_cancel(cancel)?;
        if remaining == 0 {
            return Ok(());
        }
        let slice = remaining.min(BACKOFF_SLICE_MS);
        thread::sleep(Duration::from_millis(slice));
        remaining -= slice;
    }
}

pub fn ensure_cloud_consent_and_enabled(conn: &Connection) -> Result<(), String> {
    let settings = get_backend_settings(conn)?;
    let consent = settings
        .privacy
        .cloud_consent_at
        .as_deref()
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false);
    if !consent {
        return Err("CONSENT_REQUIRED: 尚未授权云端数据外发，请先阅读说明并确认".to_string());
    }
    if !settings.chat.cloud_enabled {
        return Err("CLOUD_NOT_ENABLED: 云端能力未启用，请先在设置中启用".to_string());
    }
    Ok(())
}

pub fn ensure_provider_credential(
    provider: &InferenceProvider,
    store: &dyn CredentialStore,
) -> Result<String, String> {
    let key = provider
        .api_key_ref
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| CREDENTIAL_NOT_FOUND.to_string())?;
    let exists = store.exists(key)?;
    if !exists {
        return Err(CREDENTIAL_NOT_FOUND.to_string());
    }
    Ok(key.to_string())
}

fn is_sensitive_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "api-key"
    )
}

#[derive(Clone)]
pub struct CloudHttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub timeout_ms: u64,
}

impl std::fmt::Debug for CloudHttpRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                if is_sensitive_header(name) {
                    (name.clone(), "<redacted>".to_string())
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect();
        formatter
            .debug_struct("CloudHttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body", &"<redacted>")
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct CloudHttpResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudTransportError {
    Timeout,
    Network(&'static str),
}

pub trait CloudHttpTransport: Send + Sync {
    fn send(&self, request: &CloudHttpRequest) -> Result<CloudHttpResponse, CloudTransportError>;
}

fn map_ureq_error(error: ureq::Error) -> CloudTransportError {
    match error {
        ureq::Error::Timeout(_) => CloudTransportError::Timeout,
        ureq::Error::HostNotFound => CloudTransportError::Network("域名解析失败"),
        ureq::Error::ConnectionFailed => CloudTransportError::Network("连接失败"),
        ureq::Error::Io(_) => CloudTransportError::Network("连接失败"),
        ureq::Error::Protocol(_) => CloudTransportError::Network("响应读取失败"),
        ureq::Error::RedirectFailed | ureq::Error::TooManyRedirects => {
            CloudTransportError::Network("协议异常")
        }
        _ => CloudTransportError::Network("协议异常"),
    }
}

/// 生产传输实现：基于 ureq / native-tls（Windows SChannel），不输出任何日志。
#[derive(Debug, Default, Clone)]
pub struct UreqCloudHttpTransport;

impl UreqCloudHttpTransport {
    pub fn new() -> Self {
        Self
    }
}

/// 构造生产用 ureq Agent：启用全局超时，并显式使用本应用编译进来的 native-tls。
///
/// ureq 3 默认 provider 是未启用的 rustls，默认根证书也是 webpki-roots；
/// 必须显式选择 native-tls + 平台证书库，才能使用 Windows 信任链完成真实 HTTPS。
fn build_ureq_agent(timeout_ms: u64) -> ureq::Agent {
    let tls_config = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(timeout_ms.max(1))))
        .tls_config(tls_config)
        .build();
    ureq::Agent::new_with_config(config)
}

impl CloudHttpTransport for UreqCloudHttpTransport {
    fn send(&self, request: &CloudHttpRequest) -> Result<CloudHttpResponse, CloudTransportError> {
        let timeout_ms = request.timeout_ms.max(1);
        let agent = build_ureq_agent(timeout_ms);
        let mut builder = agent.post(request.url.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let mut response = builder
            .send(request.body.as_bytes())
            .map_err(map_ureq_error)?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_string()
            .map_err(map_ureq_error)?;
        Ok(CloudHttpResponse { status, body })
    }
}

#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub max_retries: usize,
    pub backoff_ms: Vec<u64>,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 2,
            backoff_ms: vec![500, 1500],
        }
    }
}

pub struct OpenAiEmbeddingEngine {
    provider_id: String,
    provider_label: String,
    base_url: String,
    model: String,
    expected_dim: Option<usize>,
    normalize: bool,
    timeout_ms: i64,
    credential_key: String,
    store: Arc<dyn CredentialStore>,
    transport: Arc<dyn CloudHttpTransport>,
    retry_policy: RetryPolicy,
}

impl OpenAiEmbeddingEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        provider_id: impl Into<String>,
        provider_label: impl Into<String>,
        base_url: impl Into<String>,
        model: impl Into<String>,
        expected_dim: Option<usize>,
        normalize: bool,
        timeout_ms: i64,
        credential_key: impl Into<String>,
        store: Arc<dyn CredentialStore>,
        transport: Arc<dyn CloudHttpTransport>,
    ) -> Self {
        Self {
            provider_id: provider_id.into(),
            provider_label: provider_label.into(),
            base_url: base_url.into(),
            model: model.into(),
            expected_dim,
            normalize,
            timeout_ms,
            credential_key: credential_key.into(),
            store,
            transport,
            retry_policy: RetryPolicy::default(),
        }
    }

    pub fn with_retry_policy(mut self, policy: RetryPolicy) -> Self {
        self.retry_policy = policy;
        self
    }

    fn display_name(&self) -> String {
        let label = self.provider_label.trim();
        if label.is_empty() {
            self.provider_id.clone()
        } else {
            label.to_string()
        }
    }

    fn embeddings_url(&self) -> Result<String, String> {
        let trimmed = self.base_url.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Err(validation_error(
                "云端提供方 base_url 必须以 http:// 或 https:// 开头",
            ));
        }
        let parsed = trimmed
            .parse::<Uri>()
            .map_err(|_| validation_error("云端提供方 base_url 不是合法地址"))?;
        if parsed.host().map(str::is_empty).unwrap_or(true) {
            return Err(validation_error("云端提供方 base_url 缺少主机名"));
        }
        Ok(format!("{}/embeddings", trimmed.trim_end_matches('/')))
    }

    fn load_secret(&self) -> Result<String, String> {
        let key = self.credential_key.trim();
        if key.is_empty() {
            return Err(CREDENTIAL_NOT_FOUND.to_string());
        }
        match self.store.get_secret(key)? {
            Some(secret) if !secret.trim().is_empty() => Ok(secret),
            _ => Err(CREDENTIAL_NOT_FOUND.to_string()),
        }
    }

    fn embed_batch_internal(
        &mut self,
        texts: &[&str],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        check_cancel(cancel)?;
        let url = self.embeddings_url()?;
        let secret = self.load_secret()?;
        let payload = json!({
            "model": self.model,
            "input": texts,
        });
        let body = serde_json::to_string(&payload)
            .map_err(|_| "EMBEDDING_FAILED: 云端嵌入请求编码失败".to_string())?;
        let timeout_ms = if self.timeout_ms > 0 {
            self.timeout_ms as u64
        } else {
            DEFAULT_TIMEOUT_MS
        };
        let display = self.display_name();
        let mut attempt = 0usize;
        loop {
            check_cancel(cancel)?;
            let request = CloudHttpRequest {
                method: "POST".to_string(),
                url: url.clone(),
                headers: vec![
                    ("Authorization".to_string(), format!("Bearer {secret}")),
                    ("Content-Type".to_string(), "application/json".to_string()),
                    ("Accept".to_string(), "application/json".to_string()),
                ],
                body: body.clone(),
                timeout_ms,
            };
            let response = match self.transport.send(&request) {
                Ok(response) => response,
                Err(CloudTransportError::Timeout) => {
                    return Err(format!(
                        "CLOUD_TIMEOUT: 云端服务请求超时（{display}）"
                    ));
                }
                Err(CloudTransportError::Network(reason)) => {
                    return Err(format!(
                        "CLOUD_UNAVAILABLE: 云端服务当前不可用（{display}：{reason}）"
                    ));
                }
            };
            check_cancel(cancel)?;
            let status = response.status;
            if status == 429 {
                if attempt < self.retry_policy.max_retries {
                    let backoff = self
                        .retry_policy
                        .backoff_ms
                        .get(attempt)
                        .or_else(|| self.retry_policy.backoff_ms.last())
                        .copied()
                        .unwrap_or(0);
                    wait_cancellable(backoff, cancel)?;
                    attempt += 1;
                    continue;
                }
                return Err(format!(
                    "CLOUD_RATE_LIMITED: 云端服务请求过于频繁，请稍后重试（{display}）"
                ));
            }
            if (401..=403).contains(&status) {
                return Err(format!(
                    "CLOUD_AUTH_FAILED: 云端服务鉴权失败，请检查 API Key 与权限（{display}，HTTP {status}）"
                ));
            }
            if status >= 500 {
                return Err(format!(
                    "CLOUD_UNAVAILABLE: 云端服务当前不可用（{display}，HTTP {status}）"
                ));
            }
            if !(200..=299).contains(&status) {
                return Err(format!(
                    "EMBEDDING_FAILED: 云端嵌入请求失败（{display}，HTTP {status}）"
                ));
            }
            return self.parse_response(&response.body, texts.len(), &display);
        }
    }

    fn parse_response(
        &self,
        body: &str,
        expected_count: usize,
        display: &str,
    ) -> Result<Vec<Vec<f32>>, String> {
        let value: Value = serde_json::from_str(body)
            .map_err(|_| format!("EMBEDDING_FAILED: 云端嵌入响应格式错误（{display}）"))?;
        let data = value
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("EMBEDDING_FAILED: 云端嵌入响应缺少 data 数组（{display}）"))?;
        if data.len() != expected_count {
            return Err(format!(
                "EMBEDDING_FAILED: 云端嵌入返回 {} 条向量，期望 {expected_count} 条（{display}）",
                data.len()
            ));
        }
        let mut slots: Vec<Option<Vec<f32>>> = vec![None; expected_count];
        let mut any_index = false;
        let mut all_index = true;
        let mut indexed_rows: Vec<(usize, &Value)> = Vec::with_capacity(data.len());
        for item in data {
            let object = item.as_object().ok_or_else(|| {
                format!("EMBEDDING_FAILED: 云端嵌入响应条目格式错误（{display}）")
            })?;
            if let Some(index_value) = object.get("index") {
                any_index = true;
                let index = index_value
                    .as_u64()
                    .and_then(|raw| usize::try_from(raw).ok())
                    .filter(|index| *index < expected_count)
                    .ok_or_else(|| {
                        format!("EMBEDDING_FAILED: 云端嵌入响应索引不合法（{display}）")
                    })?;
                indexed_rows.push((index, item));
            } else {
                all_index = false;
            }
        }
        let ordered: Vec<(usize, &Value)> = if any_index {
            if !all_index || indexed_rows.len() != expected_count {
                return Err(format!(
                    "EMBEDDING_FAILED: 云端嵌入响应索引不完整（{display}）"
                ));
            }
            let mut seen = vec![false; expected_count];
            for (index, _) in &indexed_rows {
                if seen[*index] {
                    return Err(format!(
                        "EMBEDDING_FAILED: 云端嵌入响应索引重复（{display}）"
                    ));
                }
                seen[*index] = true;
            }
            if seen.iter().any(|hit| !hit) {
                return Err(format!(
                    "EMBEDDING_FAILED: 云端嵌入响应索引不完整（{display}）"
                ));
            }
            let mut indexed = indexed_rows;
            indexed.sort_by_key(|(index, _)| *index);
            indexed
        } else {
            data.iter()
                .enumerate()
                .map(|(index, item)| (index, item))
                .collect()
        };
        for (index, item) in ordered {
            let embedding = item
                .get("embedding")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    format!("EMBEDDING_FAILED: 云端嵌入响应缺少 embedding（{display}）")
                })?;
            let mut vector = Vec::with_capacity(embedding.len());
            for value in embedding {
                let number = value.as_f64().ok_or_else(|| {
                    format!("EMBEDDING_FAILED: 云端嵌入向量包含非数字元素（{display}）")
                })?;
                let cast = number as f32;
                if !cast.is_finite() {
                    return Err(format!(
                        "EMBEDDING_FAILED: 云端嵌入向量包含非有限值（{display}）"
                    ));
                }
                vector.push(cast);
            }
            if vector.is_empty() {
                return Err(format!(
                    "EMBEDDING_FAILED: 云端嵌入返回空向量（{display}）"
                ));
            }
            if let Some(expected_dim) = self.expected_dim {
                validate_embedding_dimension(vector.len(), expected_dim)?;
            }
            if self.normalize {
                l2_normalize(&mut vector);
            }
            slots[index] = Some(vector);
        }
        slots
            .into_iter()
            .map(|slot| {
                slot.ok_or_else(|| {
                    format!("EMBEDDING_FAILED: 云端嵌入响应向量不完整（{display}）")
                })
            })
            .collect()
    }
}

impl EmbeddingEngine for OpenAiEmbeddingEngine {
    fn model_id(&self) -> &str {
        &self.model
    }

    fn dimension(&self) -> usize {
        self.expected_dim.unwrap_or(0)
    }

    fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        let cancel = AtomicBool::new(false);
        self.embed_batch_internal(texts, &cancel)
    }

    fn embed_batch_cancellable(
        &mut self,
        texts: &[&str],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vec<f32>>, String> {
        self.embed_batch_internal(texts, cancel)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn probe_cloud_dimension(
    provider_id: &str,
    provider_label: &str,
    base_url: &str,
    model: &str,
    timeout_ms: i64,
    credential_key: &str,
    store: Arc<dyn CredentialStore>,
    transport: Arc<dyn CloudHttpTransport>,
) -> Result<i64, String> {
    let mut engine = OpenAiEmbeddingEngine::new(
        provider_id,
        provider_label,
        base_url,
        model,
        None,
        false,
        timeout_ms,
        credential_key,
        store,
        transport,
    );
    let cancel = AtomicBool::new(false);
    let vectors = engine.embed_batch_cancellable(&[PROBE_TEXT], &cancel)?;
    match vectors.as_slice() {
        [vector] if !vector.is_empty() => i64::try_from(vector.len())
            .map_err(|_| "EMBEDDING_FAILED: 云端嵌入维度超出范围".to_string()),
        _ => Err("EMBEDDING_FAILED: 云端维度探测未返回有效向量".to_string()),
    }
}

#[derive(Clone)]
pub struct RecordedCloudRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub timeout_ms: u64,
}

impl std::fmt::Debug for RecordedCloudRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                if is_sensitive_header(name) {
                    (name.clone(), "<redacted>".to_string())
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect();
        formatter
            .debug_struct("RecordedCloudRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body_len", &self.body.len())
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

/// 测试用脚本化传输：按队列返回响应、支持暂停门与确定性回声向量。
pub struct ScriptedCloudHttpTransport {
    queue: Mutex<VecDeque<Result<CloudHttpResponse, CloudTransportError>>>,
    calls: AtomicUsize,
    requests: Mutex<Vec<RecordedCloudRequest>>,
    gate: Option<Arc<MockPauseGate>>,
    echo_dim: Mutex<Option<usize>>,
}

impl Default for ScriptedCloudHttpTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptedCloudHttpTransport {
    pub fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            calls: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            gate: None,
            echo_dim: Mutex::new(None),
        }
    }

    pub fn with_pause_gate(gate: Arc<MockPauseGate>) -> Self {
        let mut transport = Self::new();
        transport.gate = Some(gate);
        transport
    }

    pub fn set_echo_dim(&self, dim: usize) {
        *self
            .echo_dim
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(dim);
    }

    pub fn push_response(&self, status: u16, body: impl Into<String>) {
        self.queue
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(Ok(CloudHttpResponse {
                status,
                body: body.into(),
            }));
    }

    pub fn push_json(&self, status: u16, value: &Value) {
        self.push_response(status, value.to_string());
    }

    pub fn push_vectors(&self, vectors: &[Vec<f32>]) {
        let data: Vec<Value> = vectors
            .iter()
            .enumerate()
            .map(|(index, vector)| json!({"index": index, "embedding": vector}))
            .collect();
        self.push_json(200, &json!({"data": data}));
    }

    pub fn push_error(&self, error: CloudTransportError) {
        self.queue
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(Err(error));
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> Vec<RecordedCloudRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn echo_response(&self, request: &CloudHttpRequest) -> Result<CloudHttpResponse, CloudTransportError> {
        let Some(dim) = *self
            .echo_dim
            .lock()
            .unwrap_or_else(|error| error.into_inner())
        else {
            return Err(CloudTransportError::Network("脚本耗尽"));
        };
        let value: Value = serde_json::from_str(&request.body)
            .map_err(|_| CloudTransportError::Network("脚本耗尽"))?;
        let model = value.get("model").and_then(Value::as_str).unwrap_or("");
        let inputs = value
            .get("input")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let data: Vec<Value> = inputs
            .iter()
            .enumerate()
            .map(|(index, input)| {
                let text = input.as_str().unwrap_or("");
                json!({"index": index, "embedding": deterministic_vector(model, text, dim)})
            })
            .collect();
        Ok(CloudHttpResponse {
            status: 200,
            body: json!({"data": data}).to_string(),
        })
    }
}

fn deterministic_vector(model: &str, text: &str, dim: usize) -> Vec<f32> {
    let mut vector = Vec::with_capacity(dim);
    let mut counter = 0u64;
    while vector.len() < dim {
        let mut hasher = Sha256::new();
        hasher.update(model.as_bytes());
        hasher.update([0u8]);
        hasher.update(text.as_bytes());
        hasher.update(counter.to_le_bytes());
        let digest = hasher.finalize();
        for chunk in digest.chunks_exact(4) {
            if vector.len() == dim {
                break;
            }
            let raw = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let fraction = f64::from(raw) / (f64::from(u32::MAX) + 1.0);
            vector.push((0.25 + fraction * 0.75) as f32);
        }
        counter += 1;
    }
    vector
}

impl CloudHttpTransport for ScriptedCloudHttpTransport {
    fn send(&self, request: &CloudHttpRequest) -> Result<CloudHttpResponse, CloudTransportError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(RecordedCloudRequest {
                method: request.method.clone(),
                url: request.url.clone(),
                headers: request.headers.clone(),
                body: request.body.clone(),
                timeout_ms: request.timeout_ms,
            });
        if let Some(gate) = &self.gate {
            gate.block_if_paused();
        }
        let scripted = self
            .queue
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front();
        match scripted {
            Some(result) => result,
            None => self.echo_response(request),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag::credentials::{MemoryCredentialStore, MemoryFault};
    use crate::rag::embedding::{EmbeddingEngine, l2_norm};

    fn store_with_key() -> Arc<MemoryCredentialStore> {
        Arc::new(MemoryCredentialStore::new().with_secret("key-ref", "sk-test-secret-value"))
    }

    fn test_engine(
        store: Arc<MemoryCredentialStore>,
        transport: Arc<dyn CloudHttpTransport>,
        dim: Option<usize>,
    ) -> OpenAiEmbeddingEngine {
        OpenAiEmbeddingEngine::new(
            "provider-1",
            "云端测试",
            "https://api.example.com/v1",
            "text-embedding-demo",
            dim,
            true,
            1500,
            "key-ref",
            store,
            transport,
        )
    }

    #[test]
    fn request_debug_redacts_authorization_and_body() {
        let request = CloudHttpRequest {
            method: "POST".to_string(),
            url: "https://api.example.com/v1/embeddings".to_string(),
            headers: vec![
                ("Authorization".to_string(), "Bearer sk-secret".to_string()),
                ("Content-Type".to_string(), "application/json".to_string()),
            ],
            body: "{\"input\":[\"秘密笔记正文\"]}".to_string(),
            timeout_ms: 1000,
        };
        let debug = format!("{request:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("sk-secret"));
        assert!(!debug.contains("秘密笔记正文"));
    }

    #[test]
    fn openai_engine_sends_bearer_and_normalizes_vectors() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        transport.push_vectors(&[vec![3.0, 4.0], vec![0.0, 5.0]]);
        let mut engine = test_engine(store, Arc::clone(&transport) as Arc<dyn CloudHttpTransport>, Some(2));
        let vectors = engine
            .embed_batch(&["第一段", "第二段"])
            .expect("嵌入失败");
        assert_eq!(vectors.len(), 2);
        assert!((vectors[0][0] - 0.6).abs() < 1e-6);
        assert!((vectors[0][1] - 0.8).abs() < 1e-6);
        assert!((l2_norm(&vectors[1]) - 1.0).abs() < 1e-6);

        assert_eq!(transport.calls(), 1);
        let recorded = &transport.requests()[0];
        assert_eq!(recorded.method, "POST");
        assert_eq!(recorded.url, "https://api.example.com/v1/embeddings");
        assert_eq!(recorded.timeout_ms, 1500);
        let auth = recorded
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
            .map(|(_, value)| value.clone())
            .expect("缺少 Authorization");
        assert_eq!(auth, "Bearer sk-test-secret-value");
        let body: Value = serde_json::from_str(&recorded.body).expect("请求体 JSON 失败");
        assert_eq!(body["model"], "text-embedding-demo");
        assert_eq!(body["input"][0], "第一段");

        let debug = format!("{recorded:?}");
        assert!(!debug.contains("sk-test-secret-value"));
    }

    #[test]
    fn engine_returns_empty_for_empty_input_without_request() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        let mut engine = test_engine(store, Arc::clone(&transport) as Arc<dyn CloudHttpTransport>, Some(2));
        assert_eq!(engine.embed_batch(&[]).expect("空输入应成功"), Vec::<Vec<f32>>::new());
        assert_eq!(transport.calls(), 0);
    }

    #[test]
    fn missing_or_empty_credential_and_store_failure_do_not_call_transport() {
        let empty_store = Arc::new(MemoryCredentialStore::new());
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        let mut missing = test_engine(
            empty_store,
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        );
        let err = missing.embed_batch(&["x"]).expect_err("缺凭据应失败");
        assert!(err.starts_with("CREDENTIAL_NOT_FOUND:"), "{err}");
        assert_eq!(transport.calls(), 0);

        let store = store_with_key();
        store.inject_fault(MemoryFault::Get);
        let mut failing = test_engine(
            Arc::clone(&store),
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        );
        let err = failing.embed_batch(&["x"]).expect_err("存储故障应失败");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");
        assert!(!err.contains("sk-test-secret-value"));
        assert_eq!(transport.calls(), 0);
    }

    #[test]
    fn invalid_base_url_is_rejected_without_transport_call() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        let mut engine = OpenAiEmbeddingEngine::new(
            "p",
            "label",
            "ftp://example.com",
            "model",
            Some(2),
            true,
            1000,
            "key-ref",
            store,
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
        );
        let err = engine.embed_batch(&["x"]).expect_err("非法地址应失败");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        assert_eq!(transport.calls(), 0);
    }

    #[test]
    fn http_error_mapping_is_redacted_and_no_retry_except_429() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        transport.push_response(401, "{\"error\":\"sk-test-secret-value\"}");
        transport.push_response(403, "forbidden body");
        let mut engine = test_engine(
            Arc::clone(&store),
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        );
        for expected in ["CLOUD_AUTH_FAILED:", "CLOUD_AUTH_FAILED:"] {
            let err = engine.embed_batch(&["x"]).expect_err("鉴权失败应报错");
            assert!(err.starts_with(expected), "{err}");
            assert!(!err.contains("sk-test-secret-value"));
            assert!(!err.contains("forbidden body"));
        }
        assert_eq!(transport.calls(), 2, "401/403 不应重试");

        transport.push_response(500, "server body");
        let err = engine.embed_batch(&["x"]).expect_err("5xx 应失败");
        assert!(err.starts_with("CLOUD_UNAVAILABLE:"), "{err}");
        assert!(!err.contains("server body"));

        transport.push_response(400, "bad body");
        let err = engine.embed_batch(&["x"]).expect_err("400 应失败");
        assert!(err.starts_with("EMBEDDING_FAILED:"), "{err}");
        assert!(!err.contains("bad body"));
    }

    #[test]
    fn rate_limit_retries_twice_then_succeeds_or_fails() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        let policy = RetryPolicy {
            max_retries: 2,
            backoff_ms: vec![0, 0],
        };
        transport.push_response(429, "rate limited");
        transport.push_response(429, "rate limited");
        transport.push_vectors(&[vec![1.0, 0.0]]);
        let mut engine = test_engine(
            Arc::clone(&store),
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        )
        .with_retry_policy(policy.clone());
        let vectors = engine.embed_batch(&["x"]).expect("429 重试后应成功");
        assert_eq!(vectors.len(), 1);
        assert_eq!(transport.calls(), 3);

        let transport2 = Arc::new(ScriptedCloudHttpTransport::new());
        for _ in 0..3 {
            transport2.push_response(429, "rate limited");
        }
        let mut engine2 = test_engine(
            Arc::clone(&store),
            Arc::clone(&transport2) as Arc<dyn CloudHttpTransport>,
            Some(2),
        )
        .with_retry_policy(policy);
        let err = engine2.embed_batch(&["x"]).expect_err("429 耗尽应失败");
        assert!(err.starts_with("CLOUD_RATE_LIMITED:"), "{err}");
        assert_eq!(transport2.calls(), 3, "最多重试 2 次");
    }

    #[test]
    fn timeout_and_network_errors_map_without_retry() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        transport.push_error(CloudTransportError::Timeout);
        transport.push_error(CloudTransportError::Network("连接失败"));
        let mut engine = test_engine(
            Arc::clone(&store),
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        );
        let err = engine.embed_batch(&["x"]).expect_err("超时应失败");
        assert!(err.starts_with("CLOUD_TIMEOUT:"), "{err}");
        let err = engine.embed_batch(&["x"]).expect_err("网络错误应失败");
        assert!(err.starts_with("CLOUD_UNAVAILABLE:"), "{err}");
        assert_eq!(transport.calls(), 2);
    }

    #[test]
    fn response_validation_rejects_bad_payloads() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        let mut engine = test_engine(
            Arc::clone(&store),
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        );

        transport.push_response(200, "not json");
        let err = engine.embed_batch(&["x"]).expect_err("非法 JSON 应失败");
        assert!(err.starts_with("EMBEDDING_FAILED:"), "{err}");

        transport.push_json(200, &json!({"data": []}));
        let err = engine.embed_batch(&["x"]).expect_err("数量不符应失败");
        assert!(err.starts_with("EMBEDDING_FAILED:"), "{err}");

        transport.push_json(200, &json!({"data": [{"embedding": ["a", 2]}]}));
        let err = engine.embed_batch(&["x"]).expect_err("非数字元素应失败");
        assert!(err.starts_with("EMBEDDING_FAILED:"), "{err}");

        transport.push_response(200, r#"{"data":[{"embedding":[1e39,2.0]}]}"#);
        let err = engine.embed_batch(&["x"]).expect_err("非有限值应失败");
        assert!(err.starts_with("EMBEDDING_FAILED:"), "{err}");
        assert!(err.contains("非有限值"), "{err}");

        transport.push_json(200, &json!({"data": [{"index": 0, "embedding": [1.0]}]}));
        let err = engine.embed_batch(&["x", "y"]).expect_err("数量不符应失败");
        assert!(err.starts_with("EMBEDDING_FAILED:"), "{err}");

        transport.push_json(
            200,
            &json!({"data": [{"index": 0, "embedding": [1.0]}, {"index": 0, "embedding": [1.0]}]}),
        );
        let err = engine.embed_batch(&["x", "y"]).expect_err("重复索引应失败");
        assert!(err.starts_with("EMBEDDING_FAILED:"), "{err}");

        transport.push_vectors(&[vec![1.0, 2.0, 3.0]]);
        let err = engine.embed_batch(&["x"]).expect_err("维度不符应失败");
        assert!(err.starts_with("EMBEDDING_DIM_MISMATCH:"), "{err}");

        transport.push_json(200, &json!({"data": [{"embedding": [1.0, 2.0]}]}));
        let vectors = engine.embed_batch(&["x"]).expect("合法响应应成功");
        assert_eq!(vectors.len(), 1);
    }

    #[test]
    fn response_index_permutation_is_reordered() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        transport.push_json(
            200,
            &json!({"data": [
                {"index": 1, "embedding": [0.0, 2.0]},
                {"index": 0, "embedding": [2.0, 0.0]}
            ]}),
        );
        let mut engine = test_engine(
            store,
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        );
        let vectors = engine.embed_batch(&["a", "b"]).expect("重排应成功");
        assert!((vectors[0][0] - 1.0).abs() < 1e-6);
        assert!((vectors[1][1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cancellation_before_request_and_during_backoff_is_sentinel() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        let mut engine = test_engine(
            store,
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
            Some(2),
        );
        let cancel = AtomicBool::new(true);
        let err = engine
            .embed_batch_cancellable(&["x"], &cancel)
            .expect_err("已取消应返回哨兵");
        assert!(is_build_cancelled_error(&err), "{err}");
        assert_eq!(transport.calls(), 0);

        let transport2 = Arc::new(ScriptedCloudHttpTransport::new());
        transport2.push_response(429, "rate limited");
        transport2.push_vectors(&[vec![1.0, 0.0]]);
        let mut engine2 = OpenAiEmbeddingEngine::new(
            "p",
            "label",
            "https://api.example.com/v1",
            "model",
            Some(2),
            true,
            1000,
            "key-ref",
            Arc::new(MemoryCredentialStore::new().with_secret("key-ref", "sk")),
            Arc::clone(&transport2) as Arc<dyn CloudHttpTransport>,
        )
        .with_retry_policy(RetryPolicy {
            max_retries: 2,
            backoff_ms: vec![5_000, 5_000],
        });
        let cancel2 = Arc::new(AtomicBool::new(false));
        let cancel_thread = Arc::clone(&cancel2);
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            cancel_thread.store(true, Ordering::SeqCst);
        });
        let err = engine2
            .embed_batch_cancellable(&["x"], &cancel2)
            .expect_err("退避中取消应返回哨兵");
        handle.join().expect("等待取消线程失败");
        assert!(is_build_cancelled_error(&err), "{err}");
        assert_eq!(transport2.calls(), 1, "退避取消后不应发第二次请求");
    }

    #[test]
    fn probe_dimension_uses_fixed_probe_text() {
        let store = store_with_key();
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        transport.push_vectors(&[vec![0.1, 0.2, 0.3]]);
        let dim = probe_cloud_dimension(
            "p",
            "label",
            "https://api.example.com/v1",
            "model",
            1000,
            "key-ref",
            store,
            Arc::clone(&transport) as Arc<dyn CloudHttpTransport>,
        )
        .expect("探测失败");
        assert_eq!(dim, 3);
        let recorded = &transport.requests()[0];
        let body: Value = serde_json::from_str(&recorded.body).expect("请求体解析失败");
        assert_eq!(body["input"][0], PROBE_TEXT);
    }

    #[test]
    fn scripted_transport_echo_produces_stable_vectors() {
        let transport = ScriptedCloudHttpTransport::new();
        transport.set_echo_dim(4);
        let request = CloudHttpRequest {
            method: "POST".to_string(),
            url: "https://api.example.com/v1/embeddings".to_string(),
            headers: vec![],
            body: json!({"model": "m", "input": ["a", "b"]}).to_string(),
            timeout_ms: 100,
        };
        let response = transport.send(&request).expect("回声失败");
        assert_eq!(response.status, 200);
        let value: Value = serde_json::from_str(&response.body).expect("解析失败");
        assert_eq!(value["data"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn production_http_agent_selects_native_tls_provider_and_platform_roots() {
        // ureq 3 默认是 rustls，而本应用只启用了 native-tls feature。
        // 若未显式选择，首次真实 HTTPS 请求会在 ureq 内 panic。
        let agent = build_ureq_agent(30_000);
        assert!(matches!(
            agent.config().tls_config().provider(),
            ureq::tls::TlsProvider::NativeTls
        ));
        assert!(matches!(
            agent.config().tls_config().root_certs(),
            ureq::tls::RootCerts::PlatformVerifier
        ));
    }
}
