use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use crate::models::rag::{
    CloudScopePreview, CreateEmbeddingProfileInput, EmbeddingProfile, EmbeddingProfileView,
    IndexBuildTask, IndexStatusSnapshot, RagIndexStatus, RetrievalStatusView,
    UpdateEmbeddingProfileInput,
};
use crate::rag::providers::BUILTIN_LOCAL_ONNX_ID;
use crate::rag::scope;
use crate::rag::settings::{
    MAX_CHUNK_SIZE, MIN_CHUNK_SIZE, get_backend_settings, write_managed_embedding_state,
    write_managed_retrieval_cloud_profile,
};

pub const INDEX_STATUSES: [&str; 7] = [
    "absent",
    "building",
    "ready",
    "stale",
    "incompatible",
    "error",
    "partial",
];

const PROFILE_SELECT: &str = "SELECT p.id, p.provider_id, p.label, p.model, p.dim, p.normalize, p.chunk_size, p.chunk_overlap, p.scope, p.created_at, p.updated_at, s.profile_id, s.status, s.active_generation, s.building_generation, s.chunk_count, s.last_indexed_at, s.last_error, s.updated_at, pr.kind FROM embedding_profiles p JOIN inference_providers pr ON pr.id = p.provider_id LEFT JOIN rag_index_status s ON s.profile_id = p.id";

fn now_string() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn index_not_ready(message: impl AsRef<str>) -> String {
    format!("INDEX_NOT_READY: {}", message.as_ref())
}

fn build_in_progress() -> String {
    "INDEX_BUILD_IN_PROGRESS: 已有索引构建任务进行中，请等待完成或先取消".to_string()
}

fn profile_in_use() -> String {
    "INDEX_PROFILE_IN_USE: 索引配置当前被生效单活索引、云端绑定或构建任务占用，不能执行该操作"
        .to_string()
}

fn is_cloud_kind(kind: &str) -> bool {
    kind == "openai_compatible"
}

fn role_for_kind(kind: &str) -> &'static str {
    if is_cloud_kind(kind) { "cloud" } else { "local" }
}

#[derive(Debug, Clone, Copy)]
pub struct ProfileProbeContext<'a> {
    pub provider_id: &'a str,
    pub provider_kind: &'a str,
    pub model: &'a str,
}

pub(crate) struct ProfileRecord {
    pub(crate) profile: EmbeddingProfile,
    pub(crate) status: RagIndexStatus,
    pub(crate) provider_kind: String,
}

/// 索引状态写入参数（整组覆盖状态行）
#[derive(Debug, Clone)]
pub struct IndexStatusWrite<'a> {
    pub status: &'a str,
    pub active_generation: i64,
    pub building_generation: Option<i64>,
    pub chunk_count: i64,
    pub last_indexed_at: Option<&'a str>,
    pub last_error: Option<&'a str>,
}

fn validate_status_name(status: &str) -> Result<(), String> {
    if INDEX_STATUSES.contains(&status) {
        Ok(())
    } else {
        Err(validation_error(format!("未知索引状态：{status}")))
    }
}

/// 校验状态机迁移；相同状态视为幂等 no-op。
pub fn validate_status_transition(from: &str, to: &str) -> Result<(), String> {
    validate_status_name(from)?;
    validate_status_name(to)?;
    if from == to {
        return Ok(());
    }

    let allowed = match from {
        "absent" => matches!(to, "building" | "incompatible"),
        "building" => matches!(to, "ready" | "stale" | "partial" | "error"),
        "ready" => matches!(to, "building" | "stale" | "incompatible"),
        "stale" => matches!(to, "building" | "ready" | "incompatible"),
        "error" => matches!(to, "building" | "incompatible"),
        "partial" => matches!(to, "building" | "incompatible"),
        "incompatible" => matches!(to, "building"),
        _ => false,
    };

    if allowed {
        Ok(())
    } else {
        Err(validation_error(format!(
            "索引状态不能从 {from} 变更为 {to}"
        )))
    }
}

fn validate_status_write(write: &IndexStatusWrite<'_>) -> Result<(), String> {
    validate_status_name(write.status)?;
    if write.active_generation < 0 {
        return Err(validation_error("active_generation 不能小于 0"));
    }
    if let Some(generation) = write.building_generation {
        if generation <= 0 {
            return Err(validation_error("building_generation 必须为正整数"));
        }
    }
    if write.chunk_count < 0 {
        return Err(validation_error("chunk_count 不能小于 0"));
    }
    if write.status == "building" && write.building_generation.is_none() {
        return Err(validation_error(
            "building 状态必须提供有效的 building_generation",
        ));
    }
    if matches!(write.status, "absent" | "ready" | "incompatible")
        && write.building_generation.is_some()
    {
        return Err(validation_error(format!(
            "状态 {} 不能保留 building_generation",
            write.status
        )));
    }
    Ok(())
}

fn status_from_row(
    row: &Row<'_>,
    offset: usize,
    profile_id: &str,
    fallback_updated_at: &str,
) -> rusqlite::Result<RagIndexStatus> {
    let status_profile_id: Option<String> = row.get(offset)?;
    match status_profile_id {
        Some(_) => Ok(RagIndexStatus {
            profile_id: profile_id.to_string(),
            status: row.get(offset + 1)?,
            active_generation: row.get(offset + 2)?,
            building_generation: row.get(offset + 3)?,
            chunk_count: row.get(offset + 4)?,
            last_indexed_at: row.get(offset + 5)?,
            last_error: row.get(offset + 6)?,
            updated_at: row.get(offset + 7)?,
        }),
        None => Ok(RagIndexStatus {
            profile_id: profile_id.to_string(),
            status: "absent".to_string(),
            active_generation: 0,
            building_generation: None,
            chunk_count: 0,
            last_indexed_at: None,
            last_error: None,
            updated_at: fallback_updated_at.to_string(),
        }),
    }
}

fn profile_record_from_row(row: &Row<'_>) -> rusqlite::Result<ProfileRecord> {
    let id: String = row.get(0)?;
    let updated_at: String = row.get(10)?;
    let profile = EmbeddingProfile {
        id,
        provider_id: row.get(1)?,
        label: row.get(2)?,
        model: row.get(3)?,
        dim: row.get(4)?,
        normalize: row.get::<_, i64>(5)? != 0,
        chunk_size: row.get(6)?,
        chunk_overlap: row.get(7)?,
        scope: row.get(8)?,
        created_at: row.get(9)?,
        updated_at,
    };
    let status = status_from_row(row, 11, &profile.id, &profile.updated_at)?;
    let provider_kind: String = row.get(19)?;
    Ok(ProfileRecord {
        profile,
        status,
        provider_kind,
    })
}

pub(crate) fn load_profile_record(
    conn: &Connection,
    profile_id: &str,
) -> Result<Option<ProfileRecord>, String> {
    let sql = format!("{PROFILE_SELECT} WHERE p.id = ?1");
    conn.query_row(&sql, [profile_id], profile_record_from_row)
        .optional()
        .map_err(|e| format!("读取索引配置失败：{e}"))
}

pub(crate) fn require_profile_record(
    conn: &Connection,
    profile_id: &str,
) -> Result<ProfileRecord, String> {
    load_profile_record(conn, profile_id)?
        .ok_or_else(|| index_not_ready(format!("索引配置不存在：{profile_id}")))
}

pub(crate) fn load_all_profile_records(conn: &Connection) -> Result<Vec<ProfileRecord>, String> {
    let sql = format!("{PROFILE_SELECT} ORDER BY p.created_at ASC, p.id ASC");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("读取索引配置失败：{e}"))?;
    let rows = stmt
        .query_map([], profile_record_from_row)
        .map_err(|e| format!("读取索引配置失败：{e}"))?;
    let mut records = Vec::new();
    for row in rows {
        records.push(row.map_err(|e| format!("读取索引配置失败：{e}"))?);
    }
    Ok(records)
}

pub(crate) fn generation_has_chunks(
    conn: &Connection,
    profile_id: &str,
    generation: i64,
) -> Result<bool, String> {
    if generation <= 0 {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM rag_chunks WHERE profile_id = ?1 AND generation = ?2)",
        params![profile_id, generation],
        |row| row.get::<_, i64>(0),
    )
    .map(|exists| exists != 0)
    .map_err(|e| format!("检查索引块失败：{e}"))
}

pub(crate) fn compute_is_queryable(
    conn: &Connection,
    record: &ProfileRecord,
    active_profile_id: Option<&str>,
) -> Result<bool, String> {
    if is_cloud_kind(&record.provider_kind) {
        if record.status.active_generation <= 0
            || !matches!(record.status.status.as_str(), "ready" | "stale")
        {
            return Ok(false);
        }
        return generation_has_chunks(conn, &record.profile.id, record.status.active_generation);
    }
    if record.provider_kind != "local_onnx" {
        return Ok(false);
    }
    let is_active = active_profile_id == Some(record.profile.id.as_str());
    if !is_active
        || record.status.active_generation <= 0
        || !matches!(
            record.status.status.as_str(),
            "ready" | "stale" | "building"
        )
    {
        return Ok(false);
    }
    generation_has_chunks(conn, &record.profile.id, record.status.active_generation)
}

pub(crate) fn compute_resumable(status: &RagIndexStatus) -> bool {
    matches!(status.status.as_str(), "stale" | "partial" | "error")
        && status.building_generation.is_some()
}

fn build_profile_view(
    conn: &Connection,
    record: ProfileRecord,
    active_profile_id: Option<&str>,
    cloud_profile_id: Option<&str>,
) -> Result<EmbeddingProfileView, String> {
    let is_active = active_profile_id == Some(record.profile.id.as_str());
    let is_cloud_bound =
        is_cloud_kind(&record.provider_kind) && cloud_profile_id == Some(record.profile.id.as_str());
    let is_queryable = compute_is_queryable(conn, &record, active_profile_id)?;
    let resumable = compute_resumable(&record.status);
    let (allowed_course_ids, allowed_tag_ids) = scope::scope_arrays_for_view(&record.profile.scope);
    let role = role_for_kind(&record.provider_kind).to_string();
    Ok(EmbeddingProfileView {
        profile: record.profile,
        status: record.status.status,
        active_generation: record.status.active_generation,
        building_generation: record.status.building_generation,
        chunk_count: record.status.chunk_count,
        last_indexed_at: record.status.last_indexed_at,
        last_error: record.status.last_error,
        status_updated_at: record.status.updated_at,
        is_active,
        is_queryable,
        resumable,
        role,
        is_cloud_bound,
        allowed_course_ids,
        allowed_tag_ids,
    })
}

pub(crate) fn active_profile_id_from_settings(
    conn: &Connection,
) -> Result<Option<String>, String> {
    Ok(get_backend_settings(conn)?
        .embedding
        .active_profile_id
        .filter(|id| !id.trim().is_empty()))
}

fn cloud_profile_id_from_settings(conn: &Connection) -> Result<Option<String>, String> {
    Ok(get_backend_settings(conn)?
        .retrieval
        .cloud_profile_id
        .filter(|id| !id.trim().is_empty()))
}

fn get_profile_view(conn: &Connection, profile_id: &str) -> Result<EmbeddingProfileView, String> {
    let record = require_profile_record(conn, profile_id)?;
    let active_profile_id = active_profile_id_from_settings(conn)?;
    let cloud_profile_id = cloud_profile_id_from_settings(conn)?;
    build_profile_view(
        conn,
        record,
        active_profile_id.as_deref(),
        cloud_profile_id.as_deref(),
    )
}

pub(crate) fn load_running_task(conn: &Connection) -> Result<Option<IndexBuildTask>, String> {
    conn.query_row(
        "SELECT id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                embedded_chunks, last_error, started_at, updated_at, finished_at
         FROM rag_index_builds
         WHERE status = 'running'
         ORDER BY started_at DESC, id DESC
         LIMIT 1",
        [],
        |row| {
            Ok(IndexBuildTask {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                generation: row.get(2)?,
                mode: row.get(3)?,
                status: row.get(4)?,
                processed_chunks: row.get(5)?,
                total_chunks: row.get(6)?,
                embedded_chunks: row.get(7)?,
                last_error: row.get(8)?,
                started_at: row.get(9)?,
                updated_at: row.get(10)?,
                finished_at: row.get(11)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("读取索引构建任务失败：{e}"))
}

pub(crate) fn has_running_build(
    conn: &Connection,
    profile_id: Option<&str>,
) -> Result<bool, String> {
    match profile_id {
        Some(id) => conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rag_index_builds WHERE status = 'running' AND profile_id = ?1)",
                [id],
                |row| row.get::<_, i64>(0),
            )
            .map(|exists| exists != 0)
            .map_err(|e| format!("检查索引构建任务失败：{e}")),
        None => conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rag_index_builds WHERE status = 'running')",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|exists| exists != 0)
            .map_err(|e| format!("检查索引构建任务失败：{e}")),
    }
}

/// 按通道检查是否存在运行中构建：通道由配置所属提供方类型决定。
pub(crate) fn has_running_build_for_channel(
    conn: &Connection,
    cloud: bool,
) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM rag_index_builds b
            JOIN embedding_profiles p ON p.id = b.profile_id
            JOIN inference_providers pr ON pr.id = p.provider_id
            WHERE b.status = 'running'
              AND (
                (?1 = 1 AND pr.kind = 'openai_compatible')
                OR (?1 = 0 AND pr.kind <> 'openai_compatible')
              )
        )",
        [i64::from(cloud)],
        |row| row.get::<_, i64>(0),
    )
    .map(|exists| exists != 0)
    .map_err(|e| format!("检查通道索引构建任务失败：{e}"))
}

fn validate_label(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(validation_error("label 不能为空"));
    }
    Ok(trimmed.to_string())
}

fn validate_chunk_params(chunk_size: i64, chunk_overlap: i64) -> Result<(), String> {
    if !(MIN_CHUNK_SIZE..=MAX_CHUNK_SIZE).contains(&chunk_size) {
        return Err(validation_error(format!(
            "chunk_size 必须在 {MIN_CHUNK_SIZE} 到 {MAX_CHUNK_SIZE} 之间"
        )));
    }
    if chunk_overlap < 0 {
        return Err(validation_error("chunk_overlap 不能小于 0"));
    }
    if chunk_overlap >= chunk_size {
        return Err(validation_error("chunk_overlap 必须小于 chunk_size"));
    }
    Ok(())
}

pub(crate) fn embedding_mode_for_provider(
    conn: &Connection,
    provider_id: &str,
) -> Result<&'static str, String> {
    let kind: Option<String> = conn
        .query_row(
            "SELECT kind FROM inference_providers WHERE id = ?1",
            [provider_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("读取推理配置失败：{e}"))?;
    match kind.as_deref() {
        Some("local_onnx") => Ok("local"),
        Some(_) => Err(validation_error("当前阶段仅支持本地 ONNX 嵌入配置")),
        None => Err(validation_error(format!("推理配置不存在：{provider_id}"))),
    }
}

/// 列出索引配置及状态视图。
pub fn list_embedding_profiles(conn: &Connection) -> Result<Vec<EmbeddingProfileView>, String> {
    let active_profile_id = active_profile_id_from_settings(conn)?;
    let cloud_profile_id = cloud_profile_id_from_settings(conn)?;
    let records = load_all_profile_records(conn)?;
    let mut views = Vec::with_capacity(records.len());
    for record in records {
        views.push(build_profile_view(
            conn,
            record,
            active_profile_id.as_deref(),
            cloud_profile_id.as_deref(),
        )?);
    }
    Ok(views)
}

/// 新建本地 / 云端索引配置：探测维度并写入配置 + `absent` 状态；探测失败不创建配置。
pub fn create_embedding_profile(
    conn: &mut Connection,
    input: &CreateEmbeddingProfileInput,
    probe_dimension: impl FnOnce(&ProfileProbeContext<'_>) -> Result<i64, String>,
) -> Result<EmbeddingProfileView, String> {
    let label = validate_label(&input.label)?;

    let requested_provider_id = match input.provider_id.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(validation_error("providerId 不能为空字符串"));
            }
            trimmed.to_string()
        }
        None => BUILTIN_LOCAL_ONNX_ID.to_string(),
    };

    let provider = conn
        .query_row(
            "SELECT id, kind, model, capabilities FROM inference_providers WHERE id = ?1",
            [&requested_provider_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()
        .map_err(|e| format!("读取推理配置失败：{e}"))?
        .ok_or_else(|| validation_error(format!("推理配置不存在：{requested_provider_id}")))?;

    let provider_is_local = provider.1 == "local_onnx";
    let provider_is_cloud = is_cloud_kind(&provider.1);
    if !provider_is_local && !provider_is_cloud {
        return Err(validation_error(format!(
            "不支持的嵌入提供方类型：{}",
            provider.1
        )));
    }

    let model = match input.model.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(validation_error("model 不能为空"));
            }
            trimmed.to_string()
        }
        None => {
            let default_model = provider.2.trim();
            if default_model.is_empty() {
                return Err(validation_error("提供方未配置默认模型"));
            }
            default_model.to_string()
        }
    };

    let settings = get_backend_settings(conn)?;
    let chunk_size = input.chunk_size.unwrap_or(settings.embedding.chunk_size);
    let chunk_overlap = input
        .chunk_overlap
        .unwrap_or(settings.embedding.chunk_overlap);
    validate_chunk_params(chunk_size, chunk_overlap)?;

    let raw_course_ids = input.allowed_course_ids.as_deref().unwrap_or(&[]);
    let raw_tag_ids = input.allowed_tag_ids.as_deref().unwrap_or(&[]);
    let scope_value = if provider_is_local {
        if !raw_course_ids.is_empty() || !raw_tag_ids.is_empty() {
            return Err(validation_error("本地索引配置范围必须为 all"));
        }
        "all".to_string()
    } else {
        scope::canonical_scope_for_cloud(conn, raw_course_ids, raw_tag_ids)?
    };

    let capabilities: serde_json::Value = serde_json::from_str(&provider.3)
        .map_err(|e| format!("解析推理配置 capabilities 失败：{e}"))?;
    let probe_context = ProfileProbeContext {
        provider_id: &requested_provider_id,
        provider_kind: &provider.1,
        model: &model,
    };
    let dim = probe_dimension(&probe_context)?;
    if dim <= 0 {
        return Err(format!(
            "EMBEDDING_DIM_MISMATCH: 嵌入维度探测结果不合法：{dim}"
        ));
    }
    if let Some(expected) = capabilities.get("embedding_dim").and_then(|v| v.as_i64())
        && expected > 0
        && expected != dim
    {
        return Err(format!(
            "EMBEDDING_DIM_MISMATCH: 嵌入维度不一致，模型探测为 {dim}，提供方能力配置为 {expected}"
        ));
    }

    let profile_id = Uuid::new_v4().to_string();
    let normalize = input.normalize.unwrap_or(true);
    let now = now_string();

    let tx = conn
        .transaction()
        .map_err(|e| format!("创建索引配置失败：{e}"))?;
    tx.execute(
        "INSERT INTO embedding_profiles
            (id, provider_id, label, model, dim, normalize, chunk_size, chunk_overlap, scope, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
        params![
            profile_id,
            requested_provider_id,
            label,
            model,
            dim,
            i64::from(normalize),
            chunk_size,
            chunk_overlap,
            scope_value,
            now
        ],
    )
    .map_err(|e| format!("创建索引配置失败：{e}"))?;
    tx.execute(
        "INSERT INTO rag_index_status
            (profile_id, status, active_generation, building_generation, chunk_count, last_indexed_at, last_error, updated_at)
         VALUES (?1, 'absent', 0, NULL, 0, NULL, NULL, ?2)",
        params![profile_id, now],
    )
    .map_err(|e| format!("初始化索引状态失败：{e}"))?;
    tx.commit().map_err(|e| format!("提交索引配置失败：{e}"))?;

    get_profile_view(conn, &profile_id)
}

/// 编辑索引配置：生效配置 / 绑定中的云端配置改分块参数拒绝；非生效非绑定配置改分块参数置为 `incompatible`；
/// 云端允许编辑范围并触发清理 / `stale`。
pub fn update_embedding_profile(
    conn: &mut Connection,
    input: &UpdateEmbeddingProfileInput,
) -> Result<EmbeddingProfileView, String> {
    let profile_id = input.profile_id.trim();
    if profile_id.is_empty() {
        return Err(index_not_ready("索引配置不存在："));
    }
    let record = require_profile_record(conn, profile_id)?;
    let is_cloud = is_cloud_kind(&record.provider_kind);
    let cloud_profile_id = cloud_profile_id_from_settings(conn)?;
    let is_cloud_bound = is_cloud && cloud_profile_id.as_deref() == Some(profile_id);

    let label_change = match input.label.as_deref() {
        Some(raw) => {
            let validated = validate_label(raw)?;
            if validated != record.profile.label {
                Some(validated)
            } else {
                None
            }
        }
        None => None,
    };

    let chunk_size = input.chunk_size.unwrap_or(record.profile.chunk_size);
    let chunk_overlap = input.chunk_overlap.unwrap_or(record.profile.chunk_overlap);
    let params_changed =
        chunk_size != record.profile.chunk_size || chunk_overlap != record.profile.chunk_overlap;

    if params_changed {
        validate_chunk_params(chunk_size, chunk_overlap)?;
        let active_profile_id = active_profile_id_from_settings(conn)?;
        if active_profile_id.as_deref() == Some(profile_id) {
            return Err(validation_error("当前生效索引请新建配置后切换"));
        }
        if is_cloud_bound {
            return Err(
                "INDEX_PROFILE_IN_USE: 云端绑定中的索引配置不能修改分块参数，请新建配置后切换绑定"
                    .to_string(),
            );
        }
        if record.status.status == "building" || has_running_build(conn, Some(profile_id))? {
            return Err(build_in_progress());
        }
        validate_status_transition(&record.status.status, "incompatible")?;
    }

    let scope_supplied = input.allowed_course_ids.is_some() || input.allowed_tag_ids.is_some();
    let scope_change = if scope_supplied {
        let raw_course_ids = input.allowed_course_ids.as_deref().unwrap_or(&[]);
        let raw_tag_ids = input.allowed_tag_ids.as_deref().unwrap_or(&[]);
        if is_cloud {
            let new_scope = scope::canonical_scope_for_cloud(conn, raw_course_ids, raw_tag_ids)?;
            if new_scope != record.profile.scope {
                if record.status.status == "building"
                    || has_running_build(conn, Some(profile_id))?
                {
                    return Err(build_in_progress());
                }
                Some(new_scope)
            } else {
                None
            }
        } else {
            if !raw_course_ids.is_empty() || !raw_tag_ids.is_empty() {
                return Err(validation_error("本地索引配置范围必须为 all"));
            }
            None
        }
    } else {
        None
    };

    if label_change.is_none() && !params_changed && scope_change.is_none() {
        return get_profile_view(conn, profile_id);
    }

    let tx = conn
        .transaction()
        .map_err(|e| format!("更新索引配置失败：{e}"))?;
    let now = now_string();
    let final_label = label_change
        .as_deref()
        .unwrap_or(record.profile.label.as_str());
    let final_scope = scope_change
        .as_deref()
        .unwrap_or(record.profile.scope.as_str());
    tx.execute(
        "UPDATE embedding_profiles
         SET label = ?1, chunk_size = ?2, chunk_overlap = ?3, scope = ?4, updated_at = ?5
         WHERE id = ?6",
        params![
            final_label,
            chunk_size,
            chunk_overlap,
            final_scope,
            now,
            profile_id
        ],
    )
    .map_err(|e| format!("更新索引配置失败：{e}"))?;

    if scope_change.is_some() {
        let settings = get_backend_settings(&tx)?;
        scope::cleanup_cloud_chunks_for_profile(
            &tx,
            profile_id,
            final_scope,
            &settings.privacy,
        )?;
    }

    if params_changed {
        let refreshed = require_profile_record(&tx, profile_id)?;
        let write = IndexStatusWrite {
            status: "incompatible",
            active_generation: refreshed.status.active_generation,
            building_generation: None,
            chunk_count: refreshed.status.chunk_count,
            last_indexed_at: refreshed.status.last_indexed_at.as_deref(),
            last_error: refreshed.status.last_error.as_deref(),
        };
        set_index_status(&tx, profile_id, &write)?;
    }

    tx.commit().map_err(|e| format!("提交索引配置失败：{e}"))?;
    get_profile_view(conn, profile_id)
}

/// 删除非生效、非构建中的索引配置，并级联清理状态 / 块 / 构建记录 / 脏源。
pub fn delete_embedding_profile(conn: &mut Connection, profile_id: &str) -> Result<(), String> {
    let profile_id = profile_id.trim();
    if profile_id.is_empty() {
        return Err(index_not_ready("索引配置不存在："));
    }
    let record = require_profile_record(conn, profile_id)?;
    let active_profile_id = active_profile_id_from_settings(conn)?;
    let cloud_profile_id = cloud_profile_id_from_settings(conn)?;
    if active_profile_id.as_deref() == Some(profile_id)
        || cloud_profile_id.as_deref() == Some(profile_id)
        || record.status.status == "building"
        || has_running_build(conn, Some(profile_id))?
    {
        return Err(profile_in_use());
    }

    let tx = conn
        .transaction()
        .map_err(|e| format!("删除索引配置失败：{e}"))?;
    let deleted = tx
        .execute("DELETE FROM embedding_profiles WHERE id = ?1", [profile_id])
        .map_err(|e| format!("删除索引配置失败：{e}"))?;
    if deleted == 0 {
        return Err(index_not_ready(format!("索引配置不存在：{profile_id}")));
    }
    tx.commit()
        .map_err(|e| format!("提交删除索引配置失败：{e}"))?;
    Ok(())
}

/// 设为当前生效配置：仅 `ready` / `stale` 且有可用代次；构建任务运行中拒绝。
pub fn set_active_embedding_profile(
    conn: &mut Connection,
    profile_id: &str,
) -> Result<EmbeddingProfileView, String> {
    let profile_id = profile_id.trim();
    if profile_id.is_empty() {
        return Err(index_not_ready("索引配置不存在："));
    }
    if has_running_build_for_channel(conn, false)? {
        return Err(build_in_progress());
    }
    let record = require_profile_record(conn, profile_id)?;
    if is_cloud_kind(&record.provider_kind) {
        return Err(validation_error("云端索引配置不能设为当前生效配置"));
    }

    match record.status.status.as_str() {
        "building" => return Err(build_in_progress()),
        "incompatible" => {
            return Err(
                "INDEX_INCOMPATIBLE: 索引配置与当前模型或分块参数不兼容，请先全量重建".to_string(),
            );
        }
        "ready" | "stale" => {
            if record.status.active_generation <= 0 {
                return Err(index_not_ready("索引配置缺少可用的索引代次，无法设为当前"));
            }
        }
        _ => {
            return Err(index_not_ready(format!(
                "索引配置当前状态为 {}，尚未就绪，无法设为当前",
                record.status.status
            )));
        }
    }

    let mode = embedding_mode_for_provider(conn, &record.profile.provider_id)?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("切换生效索引配置失败：{e}"))?;
    write_managed_embedding_state(&tx, Some(profile_id), mode)?;
    tx.commit()
        .map_err(|e| format!("提交切换生效索引配置失败：{e}"))?;

    get_profile_view(conn, profile_id)
}

fn activate_profile_if_none_impl(conn: &Connection, profile_id: &str) -> Result<bool, String> {
    let profile_id = profile_id.trim();
    if profile_id.is_empty() {
        return Err(index_not_ready("索引配置不存在："));
    }
    if active_profile_id_from_settings(conn)?.is_some() {
        return Ok(false);
    }
    let record = require_profile_record(conn, profile_id)?;
    if is_cloud_kind(&record.provider_kind) {
        return Ok(false);
    }
    if !matches!(record.status.status.as_str(), "ready" | "stale")
        || record.status.active_generation <= 0
    {
        return Err(index_not_ready(
            "索引配置尚未完成首次构建，无法自动设为当前",
        ));
    }
    let mode = embedding_mode_for_provider(conn, &record.profile.provider_id)?;
    write_managed_embedding_state(conn, Some(profile_id), mode)?;
    Ok(true)
}

/// 绑定 / 解绑云端索引配置；绑定仅允许 `ready` / `stale` 且存在有块的活跃代次。
pub fn set_cloud_embedding_profile(
    conn: &mut Connection,
    profile_id: Option<&str>,
) -> Result<RetrievalStatusView, String> {
    match profile_id {
        None => {
            let current = cloud_profile_id_from_settings(conn)?;
            if let Some(bound_id) = current.as_deref() {
                if let Some(record) = load_profile_record(conn, bound_id)? {
                    if record.status.status == "building"
                        || has_running_build(conn, Some(bound_id))?
                    {
                        return Err(build_in_progress());
                    }
                }
            }
            let tx = conn
                .transaction()
                .map_err(|e| format!("解绑云端索引配置失败：{e}"))?;
            write_managed_retrieval_cloud_profile(&tx, None)?;
            tx.commit()
                .map_err(|e| format!("提交解绑云端索引配置失败：{e}"))?;
        }
        Some(raw) => {
            let profile_id = raw.trim();
            if profile_id.is_empty() {
                return Err(validation_error("profileId 不能为空字符串"));
            }
            let record = require_profile_record(conn, profile_id)?;
            if !is_cloud_kind(&record.provider_kind) {
                return Err(validation_error("只能绑定云端索引配置"));
            }
            if record.status.status == "building" || has_running_build(conn, Some(profile_id))?
            {
                return Err(build_in_progress());
            }
            match record.status.status.as_str() {
                "incompatible" => {
                    return Err(
                        "INDEX_INCOMPATIBLE: 索引配置与当前模型或分块参数不兼容，请先全量重建"
                            .to_string(),
                    );
                }
                "ready" | "stale" => {
                    if record.status.active_generation <= 0
                        || !generation_has_chunks(
                            conn,
                            profile_id,
                            record.status.active_generation,
                        )?
                    {
                        return Err(index_not_ready(
                            "云端索引配置缺少可用的索引代次或块，无法绑定",
                        ));
                    }
                }
                _ => {
                    return Err(index_not_ready(format!(
                        "云端索引配置当前状态为 {}，尚未就绪，无法绑定",
                        record.status.status
                    )));
                }
            }
            if active_profile_id_from_settings(conn)?.as_deref() == Some(profile_id) {
                return Err(validation_error("云端索引配置不能与本地生效配置相同"));
            }
            let tx = conn
                .transaction()
                .map_err(|e| format!("绑定云端索引配置失败：{e}"))?;
            write_managed_retrieval_cloud_profile(&tx, Some(profile_id))?;
            tx.commit()
                .map_err(|e| format!("提交绑定云端索引配置失败：{e}"))?;
        }
    }
    get_retrieval_status(conn)
}

/// 首个成功构建且当前无生效配置时自动设为生效配置；返回是否发生切换。
pub fn activate_profile_if_none(conn: &mut Connection, profile_id: &str) -> Result<bool, String> {
    let tx = conn
        .transaction()
        .map_err(|e| format!("自动启用索引配置失败：{e}"))?;
    let activated = activate_profile_if_none_impl(&tx, profile_id)?;
    tx.commit()
        .map_err(|e| format!("提交自动启用索引配置失败：{e}"))?;
    Ok(activated)
}

/// 供构建成功事务内部调用（不自行开启事务）。
#[allow(dead_code)]
pub(crate) fn activate_profile_if_none_in_tx(
    conn: &Connection,
    profile_id: &str,
) -> Result<bool, String> {
    activate_profile_if_none_impl(conn, profile_id)
}

/// 状态机写入入口：校验状态名、迁移合法性、代次范围与状态字段约束。
pub fn set_index_status(
    conn: &Connection,
    profile_id: &str,
    write: &IndexStatusWrite<'_>,
) -> Result<RagIndexStatus, String> {
    let profile_id = profile_id.trim();
    if profile_id.is_empty() {
        return Err(index_not_ready("索引配置不存在："));
    }
    validate_status_write(write)?;

    let current_status: Option<String> = conn
        .query_row(
            "SELECT s.status FROM rag_index_status s
             JOIN embedding_profiles p ON p.id = s.profile_id
             WHERE s.profile_id = ?1",
            [profile_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("读取索引状态失败：{e}"))?;
    let current_status =
        current_status.ok_or_else(|| index_not_ready(format!("索引配置不存在：{profile_id}")))?;
    validate_status_transition(&current_status, write.status)?;

    let now = now_string();
    let updated = conn
        .execute(
            "UPDATE rag_index_status
             SET status = ?1, active_generation = ?2, building_generation = ?3,
                 chunk_count = ?4, last_indexed_at = ?5, last_error = ?6, updated_at = ?7
             WHERE profile_id = ?8",
            params![
                write.status,
                write.active_generation,
                write.building_generation,
                write.chunk_count,
                write.last_indexed_at,
                write.last_error,
                now,
                profile_id
            ],
        )
        .map_err(|e| format!("更新索引状态失败：{e}"))?;
    if updated == 0 {
        return Err(index_not_ready(format!("索引配置不存在：{profile_id}")));
    }

    Ok(RagIndexStatus {
        profile_id: profile_id.to_string(),
        status: write.status.to_string(),
        active_generation: write.active_generation,
        building_generation: write.building_generation,
        chunk_count: write.chunk_count,
        last_indexed_at: write.last_indexed_at.map(str::to_string),
        last_error: write.last_error.map(str::to_string),
        updated_at: now,
    })
}

fn snapshot_from_record(
    conn: &Connection,
    record: &ProfileRecord,
    active_profile_id: Option<&str>,
    active_task: Option<IndexBuildTask>,
) -> Result<IndexStatusSnapshot, String> {
    let is_queryable = compute_is_queryable(conn, record, active_profile_id)?;
    Ok(IndexStatusSnapshot {
        profile_id: Some(record.profile.id.clone()),
        status: record.status.status.clone(),
        is_queryable,
        active_generation: record.status.active_generation,
        building_generation: record.status.building_generation,
        resumable: compute_resumable(&record.status),
        chunk_count: record.status.chunk_count,
        last_indexed_at: record.status.last_indexed_at.clone(),
        last_error: record.status.last_error.clone(),
        updated_at: record.status.updated_at.clone(),
        active_task,
    })
}

/// 返回指定配置或生效配置 / 当前任务的索引状态快照。
pub fn get_index_status(
    conn: &Connection,
    profile_id: Option<&str>,
) -> Result<IndexStatusSnapshot, String> {
    let active_profile_id = active_profile_id_from_settings(conn)?;
    let active_task = load_running_task(conn)?;

    let target_profile_id = match profile_id {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(index_not_ready("索引配置不存在："));
            }
            Some(trimmed.to_string())
        }
        None => match active_profile_id.clone() {
            Some(active) => Some(active),
            None => active_task.as_ref().map(|task| task.profile_id.clone()),
        },
    };

    let Some(target_id) = target_profile_id else {
        return Ok(IndexStatusSnapshot {
            profile_id: None,
            status: "absent".to_string(),
            is_queryable: false,
            active_generation: 0,
            building_generation: None,
            resumable: false,
            chunk_count: 0,
            last_indexed_at: None,
            last_error: None,
            updated_at: now_string(),
            active_task: None,
        });
    };

    let record = require_profile_record(conn, &target_id)?;
    let task = load_running_task_for_profile(conn, &record.profile.id)?;
    snapshot_from_record(conn, &record, active_profile_id.as_deref(), task)
}

pub(crate) fn load_running_task_for_profile(
    conn: &Connection,
    profile_id: &str,
) -> Result<Option<IndexBuildTask>, String> {
    conn.query_row(
        "SELECT id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                embedded_chunks, last_error, started_at, updated_at, finished_at
         FROM rag_index_builds
         WHERE status = 'running' AND profile_id = ?1
         ORDER BY started_at DESC, id DESC
         LIMIT 1",
        [profile_id],
        |row| {
            Ok(IndexBuildTask {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                generation: row.get(2)?,
                mode: row.get(3)?,
                status: row.get(4)?,
                processed_chunks: row.get(5)?,
                total_chunks: row.get(6)?,
                embedded_chunks: row.get(7)?,
                last_error: row.get(8)?,
                started_at: row.get(9)?,
                updated_at: row.get(10)?,
                finished_at: row.get(11)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("读取索引构建任务失败：{e}"))
}

/// 只读计算云端绑定、可用性与路由降级状态。
pub fn get_retrieval_status(conn: &Connection) -> Result<RetrievalStatusView, String> {
    let settings = get_backend_settings(conn)?;
    let local_profile_id = settings
        .embedding
        .active_profile_id
        .clone()
        .filter(|id| !id.trim().is_empty());
    let cloud_profile_id = settings
        .retrieval
        .cloud_profile_id
        .clone()
        .filter(|id| !id.trim().is_empty());
    let cloud_consent_at = settings.privacy.cloud_consent_at.clone();
    let cloud_consent = cloud_consent_at
        .as_deref()
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false);
    let cloud_enabled = settings.chat.cloud_enabled;
    let cloud_bound = cloud_profile_id.is_some();
    let mut cloud_queryable = false;
    let mut cloud_status = None;

    if let Some(cloud_id) = cloud_profile_id.as_deref() {
        if let Some(record) = load_profile_record(conn, cloud_id)?
            && is_cloud_kind(&record.provider_kind)
        {
            cloud_queryable = compute_is_queryable(conn, &record, local_profile_id.as_deref())?;
            let active_task = load_running_task_for_profile(conn, cloud_id)?;
            cloud_status = Some(snapshot_from_record(
                conn,
                &record,
                local_profile_id.as_deref(),
                active_task,
            )?);
        }
    }

    let degraded_reason = if !cloud_bound {
        Some("not_bound".to_string())
    } else if !cloud_consent {
        Some("consent_required".to_string())
    } else if !cloud_enabled {
        Some("cloud_disabled".to_string())
    } else if !cloud_queryable {
        Some("index_not_ready".to_string())
    } else {
        None
    };
    let routing = settings.retrieval.routing.clone();
    let effective_routing = if routing == "local_first" || degraded_reason.is_some() {
        "local_first".to_string()
    } else {
        routing.clone()
    };

    Ok(RetrievalStatusView {
        routing,
        cloud_profile_id,
        local_profile_id,
        cloud_bound,
        cloud_queryable,
        cloud_status,
        cloud_consent,
        cloud_consent_at,
        cloud_enabled,
        effective_routing,
        degraded_reason,
    })
}

/// 云端范围外发只读预览（不写库、不联网、不嵌入）。
pub fn preview_cloud_scope(
    conn: &Connection,
    profile_id: Option<&str>,
) -> Result<CloudScopePreview, String> {
    scope::preview_cloud_scope(conn, profile_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rag::UpsertInferenceProviderInput;
    use crate::rag::providers::{delete_inference_provider, upsert_inference_provider};
    use crate::rag::settings::{ensure_defaults, get_backend_settings, update_backend_settings};
    use serde_json::json;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("补齐默认设置失败");
        conn
    }

    fn create_input(label: &str) -> CreateEmbeddingProfileInput {
        CreateEmbeddingProfileInput {
            label: label.to_string(),
            provider_id: None,
            model: None,
            normalize: None,
            chunk_size: None,
            chunk_overlap: None,
            allowed_course_ids: None,
            allowed_tag_ids: None,
        }
    }

    fn update_input(profile_id: &str) -> UpdateEmbeddingProfileInput {
        UpdateEmbeddingProfileInput {
            profile_id: profile_id.to_string(),
            label: None,
            chunk_size: None,
            chunk_overlap: None,
            allowed_course_ids: None,
            allowed_tag_ids: None,
        }
    }

    fn create_profile(conn: &mut Connection, label: &str) -> EmbeddingProfileView {
        create_embedding_profile(conn, &create_input(label), |_| Ok(512)).expect("创建索引配置失败")
    }

    fn insert_course(conn: &Connection) {
        conn.execute(
            "INSERT OR IGNORE INTO courses (id, name, description, created_at, updated_at)
             VALUES ('course-1', '测试课程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入课程失败");
    }

    fn insert_chunk(conn: &Connection, profile_id: &str, generation: i64, index: i64) {
        insert_course(conn);
        let id = format!("chunk-{profile_id}-{generation}-{index}");
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id, knowledge_point_id, course_id, chunk_index, heading, content, content_hash, embedding, token_count, updated_at)
             VALUES (?1, ?2, ?3, 'course', 'course-1', NULL, NULL, 'course-1', ?4, '测试课程', '内容', 'hash', x'00', 2, '2026-01-01T00:00:00Z')",
            params![id, profile_id, generation, index],
        )
        .expect("写入索引块失败");
    }

    fn mark_ready(
        conn: &Connection,
        profile_id: &str,
        generation: i64,
        building_generation: Option<i64>,
    ) {
        force_status(
            conn,
            profile_id,
            "ready",
            generation,
            building_generation,
            1,
        );
    }

    fn force_status(
        conn: &Connection,
        profile_id: &str,
        status: &str,
        active_generation: i64,
        building_generation: Option<i64>,
        chunk_count: i64,
    ) {
        conn.execute(
            "UPDATE rag_index_status
             SET status = ?1, active_generation = ?2, building_generation = ?3, chunk_count = ?4,
                 last_indexed_at = '2026-01-02T00:00:00Z', last_error = NULL, updated_at = '2026-01-02T00:00:00Z'
             WHERE profile_id = ?5",
            params![
                status,
                active_generation,
                building_generation,
                chunk_count,
                profile_id
            ],
        )
        .expect("强制写入状态失败");
    }

    fn insert_running_build(conn: &Connection, profile_id: &str, generation: i64) -> String {
        let task_id = format!("task-{profile_id}-{generation}");
        conn.execute(
            "INSERT INTO rag_index_builds
                (id, profile_id, generation, mode, status, processed_chunks, total_chunks, embedded_chunks, last_error, started_at, updated_at, finished_at)
             VALUES (?1, ?2, ?3, 'full', 'running', 3, 10, 2, NULL, '2026-01-03T00:00:00Z', '2026-01-03T00:00:01Z', NULL)",
            params![task_id, profile_id, generation],
        )
        .expect("写入运行任务失败");
        task_id
    }

    #[test]
    fn create_uses_defaults_probes_dim_and_initializes_absent_status() {
        let mut conn = setup();
        let created = create_profile(&mut conn, "  本地默认  ");
        assert_eq!(created.profile.label, "本地默认");
        assert_eq!(created.profile.provider_id, BUILTIN_LOCAL_ONNX_ID);
        assert_eq!(created.profile.model, "bge-small-zh-v1.5");
        assert_eq!(created.profile.dim, 512);
        assert!(created.profile.normalize);
        assert_eq!(created.profile.chunk_size, 400);
        assert_eq!(created.profile.chunk_overlap, 50);
        assert_eq!(created.profile.scope, "all");
        assert_eq!(created.status, "absent");
        assert_eq!(created.active_generation, 0);
        assert!(created.building_generation.is_none());
        assert_eq!(created.chunk_count, 0);
        assert!(!created.is_active);
        assert!(!created.is_queryable);
        assert!(!created.resumable);

        let stored: (String, i64) = conn
            .query_row(
                "SELECT status, active_generation FROM rag_index_status WHERE profile_id = ?1",
                [&created.profile.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取状态行失败");
        assert_eq!(stored, ("absent".to_string(), 0));
    }

    #[test]
    fn create_honors_global_and_input_chunk_settings_and_rejects_invalid_probe() {
        let mut conn = setup();
        update_backend_settings(
            &mut conn,
            &json!({"embedding": {"chunk_size": 600, "chunk_overlap": 80}}),
        )
        .expect("更新全局分块设置失败");

        let created = create_profile(&mut conn, "跟随全局");
        assert_eq!(created.profile.chunk_size, 600);
        assert_eq!(created.profile.chunk_overlap, 80);

        let mut input = create_input("显式参数");
        input.model = Some("alt-local".to_string());
        input.normalize = Some(false);
        input.chunk_size = Some(500);
        input.chunk_overlap = Some(60);
        let explicit = create_embedding_profile(&mut conn, &input, |ctx| {
            assert_eq!(ctx.model, "alt-local");
            assert_eq!(ctx.provider_kind, "local_onnx");
            Ok(512)
        })
        .expect("显式参数创建失败");
        assert_eq!(explicit.profile.model, "alt-local");
        assert!(!explicit.profile.normalize);
        assert_eq!(explicit.profile.chunk_size, 500);
        assert_eq!(explicit.profile.chunk_overlap, 60);

        let before = count_profiles(&conn);
        let err = create_embedding_profile(&mut conn, &create_input("模型缺失"), |_| {
            Err("MODEL_NOT_FOUND: 模型文件缺失".to_string())
        })
        .expect_err("探测失败应拒绝创建");
        assert!(err.starts_with("MODEL_NOT_FOUND:"));
        assert_eq!(count_profiles(&conn), before);

        let err =
            create_embedding_profile(&mut conn, &create_input("维度不一致"), |_| Ok(768))
                .expect_err("维度不一致应拒绝创建");
        assert!(err.starts_with("EMBEDDING_DIM_MISMATCH:"));
        assert_eq!(count_profiles(&conn), before);

        let mut bad_chunk = create_input("非法分块");
        bad_chunk.chunk_size = Some(50);
        assert!(create_embedding_profile(&mut conn, &bad_chunk, |_| Ok(512)).is_err());

        let mut bad_overlap = create_input("非法重叠");
        bad_overlap.chunk_size = Some(200);
        bad_overlap.chunk_overlap = Some(200);
        assert!(create_embedding_profile(&mut conn, &bad_overlap, |_| Ok(512)).is_err());

        let bad_label = create_input("   ");
        assert!(create_embedding_profile(&mut conn, &bad_label, |_| Ok(512)).is_err());

        let mut bad_provider = create_input("无效提供方");
        bad_provider.provider_id = Some("missing-provider".to_string());
        assert!(create_embedding_profile(&mut conn, &bad_provider, |_| Ok(512)).is_err());

        let user_provider = upsert_inference_provider(
            &conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "ollama".to_string(),
                label: "本地 Ollama".to_string(),
                base_url: "http://127.0.0.1:11434".to_string(),
                model: "qwen".to_string(),
                api_key_ref: None,
                timeout_ms: None,
                capabilities: None,
            },
        )
        .expect("创建推理配置失败");
        let mut non_local = create_input("非本地提供方");
        non_local.provider_id = Some(user_provider.id.clone());
        assert!(create_embedding_profile(&mut conn, &non_local, |_| Ok(512)).is_err());

        let mut explicit_provider = create_input("显式内置");
        explicit_provider.provider_id = Some(BUILTIN_LOCAL_ONNX_ID.to_string());
        assert!(create_embedding_profile(&mut conn, &explicit_provider, |_| Ok(512)).is_ok());
        assert_eq!(count_profiles(&conn), before + 1);
    }

    fn count_profiles(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM embedding_profiles", [], |row| {
            row.get(0)
        })
        .expect("统计配置失败")
    }

    #[test]
    fn status_transition_matrix_and_invalid_writes_are_rejected() {
        assert!(validate_status_transition("absent", "building").is_ok());
        assert!(validate_status_transition("absent", "incompatible").is_ok());
        assert!(validate_status_transition("building", "ready").is_ok());
        assert!(validate_status_transition("building", "stale").is_ok());
        assert!(validate_status_transition("building", "partial").is_ok());
        assert!(validate_status_transition("building", "error").is_ok());
        assert!(validate_status_transition("ready", "building").is_ok());
        assert!(validate_status_transition("ready", "stale").is_ok());
        assert!(validate_status_transition("stale", "building").is_ok());
        assert!(validate_status_transition("stale", "ready").is_ok());
        assert!(validate_status_transition("error", "building").is_ok());
        assert!(validate_status_transition("partial", "building").is_ok());
        assert!(validate_status_transition("incompatible", "building").is_ok());
        assert!(validate_status_transition("ready", "ready").is_ok());

        for (from, to) in [
            ("absent", "ready"),
            ("absent", "stale"),
            ("building", "incompatible"),
            ("building", "absent"),
            ("ready", "partial"),
            ("ready", "error"),
            ("stale", "error"),
            ("error", "ready"),
            ("partial", "ready"),
            ("incompatible", "ready"),
            ("incompatible", "stale"),
        ] {
            assert!(
                validate_status_transition(from, to).is_err(),
                "非法迁移应被拒绝：{from} -> {to}"
            );
        }
        assert!(validate_status_transition("unknown", "ready").is_err());
        assert!(validate_status_transition("absent", "unknown").is_err());

        let mut conn = setup();
        let profile = create_profile(&mut conn, "状态机");
        let id = &profile.profile.id;

        let err = set_index_status(
            &conn,
            id,
            &IndexStatusWrite {
                status: "ready",
                active_generation: 1,
                building_generation: None,
                chunk_count: 0,
                last_indexed_at: None,
                last_error: None,
            },
        )
        .expect_err("absent -> ready 应拒绝");
        assert!(err.starts_with("VALIDATION_FAILED:"));

        let err = set_index_status(
            &conn,
            id,
            &IndexStatusWrite {
                status: "unknown",
                active_generation: 0,
                building_generation: None,
                chunk_count: 0,
                last_indexed_at: None,
                last_error: None,
            },
        )
        .expect_err("未知状态应拒绝");
        assert!(err.contains("未知索引状态"));

        let err = set_index_status(
            &conn,
            id,
            &IndexStatusWrite {
                status: "building",
                active_generation: 0,
                building_generation: None,
                chunk_count: 0,
                last_indexed_at: None,
                last_error: None,
            },
        )
        .expect_err("building 缺少代次应拒绝");
        assert!(err.contains("building_generation"));

        let err = set_index_status(
            &conn,
            id,
            &IndexStatusWrite {
                status: "incompatible",
                active_generation: -1,
                building_generation: None,
                chunk_count: 0,
                last_indexed_at: None,
                last_error: None,
            },
        )
        .expect_err("负代次应拒绝");
        assert!(err.contains("active_generation"));

        let unchanged = require_profile_record(&conn, id).expect("读取失败");
        assert_eq!(unchanged.status.status, "absent");

        set_index_status(
            &conn,
            id,
            &IndexStatusWrite {
                status: "building",
                active_generation: 0,
                building_generation: Some(1),
                chunk_count: 0,
                last_indexed_at: None,
                last_error: None,
            },
        )
        .expect("absent -> building 应成功");
        set_index_status(
            &conn,
            id,
            &IndexStatusWrite {
                status: "partial",
                active_generation: 0,
                building_generation: Some(1),
                chunk_count: 2,
                last_indexed_at: None,
                last_error: Some("cancelled"),
            },
        )
        .expect("building -> partial 应成功");

        let err = set_index_status(
            &conn,
            id,
            &IndexStatusWrite {
                status: "absent",
                active_generation: 0,
                building_generation: None,
                chunk_count: 0,
                last_indexed_at: None,
                last_error: None,
            },
        )
        .expect_err("partial -> absent 应拒绝");
        assert!(err.starts_with("VALIDATION_FAILED:"));
    }

    #[test]
    fn active_switch_updates_settings_atomically_and_enforces_rules() {
        let mut conn = setup();
        let first = create_profile(&mut conn, "配置一");
        let second = create_profile(&mut conn, "配置二");
        let third = create_profile(&mut conn, "配置三");
        let first_id = first.profile.id.clone();
        let second_id = second.profile.id.clone();
        let third_id = third.profile.id.clone();

        let err = set_active_embedding_profile(&mut conn, &first_id)
            .expect_err("absent 配置不能设为当前");
        assert!(err.starts_with("INDEX_NOT_READY:"));

        force_status(&conn, &first_id, "ready", 1, None, 1);
        insert_chunk(&conn, &first_id, 1, 0);
        let view = set_active_embedding_profile(&mut conn, &first_id).expect("切换应成功");
        assert!(view.is_active);
        assert!(view.is_queryable);

        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(first_id.as_str())
        );
        assert_eq!(settings.embedding.mode, "local");

        let views = list_embedding_profiles(&conn).expect("读取配置列表失败");
        let active_count = views.iter().filter(|v| v.is_active).count();
        assert_eq!(active_count, 1);

        force_status(&conn, &second_id, "incompatible", 1, None, 0);
        let err = set_active_embedding_profile(&mut conn, &second_id)
            .expect_err("incompatible 不能设为当前");
        assert!(err.starts_with("INDEX_INCOMPATIBLE:"));

        force_status(&conn, &second_id, "ready", 0, None, 0);
        let err = set_active_embedding_profile(&mut conn, &second_id)
            .expect_err("ready 但无代次不能设为当前");
        assert!(err.starts_with("INDEX_NOT_READY:"));

        force_status(&conn, &second_id, "stale", 2, None, 5);
        insert_chunk(&conn, &second_id, 2, 0);
        let switched = set_active_embedding_profile(&mut conn, &second_id).expect("stale 可切换");
        assert!(switched.is_active);
        assert!(switched.is_queryable);
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(second_id.as_str())
        );
        let views = list_embedding_profiles(&conn).expect("读取配置列表失败");
        assert_eq!(views.iter().filter(|v| v.is_active).count(), 1);
        assert!(
            !views
                .iter()
                .find(|v| v.profile.id == first_id)
                .expect("缺少配置一")
                .is_active
        );

        let task_id = insert_running_build(&conn, &third_id, 3);
        force_status(&conn, &third_id, "building", 0, Some(3), 0);
        force_status(&conn, &first_id, "ready", 1, None, 1);
        let err =
            set_active_embedding_profile(&mut conn, &first_id).expect_err("构建任务运行中禁止切换");
        assert!(err.starts_with("INDEX_BUILD_IN_PROGRESS:"));
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .active_profile_id
                .as_deref(),
            Some(second_id.as_str()),
            "失败切换不应改变生效配置"
        );
        conn.execute("UPDATE rag_index_builds SET status = 'succeeded', finished_at = '2026-01-03T00:02:00Z' WHERE id = ?1", [&task_id])
            .expect("结束任务失败");

        let err = set_active_embedding_profile(&mut conn, "missing").expect_err("不存在配置应报错");
        assert!(err.starts_with("INDEX_NOT_READY:"));
    }

    #[test]
    fn update_rules_active_reject_inactive_incompatible_and_label_preserves_status() {
        let mut conn = setup();
        let active = create_profile(&mut conn, "生效配置");
        let active_id = active.profile.id.clone();
        force_status(&conn, &active_id, "ready", 1, None, 1);
        insert_chunk(&conn, &active_id, 1, 0);
        set_active_embedding_profile(&mut conn, &active_id).expect("切换失败");

        let label_updated = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: active_id.clone(),
                label: Some("  生效配置改名  ".to_string()),
                chunk_size: None,
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect("仅改标签应成功");
        assert_eq!(label_updated.profile.label, "生效配置改名");
        assert_eq!(label_updated.status, "ready");

        let err = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: active_id.clone(),
                label: Some("不应写入".to_string()),
                chunk_size: Some(500),
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect_err("生效配置改参数应拒绝");
        assert!(err.contains("当前生效索引请新建配置后切换"));
        let record = require_profile_record(&conn, &active_id).expect("读取失败");
        assert_eq!(record.profile.label, "生效配置改名", "拒绝时标签也不应写入");
        assert_eq!(record.profile.chunk_size, 400);
        assert_eq!(record.status.status, "ready");

        let same = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: active_id.clone(),
                label: None,
                chunk_size: Some(400),
                chunk_overlap: Some(50),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect("同值分块参数应视为未修改");
        assert_eq!(same.status, "ready");

        let inactive = create_profile(&mut conn, "非生效配置");
        let inactive_id = inactive.profile.id.clone();
        force_status(&conn, &inactive_id, "ready", 1, None, 1);
        insert_chunk(&conn, &inactive_id, 1, 0);

        let changed = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: inactive_id.clone(),
                label: Some("改名后不兼容".to_string()),
                chunk_size: Some(500),
                chunk_overlap: Some(80),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect("非生效配置改参数应成功并置 incompatible");
        assert_eq!(changed.profile.label, "改名后不兼容");
        assert_eq!(changed.profile.chunk_size, 500);
        assert_eq!(changed.profile.chunk_overlap, 80);
        assert_eq!(changed.status, "incompatible");
        assert!(changed.building_generation.is_none());
        assert_eq!(changed.active_generation, 1);
        let remaining_chunks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks WHERE profile_id = ?1",
                [&inactive_id],
                |row| row.get(0),
            )
            .expect("统计块失败");
        assert_eq!(remaining_chunks, 1, "旧块应保留");

        let label_only = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: inactive_id.clone(),
                label: Some("只改标签".to_string()),
                chunk_size: None,
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect("incompatible 仅改标签应成功");
        assert_eq!(label_only.status, "incompatible");
        assert_eq!(label_only.profile.label, "只改标签");

        let err = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: inactive_id.clone(),
                label: None,
                chunk_size: Some(50),
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect_err("越界参数应拒绝");
        assert!(err.starts_with("VALIDATION_FAILED:"));

        let stale = create_profile(&mut conn, "可续建配置");
        let stale_id = stale.profile.id.clone();
        force_status(&conn, &stale_id, "stale", 2, Some(3), 2);
        let changed_stale = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: stale_id.clone(),
                label: None,
                chunk_size: None,
                chunk_overlap: Some(60),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect("stale 改参数应成功");
        assert_eq!(changed_stale.status, "incompatible");
        assert!(changed_stale.building_generation.is_none());
        assert_eq!(changed_stale.active_generation, 2);

        let building = create_profile(&mut conn, "构建中配置");
        let building_id = building.profile.id.clone();
        force_status(&conn, &building_id, "building", 0, Some(1), 0);
        let err = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: building_id.clone(),
                label: None,
                chunk_size: Some(500),
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect_err("构建中改参数应拒绝");
        assert!(err.starts_with("INDEX_BUILD_IN_PROGRESS:"));
        let label_building = update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: building_id.clone(),
                label: Some("构建中改名".to_string()),
                chunk_size: None,
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect("构建中仅改标签应成功");
        assert_eq!(label_building.status, "building");
        assert_eq!(label_building.profile.label, "构建中改名");
    }

    #[test]
    fn update_input_schema_rejects_immutable_fields() {
        let raw = json!({
            "profileId": "p1",
            "label": "新标签",
            "model": "other-model"
        });
        assert!(serde_json::from_value::<UpdateEmbeddingProfileInput>(raw).is_err());

        let raw = json!({
            "profileId": "p1",
            "chunkSize": 500
        });
        let parsed = serde_json::from_value::<UpdateEmbeddingProfileInput>(raw)
            .expect("合法编辑输入应可解析");
        assert_eq!(parsed.chunk_size, Some(500));
    }

    #[test]
    fn delete_rejects_active_or_building_and_cascades_inactive_data() {
        let mut conn = setup();
        let active = create_profile(&mut conn, "生效配置");
        let active_id = active.profile.id.clone();
        force_status(&conn, &active_id, "ready", 1, None, 1);
        insert_chunk(&conn, &active_id, 1, 0);
        set_active_embedding_profile(&mut conn, &active_id).expect("切换失败");
        let err = delete_embedding_profile(&mut conn, &active_id).expect_err("生效配置不可删除");
        assert!(err.starts_with("INDEX_PROFILE_IN_USE:"));

        let building = create_profile(&mut conn, "构建中");
        let building_id = building.profile.id.clone();
        force_status(&conn, &building_id, "building", 0, Some(1), 0);
        let err = delete_embedding_profile(&mut conn, &building_id).expect_err("building 不可删除");
        assert!(err.starts_with("INDEX_PROFILE_IN_USE:"));
        conn.execute(
            "UPDATE rag_index_status SET status = 'partial' WHERE profile_id = ?1",
            [&building_id],
        )
        .expect("改为 partial 失败");
        insert_running_build(&conn, &building_id, 2);
        let err =
            delete_embedding_profile(&mut conn, &building_id).expect_err("有运行任务不可删除");
        assert!(err.starts_with("INDEX_PROFILE_IN_USE:"));
        conn.execute(
            "DELETE FROM rag_index_builds WHERE profile_id = ?1",
            [&building_id],
        )
        .expect("清理任务失败");
        force_status(&conn, &building_id, "partial", 0, Some(1), 0);

        insert_chunk(&conn, &building_id, 1, 0);
        insert_chunk(&conn, &building_id, 1, 1);
        conn.execute(
            "INSERT INTO rag_index_builds
                (id, profile_id, generation, mode, status, processed_chunks, total_chunks, embedded_chunks, last_error, started_at, updated_at, finished_at)
             VALUES ('task-old', ?1, 1, 'full', 'cancelled', 1, 2, 1, '取消', '2026-01-03T00:00:00Z', '2026-01-03T00:01:00Z', '2026-01-03T00:01:00Z')",
            [&building_id],
        )
        .expect("写入历史任务失败");
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES (?1, 'course', 'course-1', '2026-01-03T00:00:00Z')",
            [&building_id],
        )
        .expect("写入脏源失败");

        delete_embedding_profile(&mut conn, &building_id).expect("删除非生效配置失败");
        for table in [
            "embedding_profiles",
            "rag_index_status",
            "rag_chunks",
            "rag_index_builds",
            "rag_dirty_sources",
        ] {
            let column = if table == "embedding_profiles" {
                "id"
            } else {
                "profile_id"
            };
            let count: i64 = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1"),
                    [&building_id],
                    |row| row.get(0),
                )
                .expect("统计级联结果失败");
            assert_eq!(count, 0, "{table} 应被级联清理");
        }
        assert!(delete_embedding_profile(&mut conn, &building_id).is_err());
        assert!(
            list_embedding_profiles(&conn)
                .expect("读取失败")
                .iter()
                .any(|v| v.profile.id == active_id)
        );
    }

    #[test]
    fn first_successful_build_auto_activates_only_when_none_active() {
        let mut conn = setup();
        let first = create_profile(&mut conn, "首个配置");
        let first_id = first.profile.id.clone();
        let second = create_profile(&mut conn, "第二个配置");
        let second_id = second.profile.id.clone();

        let err =
            activate_profile_if_none(&mut conn, &first_id).expect_err("未 ready 不能自动生效");
        assert!(err.starts_with("INDEX_NOT_READY:"));
        assert!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .active_profile_id
                .is_none()
        );

        mark_ready(&conn, &first_id, 1, None);
        let activated = activate_profile_if_none(&mut conn, &first_id).expect("自动生效失败");
        assert!(activated);
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(first_id.as_str())
        );
        assert_eq!(settings.embedding.mode, "local");

        mark_ready(&conn, &second_id, 1, None);
        let activated_again =
            activate_profile_if_none(&mut conn, &second_id).expect("已有生效配置应直接返回");
        assert!(!activated_again);
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .active_profile_id
                .as_deref(),
            Some(first_id.as_str()),
            "已有生效配置时不应抢占"
        );
    }

    #[test]
    fn index_status_snapshot_computes_queryable_resumable_and_active_task() {
        let mut conn = setup();
        let empty = get_index_status(&conn, None).expect("空快照失败");
        assert!(empty.profile_id.is_none());
        assert_eq!(empty.status, "absent");
        assert!(!empty.is_queryable);
        assert!(!empty.resumable);
        assert!(empty.active_task.is_none());

        let err = get_index_status(&conn, Some("missing")).expect_err("指定不存在配置应报错");
        assert!(err.starts_with("INDEX_NOT_READY:"));

        let profile = create_profile(&mut conn, "快照配置");
        let id = profile.profile.id.clone();
        force_status(&conn, &id, "ready", 1, None, 2);
        let no_chunks = get_index_status(&conn, Some(&id)).expect("快照失败");
        assert!(!no_chunks.is_queryable, "缺少该代块时不可查询");

        insert_chunk(&conn, &id, 1, 0);
        insert_chunk(&conn, &id, 1, 1);
        set_active_embedding_profile(&mut conn, &id).expect("切换失败");
        let ready = get_index_status(&conn, None).expect("默认快照失败");
        assert_eq!(ready.profile_id.as_deref(), Some(id.as_str()));
        assert_eq!(ready.status, "ready");
        assert!(ready.is_queryable);
        assert_eq!(ready.active_generation, 1);
        assert!(ready.building_generation.is_none());
        assert!(!ready.resumable);
        assert_eq!(ready.chunk_count, 2);
        assert_eq!(
            ready.last_indexed_at.as_deref(),
            Some("2026-01-02T00:00:00Z")
        );
        assert!(ready.active_task.is_none());

        force_status(&conn, &id, "stale", 1, Some(2), 2);
        let stale = get_index_status(&conn, Some(&id)).expect("stale 快照失败");
        assert!(stale.is_queryable);
        assert!(stale.resumable);
        assert_eq!(stale.building_generation, Some(2));

        force_status(&conn, &id, "building", 1, Some(2), 2);
        let task_id = insert_running_build(&conn, &id, 2);
        let with_task = get_index_status(&conn, Some(&id)).expect("运行任务快照失败");
        assert!(with_task.is_queryable, "重建中旧代次仍可查询");
        assert!(!with_task.resumable, "运行中不算可续建");
        let task = with_task.active_task.expect("应包含 active_task");
        assert_eq!(task.id, task_id);
        assert_eq!(task.profile_id, id);
        assert_eq!(task.generation, 2);
        assert_eq!(task.mode, "full");
        assert_eq!(task.status, "running");
        assert_eq!(task.processed_chunks, 3);
        assert_eq!(task.total_chunks, 10);
        assert_eq!(task.embedded_chunks, 2);

        let building = get_index_status(&conn, Some(&id)).expect("building 快照失败");
        assert!(building.is_queryable);
        assert!(!building.resumable);

        conn.execute(
            "UPDATE rag_index_builds SET status = 'interrupted' WHERE id = ?1",
            [&task_id],
        )
        .expect("标记中断失败");
        force_status(&conn, &id, "partial", 0, Some(2), 0);
        let partial = get_index_status(&conn, Some(&id)).expect("partial 快照失败");
        assert!(!partial.is_queryable);
        assert!(partial.resumable);
        assert!(partial.active_task.is_none());

        let second = create_profile(&mut conn, "可切换配置");
        let second_id = second.profile.id.clone();
        force_status(&conn, &second_id, "partial", 0, Some(4), 0);
        delete_embedding_profile(&mut conn, &second_id).expect("清理第二配置失败");
    }

    #[test]
    fn provider_referenced_by_profile_is_protected_in_profile_flow() {
        let mut conn = setup();
        let provider = upsert_inference_provider(
            &conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "ollama".to_string(),
                label: "本地".to_string(),
                base_url: "http://127.0.0.1:11434".to_string(),
                model: "qwen".to_string(),
                api_key_ref: None,
                timeout_ms: None,
                capabilities: None,
            },
        )
        .expect("创建提供方失败");

        let created = create_profile(&mut conn, "引用保护");
        let id = &created.profile.id;
        conn.execute(
            "UPDATE embedding_profiles SET provider_id = ?1 WHERE id = ?2",
            params![provider.id, id],
        )
        .expect("构造非本地提供方引用失败");
        force_status(&conn, id, "ready", 1, None, 0);
        let err = delete_inference_provider(&conn, &provider.id).expect_err("被引用提供方不可删");
        assert!(err.contains("引用"));
    }

    fn seed_scope_fixtures(conn: &Connection) {
        conn.execute_batch(
            "INSERT INTO courses (id, name, description, created_at, updated_at) VALUES
                ('c1', '课程一', '描述一', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('c2', '课程二', '描述二', '2026-01-01T00:00:01Z', '2026-01-01T00:00:01Z');
             INSERT INTO tags (id, name) VALUES ('t1', '标签一'), ('t2', '标签二');
             INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at) VALUES
                ('p1', 'c1', NULL, '知识点一', '要点一', '2026-01-01T00:00:02Z', '2026-01-01T00:00:02Z'),
                ('p2', 'c2', NULL, '知识点二', '要点二', '2026-01-01T00:00:03Z', '2026-01-01T00:00:03Z');
             INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at) VALUES
                ('n1', 'p1', '笔记一', '内容一', '2026-01-01T00:00:04Z', '2026-01-01T00:00:04Z'),
                ('n2', 'p2', '笔记二', '内容二', '2026-01-01T00:00:05Z', '2026-01-01T00:00:05Z'),
                ('n3', 'p2', '笔记三', '内容三', '2026-01-01T00:00:06Z', '2026-01-01T00:00:06Z');
             INSERT INTO note_tags (note_id, tag_id) VALUES ('n3', 't1');",
        )
        .expect("写入范围测试数据失败");
    }

    fn create_cloud_provider(conn: &Connection) -> String {
        upsert_inference_provider(
            conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "openai_compatible".to_string(),
                label: "测试云端".to_string(),
                base_url: "https://example.invalid/v1".to_string(),
                model: "cloud-embed".to_string(),
                api_key_ref: Some("kgn:provider:test-dummy".to_string()),
                timeout_ms: None,
                capabilities: None,
            },
        )
        .expect("创建云端提供方失败")
        .id
    }

    fn create_cloud_profile(
        conn: &mut Connection,
        label: &str,
        course_ids: Option<Vec<&str>>,
        tag_ids: Option<Vec<&str>>,
    ) -> EmbeddingProfileView {
        let provider_id = create_cloud_provider(conn);
        create_embedding_profile(
            conn,
            &CreateEmbeddingProfileInput {
                label: label.to_string(),
                provider_id: Some(provider_id),
                model: None,
                normalize: None,
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: course_ids.map(|ids| ids.into_iter().map(String::from).collect()),
                allowed_tag_ids: tag_ids.map(|ids| ids.into_iter().map(String::from).collect()),
            },
            |_| Ok(8),
        )
        .expect("创建云端配置失败")
    }

    fn insert_source_chunk(
        conn: &Connection,
        profile_id: &str,
        id: &str,
        source_kind: &str,
        course_id: &str,
        note_id: Option<&str>,
        point_id: Option<&str>,
    ) {
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id, knowledge_point_id,
                 course_id, chunk_index, heading, content, content_hash, embedding, token_count, updated_at)
             VALUES (?1, ?2, 1, ?3, ?1, ?4, ?5, ?6, 0, '', '内容', 'hash', x'00', 2, '2026-01-01T00:00:00Z')",
            params![id, profile_id, source_kind, note_id, point_id, course_id],
        )
        .expect("写入索引块失败");
    }

    #[test]
    fn cloud_profile_create_validates_scope_and_probe_context() {
        use std::cell::Cell;

        let mut conn = setup();
        seed_scope_fixtures(&conn);

        let provider_id = create_cloud_provider(&conn);
        let created = create_embedding_profile(
            &mut conn,
            &CreateEmbeddingProfileInput {
                label: "云端范围".to_string(),
                provider_id: Some(provider_id.clone()),
                model: None,
                normalize: None,
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: Some(vec![" c1 ".into(), "c1".into()]),
                allowed_tag_ids: Some(vec![" t1 ".into()]),
            },
            |ctx| {
                assert_eq!(ctx.provider_id, provider_id);
                assert_eq!(ctx.provider_kind, "openai_compatible");
                assert_eq!(ctx.model, "cloud-embed");
                Ok(8)
            },
        )
        .expect("创建云端配置失败");
        assert_eq!(
            created.profile.scope,
            r#"{"course_ids":["c1"],"tag_ids":["t1"]}"#
        );
        assert_eq!(created.profile.dim, 8);
        assert_eq!(created.role, "cloud");
        assert!(!created.is_cloud_bound);
        assert!(!created.is_active);
        assert!(!created.is_queryable);
        assert_eq!(created.allowed_course_ids, vec!["c1"]);
        assert_eq!(created.allowed_tag_ids, vec!["t1"]);
        assert_eq!(created.status, "absent");

        let all_scope = create_cloud_profile(&mut conn, "云端全部", Some(vec![]), Some(vec![]));
        assert_eq!(all_scope.profile.scope, "all");
        assert!(all_scope.allowed_course_ids.is_empty());
        assert!(all_scope.allowed_tag_ids.is_empty());
        assert_eq!(all_scope.role, "cloud");

        let probe_calls = Cell::new(0usize);
        let invalid_scopes = [
            (Some(vec!["missing".to_string()]), None),
            (None, Some(vec!["missing-tag".to_string()])),
            (Some(vec![" ".to_string()]), None),
        ];
        for (course_ids, tag_ids) in invalid_scopes {
            let err = create_embedding_profile(
                &mut conn,
                &CreateEmbeddingProfileInput {
                    label: "非法范围".to_string(),
                    provider_id: Some(provider_id.clone()),
                    model: None,
                    normalize: None,
                    chunk_size: None,
                    chunk_overlap: None,
                    allowed_course_ids: course_ids,
                    allowed_tag_ids: tag_ids,
                },
                |_| {
                    probe_calls.set(probe_calls.get() + 1);
                    Ok(8)
                },
            )
            .expect_err("非法范围应拒绝");
            assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        }
        assert_eq!(probe_calls.get(), 0, "范围校验失败不应触发维度探测");

        let err = create_embedding_profile(
            &mut conn,
            &CreateEmbeddingProfileInput {
                label: "探测失败".to_string(),
                provider_id: Some(provider_id.clone()),
                model: None,
                normalize: None,
                chunk_size: None,
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Err("EMBEDDING_FAILED: 探测失败".to_string()),
        )
        .expect_err("探测失败不应创建配置");
        assert!(err.starts_with("EMBEDDING_FAILED:"));
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM embedding_profiles", [], |row| row.get(0))
            .expect("统计配置失败");
        assert_eq!(count, 2);

        let mut local_restricted = create_input("本地受限");
        local_restricted.allowed_course_ids = Some(vec!["c1".into()]);
        let err = create_embedding_profile(&mut conn, &local_restricted, |_| Ok(512))
            .expect_err("本地配置非空范围应拒绝");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        assert!(err.contains("本地索引配置范围必须为 all"), "{err}");

        let mut local_empty = create_input("本地空范围");
        local_empty.allowed_course_ids = Some(vec![]);
        local_empty.allowed_tag_ids = Some(vec![]);
        let local = create_embedding_profile(&mut conn, &local_empty, |_| Ok(512))
            .expect("本地空数组范围视为 all");
        assert_eq!(local.profile.scope, "all");
        assert_eq!(local.role, "local");
        assert!(local.allowed_course_ids.is_empty());

        let unsupported = upsert_inference_provider(
            &conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "ollama".to_string(),
                label: "不支持".to_string(),
                base_url: "http://127.0.0.1:11434".to_string(),
                model: "qwen".to_string(),
                api_key_ref: None,
                timeout_ms: None,
                capabilities: None,
            },
        )
        .expect("创建提供方失败");
        let err = create_embedding_profile(
            &mut conn,
            &CreateEmbeddingProfileInput {
                label: "不支持".to_string(),
                provider_id: Some(unsupported.id),
                model: None,
                normalize: None,
                chunk_size: None,
                chunk_overlap: None,
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Ok(8),
        )
        .expect_err("不支持的提供方类型应拒绝");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
    }

    #[test]
    fn cloud_queryable_differs_from_local_and_cannot_be_active() {
        let mut conn = setup();
        seed_scope_fixtures(&conn);
        insert_course(&conn);

        let cloud = create_cloud_profile(&mut conn, "云端可用性", None, None);
        let cloud_id = cloud.profile.id.clone();
        force_status(&conn, &cloud_id, "ready", 1, None, 0);
        let view = get_profile_view(&conn, &cloud_id).expect("读取配置失败");
        assert!(!view.is_queryable, "无块时云端配置不可查询");

        insert_source_chunk(&conn, &cloud_id, "cc-c1", "course", "c1", None, None);
        force_status(&conn, &cloud_id, "ready", 1, None, 1);
        let view = get_profile_view(&conn, &cloud_id).expect("读取配置失败");
        assert!(view.is_queryable, "云端 ready 且有块即不可依赖 active");
        assert!(!view.is_active);
        assert!(!view.is_cloud_bound);

        force_status(&conn, &cloud_id, "stale", 1, None, 1);
        assert!(get_profile_view(&conn, &cloud_id).unwrap().is_queryable);

        force_status(&conn, &cloud_id, "incompatible", 1, None, 1);
        assert!(!get_profile_view(&conn, &cloud_id).unwrap().is_queryable);

        let err = set_active_embedding_profile(&mut conn, &cloud_id)
            .expect_err("云端配置不可设为当前生效");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        assert!(err.contains("云端索引配置不能设为当前生效配置"), "{err}");

        let local = create_profile(&mut conn, "本地可用性");
        let local_id = local.profile.id.clone();
        insert_chunk(&conn, &local_id, 1, 0);
        force_status(&conn, &local_id, "ready", 1, None, 1);
        let local_view = get_profile_view(&conn, &local_id).expect("读取本地配置失败");
        assert!(
            !local_view.is_queryable,
            "本地配置未设为 active 时不可查询"
        );
        set_active_embedding_profile(&mut conn, &local_id).expect("设置本地 active 失败");
        let local_view = get_profile_view(&conn, &local_id).expect("读取本地配置失败");
        assert!(local_view.is_queryable);
        assert!(local_view.is_active);
        assert_eq!(local_view.role, "local");

        let mut fresh = setup();
        seed_scope_fixtures(&fresh);
        let auto_cloud = create_cloud_profile(&mut fresh, "自动启用云端", None, None);
        let auto_id = auto_cloud.profile.id.clone();
        insert_source_chunk(&fresh, &auto_id, "auto-c1", "course", "c1", None, None);
        force_status(&fresh, &auto_id, "ready", 1, None, 1);
        let activated =
            activate_profile_if_none(&mut fresh, &auto_id).expect("自动启用查询失败");
        assert!(!activated, "云端配置不应自动设为 active");
        assert!(
            get_backend_settings(&fresh)
                .expect("读取设置失败")
                .embedding
                .active_profile_id
                .is_none()
        );
    }

    #[test]
    fn cloud_scope_update_cleans_chunks_and_binding_blocks_chunk_params() {
        use crate::rag::scope::SCOPE_CHANGED_STALE_MESSAGE;

        let mut conn = setup();
        seed_scope_fixtures(&conn);
        let profile = create_cloud_profile(&mut conn, "云端范围更新", None, None);
        let id = profile.profile.id.clone();

        insert_source_chunk(&conn, &id, "chunk-course-c1", "course", "c1", None, None);
        insert_source_chunk(&conn, &id, "chunk-course-c2", "course", "c2", None, None);
        insert_source_chunk(&conn, &id, "chunk-note-n1", "note", "c1", Some("n1"), Some("p1"));
        insert_source_chunk(&conn, &id, "chunk-note-n2", "note", "c2", Some("n2"), Some("p2"));
        insert_source_chunk(&conn, &id, "chunk-note-n3", "note", "c2", Some("n3"), Some("p2"));
        force_status(&conn, &id, "ready", 1, None, 5);

        let mut input = update_input(&id);
        input.allowed_course_ids = Some(vec![]);
        input.allowed_tag_ids = Some(vec!["t1".into(), "t1".into()]);
        let updated = update_embedding_profile(&mut conn, &input).expect("更新云端范围失败");
        assert_eq!(updated.profile.scope, r#"{"course_ids":[],"tag_ids":["t1"]}"#);
        assert!(updated.allowed_course_ids.is_empty());
        assert_eq!(updated.allowed_tag_ids, vec!["t1"]);
        assert_eq!(updated.status, "stale");
        assert_eq!(
            updated.last_error.as_deref(),
            Some(SCOPE_CHANGED_STALE_MESSAGE)
        );
        assert_eq!(updated.chunk_count, 1);
        let remaining: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT id FROM rag_chunks WHERE profile_id = ?1 ORDER BY id")
                .expect("准备查询失败");
            stmt.query_map([&id], |row| row.get(0))
                .expect("查询块失败")
                .map(|row| row.expect("读取块失败"))
                .collect()
        };
        assert_eq!(remaining, vec!["chunk-note-n3".to_string()]);

        let same_scope = update_embedding_profile(&mut conn, &input).expect("相同范围应无变更");
        assert_eq!(same_scope.status, "stale");
        assert_eq!(same_scope.chunk_count, 1);

        let mut invalid = update_input(&id);
        invalid.allowed_course_ids = Some(vec!["missing".into()]);
        let err = update_embedding_profile(&mut conn, &invalid).expect_err("未知课程应拒绝");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        assert_eq!(
            get_profile_view(&conn, &id).unwrap().profile.scope,
            r#"{"course_ids":[],"tag_ids":["t1"]}"#
        );

        let local = create_profile(&mut conn, "本地范围规则");
        let local_id = local.profile.id.clone();
        let mut local_restricted = update_input(&local_id);
        local_restricted.allowed_tag_ids = Some(vec!["t1".into()]);
        let err = update_embedding_profile(&mut conn, &local_restricted)
            .expect_err("本地配置不可设置非空范围");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        assert!(err.contains("本地索引配置范围必须为 all"), "{err}");
        let mut local_empty = update_input(&local_id);
        local_empty.allowed_course_ids = Some(vec![]);
        let local_unchanged =
            update_embedding_profile(&mut conn, &local_empty).expect("本地空范围应无变更");
        assert_eq!(local_unchanged.profile.scope, "all");

        let bound = set_cloud_embedding_profile(&mut conn, Some(&id)).expect("绑定云端配置失败");
        assert!(bound.cloud_bound);
        assert_eq!(bound.cloud_profile_id.as_deref(), Some(id.as_str()));
        assert_eq!(bound.degraded_reason.as_deref(), Some("consent_required"));
        let view = get_profile_view(&conn, &id).expect("读取绑定视图失败");
        assert!(view.is_cloud_bound);
        assert!(view.is_queryable);

        let mut change_chunk = update_input(&id);
        change_chunk.chunk_size = Some(200);
        let err = update_embedding_profile(&mut conn, &change_chunk)
            .expect_err("绑定中云端配置不可修改分块参数");
        assert!(err.starts_with("INDEX_PROFILE_IN_USE:"), "{err}");
        assert!(err.contains("不能修改分块参数"), "{err}");

        let mut scope_while_bound = update_input(&id);
        scope_while_bound.allowed_course_ids = Some(vec!["c1".into()]);
        scope_while_bound.allowed_tag_ids = Some(vec![]);
        let rescoped =
            update_embedding_profile(&mut conn, &scope_while_bound).expect("绑定中仍可编辑范围");
        assert_eq!(
            rescoped.profile.scope,
            r#"{"course_ids":["c1"],"tag_ids":[]}"#
        );
        assert_eq!(rescoped.chunk_count, 0);
        assert_eq!(rescoped.status, "stale");

        let unbound_profile = create_cloud_profile(&mut conn, "未绑定改分块", None, None);
        let unbound_id = unbound_profile.profile.id.clone();
        insert_source_chunk(&conn, &unbound_id, "unbound-c1", "course", "c1", None, None);
        force_status(&conn, &unbound_id, "ready", 1, None, 1);
        let mut unbound_chunk = update_input(&unbound_id);
        unbound_chunk.chunk_size = Some(200);
        let changed = update_embedding_profile(&mut conn, &unbound_chunk)
            .expect("未绑定云端配置可修改分块参数");
        assert_eq!(changed.status, "incompatible");
        assert!(!changed.is_queryable);

        let building_profile = create_cloud_profile(&mut conn, "构建中改范围", None, None);
        let building_id = building_profile.profile.id.clone();
        force_status(&conn, &building_id, "building", 0, Some(1), 0);
        let mut building_scope = update_input(&building_id);
        building_scope.allowed_course_ids = Some(vec!["c1".into()]);
        let err = update_embedding_profile(&mut conn, &building_scope)
            .expect_err("构建中不可修改范围");
        assert!(err.starts_with("INDEX_BUILD_IN_PROGRESS:"), "{err}");
    }

    #[test]
    fn cloud_binding_lifecycle_and_retrieval_status_rules() {
        let mut conn = setup();
        seed_scope_fixtures(&conn);

        let initial = get_retrieval_status(&conn).expect("读取检索状态失败");
        assert!(!initial.cloud_bound);
        assert_eq!(initial.degraded_reason.as_deref(), Some("not_bound"));
        assert_eq!(initial.effective_routing, "local_first");

        let cloud = create_cloud_profile(&mut conn, "绑定生命周期", None, None);
        let cloud_id = cloud.profile.id.clone();
        let local = create_profile(&mut conn, "本地对照");
        let local_id = local.profile.id.clone();

        let err = set_cloud_embedding_profile(&mut conn, Some("   ")).expect_err("空白应拒绝");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        let err = set_cloud_embedding_profile(&mut conn, Some("missing"))
            .expect_err("不存在配置应拒绝");
        assert!(err.starts_with("INDEX_NOT_READY:"), "{err}");
        let err = set_cloud_embedding_profile(&mut conn, Some(&local_id))
            .expect_err("本地配置不可绑定");
        assert!(err.starts_with("VALIDATION_FAILED:"), "{err}");
        let err =
            set_cloud_embedding_profile(&mut conn, Some(&cloud_id)).expect_err("absent 不可绑定");
        assert!(err.starts_with("INDEX_NOT_READY:"), "{err}");

        force_status(&conn, &cloud_id, "building", 0, Some(1), 0);
        let err = set_cloud_embedding_profile(&mut conn, Some(&cloud_id))
            .expect_err("building 不可绑定");
        assert!(err.starts_with("INDEX_BUILD_IN_PROGRESS:"), "{err}");

        force_status(&conn, &cloud_id, "incompatible", 1, None, 0);
        let err = set_cloud_embedding_profile(&mut conn, Some(&cloud_id))
            .expect_err("incompatible 不可绑定");
        assert!(err.starts_with("INDEX_INCOMPATIBLE:"), "{err}");

        force_status(&conn, &cloud_id, "ready", 1, None, 0);
        let err =
            set_cloud_embedding_profile(&mut conn, Some(&cloud_id)).expect_err("无块不可绑定");
        assert!(err.starts_with("INDEX_NOT_READY:"), "{err}");

        insert_source_chunk(&conn, &cloud_id, "cycle-c1", "course", "c1", None, None);
        force_status(&conn, &cloud_id, "ready", 1, None, 1);
        insert_running_build(&conn, &cloud_id, 2);
        let err = set_cloud_embedding_profile(&mut conn, Some(&cloud_id))
            .expect_err("运行任务中不可绑定");
        assert!(err.starts_with("INDEX_BUILD_IN_PROGRESS:"), "{err}");
        conn.execute(
            "DELETE FROM rag_index_builds WHERE profile_id = ?1",
            [&cloud_id],
        )
        .expect("清理运行任务失败");

        let status = set_cloud_embedding_profile(&mut conn, Some(&cloud_id)).expect("绑定失败");
        assert!(status.cloud_bound);
        assert_eq!(status.cloud_profile_id.as_deref(), Some(cloud_id.as_str()));
        assert!(status.cloud_queryable);
        assert!(!status.cloud_consent);
        assert!(!status.cloud_enabled);
        assert_eq!(status.degraded_reason.as_deref(), Some("consent_required"));
        assert_eq!(status.effective_routing, "local_first");
        let cloud_status = status.cloud_status.as_ref().expect("应包含云端快照");
        assert!(cloud_status.is_queryable);
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .retrieval
                .cloud_profile_id
                .as_deref(),
            Some(cloud_id.as_str())
        );
        let views = list_embedding_profiles(&conn).expect("读取配置列表失败");
        let bound_view = views
            .iter()
            .find(|view| view.profile.id == cloud_id)
            .expect("缺少云端视图");
        assert!(bound_view.is_cloud_bound);
        let local_view = views
            .iter()
            .find(|view| view.profile.id == local_id)
            .expect("缺少本地视图");
        assert!(!local_view.is_cloud_bound);

        update_backend_settings(&mut conn, &json!({ "retrieval": { "routing": "hybrid" } }))
            .expect("设置混合路由失败");
        let status = get_retrieval_status(&conn).expect("读取检索状态失败");
        assert_eq!(status.routing, "hybrid");
        assert_eq!(status.degraded_reason.as_deref(), Some("consent_required"));
        assert_eq!(status.effective_routing, "local_first");

        crate::rag::settings::grant_cloud_consent(&mut conn).expect("授权失败");
        let status = get_retrieval_status(&conn).expect("读取检索状态失败");
        assert!(status.cloud_consent);
        assert!(status.cloud_consent_at.is_some());
        assert_eq!(status.degraded_reason.as_deref(), Some("cloud_disabled"));
        assert_eq!(status.effective_routing, "local_first");

        update_backend_settings(&mut conn, &json!({ "chat": { "cloud_enabled": true } }))
            .expect("启用云端失败");
        let status = get_retrieval_status(&conn).expect("读取检索状态失败");
        assert!(status.cloud_enabled);
        assert_eq!(status.degraded_reason, None);
        assert_eq!(status.effective_routing, "hybrid");

        update_backend_settings(
            &mut conn,
            &json!({ "retrieval": { "routing": "local_first" } }),
        )
        .expect("设置本地优先失败");
        let status = get_retrieval_status(&conn).expect("读取检索状态失败");
        assert_eq!(status.effective_routing, "local_first");

        crate::rag::settings::revoke_cloud_consent(&mut conn).expect("撤销授权失败");
        let status = get_retrieval_status(&conn).expect("读取检索状态失败");
        assert!(!status.cloud_consent);
        assert!(!status.cloud_enabled);
        assert_eq!(status.degraded_reason.as_deref(), Some("consent_required"));
        assert_eq!(status.effective_routing, "local_first");
        assert_eq!(status.cloud_profile_id.as_deref(), Some(cloud_id.as_str()));

        let err = delete_embedding_profile(&mut conn, &cloud_id)
            .expect_err("绑定中的云端配置不可删除");
        assert!(err.starts_with("INDEX_PROFILE_IN_USE:"), "{err}");

        force_status(&conn, &cloud_id, "building", 1, Some(2), 1);
        let err = set_cloud_embedding_profile(&mut conn, None).expect_err("building 不可解绑");
        assert!(err.starts_with("INDEX_BUILD_IN_PROGRESS:"), "{err}");

        force_status(&conn, &cloud_id, "ready", 1, None, 1);
        insert_running_build(&conn, &cloud_id, 2);
        let err = set_cloud_embedding_profile(&mut conn, None).expect_err("运行任务中不可解绑");
        assert!(err.starts_with("INDEX_BUILD_IN_PROGRESS:"), "{err}");
        conn.execute(
            "DELETE FROM rag_index_builds WHERE profile_id = ?1",
            [&cloud_id],
        )
        .expect("清理运行任务失败");

        let unbound = set_cloud_embedding_profile(&mut conn, None).expect("解绑失败");
        assert!(!unbound.cloud_bound);
        assert!(unbound.cloud_profile_id.is_none());
        assert!(unbound.cloud_status.is_none());
        assert_eq!(unbound.degraded_reason.as_deref(), Some("not_bound"));
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .retrieval
                .cloud_profile_id,
            None
        );
        let views = list_embedding_profiles(&conn).expect("读取配置列表失败");
        assert!(
            views
                .iter()
                .find(|view| view.profile.id == cloud_id)
                .map(|view| !view.is_cloud_bound)
                .unwrap_or(false)
        );

        delete_embedding_profile(&mut conn, &cloud_id).expect("解绑后应可删除");
    }

    #[test]
    fn preview_cloud_scope_counts_and_is_read_only() {
        use crate::point_path;
        use crate::rag::chunker;

        let mut conn = setup();
        seed_scope_fixtures(&conn);
        let profile = create_cloud_profile(
            &mut conn,
            "云端预览",
            Some(vec!["c1"]),
            Some(vec!["t1"]),
        );
        let id = profile.profile.id.clone();
        insert_source_chunk(&conn, &id, "preview-c1", "course", "c1", None, None);
        force_status(&conn, &id, "ready", 1, None, 1);

        let unbound_err = preview_cloud_scope(&conn, None).expect_err("未绑定无参预览应报错");
        assert!(unbound_err.starts_with("VALIDATION_FAILED:"), "{unbound_err}");
        set_cloud_embedding_profile(&mut conn, Some(&id)).expect("绑定失败");

        update_backend_settings(&mut conn, &json!({ "privacy": { "local_only_tag_ids": ["t1"] } }))
            .expect("设置仅本地标签失败");

        let chunk_size = usize::try_from(profile.profile.chunk_size).unwrap();
        let chunk_overlap = usize::try_from(profile.profile.chunk_overlap).unwrap();
        let point_index = point_path::load_point_index(&conn).expect("加载知识点路径失败");
        let course_chunks =
            chunker::chunk_course("课程一", "描述一", chunk_size, chunk_overlap)
                .expect("课程分块失败");
        let point_chunks = chunker::chunk_point(
            &point_path::path_titles(&point_index, Some("p1")),
            "要点一",
            chunk_size,
            chunk_overlap,
        )
        .expect("知识点分块失败");
        let note_chunks = chunker::chunk_note("笔记一", "内容一", chunk_size, chunk_overlap)
            .expect("笔记分块失败");
        let all_chunks: Vec<_> = course_chunks
            .iter()
            .chain(point_chunks.iter())
            .chain(note_chunks.iter())
            .collect();
        let expected_chunks = all_chunks.len() as i64;
        let expected_chars: i64 = all_chunks
            .iter()
            .map(|chunk| chunk.content.chars().count() as i64)
            .sum();
        let settings_before = get_backend_settings(&conn).expect("读取设置失败");
        let batch_size = settings_before.index.batch_size.max(1);
        let expected_batches = if expected_chunks == 0 {
            0
        } else {
            (expected_chunks + batch_size - 1) / batch_size
        };

        let chunk_count_before: i64 = conn
            .query_row("SELECT COUNT(*) FROM rag_chunks", [], |row| row.get(0))
            .expect("统计块失败");
        let state_before: (String, String, i64) = conn
            .query_row(
                "SELECT p.scope, s.status, s.chunk_count
                 FROM embedding_profiles p JOIN rag_index_status s ON s.profile_id = p.id
                 WHERE p.id = ?1",
                [&id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("读取配置状态失败");

        let explicit = preview_cloud_scope(&conn, Some(&id)).expect("预览失败");
        assert_eq!(explicit.profile_id.as_deref(), Some(id.as_str()));
        assert_eq!(
            explicit.scope,
            r#"{"course_ids":["c1"],"tag_ids":["t1"]}"#
        );
        assert_eq!(explicit.allowed_course_count, 1);
        assert_eq!(explicit.allowed_point_count, 1);
        assert_eq!(explicit.allowed_note_count, 1);
        assert_eq!(explicit.excluded_course_count, 0);
        assert_eq!(explicit.excluded_point_count, 0);
        assert_eq!(explicit.excluded_note_count, 1);
        assert_eq!(explicit.estimated_chunk_count, expected_chunks);
        assert_eq!(explicit.estimated_char_count, expected_chars);
        assert_eq!(explicit.estimated_batch_count, expected_batches);
        assert_eq!(explicit.local_only_tag_ids, vec!["t1"]);
        assert!(explicit.local_only_course_ids.is_empty());

        let default_preview = preview_cloud_scope(&conn, None).expect("默认绑定预览失败");
        assert_eq!(default_preview, explicit);

        let chunk_count_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM rag_chunks", [], |row| row.get(0))
            .expect("统计块失败");
        let state_after: (String, String, i64) = conn
            .query_row(
                "SELECT p.scope, s.status, s.chunk_count
                 FROM embedding_profiles p JOIN rag_index_status s ON s.profile_id = p.id
                 WHERE p.id = ?1",
                [&id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("读取配置状态失败");
        assert_eq!(chunk_count_after, chunk_count_before);
        assert_eq!(state_after, state_before);
        assert_eq!(
            get_backend_settings(&conn).expect("读取设置失败"),
            settings_before
        );

        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_course_ids": ["c1"] } }),
        )
        .expect("设置仅本地课程失败");
        let excluded = preview_cloud_scope(&conn, Some(&id)).expect("排除预览失败");
        assert_eq!(excluded.allowed_course_count, 0);
        assert_eq!(excluded.allowed_point_count, 0);
        assert_eq!(excluded.allowed_note_count, 0);
        assert_eq!(excluded.excluded_course_count, 1);
        assert_eq!(excluded.excluded_point_count, 1);
        assert_eq!(excluded.excluded_note_count, 2);
        assert_eq!(excluded.estimated_chunk_count, 0);
        assert_eq!(excluded.estimated_char_count, 0);
        assert_eq!(excluded.estimated_batch_count, 0);
        assert_eq!(excluded.local_only_course_ids, vec!["c1"]);

        let local = create_profile(&mut conn, "本地不可预览");
        let local_err = preview_cloud_scope(&conn, Some(&local.profile.id))
            .expect_err("本地配置不可做云端预览");
        assert!(local_err.starts_with("VALIDATION_FAILED:"), "{local_err}");
        let missing_err = preview_cloud_scope(&conn, Some("missing")).expect_err("不存在配置报错");
        assert!(missing_err.starts_with("INDEX_NOT_READY:"), "{missing_err}");
        let blank_err = preview_cloud_scope(&conn, Some("  ")).expect_err("空白报错");
        assert!(blank_err.starts_with("VALIDATION_FAILED:"), "{blank_err}");
    }
}
