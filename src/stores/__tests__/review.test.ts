import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useReviewStore, REVIEW_UNDO_WINDOW_MS } from '@/stores/review'
import { useMasteryStore } from '@/stores/mastery'
import type {
  PreviewReviewResult,
  ReviewOverview,
  ReviewQueueItem,
  ReviewQueueResult,
  ReviewSettingsView,
  SubmitReviewResult,
  TodayReviewCounts,
  UndoLastReviewResult,
} from '@/types/review'

const apiMock = vi.hoisted(() => ({
  previewNoteCards: vi.fn(),
  getNoteReviewSummary: vi.fn(),
  getReviewOverview: vi.fn(),
  getReviewQueue: vi.fn(),
  previewReview: vi.fn(),
  submitReview: vi.fn(),
  getReviewSettings: vi.fn(),
  updateReviewSettings: vi.fn(),
  resyncReviewCards: vi.fn(),
  listReviewCards: vi.fn(),
  purgeOrphanedReviewCards: vi.fn(),
  undoLastReview: vi.fn(),
  getReviewStats: vi.fn(),
}))

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}))

vi.mock('@/services/review', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/review')>()
  return {
    ...actual,
    reviewApi: apiMock,
  }
})

function makeToday(overrides: Partial<TodayReviewCounts> = {}): TodayReviewCounts {
  return {
    day_key: '2026-05-10',
    new_done: 0,
    new_limit: 20,
    new_remaining: 20,
    new_available: 0,
    due_learning: 0,
    due_review: 2,
    review_done: 0,
    review_limit: 200,
    review_remaining: 200,
    next_reset_at: '2026-05-11T04:00:00+08:00',
    ...overrides,
  }
}

function makeOverview(today: TodayReviewCounts = makeToday()): ReviewOverview {
  return {
    today,
    totals: { active_cards: 2, new_cards: 0, orphaned_cards: 0 },
    next_due_at: null,
    streak_days: 3,
  }
}

function makeSettings(): ReviewSettingsView {
  return {
    desired_retention: 0.9,
    daily_new_limit: 20,
    daily_review_limit: 200,
    day_cutoff_hour: 4,
    again_delay_minutes: 10,
    max_interval_days: 36500,
    model_version: 'fsrs-7',
    uses_default_parameters: true,
    parameters_hash: 'hash-1',
    updated_at: '2026-01-01T00:00:00Z',
  }
}

function makeQueueItem(cardId: string, overrides: Partial<ReviewQueueItem> = {}): ReviewQueueItem {
  return {
    card_id: cardId,
    note_id: 'note-1',
    knowledge_point_id: 'kp-1',
    course_id: 'course-1',
    note_title: '笔记',
    knowledge_point_title: '知识点',
    course_name: '课程',
    kind: 'basic',
    cloze_index: 0,
    front_md: `问题 ${cardId}`,
    heading_path: '章节',
    phase: 'review',
    due_at: '2026-05-10T01:00:00Z',
    is_new: false,
    ...overrides,
  }
}

function makeQueue(items: ReviewQueueItem[], nextDueAt: string | null = null): ReviewQueueResult {
  return {
    items,
    counts: {
      due_learning: 0,
      due_review: items.length,
      new_available: 0,
    },
    next_due_at: nextDueAt,
  }
}

function makePreview(cardId: string): PreviewReviewResult {
  return {
    card_id: cardId,
    note_id: 'note-1',
    phase: 'review',
    front_md: `问题 ${cardId}`,
    back_md: `答案 ${cardId}`,
    ratings: [
      { rating: 1, label: '忘记', interval_days: 10 / 1440, interval_label: '10 分钟', due_at: '2026-05-10T01:10:00Z' },
      { rating: 2, label: '困难', interval_days: 1, interval_label: '1 天', due_at: '2026-05-11T04:00:00+08:00' },
      { rating: 3, label: '良好', interval_days: 3, interval_label: '3 天', due_at: '2026-05-13T04:00:00+08:00' },
      { rating: 4, label: '简单', interval_days: 5, interval_label: '5 天', due_at: '2026-05-15T04:00:00+08:00' },
    ],
  }
}

function makeSubmitResult(
  cardId: string,
  overrides: Partial<SubmitReviewResult> = {},
): SubmitReviewResult {
  return {
    card_id: cardId,
    phase: 'review',
    due_at: '2026-05-13T04:00:00+08:00',
    interval_days: 3,
    already_applied: false,
    today: makeToday({ review_done: 1, review_remaining: 199, due_review: 1 }),
    ...overrides,
  }
}

function makeUndoResult(cardId: string): UndoLastReviewResult {
  return {
    card_id: cardId,
    phase: 'review',
    due_at: '2026-05-10T01:00:00Z',
    today: makeToday({ review_done: 0, review_remaining: 200, due_review: 2 }),
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-05-10T09:00:00Z'))
  setActivePinia(createPinia())
  for (const fn of Object.values(apiMock)) {
    fn.mockReset()
  }
  apiMock.getReviewOverview.mockResolvedValue(makeOverview())
  apiMock.getReviewSettings.mockResolvedValue(makeSettings())
  apiMock.getReviewQueue.mockResolvedValue(makeQueue([makeQueueItem('card-1'), makeQueueItem('card-2')]))
  apiMock.previewReview.mockImplementation((cardId: string) => Promise.resolve(makePreview(cardId)))
  apiMock.submitReview.mockImplementation((input: { cardId: string }) =>
    Promise.resolve(makeSubmitResult(input.cardId)),
  )
  apiMock.undoLastReview.mockImplementation((cardId: string) =>
    Promise.resolve(makeUndoResult(cardId)),
  )
})

afterEach(() => {
  vi.useRealTimers()
})

describe('review store 加载与概览', () => {
  it('loadOverview / loadSettings / loadQueue 填充状态', async () => {
    const store = useReviewStore()

    const overview = await store.loadOverview()
    expect(overview).toEqual(makeOverview())
    expect(store.overview).toEqual(makeOverview())
    expect(store.isOverviewLoading).toBe(false)

    const settings = await store.loadSettings()
    expect(settings).toEqual(makeSettings())
    expect(store.settings).toEqual(makeSettings())
    expect(store.isSettingsLoading).toBe(false)

    const queue = await store.loadQueue(15)
    expect(apiMock.getReviewQueue).toHaveBeenCalledWith(15)
    expect(queue?.items).toHaveLength(2)
    expect(store.queue).toHaveLength(2)
    expect(store.currentItem?.card_id).toBe('card-1')
    expect(store.remainingCount).toBe(2)
    expect(store.queueCounts).toEqual({ due_learning: 0, due_review: 2, new_available: 0 })
    expect(store.nextDueAt).toBeNull()
    expect(store.batchTotal).toBe(2)
    expect(store.batchCompleted).toBe(0)
    expect(store.batchRemaining).toBe(2)
  })

  it('评分、撤销与限额调整后到期与可学计数同步更新', async () => {
    const store = useReviewStore()
    apiMock.getReviewOverview.mockResolvedValueOnce(
      makeOverview(makeToday({ due_review: 18, review_remaining: 6 })),
    )
    expect(await store.loadOverview()).not.toBeNull()
    expect(store.dueCount).toBe(18)
    expect(store.learnableCount).toBe(6)

    apiMock.getReviewQueue.mockResolvedValueOnce(
      makeQueue([makeQueueItem('card-1'), makeQueueItem('card-2')]),
    )
    await store.startSession()
    apiMock.submitReview.mockResolvedValueOnce(
      makeSubmitResult('card-1', {
        today: makeToday({
          due_review: 17,
          review_done: 1,
          review_remaining: 5,
        }),
      }),
    )
    expect(await store.submitRating(3)).not.toBeNull()
    expect(store.dueCount).toBe(17)
    expect(store.learnableCount).toBe(5)

    apiMock.undoLastReview.mockResolvedValueOnce({
      card_id: 'card-1',
      phase: 'review',
      due_at: '2026-05-10T01:00:00Z',
      today: makeToday({ due_review: 18, review_remaining: 6 }),
    })
    apiMock.getReviewOverview.mockResolvedValueOnce(
      makeOverview(makeToday({ due_review: 18, review_remaining: 6 })),
    )
    apiMock.getReviewQueue.mockResolvedValueOnce(
      makeQueue([makeQueueItem('card-1'), makeQueueItem('card-2')]),
    )
    expect(await store.undoLast()).not.toBeNull()
    expect(store.dueCount).toBe(18)
    expect(store.learnableCount).toBe(6)

    apiMock.getReviewOverview.mockResolvedValueOnce(
      makeOverview(makeToday({ due_review: 18, review_remaining: 0 })),
    )
    apiMock.getReviewQueue.mockResolvedValueOnce({
      items: [],
      counts: { due_learning: 0, due_review: 0, new_available: 0 },
      next_due_at: null,
    })
    await store.refreshAfterMutation()
    expect(store.dueCount).toBe(18)
    expect(store.learnableCount).toBe(0)
    expect(store.queueCounts).toEqual({ due_learning: 0, due_review: 0, new_available: 0 })
  })

  it('加载失败解析错误码与映射文案', async () => {
    const store = useReviewStore()
    apiMock.getReviewOverview.mockRejectedValueOnce('REVIEW_NOTE_NOT_FOUND: 笔记不存在')
    expect(await store.loadOverview()).toBeNull()
    expect(store.overview).toBeNull()
    expect(store.errorCode).toBe('REVIEW_NOTE_NOT_FOUND')
    expect(store.errorMessage).toBe('笔记不存在或已被删除')
    expect(store.errorAction).toBe('refresh_queue')
    expect(store.isOverviewLoading).toBe(false)

    apiMock.getReviewSettings.mockRejectedValueOnce(new Error('数据库锁定'))
    expect(await store.loadSettings()).toBeNull()
    expect(store.errorCode).toBeNull()
    expect(store.errorMessage).toBe('数据库锁定')
    expect(store.errorAction).toBe('retry')
  })
})

describe('review store 会话与显示答案', () => {
  it('startSession 创建会话并载入队列，revealCurrent 必须调用 preview_review', async () => {
    const store = useReviewStore()
    apiMock.getReviewQueue.mockResolvedValueOnce(
      makeQueue([makeQueueItem('card-1'), makeQueueItem('card-2')], '2026-05-10T08:00:00Z'),
    )

    const queue = await store.startSession(10)
    expect(apiMock.getReviewQueue).toHaveBeenCalledWith(10)
    expect(queue?.items).toHaveLength(2)
    expect(store.sessionId).toMatch(/^review-session-/)
    expect(store.isSessionActive).toBe(true)
    expect(store.nextDueAt).toBe('2026-05-10T08:00:00Z')

    expect(store.isAnswerRevealed).toBe(false)
    const preview = await store.revealCurrent()
    expect(apiMock.previewReview).toHaveBeenCalledWith('card-1')
    expect(preview?.card_id).toBe('card-1')
    expect(store.preview).toEqual(makePreview('card-1'))
    expect(store.isAnswerRevealed).toBe(true)
    expect(store.isPreviewLoading).toBe(false)
    expect(store.canRate).toBe(true)
  })

  it('查看来源后重新进入复习页时保留原卡片与已显示答案', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.revealCurrent()

    await store.loadOverview()

    expect(store.isSessionActive).toBe(true)
    expect(store.currentItem?.card_id).toBe('card-1')
    expect(store.queue.map((item) => item.card_id)).toEqual(['card-1', 'card-2'])
    expect(store.isAnswerRevealed).toBe(true)
    expect(store.preview?.card_id).toBe('card-1')
    expect(apiMock.submitReview).not.toHaveBeenCalled()

    await store.submitRating(3)
    expect(apiMock.submitReview).toHaveBeenCalledTimes(1)
  })

  it('显示答案请求进行中忽略重复调用，失败后保留当前卡并可重试', async () => {
    const store = useReviewStore()
    await store.startSession()

    const pending = deferred<PreviewReviewResult>()
    apiMock.previewReview.mockReturnValueOnce(pending.promise)
    const first = store.revealCurrent()
    expect(store.isPreviewLoading).toBe(true)
    expect(await store.revealCurrent()).toBeNull()
    pending.resolve(makePreview('card-1'))
    expect((await first)?.card_id).toBe('card-1')
    expect(store.preview?.card_id).toBe('card-1')

    await store.submitRating(3)
    expect(store.currentItem?.card_id).toBe('card-2')
    expect(store.preview).toBeNull()
    expect(store.isAnswerRevealed).toBe(false)

    apiMock.previewReview.mockRejectedValueOnce('REVIEW_INVALID_RATING: 评分异常')
    expect(await store.revealCurrent()).toBeNull()
    expect(store.previewError).toBe('评分值无效，请重新评分')
    expect(store.currentItem?.card_id).toBe('card-2')
    expect(store.isAnswerRevealed).toBe(false)
  })

  it('评分成功后才切换下一张，预览不跨卡复用', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.revealCurrent()

    vi.advanceTimersByTime(1500)
    const result = await store.submitRating(3)
    expect(result?.card_id).toBe('card-1')
    expect(apiMock.submitReview).toHaveBeenCalledWith({
      cardId: 'card-1',
      rating: 3,
      requestId: expect.any(String),
      sessionId: store.sessionId,
      durationMs: 1500,
    })
    expect(store.currentItem?.card_id).toBe('card-2')
    expect(store.preview).toBeNull()
    expect(store.isAnswerRevealed).toBe(false)

    await store.revealCurrent()
    expect(apiMock.previewReview).toHaveBeenLastCalledWith('card-2')
    expect(store.preview?.card_id).toBe('card-2')
  })
})

describe('review store 评分提交', () => {
  it('提交成功后更新今日计数、本批进度与最近提交', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.loadOverview()
    await store.revealCurrent()

    const result = await store.submitRating(3)
    expect(result?.already_applied).toBe(false)
    expect(apiMock.submitReview).toHaveBeenCalledTimes(1)
    expect(store.overview?.today.review_done).toBe(1)
    expect(store.overview?.today.review_remaining).toBe(199)
    expect(store.queue.map((item) => item.card_id)).toEqual(['card-2'])
    expect(store.batchCompleted).toBe(1)
    expect(store.batchTotal).toBe(2)
    expect(store.batchRemaining).toBe(1)
    expect(store.lastSubmission).toMatchObject({
      cardId: 'card-1',
      rating: 3,
      requestId: expect.any(String),
      submittedAt: Date.now(),
    })
    expect(store.pendingSubmission).toBeNull()
    expect(store.isSubmitting).toBe(false)
    expect(store.canUndoLast).toBe(true)
  })

  it('提交中忽略重复调用', async () => {
    const store = useReviewStore()
    await store.startSession()
    const pending = deferred<SubmitReviewResult>()
    apiMock.submitReview.mockReturnValueOnce(pending.promise)

    const first = store.submitRating(4)
    expect(store.isSubmitting).toBe(true)
    expect(await store.submitRating(4)).toBeNull()
    expect(apiMock.submitReview).toHaveBeenCalledTimes(1)

    pending.resolve(makeSubmitResult('card-1'))
    expect((await first)?.card_id).toBe('card-1')
    expect(store.isSubmitting).toBe(false)
    expect(store.currentItem?.card_id).toBe('card-2')
  })

  it('失败保留当前卡和同一 requestId，重试 already_applied 按成功推进', async () => {
    const store = useReviewStore()
    await store.startSession()
    apiMock.submitReview
      .mockRejectedValueOnce('REVIEW_REQUEST_INVALID: 提交参数无效')
      .mockResolvedValueOnce(makeSubmitResult('card-1', { already_applied: true }))

    expect(await store.submitRating(3)).toBeNull()
    expect(store.currentItem?.card_id).toBe('card-1')
    expect(store.errorCode).toBe('REVIEW_REQUEST_INVALID')
    expect(store.errorMessage).toBe('提交参数无效，请刷新后重试')
    expect(store.pendingSubmission).toMatchObject({
      cardId: 'card-1',
      rating: 3,
      requestId: expect.any(String),
    })
    const firstRequestId = store.pendingSubmission?.requestId
    expect(store.batchCompleted).toBe(0)
    expect(store.isSubmitting).toBe(false)

    const result = await store.submitRating(3)
    expect(result?.already_applied).toBe(true)
    expect(apiMock.submitReview).toHaveBeenCalledTimes(2)
    expect(apiMock.submitReview.mock.calls[1]?.[0]).toMatchObject({
      cardId: 'card-1',
      rating: 3,
      requestId: firstRequestId,
    })
    expect(store.errorMessage).toBeNull()
    expect(store.currentItem?.card_id).toBe('card-2')
    expect(store.batchCompleted).toBe(1)
    expect(store.pendingSubmission).toBeNull()
    expect(store.lastSubmission?.result.already_applied).toBe(true)
  })

  it('修改评分档位时生成新的 requestId', async () => {
    const store = useReviewStore()
    await store.startSession()
    apiMock.submitReview
      .mockRejectedValueOnce('REVIEW_REQUEST_CONFLICT: 冲突')
      .mockResolvedValueOnce(makeSubmitResult('card-1'))

    await store.submitRating(3)
    const firstRequestId = store.pendingSubmission?.requestId
    await store.submitRating(2)
    const secondRequestId = apiMock.submitReview.mock.calls[1]?.[0]?.requestId
    expect(secondRequestId).toBeTruthy()
    expect(secondRequestId).not.toBe(firstRequestId)
  })

  it('提交冲突时清除待重试 requestId 并提示刷新队列', async () => {
    const store = useReviewStore()
    await store.startSession()
    apiMock.submitReview.mockRejectedValueOnce('REVIEW_REQUEST_CONFLICT: 冲突')

    expect(await store.submitRating(3)).toBeNull()
    expect(store.pendingSubmission).toBeNull()
    expect(store.errorCode).toBe('REVIEW_REQUEST_CONFLICT')
    expect(store.errorMessage).toBe('该评分请求与已有记录冲突，请刷新后重试')
    expect(store.errorAction).toBe('refresh_queue')
    expect(store.currentItem?.card_id).toBe('card-1')
    expect(store.isSubmitting).toBe(false)
  })

  it('提交进行中刷新队列不会丢失失败重试所需 requestId', async () => {
    const store = useReviewStore()
    await store.startSession()
    const pending = deferred<SubmitReviewResult>()
    apiMock.submitReview.mockReturnValueOnce(pending.promise)

    const submitting = store.submitRating(3)
    const requestId = store.pendingSubmission?.requestId
    expect(requestId).toBeTruthy()

    await store.loadQueue()
    expect(store.pendingSubmission).toMatchObject({
      cardId: 'card-1',
      rating: 3,
      requestId,
    })

    pending.reject('REVIEW_REQUEST_INVALID: 参数无效')
    expect(await submitting).toBeNull()
    expect(store.pendingSubmission).toMatchObject({
      cardId: 'card-1',
      rating: 3,
      requestId,
    })
  })

  it('卡片孤儿化/不存在时移除当前卡、刷新队列并保留错误提示', async () => {
    const store = useReviewStore()
    await store.startSession()
    apiMock.submitReview.mockRejectedValueOnce('REVIEW_CARD_ORPHANED: 卡片已变更')
    apiMock.getReviewQueue.mockResolvedValueOnce(makeQueue([makeQueueItem('card-2')]))

    const result = await store.submitRating(3)
    expect(result).toBeNull()
    expect(apiMock.getReviewOverview).toHaveBeenCalled()
    expect(apiMock.getReviewQueue).toHaveBeenCalledTimes(2)
    expect(store.currentItem?.card_id).toBe('card-2')
    expect(store.queue).toHaveLength(1)
    expect(store.batchTotal).toBe(1)
    expect(store.batchCompleted).toBe(0)
    expect(store.pendingSubmission).toBeNull()
    expect(store.errorCode).toBe('REVIEW_CARD_ORPHANED')
    expect(store.errorMessage).toBe('卡片已在笔记中变更或删除')
    expect(store.errorAction).toBe('refresh_queue')
    expect(store.isSubmitting).toBe(false)
  })

  it('显示答案时卡片孤儿化同样移除并刷新队列', async () => {
    const store = useReviewStore()
    await store.startSession()
    apiMock.previewReview.mockRejectedValueOnce('REVIEW_CARD_NOT_FOUND: 不存在')
    apiMock.getReviewQueue.mockResolvedValueOnce(makeQueue([makeQueueItem('card-2')]))

    expect(await store.revealCurrent()).toBeNull()
    expect(store.currentItem?.card_id).toBe('card-2')
    expect(store.errorCode).toBe('REVIEW_CARD_NOT_FOUND')
    expect(store.errorMessage).toBe('卡片已在笔记中变更或删除')
    expect(apiMock.getReviewQueue).toHaveBeenCalledTimes(2)
  })
})

describe('review store 撤销', () => {
  it('撤销成功恢复今日计数并刷新概览与队列', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.submitRating(3)
    expect(store.batchCompleted).toBe(1)
    expect(store.currentItem?.card_id).toBe('card-2')

    vi.advanceTimersByTime(2000)
    apiMock.getReviewQueue.mockResolvedValueOnce(
      makeQueue([makeQueueItem('card-1'), makeQueueItem('card-2')]),
    )
    const result = await store.undoLast()
    expect(apiMock.undoLastReview).toHaveBeenCalledWith('card-1')
    expect(result?.card_id).toBe('card-1')
    expect(store.overview?.today.review_done).toBe(0)
    expect(store.lastSubmission).toBeNull()
    expect(store.batchCompleted).toBe(0)
    expect(store.batchTotal).toBe(2)
    expect(store.queue.map((item) => item.card_id)).toEqual(['card-1', 'card-2'])
    expect(store.isUndoing).toBe(false)
  })

  it('窗口内恰好 300 秒仍可撤销', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.submitRating(3)
    vi.advanceTimersByTime(REVIEW_UNDO_WINDOW_MS)

    const result = await store.undoLast()
    expect(result).not.toBeNull()
    expect(apiMock.undoLastReview).toHaveBeenCalledTimes(1)
  })

  it('无最近提交或超过 5 分钟时本地拒绝且不调用接口', async () => {
    const store = useReviewStore()
    expect(await store.undoLast()).toBeNull()
    expect(apiMock.undoLastReview).not.toHaveBeenCalled()
    expect(store.errorCode).toBe('REVIEW_UNDO_NOT_ALLOWED')
    expect(store.errorMessage).toBe('仅可撤销 5 分钟内最近一次评分')

    await store.startSession()
    await store.submitRating(3)
    vi.advanceTimersByTime(REVIEW_UNDO_WINDOW_MS + 1)
    expect(await store.undoLast()).toBeNull()
    expect(apiMock.undoLastReview).not.toHaveBeenCalled()
    expect(store.lastSubmission).toBeNull()
    expect(store.errorMessage).toBe('仅可撤销 5 分钟内最近一次评分')
    expect(store.currentItem?.card_id).toBe('card-2')
  })

  it('撤销进行中禁止提交与显示答案，提交进行中禁止撤销', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.revealCurrent()

    const pendingSubmit = deferred<SubmitReviewResult>()
    apiMock.submitReview.mockReturnValueOnce(pendingSubmit.promise)
    const submitting = store.submitRating(3)
    expect(store.canRate).toBe(false)
    expect(await store.undoLast()).toBeNull()
    expect(await store.revealCurrent()).toBeNull()
    expect(apiMock.undoLastReview).not.toHaveBeenCalled()

    pendingSubmit.resolve(makeSubmitResult('card-1'))
    await submitting
    await store.revealCurrent()

    const pendingUndo = deferred<UndoLastReviewResult>()
    apiMock.undoLastReview.mockReturnValueOnce(pendingUndo.promise)
    const undoing = store.undoLast()
    expect(store.isUndoing).toBe(true)
    expect(store.canRate).toBe(false)
    expect(await store.submitRating(3)).toBeNull()
    expect(await store.revealCurrent()).toBeNull()
    expect(apiMock.submitReview).toHaveBeenCalledTimes(1)

    pendingUndo.resolve(makeUndoResult('card-1'))
    await undoing
    expect(store.isUndoing).toBe(false)
  })

  it('后端拒绝撤销时展示映射错误并保留最近提交', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.submitRating(3)
    apiMock.undoLastReview.mockRejectedValueOnce('REVIEW_UNDO_NOT_ALLOWED: 卡片已变化')

    expect(await store.undoLast()).toBeNull()
    expect(store.errorCode).toBe('REVIEW_UNDO_NOT_ALLOWED')
    expect(store.errorMessage).toBe('仅可撤销 5 分钟内最近一次评分')
    expect(store.lastSubmission?.cardId).toBe('card-1')
    expect(store.isUndoing).toBe(false)
  })
})

describe('review store 重置与竞态', () => {
  it('resetSession 清空会话、队列、预览与错误状态', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.revealCurrent()
    await store.submitRating(3)
    store.errorMessage = '残留错误'

    store.resetSession()
    expect(store.sessionId).toBeNull()
    expect(store.queue).toEqual([])
    expect(store.currentItem).toBeNull()
    expect(store.queueCounts).toEqual({ due_learning: 0, due_review: 0, new_available: 0 })
    expect(store.nextDueAt).toBeNull()
    expect(store.batchTotal).toBe(0)
    expect(store.batchCompleted).toBe(0)
    expect(store.preview).toBeNull()
    expect(store.isAnswerRevealed).toBe(false)
    expect(store.pendingSubmission).toBeNull()
    expect(store.lastSubmission).toBeNull()
    expect(store.errorMessage).toBeNull()
    expect(store.errorCode).toBeNull()
    expect(store.isSubmitting).toBe(false)
    expect(store.isUndoing).toBe(false)
  })

  it('resetSession 后忽略旧的队列响应', async () => {
    const store = useReviewStore()
    const pending = deferred<ReviewQueueResult>()
    apiMock.getReviewQueue.mockReturnValueOnce(pending.promise)

    const start = store.startSession()
    store.resetSession()
    pending.resolve(makeQueue([makeQueueItem('stale-card')]))
    expect(await start).toBeNull()
    expect(store.queue).toEqual([])
    expect(store.sessionId).toBeNull()
  })

  it('resetSession 后忽略在途预览响应', async () => {
    const store = useReviewStore()
    await store.startSession()
    const pending = deferred<PreviewReviewResult>()
    apiMock.previewReview.mockReturnValueOnce(pending.promise)

    const reveal = store.revealCurrent()
    expect(store.isPreviewLoading).toBe(true)
    store.resetSession()
    pending.resolve(makePreview('card-1'))
    expect(await reveal).toBeNull()
    expect(store.preview).toBeNull()
    expect(store.isAnswerRevealed).toBe(false)
    expect(store.isPreviewLoading).toBe(false)
  })

  it('resetSession 后忽略在途评分响应且不推进队列', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.revealCurrent()
    const pending = deferred<SubmitReviewResult>()
    apiMock.submitReview.mockReturnValueOnce(pending.promise)

    const submit = store.submitRating(3)
    expect(store.isSubmitting).toBe(true)
    store.resetSession()
    pending.resolve(makeSubmitResult('card-1'))
    expect(await submit).toBeNull()
    expect(store.queue).toEqual([])
    expect(store.overview).toBeNull()
    expect(store.lastSubmission).toBeNull()
    expect(store.batchCompleted).toBe(0)
    expect(store.isSubmitting).toBe(false)
  })

  it('resetSession 后忽略在途撤销响应且不刷新状态', async () => {
    const store = useReviewStore()
    await store.startSession()
    await store.loadOverview()
    await store.submitRating(3)
    const pending = deferred<UndoLastReviewResult>()
    apiMock.undoLastReview.mockReturnValueOnce(pending.promise)
    const overviewCalls = apiMock.getReviewOverview.mock.calls.length

    const undo = store.undoLast()
    expect(store.isUndoing).toBe(true)
    store.resetSession()
    pending.resolve(makeUndoResult('card-1'))
    expect(await undo).toBeNull()
    // 概览由 resetSession 保留原值，但旧的撤销响应不会回写
    expect(store.overview?.today.review_done).toBe(1)
    expect(store.overview?.today.review_remaining).toBe(199)
    expect(store.queue).toEqual([])
    expect(store.lastSubmission).toBeNull()
    expect(store.isUndoing).toBe(false)
    expect(apiMock.getReviewOverview).toHaveBeenCalledTimes(overviewCalls)
  })
})

describe('review store 队列作用域与掌握度刷新', () => {
  it('作用域队列透传 scope 并回显 queueScope，清除作用域后回到全局队列', async () => {
    const store = useReviewStore()
    const scoped = {
      ...makeQueue([makeQueueItem('card-1')], '2026-12-28T02:00:00Z'),
      counts: { due_learning: 0, due_review: 1, new_available: 1 },
      scope: { knowledge_point_id: 'fx-kp-linked', include_descendants: true },
    }
    apiMock.getReviewQueue.mockResolvedValueOnce(scoped)

    await store.loadQueue(20, { knowledgePointId: ' fx-kp-linked ', includeDescendants: true })
    expect(apiMock.getReviewQueue).toHaveBeenLastCalledWith(20, {
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: true,
    })
    expect(store.queueScope).toEqual({
      knowledge_point_id: 'fx-kp-linked',
      include_descendants: true,
    })

    // 未显式传 scope 时沿用上次作用域
    apiMock.getReviewOverview.mockResolvedValueOnce(makeOverview())
    apiMock.getReviewQueue.mockResolvedValueOnce(scoped)
    await store.refreshAfterMutation()
    expect(apiMock.getReviewQueue).toHaveBeenLastCalledWith(undefined, {
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: true,
    })
    expect(store.queueScope?.knowledge_point_id).toBe('fx-kp-linked')

    // 显式 null 清除作用域
    apiMock.getReviewQueue.mockResolvedValueOnce(makeQueue([makeQueueItem('card-1')]))
    await store.loadQueue(10, null)
    expect(apiMock.getReviewQueue).toHaveBeenLastCalledWith(10)
    expect(store.queueScope).toBeNull()
  })

  it('作用域响应缺少 scope 字段时按请求作用域回显', async () => {
    const store = useReviewStore()
    apiMock.getReviewQueue.mockResolvedValueOnce(makeQueue([makeQueueItem('card-1')]))
    await store.loadQueue(5, { knowledgePointId: 'fx-kp-array' })
    expect(store.queueScope).toEqual({
      knowledge_point_id: 'fx-kp-array',
      include_descendants: false,
    })
  })

  it('评分成功与撤销成功各触发一次掌握度失效', async () => {
    const store = useReviewStore()
    const mastery = useMasteryStore()
    await store.loadOverview()
    await store.startSession()
    await store.revealCurrent()
    const beforeSubmit = mastery.revision
    await store.submitRating(3)
    expect(mastery.revision).toBe(beforeSubmit + 1)

    const beforeUndo = mastery.revision
    await store.undoLast()
    expect(mastery.revision).toBe(beforeUndo + 1)
  })
})
