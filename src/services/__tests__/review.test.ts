import { beforeEach, describe, expect, it, vi } from 'vitest'
import { REVIEW_ERROR_CODES, parseReviewError, reviewApi } from '../review'

const invokeMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}))

beforeEach(() => {
  invokeMock.mockReset()
  invokeMock.mockResolvedValue({ ok: true })
})

describe('parseReviewError', () => {
  it('拆分 REVIEW_* 错误码与中文提示', () => {
    expect(parseReviewError('REVIEW_CARD_ORPHANED: 卡片已在笔记中变更或删除')).toEqual({
      code: 'REVIEW_CARD_ORPHANED',
      message: '卡片已在笔记中变更或删除',
    })
    expect(parseReviewError(new Error('REVIEW_INVALID_RATING: 评分必须在 1..=4'))).toEqual({
      code: 'REVIEW_INVALID_RATING',
      message: '评分必须在 1..=4',
    })
  })

  it('覆盖全部复习错误码并保留多行提示', () => {
    for (const code of REVIEW_ERROR_CODES) {
      expect(parseReviewError(`${code}: 后端提示`)).toEqual({
        code,
        message: '后端提示',
      })
    }
    expect(parseReviewError('REVIEW_REQUEST_INVALID: 第一行\n第二行')).toEqual({
      code: 'REVIEW_REQUEST_INVALID',
      message: '第一行\n第二行',
    })
  })

  it('识别掌握度与课程错误前缀供复习页统一展示', () => {
    expect(parseReviewError('REVIEW_SCOPE_INVALID: 缺少知识点作用域')).toEqual({
      code: 'REVIEW_SCOPE_INVALID',
      message: '缺少知识点作用域',
    })
    expect(parseReviewError('MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除')).toEqual({
      code: 'MASTERY_POINT_NOT_FOUND',
      message: '知识点不存在或已删除',
    })
    expect(parseReviewError('COURSE_NOT_FOUND: 课程不存在或已删除')).toEqual({
      code: 'COURSE_NOT_FOUND',
      message: '课程不存在或已删除',
    })
  })

  it('非 REVIEW 前缀错误原样展示', () => {
    expect(parseReviewError('数据库锁定')).toEqual({
      code: null,
      message: '数据库锁定',
    })
    expect(parseReviewError('OTHER_ERROR: 其他模块错误')).toEqual({
      code: null,
      message: 'OTHER_ERROR: 其他模块错误',
    })
  })

  it('空错误、空提示与非字符串错误兜底', () => {
    expect(parseReviewError('')).toEqual({
      code: null,
      message: '操作失败，请稍后重试',
    })
    expect(parseReviewError('   ')).toEqual({
      code: null,
      message: '操作失败，请稍后重试',
    })
    expect(parseReviewError('REVIEW_VALIDATION_FAILED:')).toEqual({
      code: 'REVIEW_VALIDATION_FAILED',
      message: '操作失败，请稍后重试',
    })
    expect(parseReviewError({ code: 500 })).toEqual({
      code: null,
      message: '{"code":500}',
    })
    const circular: Record<string, unknown> = {}
    circular.self = circular
    expect(parseReviewError(circular)).toEqual({
      code: null,
      message: '[object Object]',
    })
  })
})

describe('reviewApi 参数映射', () => {
  it('previewNoteCards 映射 content / noteId', async () => {
    await reviewApi.previewNoteCards({ content: '#card 问题\n答案' })
    expect(invokeMock).toHaveBeenLastCalledWith('preview_note_cards', {
      content: '#card 问题\n答案',
      noteId: null,
    })

    await reviewApi.previewNoteCards({ content: '#card Q', noteId: 'note-1' })
    expect(invokeMock).toHaveBeenLastCalledWith('preview_note_cards', {
      content: '#card Q',
      noteId: 'note-1',
    })
  })

  it('getNoteReviewSummary 映射 noteId', async () => {
    await reviewApi.getNoteReviewSummary('note-9')
    expect(invokeMock).toHaveBeenLastCalledWith('get_note_review_summary', {
      noteId: 'note-9',
    })
  })

  it('getReviewOverview 无参数调用', async () => {
    await reviewApi.getReviewOverview()
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_overview', undefined)
  })

  it('getReviewQueue 映射 limit 缺省与显式值', async () => {
    await reviewApi.getReviewQueue()
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_queue', { limit: null })

    await reviewApi.getReviewQueue(50)
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_queue', { limit: 50 })
  })

  it('getReviewQueue 携带知识点作用域时映射 camelCase 并修剪 id', async () => {
    await reviewApi.getReviewQueue(20, { knowledgePointId: ' fx-kp-linked ' })
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_queue', {
      limit: 20,
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: false,
    })

    await reviewApi.getReviewQueue(undefined, {
      knowledgePointId: 'fx-kp-linear',
      includeDescendants: true,
    })
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_queue', {
      limit: null,
      knowledgePointId: 'fx-kp-linear',
      includeDescendants: true,
    })

    await reviewApi.getReviewQueue(10, { knowledgePointId: '   ' })
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_queue', { limit: 10 })
  })

  it('previewReview 映射 cardId', async () => {
    await reviewApi.previewReview('card-1')
    expect(invokeMock).toHaveBeenLastCalledWith('preview_review', { cardId: 'card-1' })
  })

  it('submitReview 映射全部参数与缺省 null', async () => {
    await reviewApi.submitReview({
      cardId: 'card-1',
      rating: 3,
      requestId: 'req-1',
    })
    expect(invokeMock).toHaveBeenLastCalledWith('submit_review', {
      cardId: 'card-1',
      rating: 3,
      requestId: 'req-1',
      sessionId: null,
      durationMs: null,
    })

    await reviewApi.submitReview({
      cardId: 'card-2',
      rating: 1,
      requestId: 'req-2',
      sessionId: 'session-1',
      durationMs: 1234,
    })
    expect(invokeMock).toHaveBeenLastCalledWith('submit_review', {
      cardId: 'card-2',
      rating: 1,
      requestId: 'req-2',
      sessionId: 'session-1',
      durationMs: 1234,
    })
  })

  it('getReviewSettings 无参数调用', async () => {
    await reviewApi.getReviewSettings()
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_settings', undefined)
  })

  it('updateReviewSettings 映射 6 个扁平 camelCase 字段', async () => {
    await reviewApi.updateReviewSettings({
      desiredRetention: 0.92,
      dailyNewLimit: 30,
      dailyReviewLimit: 150,
      dayCutoffHour: 5,
      againDelayMinutes: 15,
      maxIntervalDays: 1000,
    })
    expect(invokeMock).toHaveBeenLastCalledWith('update_review_settings', {
      desiredRetention: 0.92,
      dailyNewLimit: 30,
      dailyReviewLimit: 150,
      dayCutoffHour: 5,
      againDelayMinutes: 15,
      maxIntervalDays: 1000,
    })
  })

  it('resyncReviewCards 映射 noteId 缺省与显式值', async () => {
    await reviewApi.resyncReviewCards()
    expect(invokeMock).toHaveBeenLastCalledWith('resync_review_cards', { noteId: null })

    await reviewApi.resyncReviewCards('note-2')
    expect(invokeMock).toHaveBeenLastCalledWith('resync_review_cards', { noteId: 'note-2' })
  })

  it('listReviewCards 映射过滤、分页与缺省 null', async () => {
    await reviewApi.listReviewCards()
    expect(invokeMock).toHaveBeenLastCalledWith('list_review_cards', {
      status: null,
      phase: null,
      courseId: null,
      knowledgePointId: null,
      noteId: null,
      keyword: null,
      limit: null,
      offset: null,
    })

    await reviewApi.listReviewCards({
      status: 'orphaned',
      phase: 'review',
      courseId: 'course-1',
      knowledgePointId: 'kp-1',
      noteId: 'note-1',
      keyword: '导数',
      limit: 20,
      offset: 40,
    })
    expect(invokeMock).toHaveBeenLastCalledWith('list_review_cards', {
      status: 'orphaned',
      phase: 'review',
      courseId: 'course-1',
      knowledgePointId: 'kp-1',
      noteId: 'note-1',
      keyword: '导数',
      limit: 20,
      offset: 40,
    })
  })

  it('独立读取和保存孤儿卡片保留天数', async () => {
    invokeMock.mockResolvedValueOnce(30).mockResolvedValueOnce(14)
    expect(await reviewApi.getOrphanRetentionDays()).toBe(30)
    expect(invokeMock).toHaveBeenLastCalledWith('get_orphan_retention_days', undefined)
    expect(await reviewApi.updateOrphanRetentionDays(14)).toBe(14)
    expect(invokeMock).toHaveBeenLastCalledWith('update_orphan_retention_days', { retentionDays: 14 })
  })

  it('purgeOrphanedReviewCards 映射 olderThanDays', async () => {
    await reviewApi.purgeOrphanedReviewCards()
    expect(invokeMock).toHaveBeenLastCalledWith('purge_orphaned_review_cards', {
      olderThanDays: null,
    })

    await reviewApi.purgeOrphanedReviewCards(30)
    expect(invokeMock).toHaveBeenLastCalledWith('purge_orphaned_review_cards', {
      olderThanDays: 30,
    })
  })

  it('undoLastReview 映射 cardId', async () => {
    await reviewApi.undoLastReview('card-3')
    expect(invokeMock).toHaveBeenLastCalledWith('undo_last_review', { cardId: 'card-3' })
  })

  it('getReviewStats 映射 days 缺省与显式值并透传返回', async () => {
    const stats = {
      days: 30,
      daily: [],
      forecast: [],
      phase_counts: { new: 0, learning: 0, relearning: 0, review: 0, orphaned: 0 },
    }
    invokeMock.mockResolvedValueOnce(stats)
    await expect(reviewApi.getReviewStats()).resolves.toEqual(stats)
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_stats', { days: null })

    await reviewApi.getReviewStats(90)
    expect(invokeMock).toHaveBeenLastCalledWith('get_review_stats', { days: 90 })
  })

  it('updateReviewSettings / undoLastReview 透传后端返回', async () => {
    const updated = {
      desired_retention: 0.92,
      daily_new_limit: 30,
      daily_review_limit: 150,
      day_cutoff_hour: 5,
      again_delay_minutes: 15,
      max_interval_days: 1000,
      model_version: 'fsrs-7',
      uses_default_parameters: true,
      parameters_hash: 'hash',
      updated_at: '2026-12-20T04:00:00+00:00',
    }
    invokeMock.mockResolvedValueOnce(updated)
    await expect(
      reviewApi.updateReviewSettings({
        desiredRetention: 0.92,
        dailyNewLimit: 30,
        dailyReviewLimit: 150,
        dayCutoffHour: 5,
        againDelayMinutes: 15,
        maxIntervalDays: 1000,
      }),
    ).resolves.toEqual(updated)

    const undoResult = {
      card_id: 'card-3',
      phase: 'review',
      due_at: '2026-12-21T04:00:00+00:00',
      today: {
        day_key: '2026-12-20',
        new_done: 0,
        new_limit: 20,
        new_remaining: 20,
        new_available: 0,
        due_learning: 0,
        due_review: 1,
        review_done: 0,
        review_limit: 200,
        review_remaining: 200,
        next_reset_at: '2026-12-21T04:00:00+08:00',
      },
    }
    invokeMock.mockResolvedValueOnce(undoResult)
    await expect(reviewApi.undoLastReview('card-3')).resolves.toEqual(undoResult)
  })

  it('将底层错误包装为带命令名的 CommandError', async () => {
    invokeMock.mockRejectedValueOnce('REVIEW_CARD_NOT_FOUND: 卡片不存在')
    await expect(reviewApi.previewReview('missing')).rejects.toThrow('卡片不存在')
  })
})
