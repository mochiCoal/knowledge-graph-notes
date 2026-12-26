//! 对话提供方解析与闸门（§5.3 / D3–D5 / D15）。
//!
//! 闸门只读取数据库与凭据存在性，不联网、不构造 HTTP 请求；通过后返回
//! [`ResolvedChatProvider`] 供运行编排与传输层使用。

use rusqlite::Connection;
use serde_json::Value;

use crate::models::rag::InferenceProvider;
use crate::rag::cloud_embedding::{ensure_cloud_consent_and_enabled, ensure_provider_credential};
use crate::rag::credentials::CredentialStore;
use crate::rag::providers;
use crate::rag::settings::get_backend_settings;

pub const DEFAULT_CONTEXT_WINDOW: i64 = 8192;

pub const CHAT_PROVIDER_REQUIRED_NOT_CONFIGURED: &str =
    "CHAT_PROVIDER_REQUIRED: 尚未配置可用的对话模型，请先在设置中添加对话模型";
pub const CHAT_PROVIDER_REQUIRED_AMBIGUOUS: &str =
    "CHAT_PROVIDER_REQUIRED: 存在多个可用的对话模型，请选择提供方";
pub const CHAT_PROVIDER_UNAVAILABLE_DISABLED: &str =
    "CHAT_PROVIDER_UNAVAILABLE: 所选对话模型已禁用，请启用或选择其他提供方";
pub const CHAT_PROVIDER_UNAVAILABLE_LOCAL_ONNX: &str =
    "CHAT_PROVIDER_UNAVAILABLE: 本地 ONNX 模型不可用于对话，请选择其他提供方";
pub const CHAT_PROVIDER_UNAVAILABLE_KIND: &str =
    "CHAT_PROVIDER_UNAVAILABLE: 该提供方类型不支持对话，请选择其他提供方";
pub const CHAT_PROVIDER_UNAVAILABLE_CHAT: &str =
    "CHAT_PROVIDER_UNAVAILABLE: 所选模型未启用对话能力，请选择其他提供方";
pub const CHAT_PROVIDER_UNAVAILABLE_STREAMING: &str =
    "CHAT_PROVIDER_UNAVAILABLE: 所选模型不支持流式输出，请选择其他提供方";
pub const CHAT_PROVIDER_UNAVAILABLE_MISSING: &str =
    "CHAT_PROVIDER_UNAVAILABLE: 默认对话模型不存在或已被删除，请重新选择提供方";
pub const TOOL_CALLING_UNSUPPORTED_MESSAGE: &str =
    "TOOL_CALLING_UNSUPPORTED: 当前对话模型不支持工具调用（需要 native 或 json），请切换支持工具调用的模型";

const CHAT_PROVIDER_KINDS: [&str; 2] = ["ollama", "openai_compatible"];

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCallingMode {
    Native,
    Json,
    None,
}

impl ToolCallingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Json => "json",
            Self::None => "none",
        }
    }
}

/// `chat` 能力：缺省 `true`，仅显式布尔 `false` 关闭。
pub fn capability_chat_enabled(capabilities: &Value) -> bool {
    !matches!(capabilities.get("chat"), Some(Value::Bool(false)))
}

/// `streaming` 能力：缺省 `true`，仅显式布尔 `false` 关闭。
pub fn capability_streaming_enabled(capabilities: &Value) -> bool {
    !matches!(capabilities.get("streaming"), Some(Value::Bool(false)))
}

/// `tool_calling` 能力：缺失 / 非字符串 / 空串缺省 `native`；未知字符串降级为 `none`。
pub fn capability_tool_calling(capabilities: &Value) -> ToolCallingMode {
    match capabilities.get("tool_calling") {
        None | Some(Value::Null) => ToolCallingMode::Native,
        Some(Value::String(raw)) => match raw.as_str() {
            "" | "native" => ToolCallingMode::Native,
            "json" => ToolCallingMode::Json,
            "none" => ToolCallingMode::None,
            _ => ToolCallingMode::None,
        },
        Some(_) => ToolCallingMode::Native,
    }
}

/// `context_window`：非正整数或非整数按缺省 8192。
pub fn capability_context_window(capabilities: &Value) -> i64 {
    capabilities
        .get("context_window")
        .and_then(Value::as_i64)
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_CONTEXT_WINDOW)
}

/// 是否可对话：仅 `ollama` / `openai_compatible`，`local_onnx` 恒不可对话。
pub fn provider_is_chatable(provider: &InferenceProvider) -> bool {
    provider.kind != "local_onnx"
        && CHAT_PROVIDER_KINDS.contains(&provider.kind.as_str())
        && capability_chat_enabled(&provider.capabilities)
}

fn provider_is_usable_candidate(provider: &InferenceProvider) -> bool {
    provider.enabled
        && provider_is_chatable(provider)
        && capability_streaming_enabled(&provider.capabilities)
}

fn ensure_provider_available(provider: &InferenceProvider) -> Result<(), String> {
    if !provider.enabled {
        return Err(CHAT_PROVIDER_UNAVAILABLE_DISABLED.to_string());
    }
    if provider.kind == "local_onnx" {
        return Err(CHAT_PROVIDER_UNAVAILABLE_LOCAL_ONNX.to_string());
    }
    if !CHAT_PROVIDER_KINDS.contains(&provider.kind.as_str()) {
        return Err(CHAT_PROVIDER_UNAVAILABLE_KIND.to_string());
    }
    if !capability_chat_enabled(&provider.capabilities) {
        return Err(CHAT_PROVIDER_UNAVAILABLE_CHAT.to_string());
    }
    if !capability_streaming_enabled(&provider.capabilities) {
        return Err(CHAT_PROVIDER_UNAVAILABLE_STREAMING.to_string());
    }
    Ok(())
}

fn select_unique_usable_provider(conn: &Connection) -> Result<InferenceProvider, String> {
    let usable: Vec<InferenceProvider> = providers::list_inference_providers(conn)?
        .into_iter()
        .filter(provider_is_usable_candidate)
        .collect();
    match usable.as_slice() {
        [] => Err(CHAT_PROVIDER_REQUIRED_NOT_CONFIGURED.to_string()),
        [only] => Ok(only.clone()),
        _ => Err(CHAT_PROVIDER_REQUIRED_AMBIGUOUS.to_string()),
    }
}

fn load_default_provider(conn: &Connection, default_id: &str) -> Result<InferenceProvider, String> {
    providers::get_provider_row(conn, default_id)?
        .ok_or_else(|| CHAT_PROVIDER_UNAVAILABLE_MISSING.to_string())
}

fn resolve_target_provider(
    conn: &Connection,
    requested_provider_id: Option<&str>,
) -> Result<InferenceProvider, String> {
    if let Some(raw) = requested_provider_id {
        let id = raw.trim();
        if id.is_empty() {
            return Err(validation_error("providerId 不能为空"));
        }
        return providers::get_provider_row(conn, id)?
            .ok_or_else(|| validation_error(format!("推理配置不存在：{id}")));
    }

    let settings = get_backend_settings(conn)?;
    if let Some(default_id) = settings
        .chat
        .default_provider_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        return load_default_provider(conn, default_id);
    }

    select_unique_usable_provider(conn)
}

/// 已通过闸门的对话提供方解析结果；不包含任何明文密钥。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedChatProvider {
    pub provider_id: String,
    pub provider_label: String,
    pub kind: String,
    pub base_url: String,
    pub model: String,
    pub timeout_ms: u64,
    pub context_window: i64,
    pub tool_calling: ToolCallingMode,
    /// `openai_compatible` 的凭据引用名（非密钥本身）；`ollama` 为 `None`。
    pub credential_key: Option<String>,
}

impl ResolvedChatProvider {
    pub fn supports_native_tools(&self) -> bool {
        self.tool_calling == ToolCallingMode::Native
    }

    pub fn supports_agent(&self) -> bool {
        matches!(self.tool_calling, ToolCallingMode::Native | ToolCallingMode::Json)
    }
}

/// 按请求 id → 默认提供方 → 唯一可用提供方的顺序解析并执行 §5.3 闸门。
pub fn resolve_chat_provider(
    conn: &Connection,
    store: &dyn CredentialStore,
    requested_provider_id: Option<&str>,
    mode: &str,
) -> Result<ResolvedChatProvider, String> {
    if !matches!(mode, "qa" | "agent" | "ai_cards") {
        return Err(validation_error(format!(
            "mode 只能是 qa、agent 或 ai_cards：{mode}"
        )));
    }

    let provider = resolve_target_provider(conn, requested_provider_id)?;
    ensure_provider_available(&provider)?;

    let credential_key = if provider.kind == "openai_compatible" {
        let key_ref = ensure_provider_credential(&provider, store)?;
        ensure_cloud_consent_and_enabled(conn)?;
        Some(key_ref)
    } else {
        None
    };

    let tool_calling = capability_tool_calling(&provider.capabilities);
    if mode == "agent" && !matches!(tool_calling, ToolCallingMode::Native | ToolCallingMode::Json) {
        return Err(TOOL_CALLING_UNSUPPORTED_MESSAGE.to_string());
    }

    Ok(ResolvedChatProvider {
        provider_id: provider.id,
        provider_label: provider.label,
        kind: provider.kind,
        base_url: provider.base_url,
        model: provider.model,
        timeout_ms: provider.timeout_ms.max(1) as u64,
        context_window: capability_context_window(&provider.capabilities),
        tool_calling,
        credential_key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rag::UpsertInferenceProviderInput;
    use crate::rag::credentials::{
        CREDENTIAL_NOT_FOUND, CREDENTIAL_STORE_UNAVAILABLE, MemoryCredentialStore, MemoryFault,
    };
    use crate::rag::providers::{BUILTIN_LOCAL_ONNX_ID, upsert_inference_provider};
    use crate::rag::settings::{
        ensure_defaults, grant_cloud_consent, update_backend_settings,
    };
    use rusqlite::{Connection, params};
    use serde_json::{Value, json};

    const CLOUD_KEY_REF: &str = "kgn:provider:gate-test-cloud";

    fn setup_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("补齐默认设置失败");
        conn
    }

    fn cloud_store() -> MemoryCredentialStore {
        MemoryCredentialStore::new().with_secret(CLOUD_KEY_REF, "test-dummy-api-key")
    }

    fn create_provider(
        conn: &Connection,
        kind: &str,
        label: &str,
        capabilities: Value,
    ) -> String {
        let is_cloud = kind == "openai_compatible";
        let input = UpsertInferenceProviderInput {
            id: None,
            kind: kind.to_string(),
            label: label.to_string(),
            base_url: if is_cloud {
                "https://api.example.invalid/v1".to_string()
            } else {
                "http://127.0.0.1:11434".to_string()
            },
            model: format!("{label}-model"),
            api_key_ref: is_cloud.then(|| CLOUD_KEY_REF.to_string()),
            timeout_ms: None,
            capabilities: Some(capabilities),
        };
        upsert_inference_provider(conn, &input)
            .expect("创建测试推理配置失败")
            .id
    }

    fn set_capabilities(conn: &Connection, id: &str, capabilities: Value) {
        conn.execute(
            "UPDATE inference_providers SET capabilities = ?1 WHERE id = ?2",
            params![capabilities.to_string(), id],
        )
        .expect("更新 capabilities 失败");
    }

    fn set_enabled(conn: &Connection, id: &str, enabled: bool) {
        conn.execute(
            "UPDATE inference_providers SET enabled = ?1 WHERE id = ?2",
            params![i64::from(enabled), id],
        )
        .expect("更新启用状态失败");
    }

    fn set_default_provider(conn: &mut Connection, id: Option<&str>) {
        update_backend_settings(
            conn,
            &json!({ "chat": { "default_provider_id": id } }),
        )
        .expect("设置默认对话模型失败");
    }

    fn force_default_provider(conn: &Connection, id: &str) {
        conn.execute(
            "UPDATE app_settings SET value = ?1 WHERE key = 'chat.default_provider_id'",
            params![json!(id).to_string()],
        )
        .expect("强制写入默认对话模型失败");
    }

    fn grant_consent(conn: &mut Connection) {
        grant_cloud_consent(conn).expect("授权云端失败");
    }

    fn enable_cloud(conn: &mut Connection) {
        grant_consent(conn);
        update_backend_settings(conn, &json!({ "chat": { "cloud_enabled": true } }))
            .expect("启用云端失败");
    }

    fn provider_with(kind: &str, capabilities: Value) -> InferenceProvider {
        InferenceProvider {
            id: "provider-test".to_string(),
            kind: kind.to_string(),
            label: "测试提供方".to_string(),
            base_url: String::new(),
            model: "test-model".to_string(),
            api_key_ref: None,
            has_api_key: false,
            capabilities,
            timeout_ms: 60_000,
            enabled: true,
            is_builtin: false,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn capability_defaults_and_tool_calling_follow_d3() {
        for (caps, expected) in [
            (json!({}), true),
            (json!({"chat": true}), true),
            (json!({"chat": false}), false),
            (json!({"chat": "false"}), true),
            (json!({"chat": 0}), true),
            (json!({"chat": null}), true),
        ] {
            assert_eq!(capability_chat_enabled(&caps), expected, "chat 能力：{caps}");
        }
        for (caps, expected) in [
            (json!({}), true),
            (json!({"streaming": true}), true),
            (json!({"streaming": false}), false),
            (json!({"streaming": "false"}), true),
            (json!({"streaming": 0}), true),
            (json!({"streaming": null}), true),
        ] {
            assert_eq!(
                capability_streaming_enabled(&caps),
                expected,
                "streaming 能力：{caps}"
            );
        }
        for (caps, expected) in [
            (json!({}), ToolCallingMode::Native),
            (json!({"tool_calling": null}), ToolCallingMode::Native),
            (json!({"tool_calling": true}), ToolCallingMode::Native),
            (json!({"tool_calling": 1}), ToolCallingMode::Native),
            (json!({"tool_calling": []}), ToolCallingMode::Native),
            (json!({"tool_calling": ""}), ToolCallingMode::Native),
            (json!({"tool_calling": "native"}), ToolCallingMode::Native),
            (json!({"tool_calling": "json"}), ToolCallingMode::Json),
            (json!({"tool_calling": "none"}), ToolCallingMode::None),
            (json!({"tool_calling": "unknown"}), ToolCallingMode::None),
            (json!({"tool_calling": "Native"}), ToolCallingMode::None),
            (json!({"tool_calling": " native "}), ToolCallingMode::None),
        ] {
            assert_eq!(
                capability_tool_calling(&caps),
                expected,
                "tool_calling 能力：{caps}"
            );
        }
        for (caps, expected) in [
            (json!({}), 8192),
            (json!({"context_window": 32768}), 32768),
            (json!({"context_window": 0}), 8192),
            (json!({"context_window": -1}), 8192),
            (json!({"context_window": 1.5}), 8192),
            (json!({"context_window": 8192.0}), 8192),
            (json!({"context_window": "16384"}), 8192),
            (json!({"context_window": null}), 8192),
            (json!({"context_window": true}), 8192),
        ] {
            assert_eq!(
                capability_context_window(&caps),
                expected,
                "context_window 能力：{caps}"
            );
        }

        assert!(provider_is_chatable(&provider_with("ollama", json!({}))));
        assert!(provider_is_chatable(&provider_with(
            "openai_compatible",
            json!({})
        )));
        assert!(!provider_is_chatable(&provider_with(
            "ollama",
            json!({"chat": false})
        )));
        assert!(!provider_is_chatable(&provider_with(
            "local_onnx",
            json!({"chat": true})
        )));
        assert!(!provider_is_chatable(&provider_with(
            "unknown_kind",
            json!({})
        )));
    }

    #[test]
    fn invalid_mode_is_rejected_with_validation_failed() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let ollama = create_provider(&conn, "ollama", "本地", json!({}));
        for mode in ["", "chat", "QA", "agent2"] {
            let error = resolve_chat_provider(&conn, &store, Some(&ollama), mode)
                .expect_err("非法 mode 应被拒绝");
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
            assert!(error.contains("mode"), "{error}");
        }
    }

    #[test]
    fn invalid_requested_provider_id_is_validation_failed_without_fallback() {
        let mut conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let ollama = create_provider(&conn, "ollama", "本地", json!({}));
        set_default_provider(&mut conn, Some(&ollama));

        for requested in ["missing-provider", "", "   "] {
            let error = resolve_chat_provider(&conn, &store, Some(requested), "qa")
                .expect_err("无效请求 id 应返回 VALIDATION_FAILED");
            assert!(error.starts_with("VALIDATION_FAILED:"), "{requested}: {error}");
        }

        let missing = resolve_chat_provider(&conn, &store, Some("missing-provider"), "qa")
            .expect_err("不存在的请求 id 应被拒绝");
        assert!(missing.contains("推理配置不存在"), "{missing}");
        assert!(
            resolve_chat_provider(&conn, &store, None, "qa").is_ok(),
            "默认提供方仍应可用，请求 id 无效不得静默回退"
        );
    }

    #[test]
    fn unique_usable_provider_is_auto_selected_and_unusable_ones_ignored() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let only_usable = create_provider(&conn, "ollama", "唯一可用", json!({}));

        let disabled = create_provider(&conn, "ollama", "已禁用", json!({}));
        set_enabled(&conn, &disabled, false);
        create_provider(&conn, "ollama", "不可对话", json!({"chat": false}));
        create_provider(&conn, "ollama", "非流式", json!({"streaming": false}));
        // 迁移内置的 local_onnx 始终不参与候选。
        assert!(
            providers::get_provider_row(&conn, BUILTIN_LOCAL_ONNX_ID)
                .expect("读取内置提供方失败")
                .is_some()
        );

        let resolved = resolve_chat_provider(&conn, &store, None, "qa")
            .expect("唯一可用提供方应自动选中");
        assert_eq!(resolved.provider_id, only_usable);
        assert_eq!(resolved.provider_label, "唯一可用");
        assert_eq!(resolved.kind, "ollama");
        assert_eq!(resolved.base_url, "http://127.0.0.1:11434");
        assert_eq!(resolved.model, "唯一可用-model");
        assert_eq!(resolved.timeout_ms, 60_000);
        assert_eq!(resolved.context_window, 8192);
        assert_eq!(resolved.tool_calling, ToolCallingMode::Native);
        assert_eq!(resolved.credential_key, None);

        set_enabled(&conn, &only_usable, false);
        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("没有可用提供方应返回 CHAT_PROVIDER_REQUIRED");
        assert_eq!(error, CHAT_PROVIDER_REQUIRED_NOT_CONFIGURED);
        assert!(error.contains("尚未配置"), "{error}");
    }

    #[test]
    fn multiple_usable_providers_are_ambiguous_and_default_takes_precedence() {
        let mut conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let first = create_provider(&conn, "ollama", "本地一", json!({}));
        let second = create_provider(&conn, "ollama", "本地二", json!({}));

        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("多个可用提供方应要求选择");
        assert_eq!(error, CHAT_PROVIDER_REQUIRED_AMBIGUOUS);
        assert!(error.contains("请选择提供方"), "{error}");

        assert_eq!(
            resolve_chat_provider(&conn, &store, Some(&first), "qa")
                .expect("显式选择应成功")
                .provider_id,
            first
        );
        assert_eq!(
            resolve_chat_provider(&conn, &store, Some(&second), "qa")
                .expect("显式选择应成功")
                .provider_id,
            second
        );

        set_default_provider(&mut conn, Some(&second));
        assert_eq!(
            resolve_chat_provider(&conn, &store, None, "qa")
                .expect("默认提供方应被使用")
                .provider_id,
            second
        );
        assert_eq!(
            resolve_chat_provider(&conn, &store, Some(&first), "qa")
                .expect("显式提供方优先于默认")
                .provider_id,
            first
        );

        set_enabled(&conn, &second, false);
        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("默认提供方禁用后不得回退到其他可用提供方");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_DISABLED);
    }

    #[test]
    fn ambiguity_counts_providers_before_cloud_gate() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        create_provider(&conn, "ollama", "本地", json!({}));
        create_provider(&conn, "openai_compatible", "云端", json!({}));

        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("本地 + 未授权云端仍属于多个可用提供方");
        assert_eq!(error, CHAT_PROVIDER_REQUIRED_AMBIGUOUS);
    }

    #[test]
    fn unique_cloud_provider_is_selected_then_fails_cloud_gate() {
        let conn = setup_conn();
        create_provider(&conn, "openai_compatible", "云端", json!({}));

        let error = resolve_chat_provider(&conn, &MemoryCredentialStore::new(), None, "qa")
            .expect_err("唯一云端提供方缺凭据时应由云端闸门拒绝");
        assert_eq!(error, CREDENTIAL_NOT_FOUND);
        assert!(!error.starts_with("CHAT_PROVIDER_REQUIRED"));
    }

    #[test]
    fn default_provider_missing_or_legacy_local_onnx_is_unavailable() {
        let mut conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let default_id = create_provider(&conn, "ollama", "默认", json!({}));
        let other_id = create_provider(&conn, "ollama", "其他", json!({}));
        set_default_provider(&mut conn, Some(&default_id));

        conn.execute(
            "DELETE FROM inference_providers WHERE id = ?1",
            [&default_id],
        )
        .expect("删除默认提供方失败");

        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("默认提供方已删除应不可用");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_MISSING);
        assert_eq!(
            resolve_chat_provider(&conn, &store, Some(&other_id), "qa")
                .expect("显式选择其他可用提供方应成功")
                .provider_id,
            other_id
        );
        let explicit_missing = resolve_chat_provider(&conn, &store, Some(&default_id), "qa")
            .expect_err("显式请求已删除的提供方应返回 VALIDATION_FAILED");
        assert!(explicit_missing.starts_with("VALIDATION_FAILED:"));

        set_default_provider(&mut conn, Some(&other_id));
        set_capabilities(&conn, &other_id, json!({"chat": false}));
        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("默认提供方不可对话应不可用");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_CHAT);

        force_default_provider(&conn, BUILTIN_LOCAL_ONNX_ID);
        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("历史遗留的 local_onnx 默认值应不可用");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_LOCAL_ONNX);
    }

    #[test]
    fn ollama_availability_matrix_and_cloud_exemptions() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let id = create_provider(&conn, "ollama", "本地 Ollama", json!({}));

        let resolved = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect("Ollama 应豁免授权、云端开关与凭据");
        assert_eq!(resolved.kind, "ollama");
        assert_eq!(resolved.credential_key, None);
        assert!(resolve_chat_provider(&conn, &store, Some(&id), "agent").is_ok());

        set_enabled(&conn, &id, false);
        let error =
            resolve_chat_provider(&conn, &store, Some(&id), "qa").expect_err("禁用应不可用");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_DISABLED);
        set_enabled(&conn, &id, true);

        set_capabilities(&conn, &id, json!({"chat": false}));
        let error =
            resolve_chat_provider(&conn, &store, Some(&id), "qa").expect_err("chat=false 应不可用");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_CHAT);

        set_capabilities(&conn, &id, json!({"streaming": false}));
        let error = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("streaming=false 应不可用");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_STREAMING);

        set_capabilities(&conn, &id, json!({"chat": "false", "streaming": 0}));
        assert!(
            resolve_chat_provider(&conn, &store, Some(&id), "qa").is_ok(),
            "非布尔能力值按缺省 true 处理"
        );
    }

    #[test]
    fn agent_mode_accepts_native_and_json_for_ollama() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let id = create_provider(&conn, "ollama", "本地 Ollama", json!({}));

        for caps in [
            json!({}),
            json!({"tool_calling": "native"}),
            json!({"tool_calling": ""}),
            json!({"tool_calling": true}),
            json!({"tool_calling": null}),
        ] {
            set_capabilities(&conn, &id, caps.clone());
            let resolved = resolve_chat_provider(&conn, &store, Some(&id), "agent")
                .unwrap_or_else(|error| panic!("{caps} 应允许 agent：{error}"));
            assert_eq!(resolved.tool_calling, ToolCallingMode::Native);
            assert!(resolved.supports_native_tools());
            assert!(resolved.supports_agent());
        }

        set_capabilities(&conn, &id, json!({"tool_calling": "json"}));
        let resolved = resolve_chat_provider(&conn, &store, Some(&id), "agent")
            .expect("tool_calling=json 应允许 agent");
        assert_eq!(resolved.tool_calling, ToolCallingMode::Json);
        assert!(!resolved.supports_native_tools());
        assert!(resolved.supports_agent());
        assert_eq!(
            resolve_chat_provider(&conn, &store, Some(&id), "qa")
                .expect("qa 模式不要求工具调用")
                .tool_calling,
            ToolCallingMode::Json
        );

        for (caps, expected_mode) in [
            (json!({"tool_calling": "none"}), ToolCallingMode::None),
            (json!({"tool_calling": "unknown"}), ToolCallingMode::None),
        ] {
            set_capabilities(&conn, &id, caps);
            let resolved = resolve_chat_provider(&conn, &store, Some(&id), "qa")
                .expect("qa 模式不要求工具调用");
            assert_eq!(resolved.tool_calling, expected_mode);
            assert!(!resolved.supports_native_tools());
            assert!(!resolved.supports_agent());
            let error = resolve_chat_provider(&conn, &store, Some(&id), "agent")
                .expect_err("agent 模式要求 tool_calling 为 native 或 json");
            assert_eq!(error, TOOL_CALLING_UNSUPPORTED_MESSAGE);
        }
    }

    #[test]
    fn openai_compatible_cloud_gate_matrix_and_order() {
        let mut conn = setup_conn();
        let id = create_provider(&conn, "openai_compatible", "云端模型", json!({}));

        let error = resolve_chat_provider(&conn, &MemoryCredentialStore::new(), Some(&id), "qa")
            .expect_err("缺凭据应返回 CREDENTIAL_NOT_FOUND");
        assert_eq!(error, CREDENTIAL_NOT_FOUND);

        let store = cloud_store();
        let error = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("未授权应返回 CONSENT_REQUIRED");
        assert!(error.starts_with("CONSENT_REQUIRED:"), "{error}");
        assert!(error.contains("尚未授权云端数据外发"), "{error}");

        grant_consent(&mut conn);
        let error = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("未启用云端应返回 CLOUD_NOT_ENABLED");
        assert!(error.starts_with("CLOUD_NOT_ENABLED:"), "{error}");
        assert!(error.contains("云端能力未启用"), "{error}");

        conn.execute(
            "UPDATE app_settings SET value = 'true' WHERE key = 'chat.cloud_enabled'",
            [],
        )
        .expect("写入云端开关失败");
        conn.execute(
            "UPDATE app_settings SET value = 'null' WHERE key = 'privacy.cloud_consent_at'",
            [],
        )
        .expect("清空授权失败");
        let error = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("授权检查应先于云端开关");
        assert!(error.starts_with("CONSENT_REQUIRED:"), "{error}");
        conn.execute(
            "UPDATE app_settings SET value = 'false' WHERE key = 'chat.cloud_enabled'",
            [],
        )
        .expect("重置云端开关失败");
        enable_cloud(&mut conn);

        let resolved = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect("凭据 + 授权 + 云端开关齐全应通过");
        assert_eq!(resolved.provider_id, id);
        assert_eq!(resolved.kind, "openai_compatible");
        assert_eq!(resolved.credential_key.as_deref(), Some(CLOUD_KEY_REF));
        assert_eq!(resolved.tool_calling, ToolCallingMode::Native);
        assert!(resolve_chat_provider(&conn, &store, Some(&id), "agent").is_ok());

        let missing_store =
            resolve_chat_provider(&conn, &MemoryCredentialStore::new(), Some(&id), "qa")
                .expect_err("凭据缺失即使已授权也不可通过");
        assert_eq!(missing_store, CREDENTIAL_NOT_FOUND);

        conn.execute(
            "UPDATE inference_providers SET api_key_ref = NULL WHERE id = ?1",
            [&id],
        )
        .expect("清空凭据引用失败");
        let no_ref = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("缺少凭据引用应返回 CREDENTIAL_NOT_FOUND");
        assert_eq!(no_ref, CREDENTIAL_NOT_FOUND);
        conn.execute(
            "UPDATE inference_providers SET api_key_ref = ?1 WHERE id = ?2",
            params![CLOUD_KEY_REF, &id],
        )
        .expect("恢复凭据引用失败");

        let faulty_store = cloud_store();
        faulty_store.inject_fault(MemoryFault::Exists);
        let fault = resolve_chat_provider(&conn, &faulty_store, Some(&id), "qa")
            .expect_err("凭据库故障应原样上抛");
        assert_eq!(fault, CREDENTIAL_STORE_UNAVAILABLE);
        assert!(resolve_chat_provider(&conn, &faulty_store, Some(&id), "qa").is_ok());

        set_capabilities(&conn, &id, json!({"tool_calling": "json"}));
        assert!(resolve_chat_provider(&conn, &store, Some(&id), "qa").is_ok());
        let json_agent = resolve_chat_provider(&conn, &store, Some(&id), "agent")
            .expect("agent 模式 json 工具调用兜底应通过");
        assert_eq!(json_agent.tool_calling, ToolCallingMode::Json);
        assert!(!json_agent.supports_native_tools());
        assert!(json_agent.supports_agent());
        set_capabilities(&conn, &id, json!({"tool_calling": "none"}));
        let unsupported = resolve_chat_provider(&conn, &store, Some(&id), "agent")
            .expect_err("agent 模式 none 应拒绝");
        assert_eq!(unsupported, TOOL_CALLING_UNSUPPORTED_MESSAGE);
    }

    #[test]
    fn availability_checks_precede_cloud_gates_for_openai_compatible() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let id = create_provider(&conn, "openai_compatible", "云端模型", json!({}));

        set_enabled(&conn, &id, false);
        let error = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("禁用优先于凭据检查");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_DISABLED);
        set_enabled(&conn, &id, true);

        set_capabilities(&conn, &id, json!({"chat": false}));
        let error = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("不可对话优先于凭据检查");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_CHAT);

        set_capabilities(&conn, &id, json!({"streaming": false}));
        let error = resolve_chat_provider(&conn, &store, Some(&id), "qa")
            .expect_err("未声明流式优先于凭据检查");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_STREAMING);

        set_capabilities(&conn, &id, json!({"tool_calling": "none"}));
        let error = resolve_chat_provider(&conn, &store, Some(&id), "agent")
            .expect_err("云端闸门应先于 tool_calling 检查");
        assert_eq!(error, CREDENTIAL_NOT_FOUND);
    }

    #[test]
    fn local_onnx_is_never_chatable_even_with_full_capabilities() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        set_capabilities(
            &conn,
            BUILTIN_LOCAL_ONNX_ID,
            json!({"chat": true, "streaming": true, "tool_calling": "native"}),
        );

        for mode in ["qa", "agent"] {
            let error =
                resolve_chat_provider(&conn, &store, Some(BUILTIN_LOCAL_ONNX_ID), mode)
                    .expect_err("local_onnx 恒不可对话");
            assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_LOCAL_ONNX);
        }

        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("local_onnx 不参与自动选择");
        assert_eq!(error, CHAT_PROVIDER_REQUIRED_NOT_CONFIGURED);

        force_default_provider(&conn, BUILTIN_LOCAL_ONNX_ID);
        let error = resolve_chat_provider(&conn, &store, None, "qa")
            .expect_err("local_onnx 不能作为默认对话模型");
        assert_eq!(error, CHAT_PROVIDER_UNAVAILABLE_LOCAL_ONNX);
    }

    #[test]
    fn resolved_provider_exposes_custom_timeout_and_context_window() {
        let conn = setup_conn();
        let store = MemoryCredentialStore::new();
        let input = UpsertInferenceProviderInput {
            id: None,
            kind: "ollama".to_string(),
            label: "自定义 Ollama".to_string(),
            base_url: "http://127.0.0.1:22434".to_string(),
            model: "qwen2.5:7b".to_string(),
            api_key_ref: None,
            timeout_ms: Some(90_000),
            capabilities: Some(json!({
                "context_window": 32768,
                "tool_calling": "native"
            })),
        };
        let id = upsert_inference_provider(&conn, &input)
            .expect("创建推理配置失败")
            .id;

        let resolved = resolve_chat_provider(&conn, &store, Some(&id), "agent")
            .expect("自定义 Ollama 应通过");
        assert_eq!(
            resolved,
            ResolvedChatProvider {
                provider_id: id,
                provider_label: "自定义 Ollama".to_string(),
                kind: "ollama".to_string(),
                base_url: "http://127.0.0.1:22434".to_string(),
                model: "qwen2.5:7b".to_string(),
                timeout_ms: 90_000,
                context_window: 32768,
                tool_calling: ToolCallingMode::Native,
                credential_key: None,
            }
        );

        set_capabilities(&conn, &resolved.provider_id, json!({"context_window": 0}));
        let fallback = resolve_chat_provider(&conn, &store, None, "qa")
            .expect("唯一提供方应自动选中");
        assert_eq!(fallback.context_window, DEFAULT_CONTEXT_WINDOW);
    }
}
