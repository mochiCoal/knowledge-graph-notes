use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 后端设置（`app_settings` 中按点分隔键存储，读取时组装为嵌套对象）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackendSettings {
    pub embedding: EmbeddingSettings,
    pub retrieval: RetrievalSettings,
    pub chat: ChatSettings,
    pub privacy: PrivacySettings,
    pub index: IndexSettings,
    pub usage: UsageSettings,
}

impl Default for BackendSettings {
    fn default() -> Self {
        Self {
            embedding: EmbeddingSettings::default(),
            retrieval: RetrievalSettings::default(),
            chat: ChatSettings::default(),
            privacy: PrivacySettings::default(),
            index: IndexSettings::default(),
            usage: UsageSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbeddingSettings {
    /// `local` / `cloud`，由后端服务维护；第一期恒为 `local`
    pub mode: String,
    /// 当前生效索引配置，由切换 / 首次构建事务维护
    pub active_profile_id: Option<String>,
    pub auto_update: bool,
    pub chunk_size: i64,
    pub chunk_overlap: i64,
}

impl Default for EmbeddingSettings {
    fn default() -> Self {
        Self {
            mode: "local".to_string(),
            active_profile_id: None,
            auto_update: true,
            chunk_size: 400,
            chunk_overlap: 50,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetrievalSettings {
    pub routing: String,
    /// 服务托管：仅通过 `set_cloud_embedding_profile` 维护
    pub cloud_profile_id: Option<String>,
}

impl Default for RetrievalSettings {
    fn default() -> Self {
        Self {
            routing: "local_first".to_string(),
            cloud_profile_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatSettings {
    pub default_provider_id: Option<String>,
    pub routing: String,
    pub allow_cloud_fallback: bool,
    pub cloud_enabled: bool,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            default_provider_id: None,
            routing: "local_first".to_string(),
            allow_cloud_fallback: false,
            cloud_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacySettings {
    pub local_only_course_ids: Vec<String>,
    pub local_only_tag_ids: Vec<String>,
    pub cloud_consent_at: Option<String>,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            local_only_course_ids: Vec::new(),
            local_only_tag_ids: Vec::new(),
            cloud_consent_at: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexSettings {
    pub batch_size: i64,
    pub max_concurrency: i64,
}

impl Default for IndexSettings {
    fn default() -> Self {
        Self {
            batch_size: 16,
            max_concurrency: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageSettings {
    pub retention_days: i64,
}

impl Default for UsageSettings {
    fn default() -> Self {
        Self { retention_days: 90 }
    }
}

/// 推理配置（`inference_providers`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InferenceProvider {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub base_url: String,
    pub model: String,
    pub api_key_ref: Option<String>,
    #[serde(default)]
    pub has_api_key: bool,
    pub capabilities: Value,
    pub timeout_ms: i64,
    pub enabled: bool,
    pub is_builtin: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// 索引配置（`embedding_profiles`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddingProfile {
    pub id: String,
    pub provider_id: String,
    pub label: String,
    pub model: String,
    pub dim: i64,
    pub normalize: bool,
    pub chunk_size: i64,
    pub chunk_overlap: i64,
    pub scope: String,
    pub created_at: String,
    pub updated_at: String,
}

/// 索引状态（`rag_index_status`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RagIndexStatus {
    pub profile_id: String,
    pub status: String,
    pub active_generation: i64,
    pub building_generation: Option<i64>,
    pub chunk_count: i64,
    pub last_indexed_at: Option<String>,
    pub last_error: Option<String>,
    pub updated_at: String,
}

/// 推理配置新建 / 更新输入；拒绝未知字段（包括任何明文密钥字段）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpsertInferenceProviderInput {
    #[serde(default)]
    pub id: Option<String>,
    pub kind: String,
    pub label: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key_ref: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<i64>,
    #[serde(default)]
    pub capabilities: Option<Value>,
}

/// 索引配置新建输入
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateEmbeddingProfileInput {
    pub label: String,
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub normalize: Option<bool>,
    #[serde(default)]
    pub chunk_size: Option<i64>,
    #[serde(default)]
    pub chunk_overlap: Option<i64>,
    #[serde(default)]
    pub allowed_course_ids: Option<Vec<String>>,
    #[serde(default)]
    pub allowed_tag_ids: Option<Vec<String>>,
}

/// 索引配置编辑输入（允许标签、分块参数与云端范围）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateEmbeddingProfileInput {
    pub profile_id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub chunk_size: Option<i64>,
    #[serde(default)]
    pub chunk_overlap: Option<i64>,
    #[serde(default)]
    pub allowed_course_ids: Option<Vec<String>>,
    #[serde(default)]
    pub allowed_tag_ids: Option<Vec<String>>,
}

/// 索引配置列表视图：配置字段 + 状态 + 生效 / 可查询 / 可续建标记
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddingProfileView {
    #[serde(flatten)]
    pub profile: EmbeddingProfile,
    pub status: String,
    pub active_generation: i64,
    pub building_generation: Option<i64>,
    pub chunk_count: i64,
    pub last_indexed_at: Option<String>,
    pub last_error: Option<String>,
    pub status_updated_at: String,
    pub is_active: bool,
    pub is_queryable: bool,
    pub resumable: bool,
    pub role: String,
    pub is_cloud_bound: bool,
    pub allowed_course_ids: Vec<String>,
    pub allowed_tag_ids: Vec<String>,
}

/// 索引构建任务（`rag_index_builds`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexBuildTask {
    pub id: String,
    pub profile_id: String,
    pub generation: i64,
    pub mode: String,
    pub status: String,
    pub processed_chunks: i64,
    pub total_chunks: i64,
    pub embedded_chunks: i64,
    pub last_error: Option<String>,
    pub started_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
}

/// `start_index_build` 立即返回的任务标识
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexBuildStartResult {
    pub task_id: String,
    pub profile_id: String,
    pub generation: i64,
}

/// `rag://index-progress` 事件负载
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexProgressEvent {
    pub task_id: String,
    pub profile_id: String,
    pub mode: String,
    pub phase: String,
    pub processed_chunks: i64,
    pub total_chunks: i64,
    pub embedded_chunks: i64,
    pub percent: f64,
    pub eta_seconds: Option<f64>,
    pub message: String,
}

/// `rag://index-finished` 事件负载
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexFinishedEvent {
    pub task_id: String,
    pub profile_id: String,
    pub mode: String,
    pub outcome: String,
    pub status: String,
    pub chunk_count: i64,
    pub active_profile_id: Option<String>,
    pub error_code: Option<String>,
    pub message: String,
    pub finished_at: String,
}

/// `get_index_status` 快照
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStatusSnapshot {
    pub profile_id: Option<String>,
    pub status: String,
    pub is_queryable: bool,
    pub active_generation: i64,
    pub building_generation: Option<i64>,
    pub resumable: bool,
    pub chunk_count: i64,
    pub last_indexed_at: Option<String>,
    pub last_error: Option<String>,
    pub updated_at: String,
    pub active_task: Option<IndexBuildTask>,
}

/// 检索路由 / 云端绑定只读计算视图
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrievalStatusView {
    pub routing: String,
    pub cloud_profile_id: Option<String>,
    pub local_profile_id: Option<String>,
    pub cloud_bound: bool,
    pub cloud_queryable: bool,
    pub cloud_status: Option<IndexStatusSnapshot>,
    pub cloud_consent: bool,
    pub cloud_consent_at: Option<String>,
    pub cloud_enabled: bool,
    pub effective_routing: String,
    pub degraded_reason: Option<String>,
}

/// `get_backend_settings` 响应：设置对象（扁平展开）+ 当前索引与检索状态
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackendSettingsView {
    #[serde(flatten)]
    pub settings: BackendSettings,
    pub index_status: IndexStatusSnapshot,
    pub retrieval_status: RetrievalStatusView,
}

/// 云端索引外发范围只读预览
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudScopePreview {
    pub profile_id: Option<String>,
    pub scope: String,
    pub allowed_course_count: i64,
    pub allowed_point_count: i64,
    pub allowed_note_count: i64,
    pub excluded_course_count: i64,
    pub excluded_point_count: i64,
    pub excluded_note_count: i64,
    pub estimated_chunk_count: i64,
    pub estimated_char_count: i64,
    pub estimated_batch_count: i64,
    pub local_only_course_ids: Vec<String>,
    pub local_only_tag_ids: Vec<String>,
}

/// 检索命中块
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalHit {
    pub chunk_id: String,
    pub chunk_index: i64,
    pub content: String,
    /// 标题路径（与原块 heading 字段一致）
    pub heading: String,
    pub source_kind: String,
    pub source_id: String,
    pub note_id: Option<String>,
    pub knowledge_point_id: Option<String>,
    pub course_id: Option<String>,
    pub score: f32,
}

/// 同源向量检索结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalResult {
    pub profile_id: String,
    pub model: String,
    pub dim: i64,
    pub stale: bool,
    pub hits: Vec<RetrievalHit>,
    pub elapsed_ms: f64,
}

/// 检索融合后过滤条件
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RetrievalFilters {
    #[serde(default)]
    pub course_ids: Vec<String>,
    #[serde(default)]
    pub knowledge_point_ids: Vec<String>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
    #[serde(default)]
    pub note_ids: Vec<String>,
    #[serde(default)]
    pub min_similarity: Option<f32>,
}

/// 检索分支执行元数据
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BranchOutcome {
    pub status: String,
    pub reason: Option<String>,
    pub error_code: Option<String>,
    pub profile_id: Option<String>,
    pub model: Option<String>,
    pub dim: Option<i64>,
    pub hit_count: i64,
    pub stale: bool,
    pub elapsed_ms: f64,
}

/// 融合命中来源分支信息
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalHitSource {
    pub branch: String,
    pub rank: i64,
    pub raw_score: f32,
    pub rrf_contribution: Option<f64>,
}

/// 路由检索命中
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalRouteHit {
    pub chunk_id: String,
    pub chunk_index: i64,
    pub content: String,
    pub heading: String,
    pub source_kind: String,
    pub source_id: String,
    pub note_id: Option<String>,
    pub knowledge_point_id: Option<String>,
    pub course_id: Option<String>,
    pub score: f32,
    pub stale: bool,
    pub sources: Vec<RetrievalHitSource>,
}

/// 两条分支的元数据
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalRouteBranches {
    pub local: BranchOutcome,
    pub cloud: BranchOutcome,
}

/// 路由检索结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrievalRouteResult {
    pub requested_routing: String,
    pub effective_routing: String,
    pub degraded: bool,
    pub degraded_reasons: Vec<String>,
    pub branches: RetrievalRouteBranches,
    pub hits: Vec<RetrievalRouteHit>,
    pub elapsed_ms: f64,
}
