import { describe, expect, it } from 'vitest'
import {
  buildGlobalReviewRoute,
  buildReviewCardsRoute,
  buildScopedReviewRoute,
  parseReviewRouteQuery,
} from '@/utils/reviewRoute'

describe('parseReviewRouteQuery', () => {
  it('缺失或空 query 回退默认 today / direct 并忽略非法 id', () => {
    expect(parseReviewRouteQuery({})).toEqual({
      tab: 'today',
      courseId: null,
      pointId: null,
      scope: 'direct',
      includeDescendants: false,
    })
    expect(parseReviewRouteQuery(null)).toEqual({
      tab: 'today',
      courseId: null,
      pointId: null,
      scope: 'direct',
      includeDescendants: false,
    })
    expect(parseReviewRouteQuery(undefined)).toEqual({
      tab: 'today',
      courseId: null,
      pointId: null,
      scope: 'direct',
      includeDescendants: false,
    })
  })

  it('合法 tab / scope 生效并修剪首尾空白', () => {
    for (const tab of ['today', 'cards', 'stats', 'settings'] as const) {
      expect(parseReviewRouteQuery({ tab })).toMatchObject({ tab })
    }
    expect(
      parseReviewRouteQuery({
        tab: ' cards ',
        course: ' fx-course-ds ',
        point: ' fx-kp-linked ',
        scope: 'subtree',
      }),
    ).toEqual({
      tab: 'cards',
      courseId: 'fx-course-ds',
      pointId: 'fx-kp-linked',
      scope: 'subtree',
      includeDescendants: true,
    })
    expect(parseReviewRouteQuery({ scope: ' direct ' })).toMatchObject({
      scope: 'direct',
      includeDescendants: false,
    })
  })

  it('非法 tab / scope / 非字符串参数被忽略并回退默认', () => {
    expect(
      parseReviewRouteQuery({
        tab: 'unknown',
        course: '   ',
        point: ['kp-1'],
        scope: 'all',
      }),
    ).toEqual({
      tab: 'today',
      courseId: null,
      pointId: null,
      scope: 'direct',
      includeDescendants: false,
    })
    expect(
      parseReviewRouteQuery({ tab: 1, course: { id: 'c' }, point: '', scope: null }),
    ).toEqual({
      tab: 'today',
      courseId: null,
      pointId: null,
      scope: 'direct',
      includeDescendants: false,
    })
  })
})

describe('复习路由构建器', () => {
  it('buildScopedReviewRoute 生成直属 / 子树作用域队列入口', () => {
    expect(buildScopedReviewRoute('kp-1')).toEqual({
      name: 'review',
      query: { tab: 'today', point: 'kp-1', scope: 'direct' },
    })
    expect(buildScopedReviewRoute('kp-1', true)).toEqual({
      name: 'review',
      query: { tab: 'today', point: 'kp-1', scope: 'subtree' },
    })
  })

  it('buildReviewCardsRoute 仅带有效 course / point', () => {
    expect(buildReviewCardsRoute('course-1')).toEqual({
      name: 'review',
      query: { tab: 'cards', course: 'course-1' },
    })
    expect(buildReviewCardsRoute(' course-1 ', ' kp-1 ')).toEqual({
      name: 'review',
      query: { tab: 'cards', course: 'course-1', point: 'kp-1' },
    })
    expect(buildReviewCardsRoute('  ', 'kp-1')).toEqual({
      name: 'review',
      query: { tab: 'cards', point: 'kp-1' },
    })
    expect(buildReviewCardsRoute(null)).toEqual({
      name: 'review',
      query: { tab: 'cards' },
    })
  })

  it('buildGlobalReviewRoute 默认回到今日全部队列', () => {
    expect(buildGlobalReviewRoute()).toEqual({ name: 'review', query: { tab: 'today' } })
    expect(buildGlobalReviewRoute('stats')).toEqual({
      name: 'review',
      query: { tab: 'stats' },
    })
  })
})
