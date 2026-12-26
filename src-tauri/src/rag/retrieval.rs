use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rusqlite::{Connection, params};

use crate::models::rag::{
    BranchOutcome, EmbeddingProfile, RetrievalFilters, RetrievalHit,
    RetrievalHitSource, RetrievalResult, RetrievalRouteBranches, RetrievalRouteHit,
    RetrievalRouteResult,
};
use crate::rag::cloud_embedding::ensure_cloud_consent_and_enabled;
use crate::rag::embedding::{
    EmbeddingEngineRegistry, decode_embedding_blob_with_dim, validate_embedding_dimension,
};
use crate::rag::indexer::now_timestamp;
use crate::rag::profiles::{
    ProfileRecord, active_profile_id_from_settings, compute_is_queryable, load_profile_record,
};
use crate::rag::scope::CloudQueryScopeFilter;
use crate::rag::settings::get_backend_settings;
use crate::rag::{providers, settings::write_managed_embedding_state};

pub const RRF_K: f64 = 60.0;
const VALID_ROUTINGS: [&str; 3] = ["local_first", "cloud_first", "hybrid"];

const DEFAULT_TOP_K: i64 = 5;
const MAX_TOP_K: i64 = 20;

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn index_not_ready(message: impl AsRef<str>) -> String {
    format!("INDEX_NOT_READY: {}", message.as_ref())
}

fn index_incompatible(message: impl AsRef<str>) -> String {
    format!("INDEX_INCOMPATIBLE: {}", message.as_ref())
}

fn is_dim_mismatch(error: &str) -> bool {
    error.starts_with("EMBEDDING_DIM_MISMATCH:")
}

fn mark_profile_incompatible(
    conn: &Connection,
    profile_id: &str,
    reason: &str,
) -> Result<(), String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("标记索引配置不兼容失败：{e}"))?;
    let now = now_timestamp();
    let updated = tx
        .execute(
            "UPDATE rag_index_status
             SET status = 'incompatible', building_generation = NULL,
                 last_error = ?1, updated_at = ?2
             WHERE profile_id = ?3",
            params![reason, now, profile_id],
        )
        .map_err(|e| format!("标记索引配置不兼容失败：{e}"))?;
    if updated == 0 {
        return Err(index_not_ready(format!("索引配置不存在：{profile_id}")));
    }
    let active = active_profile_id_from_settings(&tx)?;
    if active.as_deref() == Some(profile_id) {
        write_managed_embedding_state(&tx, None, "local")?;
    }
    tx.commit()
        .map_err(|e| format!("提交索引配置不兼容状态失败：{e}"))?;
    Ok(())
}

fn fail_dimension_mismatch(
    conn: &Connection,
    profile_id: &str,
    error: String,
) -> Result<(), String> {
    if let Err(mark_error) = mark_profile_incompatible(conn, profile_id, &error) {
        eprintln!("标记索引配置不兼容失败：{mark_error}");
    }
    Err(error)
}

/// 余弦相似度：按范数归一化，任一侧为零向量或长度不一致时返回 0。
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    let mut norm_a = 0.0_f64;
    let mut norm_b = 0.0_f64;
    for (left, right) in a.iter().zip(b.iter()) {
        let x = f64::from(*left);
        let y = f64::from(*right);
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if !dot.is_finite() || !norm_a.is_finite() || !norm_b.is_finite() {
        return 0.0;
    }
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    let score = dot / norm_a.sqrt() / norm_b.sqrt();
    if !score.is_finite() {
        return 0.0;
    }
    score.clamp(-1.0, 1.0) as f32
}

fn resolve_query_target(conn: &Connection) -> Result<ProfileRecord, String> {
    let Some(active_profile_id) = active_profile_id_from_settings(conn)? else {
        return Err(index_not_ready(
            "尚未建立生效的本地索引，请先创建配置并完成索引构建",
        ));
    };
    let record = load_profile_record(conn, &active_profile_id)?
        .ok_or_else(|| index_not_ready(format!("生效索引配置不存在：{active_profile_id}")))?;
    if record.status.status == "incompatible" {
        return Err(index_incompatible(
            "生效索引配置与当前模型或分块参数不兼容，请先全量重建",
        ));
    }
    if !compute_is_queryable(conn, &record, Some(&active_profile_id))? {
        return Err(index_not_ready(format!(
            "当前索引不可查询（状态：{}），请先完成索引构建",
            record.status.status
        )));
    }
    Ok(record)
}

struct ChunkRow {
    id: String,
    chunk_index: i64,
    heading: String,
    content: String,
    source_kind: String,
    source_id: String,
    note_id: Option<String>,
    knowledge_point_id: Option<String>,
    course_id: Option<String>,
    embedding: Vec<u8>,
}

fn chunk_doc_key(chunk: &ChunkRow) -> String {
    format!(
        "{}:{}:{}",
        chunk.source_kind, chunk.source_id, chunk.chunk_index
    )
}

fn hit_doc_key(hit: &RetrievalHit) -> String {
    format!(
        "{}:{}:{}",
        hit.source_kind, hit.source_id, hit.chunk_index
    )
}

fn load_active_chunks(
    conn: &Connection,
    profile_id: &str,
    generation: i64,
) -> Result<Vec<ChunkRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, heading, content, source_kind, source_id,
                    note_id, knowledge_point_id, course_id, embedding, chunk_index
             FROM rag_chunks
             WHERE profile_id = ?1 AND generation = ?2
               AND (source_kind != 'note' OR EXISTS (
                   SELECT 1 FROM notes n
                   WHERE n.id = rag_chunks.source_id
                     AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)
               ))
             ORDER BY id ASC",
        )
        .map_err(|e| format!("读取索引块失败：{e}"))?;
    let rows = stmt
        .query_map(params![profile_id, generation], |row| {
            Ok(ChunkRow {
                id: row.get(0)?,
                heading: row.get(1)?,
                content: row.get(2)?,
                source_kind: row.get(3)?,
                source_id: row.get(4)?,
                note_id: row.get(5)?,
                knowledge_point_id: row.get(6)?,
                course_id: row.get(7)?,
                embedding: row.get(8)?,
                chunk_index: row.get(9)?,
            })
        })
        .map_err(|e| format!("读取索引块失败：{e}"))?;
    let mut chunks = Vec::new();
    for row in rows {
        chunks.push(row.map_err(|e| format!("读取索引块失败：{e}"))?);
    }
    Ok(chunks)
}

fn validate_query_args(query: &str, top_k: Option<i64>) -> Result<(String, i64), String> {
    let query = query.trim();
    if query.is_empty() {
        return Err(validation_error("查询内容不能为空"));
    }
    let top_k = top_k.unwrap_or(DEFAULT_TOP_K);
    if !(1..=MAX_TOP_K).contains(&top_k) {
        return Err(validation_error(format!(
            "top_k 必须在 1 到 {MAX_TOP_K} 之间"
        )));
    }
    Ok((query.to_string(), top_k))
}

fn score_profile_chunks_filtered(
    conn: &Connection,
    record: &ProfileRecord,
    query_vector: &[f32],
    expected_dim: usize,
    top_k: i64,
    started: Instant,
    filter: Option<&dyn Fn(&ChunkRow) -> bool>,
    tie_by_doc_key: bool,
) -> Result<RetrievalResult, String> {
    let profile = &record.profile;
    let chunks = load_active_chunks(conn, &profile.id, record.status.active_generation)?;
    let mut scored: Vec<(String, RetrievalHit)> = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        if let Some(filter) = filter {
            if !filter(&chunk) {
                continue;
            }
        }
        let vector = match decode_embedding_blob_with_dim(&chunk.embedding, expected_dim) {
            Ok(vector) => vector,
            Err(error) if is_dim_mismatch(&error) => {
                fail_dimension_mismatch(conn, &profile.id, error)?;
                unreachable!("fail_dimension_mismatch 总是返回错误");
            }
            Err(error) => return Err(error),
        };
        let score = cosine_similarity(query_vector, &vector);
        let key = if tie_by_doc_key {
            chunk_doc_key(&chunk)
        } else {
            chunk.id.clone()
        };
        scored.push((
            key,
            RetrievalHit {
                chunk_id: chunk.id,
                chunk_index: chunk.chunk_index,
                content: chunk.content,
                heading: chunk.heading,
                source_kind: chunk.source_kind,
                source_id: chunk.source_id,
                note_id: chunk.note_id,
                knowledge_point_id: chunk.knowledge_point_id,
                course_id: chunk.course_id,
                score,
            },
        ));
    }

    scored.sort_by(|left, right| {
        right
            .1
            .score
            .total_cmp(&left.1.score)
            .then_with(|| left.0.cmp(&right.0))
    });
    let limit = usize::try_from(top_k).unwrap_or(usize::MAX);
    scored.truncate(limit);
    let hits = scored.into_iter().map(|(_, hit)| hit).collect();

    Ok(RetrievalResult {
        profile_id: profile.id.clone(),
        model: profile.model.clone(),
        dim: profile.dim,
        stale: record.status.status == "stale",
        hits,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

fn score_profile_chunks(
    conn: &Connection,
    record: &ProfileRecord,
    query_vector: &[f32],
    expected_dim: usize,
    top_k: i64,
    started: Instant,
) -> Result<RetrievalResult, String> {
    score_profile_chunks_filtered(
        conn,
        record,
        query_vector,
        expected_dim,
        top_k,
        started,
        None,
        false,
    )
}

/// 同源向量检索：只使用生效配置与其 active_generation 的索引块。
pub fn query_index(
    conn: &Connection,
    registry: &EmbeddingEngineRegistry,
    query: &str,
    top_k: Option<i64>,
) -> Result<RetrievalResult, String> {
    let started = Instant::now();
    let (query, top_k) = validate_query_args(query, top_k)?;
    let query = query.as_str();

    let record = resolve_query_target(conn)?;
    let profile: &EmbeddingProfile = &record.profile;
    let expected_dim = usize::try_from(profile.dim)
        .map_err(|_| validation_error("索引配置维度超出范围"))?;

    let engine = match registry.prepare_profile_engine(profile) {
        Ok(engine) => engine,
        Err(error) if is_dim_mismatch(&error) => {
            fail_dimension_mismatch(conn, &profile.id, error)?;
            unreachable!("fail_dimension_mismatch 总是返回错误");
        }
        Err(error) => return Err(error),
    };

    let query_vector = {
        let mut guard = engine
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match guard.embed_query(query) {
            Ok(vector) => vector,
            Err(error) if is_dim_mismatch(&error) => {
                drop(guard);
                fail_dimension_mismatch(conn, &profile.id, error)?;
                unreachable!("fail_dimension_mismatch 总是返回错误");
            }
            Err(error) => return Err(error),
        }
    };
    if let Err(error) = validate_embedding_dimension(query_vector.len(), expected_dim) {
        fail_dimension_mismatch(conn, &profile.id, error)?;
        unreachable!("fail_dimension_mismatch 总是返回错误");
    }

    score_profile_chunks(conn, &record, &query_vector, expected_dim, top_k, started)
}

/// 云端分支查询：只使用 retrieval.cloud_profile_id 绑定且存在可用代次的云端配置。
pub fn query_cloud_branch(
    conn: &Connection,
    registry: &EmbeddingEngineRegistry,
    query: &str,
    top_k: Option<i64>,
) -> Result<RetrievalResult, String> {
    let started = Instant::now();
    let (query, top_k) = validate_query_args(query, top_k)?;
    let settings = get_backend_settings(conn)?;
    ensure_cloud_consent_and_enabled(conn)?;
    let Some(cloud_profile_id) = settings
        .retrieval
        .cloud_profile_id
        .clone()
        .filter(|id| !id.trim().is_empty())
    else {
        return Err(index_not_ready("尚未绑定可查询的云端索引配置"));
    };
    let record = load_profile_record(conn, &cloud_profile_id)?
        .ok_or_else(|| index_not_ready(format!("云端索引配置不存在：{cloud_profile_id}")))?;
    if record.status.status == "incompatible" {
        return Err(index_incompatible(
            "云端索引配置与当前模型或分块参数不兼容，请重新构建",
        ));
    }
    let provider = providers::get_inference_provider(conn, &record.profile.provider_id)?
        .ok_or_else(|| validation_error("推理配置不存在"))?;
    if provider.kind != "openai_compatible" {
        return Err(index_not_ready("云端绑定指向的索引配置不是云端配置"));
    }
    if !compute_is_queryable(conn, &record, Some(&cloud_profile_id))? {
        return Err(index_not_ready(format!(
            "云端索引不可查询（状态：{}），请先完成索引构建",
            record.status.status
        )));
    }
    let scope_filter =
        CloudQueryScopeFilter::load(conn, &record.profile.scope, &settings.privacy)?;
    let expected_dim = usize::try_from(record.profile.dim)
        .map_err(|_| validation_error("索引配置维度超出范围"))?;
    let engine = match registry.prepare_cloud_profile_engine(&record.profile, &provider) {
        Ok(engine) => engine,
        Err(error) if is_dim_mismatch(&error) => {
            fail_dimension_mismatch(conn, &cloud_profile_id, error)?;
            unreachable!("fail_dimension_mismatch 总是返回错误");
        }
        Err(error) => return Err(error),
    };
    let query_vector = {
        let mut guard = engine
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        guard.embed_query(&query)?
    };
    if let Err(error) = validate_embedding_dimension(query_vector.len(), expected_dim) {
        fail_dimension_mismatch(conn, &cloud_profile_id, error)?;
        unreachable!("fail_dimension_mismatch 总是返回错误");
    }
    let filter = |chunk: &ChunkRow| {
        scope_filter.allows_chunk(
            &chunk.source_kind,
            chunk.course_id.as_deref(),
            chunk.note_id.as_deref(),
        )
    };
    score_profile_chunks_filtered(
        conn,
        &record,
        &query_vector,
        expected_dim,
        top_k,
        started,
        Some(&filter),
        true,
    )
}

fn error_code_of(error: &str) -> String {
    if let Some((prefix, _)) = error.trim().split_once(':') {
        let prefix = prefix.trim();
        if !prefix.is_empty()
            && prefix.len() <= 64
            && prefix
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            return prefix.to_string();
        }
    }
    "EMBEDDING_FAILED".to_string()
}

struct BranchExecution {
    outcome: BranchOutcome,
    hits: Vec<RetrievalHit>,
    error: Option<String>,
}

impl BranchExecution {
    fn is_available(&self) -> bool {
        matches!(self.outcome.status.as_str(), "ok" | "empty")
    }
}

fn empty_branch_outcome(status: &str, elapsed: f64) -> BranchOutcome {
    BranchOutcome {
        status: status.to_string(),
        reason: None,
        error_code: None,
        profile_id: None,
        model: None,
        dim: None,
        hit_count: 0,
        stale: false,
        elapsed_ms: elapsed,
    }
}

fn fill_branch_profile(outcome: &mut BranchOutcome, record: &ProfileRecord) {
    outcome.profile_id = Some(record.profile.id.clone());
    outcome.model = Some(record.profile.model.clone());
    outcome.dim = Some(record.profile.dim);
    outcome.stale = record.status.status == "stale";
}

fn branch_skipped(
    reason: &str,
    error_code: Option<String>,
    record: Option<&ProfileRecord>,
    error: Option<String>,
    started: Instant,
) -> BranchExecution {
    let mut outcome = empty_branch_outcome("skipped", started.elapsed().as_secs_f64() * 1000.0);
    outcome.reason = Some(reason.to_string());
    outcome.error_code = error_code;
    if let Some(record) = record {
        fill_branch_profile(&mut outcome, record);
    }
    BranchExecution {
        outcome,
        hits: Vec::new(),
        error,
    }
}

fn branch_failed_with_reason(
    record: Option<&ProfileRecord>,
    error: String,
    reason: Option<String>,
    started: Instant,
) -> BranchExecution {
    let code = error_code_of(&error);
    let mut outcome = empty_branch_outcome("failed", started.elapsed().as_secs_f64() * 1000.0);
    outcome.reason = Some(reason.unwrap_or_else(|| code.to_ascii_lowercase()));
    outcome.error_code = Some(code);
    if let Some(record) = record {
        fill_branch_profile(&mut outcome, record);
    }
    BranchExecution {
        outcome,
        hits: Vec::new(),
        error: Some(error),
    }
}

fn branch_failed(
    record: Option<&ProfileRecord>,
    error: String,
    started: Instant,
) -> BranchExecution {
    branch_failed_with_reason(record, error, None, started)
}

fn branch_succeeded(
    record: &ProfileRecord,
    result: RetrievalResult,
    started: Instant,
) -> BranchExecution {
    let hit_count = result.hits.len() as i64;
    let mut outcome = empty_branch_outcome(
        if hit_count > 0 { "ok" } else { "empty" },
        started.elapsed().as_secs_f64() * 1000.0,
    );
    fill_branch_profile(&mut outcome, record);
    outcome.hit_count = hit_count;
    outcome.stale = result.stale;
    BranchExecution {
        outcome,
        hits: result.hits,
        error: None,
    }
}

fn mark_if_dim_mismatch(conn: &Connection, profile_id: &str, error: String) -> String {
    if is_dim_mismatch(&error) {
        let _ = fail_dimension_mismatch(conn, profile_id, error.clone());
    }
    error
}

fn normalized_note_filter(filters: Option<&RetrievalFilters>) -> Option<HashSet<String>> {
    let filters = filters?;
    if filters.note_ids.is_empty() {
        return None;
    }
    Some(
        filters
            .note_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

fn note_filter_allows_chunk(note_ids: Option<&HashSet<String>>, chunk: &ChunkRow) -> bool {
    match note_ids {
        None => true,
        Some(note_ids) => {
            chunk.source_kind == "note"
                && chunk
                    .note_id
                    .as_deref()
                    .map(|id| note_ids.contains(id))
                    .unwrap_or(false)
        }
    }
}

fn run_local_branch(
    conn: &Connection,
    registry: &EmbeddingEngineRegistry,
    query: &str,
    top_k: i64,
    note_ids: Option<&HashSet<String>>,
) -> BranchExecution {
    let started = Instant::now();
    let record = match resolve_query_target(conn) {
        Ok(record) => record,
        Err(error) => {
            let code = error_code_of(&error);
            let reason = match code.as_str() {
                "INDEX_NOT_READY" => "index_not_ready",
                "INDEX_INCOMPATIBLE" => "index_incompatible",
                _ => "index_not_ready",
            };
            return branch_skipped(reason, Some(code), None, Some(error), started);
        }
    };
    let expected_dim = match usize::try_from(record.profile.dim) {
        Ok(dim) => dim,
        Err(_) => {
            return branch_failed(
                Some(&record),
                validation_error("索引配置维度超出范围"),
                started,
            );
        }
    };
    let engine = match registry.prepare_profile_engine(&record.profile) {
        Ok(engine) => engine,
        Err(error) => {
            let error = mark_if_dim_mismatch(conn, &record.profile.id, error);
            return branch_failed(Some(&record), error, started);
        }
    };
    let query_vector = {
        let mut guard = engine
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match guard.embed_query(query) {
            Ok(vector) => vector,
            Err(error) => {
                drop(guard);
                let error = mark_if_dim_mismatch(conn, &record.profile.id, error);
                return branch_failed(Some(&record), error, started);
            }
        }
    };
    if let Err(error) = validate_embedding_dimension(query_vector.len(), expected_dim) {
        let error = mark_if_dim_mismatch(conn, &record.profile.id, error);
        return branch_failed(Some(&record), error, started);
    }
    let note_filter = |chunk: &ChunkRow| note_filter_allows_chunk(note_ids, chunk);
    match score_profile_chunks_filtered(
        conn,
        &record,
        &query_vector,
        expected_dim,
        top_k,
        started,
        Some(&note_filter),
        true,
    ) {
        Ok(result) => branch_succeeded(&record, result, started),
        Err(error) => branch_failed(Some(&record), error, started),
    }
}

fn run_cloud_branch(
    conn: &Connection,
    registry: &EmbeddingEngineRegistry,
    query: &str,
    top_k: i64,
    note_ids: Option<&HashSet<String>>,
) -> BranchExecution {
    let started = Instant::now();
    let settings = match get_backend_settings(conn) {
        Ok(settings) => settings,
        Err(error) => return branch_failed(None, error, started),
    };
    let Some(cloud_profile_id) = settings
        .retrieval
        .cloud_profile_id
        .clone()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
    else {
        return branch_skipped("not_bound", None, None, None, started);
    };
    let consent = settings
        .privacy
        .cloud_consent_at
        .as_deref()
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false);
    if !consent {
        return branch_skipped("consent_required", None, None, None, started);
    }
    if !settings.chat.cloud_enabled {
        return branch_skipped("cloud_disabled", None, None, None, started);
    }
    let record = match load_profile_record(conn, &cloud_profile_id) {
        Ok(Some(record)) => record,
        Ok(None) => {
            let error = index_not_ready(format!("云端索引配置不存在：{cloud_profile_id}"));
            return branch_skipped(
                "index_not_ready",
                Some("INDEX_NOT_READY".to_string()),
                None,
                Some(error),
                started,
            );
        }
        Err(error) => return branch_failed(None, error, started),
    };
    if record.status.status == "incompatible" {
        let error = index_incompatible("云端索引配置与当前模型或分块参数不兼容，请重新构建");
        return branch_skipped(
            "index_incompatible",
            Some("INDEX_INCOMPATIBLE".to_string()),
            Some(&record),
            Some(error),
            started,
        );
    }
    let provider = match providers::get_inference_provider(conn, &record.profile.provider_id) {
        Ok(Some(provider)) => provider,
        Ok(None) => {
            let error = index_not_ready("云端索引配置绑定的推理配置不存在");
            return branch_skipped(
                "index_not_ready",
                Some("INDEX_NOT_READY".to_string()),
                Some(&record),
                Some(error),
                started,
            );
        }
        Err(error) => return branch_failed(Some(&record), error, started),
    };
    if provider.kind != "openai_compatible" {
        let error = index_not_ready("云端绑定指向的索引配置不是云端配置");
        return branch_skipped(
            "index_not_ready",
            Some("INDEX_NOT_READY".to_string()),
            Some(&record),
            Some(error),
            started,
        );
    }
    match compute_is_queryable(conn, &record, Some(&cloud_profile_id)) {
        Ok(true) => {}
        Ok(false) => {
            let error = index_not_ready(format!(
                "云端索引不可查询（状态：{}），请先完成索引构建",
                record.status.status
            ));
            return branch_skipped(
                "index_not_ready",
                Some("INDEX_NOT_READY".to_string()),
                Some(&record),
                Some(error),
                started,
            );
        }
        Err(error) => return branch_failed(Some(&record), error, started),
    }
    let scope_filter =
        match CloudQueryScopeFilter::load(conn, &record.profile.scope, &settings.privacy) {
            Ok(filter) => filter,
            Err(error) => return branch_failed(Some(&record), error, started),
        };
    let expected_dim = match usize::try_from(record.profile.dim) {
        Ok(dim) => dim,
        Err(_) => {
            return branch_failed(
                Some(&record),
                validation_error("索引配置维度超出范围"),
                started,
            );
        }
    };
    let engine = match registry.prepare_cloud_profile_engine(&record.profile, &provider) {
        Ok(engine) => engine,
        Err(error) if error.starts_with("CREDENTIAL_NOT_FOUND:") => {
            return branch_failed_with_reason(
                Some(&record),
                error,
                Some("credential_missing".to_string()),
                started,
            );
        }
        Err(error) => {
            let error = mark_if_dim_mismatch(conn, &record.profile.id, error);
            return branch_failed(Some(&record), error, started);
        }
    };
    let query_vector = {
        let mut guard = engine
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match guard.embed_query(query) {
            Ok(vector) => vector,
            Err(error) => {
                drop(guard);
                let error = mark_if_dim_mismatch(conn, &record.profile.id, error);
                return branch_failed(Some(&record), error, started);
            }
        }
    };
    if let Err(error) = validate_embedding_dimension(query_vector.len(), expected_dim) {
        let error = mark_if_dim_mismatch(conn, &record.profile.id, error);
        return branch_failed(Some(&record), error, started);
    }
    let filter = |chunk: &ChunkRow| {
        note_filter_allows_chunk(note_ids, chunk)
            && scope_filter.allows_chunk(
                &chunk.source_kind,
                chunk.course_id.as_deref(),
                chunk.note_id.as_deref(),
            )
    };
    match score_profile_chunks_filtered(
        conn,
        &record,
        &query_vector,
        expected_dim,
        top_k,
        started,
        Some(&filter),
        true,
    ) {
        Ok(result) => branch_succeeded(&record, result, started),
        Err(error) => branch_failed(Some(&record), error, started),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RrfCandidate {
    pub doc_key: String,
    pub branch: String,
    pub rank: i64,
    pub raw_score: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RrfFusedDoc {
    pub doc_key: String,
    pub score: f64,
    pub best_rank: i64,
    pub branch_count: usize,
    pub sources: Vec<RetrievalHitSource>,
}

pub fn rrf_fuse(candidates: &[RrfCandidate]) -> Vec<RrfFusedDoc> {
    struct Agg {
        score: f64,
        best_rank: i64,
        branches: HashSet<String>,
        sources: Vec<RetrievalHitSource>,
    }
    let mut map: HashMap<String, Agg> = HashMap::new();
    for candidate in candidates {
        let contribution = 1.0 / (RRF_K + candidate.rank as f64);
        let entry = map.entry(candidate.doc_key.clone()).or_insert_with(|| Agg {
            score: 0.0,
            best_rank: candidate.rank,
            branches: HashSet::new(),
            sources: Vec::new(),
        });
        entry.score += contribution;
        entry.best_rank = entry.best_rank.min(candidate.rank);
        entry.branches.insert(candidate.branch.clone());
        entry.sources.push(RetrievalHitSource {
            branch: candidate.branch.clone(),
            rank: candidate.rank,
            raw_score: candidate.raw_score,
            rrf_contribution: Some(contribution),
        });
    }
    let mut docs: Vec<RrfFusedDoc> = map
        .into_iter()
        .map(|(doc_key, mut agg)| {
            let branch_count = agg.branches.len();
            agg.sources.sort_by(|left, right| {
                let order = |branch: &str| match branch {
                    "local" => 0,
                    "cloud" => 1,
                    _ => 2,
                };
                order(&left.branch)
                    .cmp(&order(&right.branch))
                    .then_with(|| left.rank.cmp(&right.rank))
            });
            RrfFusedDoc {
                doc_key,
                score: agg.score,
                best_rank: agg.best_rank,
                branch_count,
                sources: agg.sources,
            }
        })
        .collect();
    docs.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.best_rank.cmp(&right.best_rank))
            .then_with(|| right.branch_count.cmp(&left.branch_count))
            .then_with(|| left.doc_key.cmp(&right.doc_key))
    });
    docs
}

fn branch_degraded_reason(branch: &BranchExecution) -> Option<String> {
    if branch.is_available() {
        return None;
    }
    if branch.outcome.status == "failed" {
        branch
            .outcome
            .error_code
            .clone()
            .or_else(|| branch.outcome.reason.clone())
    } else {
        branch
            .outcome
            .reason
            .clone()
            .or_else(|| branch.outcome.error_code.clone())
    }
}

fn push_degraded_reason(reasons: &mut Vec<String>, reason: &str) {
    if !reason.trim().is_empty() && !reasons.iter().any(|existing| existing == reason) {
        reasons.push(reason.to_string());
    }
}

fn choose_overall_error(local: &BranchExecution, cloud: &BranchExecution) -> String {
    local
        .error
        .clone()
        .or_else(|| cloud.error.clone())
        .unwrap_or_else(|| index_not_ready("本地与云端索引均不可用"))
}

fn ordered_route_hits(
    primary: &BranchExecution,
    primary_branch: &str,
    secondary: Option<(&BranchExecution, &str)>,
) -> Vec<RetrievalRouteHit> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut hits: Vec<RetrievalRouteHit> = Vec::new();
    let mut append = |execution: &BranchExecution, branch: &str| {
        for (index, hit) in execution.hits.iter().enumerate() {
            let doc_key = hit_doc_key(hit);
            if !seen.insert(doc_key) {
                continue;
            }
            hits.push(RetrievalRouteHit {
                chunk_id: hit.chunk_id.clone(),
                chunk_index: hit.chunk_index,
                content: hit.content.clone(),
                heading: hit.heading.clone(),
                source_kind: hit.source_kind.clone(),
                source_id: hit.source_id.clone(),
                note_id: hit.note_id.clone(),
                knowledge_point_id: hit.knowledge_point_id.clone(),
                course_id: hit.course_id.clone(),
                score: hit.score,
                stale: execution.outcome.stale,
                sources: vec![RetrievalHitSource {
                    branch: branch.to_string(),
                    rank: index as i64 + 1,
                    raw_score: hit.score,
                    rrf_contribution: None,
                }],
            });
        }
    };
    append(primary, primary_branch);
    if let Some((execution, branch)) = secondary {
        append(execution, branch);
    }
    hits
}

fn hybrid_route_hits(
    local: &BranchExecution,
    cloud: &BranchExecution,
) -> Vec<RetrievalRouteHit> {
    let mut candidates = Vec::new();
    let mut meta: HashMap<String, RetrievalHit> = HashMap::new();
    for (branch, execution) in [("local", local), ("cloud", cloud)] {
        if !execution.is_available() {
            continue;
        }
        for (index, hit) in execution.hits.iter().enumerate() {
            let doc_key = hit_doc_key(hit);
            candidates.push(RrfCandidate {
                doc_key: doc_key.clone(),
                branch: branch.to_string(),
                rank: index as i64 + 1,
                raw_score: hit.score,
            });
            meta.entry(doc_key).or_insert_with(|| hit.clone());
        }
    }
    rrf_fuse(&candidates)
        .into_iter()
        .filter_map(|fused| {
            let hit = meta.get(&fused.doc_key)?.clone();
            let stale = fused.sources.iter().any(|source| {
                if source.branch == "local" {
                    local.outcome.stale
                } else {
                    cloud.outcome.stale
                }
            });
            Some(RetrievalRouteHit {
                chunk_id: hit.chunk_id,
                chunk_index: hit.chunk_index,
                content: hit.content,
                heading: hit.heading,
                source_kind: hit.source_kind,
                source_id: hit.source_id,
                note_id: hit.note_id,
                knowledge_point_id: hit.knowledge_point_id,
                course_id: hit.course_id,
                score: fused.score as f32,
                stale,
                sources: fused.sources,
            })
        })
        .collect()
}

fn load_note_tags_for_filter(
    conn: &Connection,
) -> Result<HashMap<String, HashSet<String>>, String> {
    let mut stmt = conn
        .prepare("SELECT note_id, tag_id FROM note_tags")
        .map_err(|e| format!("读取笔记标签失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取笔记标签失败：{e}"))?;
    let mut map: HashMap<String, HashSet<String>> = HashMap::new();
    for row in rows {
        let (note_id, tag_id) = row.map_err(|e| format!("读取笔记标签失败：{e}"))?;
        map.entry(note_id).or_default().insert(tag_id);
    }
    Ok(map)
}

fn apply_route_filters(
    conn: &Connection,
    hits: Vec<RetrievalRouteHit>,
    filters: Option<&RetrievalFilters>,
) -> Result<Vec<RetrievalRouteHit>, String> {
    let Some(filters) = filters else {
        return Ok(hits);
    };
    let course_ids: Option<HashSet<String>> = if filters.course_ids.is_empty() {
        None
    } else {
        Some(filters.course_ids.iter().cloned().collect())
    };
    let point_ids: Option<HashSet<String>> = if filters.knowledge_point_ids.is_empty() {
        None
    } else {
        Some(filters.knowledge_point_ids.iter().cloned().collect())
    };
    let tag_ids: Option<HashSet<String>> = if filters.tag_ids.is_empty() {
        None
    } else {
        Some(filters.tag_ids.iter().cloned().collect())
    };
    let note_ids: Option<HashSet<String>> = if filters.note_ids.is_empty() {
        None
    } else {
        Some(
            filters
                .note_ids
                .iter()
                .map(|id| id.trim())
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .collect(),
        )
    };
    let note_tags = if tag_ids.is_some() {
        Some(load_note_tags_for_filter(conn)?)
    } else {
        None
    };
    let min_similarity = filters.min_similarity;
    let kept = hits
        .into_iter()
        .filter(|hit| {
            if let Some(course_ids) = &course_ids {
                let matched = hit
                    .course_id
                    .as_deref()
                    .map(|id| course_ids.contains(id))
                    .unwrap_or(false);
                if !matched {
                    return false;
                }
            }
            if let Some(point_ids) = &point_ids {
                let matched = hit
                    .knowledge_point_id
                    .as_deref()
                    .map(|id| point_ids.contains(id))
                    .unwrap_or(false);
                if !matched {
                    return false;
                }
            }
            if let Some(note_ids) = &note_ids {
                let matched = hit.source_kind == "note"
                    && hit
                        .note_id
                        .as_deref()
                        .map(|id| note_ids.contains(id))
                        .unwrap_or(false);
                if !matched {
                    return false;
                }
            }
            if let (Some(tag_ids), Some(note_tags)) = (&tag_ids, &note_tags) {
                let matched = hit.source_kind == "note"
                    && hit
                        .note_id
                        .as_deref()
                        .and_then(|id| note_tags.get(id))
                        .map(|tags| tags.iter().any(|tag| tag_ids.contains(tag)))
                        .unwrap_or(false);
                if !matched {
                    return false;
                }
            }
            if let Some(threshold) = min_similarity {
                if !hit.sources.iter().any(|source| source.raw_score >= threshold) {
                    return false;
                }
            }
            true
        })
        .collect();
    Ok(kept)
}

pub fn query_retrieval(
    conn: &Connection,
    registry: &EmbeddingEngineRegistry,
    query: &str,
    top_k: Option<i64>,
    routing: Option<&str>,
    filters: Option<&RetrievalFilters>,
) -> Result<RetrievalRouteResult, String> {
    let started = Instant::now();
    let (query, top_k) = validate_query_args(query, top_k)?;
    if let Some(filters) = filters {
        if let Some(min_similarity) = filters.min_similarity {
            if !min_similarity.is_finite() || !(-1.0..=1.0).contains(&min_similarity) {
                return Err(validation_error(
                    "filters.min_similarity 必须是 [-1, 1] 内的有限数",
                ));
            }
        }
    }
    let settings = get_backend_settings(conn)?;
    let requested_routing = match routing {
        Some(raw) => raw.trim().to_string(),
        None => settings.retrieval.routing.trim().to_string(),
    };
    if !VALID_ROUTINGS.contains(&requested_routing.as_str()) {
        return Err(validation_error(format!(
            "未知的检索路由：{requested_routing}"
        )));
    }
    let note_ids = normalized_note_filter(filters);
    let local = run_local_branch(conn, registry, &query, top_k, note_ids.as_ref());
    let cloud = run_cloud_branch(conn, registry, &query, top_k, note_ids.as_ref());
    let mut degraded_reasons: Vec<String> = Vec::new();
    let hits = if requested_routing == "hybrid" {
        if !local.is_available() && !cloud.is_available() {
            return Err(choose_overall_error(&local, &cloud));
        }
        for branch in [&local, &cloud] {
            if let Some(reason) = branch_degraded_reason(branch) {
                push_degraded_reason(&mut degraded_reasons, &reason);
            }
        }
        hybrid_route_hits(&local, &cloud)
    } else if requested_routing == "local_first" {
        if !local.is_available() && !cloud.is_available() {
            return Err(choose_overall_error(&local, &cloud));
        }
        if local.is_available() {
            if cloud.is_available() {
                if cloud.outcome.status == "empty" {
                    push_degraded_reason(&mut degraded_reasons, "cloud_empty");
                }
            } else if let Some(reason) = branch_degraded_reason(&cloud) {
                push_degraded_reason(&mut degraded_reasons, &reason);
            }
            ordered_route_hits(
                &local,
                "local",
                if cloud.is_available() {
                    Some((&cloud, "cloud"))
                } else {
                    None
                },
            )
        } else {
            if let Some(reason) = branch_degraded_reason(&local) {
                push_degraded_reason(&mut degraded_reasons, &reason);
            }
            if cloud.outcome.status == "empty" {
                push_degraded_reason(&mut degraded_reasons, "cloud_empty");
            }
            ordered_route_hits(&cloud, "cloud", None)
        }
    } else {
        if !local.is_available() && !cloud.is_available() {
            return Err(choose_overall_error(&local, &cloud));
        }
        if cloud.is_available() && cloud.outcome.status != "empty" {
            if !local.is_available() {
                if let Some(reason) = branch_degraded_reason(&local) {
                    push_degraded_reason(&mut degraded_reasons, &reason);
                }
            }
            ordered_route_hits(
                &cloud,
                "cloud",
                if local.is_available() {
                    Some((&local, "local"))
                } else {
                    None
                },
            )
        } else if cloud.is_available() {
            push_degraded_reason(&mut degraded_reasons, "cloud_empty");
            if local.is_available() {
                ordered_route_hits(&local, "local", None)
            } else {
                if let Some(reason) = branch_degraded_reason(&local) {
                    push_degraded_reason(&mut degraded_reasons, &reason);
                }
                Vec::new()
            }
        } else {
            if let Some(reason) = branch_degraded_reason(&cloud) {
                push_degraded_reason(&mut degraded_reasons, &reason);
            }
            ordered_route_hits(&local, "local", None)
        }
    };
    let mut hits = apply_route_filters(conn, hits, filters)?;
    let limit = usize::try_from(top_k).unwrap_or(usize::MAX);
    let cap = if requested_routing == "hybrid" {
        limit
    } else {
        limit.saturating_mul(2)
    };
    hits.truncate(cap);
    let effective_routing = requested_routing.clone();
    Ok(RetrievalRouteResult {
        requested_routing,
        effective_routing,
        degraded: !degraded_reasons.is_empty(),
        degraded_reasons,
        branches: RetrievalRouteBranches {
            local: local.outcome,
            cloud: cloud.outcome,
        },
        hits,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;
    use rusqlite::OptionalExtension;
    use crate::models::rag::CreateEmbeddingProfileInput;
    use crate::rag::embedding::{EmbeddingEngine, SharedEmbeddingEngine, encode_embedding_blob};
    use crate::rag::profiles::create_embedding_profile;
    use crate::rag::settings::{ensure_defaults, get_backend_settings};
    use uuid::Uuid;

    struct FixedEngine {
        model_id: String,
        dimension: usize,
        query_vector: Vec<f32>,
        query_calls: Arc<AtomicUsize>,
    }

    impl FixedEngine {
        fn new(model_id: &str, dimension: usize, query_vector: Vec<f32>) -> Self {
            Self {
                model_id: model_id.to_string(),
                dimension,
                query_vector,
                query_calls: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    impl EmbeddingEngine for FixedEngine {
        fn model_id(&self) -> &str {
            &self.model_id
        }

        fn dimension(&self) -> usize {
            self.dimension
        }

        fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            Ok(vec![self.query_vector.clone(); texts.len()])
        }

        fn embed_query(&mut self, _query: &str) -> Result<Vec<f32>, String> {
            self.query_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.query_vector.clone())
        }
    }

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("初始化默认设置失败");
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
        conn
    }

    fn create_profile(
        conn: &mut Connection,
        label: &str,
        model: &str,
        dim: i64,
    ) -> EmbeddingProfile {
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
             SET status = ?1, active_generation = ?2, building_generation = ?3,
                 chunk_count = ?4, last_indexed_at = '2026-01-02T00:00:00Z',
                 last_error = NULL, updated_at = '2026-01-02T00:00:00Z'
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

    fn set_active(conn: &Connection, profile_id: &str) {
        write_managed_embedding_state(conn, Some(profile_id), "local")
            .expect("设置生效配置失败");
    }

    fn insert_note_chunk(
        conn: &Connection,
        profile_id: &str,
        generation: i64,
        chunk_id: &str,
        chunk_index: i64,
        heading: &str,
        content: &str,
        vector: &[f32],
    ) {
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id,
                 knowledge_point_id, course_id, chunk_index, heading, content,
                 content_hash, embedding, token_count, updated_at)
             VALUES (?1, ?2, ?3, 'note', 'n1', 'n1', 'kp1', 'c1', ?4, ?5, ?6, ?7, ?8, 1,
                     '2026-01-02T00:00:00Z')",
            params![
                chunk_id,
                profile_id,
                generation,
                chunk_index,
                heading,
                content,
                format!("hash-{chunk_id}"),
                encode_embedding_blob(vector)
            ],
        )
        .expect("写入测试索引块失败");
    }

    fn missing_registry() -> EmbeddingEngineRegistry {
        EmbeddingEngineRegistry::with_env_override(
            Some(PathBuf::from(format!(
                "kgn-retrieval-missing-{}",
                Uuid::new_v4()
            ))),
            None,
            None,
        )
    }

    fn register_fixed(
        registry: &EmbeddingEngineRegistry,
        profile: &EmbeddingProfile,
        dimension: usize,
        query_vector: Vec<f32>,
        unchecked: bool,
    ) -> Arc<AtomicUsize> {
        let engine = FixedEngine::new(&profile.model, dimension, query_vector);
        let calls = Arc::clone(&engine.query_calls);
        let boxed: SharedEmbeddingEngine =
            Arc::new(Mutex::new(Box::new(engine) as Box<dyn EmbeddingEngine>));
        if unchecked {
            registry
                .register_engine_unchecked(profile, boxed)
                .expect("注册测试引擎失败");
        } else {
            registry
                .register_engine(profile, boxed)
                .expect("注册测试引擎失败");
        }
        calls
    }

    #[test]
    fn cosine_similarity_handles_norms_and_zero_vectors() {
        assert!((cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!((cosine_similarity(&[1.0, 0.0], &[2.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!((cosine_similarity(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-6);
        assert_eq!(cosine_similarity(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert_eq!(cosine_similarity(&[1.0, 0.0], &[0.0, 0.0]), 0.0);
        assert_eq!(cosine_similarity(&[1.0], &[1.0, 0.0]), 0.0);
    }

    #[test]
    fn ranking_is_stable_by_score_desc_and_chunk_id_asc() {
        let mut conn = setup();
        let profile = create_profile(&mut conn, "测试索引", "mock-local", 4);
        force_status(&conn, &profile.id, "ready", 1, None, 6);
        set_active(&conn, &profile.id);

        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-c",
            0,
            "h",
            "内容C",
            &[0.0, 0.0, 1.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-b",
            1,
            "h",
            "内容B",
            &[1.0, 0.0, 0.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-a",
            2,
            "h",
            "内容A",
            &[1.0, 0.0, 0.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-d",
            3,
            "h",
            "内容D",
            &[2.0, 0.0, 0.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-e",
            4,
            "h",
            "内容E",
            &[0.0, 0.0, 0.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-f",
            5,
            "h",
            "内容F",
            &[-1.0, 0.0, 0.0, 0.0],
        );

        let registry = missing_registry();
        let calls = register_fixed(&registry, &profile, 4, vec![1.0, 0.0, 0.0, 0.0], false);

        let result = query_index(&conn, &registry, "查询", Some(3)).expect("查询应成功");
        assert_eq!(result.profile_id, profile.id);
        assert_eq!(result.model, "mock-local");
        assert_eq!(result.dim, 4);
        assert!(!result.stale);
        assert!(result.elapsed_ms >= 0.0);
        let ids: Vec<&str> = result
            .hits
            .iter()
            .map(|hit| hit.chunk_id.as_str())
            .collect();
        assert_eq!(ids, vec!["chunk-a", "chunk-b", "chunk-d"]);
        assert!(result
            .hits
            .iter()
            .all(|hit| (hit.score - 1.0).abs() < 1e-6));
        let first = &result.hits[0];
        assert_eq!(first.content, "内容A");
        assert_eq!(first.heading, "h");
        assert_eq!(first.source_kind, "note");
        assert_eq!(first.source_id, "n1");
        assert_eq!(first.note_id.as_deref(), Some("n1"));
        assert_eq!(first.knowledge_point_id.as_deref(), Some("kp1"));
        assert_eq!(first.course_id.as_deref(), Some("c1"));

        let default_result =
            query_index(&conn, &registry, "查询", None).expect("默认 top_k 查询应成功");
        let ids: Vec<&str> = default_result
            .hits
            .iter()
            .map(|hit| hit.chunk_id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["chunk-a", "chunk-b", "chunk-d", "chunk-c", "chunk-e"],
            "并列应按 chunk_id 升序，默认取前 5"
        );
        assert_eq!(default_result.hits[3].score, 0.0);
        assert_eq!(default_result.hits[4].score, 0.0);

        let max_result =
            query_index(&conn, &registry, "查询", Some(20)).expect("top_k=20 应成功");
        assert_eq!(max_result.hits.len(), 6);
        assert_eq!(max_result.hits[5].chunk_id, "chunk-f");
        assert!((max_result.hits[5].score + 1.0).abs() < 1e-6);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            3,
            "每次查询只编码一次查询文本"
        );
    }

    #[test]
    fn query_only_hits_active_profile_and_active_generation() {
        let mut conn = setup();
        let profile_a = create_profile(&mut conn, "配置 A", "mock-local", 4);
        let profile_b = create_profile(&mut conn, "配置 B", "mock-local", 4);
        force_status(&conn, &profile_a.id, "ready", 1, None, 2);
        force_status(&conn, &profile_b.id, "ready", 1, None, 1);
        set_active(&conn, &profile_a.id);

        insert_note_chunk(
            &conn,
            &profile_a.id,
            1,
            "a-current",
            0,
            "A",
            "当前代",
            &[1.0, 0.0, 0.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile_a.id,
            2,
            "a-old-generation",
            0,
            "A",
            "旧代",
            &[1.0, 0.0, 0.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile_b.id,
            1,
            "b-other-profile",
            0,
            "B",
            "另一配置",
            &[1.0, 0.0, 0.0, 0.0],
        );
        insert_note_chunk(
            &conn,
            &profile_a.id,
            1,
            "a-current-2",
            1,
            "A",
            "当前代2",
            &[0.0, 1.0, 0.0, 0.0],
        );

        let registry = missing_registry();
        register_fixed(&registry, &profile_a, 4, vec![1.0, 0.0, 0.0, 0.0], false);

        let result = query_index(&conn, &registry, "查询", Some(20)).expect("查询应成功");
        assert_eq!(result.profile_id, profile_a.id);
        let ids: Vec<&str> = result
            .hits
            .iter()
            .map(|hit| hit.chunk_id.as_str())
            .collect();
        assert_eq!(ids, vec!["a-current", "a-current-2"]);
        assert!(!ids.contains(&"a-old-generation"));
        assert!(!ids.contains(&"b-other-profile"));

        force_status(&conn, &profile_a.id, "building", 1, Some(2), 2);
        let building_result =
            query_index(&conn, &registry, "查询", Some(2)).expect("重建中旧代应可查询");
        assert_eq!(building_result.hits.len(), 2);
        assert_eq!(building_result.hits[0].chunk_id, "a-current");
        assert!(!building_result.stale);
    }

    #[test]
    fn stale_status_is_reported_and_unavailable_states_are_rejected() {
        let mut conn = setup();
        let profile = create_profile(&mut conn, "测试索引", "mock-local", 4);
        force_status(&conn, &profile.id, "ready", 1, None, 1);
        set_active(&conn, &profile.id);
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-a",
            0,
            "h",
            "内容",
            &[1.0, 0.0, 0.0, 0.0],
        );
        let registry = missing_registry();
        register_fixed(&registry, &profile, 4, vec![1.0, 0.0, 0.0, 0.0], false);

        let ready = query_index(&conn, &registry, "查询", None).expect("ready 查询应成功");
        assert!(!ready.stale);
        assert_eq!(ready.hits.len(), 1);

        force_status(&conn, &profile.id, "stale", 1, None, 1);
        let stale = query_index(&conn, &registry, "查询", None).expect("stale 查询应成功");
        assert!(stale.stale);
        assert_eq!(stale.hits.len(), 1);

        force_status(&conn, &profile.id, "incompatible", 1, None, 1);
        let error = query_index(&conn, &registry, "查询", None).expect_err("incompatible 应拒绝");
        assert!(error.starts_with("INDEX_INCOMPATIBLE:"), "{error}");

        force_status(&conn, &profile.id, "ready", 0, None, 0);
        let error = query_index(&conn, &registry, "查询", None).expect_err("无可用代次应拒绝");
        assert!(error.starts_with("INDEX_NOT_READY:"), "{error}");

        let mut empty_conn = setup();
        let empty_profile = create_profile(&mut empty_conn, "空索引", "mock-local", 4);
        force_status(&empty_conn, &empty_profile.id, "ready", 1, None, 0);
        set_active(&empty_conn, &empty_profile.id);
        let error =
            query_index(&empty_conn, &registry, "查询", None).expect_err("空索引应返回未就绪");
        assert!(error.starts_with("INDEX_NOT_READY:"), "{error}");

        write_managed_embedding_state(&empty_conn, None, "local").expect("清空生效配置失败");
        let error =
            query_index(&empty_conn, &registry, "查询", None).expect_err("无生效配置应返回未就绪");
        assert!(error.starts_with("INDEX_NOT_READY:"), "{error}");
    }

    #[test]
    fn query_arguments_are_validated() {
        let mut conn = setup();
        let profile = create_profile(&mut conn, "测试索引", "mock-local", 4);
        force_status(&conn, &profile.id, "ready", 1, None, 1);
        set_active(&conn, &profile.id);
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-a",
            0,
            "h",
            "内容",
            &[1.0, 0.0, 0.0, 0.0],
        );
        let registry = missing_registry();
        register_fixed(&registry, &profile, 4, vec![1.0, 0.0, 0.0, 0.0], false);

        for bad_top_k in [0, -1, 21] {
            let error = query_index(&conn, &registry, "查询", Some(bad_top_k))
                .expect_err("top_k 越界应拒绝");
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        }
        let error = query_index(&conn, &registry, "   ", None).expect_err("空查询应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        assert!(query_index(&conn, &registry, "查询", Some(1)).is_ok());
        assert!(query_index(&conn, &registry, "查询", Some(20)).is_ok());
    }

    #[test]
    fn dimension_mismatch_marks_incompatible_and_clears_active_profile() {
        let mut conn = setup();
        let profile = create_profile(&mut conn, "测试索引", "mock-local", 4);
        force_status(&conn, &profile.id, "ready", 1, None, 1);
        set_active(&conn, &profile.id);
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-a",
            0,
            "h",
            "内容",
            &[1.0, 0.0, 0.0, 0.0],
        );

        let registry = missing_registry();
        register_fixed(&registry, &profile, 3, vec![1.0, 0.0, 0.0], true);

        let error = query_index(&conn, &registry, "查询", None).expect_err("维度不一致应拒绝");
        assert!(error.starts_with("EMBEDDING_DIM_MISMATCH:"), "{error}");
        let status: String = conn
            .query_row(
                "SELECT status FROM rag_index_status WHERE profile_id = ?1",
                [&profile.id],
                |row| row.get(0),
            )
            .expect("读取状态失败");
        assert_eq!(status, "incompatible");
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.embedding.active_profile_id, None);
        assert_eq!(settings.embedding.mode, "local");
        let chunks: i64 = conn
            .query_row("SELECT COUNT(*) FROM rag_chunks", [], |row| row.get(0))
            .expect("统计块失败");
        assert_eq!(chunks, 1, "维度不一致不得删除索引数据");
        let next =
            query_index(&conn, &registry, "查询", None).expect_err("清空生效配置后不可查询");
        assert!(next.starts_with("INDEX_NOT_READY:"), "{next}");

        let mut second = setup();
        let second_profile = create_profile(&mut second, "输出维度错误", "mock-local", 4);
        force_status(&second, &second_profile.id, "stale", 1, Some(2), 1);
        set_active(&second, &second_profile.id);
        insert_note_chunk(
            &second,
            &second_profile.id,
            1,
            "chunk-b",
            0,
            "h",
            "内容",
            &[1.0, 0.0, 0.0, 0.0],
        );
        let second_registry = missing_registry();
        register_fixed(
            &second_registry,
            &second_profile,
            4,
            vec![1.0, 0.0, 0.0],
            false,
        );
        let error = query_index(&second, &second_registry, "查询", None)
            .expect_err("输出维度不一致应拒绝");
        assert!(error.starts_with("EMBEDDING_DIM_MISMATCH:"), "{error}");
        let status: String = second
            .query_row(
                "SELECT status FROM rag_index_status WHERE profile_id = ?1",
                [&second_profile.id],
                |row| row.get(0),
            )
            .expect("读取状态失败");
        assert_eq!(status, "incompatible");
        let active = active_profile_id_from_settings(&second).expect("读取生效配置失败");
        assert_eq!(active, None);
    }

    #[test]
    fn missing_model_returns_error_without_changing_index_state() {
        let mut conn = setup();
        let profile = create_profile(&mut conn, "缺失模型", "missing-model", 4);
        force_status(&conn, &profile.id, "ready", 1, None, 1);
        set_active(&conn, &profile.id);
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-a",
            0,
            "h",
            "内容",
            &[1.0, 0.0, 0.0, 0.0],
        );

        let registry = missing_registry();
        let error = query_index(&conn, &registry, "查询", None).expect_err("模型缺失应返回错误");
        assert!(error.starts_with("MODEL_NOT_FOUND:"), "{error}");
        let status: String = conn
            .query_row(
                "SELECT status FROM rag_index_status WHERE profile_id = ?1",
                [&profile.id],
                |row| row.get(0),
            )
            .expect("读取状态失败");
        assert_eq!(status, "ready");
        let active = active_profile_id_from_settings(&conn).expect("读取生效配置失败");
        assert_eq!(active.as_deref(), Some(profile.id.as_str()));
        let chunk_exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM rag_chunks WHERE id = 'chunk-a'",
                [],
                |row| row.get(0),
            )
            .optional()
            .expect("读取块失败");
        assert_eq!(chunk_exists, Some(1));
    }

    use crate::rag::cloud_embedding::ScriptedCloudHttpTransport;
    use crate::rag::credentials::{CredentialStore, MemoryCredentialStore};
    use crate::rag::settings::{grant_cloud_consent, revoke_cloud_consent, update_backend_settings};
    use serde_json::json;

    #[allow(clippy::type_complexity)]
    fn setup_route_env(
        secret: Option<&str>,
        scope: &str,
        local_vector: Vec<f32>,
    ) -> (
        Connection,
        EmbeddingProfile,
        EmbeddingProfile,
        EmbeddingEngineRegistry,
        Arc<ScriptedCloudHttpTransport>,
    ) {
        let mut conn = setup();
        let local = create_profile(&mut conn, "本地路由配置", "mock-local", 4);
        force_status(&conn, &local.id, "ready", 1, None, 0);
        set_active(&conn, &local.id);
        let now = "2026-01-01T00:00:00Z";
        let api_key_ref = "key-ref-cloud";
        conn.execute(
            "INSERT INTO inference_providers
                (id, kind, label, base_url, model, api_key_ref, capabilities,
                 timeout_ms, enabled, is_builtin, created_at, updated_at)
             VALUES ('prov-cloud', 'openai_compatible', '测试云端',
                     'https://api.example.test/v1', 'cloud-model', ?1, '{}',
                     1000, 1, 0, ?2, ?2)",
            params![api_key_ref, now],
        )
        .expect("写入云端提供方失败");
        let cloud = EmbeddingProfile {
            id: "cloud-profile".to_string(),
            provider_id: "prov-cloud".to_string(),
            label: "云端配置".to_string(),
            model: "cloud-model".to_string(),
            dim: 4,
            normalize: true,
            chunk_size: 100,
            chunk_overlap: 0,
            scope: scope.to_string(),
            created_at: now.to_string(),
            updated_at: now.to_string(),
        };
        conn.execute(
            "INSERT INTO embedding_profiles
                (id, provider_id, label, model, dim, normalize, chunk_size,
                 chunk_overlap, scope, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, ?9, ?9)",
            params![
                cloud.id,
                cloud.provider_id,
                cloud.label,
                cloud.model,
                cloud.dim,
                cloud.chunk_size,
                cloud.chunk_overlap,
                cloud.scope,
                now
            ],
        )
        .expect("写入云端配置失败");
        conn.execute(
            "INSERT INTO rag_index_status
                (profile_id, status, active_generation, building_generation,
                 chunk_count, last_indexed_at, last_error, updated_at)
             VALUES (?1, 'ready', 1, NULL, 0, '2026-01-02T00:00:00Z', NULL,
                     '2026-01-02T00:00:00Z')",
            [&cloud.id],
        )
        .expect("写入云端状态失败");
        grant_cloud_consent(&mut conn).expect("授权云端失败");
        update_backend_settings(&mut conn, &json!({ "chat": { "cloud_enabled": true } }))
            .expect("启用云端失败");
        crate::rag::settings::write_managed_retrieval_cloud_profile(&conn, Some(&cloud.id))
            .expect("绑定云端失败");
        let store: Arc<dyn CredentialStore> = match secret {
            Some(secret) => Arc::new(
                MemoryCredentialStore::new().with_secret(api_key_ref, secret),
            ),
            None => Arc::new(MemoryCredentialStore::new()),
        };
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        transport.set_echo_dim(4);
        let registry = missing_registry().with_cloud(store, transport.clone());
        register_fixed(&registry, &local, 4, local_vector, false);
        (conn, local, cloud, registry, transport)
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_route_chunk(
        conn: &Connection,
        profile_id: &str,
        chunk_id: &str,
        source_kind: &str,
        source_id: &str,
        note_id: Option<&str>,
        point_id: Option<&str>,
        course_id: Option<&str>,
        chunk_index: i64,
        content: &str,
        vector: &[f32],
    ) {
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id,
                 knowledge_point_id, course_id, chunk_index, heading, content,
                 content_hash, embedding, token_count, updated_at)
             VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, 'h', ?9, ?10, ?11, 1,
                     '2026-01-02T00:00:00Z')",
            params![
                chunk_id,
                profile_id,
                source_kind,
                source_id,
                note_id,
                point_id,
                course_id,
                chunk_index,
                content,
                format!("hash-{chunk_id}"),
                encode_embedding_blob(vector)
            ],
        )
        .expect("写入路由索引块失败");
    }

    fn push_cloud_query(transport: &ScriptedCloudHttpTransport, vector: Vec<f32>) {
        transport.push_vectors(&[vector]);
    }

    fn insert_filter_fixture(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c2', '操作系统', '课程二', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp2', 'c2', NULL, '进程', '进程定义', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n2', 'kp2', '进程笔记', '进程正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO tags (id, name) VALUES ('t1', '标签一'), ('t2', '标签二');
            INSERT INTO note_tags (note_id, tag_id) VALUES ('n1', 't1'), ('n2', 't2');
            ",
        )
        .expect("写入过滤测试数据失败");
    }

    #[test]
    fn rrf_fuse_exact_scores_tie_order_missing_branch_and_duplicate_docs() {
        assert_eq!(RRF_K, 60.0);
        let candidates = vec![
            RrfCandidate {
                doc_key: "note:n1:0".to_string(),
                branch: "local".to_string(),
                rank: 1,
                raw_score: 0.9,
            },
            RrfCandidate {
                doc_key: "note:n1:0".to_string(),
                branch: "cloud".to_string(),
                rank: 2,
                raw_score: 0.7,
            },
            RrfCandidate {
                doc_key: "note:n2:0".to_string(),
                branch: "local".to_string(),
                rank: 2,
                raw_score: 0.8,
            },
            RrfCandidate {
                doc_key: "note:n3:0".to_string(),
                branch: "cloud".to_string(),
                rank: 1,
                raw_score: 0.85,
            },
            RrfCandidate {
                doc_key: "note:n4:0".to_string(),
                branch: "cloud".to_string(),
                rank: 3,
                raw_score: 0.5,
            },
        ];
        let fused = rrf_fuse(&candidates);
        let keys: Vec<&str> = fused.iter().map(|doc| doc.doc_key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["note:n1:0", "note:n3:0", "note:n2:0", "note:n4:0"],
            "同分按最佳 rank、分支数、doc_key 稳定排序"
        );
        let merged = &fused[0];
        assert!((merged.score - (1.0 / 61.0 + 1.0 / 62.0)).abs() < 1e-12);
        assert_eq!(merged.best_rank, 1);
        assert_eq!(merged.branch_count, 2);
        assert_eq!(merged.sources.len(), 2);
        assert_eq!(merged.sources[0].branch, "local");
        assert_eq!(merged.sources[0].rank, 1);
        assert_eq!(merged.sources[0].raw_score, 0.9);
        assert!((merged.sources[0].rrf_contribution.unwrap() - 1.0 / 61.0).abs() < 1e-12);
        assert_eq!(merged.sources[1].branch, "cloud");
        assert_eq!(merged.sources[1].rank, 2);
        assert!((merged.sources[1].rrf_contribution.unwrap() - 1.0 / 62.0).abs() < 1e-12);

        assert!((fused[1].score - 1.0 / 61.0).abs() < 1e-12);
        assert_eq!(fused[1].sources.len(), 1);
        assert_eq!(fused[1].sources[0].branch, "cloud");
        assert!((fused[2].score - 1.0 / 62.0).abs() < 1e-12);
        assert_eq!(fused[2].sources.len(), 1, "缺失一路只累加一路");
        assert_eq!(fused[2].sources[0].branch, "local");
        assert_eq!(fused[3].best_rank, 3);

        let duplicate_chunk_index = vec![
            RrfCandidate {
                doc_key: "note:n1:0".to_string(),
                branch: "local".to_string(),
                rank: 1,
                raw_score: 0.8,
            },
            RrfCandidate {
                doc_key: "note:n1:1".to_string(),
                branch: "cloud".to_string(),
                rank: 1,
                raw_score: 0.8,
            },
        ];
        let fused = rrf_fuse(&duplicate_chunk_index);
        assert_eq!(fused.len(), 2, "不同 chunk_index 视为不同文档");
        assert_eq!(fused[0].doc_key, "note:n1:0");
        assert_eq!(fused[1].doc_key, "note:n1:1");
        assert_eq!(fused[0].branch_count, 1);
    }

    #[test]
    fn rrf_fuse_exact_ties_break_by_best_rank_branch_count_and_doc_key() {
        let candidates = vec![
            RrfCandidate {
                doc_key: "doc:single-branch".to_string(),
                branch: "local".to_string(),
                rank: 1,
                raw_score: 0.9,
            },
            RrfCandidate {
                doc_key: "doc:single-branch".to_string(),
                branch: "local".to_string(),
                rank: 2,
                raw_score: 0.8,
            },
            RrfCandidate {
                doc_key: "doc:two-branch-b".to_string(),
                branch: "local".to_string(),
                rank: 1,
                raw_score: 0.9,
            },
            RrfCandidate {
                doc_key: "doc:two-branch-b".to_string(),
                branch: "cloud".to_string(),
                rank: 2,
                raw_score: 0.7,
            },
            RrfCandidate {
                doc_key: "doc:two-branch-a".to_string(),
                branch: "cloud".to_string(),
                rank: 1,
                raw_score: 0.85,
            },
            RrfCandidate {
                doc_key: "doc:two-branch-a".to_string(),
                branch: "local".to_string(),
                rank: 2,
                raw_score: 0.75,
            },
            RrfCandidate {
                doc_key: "doc:rank-one".to_string(),
                branch: "local".to_string(),
                rank: 1,
                raw_score: 0.6,
            },
            RrfCandidate {
                doc_key: "doc:rank-two-late".to_string(),
                branch: "local".to_string(),
                rank: 2,
                raw_score: 0.5,
            },
            RrfCandidate {
                doc_key: "doc:rank-two-late".to_string(),
                branch: "cloud".to_string(),
                rank: 3722,
                raw_score: 0.1,
            },
        ];
        let fused = rrf_fuse(&candidates);
        let keys: Vec<&str> = fused.iter().map(|doc| doc.doc_key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "doc:two-branch-a",
                "doc:two-branch-b",
                "doc:single-branch",
                "doc:rank-one",
                "doc:rank-two-late"
            ],
            "同分依次按 best_rank、branch_count、doc_key 升序"
        );
        let double_score = 1.0 / 61.0 + 1.0 / 62.0;
        let single_score = 1.0 / 61.0;
        assert_eq!(fused[0].score, double_score);
        assert_eq!(fused[1].score, double_score);
        assert_eq!(fused[2].score, double_score);
        assert_eq!(fused[3].score, single_score);
        assert_eq!(fused[4].score, single_score);
        assert_eq!(fused[0].best_rank, 1);
        assert_eq!(fused[0].branch_count, 2);
        assert_eq!(fused[1].branch_count, 2);
        assert_eq!(fused[2].branch_count, 1);
        assert_eq!(fused[3].best_rank, 1);
        assert_eq!(fused[4].best_rank, 2);
        assert_eq!(fused[4].branch_count, 2);
        assert_eq!(fused[0].sources[0].branch, "local");
        assert_eq!(fused[0].sources[1].branch, "cloud");
    }

    #[test]
    fn local_first_orders_local_then_cloud_dedupes_and_reports_metadata() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "point", "kp1", None, Some("kp1"), Some("c1"), 0,
            "local-doc1", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lc", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 1,
            "local-doc2", &[0.6, 0.8, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-duplicate-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cd", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 2,
            "cloud-doc2", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ce", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 3,
            "cloud-doc3", &[0.6, 0.8, 0.0, 0.0],
        );
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);

        let result = query_retrieval(&conn, &registry, "查询", Some(2), Some("local_first"), None)
            .expect("local_first 查询应成功");
        assert_eq!(result.requested_routing, "local_first");
        assert_eq!(result.effective_routing, "local_first");
        assert!(!result.degraded);
        assert!(result.degraded_reasons.is_empty());
        assert_eq!(result.branches.local.status, "ok");
        assert_eq!(result.branches.local.reason, None);
        assert_eq!(result.branches.local.error_code, None);
        assert_eq!(result.branches.local.profile_id.as_deref(), Some(local.id.as_str()));
        assert_eq!(result.branches.local.model.as_deref(), Some("mock-local"));
        assert_eq!(result.branches.local.dim, Some(4));
        assert_eq!(result.branches.local.hit_count, 2);
        assert!(!result.branches.local.stale);
        assert_eq!(result.branches.cloud.status, "ok");
        assert_eq!(result.branches.cloud.profile_id.as_deref(), Some(cloud.id.as_str()));
        assert_eq!(result.branches.cloud.model.as_deref(), Some("cloud-model"));
        assert_eq!(result.branches.cloud.dim, Some(4));
        assert_eq!(result.branches.cloud.hit_count, 2);
        assert!(!result.branches.cloud.stale);

        let ids: Vec<&str> = result.hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
        assert_eq!(ids, vec!["la", "lb", "cd"]);
        assert_eq!(result.hits[0].score, 1.0);
        assert_eq!(result.hits[1].score, 0.8);
        assert_eq!(result.hits[2].score, 0.8);
        assert_eq!(result.hits[0].chunk_index, 0);
        assert_eq!(result.hits[2].chunk_index, 2);
        assert_eq!(result.hits[0].heading, "h");
        assert_eq!(result.hits[0].note_id.as_deref(), Some("n1"));
        assert_eq!(result.hits[0].sources.len(), 1);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(result.hits[0].sources[0].rank, 1);
        assert_eq!(result.hits[0].sources[0].rrf_contribution, None);
        assert_eq!(result.hits[1].sources[0].rank, 2);
        assert_eq!(result.hits[2].sources[0].branch, "cloud");
        assert_eq!(result.hits[2].sources[0].rank, 2);
        assert!(!result.hits[2].stale);
        assert_eq!(transport.calls(), 1);
        let serialized = serde_json::to_string(&result).expect("序列化结果失败");
        assert!(!serialized.contains("sk-route-secret"));
    }

    #[test]
    fn cloud_first_orders_cloud_then_local_dedupes() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "point", "kp1", None, Some("kp1"), Some("c1"), 0,
            "local-doc1", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cc", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 1,
            "cloud-doc1", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-duplicate-doc0", &[0.9, 0.435_889_9, 0.0, 0.0],
        );
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);

        let result = query_retrieval(&conn, &registry, "查询", Some(2), Some("cloud_first"), None)
            .expect("cloud_first 查询应成功");
        assert_eq!(result.requested_routing, "cloud_first");
        assert_eq!(result.effective_routing, "cloud_first");
        assert!(!result.degraded);
        let ids: Vec<&str> = result.hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
        assert_eq!(ids, vec!["cc", "ca", "lb"]);
        assert_eq!(result.hits[0].sources[0].branch, "cloud");
        assert_eq!(result.hits[0].sources[0].rank, 1);
        assert_eq!(result.hits[1].sources[0].branch, "cloud");
        assert_eq!(result.hits[1].sources[0].rank, 2);
        assert!((result.hits[1].score - 0.9).abs() < 1e-4);
        assert_eq!(result.hits[2].sources[0].branch, "local");
        assert_eq!(result.hits[2].sources[0].rank, 2);
        assert!((result.hits[2].score - 0.8).abs() < 1e-6);
        assert_ne!(local.id, cloud.id);
    }

    #[test]
    fn cloud_gates_skip_or_fail_without_transport_requests() {
        let (mut conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-doc0", &[1.0, 0.0, 0.0, 0.0],
        );

        crate::rag::settings::write_managed_retrieval_cloud_profile(&conn, None)
            .expect("解绑云端失败");
        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("local_first"), None)
            .expect("未绑定仍应返回本地结果");
        assert_eq!(result.branches.cloud.status, "skipped");
        assert_eq!(result.branches.cloud.reason.as_deref(), Some("not_bound"));
        assert_eq!(result.branches.cloud.profile_id, None);
        assert_eq!(result.branches.cloud.hit_count, 0);
        assert!(result.degraded);
        assert_eq!(result.degraded_reasons, vec!["not_bound"]);
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(transport.calls(), 0);

        crate::rag::settings::write_managed_retrieval_cloud_profile(&conn, Some(&cloud.id))
            .expect("重新绑定云端失败");
        revoke_cloud_consent(&mut conn).expect("撤销授权失败");
        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("cloud_first"), None)
            .expect("未授权仍应返回本地结果");
        assert_eq!(result.branches.cloud.status, "skipped");
        assert_eq!(result.branches.cloud.reason.as_deref(), Some("consent_required"));
        assert!(result.degraded);
        assert_eq!(result.degraded_reasons, vec!["consent_required"]);
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(transport.calls(), 0);
        let error = query_cloud_branch(&conn, &registry, "查询", Some(1))
            .expect_err("未授权显式云端查询应拒绝");
        assert!(error.starts_with("CONSENT_REQUIRED:"), "{error}");
        assert_eq!(transport.calls(), 0);

        grant_cloud_consent(&mut conn).expect("重新授权失败");
        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("local_first"), None)
            .expect("云端未启用仍应返回本地结果");
        assert_eq!(result.branches.cloud.status, "skipped");
        assert_eq!(result.branches.cloud.reason.as_deref(), Some("cloud_disabled"));
        assert_eq!(result.degraded_reasons, vec!["cloud_disabled"]);
        assert_eq!(transport.calls(), 0);
        let error = query_cloud_branch(&conn, &registry, "查询", Some(1))
            .expect_err("云端未启用显式查询应拒绝");
        assert!(error.starts_with("CLOUD_NOT_ENABLED:"), "{error}");
        assert_eq!(transport.calls(), 0);

        update_backend_settings(&mut conn, &json!({ "chat": { "cloud_enabled": true } }))
            .expect("启用云端失败");
        conn.execute(
            "UPDATE inference_providers SET api_key_ref = 'key-ref-missing' WHERE id = 'prov-cloud'",
            [],
        )
        .expect("修改凭据引用失败");
        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("cloud_first"), None)
            .expect("缺凭据仍应返回本地结果");
        assert_eq!(result.branches.cloud.status, "failed");
        assert_eq!(result.branches.cloud.reason.as_deref(), Some("credential_missing"));
        assert_eq!(result.branches.cloud.error_code.as_deref(), Some("CREDENTIAL_NOT_FOUND"));
        assert_eq!(result.branches.cloud.hit_count, 0);
        assert!(result.degraded);
        assert!(result.degraded_reasons.contains(&"CREDENTIAL_NOT_FOUND".to_string()));
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(transport.calls(), 0);

        conn.execute(
            "UPDATE inference_providers SET api_key_ref = 'key-ref-cloud' WHERE id = 'prov-cloud'",
            [],
        )
        .expect("恢复凭据引用失败");
        force_status(&conn, &cloud.id, "building", 1, Some(2), 1);
        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("local_first"), None)
            .expect("云端构建中仍应返回本地结果");
        assert_eq!(result.branches.cloud.status, "skipped");
        assert_eq!(result.branches.cloud.reason.as_deref(), Some("index_not_ready"));
        assert_eq!(result.branches.cloud.error_code.as_deref(), Some("INDEX_NOT_READY"));
        assert_eq!(result.degraded_reasons, vec!["index_not_ready"]);
        assert_eq!(transport.calls(), 0);

        force_status(&conn, &cloud.id, "incompatible", 1, None, 1);
        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("local_first"), None)
            .expect("云端不兼容仍应返回本地结果");
        assert_eq!(result.branches.cloud.status, "skipped");
        assert_eq!(result.branches.cloud.reason.as_deref(), Some("index_incompatible"));
        assert_eq!(result.branches.cloud.error_code.as_deref(), Some("INDEX_INCOMPATIBLE"));
        assert_eq!(transport.calls(), 0);

        force_status(&conn, &cloud.id, "ready", 1, None, 1);
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("local_first"), None)
            .expect("闸门恢复后云端应可用");
        assert_eq!(result.branches.cloud.status, "ok");
        assert!(!result.degraded);
        assert_eq!(transport.calls(), 1);
    }

    #[test]
    fn cloud_auth_failure_and_dimension_mismatch_degrade_isolated() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-doc0", &[1.0, 0.0, 0.0, 0.0],
        );

        transport.push_response(401, "{}");
        let result = query_retrieval(&conn, &registry, "查询", Some(2), Some("local_first"), None)
            .expect("云端鉴权失败应降级本地");
        assert_eq!(result.branches.cloud.status, "failed");
        assert_eq!(result.branches.cloud.error_code.as_deref(), Some("CLOUD_AUTH_FAILED"));
        assert_eq!(result.branches.cloud.hit_count, 0);
        assert_eq!(result.branches.cloud.profile_id.as_deref(), Some(cloud.id.as_str()));
        assert!(result.degraded);
        assert_eq!(result.degraded_reasons, vec!["CLOUD_AUTH_FAILED"]);
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(transport.calls(), 1);
        let serialized = serde_json::to_string(&result).expect("序列化失败");
        assert!(!serialized.contains("sk-route-secret"));
        assert!(!serialized.contains("Authorization"));
        let active = active_profile_id_from_settings(&conn).expect("读取生效配置失败");
        assert_eq!(active.as_deref(), Some(local.id.as_str()));

        transport.push_vectors(&[vec![1.0, 0.0, 0.0]]);
        let result = query_retrieval(&conn, &registry, "查询", Some(2), Some("cloud_first"), None)
            .expect("云端维度不一致应降级本地");
        assert_eq!(result.branches.cloud.status, "failed");
        assert_eq!(
            result.branches.cloud.error_code.as_deref(),
            Some("EMBEDDING_DIM_MISMATCH")
        );
        assert_eq!(result.branches.local.status, "ok");
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert!(result.degraded);
        assert!(result
            .degraded_reasons
            .contains(&"EMBEDDING_DIM_MISMATCH".to_string()));
        let cloud_status: String = conn
            .query_row(
                "SELECT status FROM rag_index_status WHERE profile_id = ?1",
                [&cloud.id],
                |row| row.get(0),
            )
            .expect("读取云端状态失败");
        assert_eq!(cloud_status, "incompatible");
        let local_status: String = conn
            .query_row(
                "SELECT status FROM rag_index_status WHERE profile_id = ?1",
                [&local.id],
                |row| row.get(0),
            )
            .expect("读取本地状态失败");
        assert_eq!(local_status, "ready");
        let active = active_profile_id_from_settings(&conn).expect("读取生效配置失败");
        assert_eq!(active.as_deref(), Some(local.id.as_str()));
        assert_eq!(transport.calls(), 2);

        let result = query_retrieval(&conn, &registry, "查询", Some(1), Some("local_first"), None)
            .expect("云端不兼容后本地仍可查询");
        assert_eq!(result.branches.cloud.status, "skipped");
        assert_eq!(result.branches.cloud.reason.as_deref(), Some("index_incompatible"));
        assert_eq!(result.hits.len(), 1);
        assert_eq!(transport.calls(), 2);
        assert_ne!(local.id, cloud.id);
    }

    #[test]
    fn hybrid_fuses_rrf_preserves_sources_stale_and_missing_branch() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "l1", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "l2", "point", "kp1", None, Some("kp1"), Some("c1"), 0,
            "local-point", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "c2", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 1,
            "cloud-doc1", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "c1", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-duplicate-doc0", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "c3", "point", "kp1", None, Some("kp1"), Some("c1"), 1,
            "cloud-point", &[0.6, 0.8, 0.0, 0.0],
        );
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);

        let result = query_retrieval(&conn, &registry, "查询", Some(3), Some("hybrid"), None)
            .expect("hybrid 查询应成功");
        assert_eq!(result.requested_routing, "hybrid");
        assert_eq!(result.effective_routing, "hybrid");
        assert!(!result.degraded);
        assert_eq!(result.branches.local.hit_count, 2);
        assert_eq!(result.branches.cloud.hit_count, 3);
        assert_eq!(result.hits.len(), 3);
        assert_eq!(result.hits[0].chunk_id, "l1");
        assert!(
            (result.hits[0].score - (1.0 / 61.0 + 1.0 / 62.0) as f32).abs() < 1e-6
        );
        assert_eq!(result.hits[0].sources.len(), 2);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(result.hits[0].sources[0].rank, 1);
        assert!((result.hits[0].sources[0].rrf_contribution.unwrap() - 1.0 / 61.0).abs() < 1e-12);
        assert_eq!(result.hits[0].sources[1].branch, "cloud");
        assert_eq!(result.hits[0].sources[1].rank, 2);
        assert!((result.hits[0].sources[1].rrf_contribution.unwrap() - 1.0 / 62.0).abs() < 1e-12);
        assert_eq!(result.hits[0].content, "local-doc0");
        assert!(!result.hits[0].stale);
        assert_eq!(result.hits[1].chunk_id, "c2");
        assert!((result.hits[1].score - (1.0 / 61.0) as f32).abs() < 1e-6);
        assert_eq!(result.hits[1].sources.len(), 1);
        assert_eq!(result.hits[1].sources[0].branch, "cloud");
        assert_eq!(result.hits[2].chunk_id, "l2");
        assert!((result.hits[2].score - (1.0 / 62.0) as f32).abs() < 1e-6);

        force_status(&conn, &cloud.id, "stale", 1, None, 3);
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let stale_result =
            query_retrieval(&conn, &registry, "查询", Some(3), Some("hybrid"), None)
                .expect("云端 stale 时 hybrid 应成功");
        assert!(stale_result.branches.cloud.stale);
        assert!(stale_result.hits[0].stale, "含云端来源的融合命中应标记 stale");
        assert!(stale_result.hits[1].stale);
        let point_hit = stale_result
            .hits
            .iter()
            .find(|hit| hit.chunk_id == "l2")
            .expect("应保留本地知识点命中");
        assert!(!point_hit.stale, "仅本地来源命中不继承云端 stale");

        write_managed_embedding_state(&conn, None, "local").expect("清空本地生效配置失败");
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let cloud_only = query_retrieval(&conn, &registry, "查询", Some(2), Some("hybrid"), None)
            .expect("仅云端可用时 hybrid 应返回云端结果");
        assert_eq!(cloud_only.branches.local.status, "skipped");
        assert_eq!(cloud_only.branches.local.reason.as_deref(), Some("index_not_ready"));
        assert_eq!(cloud_only.branches.cloud.status, "ok");
        assert!(cloud_only.degraded);
        assert_eq!(cloud_only.degraded_reasons, vec!["index_not_ready"]);
        assert_eq!(cloud_only.hits.len(), 2);
        assert_eq!(cloud_only.hits[0].sources.len(), 1);
        assert_eq!(cloud_only.hits[0].sources[0].branch, "cloud");
        assert!((cloud_only.hits[0].score - (1.0 / 61.0) as f32).abs() < 1e-6);
    }

    #[test]
    fn hybrid_with_local_only_and_cloud_failure_still_returns_local() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "point", "kp1", None, Some("kp1"), Some("c1"), 0,
            "local-point", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        transport.push_response(500, "{}");
        let result = query_retrieval(&conn, &registry, "查询", Some(2), Some("hybrid"), None)
            .expect("云端失败时 hybrid 应返回本地结果");
        assert_eq!(result.branches.local.status, "ok");
        assert_eq!(result.branches.cloud.status, "failed");
        assert_eq!(result.branches.cloud.error_code.as_deref(), Some("CLOUD_UNAVAILABLE"));
        assert!(result.degraded);
        assert_eq!(result.degraded_reasons, vec!["CLOUD_UNAVAILABLE"]);
        assert_eq!(result.hits.len(), 2);
        assert_eq!(result.hits[0].chunk_id, "la");
        assert!((result.hits[0].score - (1.0 / 61.0) as f32).abs() < 1e-6);
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(result.hits[0].sources[0].rrf_contribution, Some(1.0 / 61.0));
        assert_eq!(transport.calls(), 1);
    }

    #[test]
    fn both_branches_unavailable_returns_local_error_first() {
        let (mut conn, _local, _cloud, registry, _transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        write_managed_embedding_state(&conn, None, "local").expect("清空本地生效配置失败");
        crate::rag::settings::write_managed_retrieval_cloud_profile(&conn, None)
            .expect("解绑云端失败");
        for routing in ["local_first", "cloud_first", "hybrid"] {
            let error = query_retrieval(&conn, &registry, "查询", Some(2), Some(routing), None)
                .expect_err("两路都不可用应返回错误");
            assert!(error.starts_with("INDEX_NOT_READY:"), "{routing}: {error}");
        }
        update_backend_settings(&mut conn, &json!({ "chat": { "cloud_enabled": true } }))
            .expect("启用云端失败");
    }

    #[test]
    fn filters_apply_after_candidate_order_before_truncation_without_refill() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_filter_fixture(&conn);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "note-a", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 0,
            "note-b", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lc", "point", "kp1", None, Some("kp1"), Some("c1"), 0,
            "point-c", &[0.6, 0.8, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cd", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 1,
            "note-d", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ce", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 1,
            "note-e", &[0.8, 0.6, 0.0, 0.0],
        );
        let query = |filters: &RetrievalFilters, top_k: Option<i64>, routing: &str| {
            push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
            query_retrieval(&conn, &registry, "查询", top_k, Some(routing), Some(filters))
                .expect("带过滤查询应成功")
        };
        let ids = |result: &RetrievalRouteResult| -> Vec<String> {
            result
                .hits
                .iter()
                .map(|hit| hit.chunk_id.clone())
                .collect()
        };

        let course_filter = RetrievalFilters {
            course_ids: vec!["c2".to_string()],
            ..RetrievalFilters::default()
        };
        let result = query(&course_filter, Some(5), "local_first");
        assert_eq!(ids(&result), vec!["lb", "ce"]);

        let point_filter = RetrievalFilters {
            knowledge_point_ids: vec!["kp1".to_string()],
            ..RetrievalFilters::default()
        };
        let result = query(&point_filter, Some(5), "local_first");
        assert_eq!(ids(&result), vec!["la", "lc", "cd"]);

        let tag_filter = RetrievalFilters {
            tag_ids: vec!["t1".to_string()],
            ..RetrievalFilters::default()
        };
        let result = query(&tag_filter, Some(5), "local_first");
        assert_eq!(ids(&result), vec!["la", "cd"]);

        let tag_filter_t2 = RetrievalFilters {
            tag_ids: vec!["t2".to_string()],
            ..RetrievalFilters::default()
        };
        let result = query(&tag_filter_t2, Some(5), "local_first");
        assert_eq!(ids(&result), vec!["lb", "ce"]);

        let combined = RetrievalFilters {
            course_ids: vec!["c2".to_string()],
            tag_ids: vec!["t1".to_string()],
            ..RetrievalFilters::default()
        };
        let result = query(&combined, Some(5), "local_first");
        assert!(result.hits.is_empty());

        let both_tags = RetrievalFilters {
            tag_ids: vec!["t1".to_string(), "t2".to_string()],
            ..RetrievalFilters::default()
        };
        let result = query(&both_tags, Some(5), "local_first");
        assert_eq!(ids(&result), vec!["la", "lb", "cd", "ce"]);

        let threshold = RetrievalFilters {
            min_similarity: Some(0.7),
            ..RetrievalFilters::default()
        };
        let result = query(&threshold, Some(5), "local_first");
        assert_eq!(ids(&result), vec!["la", "lb", "cd", "ce"]);

        let hybrid_filtered = query(&course_filter, Some(2), "hybrid");
        assert_eq!(
            ids(&hybrid_filtered),
            vec!["lb", "ce"],
            "过滤在最终截断前应用，不补位且保持 RRF 相对顺序"
        );
        let hybrid_no_refill = query(
            &RetrievalFilters {
                course_ids: vec!["c2".to_string()],
                ..RetrievalFilters::default()
            },
            Some(3),
            "hybrid",
        );
        assert_eq!(ids(&hybrid_no_refill), vec!["lb", "ce"]);
    }

    #[test]
    fn hybrid_min_similarity_checks_any_source_raw_score_and_truncates_after_filter() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "lx", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "doc-x", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cx", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "doc-x-cloud", &[0.9, 0.435_889_9, 0.0, 0.0],
        );
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let result = query_retrieval(
            &conn,
            &registry,
            "查询",
            Some(2),
            Some("hybrid"),
            Some(&RetrievalFilters {
                min_similarity: Some(0.85),
                ..RetrievalFilters::default()
            }),
        )
        .expect("任一来源达阈值应保留");
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].chunk_id, "lx");
        assert!((result.hits[0].sources[0].raw_score - 0.8).abs() < 1e-6);
        assert!(result.hits[0].sources[1].raw_score > 0.89);
        assert!(result.hits[0].sources[1].raw_score < 0.91);

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let result = query_retrieval(
            &conn,
            &registry,
            "查询",
            Some(2),
            Some("hybrid"),
            Some(&RetrievalFilters {
                min_similarity: Some(0.95),
                ..RetrievalFilters::default()
            }),
        )
        .expect("全部低于阈值应返回空");
        assert!(result.hits.is_empty());
    }

    #[test]
    fn empty_cloud_branch_degrades_and_secondary_scope_filter_runs_before_top_k() {
        let (mut conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_filter_fixture(&conn);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 1,
            "local-doc1", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cc2", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 0,
            "cloud-disallowed", &[1.0, 0.0, 0.0, 0.0],
        );
        conn.execute(
            "UPDATE embedding_profiles SET scope = ?1 WHERE id = ?2",
            params![r#"{"course_ids":["c2"]}"#, cloud.id],
        )
        .expect("更新云端范围失败");
        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_course_ids": ["c2"] } }),
        )
        .expect("设置仅本地课程失败");
        insert_route_chunk(
            &conn, &cloud.id, "cc1", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 1,
            "cloud-local-only", &[1.0, 0.0, 0.0, 0.0],
        );
        let calls_before = transport.calls();
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let result = query_retrieval(&conn, &registry, "查询", Some(2), Some("cloud_first"), None)
            .expect("云端查询时范围过滤后应返回空");
        assert_eq!(result.branches.cloud.status, "empty");
        assert_eq!(result.branches.cloud.hit_count, 0);
        assert_eq!(result.branches.cloud.profile_id.as_deref(), Some(cloud.id.as_str()));
        assert_eq!(result.branches.local.status, "ok");
        assert!(result.degraded);
        assert_eq!(result.degraded_reasons, vec!["cloud_empty"]);
        assert_eq!(
            result.hits.iter().map(|hit| hit.chunk_id.as_str()).collect::<Vec<_>>(),
            vec!["la", "lb"]
        );
        assert_eq!(result.hits[0].sources[0].branch, "local");
        assert_eq!(transport.calls(), calls_before + 1);

        let direct = query_cloud_branch(&conn, &registry, "查询", Some(2))
            .expect("显式云端查询应成功但为空");
        assert!(direct.hits.is_empty());

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let hybrid = query_retrieval(&conn, &registry, "查询", Some(2), Some("hybrid"), None)
            .expect("云端空结果时 hybrid 应成功");
        assert!(!hybrid.degraded, "可查询分支正常返回空不视为失败");
        assert_eq!(hybrid.hits.len(), 2);
        assert_eq!(hybrid.hits[0].chunk_id, "la");
        assert!((hybrid.hits[0].score - (1.0 / 61.0) as f32).abs() < 1e-6);
    }

    #[test]
    fn query_retrieval_validates_arguments_and_uses_settings_routing_override() {
        let (mut conn, local, _cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        let error = query_retrieval(&conn, &registry, "  ", None, None, None)
            .expect_err("空查询应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        for bad_top_k in [0, -1, 21] {
            let error = query_retrieval(&conn, &registry, "查询", Some(bad_top_k), None, None)
                .expect_err("top_k 越界应拒绝");
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        }
        let error = query_retrieval(&conn, &registry, "查询", None, Some("unknown"), None)
            .expect_err("非法路由应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        for bad_min in [f32::NAN, f32::INFINITY, 1.5, -1.5] {
            let error = query_retrieval(
                &conn,
                &registry,
                "查询",
                None,
                None,
                Some(&RetrievalFilters {
                    min_similarity: Some(bad_min),
                    ..RetrievalFilters::default()
                }),
            )
            .expect_err("非法阈值应拒绝");
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        }
        assert_eq!(transport.calls(), 0, "参数校验失败不得发起任何云端请求");

        update_backend_settings(&mut conn, &json!({ "retrieval": { "routing": "hybrid" } }))
            .expect("设置路由失败");
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let result = query_retrieval(&conn, &registry, "查询", Some(1), None, None)
            .expect("缺省路由查询应成功");
        assert_eq!(result.requested_routing, "hybrid");
        assert_eq!(result.effective_routing, "hybrid");

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let override_result =
            query_retrieval(&conn, &registry, "查询", Some(1), Some("local_first"), None)
                .expect("路由覆盖查询应成功");
        assert_eq!(override_result.requested_routing, "local_first");
        assert_eq!(override_result.effective_routing, "local_first");
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.retrieval.routing, "hybrid", "临时路由覆盖不得持久化");
    }

    #[test]
    fn routing_output_cap_and_cloud_first_failure_fall_back_local() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-doc0", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 1,
            "local-doc1", &[0.8, 0.6, 0.0, 0.0],
        );
        for (index, (chunk_id, content, vector)) in [
            ("c0", "云文档0", [1.0_f32, 0.0, 0.0, 0.0]),
            ("c1", "云文档1", [0.9_f32, 0.435_889_9, 0.0, 0.0]),
            ("c2", "云文档2", [0.8_f32, 0.6, 0.0, 0.0]),
            ("c3", "云文档3", [0.6_f32, 0.8, 0.0, 0.0]),
        ]
        .into_iter()
        .enumerate()
        {
            insert_route_chunk(
                &conn,
                &cloud.id,
                chunk_id,
                "note",
                "n1",
                Some("n1"),
                Some("kp1"),
                Some("c1"),
                index as i64 + 2,
                content,
                &vector,
            );
        }
        let ids = |result: &RetrievalRouteResult| -> Vec<String> {
            result.hits.iter().map(|hit| hit.chunk_id.clone()).collect()
        };

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let local_first =
            query_retrieval(&conn, &registry, "查询", Some(2), Some("local_first"), None)
                .expect("local_first 查询应成功");
        assert_eq!(ids(&local_first), vec!["la", "lb", "c0", "c1"]);
        assert_eq!(local_first.hits.len(), 4, "主辅路由上限 2 * top_k");

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let cloud_first =
            query_retrieval(&conn, &registry, "查询", Some(2), Some("cloud_first"), None)
                .expect("cloud_first 查询应成功");
        assert_eq!(ids(&cloud_first), vec!["c0", "c1", "la", "lb"]);
        assert_eq!(cloud_first.hits.len(), 4, "主辅路由上限 2 * top_k");

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let hybrid = query_retrieval(&conn, &registry, "查询", Some(2), Some("hybrid"), None)
            .expect("hybrid 查询应成功");
        assert_eq!(hybrid.hits.len(), 2, "hybrid 截断为 top_k");

        transport.push_response(500, "{}");
        let calls_before = transport.calls();
        let fallback =
            query_retrieval(&conn, &registry, "查询", Some(2), Some("cloud_first"), None)
                .expect("cloud_first 云端失败应回退本地");
        assert_eq!(ids(&fallback), vec!["la", "lb"]);
        assert_eq!(fallback.requested_routing, "cloud_first");
        assert_eq!(fallback.branches.cloud.status, "failed");
        assert_eq!(fallback.branches.cloud.error_code.as_deref(), Some("CLOUD_UNAVAILABLE"));
        assert_eq!(fallback.branches.local.status, "ok");
        assert!(fallback.degraded);
        assert_eq!(fallback.degraded_reasons, vec!["CLOUD_UNAVAILABLE"]);
        assert!(fallback.hits.iter().all(|hit| hit.sources[0].branch == "local"));
        assert_eq!(transport.calls(), calls_before + 1);
        let serialized = serde_json::to_string(&fallback).expect("序列化失败");
        assert!(!serialized.contains("sk-route-secret"));
    }

    #[test]
    fn active_chunks_exclude_trashed_notes_and_restore_visibility() {
        let mut conn = setup();
        let profile = create_profile(&mut conn, "回收站过滤", "bge-small-zh-v1.5", 4);
        force_status(&conn, &profile.id, "ready", 1, None, 1);
        insert_note_chunk(
            &conn,
            &profile.id,
            1,
            "chunk-trash",
            0,
            "链表",
            "链表正文",
            &[1.0, 0.0, 0.0, 0.0],
        );
        assert_eq!(
            load_active_chunks(&conn, &profile.id, 1)
                .expect("读取索引块失败")
                .len(),
            1
        );
        conn.execute(
            "INSERT INTO note_trash (note_id, deleted_at, expire_at)
             VALUES ('n1', '2026-12-19T02:00:00Z', '2027-01-18T02:00:00Z')",
            [],
        )
        .expect("移入回收站失败");
        assert!(
            load_active_chunks(&conn, &profile.id, 1)
                .expect("读取索引块失败")
                .is_empty(),
            "回收站笔记的索引块不得参与检索评分"
        );
        conn.execute("DELETE FROM note_trash WHERE note_id = 'n1'", [])
            .expect("恢复失败");
        assert_eq!(
            load_active_chunks(&conn, &profile.id, 1)
                .expect("读取索引块失败")
                .len(),
            1
        );
    }

    #[test]
    fn note_id_filter_is_applied_before_top_k_in_both_branches() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_filter_fixture(&conn);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-a", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 1,
            "local-b-excluded", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lc", "point", "kp1", None, Some("kp1"), Some("c1"), 2,
            "local-point-excluded", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 1,
            "cloud-a", &[0.8, 0.6, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cb", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 1,
            "cloud-b-excluded", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cc", "point", "kp1", None, Some("kp1"), Some("c1"), 2,
            "cloud-point-excluded", &[1.0, 0.0, 0.0, 0.0],
        );
        let filters = RetrievalFilters {
            note_ids: vec!["n1".to_string()],
            ..Default::default()
        };

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let result = query_retrieval(
            &conn,
            &registry,
            "查询",
            Some(1),
            Some("local_first"),
            Some(&filters),
        )
        .expect("限定笔记检索应成功");
        assert_eq!(result.branches.local.status, "ok");
        assert_eq!(result.branches.local.hit_count, 1);
        assert_eq!(result.branches.cloud.status, "ok");
        assert_eq!(result.branches.cloud.hit_count, 1);
        let ids: Vec<&str> = result.hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
        assert_eq!(ids, vec!["la", "ca"]);
        assert!(result
            .hits
            .iter()
            .all(|hit| hit.source_kind == "note" && hit.note_id.as_deref() == Some("n1")));
    }

    #[test]
    fn empty_note_filter_scope_returns_empty_without_falling_back() {
        let (conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_filter_fixture(&conn);
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-a", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-a", &[1.0, 0.0, 0.0, 0.0],
        );
        let filters = RetrievalFilters {
            note_ids: vec!["n-missing".to_string()],
            ..Default::default()
        };

        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let result = query_retrieval(
            &conn,
            &registry,
            "查询",
            Some(2),
            Some("local_first"),
            Some(&filters),
        )
        .expect("空范围检索应成功返回空结果");
        assert!(result.hits.is_empty(), "不得回退命中未选中的笔记");
        assert_eq!(result.branches.local.status, "empty");
        assert_eq!(result.branches.local.hit_count, 0);
        assert_eq!(result.branches.cloud.status, "empty");
        assert_eq!(result.branches.cloud.hit_count, 0);
        assert_eq!(transport.calls(), 1);
    }

    #[test]
    fn note_filter_combines_with_course_point_tag_and_cloud_privacy() {
        let (mut conn, local, cloud, registry, transport) =
            setup_route_env(Some("sk-route-secret"), "all", vec![1.0, 0.0, 0.0, 0.0]);
        insert_filter_fixture(&conn);
        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_course_ids": ["c2"] } }),
        )
        .expect("设置仅本地课程失败");
        insert_route_chunk(
            &conn, &local.id, "la", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "local-a", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &local.id, "lb", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 1,
            "local-b", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "ca", "note", "n1", Some("n1"), Some("kp1"), Some("c1"), 0,
            "cloud-a", &[1.0, 0.0, 0.0, 0.0],
        );
        insert_route_chunk(
            &conn, &cloud.id, "cb", "note", "n2", Some("n2"), Some("kp2"), Some("c2"), 1,
            "cloud-b-local-only", &[1.0, 0.0, 0.0, 0.0],
        );

        let scoped_filters = RetrievalFilters {
            note_ids: vec!["n2".to_string()],
            course_ids: vec!["c2".to_string()],
            knowledge_point_ids: vec!["kp2".to_string()],
            tag_ids: vec!["t2".to_string()],
            ..Default::default()
        };
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let scoped = query_retrieval(
            &conn,
            &registry,
            "查询",
            Some(2),
            Some("local_first"),
            Some(&scoped_filters),
        )
        .expect("组合过滤检索应成功");
        assert_eq!(scoped.branches.local.status, "ok");
        assert_eq!(scoped.branches.local.hit_count, 1);
        assert_eq!(scoped.branches.cloud.status, "empty");
        assert_eq!(scoped.branches.cloud.hit_count, 0);
        let ids: Vec<&str> = scoped.hits.iter().map(|hit| hit.chunk_id.as_str()).collect();
        assert_eq!(ids, vec!["lb"], "云端命中不得绕过仅本地课程隐私范围");

        let conflict_filters = RetrievalFilters {
            note_ids: vec!["n2".to_string()],
            course_ids: vec!["c1".to_string()],
            knowledge_point_ids: vec!["kp2".to_string()],
            tag_ids: vec!["t2".to_string()],
            ..Default::default()
        };
        push_cloud_query(&transport, vec![1.0, 0.0, 0.0, 0.0]);
        let conflict = query_retrieval(
            &conn,
            &registry,
            "查询",
            Some(2),
            Some("local_first"),
            Some(&conflict_filters),
        )
        .expect("冲突过滤检索应成功返回空结果");
        assert!(
            conflict.hits.is_empty(),
            "笔记与课程等过滤条件应取交集而非回退"
        );
        assert_eq!(conflict.branches.local.status, "ok");
        assert_eq!(conflict.branches.cloud.status, "empty");
    }
}
