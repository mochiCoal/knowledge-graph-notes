/**
 * 间隔重复复习领域类型
 *
 * - 命令返回字段保持后端 serde 默认的 snake_case；
 * - 命令入参保持 camelCase，与 Rust `rename_all = "camelCase"` 对应；
 * - 可选 / 可空字段使用 `?`（同时兼容字段缺失与 `null`）。
 */

export type ReviewCardKind = 'basic' | 'cloze'
export type ReviewCardStatus = 'active' | 'orphaned'
export type ReviewPhase = 'new' | 'learning' | 'relearning' | 'review'
export type ReviewRating = 1 | 2 | 3 | 4

/** 解析诊断（永不阻止笔记保存） */
export interface CardDiagnostic {
  code: string
  message: string
  line: number
  column: number
  severity: string
}

/** `preview_note_cards` 入参 */
export interface PreviewNoteCardsInput {
  content: string
  noteId?: string | null
}

export interface PreviewNoteCard {
  kind: ReviewCardKind
  cloze_index: number
  block_index: number
  heading_path: string
  front_md: string
  back_md: string
  line: number
}

export interface PreviewNoteCardsCounts {
  basic: number
  cloze: number
  total: number
}

export interface PreviewNoteCardsResult {
  cards: PreviewNoteCard[]
  diagnostics: CardDiagnostic[]
  counts: PreviewNoteCardsCounts
}

/** `get_note_review_summary` 返回 */
export interface NoteReviewSummary {
  note_id: string
  active_count: number
  basic_count: number
  cloze_count: number
  orphaned_count: number
  due_count: number
  new_count: number
  diagnostics: CardDiagnostic[]
}

/** 当日计数 */
export interface TodayReviewCounts {
  day_key: string
  new_done: number
  new_limit: number
  new_remaining: number
  new_available: number
  due_learning: number
  due_review: number
  review_done: number
  review_limit: number
  review_remaining: number
  next_reset_at: string
}

export interface ReviewTotals {
  active_cards: number
  new_cards: number
  orphaned_cards: number
}

/** `get_review_overview` 返回 */
export interface ReviewOverview {
  today: TodayReviewCounts
  totals: ReviewTotals
  next_due_at?: string | null
  streak_days: number
}

export interface ReviewQueueItem {
  card_id: string
  note_id: string
  knowledge_point_id: string
  course_id: string
  note_title: string
  knowledge_point_title: string
  course_name: string
  kind: ReviewCardKind
  cloze_index: number
  front_md: string
  heading_path: string
  phase: ReviewPhase
  due_at?: string | null
  is_new: boolean
}

export interface ReviewQueueCounts {
  due_learning: number
  due_review: number
  new_available: number
}

export interface ReviewQueueScope {
  knowledge_point_id: string
  include_descendants: boolean
}

export interface ReviewQueueResult {
  items: ReviewQueueItem[]
  counts: ReviewQueueCounts
  next_due_at?: string | null
  scope?: ReviewQueueScope | null
}

export interface GetReviewQueueInput {
  limit?: number | null
  knowledgePointId?: string | null
  includeDescendants?: boolean | null
}

/** `preview_review` 入参 */
export interface PreviewReviewInput {
  cardId: string
}

export interface PreviewRating {
  rating: ReviewRating
  label: string
  interval_days: number
  interval_label: string
  due_at: string
}

export interface PreviewReviewResult {
  card_id: string
  note_id: string
  phase: ReviewPhase
  front_md: string
  back_md: string
  ratings: PreviewRating[]
}

/** `submit_review` 入参 */
export interface SubmitReviewInput {
  cardId: string
  rating: ReviewRating
  requestId: string
  sessionId?: string | null
  durationMs?: number | null
}

export interface SubmitReviewResult {
  card_id: string
  phase: ReviewPhase
  due_at: string
  interval_days: number
  already_applied: boolean
  today: TodayReviewCounts
}

/** `get_review_settings` / `update_review_settings` 返回 */
export interface ReviewSettingsView {
  desired_retention: number
  daily_new_limit: number
  daily_review_limit: number
  day_cutoff_hour: number
  again_delay_minutes: number
  max_interval_days: number
  model_version: string
  uses_default_parameters: boolean
  parameters_hash: string
  updated_at: string
}

/** `update_review_settings` 入参：全部 6 个可编辑字段必填 */
export interface UpdateReviewSettingsInput {
  desiredRetention: number
  dailyNewLimit: number
  dailyReviewLimit: number
  dayCutoffHour: number
  againDelayMinutes: number
  maxIntervalDays: number
}

/** `resync_review_cards` 返回 */
export interface ResyncReviewCardsResult {
  note_id?: string | null
  notes_scanned: number
  cards_created: number
  cards_updated: number
  cards_orphaned: number
  cards_restored: number
  orphans_purged: number
}

/** `list_review_cards` 入参 */
export interface ListReviewCardsInput {
  status?: ReviewCardStatus | null
  phase?: ReviewPhase | null
  courseId?: string | null
  knowledgePointId?: string | null
  noteId?: string | null
  keyword?: string | null
  limit?: number | null
  offset?: number | null
}

export interface ReviewCardListItem {
  card_id: string
  note_id: string
  knowledge_point_id: string
  course_id: string
  note_title: string
  knowledge_point_title: string
  course_name: string
  kind: ReviewCardKind
  cloze_index: number
  front_md: string
  back_md: string
  heading_path: string
  block_index: number
  status: ReviewCardStatus
  orphaned_at?: string | null
  phase: ReviewPhase
  due_at?: string | null
  interval_days: number
  reps: number
  lapses: number
  last_reviewed_at?: string | null
}

export interface ListReviewCardsResult {
  total: number
  items: ReviewCardListItem[]
}

/** `purge_orphaned_review_cards` 返回 */
export interface PurgeOrphanedReviewCardsResult {
  purged_cards: number
}

/** `undo_last_review` 返回 */
export interface UndoLastReviewResult {
  card_id: string
  phase: ReviewPhase
  due_at?: string | null
  today: TodayReviewCounts
}

export interface ReviewDailyStat {
  day_key: string
  reviewed_total: number
  new_learned: number
  review_done: number
  learning_reviews: number
  again_count: number
  again_rate?: number | null
}

export interface ReviewForecastDay {
  day_key: string
  due_count: number
}

export interface ReviewPhaseCounts {
  new: number
  learning: number
  relearning: number
  review: number
  orphaned: number
}

/** `get_review_stats` 返回 */
export interface ReviewStatsResult {
  days: number
  daily: ReviewDailyStat[]
  forecast: ReviewForecastDay[]
  phase_counts: ReviewPhaseCounts
}

export interface GetReviewStatsInput {
  days?: number | null
}
