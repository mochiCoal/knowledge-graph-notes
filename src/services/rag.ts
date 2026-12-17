import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { invokeCommand } from './tauri'
import type {
  BackendSettings,
  BackendSettingsView,
  CloudScopePreview,
  EmbeddingProfileView,
  IndexBuildMode,
  IndexBuildStartResult,
  IndexBuildTask,
  IndexFinishedEvent,
  IndexStatusView,
  IndexTaskProgress,
  InferenceProvider,
  ProviderKind,
  RetrievalFilters,
  RetrievalResult,
  RetrievalRouteResult,
  RetrievalRouting,
  RetrievalStatusView,
} from '@/types/rag'

export const INDEX_PROGRESS_EVENT = 'rag://index-progress'
export const INDEX_FINISHED_EVENT = 'rag://index-finished'

export interface RagErrorInfo {
  code: string | null
  message: string
}

const RAG_ERROR_PATTERN = /^([A-Z][A-Z0-9_]*):\s*([\s\S]*)$/

function rawErrorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message

  try {
    return JSON.stringify(error)
  } catch {
    return String(error)
  }
}

/** 拆分后端统一错误格式 `"CODE: 中文提示"`，界面只展示中文提示部分 */
export function parseRagError(error: unknown): RagErrorInfo {
  const raw = rawErrorMessage(error).trim()
  const match = raw.match(RAG_ERROR_PATTERN)
  if (!match) {
    return { code: null, message: raw || '操作失败，请稍后重试' }
  }

  return {
    code: match[1] ?? null,
    message: match[2]?.trim() || '操作失败，请稍后重试',
  }
}

export interface BackendSettingsPatch {
  embedding?: Partial<BackendSettings['embedding']>
  retrieval?: Partial<BackendSettings['retrieval']>
  chat?: Partial<BackendSettings['chat']>
  privacy?: Partial<BackendSettings['privacy']>
  index?: Partial<BackendSettings['index']>
  usage?: Partial<BackendSettings['usage']>
}

export interface UpsertInferenceProviderInput {
  id?: string | null
  kind: ProviderKind
  label: string
  baseUrl: string
  model: string
  apiKeyRef?: string | null
  timeoutMs?: number | null
  capabilities?: unknown
}

export interface CreateEmbeddingProfileInput {
  label: string
  providerId?: string | null
  model?: string | null
  normalize?: boolean | null
  chunkSize?: number | null
  chunkOverlap?: number | null
  allowedCourseIds?: string[] | null
  allowedTagIds?: string[] | null
}

export interface UpdateEmbeddingProfileInput {
  profileId: string
  label?: string | null
  chunkSize?: number | null
  chunkOverlap?: number | null
  allowedCourseIds?: string[] | null
  allowedTagIds?: string[] | null
}

export interface StartIndexBuildOptions {
  activateOnSuccess?: boolean
  fullScan?: boolean
}

export interface QueryRetrievalOptions {
  topK?: number | null
  routing?: RetrievalRouting | null
  filters?: RetrievalFilters | null
}

function mapRetrievalFilters(filters: RetrievalFilters | null | undefined): {
  courseIds: string[]
  knowledgePointIds: string[]
  tagIds: string[]
  minSimilarity: number | null
} | null {
  if (!filters) return null
  return {
    courseIds: filters.courseIds ?? [],
    knowledgePointIds: filters.knowledgePointIds ?? [],
    tagIds: filters.tagIds ?? [],
    minSimilarity: filters.minSimilarity ?? null,
  }
}

export function listenIndexProgress(
  handler: (progress: IndexTaskProgress) => void,
): Promise<UnlistenFn> {
  return listen<IndexTaskProgress>(INDEX_PROGRESS_EVENT, (event) => {
    handler(event.payload)
  })
}

export function listenIndexFinished(
  handler: (event: IndexFinishedEvent) => void,
): Promise<UnlistenFn> {
  return listen<IndexFinishedEvent>(INDEX_FINISHED_EVENT, (event) => {
    handler(event.payload)
  })
}

export const ragApi = {
  getBackendSettings(): Promise<BackendSettingsView> {
    return invokeCommand<BackendSettingsView>('get_backend_settings')
  },

  updateBackendSettings(patch: BackendSettingsPatch): Promise<BackendSettings> {
    return invokeCommand<BackendSettings>('update_backend_settings', { patch })
  },

  grantCloudConsent(): Promise<BackendSettings> {
    return invokeCommand<BackendSettings>('grant_cloud_consent')
  },

  revokeCloudConsent(): Promise<BackendSettings> {
    return invokeCommand<BackendSettings>('revoke_cloud_consent')
  },

  listInferenceProviders(): Promise<InferenceProvider[]> {
    return invokeCommand<InferenceProvider[]>('list_inference_providers')
  },

  upsertInferenceProvider(input: UpsertInferenceProviderInput): Promise<InferenceProvider> {
    return invokeCommand<InferenceProvider>('upsert_inference_provider', {
      id: input.id ?? null,
      kind: input.kind,
      label: input.label,
      baseUrl: input.baseUrl,
      model: input.model,
      apiKeyRef: input.apiKeyRef ?? null,
      timeoutMs: input.timeoutMs ?? null,
      capabilities: input.capabilities ?? null,
    })
  },

  setProviderApiKey(providerId: string, apiKey: string): Promise<InferenceProvider> {
    return invokeCommand<InferenceProvider>('set_provider_api_key', { providerId, apiKey })
  },

  deleteProviderApiKey(providerId: string): Promise<InferenceProvider> {
    return invokeCommand<InferenceProvider>('delete_provider_api_key', { providerId })
  },

  deleteInferenceProvider(providerId: string): Promise<void> {
    return invokeCommand<void>('delete_inference_provider', { providerId })
  },

  listEmbeddingProfiles(): Promise<EmbeddingProfileView[]> {
    return invokeCommand<EmbeddingProfileView[]>('list_embedding_profiles')
  },

  createEmbeddingProfile(input: CreateEmbeddingProfileInput): Promise<EmbeddingProfileView> {
    return invokeCommand<EmbeddingProfileView>('create_embedding_profile', {
      label: input.label,
      providerId: input.providerId ?? null,
      model: input.model ?? null,
      normalize: input.normalize ?? null,
      chunkSize: input.chunkSize ?? null,
      chunkOverlap: input.chunkOverlap ?? null,
      allowedCourseIds: input.allowedCourseIds ?? null,
      allowedTagIds: input.allowedTagIds ?? null,
    })
  },

  updateEmbeddingProfile(input: UpdateEmbeddingProfileInput): Promise<EmbeddingProfileView> {
    return invokeCommand<EmbeddingProfileView>('update_embedding_profile', {
      profileId: input.profileId,
      label: input.label ?? null,
      chunkSize: input.chunkSize ?? null,
      chunkOverlap: input.chunkOverlap ?? null,
      allowedCourseIds: input.allowedCourseIds ?? null,
      allowedTagIds: input.allowedTagIds ?? null,
    })
  },

  deleteEmbeddingProfile(profileId: string): Promise<void> {
    return invokeCommand<void>('delete_embedding_profile', { profileId })
  },

  setActiveEmbeddingProfile(profileId: string): Promise<EmbeddingProfileView> {
    return invokeCommand<EmbeddingProfileView>('set_active_embedding_profile', { profileId })
  },

  setCloudEmbeddingProfile(profileId: string | null): Promise<RetrievalStatusView> {
    return invokeCommand<RetrievalStatusView>('set_cloud_embedding_profile', { profileId })
  },

  previewCloudScope(profileId?: string | null): Promise<CloudScopePreview> {
    return invokeCommand<CloudScopePreview>('preview_cloud_scope', {
      profileId: profileId ?? null,
    })
  },

  startIndexBuild(
    profileId: string,
    mode: IndexBuildMode,
    options: StartIndexBuildOptions = {},
  ): Promise<IndexBuildStartResult> {
    return invokeCommand<IndexBuildStartResult>('start_index_build', {
      profileId,
      mode,
      activateOnSuccess: options.activateOnSuccess ?? true,
      fullScan: options.fullScan ?? false,
    })
  },

  cancelIndexBuild(taskId?: string | null): Promise<IndexBuildTask> {
    return invokeCommand<IndexBuildTask>('cancel_index_build', { taskId: taskId ?? null })
  },

  getIndexStatus(profileId?: string | null): Promise<IndexStatusView> {
    return invokeCommand<IndexStatusView>('get_index_status', { profileId: profileId ?? null })
  },

  queryIndex(query: string, topK?: number | null): Promise<RetrievalResult> {
    return invokeCommand<RetrievalResult>('query_index', { query, topK: topK ?? null })
  },

  queryRetrieval(
    query: string,
    options: QueryRetrievalOptions = {},
  ): Promise<RetrievalRouteResult> {
    return invokeCommand<RetrievalRouteResult>('query_retrieval', {
      query,
      topK: options.topK ?? null,
      routing: options.routing ?? null,
      filters: mapRetrievalFilters(options.filters),
    })
  },
}
