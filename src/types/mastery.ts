/**
 * 知识掌握度（3.3 / task_3 P3）领域类型
 *
 * 命令返回字段保持后端 snake_case；入参使用 camelCase。
 */

export type MasteryScope = 'direct' | 'subtree'

export type MasteryStatus =
  | 'no_cards'
  | 'needs_consolidation'
  | 'due'
  | 'insufficient'
  | 'stable'

export interface MasteryThresholds {
  min_reviews_for_stable: number
  recent_again_min: number
  recent_again_force: number
  recent_again_ratio: number
  window_days: number
}

export interface MasteryEvidence {
  active_card_count: number
  due_card_count: number
  new_card_count: number
  reviewed_card_count: number
  total_reviews: number
  recent_reviews: number
  recent_again_count: number
  recent_again_rate: number
  last_reviewed_at: string | null
  window_days: number
  window_start_day: string
  window_end_day: string
  computed_at: string
}

export interface MasterySummary {
  point_id: string
  course_id: string
  parent_id: string | null
  title: string
  depth: number
  status: MasteryStatus
  evidence: MasteryEvidence
}

export interface CourseMasteryView {
  course_id: string
  scope: MasteryScope
  window_days: number
  thresholds: MasteryThresholds
  computed_at: string
  points: MasterySummary[]
}

export interface MasteryDailyPoint {
  day_key: string
  total: number
  again: number
}

export interface MasteryCardItem {
  card_id: string
  note_id: string
  knowledge_point_id: string
  knowledge_point_title: string
  note_title: string
  front_md: string
  phase: string
  due_at: string | null
  recent_again_count: number
  recent_reviews: number
  total_reviews: number
  last_reviewed_at: string | null
}

export interface PointMasteryDetailView {
  summary: MasterySummary
  scope: MasteryScope
  thresholds: MasteryThresholds
  computed_at: string
  daily: MasteryDailyPoint[]
  weak_cards: MasteryCardItem[]
  due_cards: MasteryCardItem[]
}

export interface GetCourseMasteryInput {
  courseId: string
  includeDescendants?: boolean | null
  now?: string | null
}

export interface GetPointMasteryDetailInput {
  pointId: string
  includeDescendants?: boolean | null
  now?: string | null
}
