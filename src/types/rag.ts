/** 检索与推理后端（RAG）相关类型，字段与 Rust 端 snake_case 响应保持一致 */

export type ProviderKind = 'ollama' | 'openai_compatible' | 'local_onnx'

export type IndexBuildMode = 'full' | 'resume' | 'incremental'

/** `rag://index-finished` 事件 outcome 仍为 success / failed / cancelled */
export type IndexBuildOutcome = 'success' | 'failed' | 'cancelled'

/** `rag_index_builds.status` 与后端数据库 CHECK 约束保持一致 */
export type IndexBuildTaskStatus =
  | 'running'
  | 'succeeded'
  | 'failed'
  | 'cancelled'
  | 'interrupted'

export type IndexStatus =
  | 'absent'
  | 'building'
  | 'ready'
  | 'stale'
  | 'incompatible'
  | 'error'
  | 'partial'

export type RetrievalRouting = 'local_first' | 'cloud_first' | 'hybrid'

export interface EmbeddingSettings {
  mode: 'local' | 'cloud'
  active_profile_id: string | null
  auto_update: boolean
  chunk_size: number
  chunk_overlap: number
}

export interface RetrievalSettings {
  routing: RetrievalRouting
  cloud_profile_id: string | null
}

export interface ChatSettings {
  default_provider_id: string | null
  routing: string
  allow_cloud_fallback: boolean
  cloud_enabled: boolean
}

export interface PrivacySettings {
  local_only_course_ids: string[]
  local_only_tag_ids: string[]
  cloud_consent_at: string | null
}

export interface IndexSettings {
  batch_size: number
  max_concurrency: number
}

export interface UsageSettings {
  retention_days: number
}

export interface BackendSettings {
  embedding: EmbeddingSettings
  retrieval: RetrievalSettings
  chat: ChatSettings
  privacy: PrivacySettings
  index: IndexSettings
  usage: UsageSettings
}

export interface InferenceProvider {
  id: string
  kind: ProviderKind
  label: string
  base_url: string
  model: string
  api_key_ref: string | null
  has_api_key: boolean
  capabilities: unknown
  timeout_ms: number
  enabled: boolean
  is_builtin: boolean
  created_at: string
  updated_at: string
}

export interface EmbeddingProfile {
  id: string
  provider_id: string
  label: string
  model: string
  dim: number
  normalize: boolean
  chunk_size: number
  chunk_overlap: number
  scope: string
  created_at: string
  updated_at: string
}

export interface EmbeddingProfileView extends EmbeddingProfile {
  status: IndexStatus
  active_generation: number
  building_generation: number | null
  chunk_count: number
  last_indexed_at: string | null
  last_error: string | null
  status_updated_at: string
  is_active: boolean
  is_queryable: boolean
  resumable: boolean
  role: string
  is_cloud_bound: boolean
  allowed_course_ids: string[]
  allowed_tag_ids: string[]
}

export interface IndexBuildTask {
  id: string
  profile_id: string
  generation: number
  mode: IndexBuildMode
  status: IndexBuildTaskStatus
  processed_chunks: number
  total_chunks: number
  embedded_chunks: number
  last_error: string | null
  started_at: string
  updated_at: string
  finished_at: string | null
}

export interface IndexStatusView {
  profile_id: string | null
  status: IndexStatus
  is_queryable: boolean
  active_generation: number
  building_generation: number | null
  resumable: boolean
  chunk_count: number
  last_indexed_at: string | null
  last_error: string | null
  updated_at: string
  active_task: IndexBuildTask | null
}

export type IndexStatusSnapshot = IndexStatusView

export interface RetrievalStatusView {
  routing: RetrievalRouting
  cloud_profile_id: string | null
  local_profile_id: string | null
  cloud_bound: boolean
  cloud_queryable: boolean
  cloud_status: IndexStatusView | null
  cloud_consent: boolean
  cloud_consent_at: string | null
  cloud_enabled: boolean
  effective_routing: RetrievalRouting
  degraded_reason: string | null
}

export interface BackendSettingsView extends BackendSettings {
  index_status: IndexStatusView
  retrieval_status: RetrievalStatusView
}

/** 云端索引外发范围只读预览 */
export interface CloudScopePreview {
  profile_id: string | null
  scope: string
  allowed_course_count: number
  allowed_point_count: number
  allowed_note_count: number
  excluded_course_count: number
  excluded_point_count: number
  excluded_note_count: number
  estimated_chunk_count: number
  estimated_char_count: number
  estimated_batch_count: number
  local_only_course_ids: string[]
  local_only_tag_ids: string[]
}

export interface IndexTaskProgress {
  task_id: string
  profile_id: string
  mode: IndexBuildMode
  phase: 'planning' | 'embedding' | 'writing' | 'finalizing'
  processed_chunks: number
  total_chunks: number
  embedded_chunks: number
  percent: number
  eta_seconds: number | null
  message: string
}

export interface IndexFinishedEvent {
  task_id: string
  profile_id: string
  mode: IndexBuildMode
  outcome: IndexBuildOutcome
  status: IndexStatus
  chunk_count: number
  active_profile_id: string | null
  error_code: string | null
  message: string
  finished_at: string
}

export interface IndexBuildStartResult {
  task_id: string
  profile_id: string
  generation: number
}

export interface RetrievalHit {
  chunk_id: string
  chunk_index: number
  content: string
  heading: string
  source_kind: string
  source_id: string
  note_id: string | null
  knowledge_point_id: string | null
  course_id: string | null
  score: number
}

export interface RetrievalResult {
  profile_id: string
  model: string
  dim: number
  stale: boolean
  hits: RetrievalHit[]
  elapsed_ms: number
}

/** 路由检索过滤条件；作为 Tauri 嵌套参数时使用 camelCase 键 */
export interface RetrievalFilters {
  courseIds?: string[]
  knowledgePointIds?: string[]
  tagIds?: string[]
  minSimilarity?: number | null
}

export type RetrievalBranchStatus = 'ok' | 'empty' | 'skipped' | 'failed'

export interface BranchOutcome {
  status: RetrievalBranchStatus | string
  reason: string | null
  error_code: string | null
  profile_id: string | null
  model: string | null
  dim: number | null
  hit_count: number
  stale: boolean
  elapsed_ms: number
}

export interface RetrievalHitSource {
  branch: string
  rank: number
  raw_score: number
  rrf_contribution: number | null
}

export interface RetrievalRouteHit {
  chunk_id: string
  chunk_index: number
  content: string
  heading: string
  source_kind: string
  source_id: string
  note_id: string | null
  knowledge_point_id: string | null
  course_id: string | null
  score: number
  stale: boolean
  sources: RetrievalHitSource[]
}

export interface RetrievalRouteBranches {
  local: BranchOutcome
  cloud: BranchOutcome
}

export interface RetrievalRouteResult {
  requested_routing: RetrievalRouting
  effective_routing: RetrievalRouting
  degraded: boolean
  degraded_reasons: string[]
  branches: RetrievalRouteBranches
  hits: RetrievalRouteHit[]
  elapsed_ms: number
}
