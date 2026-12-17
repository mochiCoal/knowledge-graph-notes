import type {
  EmbeddingProfileView,
  IndexBuildMode,
  IndexBuildTask,
  IndexStatus,
  IndexTaskProgress,
} from '@/types/rag'
import { formatDate, formatNumber } from './format'

export type StatusTone = 'neutral' | 'accent' | 'success' | 'warning' | 'danger'

export interface StatusPresentation {
  label: string
  tone: StatusTone
  hint: string
}

export interface ActionAvailability {
  allowed: boolean
  reason: string
}

export type SwitchPlan =
  | { kind: 'direct' }
  | { kind: 'build'; mode: IndexBuildMode }
  | { kind: 'blocked'; reason: string }

const LOCAL_MODEL_NAME = 'bge-small-zh-v1.5'
const LOCAL_MODEL_DIM = 512
const LOCAL_CHUNKS_PER_MINUTE = 1200

export const LOCAL_EMBEDDING_MODEL = {
  name: LOCAL_MODEL_NAME,
  dim: LOCAL_MODEL_DIM,
} as const

const STATUS_PRESENTATIONS: Record<IndexStatus, StatusPresentation> = {
  absent: {
    label: '未构建',
    tone: 'neutral',
    hint: '尚未建立本地索引，可开始首次构建。',
  },
  building: {
    label: '构建中',
    tone: 'accent',
    hint: '正在构建索引，请等待完成。',
  },
  ready: {
    label: '就绪',
    tone: 'success',
    hint: '',
  },
  stale: {
    label: '已过期',
    tone: 'warning',
    hint: '内容已更新，建议增量更新或重建',
  },
  incompatible: {
    label: '不兼容',
    tone: 'danger',
    hint: '嵌入模型或分块参数已变化，旧索引不可用，请重建后切换',
  },
  error: {
    label: '构建失败',
    tone: 'danger',
    hint: '上次构建失败，请查看错误信息后重试',
  },
  partial: {
    label: '部分完成',
    tone: 'warning',
    hint: '上次构建被中断，可继续构建补齐剩余内容',
  },
}

const ALLOWED: ActionAvailability = { allowed: true, reason: '' }

export function getIndexStatusPresentation(status: IndexStatus): StatusPresentation {
  return STATUS_PRESENTATIONS[status] ?? { label: status, tone: 'neutral', hint: '' }
}

export function getStatusLabel(status: IndexStatus): string {
  return getIndexStatusPresentation(status).label
}

export function getStatusTone(status: IndexStatus): StatusTone {
  return getIndexStatusPresentation(status).tone
}

export function getStatusHint(status: IndexStatus): string {
  return getIndexStatusPresentation(status).hint
}

/** 配置列表 / 当前索引卡片使用的状态提示；生效配置重建中优先展示旧索引仍可用的说明 */
export function getProfileStatusHint(
  profile: Pick<EmbeddingProfileView, 'status' | 'is_active'>,
): string {
  if (profile.status === 'building' && profile.is_active) {
    return '当前仍在用旧索引，完成后自动切换'
  }
  return getStatusHint(profile.status)
}

export function resolveSwitchPlan(
  profile: Pick<
    EmbeddingProfileView,
    'is_active' | 'status' | 'resumable'
  >,
  hasRunningTask: boolean,
): SwitchPlan {
  if (profile.is_active) {
    return { kind: 'blocked', reason: '该配置已是当前生效索引' }
  }
  if (hasRunningTask || profile.status === 'building') {
    return { kind: 'blocked', reason: '已有索引构建任务进行中，请等待完成或先取消' }
  }
  if (profile.status === 'ready') {
    return { kind: 'direct' }
  }
  if (
    profile.resumable &&
    (profile.status === 'stale' || profile.status === 'partial' || profile.status === 'error')
  ) {
    return { kind: 'build', mode: 'resume' }
  }
  if (profile.status === 'stale') {
    return { kind: 'build', mode: 'incremental' }
  }
  return { kind: 'build', mode: 'full' }
}

export function shouldConfirmSwitch(plan: SwitchPlan): boolean {
  return plan.kind === 'build'
}

export function estimateLocalMinutes(chunkCount: number): number {
  if (!Number.isFinite(chunkCount) || chunkCount <= 0) return 1
  return Math.max(1, Math.ceil(chunkCount / LOCAL_CHUNKS_PER_MINUTE))
}

export function buildSwitchConfirmMessage(
  profile: Pick<EmbeddingProfileView, 'chunk_count'>,
): string {
  const count = profile.chunk_count
  if (Number.isFinite(count) && count > 0) {
    const minutes = estimateLocalMinutes(count)
    return (
      '切换嵌入模型需要重建索引。重建期间当前索引仍可使用，完成后自动切换。' +
      `预计处理 ${formatNumber(count)} 个文本块，预计耗时约 ${minutes} 分钟。`
    )
  }

  return (
    '切换嵌入模型需要重建索引。重建期间当前索引仍可使用，完成后自动切换。' +
    '预计处理的文本块数量正在统计，预计耗时取决于本机性能。'
  )
}

export function getDeleteAvailability(
  profile: Pick<EmbeddingProfileView, 'is_active' | 'status'>,
  hasRunningTask: boolean,
): ActionAvailability {
  if (profile.is_active) {
    return { allowed: false, reason: '当前生效索引不能删除，请先切换到其他配置' }
  }
  if (hasRunningTask || profile.status === 'building') {
    return { allowed: false, reason: '索引构建进行中，暂不能删除该配置' }
  }
  return ALLOWED
}

export function canDeleteProfile(
  profile: Pick<EmbeddingProfileView, 'is_active' | 'status'>,
  hasRunningTask: boolean,
): boolean {
  return getDeleteAvailability(profile, hasRunningTask).allowed
}

export function getEditAvailability(
  profile: Pick<EmbeddingProfileView, 'status'>,
  hasRunningTask: boolean,
): ActionAvailability {
  if (hasRunningTask || profile.status === 'building') {
    return { allowed: false, reason: '索引构建进行中，请等待完成后再编辑' }
  }
  return ALLOWED
}

export function getRebuildAvailability(
  profile: Pick<EmbeddingProfileView, 'status'>,
  hasRunningTask: boolean,
): ActionAvailability {
  if (hasRunningTask || profile.status === 'building') {
    return { allowed: false, reason: '已有索引构建任务进行中，请等待完成或先取消' }
  }
  return ALLOWED
}

export function getResumeAvailability(
  profile: Pick<EmbeddingProfileView, 'status' | 'resumable'>,
  hasRunningTask: boolean,
): ActionAvailability {
  if (hasRunningTask || profile.status === 'building') {
    return { allowed: false, reason: '已有索引构建任务进行中，请等待完成或先取消' }
  }
  if (!profile.resumable) {
    return { allowed: false, reason: '当前配置没有可续建的索引构建任务' }
  }
  return ALLOWED
}

export function clampPercent(value: number): number {
  if (!Number.isFinite(value)) return 0
  return Math.min(100, Math.max(0, Math.round(value)))
}

export function calculateProgressPercent(processed: number, total: number): number {
  if (!Number.isFinite(processed) || !Number.isFinite(total) || total <= 0) return 0
  return clampPercent((Math.max(0, processed) / total) * 100)
}

export function formatProgressPercent(value: number): string {
  return `${clampPercent(value)}%`
}

export function formatProgressCounts(processed: number, total: number): string {
  const processedText = formatNumber(Number.isFinite(processed) ? Math.max(0, processed) : 0)
  const totalText = Number.isFinite(total) && total > 0 ? formatNumber(total) : '—'
  return `${processedText} / ${totalText}`
}

export function formatEta(etaSeconds: number | null | undefined): string {
  if (
    etaSeconds === null ||
    etaSeconds === undefined ||
    !Number.isFinite(etaSeconds) ||
    etaSeconds < 0
  ) {
    return '估算中'
  }

  const total = Math.round(etaSeconds)
  if (total < 60) return `约 ${total} 秒`

  const minutes = Math.floor(total / 60)
  const seconds = total % 60
  return seconds === 0 ? `约 ${minutes} 分钟` : `约 ${minutes} 分 ${seconds} 秒`
}

export function formatBuildPhase(phase: IndexTaskProgress['phase']): string {
  const labels: Record<IndexTaskProgress['phase'], string> = {
    planning: '规划索引范围',
    embedding: '生成文本向量',
    writing: '写入索引块',
    finalizing: '切换索引代次',
  }
  return labels[phase] ?? '正在构建索引'
}

export function formatBuildMode(mode: IndexBuildMode): string {
  const labels: Record<IndexBuildMode, string> = {
    full: '全量构建',
    resume: '继续构建',
    incremental: '增量更新',
  }
  return labels[mode] ?? '构建'
}

export function formatLastIndexedAt(value: string | null): string {
  if (!value) return '尚未索引'
  return formatDate(value) || '—'
}

export function progressFromTask(task: IndexBuildTask): IndexTaskProgress {
  const message =
    task.mode === 'resume'
      ? '正在继续构建索引'
      : task.mode === 'incremental'
        ? '正在增量更新索引'
        : '正在构建索引'

  return {
    task_id: task.id,
    profile_id: task.profile_id,
    mode: task.mode,
    phase: 'planning',
    processed_chunks: task.processed_chunks,
    total_chunks: task.total_chunks,
    embedded_chunks: task.embedded_chunks,
    percent: calculateProgressPercent(task.processed_chunks, task.total_chunks),
    eta_seconds: null,
    message,
  }
}
