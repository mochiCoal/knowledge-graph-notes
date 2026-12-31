import { mapOutsideMath } from './markdownMath'
import type {
  CardDiagnostic,
  ListReviewCardsInput,
  NoteReviewSummary,
  PreviewNoteCardsCounts,
  ReviewCardKind,
  ReviewCardStatus,
  ReviewDailyStat,
  ReviewForecastDay,
  ReviewPhase,
  ReviewPhaseCounts,
  ReviewQueueCounts,
  ReviewRating,
  ReviewSettingsView,
  ReviewTotals,
  TodayReviewCounts,
  UpdateReviewSettingsInput,
} from '@/types/review'

const EMPTY_VALUE = '—'

export const REVIEW_UNDO_WINDOW_MS = 5 * 60 * 1000

export interface ReviewUndoAvailability {
  canUndo: boolean
  remainingMs: number
  remainingLabel: string
}

/** 撤销窗口判定：评分后 5 分钟内可撤销，超时/无记录返回不可用 */
export function evaluateReviewUndoAvailability(
  lastSubmittedAt: number | null | undefined,
  now: number = Date.now(),
  windowMs: number = REVIEW_UNDO_WINDOW_MS,
): ReviewUndoAvailability {
  if (
    typeof lastSubmittedAt !== 'number' ||
    !Number.isFinite(lastSubmittedAt) ||
    !Number.isFinite(now) ||
    !Number.isFinite(windowMs) ||
    windowMs < 0
  ) {
    return { canUndo: false, remainingMs: 0, remainingLabel: '0:00' }
  }

  const rawRemaining = lastSubmittedAt + windowMs - now
  const canUndo = rawRemaining >= 0
  const remainingMs = Math.max(0, rawRemaining)
  const totalSeconds = Math.ceil(remainingMs / 1000)
  const minutes = Math.floor(totalSeconds / 60)
  const seconds = totalSeconds % 60
  return {
    canUndo,
    remainingMs,
    remainingLabel: `${minutes}:${String(seconds).padStart(2, '0')}`,
  }
}

export const REVIEW_STATS_RANGE_OPTIONS = [7, 30, 90, 365] as const
export const REVIEW_STATS_DEFAULT_DAYS = 30
export const REVIEW_STATS_MIN_DAYS = 7
export const REVIEW_STATS_MAX_DAYS = 365

/** 统计区间参数：默认 30 天，非数字回退默认值，其余取整并钳制到 7..365 */
export function normalizeReviewStatsDays(days: number | null | undefined): number {
  if (typeof days !== 'number' || !Number.isFinite(days)) {
    return REVIEW_STATS_DEFAULT_DAYS
  }
  return Math.min(REVIEW_STATS_MAX_DAYS, Math.max(REVIEW_STATS_MIN_DAYS, Math.floor(days)))
}

/** 百分比格式化：空值/非数字显示占位符，避免 0 除；保留最多 1 位小数 */
export function formatReviewPercent(rate: number | null | undefined): string {
  if (typeof rate !== 'number' || !Number.isFinite(rate)) return EMPTY_VALUE
  const percent = Math.min(100, Math.max(0, rate * 100))
  if (percent === 0) return '0%'
  if (percent === 100) return '100%'
  return `${percent.toFixed(1).replace(/\.0$/, '')}%`
}

/** `YYYY-MM-DD` 显示为 `MM-DD`，无法解析时原样返回 */
export function formatReviewDayLabel(dayKey: string | null | undefined): string {
  if (!dayKey) return EMPTY_VALUE
  const match = /^\d{4}-(\d{2})-(\d{2})$/.exec(dayKey)
  return match ? `${match[1]}-${match[2]}` : dayKey
}

export interface ReviewStatsSummary {
  reviewedTotal: number
  newLearned: number
  reviewDone: number
  learningReviews: number
  againCount: number
  againRate: number | null
  activeDays: number
}

export function summarizeReviewDaily(daily: readonly ReviewDailyStat[]): ReviewStatsSummary {
  const summary: ReviewStatsSummary = {
    reviewedTotal: 0,
    newLearned: 0,
    reviewDone: 0,
    learningReviews: 0,
    againCount: 0,
    againRate: null,
    activeDays: 0,
  }
  for (const day of daily) {
    summary.reviewedTotal += day.reviewed_total
    summary.newLearned += day.new_learned
    summary.reviewDone += day.review_done
    summary.learningReviews += day.learning_reviews
    summary.againCount += day.again_count
    if (day.reviewed_total > 0) summary.activeDays += 1
  }
  summary.againRate =
    summary.reviewedTotal > 0 ? summary.againCount / summary.reviewedTotal : null
  return summary
}

export interface ReviewDailyChartSegment {
  key: 'new' | 'review' | 'learning'
  label: string
  value: number
  sharePercent: number
}

export interface ReviewDailyChartPoint {
  day_key: string
  label: string
  reviewedTotal: number
  heightPercent: number
  segments: ReviewDailyChartSegment[]
}

/** 每日柱状图高度：以区间内最大复习量为基准，全空时全部为 0 */
export function buildReviewDailyChart(
  daily: readonly ReviewDailyStat[],
): ReviewDailyChartPoint[] {
  let max = 0
  for (const day of daily) {
    if (day.reviewed_total > max) max = day.reviewed_total
  }
  const height = (value: number): number =>
    max > 0 ? Math.min(100, Math.max(0, (value / max) * 100)) : 0
  const share = (value: number, total: number): number =>
    total > 0 ? Math.min(100, Math.max(0, (value / total) * 100)) : 0

  return daily.map((day) => ({
    day_key: day.day_key,
    label: formatReviewDayLabel(day.day_key),
    reviewedTotal: day.reviewed_total,
    heightPercent: height(day.reviewed_total),
    segments: [
      {
        key: 'new',
        label: '新卡',
        value: day.new_learned,
        sharePercent: share(day.new_learned, day.reviewed_total),
      },
      {
        key: 'review',
        label: '复习',
        value: day.review_done,
        sharePercent: share(day.review_done, day.reviewed_total),
      },
      {
        key: 'learning',
        label: '学习',
        value: day.learning_reviews,
        sharePercent: share(day.learning_reviews, day.reviewed_total),
      },
    ],
  }))
}

export interface ReviewForecastChartPoint {
  day_key: string
  label: string
  dueCount: number
  heightPercent: number
}

/** 7 天预测柱状图高度，全空时为 0 */
export function buildReviewForecastChart(
  forecast: readonly ReviewForecastDay[],
): ReviewForecastChartPoint[] {
  let max = 0
  for (const day of forecast) {
    if (day.due_count > max) max = day.due_count
  }
  return forecast.map((day) => ({
    day_key: day.day_key,
    label: formatReviewDayLabel(day.day_key),
    dueCount: day.due_count,
    heightPercent:
      max > 0 ? Math.min(100, Math.max(0, (day.due_count / max) * 100)) : 0,
  }))
}

export interface ReviewPhaseBreakdownItem {
  key: keyof ReviewPhaseCounts
  label: string
  count: number
  percent: number
}

export interface ReviewPhaseBreakdown {
  total: number
  items: ReviewPhaseBreakdownItem[]
}

/** 阶段分布：总数为 0 时占比为 0，避免除零/NaN */
export function buildReviewPhaseBreakdown(
  counts: ReviewPhaseCounts | null | undefined,
): ReviewPhaseBreakdown {
  const safe: ReviewPhaseCounts = {
    new: Math.max(0, counts?.new ?? 0),
    learning: Math.max(0, counts?.learning ?? 0),
    relearning: Math.max(0, counts?.relearning ?? 0),
    review: Math.max(0, counts?.review ?? 0),
    orphaned: Math.max(0, counts?.orphaned ?? 0),
  }
  const items: ReviewPhaseBreakdownItem[] = [
    { key: 'new', label: '新卡', count: safe.new, percent: 0 },
    { key: 'learning', label: '学习中', count: safe.learning, percent: 0 },
    { key: 'relearning', label: '重学中', count: safe.relearning, percent: 0 },
    { key: 'review', label: '复习', count: safe.review, percent: 0 },
    { key: 'orphaned', label: '已孤儿化', count: safe.orphaned, percent: 0 },
  ]
  const total = items.reduce((sum, item) => sum + item.count, 0)
  for (const item of items) {
    item.percent = total > 0 ? (item.count / total) * 100 : 0
  }
  return { total, items }
}

export function getReviewModelVersionLabel(version: string | null | undefined): string {
  if (!version) return EMPTY_VALUE
  if (version === 'fsrs-7') return 'FSRS-7'
  if (version === 'fsrs-6') return 'FSRS-6'
  return version
}

export interface ReviewSettingsFormValues {
  desiredRetention: number
  dailyNewLimit: number
  dailyReviewLimit: number
  dayCutoffHour: number
  againDelayMinutes: number
  maxIntervalDays: number
}

export type ReviewSettingsField = keyof ReviewSettingsFormValues
export type ReviewSettingsErrors = Partial<Record<ReviewSettingsField, string>>

export interface ReviewSettingsValidationResult {
  valid: boolean
  errors: ReviewSettingsErrors
  warnings: string[]
}

export interface ReviewSettingsFieldRule {
  field: ReviewSettingsField
  min: number
  max: number
  integer: boolean
  label: string
  rangeMessage: string
}

export const REVIEW_SETTINGS_DEFAULTS: ReviewSettingsFormValues = {
  desiredRetention: 0.9,
  dailyNewLimit: 20,
  dailyReviewLimit: 200,
  dayCutoffHour: 4,
  againDelayMinutes: 10,
  maxIntervalDays: 36500,
}

export const REVIEW_SETTINGS_FIELD_RULES: Record<ReviewSettingsField, ReviewSettingsFieldRule> = {
  desiredRetention: {
    field: 'desiredRetention',
    min: 0.7,
    max: 0.97,
    integer: false,
    label: '保留率',
    rangeMessage: '保留率必须在 0.70 到 0.97 之间',
  },
  dailyNewLimit: {
    field: 'dailyNewLimit',
    min: 0,
    max: 100000,
    integer: true,
    label: '每日新卡上限',
    rangeMessage: '每日新卡上限必须是 0 到 100000 之间的整数',
  },
  dailyReviewLimit: {
    field: 'dailyReviewLimit',
    min: 0,
    max: 100000,
    integer: true,
    label: '每日复习上限',
    rangeMessage: '每日复习上限必须是 0 到 100000 之间的整数',
  },
  dayCutoffHour: {
    field: 'dayCutoffHour',
    min: 0,
    max: 23,
    integer: true,
    label: '日界线小时',
    rangeMessage: '日界线小时必须是 0 到 23 之间的整数',
  },
  againDelayMinutes: {
    field: 'againDelayMinutes',
    min: 1,
    max: 180,
    integer: true,
    label: 'Again 延迟分钟',
    rangeMessage: 'Again 延迟分钟必须是 1 到 180 之间的整数',
  },
  maxIntervalDays: {
    field: 'maxIntervalDays',
    min: 1,
    max: 36500,
    integer: true,
    label: '最大间隔天数',
    rangeMessage: '最大间隔天数必须是 1 到 36500 之间的整数',
  },
}

export const REVIEW_SETTINGS_FIELD_ORDER: ReviewSettingsField[] = [
  'desiredRetention',
  'dailyNewLimit',
  'dailyReviewLimit',
  'dayCutoffHour',
  'againDelayMinutes',
  'maxIntervalDays',
]

export function createReviewSettingsFormValues(
  settings?: Partial<Pick<ReviewSettingsView,
    | 'desired_retention'
    | 'daily_new_limit'
    | 'daily_review_limit'
    | 'day_cutoff_hour'
    | 'again_delay_minutes'
    | 'max_interval_days'>> | null,
): ReviewSettingsFormValues {
  return {
    desiredRetention: settings?.desired_retention ?? REVIEW_SETTINGS_DEFAULTS.desiredRetention,
    dailyNewLimit: settings?.daily_new_limit ?? REVIEW_SETTINGS_DEFAULTS.dailyNewLimit,
    dailyReviewLimit: settings?.daily_review_limit ?? REVIEW_SETTINGS_DEFAULTS.dailyReviewLimit,
    dayCutoffHour: settings?.day_cutoff_hour ?? REVIEW_SETTINGS_DEFAULTS.dayCutoffHour,
    againDelayMinutes: settings?.again_delay_minutes ?? REVIEW_SETTINGS_DEFAULTS.againDelayMinutes,
    maxIntervalDays: settings?.max_interval_days ?? REVIEW_SETTINGS_DEFAULTS.maxIntervalDays,
  }
}

export function validateReviewSettingsForm(
  values: ReviewSettingsFormValues,
): ReviewSettingsValidationResult {
  const errors: ReviewSettingsErrors = {}
  const warnings: string[] = []

  for (const field of REVIEW_SETTINGS_FIELD_ORDER) {
    const rule = REVIEW_SETTINGS_FIELD_RULES[field]
    const raw = values[field] as unknown
    if (typeof raw !== 'number' || !Number.isFinite(raw)) {
      errors[field] = `${rule.label}必须是有效数字`
      continue
    }
    if (rule.integer && !Number.isInteger(raw)) {
      errors[field] = rule.rangeMessage
      continue
    }
    if (raw < rule.min || raw > rule.max) {
      errors[field] = rule.rangeMessage
    }
  }

  if (!errors.desiredRetention && values.desiredRetention > 0.95) {
    warnings.push('保留率高于 0.95，复习量会显著增加')
  }

  return {
    valid: Object.keys(errors).length === 0,
    errors,
    warnings,
  }
}

export function toUpdateReviewSettingsInput(
  values: ReviewSettingsFormValues,
): UpdateReviewSettingsInput {
  return {
    desiredRetention: values.desiredRetention,
    dailyNewLimit: values.dailyNewLimit,
    dailyReviewLimit: values.dailyReviewLimit,
    dayCutoffHour: values.dayCutoffHour,
    againDelayMinutes: values.againDelayMinutes,
    maxIntervalDays: values.maxIntervalDays,
  }
}

export type ReviewRatingKey = 'again' | 'hard' | 'good' | 'easy'

export interface ReviewRatingConfig {
  rating: ReviewRating
  key: ReviewRatingKey
  label: string
  description: string
  hint: string | null
  shortcut: '1' | '2' | '3' | '4'
  colorClass: string
}

export const REVIEW_RATING_CONFIGS: readonly ReviewRatingConfig[] = [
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
]

export function getReviewRatingConfig(rating: ReviewRating): ReviewRatingConfig {
  return REVIEW_RATING_CONFIGS[rating - 1]
}

export const REVIEW_PHASE_LABELS: Record<ReviewPhase, string> = {
  new: '新卡',
  learning: '学习中',
  relearning: '重学中',
  review: '复习',
}

export const REVIEW_CARD_KIND_LABELS: Record<ReviewCardKind, string> = {
  basic: '问答',
  cloze: '挖空',
}

export const REVIEW_CARD_STATUS_LABELS: Record<ReviewCardStatus, string> = {
  active: '正常',
  orphaned: '已孤儿化',
}

export function getReviewPhaseLabel(phase: ReviewPhase | null | undefined): string {
  if (!phase) return EMPTY_VALUE
  return REVIEW_PHASE_LABELS[phase] ?? EMPTY_VALUE
}

export function getReviewCardKindLabel(kind: ReviewCardKind | null | undefined): string {
  if (!kind) return EMPTY_VALUE
  return REVIEW_CARD_KIND_LABELS[kind] ?? EMPTY_VALUE
}

export function getReviewCardStatusLabel(status: ReviewCardStatus | null | undefined): string {
  if (!status) return EMPTY_VALUE
  return REVIEW_CARD_STATUS_LABELS[status] ?? EMPTY_VALUE
}

function trimDecimal(value: number): string {
  return value.toFixed(1).replace(/\.0$/, '')
}

export function formatReviewInterval(days: number | null | undefined): string {
  if (days === null || days === undefined || !Number.isFinite(days) || days <= 0) {
    return EMPTY_VALUE
  }

  const minutes = days * 1440
  if (minutes < 1) return '不足 1 分钟'
  if (days < 1) {
    const roundedMinutes = Math.max(1, Math.round(minutes))
    if (roundedMinutes < 60) return `${roundedMinutes} 分钟`
    return `${trimDecimal(roundedMinutes / 60)} 小时`
  }
  if (days < 30) {
    return `${trimDecimal(days)} 天`
  }
  if (days < 365) {
    return `${trimDecimal(days / 30)} 个月`
  }
  return `${trimDecimal(days / 365)} 年`
}

function toValidDate(value: Date | string | number): Date | null {
  const date = value instanceof Date ? new Date(value.getTime()) : new Date(value)
  return Number.isNaN(date.getTime()) ? null : date
}

function pad2(value: number): string {
  return String(value).padStart(2, '0')
}

function startOfLocalDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
}

export function formatReviewDueDate(
  value: string | null | undefined,
  reference: Date | string | number = new Date(),
): string {
  if (!value) return EMPTY_VALUE
  const target = toValidDate(value)
  if (!target) return EMPTY_VALUE
  const now = toValidDate(reference) ?? new Date()

  const time = `${pad2(target.getHours())}:${pad2(target.getMinutes())}`
  const dayDiff = Math.round(
    (startOfLocalDay(target) - startOfLocalDay(now)) / 86400000,
  )
  if (dayDiff === 0) return `今天 ${time}`
  if (dayDiff === 1) return `明天 ${time}`
  if (dayDiff === -1) return `昨天 ${time}`
  if (target.getFullYear() === now.getFullYear()) {
    return `${pad2(target.getMonth() + 1)}-${pad2(target.getDate())} ${time}`
  }
  return `${target.getFullYear()}-${pad2(target.getMonth() + 1)}-${pad2(target.getDate())} ${time}`
}

export function formatReviewCountdown(
  target: string | null | undefined,
  now: Date | string | number = new Date(),
): string {
  if (!target) return EMPTY_VALUE
  const targetDate = toValidDate(target)
  const nowDate = toValidDate(now)
  if (!targetDate || !nowDate) return EMPTY_VALUE

  const diffMs = targetDate.getTime() - nowDate.getTime()
  if (diffMs <= 0) return '已到期'

  const totalSeconds = Math.ceil(diffMs / 1000)
  if (totalSeconds < 60) return `${totalSeconds} 秒`

  const totalMinutes = Math.floor(diffMs / 60000)
  if (totalMinutes < 60) return `${Math.max(1, totalMinutes)} 分钟`

  const totalHours = Math.floor(diffMs / 3600000)
  if (totalHours < 24) {
    const minutes = Math.floor((diffMs % 3600000) / 60000)
    return minutes > 0 ? `${totalHours} 小时 ${minutes} 分钟` : `${totalHours} 小时`
  }

  const days = Math.floor(diffMs / 86400000)
  const hours = Math.floor((diffMs % 86400000) / 3600000)
  return hours > 0 ? `${days} 天 ${hours} 小时` : `${days} 天`
}

export function formatReviewNextReset(
  nextResetAt: string | null | undefined,
  now: Date | string | number = new Date(),
): string {
  const dueLabel = formatReviewDueDate(nextResetAt, now)
  if (dueLabel === EMPTY_VALUE) return `下次重置：${EMPTY_VALUE}`
  const countdown = formatReviewCountdown(nextResetAt, now)
  if (countdown === EMPTY_VALUE || countdown === '已到期') {
    return `下次重置：${dueLabel}`
  }
  return `下次重置：${dueLabel}（${countdown}后）`
}

export const DRAFT_PREVIEW_DEBOUNCE_MS = 500

export function shouldPreviewDraftContent(
  content: string,
  lastPreviewedContent: string | null,
): boolean {
  const next = content.trim()
  if (!next) return false
  const last = lastPreviewedContent?.trim() ?? ''
  return next !== last
}

export type ReviewSummaryBadgeTone = 'default' | 'accent' | 'warning' | 'danger'

export interface ReviewSummaryBadge {
  key: string
  label: string
  value: number
  tone: ReviewSummaryBadgeTone
}

export function buildNoteReviewSummaryBadges(
  summary: Pick<
    NoteReviewSummary,
    | 'active_count'
    | 'basic_count'
    | 'cloze_count'
    | 'due_count'
    | 'new_count'
    | 'orphaned_count'
    | 'diagnostics'
  >,
): ReviewSummaryBadge[] {
  return [
    { key: 'active', label: '活跃', value: summary.active_count, tone: 'accent' },
    { key: 'basic', label: '问答', value: summary.basic_count, tone: 'default' },
    { key: 'cloze', label: '挖空', value: summary.cloze_count, tone: 'default' },
    { key: 'due', label: '到期', value: summary.due_count, tone: 'accent' },
    { key: 'new', label: '新卡', value: summary.new_count, tone: 'default' },
    { key: 'orphaned', label: '孤儿', value: summary.orphaned_count, tone: 'warning' },
    {
      key: 'diagnostics',
      label: '诊断',
      value: summary.diagnostics.length,
      tone: summary.diagnostics.length > 0 ? 'warning' : 'default',
    },
  ]
}

export function buildDraftPreviewBadges(counts: PreviewNoteCardsCounts): ReviewSummaryBadge[] {
  return [
    { key: 'total', label: '共', value: counts.total, tone: 'accent' },
    { key: 'basic', label: '问答', value: counts.basic, tone: 'default' },
    { key: 'cloze', label: '挖空', value: counts.cloze, tone: 'default' },
  ]
}

export function formatReviewDiagnostic(
  diagnostic: Pick<CardDiagnostic, 'line' | 'message'>,
): string {
  return `第 ${diagnostic.line} 行：${diagnostic.message}`
}

export function formatReviewCardCountBadge(count: number): string {
  const safe = Number.isFinite(count) ? Math.max(0, Math.floor(count)) : 0
  return `${safe} 张卡`
}

export type ReviewCardTemplateKind = 'basic' | 'cloze'

export const REVIEW_CARD_TEMPLATES: Record<ReviewCardTemplateKind, string> = {
  basic: '问题 :: 答案 #card',
  cloze: '{{c1::答案}} #card/cloze',
}

export const DEFAULT_SELECTION_CARD_FRONT = '问题'

export interface InsertReviewCardTemplateResult {
  content: string
  selectionStart: number
  selectionEnd: number
}

export interface SelectionCardPlanInput {
  kind: ReviewCardTemplateKind
  content: string
  selectionStart: number
  selectionEnd: number
  /** 工作区将答案原样交给解析器，并在确认前核对实际回读的背面。 */
  preserveAnswer?: boolean
  /** 问答卡正面问题；缺省使用占位问题 */
  front?: string
}

export interface SelectionCardPlan {
  kind: ReviewCardTemplateKind
  baseContent: string
  content: string
  cardParagraph: string
  selectedText: string
  front: string
  insertAt: number
  selectionStart: number
  selectionEnd: number
}

interface ContentLine {
  start: number
  end: number
  text: string
}

function detectLineBreak(content: string): string {
  return content.includes('\r\n') ? '\r\n' : '\n'
}

function clampSelectionRange(
  content: string,
  selectionStart: number,
  selectionEnd: number,
): { start: number; end: number } {
  const length = content.length
  const start = Number.isFinite(selectionStart)
    ? Math.min(Math.max(Math.floor(selectionStart), 0), length)
    : length
  const end = Number.isFinite(selectionEnd)
    ? Math.min(Math.max(Math.floor(selectionEnd), start), length)
    : start
  return { start, end }
}

function escapeCardTagTokens(text: string): string {
  return text.replace(/(^|\s)#card/g, '$1\\#card')
}

function escapeClozeBraces(text: string): string {
  return mapOutsideMath(text, plain => plain.replace(/\{\{/g, '\\{\\{').replace(/\}\}/g, '\\}\\}'))
}

function collapseSelectionLines(raw: string): string {
  return raw
    .replace(/\r\n|\r|\n/g, '\n')
    .trim()
    .replace(/[ \t]*\n+[ \t]*/g, ' ')
}

function sanitizeBasicFront(raw: string | undefined): string {
  return escapeCardTagTokens(
    (raw ?? '')
      .replace(/\r\n|\r|\n/g, ' ')
      .trim()
      .replace(/::/g, '：：'),
  )
}

function sanitizeBasicAnswer(raw: string): string {
  return escapeCardTagTokens(collapseSelectionLines(raw))
}

function sanitizeClozeSnippet(raw: string): string {
  return escapeClozeBraces(escapeCardTagTokens(collapseSelectionLines(raw)))
}

function splitContentLines(content: string): ContentLine[] {
  const lines: ContentLine[] = []
  let cursor = 0

  while (cursor <= content.length) {
    const newlineIndex = content.indexOf('\n', cursor)
    const rawEnd = newlineIndex === -1 ? content.length : newlineIndex
    const end =
      rawEnd > cursor && content[rawEnd - 1] === '\r' ? rawEnd - 1 : rawEnd
    lines.push({ start: cursor, end, text: content.slice(cursor, end) })
    if (newlineIndex === -1) break
    cursor = newlineIndex + 1
  }

  if (lines.length === 0) {
    lines.push({ start: 0, end: 0, text: '' })
  }
  return lines
}

function computeFenceEnds(lines: ContentLine[]): number[] {
  const ends = new Array<number>(lines.length).fill(-1)
  let open: { char: string; length: number; start: number } | null = null

  for (let index = 0; index < lines.length; index += 1) {
    const match = lines[index].text.trimStart().match(/^(`{3,}|~{3,})/)
    if (!open) {
      if (match) {
        open = { char: match[1][0], length: match[1].length, start: index }
      }
      continue
    }
    if (match && match[1][0] === open.char && match[1].length >= open.length) {
      for (let cursor = open.start; cursor <= index; cursor += 1) {
        ends[cursor] = index
      }
      open = null
    }
  }

  if (open) {
    for (let cursor = open.start; cursor < lines.length; cursor += 1) {
      ends[cursor] = lines.length - 1
    }
  }
  return ends
}

function findLineIndexForOffset(lines: ContentLine[], offset: number): number {
  let target = 0
  for (let index = 0; index < lines.length; index += 1) {
    if (lines[index].start <= offset) {
      target = index
    } else {
      break
    }
  }
  return target
}

function isPlainParagraphLine(line: ContentLine, inFence: boolean): boolean {
  if (inFence) return false
  const trimmed = line.text.trim()
  if (!trimmed) return false
  if (/^(?: {4}|\t)/.test(line.text)) return false
  if (/^#{1,6}(?:\s|$)/.test(trimmed)) return false
  if (/^(?:>|[-*+]\s|\d+[.)]\s|\||`{3,}|~{3,})/.test(trimmed)) return false
  if (/^([-*_])(?:\s*\1){2,}\s*$/.test(trimmed)) return false
  return true
}

function findPlainParagraph(
  lines: ContentLine[],
  fenceEnds: number[],
  startLine: number,
  endLine: number,
): { startLine: number; endLine: number } | null {
  for (let index = startLine; index <= endLine; index += 1) {
    if (!isPlainParagraphLine(lines[index], fenceEnds[index] >= 0)) return null
  }

  let first = startLine
  while (
    first > 0 &&
    isPlainParagraphLine(lines[first - 1], fenceEnds[first - 1] >= 0)
  ) {
    first -= 1
  }

  let last = endLine
  while (
    last + 1 < lines.length &&
    isPlainParagraphLine(lines[last + 1], fenceEnds[last + 1] >= 0)
  ) {
    last += 1
  }

  return { startLine: first, endLine: last }
}

function findBlockInsertionOffset(
  lines: ContentLine[],
  fenceEnds: number[],
  selectionEnd: number,
): number {
  const probe = selectionEnd > 0 ? selectionEnd - 1 : 0
  const lineIndex = findLineIndexForOffset(lines, probe)
  let endLine = lineIndex

  if (fenceEnds[lineIndex] >= 0) {
    endLine = fenceEnds[lineIndex]
  } else if (lines[lineIndex].text.trim() !== '') {
    while (endLine + 1 < lines.length) {
      const next = endLine + 1
      if (fenceEnds[next] >= 0) {
        endLine = fenceEnds[next]
        continue
      }
      if (lines[next].text.trim() === '') break
      endLine = next
    }
  }

  return lines[endLine].end
}

function insertParagraphAt(
  content: string,
  offset: number,
  paragraph: string,
  newline: string,
): string {
  const before = content.slice(0, offset)
  const after = content.slice(offset)

  const endsWithBlankLine = /(?:\r?\n){2}$/.test(before)
  const endsWithLineBreak = /\r?\n$/.test(before)
  const prefix =
    before === '' || endsWithBlankLine
      ? ''
      : endsWithLineBreak
        ? newline
        : newline + newline

  const startsWithBlankLine = /^(?:\r?\n){2}/.test(after)
  const startsWithLineBreak = /^\r?\n/.test(after)
  const suffix =
    after === '' || startsWithBlankLine
      ? ''
      : startsWithLineBreak
        ? newline
        : newline + newline

  return before + prefix + paragraph + suffix + after
}

/**
 * 根据当前选区生成制卡候选：
 * - 问答卡：保留原文，把选区作为答案，在所在块后插入新卡段落；
 * - 挖空卡：保留原文，在所在普通段落的副本中标记挖空，并插在原段落之后。
 */
export function buildSelectionCardPlan(
  input: SelectionCardPlanInput,
): SelectionCardPlan {
  const { content, kind } = input
  const { start, end } = clampSelectionRange(
    content,
    input.selectionStart,
    input.selectionEnd,
  )
  const newline = detectLineBreak(content)
  const selectedText = content.slice(start, end)
  const lines = splitContentLines(content)
  const fenceEnds = computeFenceEnds(lines)
  const insertAt = findBlockInsertionOffset(lines, fenceEnds, end)

  let front = ''
  let cardParagraph = ''

  if (kind === 'basic') {
    front = sanitizeBasicFront(input.front ?? DEFAULT_SELECTION_CARD_FRONT)
    const answer = input.preserveAnswer ? selectedText : sanitizeBasicAnswer(selectedText)
    cardParagraph = `${front} :: ${answer} #card`
  } else {
    const startLine = findLineIndexForOffset(
      lines,
      Math.min(start, Math.max(content.length - 1, 0)),
    )
    const endProbe = end > start ? end - 1 : start
    const endLine = findLineIndexForOffset(
      lines,
      Math.min(endProbe, Math.max(content.length - 1, 0)),
    )
    const paragraph = findPlainParagraph(lines, fenceEnds, startLine, endLine)
    let marked = ''

    if (paragraph) {
      const rawStart = lines[paragraph.startLine].start
      const rawEnd = lines[paragraph.endLine].end
      const rawCopy = content.slice(rawStart, rawEnd)
      const stripped = rawCopy.replace(/\s*#card(?:\/[^\s]+)?\s*$/, '')
      const relStart = Math.min(
        Math.max(start - rawStart, 0),
        stripped.length,
      )
      const relEnd = Math.min(
        Math.max(end - rawStart, relStart),
        stripped.length,
      )
      const contextUnsafe =
        escapeClozeBraces(stripped) !== stripped || /(^|\s)#card/.test(stripped)

      if (!contextUnsafe) {
        const selectedForMarker = escapeClozeBraces(
          escapeCardTagTokens(stripped.slice(relStart, relEnd)),
        )
        marked =
          stripped.slice(0, relStart) +
          `{{c1::${selectedForMarker}}}` +
          stripped.slice(relEnd)
      }
    }

    if (!marked) {
      marked = `{{c1::${sanitizeClozeSnippet(selectedText)}}}`
    }
    cardParagraph = `${marked} #card/cloze`
  }

  cardParagraph = cardParagraph.replace(/\r\n|\r|\n/g, newline)
  const nextContent = insertParagraphAt(
    content,
    insertAt,
    cardParagraph,
    newline,
  )

  return {
    kind,
    baseContent: content,
    content: nextContent,
    cardParagraph,
    selectedText,
    front,
    insertAt,
    selectionStart: start,
    selectionEnd: end,
  }
}

/** 仅当预览生成时依据的正文仍是当前正文时才允许应用 */
export function canApplySelectionCardPlan(
  plan: Pick<SelectionCardPlan, 'baseContent'>,
  currentContent: string,
): boolean {
  return plan.baseContent === currentContent
}

/** 预览至少生成一张卡片且没有错误级诊断时才允许确认 */
export function isSelectionCardPreviewConfirmable(
  cardCount: number,
  diagnostics: Pick<CardDiagnostic, 'severity'>[],
): boolean {
  return (
    Number.isFinite(cardCount) &&
    cardCount > 0 &&
    !diagnostics.some((diagnostic) => diagnostic.severity === 'error')
  )
}

export function insertReviewCardTemplate(
  content: string,
  selectionStart: number,
  selectionEnd: number,
  kind: ReviewCardTemplateKind,
): InsertReviewCardTemplateResult {
  const { start, end } = clampSelectionRange(
    content,
    selectionStart,
    selectionEnd,
  )

  if (end > start) {
    const plan = buildSelectionCardPlan({
      kind,
      content,
      selectionStart: start,
      selectionEnd: end,
    })
    return {
      content: plan.content,
      selectionStart: plan.selectionStart,
      selectionEnd: plan.selectionEnd,
    }
  }

  const before = content.slice(0, start)
  const after = content.slice(end)
  const template = REVIEW_CARD_TEMPLATES[kind]
  const newline = detectLineBreak(content)

  const endsWithBlankLine = /(?:\r?\n){2}$/.test(before)
  const endsWithLineBreak = /\r?\n$/.test(before)
  const prefix =
    before === '' || endsWithBlankLine
      ? ''
      : endsWithLineBreak
        ? newline
        : newline + newline

  const startsWithBlankLine = /^(?:\r?\n){2}/.test(after)
  const startsWithLineBreak = /^\r?\n/.test(after)
  const suffix =
    after === '' || startsWithBlankLine
      ? ''
      : startsWithLineBreak
        ? newline
        : newline + newline

  const inserted = prefix + template + suffix
  const caret = before.length + prefix.length + template.length

  return {
    content: before + inserted + after,
    selectionStart: caret,
    selectionEnd: caret,
  }
}

export interface TodayLimitMessages {
  newLimitReached: boolean
  reviewLimitReached: boolean
  newLimitMessage: string | null
  reviewLimitMessage: string | null
}

function formatLimitResetSuffix(
  nextResetAt: string | null | undefined,
  reference: Date | string | number = new Date(),
): string {
  const resetText = formatReviewNextReset(nextResetAt, reference)
  if (resetText === `下次重置：${EMPTY_VALUE}`) return ''
  return `；${resetText}`
}

export function getTodayLimitMessages(
  today: TodayReviewCounts,
  reference: Date | string | number = new Date(),
): TodayLimitMessages {
  const newLimitReached = today.new_available <= 0 && (today.new_limit <= 0 || today.new_remaining <= 0)
  const reviewLimitReached = today.due_review > 0 && (today.review_limit <= 0 || today.review_remaining <= 0)
  const resetSuffix = formatLimitResetSuffix(today.next_reset_at, reference)
  return {
    newLimitReached,
    reviewLimitReached,
    newLimitMessage: newLimitReached
      ? today.new_limit <= 0
        ? `今日新卡已暂停（上限为 0 张）${resetSuffix}`
        : `今日新卡已达上限（${today.new_limit} 张）${resetSuffix}`
      : null,
    reviewLimitMessage: reviewLimitReached
      ? today.review_limit <= 0
        ? `今日复习已暂停（上限为 0 张）${resetSuffix}`
        : `今日复习已达上限（${today.review_limit} 张）${resetSuffix}`
      : null,
  }
}

/** 队列为空且 next_due_at 到达时是否需要自动刷新；同一到期时刻只自动触发一次 */
export function shouldAutoRefreshForNextDue(
  nextDueAt: string | null | undefined,
  now: Date | string | number = new Date(),
  lastAttemptedKey: string | null = null,
): boolean {
  if (!nextDueAt || nextDueAt === lastAttemptedKey) return false
  const target = toValidDate(nextDueAt)
  const current = toValidDate(now)
  if (!target || !current) return false
  return target.getTime() <= current.getTime()
}

export type EmptyQueueReason =
  | 'no_cards'
  | 'new_limit'
  | 'review_limit'
  | 'limits_reached'
  | 'waiting_next_due'
  | 'no_due_cards'

export interface EmptyQueueReasonResult {
  reason: EmptyQueueReason
  message: string
  hint: string | null
}

export interface ResolveEmptyQueueReasonInput {
  today: TodayReviewCounts
  totals?: ReviewTotals | null
  next_due_at?: string | null
  queueLength?: number
  now?: Date | string | number
}

export function resolveEmptyQueueReason(
  input: ResolveEmptyQueueReasonInput,
): EmptyQueueReasonResult | null {
  if ((input.queueLength ?? 0) > 0) return null

  const { today, totals, next_due_at } = input
  const reference = input.now ?? new Date()

  if (totals && totals.active_cards <= 0) {
    return {
      reason: 'no_cards',
      message: '暂无卡片，去笔记中添加 #card',
      hint: null,
    }
  }

  const hasNewCards = totals ? totals.new_cards > 0 : true
  const limitMessages = getTodayLimitMessages(today, reference)
  const newLimitReached = hasNewCards && limitMessages.newLimitReached
  const reviewLimitReached = limitMessages.reviewLimitReached

  if (newLimitReached || reviewLimitReached) {
    const messages: string[] = []
    if (newLimitReached && limitMessages.newLimitMessage) {
      messages.push(limitMessages.newLimitMessage)
    }
    if (reviewLimitReached && limitMessages.reviewLimitMessage) {
      messages.push(limitMessages.reviewLimitMessage)
    }
    const reason: EmptyQueueReason = newLimitReached && reviewLimitReached
      ? 'limits_reached'
      : newLimitReached
        ? 'new_limit'
        : 'review_limit'
    return {
      reason,
      message: messages.join('\n'),
      hint: null,
    }
  }

  if (next_due_at) {
    const dueLabel = formatReviewDueDate(next_due_at, reference)
    const countdown = formatReviewCountdown(next_due_at, reference)
    return {
      reason: 'waiting_next_due',
      message: `暂无到期卡片，下次复习：${dueLabel}`,
      hint: countdown !== EMPTY_VALUE && countdown !== '已到期'
        ? `有卡片将在 ${countdown}后再次出现`
        : null,
    }
  }

  const hadActiveCards = (totals?.active_cards ?? 0) > 0
  return {
    reason: 'no_due_cards',
    message: '暂无到期卡片',
    hint: hadActiveCards ? '今日到期卡片已全部完成，可稍后重新检查。' : null,
  }
}

export interface TodayReviewAvailability {
  dueLearning: number
  dueReview: number
  dueCount: number
  reviewableReview: number
  newAvailable: number
  learnableCount: number
}

function normalizeReviewCount(value: number): number {
  return Number.isFinite(value) ? Math.max(0, Math.floor(value)) : 0
}

/** 与后端队列口径一致：已到期为原始到期数，现在可学受每日限额与新卡额度约束 */
export function summarizeTodayReviewAvailability(
  today: TodayReviewCounts,
): TodayReviewAvailability {
  const dueLearning = normalizeReviewCount(today.due_learning)
  const dueReview = normalizeReviewCount(today.due_review)
  const reviewRemaining = normalizeReviewCount(today.review_remaining)
  const reviewableReview = Math.min(dueReview, reviewRemaining)
  const newAvailable = normalizeReviewCount(today.new_available)
  return {
    dueLearning,
    dueReview,
    dueCount: dueLearning + dueReview,
    reviewableReview,
    newAvailable,
    learnableCount: dueLearning + reviewableReview + newAvailable,
  }
}

export interface ReviewQueueBatchSummary {
  batchCount: number
  totalLearnable: number
  truncated: boolean
}

export function summarizeReviewQueueBatch(
  queueLength: number,
  counts: ReviewQueueCounts,
): ReviewQueueBatchSummary {
  const batchCount = normalizeReviewCount(queueLength)
  const totalLearnable =
    normalizeReviewCount(counts.due_learning) +
    normalizeReviewCount(counts.due_review) +
    normalizeReviewCount(counts.new_available)
  return {
    batchCount,
    totalLearnable,
    truncated: totalLearnable > batchCount,
  }
}

export type HomeReviewState =
  | 'no_cards'
  | 'due'
  | 'new_only'
  | 'limit_reached'
  | 'waiting_next_due'
  | 'no_due'

export interface HomeReviewSummary extends TodayReviewAvailability {
  state: HomeReviewState
  headline: string
  hint: string | null
  actionLabel: string
  actionTo: '/review' | '/notes'
  resetLabel: string | null
  nextDueAt: string | null
  nextResetAt: string | null
}

export interface ResolveHomeReviewSummaryInput {
  today: TodayReviewCounts
  totals?: ReviewTotals | null
  next_due_at?: string | null
  now?: Date | string | number
}

function formatResetLabel(
  nextResetAt: string | null | undefined,
  reference: Date | string | number,
): string | null {
  const label = formatReviewNextReset(nextResetAt, reference)
  return label === `下次重置：${EMPTY_VALUE}` ? null : label
}

export function resolveHomeReviewSummary(
  input: ResolveHomeReviewSummaryInput,
): HomeReviewSummary {
  const reference = input.now ?? new Date()
  const availability = summarizeTodayReviewAvailability(input.today)
  const nextDueAt = input.next_due_at ?? null
  const nextResetAt = input.today.next_reset_at ?? null
  const resetLabel = formatResetLabel(nextResetAt, reference)
  const base = {
    ...availability,
    resetLabel,
    nextDueAt,
    nextResetAt,
  }

  if (input.totals && normalizeReviewCount(input.totals.active_cards) <= 0) {
    return {
      ...base,
      state: 'no_cards',
      headline: '从笔记中创建第一张复习卡',
      hint: null,
      actionLabel: '去制卡',
      actionTo: '/notes',
    }
  }

  const dueAvailable = availability.dueLearning + availability.reviewableReview
  if (dueAvailable > 0) {
    const headline =
      availability.dueLearning === 0 &&
      availability.dueReview > availability.reviewableReview &&
      availability.newAvailable === 0
        ? `${availability.dueCount} 张到期，今天还可复习 ${availability.reviewableReview} 张`
        : availability.dueLearning === 0 &&
            availability.dueReview > 0 &&
            availability.newAvailable === 0
          ? `${availability.dueCount} 张到期`
          : `${availability.dueCount} 张到期，现在可学 ${availability.learnableCount} 张`
    return {
      ...base,
      state: 'due',
      headline,
      hint: null,
      actionLabel: '开始复习',
      actionTo: '/review',
    }
  }

  const limitMessages = getTodayLimitMessages(input.today, reference)
  if (availability.newAvailable > 0) {
    return {
      ...base,
      state: 'new_only',
      headline: `今天还可学习 ${availability.newAvailable} 张新卡`,
      hint:
        limitMessages.reviewLimitReached && resetLabel
          ? `今日复习额度已用完；${resetLabel}`
          : null,
      actionLabel: '学习新卡',
      actionTo: '/review',
    }
  }

  const hasNewCards = input.totals
    ? normalizeReviewCount(input.totals.new_cards) > 0
    : true
  const newLimitReached = hasNewCards && limitMessages.newLimitReached
  if (limitMessages.reviewLimitReached || newLimitReached) {
    const headline =
      limitMessages.reviewLimitReached && newLimitReached
        ? '今日复习和新卡额度已用完'
        : limitMessages.reviewLimitReached
          ? '今日复习额度已用完'
          : '今日新卡额度已用完'
    return {
      ...base,
      state: 'limit_reached',
      headline,
      hint: resetLabel,
      actionLabel: '查看计划',
      actionTo: '/review',
    }
  }

  if (nextDueAt) {
    const countdown = formatReviewCountdown(nextDueAt, reference)
    const dueDate = formatReviewDueDate(nextDueAt, reference)
    const headline =
      countdown !== EMPTY_VALUE && countdown !== '已到期'
        ? `下一张卡将在 ${countdown}后到期`
        : '有卡片已到复习时间'
    return {
      ...base,
      state: 'waiting_next_due',
      headline,
      hint: dueDate !== EMPTY_VALUE ? `下次到期：${dueDate}` : null,
      actionLabel: '查看计划',
      actionTo: '/review',
    }
  }

  return {
    ...base,
    state: 'no_due',
    headline: '暂无到期任务',
    hint: '今日到期卡片已全部完成，可稍后重新查看。',
    actionLabel: '查看计划',
    actionTo: '/review',
  }
}

export function buildNoteDeleteReviewWarning(
  summary: Pick<NoteReviewSummary, 'active_count' | 'orphaned_count'> | null | undefined,
): string | null {
  if (!summary) return null
  const total = (summary.active_count ?? 0) + (summary.orphaned_count ?? 0)
  if (total <= 0) return null
  return `该笔记的 ${total} 张复习卡及学习进度会随笔记保留，恢复后可继续复习。`
}

function normalizeReviewCardCount(count: number | null | undefined): number {
  if (typeof count !== 'number' || !Number.isFinite(count)) return 0
  return Math.max(0, Math.floor(count))
}

export function buildCourseDeleteReviewWarning(
  cardCount: number | null | undefined,
): string | null {
  const total = normalizeReviewCardCount(cardCount)
  if (total <= 0) return null
  return `该课程下的 ${total} 张复习卡及学习进度会随快照保留，恢复后可继续复习。`
}

export function buildKnowledgePointDeleteReviewWarning(
  cardCount: number | null | undefined,
): string | null {
  const total = normalizeReviewCardCount(cardCount)
  if (total <= 0) return null
  return `该知识点及其子知识点下的 ${total} 张复习卡及学习进度会随快照保留，恢复后可继续复习。`
}

export function appendReviewDeleteWarning(
  baseDescription: string,
  warning: string | null | undefined,
): string {
  if (!warning) return baseDescription
  return baseDescription ? `${baseDescription}\n${warning}` : warning
}

export function buildDeleteNoteConfirmDescription(
  baseDescription: string,
  summary: Pick<NoteReviewSummary, 'active_count' | 'orphaned_count'> | null | undefined,
): string {
  return appendReviewDeleteWarning(baseDescription, buildNoteDeleteReviewWarning(summary))
}

export function buildCourseDeleteConfirmDescription(
  baseDescription: string,
  cardCount: number | null | undefined,
): string {
  return appendReviewDeleteWarning(baseDescription, buildCourseDeleteReviewWarning(cardCount))
}

export function buildKnowledgePointDeleteConfirmDescription(
  baseDescription: string,
  cardCount: number | null | undefined,
): string {
  return appendReviewDeleteWarning(
    baseDescription,
    buildKnowledgePointDeleteReviewWarning(cardCount),
  )
}

export interface ReviewCardBrowserFilterValues {
  status: ReviewCardStatus | ''
  phase: ReviewPhase | ''
  courseId: string
  keyword: string
}

export interface ReviewCardBrowserPageOptions {
  limit?: number | null
  offset?: number | null
}

export function buildListReviewCardsInput(
  filters: ReviewCardBrowserFilterValues,
  page: ReviewCardBrowserPageOptions = {},
): ListReviewCardsInput {
  const courseId = filters.courseId.trim()
  const keyword = filters.keyword.trim()
  return {
    status: filters.status || null,
    phase: filters.phase || null,
    courseId: courseId || null,
    keyword: keyword || null,
    limit: page.limit ?? null,
    offset: page.offset ?? null,
  }
}

export type ReviewErrorAction = 'none' | 'retry' | 'refresh_queue' | 'open_settings'

export interface ReviewErrorDisplay {
  code: string | null
  message: string
  action: ReviewErrorAction
  retryable: boolean
  removeCurrentCard: boolean
}

interface ReviewErrorMapping {
  message: string
  action: ReviewErrorAction
  retryable: boolean
  removeCurrentCard?: boolean
}

export const REVIEW_ERROR_DISPLAY_MAP: Record<string, ReviewErrorMapping> = {
  REVIEW_NOTE_NOT_FOUND: {
    message: '笔记不存在或已被删除',
    action: 'refresh_queue',
    retryable: false,
  },
  REVIEW_CARD_NOT_FOUND: {
    message: '卡片已在笔记中变更或删除',
    action: 'refresh_queue',
    retryable: false,
    removeCurrentCard: true,
  },
  REVIEW_CARD_ORPHANED: {
    message: '卡片已在笔记中变更或删除',
    action: 'refresh_queue',
    retryable: false,
    removeCurrentCard: true,
  },
  REVIEW_INVALID_RATING: {
    message: '评分值无效，请重新评分',
    action: 'none',
    retryable: false,
  },
  REVIEW_REQUEST_INVALID: {
    message: '提交参数无效，请刷新后重试',
    action: 'refresh_queue',
    retryable: false,
  },
  REVIEW_REQUEST_CONFLICT: {
    message: '该评分请求与已有记录冲突，请刷新后重试',
    action: 'refresh_queue',
    retryable: false,
  },
  REVIEW_VALIDATION_FAILED: {
    message: '请求参数校验失败',
    action: 'none',
    retryable: false,
  },
  REVIEW_SETTINGS_INVALID: {
    message: '复习设置不合法，请检查后重试',
    action: 'open_settings',
    retryable: false,
  },
  REVIEW_MODEL_MISMATCH: {
    message: '复习模型版本不匹配，请刷新后重试',
    action: 'refresh_queue',
    retryable: false,
  },
  REVIEW_UNDO_NOT_ALLOWED: {
    message: '仅可撤销 5 分钟内最近一次评分',
    action: 'none',
    retryable: false,
  },
}

export function getReviewErrorDisplay(
  code: string | null | undefined,
  fallbackMessage?: string | null,
): ReviewErrorDisplay {
  const normalizedCode = code?.trim() || null
  if (normalizedCode && REVIEW_ERROR_DISPLAY_MAP[normalizedCode]) {
    const mapping = REVIEW_ERROR_DISPLAY_MAP[normalizedCode]
    return {
      code: normalizedCode,
      message: mapping.message,
      action: mapping.action,
      retryable: mapping.retryable,
      removeCurrentCard: mapping.removeCurrentCard ?? false,
    }
  }

  const fallback = fallbackMessage?.trim()
  return {
    code: normalizedCode,
    message: fallback || '操作失败，请稍后重试',
    action: 'retry',
    retryable: true,
    removeCurrentCard: false,
  }
}
