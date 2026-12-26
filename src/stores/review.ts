import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import {
  parseReviewError,
  reviewApi,
  type ReviewQueueScopeInput,
} from '@/services/review'
import { useMasteryStore } from '@/stores/mastery'
import type {
  PreviewReviewResult,
  ReviewOverview,
  ReviewQueueCounts,
  ReviewQueueItem,
  ReviewQueueResult,
  ReviewQueueScope,
  ReviewRating,
  ReviewSettingsView,
  SubmitReviewResult,
  UndoLastReviewResult,
} from '@/types/review'
import {
  REVIEW_UNDO_WINDOW_MS,
  evaluateReviewUndoAvailability,
  getReviewErrorDisplay,
  summarizeTodayReviewAvailability,
  type ReviewErrorAction,
  type ReviewErrorDisplay,
} from '@/utils/review'

export { REVIEW_UNDO_WINDOW_MS }

export interface PendingReviewSubmission {
  cardId: string
  rating: ReviewRating
  requestId: string
}

export interface LastReviewSubmission {
  cardId: string
  rating: ReviewRating
  requestId: string
  submittedAt: number
  result: SubmitReviewResult
}

function createRequestId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID()
  }
  return `review-${Date.now()}-${Math.random().toString(36).slice(2)}`
}

function emptyQueueCounts(): ReviewQueueCounts {
  return {
    due_learning: 0,
    due_review: 0,
    new_available: 0,
  }
}

/**
 * 复习模块状态。
 *
 * - 预览答案只来自 `preview_review`，不跨卡复用；
 * - 评分失败保留当前卡与同一 `requestId`，成功（含 `already_applied`）后才推进队列；
 * - 会话状态可通过 `resetSession` 整体清空。
 */
export const useReviewStore = defineStore('review', () => {
  const overview = ref<ReviewOverview | null>(null)
  const todayAvailability = computed(() =>
    overview.value?.today ? summarizeTodayReviewAvailability(overview.value.today) : null,
  )
  const dueCount = computed(() => todayAvailability.value?.dueCount ?? 0)
  const learnableCount = computed(() => todayAvailability.value?.learnableCount ?? 0)
  const settings = ref<ReviewSettingsView | null>(null)
  const queue = ref<ReviewQueueItem[]>([])
  const queueCounts = ref<ReviewQueueCounts>(emptyQueueCounts())
  const nextDueAt = ref<string | null>(null)
  const queueScope = ref<ReviewQueueScope | null>(null)
  let activeScopeInput: ReviewQueueScopeInput | null = null

  const isOverviewLoading = ref(false)
  const isSettingsLoading = ref(false)
  const isQueueLoading = ref(false)

  const preview = ref<PreviewReviewResult | null>(null)
  const isAnswerRevealed = ref(false)
  const isPreviewLoading = ref(false)
  const previewError = ref<string | null>(null)

  const isSubmitting = ref(false)
  const isUndoing = ref(false)

  const errorCode = ref<string | null>(null)
  const errorMessage = ref<string | null>(null)
  const errorAction = ref<ReviewErrorAction>('none')

  const lastSubmission = ref<LastReviewSubmission | null>(null)
  const pendingSubmission = ref<PendingReviewSubmission | null>(null)
  const sessionId = ref<string | null>(null)
  const batchTotal = ref(0)
  const batchCompleted = ref(0)

  let sessionEpoch = 0
  let overviewRequestToken = 0
  let settingsRequestToken = 0
  let queueRequestToken = 0
  let previewToken = 0
  let currentStartedAt = Date.now()

  const currentItem = computed<ReviewQueueItem | null>(() => queue.value[0] ?? null)
  const currentCardId = computed<string | null>(() => currentItem.value?.card_id ?? null)
  const remainingCount = computed(() => queue.value.length)
  const batchRemaining = computed(() => Math.max(batchTotal.value - batchCompleted.value, 0))
  const isSessionActive = computed(() => sessionId.value !== null)
  const canRate = computed(
    () =>
      currentItem.value !== null &&
      isAnswerRevealed.value &&
      preview.value !== null &&
      !isPreviewLoading.value &&
      !isSubmitting.value &&
      !isUndoing.value &&
      !isQueueLoading.value,
  )
  const undoDeadline = computed<number | null>(() =>
    lastSubmission.value
      ? lastSubmission.value.submittedAt + REVIEW_UNDO_WINDOW_MS
      : null,
  )
  const canUndoLast = computed(
    () => lastSubmission.value !== null && isUndoAvailable(Date.now()),
  )

  function clearError(): void {
    errorCode.value = null
    errorMessage.value = null
    errorAction.value = 'none'
  }

  function applyErrorDisplay(display: ReviewErrorDisplay): void {
    errorCode.value = display.code
    errorMessage.value = display.message
    errorAction.value = display.action
  }

  function setErrorFromUnknown(error: unknown): ReviewErrorDisplay {
    const info = parseReviewError(error)
    const display = getReviewErrorDisplay(info.code, info.message)
    applyErrorDisplay(display)
    return display
  }

  function setLocalUndoError(): ReviewErrorDisplay {
    const display = getReviewErrorDisplay('REVIEW_UNDO_NOT_ALLOWED')
    applyErrorDisplay(display)
    return display
  }

  function syncBatchTotal(): void {
    batchTotal.value = Math.max(batchCompleted.value, 0) + queue.value.length
  }

  function clearPreview(): void {
    previewToken += 1
    preview.value = null
    isAnswerRevealed.value = false
    isPreviewLoading.value = false
    previewError.value = null
  }

  function isUndoAvailable(now: number = Date.now()): boolean {
    return evaluateReviewUndoAvailability(
      lastSubmission.value?.submittedAt,
      now,
      REVIEW_UNDO_WINDOW_MS,
    ).canUndo
  }

  async function loadOverview(): Promise<ReviewOverview | null> {
    const token = ++overviewRequestToken
    clearError()
    isOverviewLoading.value = true
    try {
      const result = await reviewApi.getReviewOverview()
      if (token !== overviewRequestToken) return null
      overview.value = result
      return result
    } catch (error) {
      if (token !== overviewRequestToken) return null
      setErrorFromUnknown(error)
      return null
    } finally {
      if (token === overviewRequestToken) {
        isOverviewLoading.value = false
      }
    }
  }

  async function loadSettings(): Promise<ReviewSettingsView | null> {
    const token = ++settingsRequestToken
    clearError()
    isSettingsLoading.value = true
    try {
      const result = await reviewApi.getReviewSettings()
      if (token !== settingsRequestToken) return null
      settings.value = result
      return result
    } catch (error) {
      if (token !== settingsRequestToken) return null
      setErrorFromUnknown(error)
      return null
    } finally {
      if (token === settingsRequestToken) {
        isSettingsLoading.value = false
      }
    }
  }

  function normalizeScopeInput(
    scope: ReviewQueueScopeInput | null | undefined,
  ): ReviewQueueScopeInput | null {
    const pointId = scope?.knowledgePointId?.trim()
    if (!pointId) return null
    return {
      knowledgePointId: pointId,
      includeDescendants: Boolean(scope?.includeDescendants),
    }
  }

  async function loadQueue(
    limit?: number | null,
    scopeInput?: ReviewQueueScopeInput | null,
  ): Promise<ReviewQueueResult | null> {
    if (scopeInput !== undefined) {
      activeScopeInput = normalizeScopeInput(scopeInput)
    }
    const scope = activeScopeInput
    const token = ++queueRequestToken
    const epoch = sessionEpoch
    clearError()
    isQueueLoading.value = true
    try {
      const result = scope
        ? await reviewApi.getReviewQueue(limit, scope)
        : await reviewApi.getReviewQueue(limit)
      if (token !== queueRequestToken || epoch !== sessionEpoch) return null
      queue.value = result.items
      queueCounts.value = result.counts
      nextDueAt.value = result.next_due_at ?? null
      queueScope.value =
        result.scope ??
        (scope
          ? {
              knowledge_point_id: scope.knowledgePointId,
              include_descendants: Boolean(scope.includeDescendants),
            }
          : null)
      if (!isSubmitting.value) {
        pendingSubmission.value = null
      }
      clearPreview()
      syncBatchTotal()
      currentStartedAt = Date.now()
      return result
    } catch (error) {
      if (token !== queueRequestToken || epoch !== sessionEpoch) return null
      setErrorFromUnknown(error)
      return null
    } finally {
      if (token === queueRequestToken) {
        isQueueLoading.value = false
      }
    }
  }

  async function refreshAfterMutation(
    scopeInput?: ReviewQueueScopeInput | null,
  ): Promise<void> {
    await Promise.all([
      loadOverview(),
      scopeInput === undefined ? loadQueue() : loadQueue(undefined, scopeInput),
    ])
  }

  async function startSession(limit?: number | null): Promise<ReviewQueueResult | null> {
    sessionEpoch += 1
    sessionId.value = `review-session-${createRequestId()}`
    batchCompleted.value = 0
    batchTotal.value = 0
    lastSubmission.value = null
    pendingSubmission.value = null
    clearPreview()
    clearError()
    currentStartedAt = Date.now()
    return loadQueue(limit)
  }

  function resetSession(): void {
    sessionEpoch += 1
    overviewRequestToken += 1
    settingsRequestToken += 1
    queueRequestToken += 1
    sessionId.value = null
    queue.value = []
    queueCounts.value = emptyQueueCounts()
    nextDueAt.value = null
    queueScope.value = null
    batchCompleted.value = 0
    batchTotal.value = 0
    lastSubmission.value = null
    pendingSubmission.value = null
    isOverviewLoading.value = false
    isSettingsLoading.value = false
    isQueueLoading.value = false
    isSubmitting.value = false
    isUndoing.value = false
    clearPreview()
    clearError()
  }

  function removeCardFromQueue(cardId: string): void {
    const index = queue.value.findIndex((item) => item.card_id === cardId)
    if (index >= 0) queue.value.splice(index, 1)
  }

  async function handleRemovedCurrentCard(cardId: string): Promise<void> {
    removeCardFromQueue(cardId)
    pendingSubmission.value = null
    clearPreview()
    syncBatchTotal()
    currentStartedAt = Date.now()
    await refreshAfterMutation()
  }

  async function revealCurrent(): Promise<PreviewReviewResult | null> {
    const item = currentItem.value
    if (!item || isSubmitting.value || isUndoing.value || isPreviewLoading.value) return null

    const token = ++previewToken
    const epoch = sessionEpoch
    const cardId = item.card_id
    clearError()
    preview.value = null
    isAnswerRevealed.value = false
    previewError.value = null
    isPreviewLoading.value = true

    try {
      const result = await reviewApi.previewReview(cardId)
      if (
        token !== previewToken ||
        epoch !== sessionEpoch ||
        currentItem.value?.card_id !== cardId
      ) {
        return null
      }
      preview.value = result
      isAnswerRevealed.value = true
      return result
    } catch (error) {
      if (
        token !== previewToken ||
        epoch !== sessionEpoch ||
        currentItem.value?.card_id !== cardId
      ) {
        return null
      }
      const display = setErrorFromUnknown(error)
      previewError.value = display.message
      if (display.removeCurrentCard) {
        isPreviewLoading.value = false
        await handleRemovedCurrentCard(cardId)
        applyErrorDisplay(display)
      }
      return null
    } finally {
      if (token === previewToken && epoch === sessionEpoch) {
        isPreviewLoading.value = false
      }
    }
  }

  async function submitRating(rating: ReviewRating): Promise<SubmitReviewResult | null> {
    const item = currentItem.value
    if (!item || isSubmitting.value || isUndoing.value) return null

    const epoch = sessionEpoch
    const cardId = item.card_id
    let requestId: string
    if (
      pendingSubmission.value &&
      pendingSubmission.value.cardId === cardId &&
      pendingSubmission.value.rating === rating
    ) {
      requestId = pendingSubmission.value.requestId
    } else {
      requestId = createRequestId()
      pendingSubmission.value = { cardId, rating, requestId }
    }

    clearError()
    isSubmitting.value = true
    const durationMs = Math.max(0, Date.now() - currentStartedAt)

    try {
      const result = await reviewApi.submitReview({
        cardId,
        rating,
        requestId,
        sessionId: sessionId.value,
        durationMs,
      })
      if (epoch !== sessionEpoch) return null

      pendingSubmission.value = null
      if (overview.value) {
        overview.value = { ...overview.value, today: result.today }
      }
      lastSubmission.value = {
        cardId: result.card_id,
        rating,
        requestId,
        submittedAt: Date.now(),
        result,
      }
      removeCardFromQueue(result.card_id)
      batchCompleted.value += 1
      syncBatchTotal()
      clearPreview()
      currentStartedAt = Date.now()
      useMasteryStore().invalidate()

      if (queue.value.length === 0) {
        await loadQueue()
      }
      return result
    } catch (error) {
      if (epoch !== sessionEpoch) return null
      const display = setErrorFromUnknown(error)
      if (display.code === 'REVIEW_REQUEST_CONFLICT') {
        pendingSubmission.value = null
      }
      if (display.removeCurrentCard) {
        await handleRemovedCurrentCard(cardId)
        applyErrorDisplay(display)
      }
      return null
    } finally {
      if (epoch === sessionEpoch) {
        isSubmitting.value = false
      }
    }
  }

  async function undoLast(): Promise<UndoLastReviewResult | null> {
    if (isUndoing.value || isSubmitting.value || isQueueLoading.value) return null

    const last = lastSubmission.value
    if (!last) {
      setLocalUndoError()
      return null
    }
    if (!isUndoAvailable(Date.now())) {
      lastSubmission.value = null
      setLocalUndoError()
      return null
    }

    const epoch = sessionEpoch
    clearError()
    isUndoing.value = true
    try {
      const result = await reviewApi.undoLastReview(last.cardId)
      if (epoch !== sessionEpoch) return null

      if (overview.value) {
        overview.value = { ...overview.value, today: result.today }
      }
      batchCompleted.value = Math.max(batchCompleted.value - 1, 0)
      lastSubmission.value = null
      pendingSubmission.value = null
      clearPreview()
      useMasteryStore().invalidate()
      await refreshAfterMutation()
      return result
    } catch (error) {
      if (epoch !== sessionEpoch) return null
      setErrorFromUnknown(error)
      return null
    } finally {
      if (epoch === sessionEpoch) {
        isUndoing.value = false
      }
    }
  }

  return {
    overview,
    dueCount,
    learnableCount,
    settings,
    queue,
    queueCounts,
    nextDueAt,
    queueScope,
    isOverviewLoading,
    isSettingsLoading,
    isQueueLoading,
    preview,
    isAnswerRevealed,
    isPreviewLoading,
    previewError,
    isSubmitting,
    isUndoing,
    errorCode,
    errorMessage,
    errorAction,
    lastSubmission,
    pendingSubmission,
    sessionId,
    batchTotal,
    batchCompleted,
    currentItem,
    currentCardId,
    remainingCount,
    batchRemaining,
    isSessionActive,
    canRate,
    undoDeadline,
    canUndoLast,
    isUndoAvailable,
    loadOverview,
    loadSettings,
    loadQueue,
    revealCurrent,
    submitRating,
    undoLast,
    startSession,
    refreshAfterMutation,
    resetSession,
    clearError,
  }
})
