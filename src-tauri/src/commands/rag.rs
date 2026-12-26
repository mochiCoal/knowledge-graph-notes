use rusqlite::Connection;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::db::get_connection;
use crate::models::rag::{
    BackendSettings, BackendSettingsView, CloudScopePreview, CreateEmbeddingProfileInput,
    EmbeddingProfileView, IndexBuildStartResult, IndexBuildTask, IndexStatusSnapshot,
    InferenceProvider, RetrievalFilters, RetrievalResult, RetrievalRouteResult,
    RetrievalStatusView, UpdateEmbeddingProfileInput, UpsertInferenceProviderInput,
};
use crate::rag::cloud_embedding::{ensure_cloud_consent_and_enabled, ensure_provider_credential};
use crate::rag::credentials::CredentialStore;
use crate::rag::embedding::{CLOUD_STORE_UNAVAILABLE_ERROR, EmbeddingEngineRegistry};
use crate::rag::indexer::IndexService;
use crate::rag::profiles;
use crate::rag::providers;
use crate::rag::providers::BUILTIN_LOCAL_ONNX_ID;
use crate::rag::retrieval;
use crate::rag::settings;

const FALLBACK_ERROR_CODE: &str = "INTERNAL_ERROR";

fn has_error_code(message: &str) -> bool {
    let Some((code, _)) = message.split_once(':') else {
        return false;
    };
    let code = code.trim();
    !code.is_empty()
        && code.contains('_')
        && code
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch == '_')
}

/// 统一错误格式为 `"CODE: 提示"`：已有错误码的错误原样保留，其余补齐兜底错误码。
pub(crate) fn format_rag_error(error: String) -> String {
    if has_error_code(&error) {
        return error;
    }
    let message = error.trim();
    let message = if message.is_empty() {
        "未知错误"
    } else {
        message
    };
    format!("{FALLBACK_ERROR_CODE}: {message}")
}

fn map_error<T>(result: Result<T, String>) -> Result<T, String> {
    result.map_err(format_rag_error)
}

fn connection_from_app(app: &AppHandle) -> Result<Connection, String> {
    get_connection(app).map_err(format_rag_error)
}

fn service_from_app(app: &AppHandle) -> Result<IndexService, String> {
    app.try_state::<IndexService>()
        .map(|state| state.inner().clone())
        .ok_or_else(|| "INDEX_NOT_READY: 索引服务尚未初始化".to_string())
}

pub(crate) fn load_backend_settings_view(
    conn: &Connection,
) -> Result<BackendSettingsView, String> {
    let settings = map_error(settings::get_backend_settings(conn))?;
    let index_status = map_error(profiles::get_index_status(conn, None))?;
    let retrieval_status = map_error(profiles::get_retrieval_status(conn))?;
    Ok(BackendSettingsView {
        settings,
        index_status,
        retrieval_status,
    })
}

pub(crate) fn grant_cloud_consent_in_conn(conn: &mut Connection) -> Result<BackendSettings, String> {
    map_error(settings::grant_cloud_consent(conn))
}

pub(crate) fn revoke_cloud_consent_in_conn(
    conn: &mut Connection,
) -> Result<BackendSettings, String> {
    map_error(settings::revoke_cloud_consent(conn))
}

pub(crate) fn apply_backend_settings_patch(
    conn: &mut Connection,
    patch: &Value,
) -> Result<BackendSettings, String> {
    map_error(settings::update_backend_settings(conn, patch))
}

#[cfg(test)]
pub(crate) fn list_providers_in_conn(
    conn: &Connection,
) -> Result<Vec<InferenceProvider>, String> {
    map_error(providers::list_inference_providers(conn))
}

#[cfg(test)]
pub(crate) fn upsert_provider_in_conn(
    conn: &Connection,
    input: &UpsertInferenceProviderInput,
) -> Result<InferenceProvider, String> {
    map_error(providers::upsert_inference_provider(conn, input))
}

#[cfg(test)]
pub(crate) fn delete_provider_in_conn(
    conn: &Connection,
    provider_id: &str,
) -> Result<(), String> {
    map_error(providers::delete_inference_provider(conn, provider_id))
}

fn require_credential_store(
    registry: &EmbeddingEngineRegistry,
) -> Result<std::sync::Arc<dyn CredentialStore>, String> {
    registry
        .credential_store()
        .ok_or_else(|| CLOUD_STORE_UNAVAILABLE_ERROR.to_string())
}

pub(crate) fn list_providers_with_store_in_conn(
    conn: &Connection,
    store: &dyn CredentialStore,
) -> Result<Vec<InferenceProvider>, String> {
    map_error(providers::list_inference_providers_with_store(conn, store))
}

pub(crate) fn upsert_provider_with_store_in_conn(
    conn: &Connection,
    store: &dyn CredentialStore,
    input: &UpsertInferenceProviderInput,
) -> Result<InferenceProvider, String> {
    let mut provider = map_error(providers::upsert_inference_provider(conn, input))?;
    map_error(providers::fill_provider_has_api_key(
        &mut provider,
        store,
    ))?;
    Ok(provider)
}

pub(crate) fn set_provider_api_key_in_conn(
    conn: &Connection,
    store: &dyn CredentialStore,
    provider_id: &str,
    api_key: &str,
) -> Result<InferenceProvider, String> {
    map_error(providers::set_provider_api_key(
        conn, store, provider_id, api_key,
    ))
}

pub(crate) fn delete_provider_api_key_in_conn(
    conn: &Connection,
    store: &dyn CredentialStore,
    provider_id: &str,
) -> Result<InferenceProvider, String> {
    map_error(providers::delete_provider_api_key(conn, store, provider_id))
}

pub(crate) fn delete_provider_with_store_in_conn(
    conn: &Connection,
    store: &dyn CredentialStore,
    provider_id: &str,
) -> Result<(), String> {
    map_error(providers::delete_inference_provider_with_store(
        conn, store, provider_id,
    ))
}

pub(crate) fn list_profiles_in_conn(
    conn: &Connection,
) -> Result<Vec<EmbeddingProfileView>, String> {
    map_error(profiles::list_embedding_profiles(conn))
}

pub(crate) fn create_profile_with_probe(
    conn: &mut Connection,
    input: &CreateEmbeddingProfileInput,
    probe_dimension: impl FnOnce(&profiles::ProfileProbeContext<'_>) -> Result<i64, String>,
) -> Result<EmbeddingProfileView, String> {
    map_error(profiles::create_embedding_profile(
        conn,
        input,
        probe_dimension,
    ))
}

pub(crate) fn create_profile_in_conn(
    conn: &mut Connection,
    registry: &EmbeddingEngineRegistry,
    input: &CreateEmbeddingProfileInput,
) -> Result<EmbeddingProfileView, String> {
    let requested_provider_id = input
        .provider_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(BUILTIN_LOCAL_ONNX_ID)
        .to_string();
    let provider = map_error(providers::get_inference_provider(
        conn,
        &requested_provider_id,
    ))?;
    if let Some(provider) = provider.as_ref()
        && provider.kind == "openai_compatible"
    {
        map_error(ensure_cloud_consent_and_enabled(conn))?;
        let store = require_credential_store(registry)?;
        map_error(ensure_provider_credential(provider, store.as_ref()))?;
    }
    create_profile_with_probe(conn, input, |ctx| {
        if ctx.provider_kind == "local_onnx" {
            registry.probe_dimension(ctx.model)
        } else if ctx.provider_kind == "openai_compatible" {
            let provider = provider.as_ref().ok_or_else(|| {
                format!("VALIDATION_FAILED: 参数不合法：推理配置不存在：{}", ctx.provider_id)
            })?;
            registry.probe_cloud_dimension(provider, ctx.model)
        } else {
            Err(format!(
                "VALIDATION_FAILED: 参数不合法：不支持的嵌入提供方类型：{}",
                ctx.provider_kind
            ))
        }
    })
}

pub(crate) fn update_profile_in_conn(
    conn: &mut Connection,
    input: &UpdateEmbeddingProfileInput,
) -> Result<EmbeddingProfileView, String> {
    map_error(profiles::update_embedding_profile(conn, input))
}

pub(crate) fn delete_profile_in_conn(
    conn: &mut Connection,
    profile_id: &str,
) -> Result<(), String> {
    map_error(profiles::delete_embedding_profile(conn, profile_id))
}

pub(crate) fn set_active_profile_in_conn(
    conn: &mut Connection,
    profile_id: &str,
) -> Result<EmbeddingProfileView, String> {
    map_error(profiles::set_active_embedding_profile(conn, profile_id))
}

pub(crate) fn set_cloud_profile_in_conn(
    conn: &mut Connection,
    profile_id: Option<&str>,
) -> Result<RetrievalStatusView, String> {
    map_error(profiles::set_cloud_embedding_profile(conn, profile_id))
}

pub(crate) fn preview_cloud_scope_in_conn(
    conn: &Connection,
    profile_id: Option<&str>,
) -> Result<CloudScopePreview, String> {
    map_error(profiles::preview_cloud_scope(conn, profile_id))
}

pub(crate) fn index_status_in_conn(
    conn: &Connection,
    profile_id: Option<&str>,
) -> Result<IndexStatusSnapshot, String> {
    map_error(profiles::get_index_status(conn, profile_id))
}

pub(crate) fn start_build_in_service(
    service: &IndexService,
    profile_id: &str,
    mode: &str,
    activate_on_success: bool,
    full_scan: bool,
) -> Result<IndexBuildStartResult, String> {
    map_error(service.start_index_build_with_activation(
        profile_id,
        mode,
        activate_on_success,
        full_scan,
    ))
}

pub(crate) fn cancel_build_in_service(
    service: &IndexService,
    task_id: Option<&str>,
) -> Result<IndexBuildTask, String> {
    map_error(service.cancel_index_build(task_id))
}

pub(crate) fn query_index_in_conn(
    conn: &Connection,
    registry: &EmbeddingEngineRegistry,
    query: &str,
    top_k: Option<i64>,
) -> Result<RetrievalResult, String> {
    map_error(retrieval::query_index(conn, registry, query, top_k))
}

pub(crate) fn query_retrieval_in_conn(
    conn: &Connection,
    registry: &EmbeddingEngineRegistry,
    query: &str,
    top_k: Option<i64>,
    routing: Option<&str>,
    filters: Option<&RetrievalFilters>,
) -> Result<RetrievalRouteResult, String> {
    map_error(retrieval::query_retrieval(
        conn, registry, query, top_k, routing, filters,
    ))
}

#[tauri::command]
pub fn get_backend_settings(app: AppHandle) -> Result<BackendSettingsView, String> {
    let conn = connection_from_app(&app)?;
    load_backend_settings_view(&conn)
}

#[tauri::command]
pub fn update_backend_settings(
    app: AppHandle,
    patch: Value,
) -> Result<BackendSettings, String> {
    let mut conn = connection_from_app(&app)?;
    apply_backend_settings_patch(&mut conn, &patch)
}

#[tauri::command]
pub fn grant_cloud_consent(app: AppHandle) -> Result<BackendSettings, String> {
    let mut conn = connection_from_app(&app)?;
    grant_cloud_consent_in_conn(&mut conn)
}

#[tauri::command]
pub fn revoke_cloud_consent(app: AppHandle) -> Result<BackendSettings, String> {
    let mut conn = connection_from_app(&app)?;
    revoke_cloud_consent_in_conn(&mut conn)
}

#[tauri::command]
pub fn list_inference_providers(app: AppHandle) -> Result<Vec<InferenceProvider>, String> {
    let conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    let store = require_credential_store(service.registry())?;
    list_providers_with_store_in_conn(&conn, store.as_ref())
}

#[tauri::command]
pub fn upsert_inference_provider(
    app: AppHandle,
    id: Option<String>,
    kind: String,
    label: String,
    base_url: String,
    model: String,
    api_key_ref: Option<String>,
    timeout_ms: Option<i64>,
    capabilities: Option<Value>,
) -> Result<InferenceProvider, String> {
    let conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    let store = require_credential_store(service.registry())?;
    let input = UpsertInferenceProviderInput {
        id,
        kind,
        label,
        base_url,
        model,
        api_key_ref,
        timeout_ms,
        capabilities,
    };
    upsert_provider_with_store_in_conn(&conn, store.as_ref(), &input)
}

#[tauri::command]
pub fn set_provider_api_key(
    app: AppHandle,
    provider_id: String,
    api_key: String,
) -> Result<InferenceProvider, String> {
    let conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    let store = require_credential_store(service.registry())?;
    set_provider_api_key_in_conn(&conn, store.as_ref(), &provider_id, &api_key)
}

#[tauri::command]
pub fn delete_provider_api_key(app: AppHandle, provider_id: String) -> Result<InferenceProvider, String> {
    let conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    let store = require_credential_store(service.registry())?;
    delete_provider_api_key_in_conn(&conn, store.as_ref(), &provider_id)
}

#[tauri::command]
pub fn delete_inference_provider(app: AppHandle, provider_id: String) -> Result<(), String> {
    let conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    let store = require_credential_store(service.registry())?;
    delete_provider_with_store_in_conn(&conn, store.as_ref(), &provider_id)
}

#[tauri::command]
pub fn list_embedding_profiles(app: AppHandle) -> Result<Vec<EmbeddingProfileView>, String> {
    let conn = connection_from_app(&app)?;
    list_profiles_in_conn(&conn)
}

#[tauri::command]
pub fn create_embedding_profile(
    app: AppHandle,
    label: String,
    provider_id: Option<String>,
    model: Option<String>,
    normalize: Option<bool>,
    chunk_size: Option<i64>,
    chunk_overlap: Option<i64>,
    allowed_course_ids: Option<Vec<String>>,
    allowed_tag_ids: Option<Vec<String>>,
) -> Result<EmbeddingProfileView, String> {
    let mut conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    let input = CreateEmbeddingProfileInput {
        label,
        provider_id,
        model,
        normalize,
        chunk_size,
        chunk_overlap,
        allowed_course_ids,
        allowed_tag_ids,
    };
    create_profile_in_conn(&mut conn, service.registry(), &input)
}

#[tauri::command]
pub fn update_embedding_profile(
    app: AppHandle,
    profile_id: String,
    label: Option<String>,
    chunk_size: Option<i64>,
    chunk_overlap: Option<i64>,
    allowed_course_ids: Option<Vec<String>>,
    allowed_tag_ids: Option<Vec<String>>,
) -> Result<EmbeddingProfileView, String> {
    let mut conn = connection_from_app(&app)?;
    let input = UpdateEmbeddingProfileInput {
        profile_id,
        label,
        chunk_size,
        chunk_overlap,
        allowed_course_ids,
        allowed_tag_ids,
    };
    update_profile_in_conn(&mut conn, &input)
}

#[tauri::command]
pub fn delete_embedding_profile(app: AppHandle, profile_id: String) -> Result<(), String> {
    let mut conn = connection_from_app(&app)?;
    delete_profile_in_conn(&mut conn, &profile_id)
}

#[tauri::command]
pub fn set_active_embedding_profile(
    app: AppHandle,
    profile_id: String,
) -> Result<EmbeddingProfileView, String> {
    let mut conn = connection_from_app(&app)?;
    set_active_profile_in_conn(&mut conn, &profile_id)
}

#[tauri::command]
pub fn set_cloud_embedding_profile(
    app: AppHandle,
    profile_id: Option<String>,
) -> Result<RetrievalStatusView, String> {
    let mut conn = connection_from_app(&app)?;
    set_cloud_profile_in_conn(&mut conn, profile_id.as_deref())
}

#[tauri::command]
pub fn preview_cloud_scope(
    app: AppHandle,
    profile_id: Option<String>,
) -> Result<CloudScopePreview, String> {
    let conn = connection_from_app(&app)?;
    preview_cloud_scope_in_conn(&conn, profile_id.as_deref())
}

#[tauri::command]
pub fn start_index_build(
    app: AppHandle,
    profile_id: String,
    mode: String,
    activate_on_success: Option<bool>,
    full_scan: Option<bool>,
) -> Result<IndexBuildStartResult, String> {
    let service = service_from_app(&app)?;
    start_build_in_service(
        &service,
        &profile_id,
        &mode,
        activate_on_success.unwrap_or(true),
        full_scan.unwrap_or(false),
    )
}

#[tauri::command]
pub fn cancel_index_build(
    app: AppHandle,
    task_id: Option<String>,
) -> Result<IndexBuildTask, String> {
    let service = service_from_app(&app)?;
    cancel_build_in_service(&service, task_id.as_deref())
}

#[tauri::command]
pub fn get_index_status(
    app: AppHandle,
    profile_id: Option<String>,
) -> Result<IndexStatusSnapshot, String> {
    let conn = connection_from_app(&app)?;
    index_status_in_conn(&conn, profile_id.as_deref())
}

#[tauri::command]
pub fn query_index(
    app: AppHandle,
    query: String,
    top_k: Option<i64>,
) -> Result<RetrievalResult, String> {
    let conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    query_index_in_conn(&conn, service.registry(), &query, top_k)
}

#[tauri::command]
pub fn query_retrieval(
    app: AppHandle,
    query: String,
    top_k: Option<i64>,
    routing: Option<String>,
    filters: Option<RetrievalFilters>,
) -> Result<RetrievalRouteResult, String> {
    let conn = connection_from_app(&app)?;
    let service = service_from_app(&app)?;
    query_retrieval_in_conn(
        &conn,
        service.registry(),
        &query,
        top_k,
        routing.as_deref(),
        filters.as_ref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rag::{
        CreateEmbeddingProfileInput, UpdateEmbeddingProfileInput, UpsertInferenceProviderInput,
    };
    use crate::rag::embedding::{EmbeddingEngineRegistry, MockEmbeddingEngine, SharedEmbeddingEngine};
    use crate::rag::indexer::{DbOpener, IndexService, NoopEventSink};
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use uuid::Uuid;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("kgn-rag-command-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).expect("创建临时目录失败");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn open_memory_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        settings::ensure_defaults(&conn).expect("补齐默认设置失败");
        conn
    }

    fn open_file_conn(path: &Path) -> Connection {
        let conn = crate::db::open_connection(path).expect("打开测试数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        settings::ensure_defaults(&conn).expect("补齐默认设置失败");
        conn
    }

    fn seed_sample(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '课程简介', '2026-01-01T00:00:01Z', '2026-01-01T00:00:01Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性表', '线性表定义', '2026-01-01T00:00:02Z', '2026-01-01T00:00:02Z');
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记', '链表正文', '2026-01-01T00:00:03Z', '2026-01-01T00:00:03Z');
            ",
        )
        .expect("写入测试数据失败");
    }

    fn create_profile_via_command(
        conn: &mut Connection,
        label: &str,
        model: &str,
        dim: i64,
    ) -> EmbeddingProfileView {
        create_profile_with_probe(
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
    }

    #[test]
    fn error_formatting_and_settings_view_work_without_app_handle() {
        assert_eq!(
            format_rag_error("INDEX_NOT_READY: 缺少索引".to_string()),
            "INDEX_NOT_READY: 缺少索引"
        );
        assert_eq!(
            format_rag_error("读取设置失败：database is locked".to_string()),
            "INTERNAL_ERROR: 读取设置失败：database is locked"
        );
        assert_eq!(format_rag_error("   ".to_string()), "INTERNAL_ERROR: 未知错误");

        let mut conn = open_memory_conn();
        let view = load_backend_settings_view(&conn).expect("读取设置视图失败");
        assert_eq!(view.settings, BackendSettings::default());
        assert_eq!(view.index_status.status, "absent");
        assert!(view.index_status.profile_id.is_none());
        assert!(!view.index_status.is_queryable);

        let serialized = serde_json::to_value(&view).expect("序列化设置视图失败");
        assert!(serialized.get("embedding").is_some());
        assert!(serialized.get("index_status").is_some());

        let updated = apply_backend_settings_patch(
            &mut conn,
            &json!({
                "embedding": { "auto_update": false },
                "index": { "batch_size": 8 }
            }),
        )
        .expect("更新设置失败");
        assert!(!updated.embedding.auto_update);
        assert_eq!(updated.index.batch_size, 8);

        let consent_error = apply_backend_settings_patch(
            &mut conn,
            &json!({ "embedding": { "mode": "cloud" } }),
        )
        .expect_err("切换到云端应要求同意");
        assert!(
            consent_error.starts_with("CONSENT_REQUIRED:"),
            "{consent_error}"
        );

        let validation_error = apply_backend_settings_patch(
            &mut conn,
            &json!({ "index": { "batch_size": 0 } }),
        )
        .expect_err("非法批量大小应校验失败");
        assert!(
            validation_error.starts_with("VALIDATION_FAILED:"),
            "{validation_error}"
        );
    }

    #[test]
    fn provider_and_profile_command_helpers_work_without_app_handle() {
        let mut conn = open_memory_conn();
        seed_sample(&conn);

        assert_eq!(list_providers_in_conn(&conn).unwrap().len(), 1);
        let created_provider = upsert_provider_in_conn(
            &conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "openai_compatible".to_string(),
                label: "测试推理服务".to_string(),
                base_url: "http://localhost:11434/v1".to_string(),
                model: "qwen-test".to_string(),
                api_key_ref: Some("test-key-ref".to_string()),
                timeout_ms: Some(5000),
                capabilities: None,
            },
        )
        .expect("创建推理配置失败");
        assert_eq!(list_providers_in_conn(&conn).unwrap().len(), 2);
        delete_provider_in_conn(&conn, &created_provider.id).expect("删除推理配置失败");
        assert_eq!(list_providers_in_conn(&conn).unwrap().len(), 1);

        let created = create_profile_via_command(&mut conn, "默认索引", "mock-local", 512);
        assert_eq!(created.status, "absent");
        assert!(!created.is_active);
        assert_eq!(list_profiles_in_conn(&conn).unwrap().len(), 1);

        let snapshot = index_status_in_conn(&conn, Some(&created.profile.id)).unwrap();
        assert_eq!(snapshot.status, "absent");
        assert!(!snapshot.is_queryable);

        let not_ready = set_active_profile_in_conn(&mut conn, &created.profile.id)
            .expect_err("未就绪配置不能设为当前");
        assert!(not_ready.starts_with("INDEX_NOT_READY:"), "{not_ready}");

        conn.execute(
            "UPDATE rag_index_status
             SET status = 'ready', active_generation = 1, chunk_count = 1
             WHERE profile_id = ?1",
            [&created.profile.id],
        )
        .expect("模拟就绪状态失败");
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, course_id, chunk_index,
                 heading, content, content_hash, embedding, token_count, updated_at)
             VALUES ('chunk-1', ?1, 1, 'course', 'c1', 'c1', 0,
                     '', '课程简介', 'hash-1', ?2, 0, '2026-01-01T00:00:00Z')",
            rusqlite::params![&created.profile.id, vec![0u8; 4]],
        )
        .expect("写入占位索引块失败");

        let active =
            set_active_profile_in_conn(&mut conn, &created.profile.id).expect("设为当前失败");
        assert!(active.is_active);
        assert!(active.is_queryable);

        let in_use = delete_profile_in_conn(&mut conn, &created.profile.id)
            .expect_err("生效配置不能删除");
        assert!(in_use.starts_with("INDEX_PROFILE_IN_USE:"), "{in_use}");

        let renamed = update_profile_in_conn(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: created.profile.id.clone(),
                label: Some("改名配置".to_string()),
                chunk_size: None,
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect("更新配置失败");
        assert_eq!(renamed.profile.label, "改名配置");

        let second = create_profile_via_command(&mut conn, "临时配置", "mock-local", 512);
        delete_profile_in_conn(&mut conn, &second.profile.id).expect("删除非生效配置失败");
        assert_eq!(list_profiles_in_conn(&conn).unwrap().len(), 1);

        let missing = index_status_in_conn(&conn, Some("missing-profile"))
            .expect_err("不存在的配置应报错");
        assert!(missing.starts_with("INDEX_NOT_READY:"), "{missing}");
    }

    #[test]
    fn provider_credentials_lifecycle_redaction_and_rollback() {
        use crate::rag::credentials::{MemoryCredentialStore, MemoryFault, default_api_key_ref};

        let conn = open_memory_conn();
        seed_sample(&conn);
        let store = MemoryCredentialStore::new();
        let key_ref = "credential:command-demo";
        let secret = "sk-command-secret-redaction-9421";
        let input = UpsertInferenceProviderInput {
            id: None,
            kind: "openai_compatible".to_string(),
            label: "命令层云端配置".to_string(),
            base_url: "https://cloud.example.test/v1".to_string(),
            model: "cloud-model".to_string(),
            api_key_ref: Some(key_ref.to_string()),
            timeout_ms: Some(5000),
            capabilities: None,
        };
        let created = upsert_provider_with_store_in_conn(&conn, &store, &input)
            .expect("创建带凭据引用的推理配置失败");
        assert!(!created.has_api_key, "未写入密钥前应标记为 false");
        let listed = list_providers_with_store_in_conn(&conn, &store).expect("读取推理配置失败");
        assert!(
            listed
                .iter()
                .find(|item| item.id == created.id)
                .map(|item| !item.has_api_key)
                .unwrap_or(false)
        );

        let updated = set_provider_api_key_in_conn(&conn, &store, &created.id, secret)
            .expect("设置 API Key 失败");
        assert!(updated.has_api_key);
        assert_eq!(updated.api_key_ref.as_deref(), Some(key_ref));
        assert_eq!(store.secret_for(key_ref).as_deref(), Some(secret));
        let stored_ref: Option<String> = conn
            .query_row(
                "SELECT api_key_ref FROM inference_providers WHERE id = ?1",
                [&created.id],
                |row| row.get(0),
            )
            .expect("读取 api_key_ref 失败");
        assert_eq!(stored_ref.as_deref(), Some(key_ref));
        let row_dump: String = conn
            .query_row(
                "SELECT id || '|' || kind || '|' || label || '|' || base_url || '|' || model
                        || '|' || COALESCE(api_key_ref, '') || '|' || capabilities
                 FROM inference_providers WHERE id = ?1",
                [&created.id],
                |row| row.get(0),
            )
            .expect("读取推理配置行失败");
        assert!(!row_dump.contains(secret), "数据库行不得包含明文密钥");
        let listed_json = serde_json::to_string(
            &list_providers_with_store_in_conn(&conn, &store).expect("读取推理配置失败"),
        )
        .expect("序列化推理配置失败");
        assert!(!listed_json.contains(secret), "列表返回不得包含明文密钥");

        let mut renamed_input = input.clone();
        renamed_input.id = Some(created.id.clone());
        renamed_input.label = "改名云端配置".to_string();
        let renamed = upsert_provider_with_store_in_conn(&conn, &store, &renamed_input)
            .expect("更新推理配置失败");
        assert_eq!(renamed.label, "改名云端配置");
        assert!(renamed.has_api_key, "更新配置后应保留 has_api_key 状态");

        let other_secret = "sk-other-secret-should-not-leak";
        store.inject_fault(MemoryFault::Set);
        let err = set_provider_api_key_in_conn(&conn, &store, &created.id, other_secret)
            .expect_err("凭据写入故障应失败");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");
        assert!(!err.contains(other_secret), "错误信息不得包含明文密钥");
        assert_eq!(
            store.secret_for(key_ref).as_deref(),
            Some(secret),
            "写入失败不得覆盖已有密钥"
        );
        assert!(
            list_providers_with_store_in_conn(&conn, &store)
                .expect("读取推理配置失败")
                .iter()
                .find(|item| item.id == created.id)
                .map(|item| item.has_api_key)
                .unwrap_or(false)
        );

        store.inject_fault(MemoryFault::Delete);
        let err = delete_provider_api_key_in_conn(&conn, &store, &created.id)
            .expect_err("凭据删除故障应失败");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");
        let ref_after_failed_delete: Option<String> = conn
            .query_row(
                "SELECT api_key_ref FROM inference_providers WHERE id = ?1",
                [&created.id],
                |row| row.get(0),
            )
            .expect("读取 api_key_ref 失败");
        assert_eq!(
            ref_after_failed_delete.as_deref(),
            Some(key_ref),
            "凭据删除失败应回滚 api_key_ref 清理"
        );
        assert_eq!(store.secret_for(key_ref).as_deref(), Some(secret));

        let cleared = delete_provider_api_key_in_conn(&conn, &store, &created.id)
            .expect("删除 API Key 失败");
        assert!(!cleared.has_api_key);
        assert!(store.secret_for(key_ref).is_none());
        let ref_after_clear: Option<String> = conn
            .query_row(
                "SELECT api_key_ref FROM inference_providers WHERE id = ?1",
                [&created.id],
                |row| row.get(0),
            )
            .expect("读取 api_key_ref 失败");
        assert!(ref_after_clear.is_none());

        let reset = set_provider_api_key_in_conn(&conn, &store, &created.id, secret)
            .expect("清空后重新设置 API Key 应使用默认引用");
        let default_ref = default_api_key_ref(&created.id);
        assert_eq!(reset.api_key_ref.as_deref(), Some(default_ref.as_str()));
        assert_eq!(store.secret_for(&default_ref).as_deref(), Some(secret));

        store.inject_fault(MemoryFault::Exists);
        let err = list_providers_with_store_in_conn(&conn, &store)
            .expect_err("凭据状态读取故障应报错");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");
        assert!(!err.contains(secret));

        store.inject_fault(MemoryFault::Delete);
        let err = delete_provider_with_store_in_conn(&conn, &store, &created.id)
            .expect_err("删除推理配置时凭据清理故障应失败");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");
        assert!(
            list_providers_with_store_in_conn(&conn, &store)
                .expect("读取推理配置失败")
                .iter()
                .any(|item| item.id == created.id),
            "凭据清理失败应回滚推理配置删除"
        );
        assert_eq!(store.secret_for(&default_ref).as_deref(), Some(secret));

        delete_provider_with_store_in_conn(&conn, &store, &created.id)
            .expect("删除推理配置及其凭据失败");
        assert!(
            !list_providers_with_store_in_conn(&conn, &store)
                .expect("读取推理配置失败")
                .iter()
                .any(|item| item.id == created.id)
        );
        assert!(store.secret_for(&default_ref).is_none());
    }

    #[test]
    fn index_event_names_and_payload_fields_match_contract() {
        use crate::models::rag::{IndexFinishedEvent, IndexProgressEvent};
        use crate::rag::indexer::{INDEX_FINISHED_EVENT, INDEX_PROGRESS_EVENT};

        assert_eq!(INDEX_PROGRESS_EVENT, "rag://index-progress");
        assert_eq!(INDEX_FINISHED_EVENT, "rag://index-finished");

        let progress = IndexProgressEvent {
            task_id: "task-1".to_string(),
            profile_id: "profile-1".to_string(),
            mode: "full".to_string(),
            phase: "embedding".to_string(),
            processed_chunks: 1,
            total_chunks: 2,
            embedded_chunks: 1,
            percent: 50.0,
            eta_seconds: None,
            message: "正在嵌入索引块".to_string(),
        };
        let progress_json = serde_json::to_value(&progress).expect("序列化进度事件失败");
        for key in [
            "task_id",
            "profile_id",
            "mode",
            "phase",
            "processed_chunks",
            "total_chunks",
            "embedded_chunks",
            "percent",
            "eta_seconds",
            "message",
        ] {
            assert!(progress_json.get(key).is_some(), "缺少进度事件字段 {key}");
        }

        let finished = IndexFinishedEvent {
            task_id: "task-1".to_string(),
            profile_id: "profile-1".to_string(),
            mode: "full".to_string(),
            outcome: "success".to_string(),
            status: "ready".to_string(),
            chunk_count: 2,
            active_profile_id: Some("profile-1".to_string()),
            error_code: None,
            message: "索引构建完成".to_string(),
            finished_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let finished_json = serde_json::to_value(&finished).expect("序列化完成事件失败");
        for key in [
            "task_id",
            "profile_id",
            "mode",
            "outcome",
            "status",
            "chunk_count",
            "active_profile_id",
            "error_code",
            "message",
            "finished_at",
        ] {
            assert!(finished_json.get(key).is_some(), "缺少完成事件字段 {key}");
        }
    }

    #[test]
    fn build_query_and_cancel_helpers_work_without_app_handle() {
        let dir = TempDir::new();
        let db_path = dir.path().join("rag.db");
        {
            let mut conn = open_file_conn(&db_path);
            seed_sample(&conn);
            let profile = create_profile_via_command(&mut conn, "命令层配置", "mock-local", 512);
            assert_eq!(profile.status, "absent");
        }

        let profile_id = {
            let conn = open_file_conn(&db_path);
            list_profiles_in_conn(&conn).unwrap()[0].profile.id.clone()
        };

        let registry = Arc::new(EmbeddingEngineRegistry::with_env_override(
            Some(dir.path().join("missing-model")),
            None,
            None,
        ));
        let conn = open_file_conn(&db_path);
        let profile = list_profiles_in_conn(&conn).unwrap()[0].profile.clone();
        let mock = Arc::new(Mutex::new(MockEmbeddingEngine::new("mock-local", 512)));
        let engine: SharedEmbeddingEngine = Arc::new(Mutex::new(Box::new(MockEngineHandle {
            model_id: "mock-local".to_string(),
            dimension: 512,
            inner: Arc::clone(&mock),
        })));
        registry.register_engine(&profile, engine).expect("注册 Mock 引擎失败");

        let path_for_opener = db_path.clone();
        let opener: DbOpener = Arc::new(move || crate::db::open_connection(&path_for_opener));
        let service = IndexService::with_opener(
            opener,
            Arc::clone(&registry),
            Arc::new(NoopEventSink),
            Duration::from_millis(5),
        )
        .expect("创建索引服务失败");

        let started =
            start_build_in_service(&service, &profile_id, "full", true, false).expect("启动构建失败");
        assert_eq!(started.profile_id, profile_id);
        assert!(service.wait_until_idle(Duration::from_secs(10)));

        let mut conn = open_file_conn(&db_path);
        let status = index_status_in_conn(&conn, None).expect("读取状态失败");
        assert_eq!(status.profile_id.as_deref(), Some(profile_id.as_str()));
        assert_eq!(status.status, "ready");
        assert!(status.is_queryable);

        let result =
            query_index_in_conn(&conn, &registry, "链表正文", Some(5)).expect("查询索引失败");
        assert_eq!(result.profile_id, profile_id);
        assert!(!result.hits.is_empty());
        assert!(result.hits.iter().any(|hit| hit.source_kind == "note"));

        let route = query_retrieval_in_conn(
            &conn,
            &registry,
            "链表正文",
            Some(5),
            Some("local_first"),
            Some(&RetrievalFilters {
                course_ids: vec!["c1".to_string()],
                knowledge_point_ids: Vec::new(),
                tag_ids: Vec::new(),
                note_ids: Vec::new(),
                min_similarity: None,
            }),
        )
        .expect("路由查询失败");
        assert_eq!(route.requested_routing, "local_first");
        assert_eq!(route.effective_routing, "local_first");
        assert_eq!(route.branches.local.status, "ok");
        assert_eq!(route.branches.cloud.status, "skipped");
        assert!(route.degraded);
        assert!(!route.hits.is_empty());
        assert!(route.hits.iter().all(|hit| hit.course_id.as_deref() == Some("c1")));
        assert!(
            route
                .hits
                .iter()
                .all(|hit| hit.sources.iter().any(|source| source.branch == "local")),
            "本地优先命中应带本地分支来源"
        );

        let invalid_routing = query_retrieval_in_conn(
            &conn,
            &registry,
            "链表正文",
            None,
            Some("unknown"),
            None,
        )
        .expect_err("非法路由应返回统一错误");
        assert!(
            invalid_routing.starts_with("VALIDATION_FAILED:"),
            "{invalid_routing}"
        );

        let inactive = create_profile_via_command(&mut conn, "不激活配置", "mock-local", 512);
        let second_start = start_build_in_service(&service, &inactive.profile.id, "full", false, false)
            .expect("启动不激活构建失败");
        assert_eq!(second_start.profile_id, inactive.profile.id);
        assert!(service.wait_until_idle(Duration::from_secs(10)));
        let settings_after = settings::get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings_after.embedding.active_profile_id.as_deref(),
            Some(profile_id.as_str())
        );

        let cancel_error = cancel_build_in_service(&service, None).expect_err("无任务取消应失败");
        assert!(
            cancel_error.starts_with("INDEX_BUILD_FAILED:"),
            "{cancel_error}"
        );

        service.shutdown();
    }

    struct MockEngineHandle {
        model_id: String,
        dimension: usize,
        inner: Arc<Mutex<MockEmbeddingEngine>>,
    }

    impl crate::rag::embedding::EmbeddingEngine for MockEngineHandle {
        fn model_id(&self) -> &str {
            &self.model_id
        }

        fn dimension(&self) -> usize {
            self.dimension
        }

        fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            self.inner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .embed_batch(texts)
        }

        fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, String> {
            self.inner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .embed_query(query)
        }
    }
}
