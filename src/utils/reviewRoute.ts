export type ReviewTabValue = 'today' | 'cards' | 'stats' | 'settings'
export type ReviewScopeValue = 'direct' | 'subtree'

export interface ParsedReviewRoute {
  tab: ReviewTabValue
  courseId: string | null
  pointId: string | null
  scope: ReviewScopeValue
  includeDescendants: boolean
}

const VALID_TABS: readonly ReviewTabValue[] = ['today', 'cards', 'stats', 'settings']

function queryString(value: unknown): string | null {
  if (typeof value !== 'string') return null
  const trimmed = value.trim()
  return trimmed ? trimmed : null
}

/** 解析 /review 路由查询参数；缺失或非法值回退默认（today / direct，忽略非法 id） */
export function parseReviewRouteQuery(
  query: Record<string, unknown> | null | undefined,
): ParsedReviewRoute {
  const tabRaw = queryString(query?.tab)
  const tab = VALID_TABS.includes(tabRaw as ReviewTabValue)
    ? (tabRaw as ReviewTabValue)
    : 'today'
  const courseId = queryString(query?.course)
  const pointId = queryString(query?.point)
  const scopeRaw = queryString(query?.scope)
  const scope: ReviewScopeValue = scopeRaw === 'subtree' ? 'subtree' : 'direct'
  return {
    tab,
    courseId,
    pointId,
    scope,
    includeDescendants: scope === 'subtree',
  }
}

export function buildScopedReviewRoute(
  pointId: string,
  includeDescendants = false,
): { name: 'review'; query: Record<string, string> } {
  return {
    name: 'review',
    query: {
      tab: 'today',
      point: pointId,
      scope: includeDescendants ? 'subtree' : 'direct',
    },
  }
}

export function buildReviewCardsRoute(
  courseId: string | null | undefined,
  pointId?: string | null,
): { name: 'review'; query: Record<string, string> } {
  const query: Record<string, string> = { tab: 'cards' }
  const course = courseId?.trim()
  if (course) query.course = course
  const point = pointId?.trim()
  if (point) query.point = point
  return { name: 'review', query }
}

export function buildGlobalReviewRoute(
  tab: ReviewTabValue = 'today',
): { name: 'review'; query: Record<string, string> } {
  return { name: 'review', query: { tab } }
}
