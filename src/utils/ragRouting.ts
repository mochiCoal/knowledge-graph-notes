import type {
  BranchOutcome,
  CloudScopePreview,
  EmbeddingProfileView,
  IndexBuildMode,
  IndexBuildTask,
  IndexTaskProgress,
  RetrievalRouting,
  RetrievalStatusView,
} from '@/types/rag'
import { formatNumber } from './format'
import { getIndexStatusPresentation, progressFromTask, type StatusTone } from './ragIndex'

export const CONSENT_FIXED_COPY =
  '云端索引会把全部笔记正文发送到所选服务商以生成向量，仅在你确认后开始。可随时取消；标记为"仅本地"的课程不会上传。'

export const CONSENT_CHECKBOX_LABEL = '我已阅读并确认上述外发内容与服务商'

export const REVOKE_CONSENT_MESSAGE =
  '撤销后将停止所有云端请求，云端索引不会被删除，可稍后重新授权或手动删除配置'

export const CLOUD_NO_AUTO_UPLOAD_COPY =
  '保存笔记不会自动上传，只有手动构建或刷新索引时才会发送允许范围内的正文。'

export const CLOUD_LOCAL_SUMMARY_COPY = '始终覆盖全部笔记并自动增量更新'

export const CLOUD_STALE_HINT = '内容或范围已更新，请手动刷新云端索引'

export const CLOUD_INCOMPATIBLE_HINT =
  '云端嵌入模型或维度已变更，旧索引不可用，请重建后重新绑定'

export const ROUTING_SCOPE_NOTE =
  '只影响之后的检索请求，不会重建索引，也不会改变本地常驻索引'

export const MANUAL_REFRESH_CONFIRM_PREFIX = '将把允许范围内容发送到云端服务商'

export const CLOUD_FULLTEXT_NOTICE =
  '云端嵌入会发送笔记全文正文，不等同于云端回答只发送片段；请确认外发预览后再授权或刷新。'

export const SCOPE_ALL_SUMMARY = '全部允许出网内容'

export interface RoutingOption {
  value: RetrievalRouting
  label: string
  description: string
}

export const RETRIEVAL_ROUTING_OPTIONS: RoutingOption[] = [
  {
    value: 'local_first',
    label: '本地优先',
    description: '优先使用本地结果，云端索引可用时补充云端结果。',
  },
  {
    value: 'cloud_first',
    label: '云端优先',
    description: '优先使用云端结果，云端不可用时使用本地结果。',
  },
  {
    value: 'hybrid',
    label: '混合检索',
    description: '合并本地和云端的检索结果，按相关性重新排序。',
  },
]

export function getRoutingOption(routing: string): RoutingOption | null {
  return RETRIEVAL_ROUTING_OPTIONS.find((option) => option.value === routing) ?? null
}

export function getRoutingLabel(routing: string): string {
  return getRoutingOption(routing)?.label ?? routing
}

export function getRoutingDescription(routing: string): string {
  return getRoutingOption(routing)?.description ?? ''
}

export interface RoutingDisabledInput {
  cloudConsent: boolean
  cloudEnabled: boolean
}

/** 云端优先 / 混合需要先授权并启用云端能力；本地优先始终可用 */
export function getRoutingDisabledReason(
  routing: RetrievalRouting,
  state: RoutingDisabledInput,
): string {
  if (routing === 'local_first') return ''
  if (!state.cloudConsent) return '需先完成云端授权并启用云端能力'
  if (!state.cloudEnabled) return '需先打开云端能力总开关'
  return ''
}

export function isRoutingSelectable(
  routing: RetrievalRouting,
  state: RoutingDisabledInput,
): boolean {
  return getRoutingDisabledReason(routing, state) === ''
}

const DEGRADED_REASON_TEXT: Record<string, string> = {
  not_bound: '尚未绑定云端索引，当前使用本地索引',
  consent_required: '尚未完成云端授权，当前使用本地索引',
  cloud_disabled: '云端能力未启用，当前使用本地索引',
  index_not_ready: '云端索引尚未就绪，当前使用本地索引',
  index_incompatible: '云端索引不兼容，当前使用本地索引',
  cloud_empty: '云端索引没有匹配结果，已使用本地结果',
  credential_missing: '云端服务缺少 API Key，当前使用本地索引',
  CREDENTIAL_NOT_FOUND: '云端服务缺少 API Key，请在云端服务配置中补全',
  CLOUD_AUTH_FAILED: '云端服务鉴权失败，请检查 API Key',
  CLOUD_RATE_LIMITED: '云端服务触发限流，请稍后重试',
  CLOUD_TIMEOUT: '云端服务请求超时，请稍后重试',
  CLOUD_UNAVAILABLE: '云端服务暂时不可用，当前使用本地索引',
  EMBEDDING_FAILED: '云端嵌入失败，当前使用本地索引',
  EMBEDDING_DIM_MISMATCH: '云端嵌入维度不一致，请检查模型设置',
  INDEX_INCOMPATIBLE: '云端索引不兼容，当前使用本地索引',
  local_not_ready: '本地索引尚未就绪',
}

export function describeDegradedReason(reason: string | null | undefined): string {
  if (!reason) return ''
  const trimmed = reason.trim()
  if (!trimmed) return ''
  const mapped = DEGRADED_REASON_TEXT[trimmed]
  if (mapped) return mapped
  const codePrefix = trimmed.split(':')[0]?.trim() ?? ''
  if (DEGRADED_REASON_TEXT[codePrefix]) return DEGRADED_REASON_TEXT[codePrefix]
  return `云端分支不可用（${trimmed}），当前使用本地索引`
}

export function formatDegradedReasons(reasons: string[] | null | undefined): string {
  if (!reasons || reasons.length === 0) return ''
  const seen = new Set<string>()
  const parts: string[] = []
  for (const reason of reasons) {
    const text = describeDegradedReason(reason)
    if (text && !seen.has(text)) {
      seen.add(text)
      parts.push(text)
    }
  }
  return parts.join('；')
}

export interface EffectiveRoutingSummary {
  configuredLabel: string
  effectiveLabel: string
  degraded: boolean
  notice: string
}

export function summarizeEffectiveRouting(
  status: Pick<
    RetrievalStatusView,
    'routing' | 'effective_routing' | 'degraded_reason'
  >,
): EffectiveRoutingSummary {
  const configuredLabel = getRoutingLabel(status.routing)
  const effectiveLabel = getRoutingLabel(status.effective_routing)
  const notice = status.degraded_reason
    ? describeDegradedReason(status.degraded_reason)
    : status.routing !== status.effective_routing
      ? `当前实际生效：${effectiveLabel}`
      : ''
  return {
    configuredLabel,
    effectiveLabel,
    degraded: Boolean(status.degraded_reason) || status.routing !== status.effective_routing,
    notice,
  }
}

export interface BranchPresentation {
  label: string
  tone: StatusTone
  detail: string
}

export function getBranchUnavailableReason(
  reason: string | null | undefined,
  errorCode?: string | null,
): string {
  const key = (reason ?? errorCode ?? '').trim()
  if (!key) return ''
  const mapping: Record<string, string> = {
    not_bound: '未绑定云端索引',
    consent_required: '云端未授权',
    cloud_disabled: '云端未启用',
    index_not_ready: '索引未就绪或构建中',
    index_incompatible: '索引不兼容',
    credential_missing: '缺少 API Key',
    CREDENTIAL_NOT_FOUND: '缺少 API Key',
    CLOUD_AUTH_FAILED: '鉴权失败',
    CLOUD_RATE_LIMITED: '触发限流',
    CLOUD_TIMEOUT: '请求超时',
    CLOUD_UNAVAILABLE: '服务不可用',
    EMBEDDING_DIM_MISMATCH: '维度不一致',
    local_not_ready: '本地索引未就绪',
  }
  if (mapping[key]) return mapping[key]
  const mapped = describeDegradedReason(key)
  return mapped || key
}

export function getBranchPresentation(
  outcome: Pick<BranchOutcome, 'status' | 'reason' | 'error_code'>,
): BranchPresentation {
  const detail = getBranchUnavailableReason(outcome.reason, outcome.error_code)
  switch (outcome.status) {
    case 'ok':
      return { label: '正常', tone: 'success', detail: '' }
    case 'empty':
      return { label: '无结果', tone: 'neutral', detail: '未命中相关内容' }
    case 'skipped':
      return {
        label: '已跳过',
        tone: 'warning',
        detail: detail || '分支条件未满足',
      }
    case 'failed':
      return {
        label: '失败',
        tone: 'danger',
        detail: detail || '分支执行失败',
      }
    default:
      return { label: outcome.status, tone: 'neutral', detail }
  }
}

export interface ParsedScope {
  all: boolean
  courseIds: string[]
  tagIds: string[]
}

export function parseScopeValue(
  scope: string | null | undefined,
  fallbackCourseIds: string[] = [],
  fallbackTagIds: string[] = [],
): ParsedScope {
  const trimmed = (scope ?? '').trim()
  if (!trimmed || trimmed === 'all') {
    return { all: true, courseIds: [], tagIds: [] }
  }
  try {
    const parsed = JSON.parse(trimmed) as { course_ids?: unknown; tag_ids?: unknown }
    const readIds = (value: unknown): string[] =>
      Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : []
    const courseIds = readIds(parsed.course_ids)
    const tagIds = readIds(parsed.tag_ids)
    if (courseIds.length === 0 && tagIds.length === 0) {
      return {
        all: fallbackCourseIds.length === 0 && fallbackTagIds.length === 0,
        courseIds: [...fallbackCourseIds],
        tagIds: [...fallbackTagIds],
      }
    }
    return { all: false, courseIds, tagIds }
  } catch {
    return {
      all: fallbackCourseIds.length === 0 && fallbackTagIds.length === 0,
      courseIds: [...fallbackCourseIds],
      tagIds: [...fallbackTagIds],
    }
  }
}

export function getScopeSummary(input: {
  scope: string
  allowed_course_ids?: string[]
  allowed_tag_ids?: string[]
}): string {
  const parsed = parseScopeValue(
    input.scope,
    input.allowed_course_ids ?? [],
    input.allowed_tag_ids ?? [],
  )
  if (parsed.all) return SCOPE_ALL_SUMMARY
  return `课程 ${parsed.courseIds.length} 个 / 标签 ${parsed.tagIds.length} 个`
}

export function getProfileScopeSummary(
  profile: Pick<EmbeddingProfileView, 'scope' | 'allowed_course_ids' | 'allowed_tag_ids'>,
): string {
  return getScopeSummary(profile)
}

export function isCloudProfile(profile: Pick<EmbeddingProfileView, 'role'>): boolean {
  return profile.role === 'cloud'
}

export function getCloudProfileStatusHint(
  profile: Pick<EmbeddingProfileView, 'status' | 'is_cloud_bound'>,
): string {
  if (profile.status === 'stale') return CLOUD_STALE_HINT
  if (profile.status === 'incompatible') return CLOUD_INCOMPATIBLE_HINT
  if (profile.status === 'absent') return '尚未构建云端索引，请完成首次构建后再绑定'
  if (profile.status === 'building') {
    return profile.is_cloud_bound
      ? '正在刷新云端索引，完成后自动切换'
      : '正在构建云端索引，请等待完成。'
  }
  if (profile.status === 'error') return '上次云端构建失败，请查看错误信息后重试'
  if (profile.status === 'partial') return '上次云端构建被中断，可继续构建补齐剩余内容'
  return ''
}

export interface CloudGateInput {
  cloudConsent: boolean
  cloudEnabled: boolean
  cloudBound: boolean
  credentialMissing?: boolean
}

/** 云端请求前置条件（不含绑定）：授权、总开关、凭据；空串表示可用 */
export function getRequestGateMessage(input: {
  cloudConsent: boolean
  cloudEnabled: boolean
  credentialMissing?: boolean
}): string {
  if (!input.cloudConsent) {
    return '云端尚未授权：请点击「授权并启用云端」阅读外发说明并确认'
  }
  if (!input.cloudEnabled) {
    return '云端能力未启用：请打开云端能力总开关'
  }
  if (input.credentialMissing) {
    return '云端服务缺少 API Key：请在云端服务配置中设置 API Key'
  }
  return ''
}

/** 云端能力当前不可用原因与操作引导；空串表示可用 */
export function getCloudGateMessage(input: CloudGateInput): string {
  const requestGate = getRequestGateMessage(input)
  if (requestGate) return requestGate
  if (!input.cloudBound) {
    return '尚未绑定云端索引：请先构建并绑定一个云端索引配置'
  }
  return ''
}

export function resolveCloudManualRefreshPlan(
  profile: Pick<EmbeddingProfileView, 'status' | 'resumable'>,
): { mode: IndexBuildMode; fullScan: boolean } {
  if (profile.status === 'ready' || profile.status === 'stale') {
    return { mode: 'incremental', fullScan: true }
  }
  if (
    profile.resumable &&
    (profile.status === 'partial' || profile.status === 'error')
  ) {
    return { mode: 'resume', fullScan: false }
  }
  if (profile.status === 'incompatible' || profile.status === 'absent') {
    return { mode: 'full', fullScan: false }
  }
  if (profile.resumable) {
    return { mode: 'resume', fullScan: false }
  }
  return { mode: 'full', fullScan: false }
}

export function getCloudBindingAvailability(
  profile: Pick<EmbeddingProfileView, 'role' | 'status' | 'is_cloud_bound'>,
  isProfileRunning: boolean,
): { allowed: boolean; reason: string } {
  if (profile.role !== 'cloud') {
    return { allowed: false, reason: '仅云端索引配置可绑定为云端索引' }
  }
  if (profile.is_cloud_bound) {
    return { allowed: false, reason: '该配置已是当前云端索引' }
  }
  if (isProfileRunning || profile.status === 'building') {
    return { allowed: false, reason: '云端索引构建进行中，请等待完成或先取消' }
  }
  if (profile.status === 'incompatible') {
    return { allowed: false, reason: '云端索引不兼容，请先全量重建后再绑定' }
  }
  if (profile.status !== 'ready' && profile.status !== 'stale') {
    return {
      allowed: false,
      reason: `仅就绪或已过期的云端索引可绑定（当前状态：${getIndexStatusPresentation(profile.status).label}）`,
    }
  }
  return { allowed: true, reason: '' }
}

export function getCloudDeleteAvailability(
  profile: Pick<EmbeddingProfileView, 'role' | 'status' | 'is_cloud_bound'>,
  isProfileRunning: boolean,
): { allowed: boolean; reason: string } {
  if (profile.is_cloud_bound) {
    return { allowed: false, reason: '当前云端索引不能删除，请先解绑' }
  }
  if (isProfileRunning || profile.status === 'building') {
    return { allowed: false, reason: '云端索引构建进行中，暂不能删除该配置' }
  }
  return { allowed: true, reason: '' }
}

export function getCloudBuildAvailability(
  profile: Pick<EmbeddingProfileView, 'status'>,
  isProfileRunning: boolean,
): { allowed: boolean; reason: string } {
  if (isProfileRunning || profile.status === 'building') {
    return { allowed: false, reason: '云端索引构建进行中，请等待完成或先取消' }
  }
  return { allowed: true, reason: '' }
}

export function getCloudResumeAvailability(
  profile: Pick<EmbeddingProfileView, 'status' | 'resumable'>,
  isProfileRunning: boolean,
): { allowed: boolean; reason: string } {
  if (isProfileRunning || profile.status === 'building') {
    return { allowed: false, reason: '云端索引构建进行中，请等待完成或先取消' }
  }
  if (!profile.resumable) {
    return { allowed: false, reason: '当前配置没有可续建的云端构建任务' }
  }
  return { allowed: true, reason: '' }
}

export function getManualRefreshAvailability(
  profile: Pick<EmbeddingProfileView, 'id' | 'role' | 'status' | 'is_cloud_bound'>,
  gate: CloudGateInput,
  isProfileRunning: boolean,
): { allowed: boolean; reason: string } {
  if (profile.role !== 'cloud') {
    return { allowed: false, reason: '仅云端索引配置可手动刷新' }
  }
  if (!profile.is_cloud_bound) {
    return { allowed: false, reason: '请先绑定该云端索引配置后再手动刷新' }
  }
  const gateMessage = getCloudGateMessage({ ...gate, cloudBound: true })
  if (gateMessage) return { allowed: false, reason: gateMessage }
  if (isProfileRunning || profile.status === 'building') {
    return { allowed: false, reason: '云端索引构建进行中，请等待完成或先取消' }
  }
  return { allowed: true, reason: '' }
}

export interface CloudPreviewLines {
  scopeLine: string
  volumeLine: string
  excludedLine: string
}

export function formatCloudPreviewLines(preview: CloudScopePreview): CloudPreviewLines {
  return {
    scopeLine:
      `允许范围：课程 ${formatNumber(preview.allowed_course_count)} / ` +
      `知识点 ${formatNumber(preview.allowed_point_count)} / ` +
      `笔记 ${formatNumber(preview.allowed_note_count)}`,
    volumeLine:
      `预计上传：${formatNumber(preview.estimated_chunk_count)} 个文本块 / ` +
      `${formatNumber(preview.estimated_char_count)} 字符 / ` +
      `${formatNumber(preview.estimated_batch_count)} 个请求批次`,
    excludedLine:
      `仅本地排除：课程 ${formatNumber(preview.excluded_course_count)} / ` +
      `知识点 ${formatNumber(preview.excluded_point_count)} / ` +
      `笔记 ${formatNumber(preview.excluded_note_count)}`,
  }
}

export function maskBaseUrl(raw: string | null | undefined): string {
  const trimmed = (raw ?? '').trim()
  if (!trimmed) return '未配置服务地址'
  try {
    const url = new URL(trimmed)
    url.username = ''
    url.password = ''
    url.search = ''
    url.hash = ''
    return url.toString().replace(/\/$/, '')
  } catch {
    return trimmed.replace(/\/\/[^/@]*@/, '//')
  }
}

export interface ConsentSummaryInput {
  providerLabel?: string | null
  baseUrl?: string | null
  model?: string | null
  scopeSummary: string
  preview: CloudScopePreview | null
}

export interface ConsentSummary {
  fixedCopy: string
  providerLine: string
  modelLine: string
  scopeLine: string
  excludedLine: string
  uploadLine: string
}

export function buildConsentSummary(input: ConsentSummaryInput): ConsentSummary {
  const providerLabel = input.providerLabel?.trim() || '未选择服务商'
  const baseUrl = maskBaseUrl(input.baseUrl)
  const model = input.model?.trim() || '未指定模型'
  if (input.preview) {
    const lines = formatCloudPreviewLines(input.preview)
    return {
      fixedCopy: CONSENT_FIXED_COPY,
      providerLine: `服务商：${providerLabel}（${baseUrl}）`,
      modelLine: `嵌入模型：${model}`,
      scopeLine: `允许范围：${input.scopeSummary}；${lines.scopeLine}`,
      excludedLine: lines.excludedLine,
      uploadLine: lines.volumeLine,
    }
  }
  return {
    fixedCopy: CONSENT_FIXED_COPY,
    providerLine: `服务商：${providerLabel}（${baseUrl}）`,
    modelLine: `嵌入模型：${model}`,
    scopeLine: `允许范围：${input.scopeSummary}`,
    excludedLine: '仅本地排除：正在统计',
    uploadLine: '预计上传：正在统计',
  }
}

export function buildManualRefreshConfirmMessage(
  profileLabel: string,
  preview: CloudScopePreview | null,
  mode: IndexBuildMode = 'incremental',
  providerLabel?: string,
): string {
  const action = mode === 'full' ? '重新构建' : mode === 'resume' ? '继续构建' : '手动刷新'
  const provider = providerLabel ? `「${providerLabel}」` : ''
  const base = `确定${action}云端索引「${profileLabel}」吗？${MANUAL_REFRESH_CONFIRM_PREFIX}${provider}。`
  if (!preview) {
    return `${base}外发范围与预计上传量正在统计，刷新前会发送当前允许范围的笔记正文。`
  }
  const lines = formatCloudPreviewLines(preview)
  return `${base}${lines.scopeLine}；${lines.volumeLine}；${lines.excludedLine}。`
}

export type ProgressMap = Record<string, IndexTaskProgress>

export function progressKeyFor(entry: Pick<IndexTaskProgress, 'task_id' | 'profile_id'>): string {
  const taskId = entry.task_id?.trim()
  if (taskId) return taskId
  return entry.profile_id
}

/** 将新的进度事件按 task_id 归并；同一配置的旧任务条目会被替换 */
export function mergeProgressEvent(current: ProgressMap, incoming: IndexTaskProgress): ProgressMap {
  const key = progressKeyFor(incoming)
  const next: ProgressMap = {}
  for (const [existingKey, existing] of Object.entries(current)) {
    if (existingKey === key) continue
    if (existing.profile_id === incoming.profile_id) continue
    next[existingKey] = existing
  }
  next[key] = incoming
  return next
}

export function removeProgressEntry(
  current: ProgressMap,
  criteria: { taskId?: string | null; profileId?: string | null },
): ProgressMap {
  const taskId = criteria.taskId?.trim() ?? ''
  const profileId = criteria.profileId?.trim() ?? ''
  const next: ProgressMap = {}
  for (const [key, entry] of Object.entries(current)) {
    if (taskId && (key === taskId || entry.task_id === taskId)) continue
    if (!taskId && profileId && entry.profile_id === profileId) continue
    next[key] = entry
  }
  return next
}

/**
 * 用当前运行中的任务同步进度表：保留已有同任务进度事件的阶段与 ETA，
 * 为缺少事件的任务生成初始进度，并移除已不在运行的任务。
 */
export function syncProgressWithTasks(
  current: ProgressMap,
  tasks: IndexBuildTask[],
): ProgressMap {
  const running = tasks.filter((task) => task.status === 'running')
  const next: ProgressMap = {}
  for (const task of running) {
    const existing =
      current[task.id] ??
      Object.values(current).find((entry) => entry.profile_id === task.profile_id)
    if (existing) {
      next[task.id] = { ...existing, task_id: task.id, profile_id: task.profile_id }
    } else {
      next[task.id] = progressFromTask(task)
    }
  }
  return next
}

export function listProgressEntries(map: ProgressMap): IndexTaskProgress[] {
  return Object.values(map).sort((left, right) =>
    left.task_id.localeCompare(right.task_id),
  )
}

export const RAG_ERROR_GUIDANCE: Record<string, string> = {
  CONSENT_REQUIRED: '尚未授权云端数据外发，请先阅读外发说明并确认授权',
  CLOUD_NOT_ENABLED: '云端能力未启用，请先打开云端能力总开关',
  CREDENTIAL_NOT_FOUND: '未找到云端服务凭据，请在云端服务配置中设置 API Key',
  CLOUD_AUTH_FAILED: '云端服务鉴权失败，请检查 API Key 是否正确',
  CLOUD_RATE_LIMITED: '云端服务限流，请稍后重试',
  CLOUD_TIMEOUT: '云端服务请求超时，请检查网络后重试',
  CLOUD_UNAVAILABLE: '云端服务暂时不可用，请稍后重试',
  EMBEDDING_DIM_MISMATCH: '云端嵌入维度与索引配置不一致，请检查模型设置',
  EMBEDDING_FAILED: '云端嵌入失败，请检查云端服务配置后重试',
  INDEX_INCOMPATIBLE: '云端索引不兼容，请全量重建后重新绑定',
  INDEX_PROFILE_IN_USE: '索引配置正在使用或构建中，请先解绑或等待构建结束',
}

export function getRagErrorGuidance(code: string | null | undefined): string {
  if (!code) return ''
  return RAG_ERROR_GUIDANCE[code] ?? ''
}

export function isConsentGuidingError(code: string | null | undefined): boolean {
  return code === 'CONSENT_REQUIRED'
}

export function isCloudEnableGuidingError(code: string | null | undefined): boolean {
  return code === 'CLOUD_NOT_ENABLED'
}
