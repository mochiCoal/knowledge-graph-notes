import type { IconName } from '@/components/common/icons'
import type {
  MasteryCardItem,
  MasteryDailyPoint,
  MasteryEvidence,
  MasteryStatus,
  MasterySummary,
} from '@/types/mastery'
import { formatReviewDayLabel, formatReviewPercent } from '@/utils/review'

export type MasteryStatusTone = 'muted' | 'accent' | 'warning' | 'danger' | 'success'

export interface MasteryStatusMeta {
  status: MasteryStatus
  label: string
  shortLabel: string
  icon: IconName
  tone: MasteryStatusTone
  description: string
}

export const MASTERY_STATUS_META: Record<MasteryStatus, MasteryStatusMeta> = {
  no_cards: {
    status: 'no_cards',
    label: '尚无卡片',
    shortLabel: '尚无卡片',
    icon: 'library',
    tone: 'muted',
    description: '该知识点还没有可复习的卡片，可到笔记中补充 #card。',
  },
  needs_consolidation: {
    status: 'needs_consolidation',
    label: '需要巩固',
    shortLabel: '巩固',
    icon: 'alert',
    tone: 'danger',
    description: '近 7 天遗忘较多，建议优先回看错卡并再次复习。',
  },
  due: {
    status: 'due',
    label: '待复习',
    shortLabel: '待复习',
    icon: 'clock',
    tone: 'warning',
    description: '当前有已到期卡片，进入复习队列即可巩固。',
  },
  insufficient: {
    status: 'insufficient',
    label: '数据不足',
    shortLabel: '数据不足',
    icon: 'sparkles',
    tone: 'accent',
    description: '复习次数还不足以判断稳定性，继续学习即可积累证据。',
  },
  stable: {
    status: 'stable',
    label: '表现稳定',
    shortLabel: '稳定',
    icon: 'check',
    tone: 'success',
    description: '复习次数充足且近期遗忘较少，保持节奏即可。',
  },
}

export const MASTERY_STATUS_ORDER: MasteryStatus[] = [
  'no_cards',
  'insufficient',
  'stable',
  'due',
  'needs_consolidation',
]

export const MASTERY_RULE_TEXT = '近 7 天忘记 ≥2 次且占比 ≥25%，或忘记 ≥3 次'

export function getMasteryStatusMeta(status: MasteryStatus | null | undefined): MasteryStatusMeta {
  if (!status) return MASTERY_STATUS_META.insufficient
  return MASTERY_STATUS_META[status] ?? MASTERY_STATUS_META.insufficient
}

export function getMasteryStatusLabel(status: MasteryStatus | null | undefined): string {
  return getMasteryStatusMeta(status).label
}

export function formatMasteryRate(
  evidence: Pick<MasteryEvidence, 'recent_reviews' | 'recent_again_count' | 'recent_again_rate'>,
): string {
  if (evidence.recent_reviews <= 0) {
    return formatReviewPercent(evidence.recent_again_rate)
  }
  return formatReviewPercent(evidence.recent_again_rate)
}

/** 供节点 aria-label / 悬浮提示使用的完整状态与证据文本 */
export function buildMasterySummaryTitle(
  pointTitle: string,
  summary: MasterySummary | null | undefined,
): string {
  if (!summary) return pointTitle
  const meta = getMasteryStatusMeta(summary.status)
  const evidence = summary.evidence
  return (
    `${pointTitle}：学习情况「${meta.label}」；` +
    `活跃卡片 ${evidence.active_card_count} 张，到期 ${evidence.due_card_count} 张，` +
    `累计复习 ${evidence.total_reviews} 次，` +
    `近 ${evidence.window_days} 天复习 ${evidence.recent_reviews} 次、` +
    `忘记 ${evidence.recent_again_count} 次（${formatMasteryRate(evidence)}）`
  )
}

export function buildMasteryEvidenceTitle(summary: MasterySummary): string {
  return buildMasterySummaryTitle(summary.title, summary)
}

export interface MasteryTrendPoint {
  day_key: string
  label: string
  total: number
  again: number
  heightPercent: number
  againHeightPercent: number
}

/** 7 日趋势柱高：以窗口内最大复习次数为基准，全为 0 时高度为 0 */
export function buildMasteryTrend(daily: readonly MasteryDailyPoint[]): MasteryTrendPoint[] {
  let max = 0
  for (const day of daily) {
    if (day.total > max) max = day.total
  }
  const height = (value: number): number =>
    max > 0 ? Math.min(100, Math.max(0, (value / max) * 100)) : 0
  return daily.map((day) => ({
    day_key: day.day_key,
    label: formatReviewDayLabel(day.day_key),
    total: day.total,
    again: day.again,
    heightPercent: height(day.total),
    againHeightPercent: height(day.again),
  }))
}

export function formatMasteryDueDate(value: string | null | undefined): string {
  if (!value) return '—'
  return value
}

export function formatMasteryCardExcerpt(card: Pick<MasteryCardItem, 'front_md'>): string {
  const text = card.front_md.replace(/\s+/g, ' ').trim()
  if (!text) return '（无正面内容）'
  return text.length > 90 ? `${text.slice(0, 90)}…` : text
}
