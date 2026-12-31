use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::models::rag::{InferenceProvider, UpsertInferenceProviderInput};
use crate::rag::credentials::{CredentialStore, default_api_key_ref};

pub const BUILTIN_LOCAL_ONNX_ID: &str = "builtin-local-onnx";
const DEFAULT_TIMEOUT_MS: i64 = 60_000;
const PROVIDER_COLUMNS: &str = "id, kind, label, base_url, model, api_key_ref, capabilities, timeout_ms, enabled, is_builtin, created_at, updated_at";

fn now_string() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn parse_capabilities(raw: &str, provider_id: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| format!("解析推理配置 {provider_id} 的 capabilities 失败：{e}"))?;
    if !value.is_object() {
        return Err(format!(
            "解析推理配置 {provider_id} 的 capabilities 失败：必须是 JSON 对象"
        ));
    }
    Ok(value)
}

#[allow(clippy::type_complexity)]
fn provider_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(InferenceProvider, String)> {
    Ok((
        InferenceProvider {
            id: row.get(0)?,
            kind: row.get(1)?,
            label: row.get(2)?,
            base_url: row.get(3)?,
            model: row.get(4)?,
            api_key_ref: row.get(5)?,
            has_api_key: false,
            capabilities: Value::Null,
            timeout_ms: row.get(7)?,
            enabled: row.get::<_, i64>(8)? != 0,
            is_builtin: row.get::<_, i64>(9)? != 0,
            created_at: row.get(10)?,
            updated_at: row.get(11)?,
        },
        row.get(6)?,
    ))
}

fn finalize_provider(
    mut provider: InferenceProvider,
    raw_capabilities: String,
) -> Result<InferenceProvider, String> {
    provider.capabilities = parse_capabilities(&raw_capabilities, &provider.id)?;
    Ok(provider)
}

/// 列出全部推理配置；内置行排在前面，结果不包含任何明文密钥。
pub fn list_inference_providers(conn: &Connection) -> Result<Vec<InferenceProvider>, String> {
    let sql = format!(
        "SELECT {PROVIDER_COLUMNS} FROM inference_providers ORDER BY is_builtin DESC, created_at ASC, id ASC"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("读取推理配置失败：{e}"))?;
    let rows = stmt
        .query_map([], provider_from_row)
        .map_err(|e| format!("读取推理配置失败：{e}"))?;

    let mut providers = Vec::new();
    for row in rows {
        let (provider, raw_capabilities) = row.map_err(|e| format!("读取推理配置失败：{e}"))?;
        providers.push(finalize_provider(provider, raw_capabilities)?);
    }
    Ok(providers)
}

fn api_key_ref_of(provider: &InferenceProvider) -> Option<String> {
    provider
        .api_key_ref
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub fn fill_provider_has_api_key(
    provider: &mut InferenceProvider,
    store: &dyn CredentialStore,
) -> Result<(), String> {
    provider.has_api_key = match api_key_ref_of(provider) {
        Some(key_ref) => store.exists(&key_ref)?,
        None => false,
    };
    Ok(())
}

/// 列出全部推理配置并填充 `has_api_key`；凭据存储异常原样上抛，不伪装为未设置。
pub fn list_inference_providers_with_store(
    conn: &Connection,
    store: &dyn CredentialStore,
) -> Result<Vec<InferenceProvider>, String> {
    let mut providers = list_inference_providers(conn)?;
    for provider in providers.iter_mut() {
        fill_provider_has_api_key(provider, store)?;
    }
    Ok(providers)
}

pub(crate) fn get_provider_row(conn: &Connection, id: &str) -> Result<Option<InferenceProvider>, String> {
    let sql = format!("SELECT {PROVIDER_COLUMNS} FROM inference_providers WHERE id = ?1");
    let row = conn
        .query_row(&sql, [id], provider_from_row)
        .optional()
        .map_err(|e| format!("读取推理配置失败：{e}"))?;
    match row {
        Some((provider, raw_capabilities)) => {
            Ok(Some(finalize_provider(provider, raw_capabilities)?))
        }
        None => Ok(None),
    }
}

pub fn get_inference_provider(
    conn: &Connection,
    id: &str,
) -> Result<Option<InferenceProvider>, String> {
    get_provider_row(conn, id.trim())
}

fn validate_provider_kind(kind: &str) -> Result<&str, String> {
    match kind {
        "ollama" | "openai_compatible" => Ok(kind),
        "local_onnx" => Err(validation_error(
            "内置 local_onnx 推理配置由系统维护，不能由用户创建或修改",
        )),
        other => Err(validation_error(format!(
            "不支持的推理配置类型：{other}（仅支持 ollama / openai_compatible）"
        ))),
    }
}

fn required_text(field: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(validation_error(format!("{field} 不能为空")));
    }
    Ok(trimmed.to_string())
}

fn normalize_api_key_ref(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn validate_capabilities(value: &Value) -> Result<(), String> {
    if !value.is_object() {
        return Err(validation_error("capabilities 必须是 JSON 对象"));
    }
    Ok(())
}

/// 新建或更新推理配置元数据；内置行不可修改，输入结构与数据库均不接受明文 Key。
pub fn upsert_inference_provider(
    conn: &Connection,
    input: &UpsertInferenceProviderInput,
) -> Result<InferenceProvider, String> {
    let requested_id = match input.id.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(validation_error("id 不能为空字符串"));
            }
            Some(trimmed.to_string())
        }
        None => None,
    };

    let existing = match requested_id.as_deref() {
        Some(id) => {
            let provider = get_provider_row(conn, id)?
                .ok_or_else(|| validation_error(format!("推理配置不存在：{id}")))?;
            if provider.is_builtin {
                return Err(validation_error("内置推理配置不可修改或删除"));
            }
            Some(provider)
        }
        None => None,
    };

    let kind = validate_provider_kind(input.kind.trim())?.to_string();
    let label = required_text("label", &input.label)?;
    let base_url = required_text("base_url", &input.base_url)?;
    let model = required_text("model", &input.model)?;

    let api_key_ref = match normalize_api_key_ref(input.api_key_ref.as_deref()) {
        Some(value) => Some(value),
        None => existing
            .as_ref()
            .and_then(|provider| provider.api_key_ref.clone()),
    };
    if kind == "openai_compatible" && api_key_ref.is_none() {
        return Err(validation_error(
            "openai_compatible 配置需要提供 api_key_ref（系统凭据引用名，不保存明文密钥）",
        ));
    }

    let timeout_ms = match input.timeout_ms {
        Some(value) if value <= 0 => {
            return Err(validation_error("timeout_ms 必须是正整数"));
        }
        Some(value) => value,
        None => existing
            .as_ref()
            .map(|provider| provider.timeout_ms)
            .unwrap_or(DEFAULT_TIMEOUT_MS),
    };

    let capabilities = match &input.capabilities {
        Some(value) => {
            validate_capabilities(value)?;
            value.clone()
        }
        None => existing
            .as_ref()
            .map(|provider| provider.capabilities.clone())
            .unwrap_or_else(|| json!({})),
    };

    crate::materials::study::budget::validate(&capabilities)?;
    let capabilities_raw = serde_json::to_string(&capabilities)
        .map_err(|e| format!("编码推理配置 capabilities 失败：{e}"))?;
    let now = now_string();

    let id = if let Some(provider) = existing {
        conn.execute(
            "UPDATE inference_providers
             SET kind = ?1, label = ?2, base_url = ?3, model = ?4, api_key_ref = ?5,
                 capabilities = ?6, timeout_ms = ?7, updated_at = ?8
             WHERE id = ?9",
            params![
                kind,
                label,
                base_url,
                model,
                api_key_ref,
                capabilities_raw,
                timeout_ms,
                now,
                provider.id
            ],
        )
        .map_err(|e| format!("更新推理配置失败：{e}"))?;
        provider.id
    } else {
        let id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO inference_providers
                (id, kind, label, base_url, model, api_key_ref, capabilities, timeout_ms, enabled, is_builtin, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 0, ?9, ?9)",
            params![
                id,
                kind,
                label,
                base_url,
                model,
                api_key_ref,
                capabilities_raw,
                timeout_ms,
                now
            ],
        )
        .map_err(|e| format!("创建推理配置失败：{e}"))?;
        id
    };

    get_provider_row(conn, &id)?.ok_or_else(|| format!("读取刚写入的推理配置失败：{id}"))
}

/// 删除用户推理配置；内置行或仍被 `embedding_profiles` 引用的配置不可删除。
pub fn delete_inference_provider(conn: &Connection, provider_id: &str) -> Result<(), String> {
    let id = provider_id.trim();
    if id.is_empty() {
        return Err(validation_error("providerId 不能为空"));
    }
    let provider = validate_provider_deletable(conn, id)?;

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("删除推理配置失败：{e}"))?;
    tx.execute("DELETE FROM inference_providers WHERE id = ?1", [id])
        .map_err(|e| format!("删除推理配置失败：{e}"))?;
    tx.commit()
        .map_err(|e| format!("提交删除推理配置失败：{e}"))?;
    let _ = provider;
    Ok(())
}

/// 删除推理配置并同步删除系统凭据；凭据删除失败时回滚数据库删除。
pub fn delete_inference_provider_with_store(
    conn: &Connection,
    store: &dyn CredentialStore,
    provider_id: &str,
) -> Result<(), String> {
    let id = provider_id.trim();
    if id.is_empty() {
        return Err(validation_error("providerId 不能为空"));
    }
    let provider = validate_provider_deletable(conn, id)?;
    let key_ref = api_key_ref_of(&provider);

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("删除推理配置失败：{e}"))?;
    tx.execute("DELETE FROM inference_providers WHERE id = ?1", [id])
        .map_err(|e| format!("删除推理配置失败：{e}"))?;
    if let Some(key_ref) = key_ref {
        store.delete_secret(&key_ref)?;
    }
    tx.commit()
        .map_err(|e| format!("提交删除推理配置失败：{e}"))?;
    Ok(())
}

fn validate_provider_deletable(
    conn: &Connection,
    id: &str,
) -> Result<InferenceProvider, String> {
    let provider = get_provider_row(conn, id)?
        .ok_or_else(|| validation_error(format!("推理配置不存在：{id}")))?;
    if provider.is_builtin || id == BUILTIN_LOCAL_ONNX_ID {
        return Err(validation_error("内置推理配置不可修改或删除"));
    }

    let reference_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM embedding_profiles WHERE provider_id = ?1",
            [id],
            |row| row.get(0),
        )
        .map_err(|e| format!("检查推理配置引用失败：{e}"))?;
    if reference_count > 0 {
        return Err(validation_error(format!(
            "推理配置仍被 {reference_count} 个索引配置引用，不能删除"
        )));
    }
    Ok(provider)
}

/// 写入云端提供方 API Key：密钥仅存系统凭据库，数据库只更新 `api_key_ref`。
pub fn set_provider_api_key(
    conn: &Connection,
    store: &dyn CredentialStore,
    provider_id: &str,
    api_key: &str,
) -> Result<InferenceProvider, String> {
    let id = provider_id.trim();
    if id.is_empty() {
        return Err(validation_error("providerId 不能为空"));
    }
    let secret = api_key.trim();
    if secret.is_empty() {
        return Err(validation_error("API Key 不能为空"));
    }
    let mut provider = get_provider_row(conn, id)?
        .ok_or_else(|| validation_error(format!("推理配置不存在：{id}")))?;
    if provider.is_builtin || id == BUILTIN_LOCAL_ONNX_ID {
        return Err(validation_error("内置推理配置不可设置 API Key"));
    }
    if provider.kind != "openai_compatible" {
        return Err(validation_error(
            "仅 openai_compatible 推理配置可设置 API Key",
        ));
    }
    let key_ref = api_key_ref_of(&provider).unwrap_or_else(|| default_api_key_ref(id));
    store.set_secret(&key_ref, secret)?;
    let now = now_string();
    let updated = conn.execute(
        "UPDATE inference_providers SET api_key_ref = ?1, updated_at = ?2 WHERE id = ?3",
        params![key_ref, now, id],
    );
    match updated {
        Ok(0) => {
            let _ = store.delete_secret(&key_ref);
            return Err(validation_error(format!("推理配置不存在：{id}")));
        }
        Ok(_) => {}
        Err(error) => {
            let _ = store.delete_secret(&key_ref);
            return Err(format!("更新推理配置失败：{error}"));
        }
    }
    provider.api_key_ref = Some(key_ref);
    provider.has_api_key = true;
    provider.updated_at = now;
    Ok(provider)
}

/// 清除提供方 API Key：凭据删除失败时回滚数据库 `api_key_ref` 清理。
pub fn delete_provider_api_key(
    conn: &Connection,
    store: &dyn CredentialStore,
    provider_id: &str,
) -> Result<InferenceProvider, String> {
    let id = provider_id.trim();
    if id.is_empty() {
        return Err(validation_error("providerId 不能为空"));
    }
    let mut provider = get_provider_row(conn, id)?
        .ok_or_else(|| validation_error(format!("推理配置不存在：{id}")))?;
    if provider.is_builtin || id == BUILTIN_LOCAL_ONNX_ID {
        return Err(validation_error("内置推理配置不可删除 API Key"));
    }
    let Some(key_ref) = api_key_ref_of(&provider) else {
        provider.has_api_key = false;
        return Ok(provider);
    };

    let now = now_string();
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("清除推理配置 API Key 失败：{e}"))?;
    tx.execute(
        "UPDATE inference_providers SET api_key_ref = NULL, updated_at = ?1 WHERE id = ?2",
        params![now, id],
    )
    .map_err(|e| format!("清除推理配置 API Key 失败：{e}"))?;
    store.delete_secret(&key_ref)?;
    tx.commit()
        .map_err(|e| format!("提交清除推理配置 API Key 失败：{e}"))?;
    provider.api_key_ref = None;
    provider.has_api_key = false;
    provider.updated_at = now;
    Ok(provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        crate::rag::settings::ensure_defaults(&conn).expect("补齐默认设置失败");
        conn
    }

    fn sample_input() -> UpsertInferenceProviderInput {
        UpsertInferenceProviderInput {
            id: None,
            kind: "ollama".to_string(),
            label: "本地 Qwen".to_string(),
            base_url: "http://127.0.0.1:11434".to_string(),
            model: "qwen2.5:7b".to_string(),
            api_key_ref: None,
            timeout_ms: None,
            capabilities: Some(json!({"chat": true})),
        }
    }

    #[test]
    fn list_contains_builtin_and_builtin_is_protected() {
        let conn = setup();
        let providers = list_inference_providers(&conn).expect("读取推理配置失败");
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].id, BUILTIN_LOCAL_ONNX_ID);
        assert!(providers[0].is_builtin);
        assert_eq!(providers[0].kind, "local_onnx");
        assert_eq!(providers[0].capabilities["embedding_dim"], 512);

        let mut update = sample_input();
        update.id = Some(BUILTIN_LOCAL_ONNX_ID.to_string());
        let err = upsert_inference_provider(&conn, &update).expect_err("内置行应不可修改");
        assert!(err.contains("内置推理配置不可修改"));

        let err =
            delete_inference_provider(&conn, BUILTIN_LOCAL_ONNX_ID).expect_err("内置行应不可删除");
        assert!(err.contains("内置推理配置不可修改"));
        assert_eq!(list_inference_providers(&conn).expect("读取失败").len(), 1);
    }

    #[test]
    fn user_provider_crud_and_capabilities_roundtrip() {
        let conn = setup();
        let created = upsert_inference_provider(&conn, &sample_input()).expect("创建推理配置失败");
        assert!(!created.is_builtin);
        assert_eq!(created.kind, "ollama");
        assert_eq!(created.label, "本地 Qwen");
        assert_eq!(created.timeout_ms, 60_000);
        assert_eq!(created.capabilities, json!({"chat": true}));
        assert!(created.api_key_ref.is_none());

        let mut update = sample_input();
        update.id = Some(created.id.clone());
        update.label = "  本地 Qwen2  ".to_string();
        update.model = "qwen2.5:14b".to_string();
        update.base_url = "http://127.0.0.1:11435".to_string();
        update.timeout_ms = Some(120_000);
        update.capabilities = Some(json!({"chat": true, "streaming": true}));
        let updated = upsert_inference_provider(&conn, &update).expect("更新推理配置失败");
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.label, "本地 Qwen2");
        assert_eq!(updated.model, "qwen2.5:14b");
        assert_eq!(updated.timeout_ms, 120_000);
        assert_eq!(updated.capabilities["streaming"], true);
        assert_eq!(updated.created_at, created.created_at);

        let listed = list_inference_providers(&conn).expect("读取失败");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, BUILTIN_LOCAL_ONNX_ID);
        assert!(
            listed
                .iter()
                .any(|p| p.id == created.id && p.label == "本地 Qwen2")
        );

        delete_inference_provider(&conn, &created.id).expect("删除推理配置失败");
        let listed = list_inference_providers(&conn).expect("读取失败");
        assert_eq!(listed.len(), 1);
        assert!(delete_inference_provider(&conn, &created.id).is_err());
    }

    #[test]
    fn cloud_provider_stores_only_api_key_ref_metadata() {
        let conn = setup();
        let mut input = sample_input();
        input.kind = "openai_compatible".to_string();
        input.base_url = "https://api.example.com/v1".to_string();
        input.api_key_ref = Some("  credential:cloud-demo  ".to_string());

        let created = upsert_inference_provider(&conn, &input).expect("创建云端推理配置失败");
        assert_eq!(
            created.api_key_ref.as_deref(),
            Some("credential:cloud-demo")
        );

        let stored_raw: String = conn
            .query_row(
                "SELECT api_key_ref FROM inference_providers WHERE id = ?1",
                [&created.id],
                |row| row.get(0),
            )
            .expect("读取 api_key_ref 失败");
        assert_eq!(stored_raw, "credential:cloud-demo");
        let columns: Vec<String> = {
            let mut stmt = conn
                .prepare("PRAGMA table_info(inference_providers)")
                .expect("读取表结构失败");
            stmt.query_map([], |row| row.get::<_, String>(1))
                .expect("遍历列失败")
                .map(|row| row.expect("读取列名失败"))
                .collect()
        };
        assert!(columns.iter().any(|name| name == "api_key_ref"));
        assert!(
            !columns
                .iter()
                .any(|name| name == "api_key" || name.contains("secret"))
        );

        let serialized = serde_json::to_value(&created).expect("序列化失败");
        let object = serialized.as_object().expect("应为对象");
        assert!(object.contains_key("api_key_ref"));
        assert!(!object.contains_key("api_key"));
        assert!(!object.contains_key("apiKey"));

        let mut missing_ref = input.clone();
        missing_ref.api_key_ref = None;
        let err = upsert_inference_provider(&conn, &missing_ref)
            .expect_err("云端配置缺少密钥引用应被拒绝");
        assert!(err.contains("api_key_ref"));
    }

    #[test]
    fn plaintext_key_field_is_rejected_by_input_schema() {
        let raw = json!({
            "kind": "openai_compatible",
            "label": "云端",
            "baseUrl": "https://api.example.com/v1",
            "model": "demo",
            "apiKey": "sk-plaintext-key"
        });
        let parsed = serde_json::from_value::<UpsertInferenceProviderInput>(raw);
        assert!(parsed.is_err(), "输入结构不应接受明文 apiKey 字段");

        let raw_ref = json!({
            "kind": "openai_compatible",
            "label": "云端",
            "baseUrl": "https://api.example.com/v1",
            "model": "demo",
            "apiKeyRef": "credential:demo"
        });
        let parsed = serde_json::from_value::<UpsertInferenceProviderInput>(raw_ref)
            .expect("apiKeyRef 元数据字段应可解析");
        assert_eq!(parsed.api_key_ref.as_deref(), Some("credential:demo"));
    }

    #[test]
    fn referenced_provider_cannot_be_deleted() {
        let conn = setup();
        let provider = upsert_inference_provider(&conn, &sample_input()).expect("创建推理配置失败");
        conn.execute(
            "INSERT INTO embedding_profiles
                (id, provider_id, label, model, dim, normalize, chunk_size, chunk_overlap, scope, created_at, updated_at)
             VALUES ('profile-ref', ?1, '引用测试', 'demo', 512, 1, 400, 50, 'all', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [&provider.id],
        )
        .expect("写入引用配置失败");

        let err = delete_inference_provider(&conn, &provider.id).expect_err("被引用配置不可删除");
        assert!(err.starts_with("VALIDATION_FAILED:"));
        assert!(err.contains("引用"));
        assert!(
            list_inference_providers(&conn)
                .expect("读取失败")
                .iter()
                .any(|item| item.id == provider.id)
        );
    }

    #[test]
    fn validation_rejects_local_onnx_user_creation_and_bad_fields() {
        let conn = setup();

        let mut local = sample_input();
        local.kind = "local_onnx".to_string();
        let err = upsert_inference_provider(&conn, &local).expect_err("用户不能创建 local_onnx");
        assert!(err.contains("local_onnx"));

        let mut empty_label = sample_input();
        empty_label.label = "   ".to_string();
        assert!(upsert_inference_provider(&conn, &empty_label).is_err());

        let mut bad_timeout = sample_input();
        bad_timeout.timeout_ms = Some(0);
        assert!(upsert_inference_provider(&conn, &bad_timeout).is_err());

        let mut bad_caps = sample_input();
        bad_caps.capabilities = Some(json!(["chat"]));
        assert!(upsert_inference_provider(&conn, &bad_caps).is_err());

        let mut missing_id = sample_input();
        missing_id.id = Some("does-not-exist".to_string());
        assert!(upsert_inference_provider(&conn, &missing_id).is_err());

        assert_eq!(list_inference_providers(&conn).expect("读取失败").len(), 1);
    }
}
