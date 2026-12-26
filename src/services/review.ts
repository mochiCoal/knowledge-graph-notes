import { invokeCommand } from './tauri'
import type {
  GetReviewStatsInput,
  ListReviewCardsInput,
  ListReviewCardsResult,
  NoteReviewSummary,
  PreviewNoteCardsInput,
  PreviewNoteCardsResult,
  PreviewReviewResult,
  PurgeOrphanedReviewCardsResult,
  ResyncReviewCardsResult,
  ReviewOverview,
  ReviewQueueResult,
  ReviewSettingsView,
  ReviewStatsResult,
  SubmitReviewInput,
  SubmitReviewResult,
  UndoLastReviewResult,
  UpdateReviewSettingsInput,
} from '@/types/review'

export interface ReviewErrorInfo {
  code: string | null
  message: string
}

export interface ReviewQueueScopeInput {
  knowledgePointId: string
  includeDescendants?: boolean
}

export const REVIEW_ERROR_CODES = [
  'REVIEW_NOTE_NOT_FOUND',
  'REVIEW_CARD_NOT_FOUND',
  'REVIEW_CARD_ORPHANED',
  'REVIEW_INVALID_RATING',
  'REVIEW_REQUEST_INVALID',
  'REVIEW_REQUEST_CONFLICT',
  'REVIEW_VALIDATION_FAILED',
  'REVIEW_SETTINGS_INVALID',
  'REVIEW_MODEL_MISMATCH',
  'REVIEW_UNDO_NOT_ALLOWED',
  'REVIEW_SCOPE_INVALID',
] as const

const REVIEW_ERROR_PATTERN =
  /^(REVIEW_[A-Z0-9_]+|MASTERY_[A-Z0-9_]+|COURSE_NOT_FOUND):\s*([\s\S]*)$/

function rawErrorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message

  try {
    return JSON.stringify(error)
  } catch {
    return String(error)
  }
}

/** 拆分后端统一错误格式 `"REVIEW_<CODE>: 中文提示"`；无前缀错误原样展示 */
export function parseReviewError(error: unknown): ReviewErrorInfo {
  const raw = rawErrorMessage(error).trim()
  const match = raw.match(REVIEW_ERROR_PATTERN)
  if (!match) {
    return { code: null, message: raw || '操作失败，请稍后重试' }
  }

  return {
    code: match[1] ?? null,
    message: match[2]?.trim() || '操作失败，请稍后重试',
  }
}

/**
 * 复习模块全部后端命令封装。
 *
 * 只通过 `invokeCommand` 访问 Tauri 命令；不在服务层缓存状态或做调度。
 */
export const reviewApi = {
  previewNoteCards(input: PreviewNoteCardsInput): Promise<PreviewNoteCardsResult> {
    return invokeCommand<PreviewNoteCardsResult>('preview_note_cards', {
      content: input.content,
      noteId: input.noteId ?? null,
    })
  },

  getNoteReviewSummary(noteId: string): Promise<NoteReviewSummary> {
    return invokeCommand<NoteReviewSummary>('get_note_review_summary', { noteId })
  },

  getReviewOverview(): Promise<ReviewOverview> {
    return invokeCommand<ReviewOverview>('get_review_overview')
  },

  getReviewQueue(
    limit?: number | null,
    scope?: ReviewQueueScopeInput | null,
  ): Promise<ReviewQueueResult> {
    const pointId = scope?.knowledgePointId?.trim()
    if (!pointId) {
      return invokeCommand<ReviewQueueResult>('get_review_queue', {
        limit: limit ?? null,
      })
    }
    return invokeCommand<ReviewQueueResult>('get_review_queue', {
      limit: limit ?? null,
      knowledgePointId: pointId,
      includeDescendants: Boolean(scope?.includeDescendants),
    })
  },

  previewReview(cardId: string): Promise<PreviewReviewResult> {
    return invokeCommand<PreviewReviewResult>('preview_review', { cardId })
  },

  submitReview(input: SubmitReviewInput): Promise<SubmitReviewResult> {
    return invokeCommand<SubmitReviewResult>('submit_review', {
      cardId: input.cardId,
      rating: input.rating,
      requestId: input.requestId,
      sessionId: input.sessionId ?? null,
      durationMs: input.durationMs ?? null,
    })
  },

  getReviewSettings(): Promise<ReviewSettingsView> {
    return invokeCommand<ReviewSettingsView>('get_review_settings')
  },

  updateReviewSettings(input: UpdateReviewSettingsInput): Promise<ReviewSettingsView> {
    return invokeCommand<ReviewSettingsView>('update_review_settings', {
      desiredRetention: input.desiredRetention,
      dailyNewLimit: input.dailyNewLimit,
      dailyReviewLimit: input.dailyReviewLimit,
      dayCutoffHour: input.dayCutoffHour,
      againDelayMinutes: input.againDelayMinutes,
      maxIntervalDays: input.maxIntervalDays,
    })
  },

  resyncReviewCards(noteId?: string | null): Promise<ResyncReviewCardsResult> {
    return invokeCommand<ResyncReviewCardsResult>('resync_review_cards', {
      noteId: noteId ?? null,
    })
  },

  listReviewCards(input: ListReviewCardsInput = {}): Promise<ListReviewCardsResult> {
    return invokeCommand<ListReviewCardsResult>('list_review_cards', {
      status: input.status ?? null,
      phase: input.phase ?? null,
      courseId: input.courseId ?? null,
      knowledgePointId: input.knowledgePointId ?? null,
      noteId: input.noteId ?? null,
      keyword: input.keyword ?? null,
      limit: input.limit ?? null,
      offset: input.offset ?? null,
    })
  },

  getOrphanRetentionDays(): Promise<number> {
    return invokeCommand<number>('get_orphan_retention_days')
  },

  updateOrphanRetentionDays(retentionDays: number): Promise<number> {
    return invokeCommand<number>('update_orphan_retention_days', { retentionDays })
  },

  purgeOrphanedReviewCards(olderThanDays?: number | null): Promise<PurgeOrphanedReviewCardsResult> {
    return invokeCommand<PurgeOrphanedReviewCardsResult>('purge_orphaned_review_cards', {
      olderThanDays: olderThanDays ?? null,
    })
  },

  undoLastReview(cardId: string): Promise<UndoLastReviewResult> {
    return invokeCommand<UndoLastReviewResult>('undo_last_review', { cardId })
  },

  getReviewStats(days?: GetReviewStatsInput['days']): Promise<ReviewStatsResult> {
    return invokeCommand<ReviewStatsResult>('get_review_stats', {
      days: days ?? null,
    })
  },
}
