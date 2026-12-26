import { describe, expect, it } from 'vitest'
import type { ReviewSettingsView, TodayReviewCounts } from '@/types/review'
import {
  DRAFT_PREVIEW_DEBOUNCE_MS,
  DEFAULT_SELECTION_CARD_FRONT,
  REVIEW_CARD_KIND_LABELS,
  REVIEW_CARD_STATUS_LABELS,
  REVIEW_CARD_TEMPLATES,
  REVIEW_ERROR_DISPLAY_MAP,
  REVIEW_PHASE_LABELS,
  REVIEW_RATING_CONFIGS,
  REVIEW_SETTINGS_DEFAULTS,
  REVIEW_STATS_RANGE_OPTIONS,
  REVIEW_UNDO_WINDOW_MS,
  appendReviewDeleteWarning,
  buildCourseDeleteConfirmDescription,
  buildCourseDeleteReviewWarning,
  buildDeleteNoteConfirmDescription,
  buildDraftPreviewBadges,
  buildKnowledgePointDeleteConfirmDescription,
  buildKnowledgePointDeleteReviewWarning,
  buildListReviewCardsInput,
  buildNoteDeleteReviewWarning,
  buildNoteReviewSummaryBadges,
  buildReviewDailyChart,
  buildReviewForecastChart,
  buildReviewPhaseBreakdown,
  buildSelectionCardPlan,
  canApplySelectionCardPlan,
  createReviewSettingsFormValues,
  evaluateReviewUndoAvailability,
  formatReviewCardCountBadge,
  formatReviewCountdown,
  formatReviewDayLabel,
  formatReviewDiagnostic,
  formatReviewDueDate,
  formatReviewInterval,
  formatReviewNextReset,
  formatReviewPercent,
  getReviewCardKindLabel,
  getReviewCardStatusLabel,
  getReviewErrorDisplay,
  getReviewModelVersionLabel,
  getReviewPhaseLabel,
  getReviewRatingConfig,
  getTodayLimitMessages,
  insertReviewCardTemplate,
  isSelectionCardPreviewConfirmable,
  normalizeReviewStatsDays,
  resolveEmptyQueueReason,
  resolveHomeReviewSummary,
  shouldAutoRefreshForNextDue,
  shouldPreviewDraftContent,
  summarizeReviewDaily,
  summarizeReviewQueueBatch,
  summarizeTodayReviewAvailability,
  toUpdateReviewSettingsInput,
  validateReviewSettingsForm,
  type ReviewSettingsFormValues,
} from '@/utils/review'

function makeToday(overrides: Partial<TodayReviewCounts> = {}): TodayReviewCounts {
  return {
    day_key: '2026-05-10',
    new_done: 0,
    new_limit: 20,
    new_remaining: 20,
    new_available: 0,
    due_learning: 0,
    due_review: 0,
    review_done: 0,
    review_limit: 200,
    review_remaining: 200,
    next_reset_at: new Date(2026, 4, 11, 4, 0, 0).toISOString(),
    ...overrides,
  }
}

const LIMIT_NOW = new Date(2026, 4, 10, 9, 0, 0)
const RESET_SUFFIX = '；下次重置：明天 04:00（19 小时后）'

describe('复习设置表单', () => {
  it('默认值与 4.7 一致', () => {
    expect(REVIEW_SETTINGS_DEFAULTS).toEqual({
      desiredRetention: 0.9,
      dailyNewLimit: 20,
      dailyReviewLimit: 200,
      dayCutoffHour: 4,
      againDelayMinutes: 10,
      maxIntervalDays: 36500,
    })
    expect(createReviewSettingsFormValues()).toEqual(REVIEW_SETTINGS_DEFAULTS)
    expect(createReviewSettingsFormValues(null)).toEqual(REVIEW_SETTINGS_DEFAULTS)
  })

  it('从后端设置视图填充可编辑字段', () => {
    const view: Pick<ReviewSettingsView,
      | 'desired_retention'
      | 'daily_new_limit'
      | 'daily_review_limit'
      | 'day_cutoff_hour'
      | 'again_delay_minutes'
      | 'max_interval_days'> = {
      desired_retention: 0.85,
      daily_new_limit: 50,
      daily_review_limit: 300,
      day_cutoff_hour: 2,
      again_delay_minutes: 5,
      max_interval_days: 720,
    }
    expect(createReviewSettingsFormValues(view)).toEqual({
      desiredRetention: 0.85,
      dailyNewLimit: 50,
      dailyReviewLimit: 300,
      dayCutoffHour: 2,
      againDelayMinutes: 5,
      maxIntervalDays: 720,
    })
    expect(createReviewSettingsFormValues({ daily_new_limit: 35 })).toEqual({
      ...REVIEW_SETTINGS_DEFAULTS,
      dailyNewLimit: 35,
    })
  })

  it('默认值校验通过且无警告', () => {
    expect(validateReviewSettingsForm(REVIEW_SETTINGS_DEFAULTS)).toEqual({
      valid: true,
      errors: {},
      warnings: [],
    })
  })

  it('保留率范围、非有限值与软提示', () => {
    const atMin = validateReviewSettingsForm({
      ...REVIEW_SETTINGS_DEFAULTS,
      desiredRetention: 0.7,
    })
    expect(atMin.valid).toBe(true)

    const atMax = validateReviewSettingsForm({
      ...REVIEW_SETTINGS_DEFAULTS,
      desiredRetention: 0.97,
    })
    expect(atMax.valid).toBe(true)
    expect(atMax.warnings).toEqual(['保留率高于 0.95，复习量会显著增加'])

    const atThreshold = validateReviewSettingsForm({
      ...REVIEW_SETTINGS_DEFAULTS,
      desiredRetention: 0.95,
    })
    expect(atThreshold.warnings).toEqual([])

    const tooLow = validateReviewSettingsForm({
      ...REVIEW_SETTINGS_DEFAULTS,
      desiredRetention: 0.69,
    })
    expect(tooLow.valid).toBe(false)
    expect(tooLow.errors.desiredRetention).toBe('保留率必须在 0.70 到 0.97 之间')

    const tooHigh = validateReviewSettingsForm({
      ...REVIEW_SETTINGS_DEFAULTS,
      desiredRetention: 0.98,
    })
    expect(tooHigh.errors.desiredRetention).toBe('保留率必须在 0.70 到 0.97 之间')
    expect(tooHigh.warnings).toEqual([])

    const notFinite = validateReviewSettingsForm({
      ...REVIEW_SETTINGS_DEFAULTS,
      desiredRetention: Number.NaN,
    })
    expect(notFinite.errors.desiredRetention).toBe('保留率必须是有效数字')
  })

  it('整数字段范围与非整数校验给出中文提示', () => {
    const cases: Array<[keyof ReviewSettingsFormValues, number, string]> = [
      ['dailyNewLimit', -1, '每日新卡上限必须是 0 到 100000 之间的整数'],
      ['dailyNewLimit', 100001, '每日新卡上限必须是 0 到 100000 之间的整数'],
      ['dailyNewLimit', 1.5, '每日新卡上限必须是 0 到 100000 之间的整数'],
      ['dailyReviewLimit', -1, '每日复习上限必须是 0 到 100000 之间的整数'],
      ['dailyReviewLimit', 100001, '每日复习上限必须是 0 到 100000 之间的整数'],
      ['dailyReviewLimit', 2.2, '每日复习上限必须是 0 到 100000 之间的整数'],
      ['dayCutoffHour', -1, '日界线小时必须是 0 到 23 之间的整数'],
      ['dayCutoffHour', 24, '日界线小时必须是 0 到 23 之间的整数'],
      ['dayCutoffHour', 4.5, '日界线小时必须是 0 到 23 之间的整数'],
      ['againDelayMinutes', 0, 'Again 延迟分钟必须是 1 到 180 之间的整数'],
      ['againDelayMinutes', 181, 'Again 延迟分钟必须是 1 到 180 之间的整数'],
      ['againDelayMinutes', 5.5, 'Again 延迟分钟必须是 1 到 180 之间的整数'],
      ['maxIntervalDays', 0, '最大间隔天数必须是 1 到 36500 之间的整数'],
      ['maxIntervalDays', 36501, '最大间隔天数必须是 1 到 36500 之间的整数'],
      ['maxIntervalDays', 3.3, '最大间隔天数必须是 1 到 36500 之间的整数'],
    ]
    for (const [field, value, message] of cases) {
      const result = validateReviewSettingsForm({
        ...REVIEW_SETTINGS_DEFAULTS,
        [field]: value,
      })
      expect(result.valid).toBe(false)
      expect(result.errors[field]).toBe(message)
    }

    const boundary = validateReviewSettingsForm({
      desiredRetention: 0.7,
      dailyNewLimit: 0,
      dailyReviewLimit: 100000,
      dayCutoffHour: 23,
      againDelayMinutes: 1,
      maxIntervalDays: 1,
    })
    expect(boundary.valid).toBe(true)

    const nonNumber = validateReviewSettingsForm({
      ...REVIEW_SETTINGS_DEFAULTS,
      dailyNewLimit: Number.POSITIVE_INFINITY,
    })
    expect(nonNumber.errors.dailyNewLimit).toBe('每日新卡上限必须是有效数字')
  })

  it('转换更新入参只保留 6 个可编辑字段', () => {
    expect(toUpdateReviewSettingsInput(REVIEW_SETTINGS_DEFAULTS)).toEqual({
      desiredRetention: 0.9,
      dailyNewLimit: 20,
      dailyReviewLimit: 200,
      dayCutoffHour: 4,
      againDelayMinutes: 10,
      maxIntervalDays: 36500,
    })
  })
})

describe('评分配置与标签', () => {
  it('四档评分配置顺序、键、标签、语义、快捷键与颜色类名固定', () => {
    expect(REVIEW_RATING_CONFIGS).toEqual([
      {
        rating: 1,
        key: 'again',
        label: '忘记',
        description: '完全想不起来',
        hint: '想不起来请选忘记，不要用困难代替',
        shortcut: '1',
        colorClass: 'review-rating-again',
      },
      {
        rating: 2,
        key: 'hard',
        label: '困难',
        description: '想起来了但很费力',
        hint: null,
        shortcut: '2',
        colorClass: 'review-rating-hard',
      },
      {
        rating: 3,
        key: 'good',
        label: '良好',
        description: '正常回忆起来',
        hint: null,
        shortcut: '3',
        colorClass: 'review-rating-good',
      },
      {
        rating: 4,
        key: 'easy',
        label: '简单',
        description: '轻松回忆起来',
        hint: null,
        shortcut: '4',
        colorClass: 'review-rating-easy',
      },
    ])
    expect(REVIEW_RATING_CONFIGS.map((item) => item.rating)).toEqual([1, 2, 3, 4])
    expect(getReviewRatingConfig(1).label).toBe('忘记')
    expect(getReviewRatingConfig(2).label).toBe('困难')
    expect(getReviewRatingConfig(3).label).toBe('良好')
    expect(getReviewRatingConfig(4).label).toBe('简单')
  })

  it('phase、卡片类型与状态中文标签', () => {
    expect(REVIEW_PHASE_LABELS).toEqual({
      new: '新卡',
      learning: '学习中',
      relearning: '重学中',
      review: '复习',
    })
    expect(REVIEW_CARD_KIND_LABELS).toEqual({ basic: '问答', cloze: '挖空' })
    expect(REVIEW_CARD_STATUS_LABELS).toEqual({ active: '正常', orphaned: '已孤儿化' })
    expect(getReviewPhaseLabel('new')).toBe('新卡')
    expect(getReviewPhaseLabel('learning')).toBe('学习中')
    expect(getReviewPhaseLabel('relearning')).toBe('重学中')
    expect(getReviewPhaseLabel('review')).toBe('复习')
    expect(getReviewPhaseLabel(null)).toBe('—')
    expect(getReviewPhaseLabel('unknown' as never)).toBe('—')
    expect(getReviewCardKindLabel('basic')).toBe('问答')
    expect(getReviewCardKindLabel('cloze')).toBe('挖空')
    expect(getReviewCardKindLabel(null)).toBe('—')
    expect(getReviewCardKindLabel('other' as never)).toBe('—')
    expect(getReviewCardStatusLabel('active')).toBe('正常')
    expect(getReviewCardStatusLabel('orphaned')).toBe('已孤儿化')
    expect(getReviewCardStatusLabel(null)).toBe('—')
    expect(getReviewCardStatusLabel('other' as never)).toBe('—')
  })
})

describe('格式化函数', () => {
  it('间隔格式化覆盖空值、分钟、小时、天、月、年', () => {
    expect(formatReviewInterval(null)).toBe('—')
    expect(formatReviewInterval(undefined)).toBe('—')
    expect(formatReviewInterval(Number.NaN)).toBe('—')
    expect(formatReviewInterval(0)).toBe('—')
    expect(formatReviewInterval(-1)).toBe('—')
    expect(formatReviewInterval(0.0001)).toBe('不足 1 分钟')
    expect(formatReviewInterval(10 / 1440)).toBe('10 分钟')
    expect(formatReviewInterval(1 / 1440)).toBe('1 分钟')
    expect(formatReviewInterval(59.6 / 1440)).toBe('1 小时')
    expect(formatReviewInterval(0.25)).toBe('6 小时')
    expect(formatReviewInterval(0.5)).toBe('12 小时')
    expect(formatReviewInterval(1)).toBe('1 天')
    expect(formatReviewInterval(1.5)).toBe('1.5 天')
    expect(formatReviewInterval(15)).toBe('15 天')
    expect(formatReviewInterval(30)).toBe('1 个月')
    expect(formatReviewInterval(45)).toBe('1.5 个月')
    expect(formatReviewInterval(365)).toBe('1 年')
    expect(formatReviewInterval(36500)).toBe('100 年')
  })

  it('到期日期格式化处理空值、过去时间、跨日与跨年', () => {
    const reference = new Date(2026, 4, 10, 9, 30, 0)
    expect(formatReviewDueDate(null, reference)).toBe('—')
    expect(formatReviewDueDate(undefined, reference)).toBe('—')
    expect(formatReviewDueDate('not-a-date', reference)).toBe('—')

    expect(formatReviewDueDate(new Date(2026, 4, 10, 8, 5).toISOString(), reference)).toBe('今天 08:05')
    expect(formatReviewDueDate(new Date(2026, 4, 11, 4, 0).toISOString(), reference)).toBe('明天 04:00')
    expect(formatReviewDueDate(new Date(2026, 4, 9, 23, 59).toISOString(), reference)).toBe('昨天 23:59')
    expect(formatReviewDueDate(new Date(2026, 3, 28, 12, 0).toISOString(), reference)).toBe('04-28 12:00')
    expect(formatReviewDueDate(new Date(2025, 11, 31, 22, 15).toISOString(), reference)).toBe('2025-12-31 22:15')

    const target = new Date(2026, 4, 10, 9, 30, 0)
    expect(formatReviewDueDate(target.toISOString(), 'invalid-reference')).toBe(
      formatReviewDueDate(target.toISOString(), new Date()),
    )
  })

  it('倒计时格式化处理空值、过去时间与各时间单位', () => {
    const now = new Date(2026, 4, 10, 9, 0, 0)
    const iso = (date: Date) => date.toISOString()

    expect(formatReviewCountdown(null, now)).toBe('—')
    expect(formatReviewCountdown(undefined, now)).toBe('—')
    expect(formatReviewCountdown('bad', now)).toBe('—')
    expect(formatReviewCountdown(iso(now), 'bad')).toBe('—')

    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 8, 59, 59)), now)).toBe('已到期')
    expect(formatReviewCountdown(iso(now), now)).toBe('已到期')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 9, 0, 30)), now)).toBe('30 秒')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 9, 0, 0, 500)), now)).toBe('1 秒')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 9, 5, 0)), now)).toBe('5 分钟')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 9, 59, 59)), now)).toBe('59 分钟')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 11, 0, 0)), now)).toBe('2 小时')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 11, 3, 0)), now)).toBe('2 小时 3 分钟')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 10, 23, 59, 0)), now)).toBe('14 小时 59 分钟')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 12, 9, 0, 0)), now)).toBe('2 天')
    expect(formatReviewCountdown(iso(new Date(2026, 4, 12, 14, 0, 0)), now)).toBe('2 天 5 小时')
  })
})

describe('今日计数与空队列原因', () => {
  it('识别新卡/复习上限与暂停并附带下次重置文案', () => {
    expect(getTodayLimitMessages(makeToday({ new_available: 5 }), LIMIT_NOW)).toEqual({
      newLimitReached: false,
      reviewLimitReached: false,
      newLimitMessage: null,
      reviewLimitMessage: null,
    })
    expect(
      getTodayLimitMessages(
        makeToday({ new_available: 0, new_remaining: 0, new_limit: 20 }),
        LIMIT_NOW,
      ),
    ).toEqual({
      newLimitReached: true,
      reviewLimitReached: false,
      newLimitMessage: `今日新卡已达上限（20 张）${RESET_SUFFIX}`,
      reviewLimitMessage: null,
    })
    expect(
      getTodayLimitMessages(
        makeToday({ new_available: 0, new_remaining: 0, new_limit: 0 }),
        LIMIT_NOW,
      ),
    ).toMatchObject({
      newLimitReached: true,
      newLimitMessage: `今日新卡已暂停（上限为 0 张）${RESET_SUFFIX}`,
    })
    expect(
      getTodayLimitMessages(
        makeToday({ due_review: 3, review_remaining: 0, review_limit: 200 }),
        LIMIT_NOW,
      ),
    ).toEqual({
      newLimitReached: false,
      reviewLimitReached: true,
      newLimitMessage: null,
      reviewLimitMessage: `今日复习已达上限（200 张）${RESET_SUFFIX}`,
    })
    expect(
      getTodayLimitMessages(
        makeToday({ due_review: 3, review_remaining: 0, review_limit: 0 }),
        LIMIT_NOW,
      ),
    ).toMatchObject({
      reviewLimitReached: true,
      reviewLimitMessage: `今日复习已暂停（上限为 0 张）${RESET_SUFFIX}`,
    })
    expect(
      getTodayLimitMessages(makeToday({ due_review: 0, review_remaining: 0 }), LIMIT_NOW),
    ).toMatchObject({ reviewLimitReached: false, reviewLimitMessage: null })
    expect(
      getTodayLimitMessages(
        makeToday({ new_available: 0, new_remaining: 0, new_limit: 20, next_reset_at: 'invalid' }),
        LIMIT_NOW,
      ).newLimitMessage,
    ).toBe('今日新卡已达上限（20 张）')
  })

  it('自动刷新判定仅在到期且未重复尝试时触发', () => {
    const now = new Date(2026, 4, 10, 9, 0, 0)
    const due = new Date(2026, 4, 10, 9, 0, 0)
    const future = new Date(2026, 4, 10, 9, 5, 0)
    expect(shouldAutoRefreshForNextDue(null, now)).toBe(false)
    expect(shouldAutoRefreshForNextDue('bad', now)).toBe(false)
    expect(shouldAutoRefreshForNextDue(future.toISOString(), now)).toBe(false)
    expect(shouldAutoRefreshForNextDue(due.toISOString(), now)).toBe(true)
    expect(shouldAutoRefreshForNextDue(due.toISOString(), now, due.toISOString())).toBe(false)
    expect(shouldAutoRefreshForNextDue(due.toISOString(), now, 'other-key')).toBe(true)
    expect(shouldAutoRefreshForNextDue(due.toISOString(), due.toISOString())).toBe(true)
  })

  it('非空队列不产生空队列原因', () => {
    expect(resolveEmptyQueueReason({ today: makeToday(), queueLength: 2 })).toBeNull()
  })

  it('没有活跃卡片时优先提示去添加卡片', () => {
    expect(
      resolveEmptyQueueReason({
        today: makeToday({ new_limit: 0, new_remaining: 0 }),
        totals: { active_cards: 0, new_cards: 0, orphaned_cards: 2 },
      }),
    ).toEqual({
      reason: 'no_cards',
      message: '暂无卡片，去笔记中添加 #card',
      hint: null,
    })
  })

  it('区分新卡上限、复习上限与同时触顶', () => {
    expect(
      resolveEmptyQueueReason({
        today: makeToday({ new_available: 0, new_remaining: 0, new_limit: 20 }),
        totals: { active_cards: 10, new_cards: 10, orphaned_cards: 0 },
        now: LIMIT_NOW,
      }),
    ).toEqual({
      reason: 'new_limit',
      message: `今日新卡已达上限（20 张）${RESET_SUFFIX}`,
      hint: null,
    })

    expect(
      resolveEmptyQueueReason({
        today: makeToday({ new_available: 5, due_review: 4, review_remaining: 0, review_limit: 200 }),
        totals: { active_cards: 10, new_cards: 5, orphaned_cards: 0 },
        now: LIMIT_NOW,
      }),
    ).toEqual({
      reason: 'review_limit',
      message: `今日复习已达上限（200 张）${RESET_SUFFIX}`,
      hint: null,
    })

    expect(
      resolveEmptyQueueReason({
        today: makeToday({
          new_available: 0,
          new_remaining: 0,
          new_limit: 20,
          due_review: 4,
          review_remaining: 0,
          review_limit: 200,
        }),
        totals: { active_cards: 10, new_cards: 10, orphaned_cards: 0 },
        now: LIMIT_NOW,
      }),
    ).toEqual({
      reason: 'limits_reached',
      message: `今日新卡已达上限（20 张）${RESET_SUFFIX}\n今日复习已达上限（200 张）${RESET_SUFFIX}`,
      hint: null,
    })

    expect(
      resolveEmptyQueueReason({
        today: makeToday({ new_available: 0, new_remaining: 0, new_limit: 0 }),
        totals: { active_cards: 3, new_cards: 0, orphaned_cards: 0 },
        now: LIMIT_NOW,
      }),
    ).toEqual({
      reason: 'no_due_cards',
      message: '暂无到期卡片',
      hint: '今日到期卡片已全部完成，可稍后重新检查。',
    })

    expect(
      resolveEmptyQueueReason({
        today: makeToday({
          new_available: 0,
          new_remaining: 0,
          new_limit: 0,
          due_review: 2,
          review_remaining: 0,
          review_limit: 0,
        }),
        totals: { active_cards: 3, new_cards: 0, orphaned_cards: 0 },
        now: LIMIT_NOW,
      }),
    ).toMatchObject({
      reason: 'review_limit',
      message: `今日复习已暂停（上限为 0 张）${RESET_SUFFIX}`,
    })
  })

  it('空闲时展示下次复习时间与倒计时提示', () => {
    const now = new Date(2026, 4, 10, 9, 0, 0)
    const due = new Date(2026, 4, 10, 11, 0, 0)
    expect(
      resolveEmptyQueueReason({
        today: makeToday(),
        totals: { active_cards: 2, new_cards: 0, orphaned_cards: 0 },
        next_due_at: due.toISOString(),
        now,
      }),
    ).toEqual({
      reason: 'waiting_next_due',
      message: '暂无到期卡片，下次复习：今天 11:00',
      hint: '有卡片将在 2 小时后再次出现',
    })

    const past = new Date(2026, 4, 10, 8, 0, 0)
    expect(
      resolveEmptyQueueReason({
        today: makeToday(),
        totals: { active_cards: 2, new_cards: 0, orphaned_cards: 0 },
        next_due_at: past.toISOString(),
        now,
      }),
    ).toEqual({
      reason: 'waiting_next_due',
      message: '暂无到期卡片，下次复习：今天 08:00',
      hint: null,
    })
  })

  it('无到期时间且列表为空时返回兜底原因', () => {
    expect(
      resolveEmptyQueueReason({
        today: makeToday(),
        totals: { active_cards: 1, new_cards: 0, orphaned_cards: 0 },
      }),
    ).toEqual({
      reason: 'no_due_cards',
      message: '暂无到期卡片',
      hint: '今日到期卡片已全部完成，可稍后重新检查。',
    })
    expect(
      resolveEmptyQueueReason({
        today: makeToday(),
        totals: { active_cards: 0, new_cards: 0, orphaned_cards: 0 },
      }),
    ).toEqual({
      reason: 'no_cards',
      message: '暂无卡片，去笔记中添加 #card',
      hint: null,
    })
  })
})

describe('首页复习摘要与队列口径', () => {
  it('已到期与现在可学分别计算，并受复习额度与新卡额度约束', () => {
    expect(
      summarizeTodayReviewAvailability(
        makeToday({
          due_learning: 2,
          due_review: 18,
          review_remaining: 6,
          new_available: 5,
        }),
      ),
    ).toEqual({
      dueLearning: 2,
      dueReview: 18,
      dueCount: 20,
      reviewableReview: 6,
      newAvailable: 5,
      learnableCount: 13,
    })
  })

  it('覆盖路线图中的五种首页场景', () => {
    const newOnly = resolveHomeReviewSummary({
      today: makeToday({ new_available: 5 }),
      totals: { active_cards: 5, new_cards: 5, orphaned_cards: 0 },
      now: LIMIT_NOW,
    })
    expect(newOnly).toMatchObject({
      state: 'new_only',
      headline: '今天还可学习 5 张新卡',
      actionLabel: '学习新卡',
      actionTo: '/review',
      dueCount: 0,
      learnableCount: 5,
      hint: null,
    })

    const limitedDue = resolveHomeReviewSummary({
      today: makeToday({ due_review: 18, review_remaining: 6 }),
      totals: { active_cards: 18, new_cards: 0, orphaned_cards: 0 },
      now: LIMIT_NOW,
    })
    expect(limitedDue).toMatchObject({
      state: 'due',
      headline: '18 张到期，今天还可复习 6 张',
      actionLabel: '开始复习',
      actionTo: '/review',
      dueCount: 18,
      reviewableReview: 6,
      learnableCount: 6,
    })

    const quotaExhausted = resolveHomeReviewSummary({
      today: makeToday({ due_review: 18, review_remaining: 0 }),
      totals: { active_cards: 18, new_cards: 0, orphaned_cards: 0 },
      now: LIMIT_NOW,
    })
    expect(quotaExhausted).toMatchObject({
      state: 'limit_reached',
      headline: '今日复习额度已用完',
      hint: '下次重置：明天 04:00（19 小时后）',
      resetLabel: '下次重置：明天 04:00（19 小时后）',
      actionLabel: '查看计划',
      actionTo: '/review',
      dueCount: 18,
      learnableCount: 0,
    })

    const nextDue = new Date(2026, 4, 10, 9, 10, 0).toISOString()
    const waiting = resolveHomeReviewSummary({
      today: makeToday(),
      totals: { active_cards: 1, new_cards: 0, orphaned_cards: 0 },
      next_due_at: nextDue,
      now: LIMIT_NOW,
    })
    expect(waiting).toMatchObject({
      state: 'waiting_next_due',
      headline: '下一张卡将在 10 分钟后到期',
      hint: '下次到期：今天 09:10',
      actionLabel: '查看计划',
      actionTo: '/review',
      dueCount: 0,
      learnableCount: 0,
      nextDueAt: nextDue,
    })

    const noCards = resolveHomeReviewSummary({
      today: makeToday(),
      totals: { active_cards: 0, new_cards: 0, orphaned_cards: 2 },
      now: LIMIT_NOW,
    })
    expect(noCards).toMatchObject({
      state: 'no_cards',
      headline: '从笔记中创建第一张复习卡',
      hint: null,
      actionLabel: '去制卡',
      actionTo: '/notes',
      dueCount: 0,
      learnableCount: 0,
    })
  })

  it('覆盖无到期任务、额度受限时学新卡与跨日重置', () => {
    const noDue = resolveHomeReviewSummary({
      today: makeToday(),
      totals: { active_cards: 2, new_cards: 0, orphaned_cards: 0 },
      now: LIMIT_NOW,
    })
    expect(noDue).toMatchObject({
      state: 'no_due',
      headline: '暂无到期任务',
      hint: '今日到期卡片已全部完成，可稍后重新查看。',
      actionLabel: '查看计划',
      actionTo: '/review',
    })

    const newBeforeReset = resolveHomeReviewSummary({
      today: makeToday({
        due_review: 18,
        review_remaining: 0,
        new_available: 5,
      }),
      totals: { active_cards: 23, new_cards: 5, orphaned_cards: 0 },
      now: LIMIT_NOW,
    })
    expect(newBeforeReset).toMatchObject({
      state: 'new_only',
      headline: '今天还可学习 5 张新卡',
      hint: '今日复习额度已用完；下次重置：明天 04:00（19 小时后）',
      actionLabel: '学习新卡',
    })

    const nextDay = new Date(2026, 4, 11, 4, 0, 0)
    const afterReset = resolveHomeReviewSummary({
      today: makeToday({
        day_key: '2026-05-11',
        due_review: 18,
        review_remaining: 200,
        next_reset_at: new Date(2026, 4, 12, 4, 0, 0).toISOString(),
      }),
      totals: { active_cards: 18, new_cards: 0, orphaned_cards: 0 },
      now: nextDay,
    })
    expect(afterReset).toMatchObject({
      state: 'due',
      headline: '18 张到期',
      actionLabel: '开始复习',
      dueCount: 18,
      learnableCount: 18,
      nextResetAt: new Date(2026, 4, 12, 4, 0, 0).toISOString(),
    })
  })

  it('队列超过单批上限时区分本批数量与今日可学总量', () => {
    expect(
      summarizeReviewQueueBatch(50, {
        due_learning: 2,
        due_review: 50,
        new_available: 8,
      }),
    ).toEqual({
      batchCount: 50,
      totalLearnable: 60,
      truncated: true,
    })
    expect(
      summarizeReviewQueueBatch(3, {
        due_learning: 0,
        due_review: 3,
        new_available: 0,
      }),
    ).toEqual({
      batchCount: 3,
      totalLearnable: 3,
      truncated: false,
    })
  })
})

describe('删除确认文案拼装', () => {
  it('按活跃与孤儿卡片总数生成警告并拼接原描述', () => {
    expect(buildNoteDeleteReviewWarning(null)).toBeNull()
    expect(buildNoteDeleteReviewWarning({ active_count: 0, orphaned_count: 0 })).toBeNull()
    expect(buildNoteDeleteReviewWarning({ active_count: 2, orphaned_count: 0 })).toBe(
      '该笔记的 2 张复习卡及学习进度会随笔记保留，恢复后可继续复习。',
    )
    expect(buildNoteDeleteReviewWarning({ active_count: 2, orphaned_count: 3 })).toBe(
      '该笔记的 5 张复习卡及学习进度会随笔记保留，恢复后可继续复习。',
    )

    const summary = { active_count: 2, orphaned_count: 0 }
    expect(buildDeleteNoteConfirmDescription('确定删除该笔记吗？', summary)).toBe(
      '确定删除该笔记吗？\n该笔记的 2 张复习卡及学习进度会随笔记保留，恢复后可继续复习。',
    )
    expect(buildDeleteNoteConfirmDescription('确定删除该笔记吗？', null)).toBe('确定删除该笔记吗？')
    expect(buildDeleteNoteConfirmDescription('', summary)).toBe(
      '该笔记的 2 张复习卡及学习进度会随笔记保留，恢复后可继续复习。',
    )
  })
})

describe('下次重置、摘要徽标与草稿预览', () => {
  it('下次重置文案包含日期与倒计时', () => {
    const now = new Date(2026, 4, 10, 2, 0, 0)
    const reset = new Date(2026, 4, 10, 4, 0, 0)
    expect(formatReviewNextReset(reset.toISOString(), now)).toBe(
      '下次重置：今天 04:00（2 小时后）',
    )
    expect(formatReviewNextReset(null, now)).toBe('下次重置：—')
    expect(formatReviewNextReset('bad', now)).toBe('下次重置：—')
    expect(formatReviewNextReset(new Date(2026, 4, 10, 1, 0, 0).toISOString(), now)).toBe(
      '下次重置：今天 01:00',
    )
  })

  it('已保存摘要徽标固定为 7 项并保留卡片计数', () => {
    const summary = {
      active_count: 5,
      basic_count: 3,
      cloze_count: 2,
      due_count: 4,
      new_count: 1,
      orphaned_count: 2,
      diagnostics: [
        { code: 'CARD_MISSING_SEPARATOR', message: '缺少分隔符', line: 3, column: 1, severity: 'error' },
      ],
    }
    expect(buildNoteReviewSummaryBadges(summary)).toEqual([
      { key: 'active', label: '活跃', value: 5, tone: 'accent' },
      { key: 'basic', label: '问答', value: 3, tone: 'default' },
      { key: 'cloze', label: '挖空', value: 2, tone: 'default' },
      { key: 'due', label: '到期', value: 4, tone: 'accent' },
      { key: 'new', label: '新卡', value: 1, tone: 'default' },
      { key: 'orphaned', label: '孤儿', value: 2, tone: 'warning' },
      { key: 'diagnostics', label: '诊断', value: 1, tone: 'warning' },
    ])
    expect(
      buildNoteReviewSummaryBadges({
        active_count: 0,
        basic_count: 0,
        cloze_count: 0,
        due_count: 0,
        new_count: 0,
        orphaned_count: 0,
        diagnostics: [],
      }).find((badge) => badge.key === 'diagnostics')?.tone,
    ).toBe('default')
  })

  it('草稿预览徽标与工具栏卡片数文案', () => {
    expect(buildDraftPreviewBadges({ basic: 2, cloze: 1, total: 3 })).toEqual([
      { key: 'total', label: '共', value: 3, tone: 'accent' },
      { key: 'basic', label: '问答', value: 2, tone: 'default' },
      { key: 'cloze', label: '挖空', value: 1, tone: 'default' },
    ])
    expect(formatReviewCardCountBadge(3)).toBe('3 张卡')
    expect(formatReviewCardCountBadge(0)).toBe('0 张卡')
    expect(formatReviewCardCountBadge(-2)).toBe('0 张卡')
    expect(formatReviewCardCountBadge(Number.NaN)).toBe('0 张卡')
    expect(formatReviewCardCountBadge(2.8)).toBe('2 张卡')
  })

  it('诊断按“第 N 行：消息”格式化且不暴露错误码', () => {
    expect(
      formatReviewDiagnostic({
        line: 12,
        message: '缺少 `::` 分隔符',
      }),
    ).toBe('第 12 行：缺少 `::` 分隔符')
  })

  it('草稿防抖判定忽略空白差异并按内容变化触发', () => {
    expect(DRAFT_PREVIEW_DEBOUNCE_MS).toBe(500)
    expect(shouldPreviewDraftContent('', null)).toBe(false)
    expect(shouldPreviewDraftContent('   \n ', '旧内容')).toBe(false)
    expect(shouldPreviewDraftContent('问题 :: 答案 #card', null)).toBe(true)
    expect(shouldPreviewDraftContent('问题 :: 答案 #card', '')).toBe(true)
    expect(shouldPreviewDraftContent('问题 :: 答案 #card', '问题 :: 答案 #card')).toBe(false)
    expect(shouldPreviewDraftContent('问题 :: 答案 #card  ', '问题 :: 答案 #card')).toBe(false)
    expect(shouldPreviewDraftContent('问题 :: 新答案 #card', '问题 :: 答案 #card')).toBe(true)
  })
})

describe('制卡模板插入', () => {
  it('空正文和光标处仍插入原有模板并定位光标到模板末尾', () => {
    expect(REVIEW_CARD_TEMPLATES.basic).toBe('问题 :: 答案 #card')
    expect(REVIEW_CARD_TEMPLATES.cloze).toBe('{{c1::答案}} #card/cloze')
    expect(DEFAULT_SELECTION_CARD_FRONT).toBe('问题')

    const basic = insertReviewCardTemplate('', 0, 0, 'basic')
    expect(basic).toEqual({
      content: '问题 :: 答案 #card',
      selectionStart: '问题 :: 答案 #card'.length,
      selectionEnd: '问题 :: 答案 #card'.length,
    })

    const cloze = insertReviewCardTemplate('', 0, 0, 'cloze')
    expect(cloze.content).toBe('{{c1::答案}} #card/cloze')
  })

  it('在已有段落末尾或单换行后插入时补空行形成独立顶层段落', () => {
    const atEnd = insertReviewCardTemplate('已有内容', 4, 4, 'basic')
    expect(atEnd.content).toBe('已有内容\n\n问题 :: 答案 #card')
    expect(atEnd.selectionStart).toBe(atEnd.content.length)

    const afterNewline = insertReviewCardTemplate('已有内容\n', 5, 5, 'basic')
    expect(afterNewline.content).toBe('已有内容\n\n问题 :: 答案 #card')

    const afterBlank = insertReviewCardTemplate('已有内容\n\n', 6, 6, 'cloze')
    expect(afterBlank.content).toBe('已有内容\n\n{{c1::答案}} #card/cloze')
  })

  it('光标位于段落中间时在原处插入并用空行分隔前后正文', () => {
    const mid = insertReviewCardTemplate('前文后文', 2, 2, 'basic')
    expect(mid.content).toBe('前文\n\n问题 :: 答案 #card\n\n后文')
    expect(mid.selectionStart).toBe('前文\n\n问题 :: 答案 #card'.length)
  })

  it('有选区时保留原文，不再用模板替换选中内容', () => {
    const basic = insertReviewCardTemplate('前文旧内容后文', 2, 5, 'basic')
    expect(basic.content).toBe('前文旧内容后文\n\n问题 :: 旧内容 #card')
    expect(basic.content.startsWith('前文旧内容后文')).toBe(true)
    expect(basic.selectionStart).toBe(2)
    expect(basic.selectionEnd).toBe(5)

    const cloze = insertReviewCardTemplate('前文旧内容后文', 2, 5, 'cloze')
    expect(cloze.content).toBe(
      '前文旧内容后文\n\n前文{{c1::旧内容}}后文 #card/cloze',
    )
    expect(cloze.selectionStart).toBe(2)
    expect(cloze.selectionEnd).toBe(5)
  })

  it('保留 CRLF 换行风格并夹紧非法选区', () => {
    const crlf = insertReviewCardTemplate('第一段\r\n第二段', 5, 5, 'basic')
    expect(crlf.content).toBe('第一段\r\n\r\n问题 :: 答案 #card\r\n\r\n第二段')

    const selectedAll = insertReviewCardTemplate('abc', -5, 99, 'cloze')
    expect(selectedAll.content).toBe('abc\n\n{{c1::abc}} #card/cloze')
    expect(selectedAll.selectionStart).toBe(0)
    expect(selectedAll.selectionEnd).toBe(3)

    const invalid = insertReviewCardTemplate('abc', Number.NaN, Number.NaN, 'basic')
    expect(invalid.content).toBe('abc\n\n问题 :: 答案 #card')
    expect(invalid.selectionStart).toBe(invalid.content.length)
  })
})

describe('选区制卡', () => {
  it('中文段落选区保留正文，并把选区作为问答卡答案', () => {
    const content = '事务隔离级别包括读未提交、读已提交、可重复读和串行化。'
    const selected = '可重复读和串行化'
    const start = content.indexOf(selected)
    const end = start + selected.length
    const plan = buildSelectionCardPlan({
      kind: 'basic',
      content,
      selectionStart: start,
      selectionEnd: end,
      front: '事务隔离级别中哪些能避免幻读？',
    })

    expect(plan.baseContent).toBe(content)
    expect(plan.selectedText).toBe(selected)
    expect(plan.front).toBe('事务隔离级别中哪些能避免幻读？')
    expect(plan.cardParagraph).toBe(
      '事务隔离级别中哪些能避免幻读？ :: 可重复读和串行化 #card',
    )
    expect(plan.content).toBe(
      `${content}\n\n事务隔离级别中哪些能避免幻读？ :: 可重复读和串行化 #card`,
    )
    expect(plan.content.startsWith(content)).toBe(true)
    expect(plan.selectionStart).toBe(start)
    expect(plan.selectionEnd).toBe(end)
  })

  it('挖空卡在所在段落副本中标出选区，原段落保持不变', () => {
    const content = '第一段\n\nTCP 是面向连接的、可靠的传输层协议。\n\n最后一段'
    const selected = '面向连接'
    const start = content.indexOf(selected)
    const end = start + selected.length
    const plan = buildSelectionCardPlan({
      kind: 'cloze',
      content,
      selectionStart: start,
      selectionEnd: end,
    })

    expect(plan.cardParagraph).toBe(
      'TCP 是{{c1::面向连接}}的、可靠的传输层协议。 #card/cloze',
    )
    expect(plan.content).toBe(
      '第一段\n\nTCP 是面向连接的、可靠的传输层协议。\n\n' +
        'TCP 是{{c1::面向连接}}的、可靠的传输层协议。 #card/cloze\n\n' +
        '最后一段',
    )
    expect(plan.content.startsWith(content.slice(0, content.indexOf('最后一段')))).toBe(true)
  })

  it('混合换行选区折叠为单段内容，并按正文换行风格插入', () => {
    const content = '第一段中文\r\n第二段中文\n第三段结尾'
    const selected = '第二段中文\n第三段结尾'
    const start = content.indexOf(selected)
    const end = start + selected.length
    const basic = buildSelectionCardPlan({
      kind: 'basic',
      content,
      selectionStart: start,
      selectionEnd: end,
      front: '后两段写了什么？',
    })

    expect(basic.cardParagraph).toBe('后两段写了什么？ :: 第二段中文 第三段结尾 #card')
    expect(basic.content).toBe(`${content}\r\n\r\n${basic.cardParagraph}`)
    expect(basic.content.slice(0, content.length)).toBe(content)

    const clozeStart = content.indexOf('第二段')
    const clozeEnd = clozeStart + '第二段'.length
    const cloze = buildSelectionCardPlan({
      kind: 'cloze',
      content,
      selectionStart: clozeStart,
      selectionEnd: clozeEnd,
    })
    expect(cloze.cardParagraph).toBe(
      '第一段中文\r\n{{c1::第二段}}中文\r\n第三段结尾 #card/cloze',
    )
    expect(cloze.cardParagraph.replace(/\r\n/g, '')).not.toContain('\n')
    expect(cloze.content.slice(0, content.length)).toBe(content)
  })

  it('代码块内选区不破坏代码块，卡片插在围栏之后', () => {
    const content = [
      '# 示例',
      '',
      '```ts',
      'const a = 1',
      'const b = 2',
      '```',
      '结尾',
    ].join('\n')
    const start = content.indexOf('const a = 1')
    const end = content.indexOf('const b = 2') + 'const b = 2'.length
    const basic = buildSelectionCardPlan({
      kind: 'basic',
      content,
      selectionStart: start,
      selectionEnd: end,
    })

    expect(basic.cardParagraph).toBe('问题 :: const a = 1 const b = 2 #card')
    expect(basic.content).toContain(
      '```ts\nconst a = 1\nconst b = 2\n```\n\n问题 :: const a = 1 const b = 2 #card\n\n结尾',
    )
    const fenceCloseEnd = content.indexOf('```\n结尾') + 3
    expect(basic.content.startsWith(content.slice(0, fenceCloseEnd))).toBe(true)
    expect(basic.content.endsWith('\n结尾')).toBe(true)

    const cloze = buildSelectionCardPlan({
      kind: 'cloze',
      content,
      selectionStart: start,
      selectionEnd: end,
    })
    expect(cloze.cardParagraph).toBe(
      '{{c1::const a = 1 const b = 2}} #card/cloze',
    )
    expect(cloze.content).toContain(
      '```ts\nconst a = 1\nconst b = 2\n```\n\n{{c1::const a = 1 const b = 2}} #card/cloze\n\n结尾',
    )
  })

  it('已有制卡标记时保留原卡，并规避分隔符、标签和花括号冲突', () => {
    const basicCard = '事务隔离 :: 读已提交 #card'
    const selectAnswerStart = basicCard.indexOf('读已提交')
    const answerPlan = buildSelectionCardPlan({
      kind: 'basic',
      content: basicCard,
      selectionStart: selectAnswerStart,
      selectionEnd: selectAnswerStart + '读已提交'.length,
    })
    expect(answerPlan.content).toBe(
      '事务隔离 :: 读已提交 #card\n\n问题 :: 读已提交 #card',
    )
    expect(answerPlan.content.startsWith(basicCard)).toBe(true)

    const fullPlan = buildSelectionCardPlan({
      kind: 'basic',
      content: basicCard,
      selectionStart: 0,
      selectionEnd: basicCard.length,
    })
    expect(fullPlan.cardParagraph).toBe(
      '问题 :: 事务隔离 :: 读已提交 \\#card #card',
    )
    expect(fullPlan.content.startsWith(basicCard)).toBe(true)

    const clozePlan = buildSelectionCardPlan({
      kind: 'cloze',
      content: basicCard,
      selectionStart: selectAnswerStart,
      selectionEnd: selectAnswerStart + '读已提交'.length,
    })
    expect(clozePlan.cardParagraph).toBe(
      '事务隔离 :: {{c1::读已提交}} #card/cloze',
    )
    expect(clozePlan.content.startsWith(basicCard)).toBe(true)

    const existingCloze = 'TCP 是 {{c1::面向连接}} 的协议。 #card/cloze'
    const clozeStart = existingCloze.indexOf('面向连接')
    const cleanCloze = buildSelectionCardPlan({
      kind: 'cloze',
      content: existingCloze,
      selectionStart: clozeStart,
      selectionEnd: clozeStart + '面向连接'.length,
    })
    expect(cleanCloze.cardParagraph).toBe('{{c1::面向连接}} #card/cloze')
    expect(cleanCloze.content.startsWith(existingCloze)).toBe(true)

    const problemFront = buildSelectionCardPlan({
      kind: 'basic',
      content: 'std::vector 支持随机访问。',
      selectionStart: 0,
      selectionEnd: 'std::vector'.length,
      front: 'C++ 中的 std::vector 是什么？',
    })
    expect(problemFront.front).toBe('C++ 中的 std：：vector 是什么？')
    expect(problemFront.cardParagraph).toBe(
      'C++ 中的 std：：vector 是什么？ :: std::vector #card',
    )
  })

  it('同一选区重复生成确定性候选，预览校验与冲突判定正确', () => {
    const content = '索引的作用是加速查询。\n\n事务用于保证一致性。'
    const start = content.indexOf('加速查询')
    const end = start + '加速查询'.length
    const first = buildSelectionCardPlan({
      kind: 'basic',
      content,
      selectionStart: start,
      selectionEnd: end,
      front: '索引的作用是什么？',
    })
    const second = buildSelectionCardPlan({
      kind: 'basic',
      content,
      selectionStart: start,
      selectionEnd: end,
      front: '索引的作用是什么？',
    })

    expect(second).toEqual(first)
    expect(first.baseContent).toBe(content)
    expect(canApplySelectionCardPlan(first, content)).toBe(true)
    expect(canApplySelectionCardPlan(first, `${content}\n新增内容`)).toBe(false)

    expect(isSelectionCardPreviewConfirmable(0, [])).toBe(false)
    expect(isSelectionCardPreviewConfirmable(1, [])).toBe(true)
    expect(
      isSelectionCardPreviewConfirmable(1, [{ severity: 'warning' }]),
    ).toBe(true)
    expect(
      isSelectionCardPreviewConfirmable(1, [{ severity: 'error' }]),
    ).toBe(false)
  })

  it('选区中的换行与制卡标签在问答卡答案中转义为同一段文本', () => {
    const content = '说明\n旧标签 #card\n结束'
    const start = content.indexOf('旧标签')
    const end = content.indexOf('结束') + '结束'.length
    const plan = buildSelectionCardPlan({
      kind: 'basic',
      content,
      selectionStart: start,
      selectionEnd: end,
      front: '选了什么？',
    })

    expect(plan.cardParagraph).toBe('选了什么？ :: 旧标签 \\#card 结束 #card')
    expect(plan.content.slice(0, content.length)).toBe(content)
  })
})

describe('错误展示映射', () => {
  it('覆盖全部已知错误码', () => {
    expect(Object.keys(REVIEW_ERROR_DISPLAY_MAP).sort()).toEqual(
      [
        'REVIEW_CARD_NOT_FOUND',
        'REVIEW_CARD_ORPHANED',
        'REVIEW_INVALID_RATING',
        'REVIEW_MODEL_MISMATCH',
        'REVIEW_NOTE_NOT_FOUND',
        'REVIEW_REQUEST_CONFLICT',
        'REVIEW_REQUEST_INVALID',
        'REVIEW_SETTINGS_INVALID',
        'REVIEW_UNDO_NOT_ALLOWED',
        'REVIEW_VALIDATION_FAILED',
      ].sort(),
    )

    expect(getReviewErrorDisplay('REVIEW_CARD_ORPHANED')).toEqual({
      code: 'REVIEW_CARD_ORPHANED',
      message: '卡片已在笔记中变更或删除',
      action: 'refresh_queue',
      retryable: false,
      removeCurrentCard: true,
    })
    expect(getReviewErrorDisplay('REVIEW_CARD_NOT_FOUND')).toMatchObject({
      message: '卡片已在笔记中变更或删除',
      action: 'refresh_queue',
      removeCurrentCard: true,
    })
    expect(getReviewErrorDisplay('REVIEW_NOTE_NOT_FOUND')).toMatchObject({
      message: '笔记不存在或已被删除',
      action: 'refresh_queue',
      removeCurrentCard: false,
    })
    expect(getReviewErrorDisplay('REVIEW_INVALID_RATING')).toMatchObject({
      message: '评分值无效，请重新评分',
      action: 'none',
      retryable: false,
    })
    expect(getReviewErrorDisplay('REVIEW_REQUEST_INVALID')).toMatchObject({
      message: '提交参数无效，请刷新后重试',
      action: 'refresh_queue',
    })
    expect(getReviewErrorDisplay('REVIEW_REQUEST_CONFLICT')).toMatchObject({
      message: '该评分请求与已有记录冲突，请刷新后重试',
      action: 'refresh_queue',
    })
    expect(getReviewErrorDisplay('REVIEW_VALIDATION_FAILED')).toMatchObject({
      message: '请求参数校验失败',
      action: 'none',
    })
    expect(getReviewErrorDisplay('REVIEW_SETTINGS_INVALID')).toMatchObject({
      message: '复习设置不合法，请检查后重试',
      action: 'open_settings',
    })
    expect(getReviewErrorDisplay('REVIEW_MODEL_MISMATCH')).toMatchObject({
      message: '复习模型版本不匹配，请刷新后重试',
      action: 'refresh_queue',
    })
    expect(getReviewErrorDisplay('REVIEW_UNDO_NOT_ALLOWED')).toMatchObject({
      message: '仅可撤销 5 分钟内最近一次评分',
      action: 'none',
    })
  })

  it('未知或缺失错误码使用兜底文案并允许重试', () => {
    expect(getReviewErrorDisplay(null, '数据库繁忙')).toEqual({
      code: null,
      message: '数据库繁忙',
      action: 'retry',
      retryable: true,
      removeCurrentCard: false,
    })
    expect(getReviewErrorDisplay('  ', '  ')).toEqual({
      code: null,
      message: '操作失败，请稍后重试',
      action: 'retry',
      retryable: true,
      removeCurrentCard: false,
    })
    expect(getReviewErrorDisplay('REVIEW_UNKNOWN_CODE', '未知错误详情')).toEqual({
      code: 'REVIEW_UNKNOWN_CODE',
      message: '未知错误详情',
      action: 'retry',
      retryable: true,
      removeCurrentCard: false,
    })
    expect(getReviewErrorDisplay(' REVIEW_CARD_ORPHANED ')).toMatchObject({
      code: 'REVIEW_CARD_ORPHANED',
      removeCurrentCard: true,
    })
  })
})

describe('卡片浏览筛选参数映射', () => {
  it('保留有效筛选并 trim 课程与关键字', () => {
    expect(
      buildListReviewCardsInput(
        {
          status: 'orphaned',
          phase: 'review',
          courseId: '  c1  ',
          keyword: '  TCP  ',
        },
        { limit: 50, offset: 100 },
      ),
    ).toEqual({
      status: 'orphaned',
      phase: 'review',
      courseId: 'c1',
      keyword: 'TCP',
      limit: 50,
      offset: 100,
    })
  })

  it('空筛选与空白关键字转为 null，缺省分页为空', () => {
    expect(
      buildListReviewCardsInput({
        status: '',
        phase: '',
        courseId: '   ',
        keyword: '   ',
      }),
    ).toEqual({
      status: null,
      phase: null,
      courseId: null,
      keyword: null,
      limit: null,
      offset: null,
    })

    expect(
      buildListReviewCardsInput(
        {
          status: 'active',
          phase: '',
          courseId: '',
          keyword: '',
        },
        { limit: 20, offset: 0 },
      ),
    ).toEqual({
      status: 'active',
      phase: null,
      courseId: null,
      keyword: null,
      limit: 20,
      offset: 0,
    })
  })
})

describe('课程与知识点删除确认文案', () => {
  it('无卡片、非法数量或 0 时保留原文案', () => {
    expect(buildCourseDeleteReviewWarning(0)).toBeNull()
    expect(buildCourseDeleteReviewWarning(-3)).toBeNull()
    expect(buildCourseDeleteReviewWarning(Number.NaN)).toBeNull()
    expect(buildCourseDeleteReviewWarning(null)).toBeNull()
    expect(buildKnowledgePointDeleteReviewWarning(0)).toBeNull()
    expect(buildKnowledgePointDeleteReviewWarning(undefined)).toBeNull()

    expect(buildCourseDeleteConfirmDescription('确定删除课程吗？', 0)).toBe(
      '确定删除课程吗？',
    )
    expect(buildKnowledgePointDeleteConfirmDescription('确定删除知识点吗？', null)).toBe(
      '确定删除知识点吗？',
    )
  })

  it('按卡片总数生成课程/知识点进度提示并拼接原文案', () => {
    expect(buildCourseDeleteReviewWarning(4)).toBe(
      '该课程下的 4 张复习卡及学习进度会随快照保留，恢复后可继续复习。',
    )
    expect(buildCourseDeleteReviewWarning(2.9)).toBe(
      '该课程下的 2 张复习卡及学习进度会随快照保留，恢复后可继续复习。',
    )
    expect(buildKnowledgePointDeleteReviewWarning(7)).toBe(
      '该知识点及其子知识点下的 7 张复习卡及学习进度会随快照保留，恢复后可继续复习。',
    )

    expect(buildCourseDeleteConfirmDescription('确定删除课程吗？', 4)).toBe(
      '确定删除课程吗？\n该课程下的 4 张复习卡及学习进度会随快照保留，恢复后可继续复习。',
    )
    expect(buildKnowledgePointDeleteConfirmDescription('确定删除知识点吗？', 7)).toBe(
      '确定删除知识点吗？\n该知识点及其子知识点下的 7 张复习卡及学习进度会随快照保留，恢复后可继续复习。',
    )
    expect(appendReviewDeleteWarning('', '警告')).toBe('警告')
    expect(appendReviewDeleteWarning('原文', null)).toBe('原文')
  })
})

describe('撤销状态判定', () => {
  it('5 分钟窗口内可撤销并给出剩余倒计时', () => {
    const submittedAt = 1_000_000
    expect(evaluateReviewUndoAvailability(submittedAt, submittedAt)).toEqual({
      canUndo: true,
      remainingMs: REVIEW_UNDO_WINDOW_MS,
      remainingLabel: '5:00',
    })
    expect(
      evaluateReviewUndoAvailability(submittedAt, submittedAt + REVIEW_UNDO_WINDOW_MS),
    ).toEqual({
      canUndo: true,
      remainingMs: 0,
      remainingLabel: '0:00',
    })
    expect(
      evaluateReviewUndoAvailability(submittedAt, submittedAt + 4 * 60 * 1000 + 30 * 1000),
    ).toEqual({
      canUndo: true,
      remainingMs: 30_000,
      remainingLabel: '0:30',
    })
  })

  it('超时、无记录与非法参数均不可撤销', () => {
    const submittedAt = 1_000_000
    expect(
      evaluateReviewUndoAvailability(
        submittedAt,
        submittedAt + REVIEW_UNDO_WINDOW_MS + 1,
      ),
    ).toEqual({
      canUndo: false,
      remainingMs: 0,
      remainingLabel: '0:00',
    })
    expect(evaluateReviewUndoAvailability(null, submittedAt)).toEqual({
      canUndo: false,
      remainingMs: 0,
      remainingLabel: '0:00',
    })
    expect(evaluateReviewUndoAvailability(undefined, submittedAt).canUndo).toBe(false)
    expect(evaluateReviewUndoAvailability(Number.NaN, submittedAt).canUndo).toBe(false)
    expect(evaluateReviewUndoAvailability(submittedAt, Number.NaN).canUndo).toBe(false)
  })
})

describe('统计格式化与区间参数', () => {
  it('区间参数默认 30 并钳制到 7..365', () => {
    expect(REVIEW_STATS_RANGE_OPTIONS).toEqual([7, 30, 90, 365])
    expect(normalizeReviewStatsDays(undefined)).toBe(30)
    expect(normalizeReviewStatsDays(null)).toBe(30)
    expect(normalizeReviewStatsDays(Number.NaN)).toBe(30)
    expect(normalizeReviewStatsDays(7)).toBe(7)
    expect(normalizeReviewStatsDays(30.9)).toBe(30)
    expect(normalizeReviewStatsDays(-5)).toBe(7)
    expect(normalizeReviewStatsDays(6)).toBe(7)
    expect(normalizeReviewStatsDays(999)).toBe(365)
  })

  it('百分比格式化无除零且保留最多 1 位小数', () => {
    expect(formatReviewPercent(null)).toBe('—')
    expect(formatReviewPercent(undefined)).toBe('—')
    expect(formatReviewPercent(Number.NaN)).toBe('—')
    expect(formatReviewPercent(0)).toBe('0%')
    expect(formatReviewPercent(0.5)).toBe('50%')
    expect(formatReviewPercent(1)).toBe('100%')
    expect(formatReviewPercent(1 / 3)).toBe('33.3%')
    expect(formatReviewPercent(2)).toBe('100%')
  })

  it('日期标签与模型版本显示', () => {
    expect(formatReviewDayLabel('2026-12-20')).toBe('12-20')
    expect(formatReviewDayLabel('bad')).toBe('bad')
    expect(formatReviewDayLabel(null)).toBe('—')
    expect(getReviewModelVersionLabel('fsrs-7')).toBe('FSRS-7')
    expect(getReviewModelVersionLabel('fsrs-6')).toBe('FSRS-6')
    expect(getReviewModelVersionLabel('custom')).toBe('custom')
    expect(getReviewModelVersionLabel(null)).toBe('—')
  })

  it('每日汇总按加权计算忘记率且空数据不除零', () => {
    expect(summarizeReviewDaily([])).toEqual({
      reviewedTotal: 0,
      newLearned: 0,
      reviewDone: 0,
      learningReviews: 0,
      againCount: 0,
      againRate: null,
      activeDays: 0,
    })
    const summary = summarizeReviewDaily([
      {
        day_key: '2026-12-19',
        reviewed_total: 4,
        new_learned: 2,
        review_done: 1,
        learning_reviews: 1,
        again_count: 1,
        again_rate: 0.25,
      },
      {
        day_key: '2026-12-20',
        reviewed_total: 0,
        new_learned: 0,
        review_done: 0,
        learning_reviews: 0,
        again_count: 0,
        again_rate: null,
      },
      {
        day_key: '2026-12-21',
        reviewed_total: 6,
        new_learned: 1,
        review_done: 4,
        learning_reviews: 1,
        again_count: 2,
        again_rate: 1 / 3,
      },
    ])
    expect(summary).toEqual({
      reviewedTotal: 10,
      newLearned: 3,
      reviewDone: 5,
      learningReviews: 2,
      againCount: 3,
      againRate: 0.3,
      activeDays: 2,
    })
  })

  it('每日趋势与预测高度在全空时安全为 0', () => {
    const emptyDaily = buildReviewDailyChart([
      {
        day_key: '2026-12-20',
        reviewed_total: 0,
        new_learned: 0,
        review_done: 0,
        learning_reviews: 0,
        again_count: 0,
        again_rate: null,
      },
    ])
    expect(emptyDaily[0].heightPercent).toBe(0)
    expect(emptyDaily[0].segments.every((segment) => segment.sharePercent === 0)).toBe(true)

    const chart = buildReviewDailyChart([
      {
        day_key: '2026-12-19',
        reviewed_total: 2,
        new_learned: 1,
        review_done: 1,
        learning_reviews: 0,
        again_count: 1,
        again_rate: 0.5,
      },
      {
        day_key: '2026-12-20',
        reviewed_total: 4,
        new_learned: 1,
        review_done: 2,
        learning_reviews: 1,
        again_count: 0,
        again_rate: 0,
      },
    ])
    expect(chart[0]).toMatchObject({
      label: '12-19',
      heightPercent: 50,
      reviewedTotal: 2,
    })
    expect(chart[0].segments.map((segment) => segment.sharePercent)).toEqual([50, 50, 0])
    expect(chart[1].heightPercent).toBe(100)
    expect(chart[1].segments.map((segment) => segment.sharePercent)).toEqual([25, 50, 25])

    expect(buildReviewForecastChart([])).toEqual([])
    expect(
      buildReviewForecastChart([
        { day_key: '2026-12-20', due_count: 0 },
        { day_key: '2026-12-21', due_count: 3 },
        { day_key: '2026-12-22', due_count: 6 },
      ]),
    ).toEqual([
      { day_key: '2026-12-20', label: '12-20', dueCount: 0, heightPercent: 0 },
      { day_key: '2026-12-21', label: '12-21', dueCount: 3, heightPercent: 50 },
      { day_key: '2026-12-22', label: '12-22', dueCount: 6, heightPercent: 100 },
    ])
  })

  it('阶段分布总数与占比在 0 卡时不除零', () => {
    expect(buildReviewPhaseBreakdown(null)).toEqual({
      total: 0,
      items: [
        { key: 'new', label: '新卡', count: 0, percent: 0 },
        { key: 'learning', label: '学习中', count: 0, percent: 0 },
        { key: 'relearning', label: '重学中', count: 0, percent: 0 },
        { key: 'review', label: '复习', count: 0, percent: 0 },
        { key: 'orphaned', label: '已孤儿化', count: 0, percent: 0 },
      ],
    })
    const breakdown = buildReviewPhaseBreakdown({
      new: 1,
      learning: 1,
      relearning: 0,
      review: 2,
      orphaned: 0,
    })
    expect(breakdown.total).toBe(4)
    expect(breakdown.items.map((item) => item.percent)).toEqual([25, 25, 0, 50, 0])
  })
})
