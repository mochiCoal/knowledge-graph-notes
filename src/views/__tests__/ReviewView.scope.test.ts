// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { reactive } from 'vue'
import ReviewView from '../ReviewView.vue'
import { useReviewStore } from '@/stores/review'
import type { ReviewOverview, ReviewQueueResult } from '@/types/review'
import {
  allNodes,
  createFakeNode,
  findButton,
  flush,
  renderer,
  textOf,
  tap,
  type FakeNode,
} from '@/test/webNodeRenderer'

const reviewApiMock = vi.hoisted(() => ({
  getReviewOverview: vi.fn(),
  getReviewQueue: vi.fn(),
}))

const routerMock = vi.hoisted(() => ({
  route: null as { query: Record<string, unknown> } | null,
  replace: vi.fn(),
  push: vi.fn(),
}))

vi.mock('vue-router', () => ({
  useRoute: () => routerMock.route,
  useRouter: () => routerMock,
}))

vi.mock('@/services/review', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/review')>()
  return { ...actual, reviewApi: reviewApiMock }
})

vi.mock('@/components/common/PageHeader.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'PageHeaderStub',
      props: { title: { type: String, default: '' } },
      setup(props) {
        return () => h('header', { class: 'page-header-stub' }, props.title)
      },
    }),
  }
})

vi.mock('@/components/review/ReviewSession.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'ReviewSessionStub',
      emits: ['exit'],
      setup() {
        return () => h('div', { class: 'stub-session' }, '复习会话')
      },
    }),
  }
})

vi.mock('@/components/review/ReviewOverviewPanel.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'ReviewOverviewPanelStub',
      emits: ['clear-scope'],
      setup(_props, { emit }) {
        return () =>
          h(
            'div',
            { class: 'stub-overview' },
            [
              h('span', '今日概览'),
              h(
                'button',
                { type: 'button', class: 'stub-overview-clear', onClick: () => emit('clear-scope') },
                '面板内清空范围',
              ),
            ],
          )
      },
    }),
  }
})

vi.mock('@/components/review/ReviewCardBrowser.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'ReviewCardBrowserStub',
      props: { initialCourseId: { type: String, default: null } },
      setup(props) {
        return () =>
          h('div', {
            class: 'stub-card-browser',
            initialCourseId: props.initialCourseId,
          })
      },
    }),
  }
})

vi.mock('@/components/review/ReviewStatsPanel.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'ReviewStatsPanelStub',
      setup() {
        return () => h('div', { class: 'stub-stats' }, '统计面板')
      },
    }),
  }
})

vi.mock('@/components/review/ReviewSettingsPanel.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'ReviewSettingsPanelStub',
      setup() {
        return () => h('div', { class: 'stub-settings' }, '设置面板')
      },
    }),
  }
})

function makeOverview(): ReviewOverview {
  return {
    today: {
      day_key: '2026-12-22',
      new_done: 0,
      new_limit: 10,
      new_remaining: 10,
      new_available: 0,
      due_learning: 0,
      due_review: 0,
      review_done: 0,
      review_limit: 50,
      review_remaining: 50,
      next_reset_at: '2026-12-23T04:00:00Z',
    },
    totals: { active_cards: 0, new_cards: 0, orphaned_cards: 0 },
    next_due_at: null,
    streak_days: 0,
  }
}

function scopedResponse(_limit: number | null | undefined, scope: unknown): ReviewQueueResult {
  const input = scope as { knowledgePointId?: string; includeDescendants?: boolean } | null | undefined
  return {
    items: [],
    counts: { due_learning: 0, due_review: 0, new_available: 0 },
    next_due_at: null,
    scope: input?.knowledgePointId
      ? {
          knowledge_point_id: input.knowledgePointId,
          include_descendants: Boolean(input.includeDescendants),
        }
      : null,
  }
}

function lastQueueCall(): unknown[] | undefined {
  const calls = reviewApiMock.getReviewQueue.mock.calls
  return calls[calls.length - 1] as unknown[] | undefined
}

function findBanner(root: FakeNode): FakeNode | undefined {
  return allNodes(root).find((node) =>
    String(node.props.class ?? '')
      .split(/\s+/)
      .includes('review-scope-banner'),
  )
}

function panel(root: FakeNode, id: string): FakeNode | undefined {
  return allNodes(root).find((node) => node.props.id === id)
}

describe('ReviewView 路由解析、范围横幅与队列作用域', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    setActivePinia(createPinia())
    routerMock.replace.mockReset()
    routerMock.push.mockReset()
    reviewApiMock.getReviewOverview.mockReset()
    reviewApiMock.getReviewQueue.mockReset()
    reviewApiMock.getReviewOverview.mockResolvedValue(makeOverview())
    reviewApiMock.getReviewQueue.mockImplementation(
      (limit: number | null | undefined, scope?: unknown) =>
        Promise.resolve(scopedResponse(limit, scope)),
    )
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
  })

  async function mountWithQuery(query: Record<string, unknown>): Promise<{
    root: FakeNode
    route: { query: Record<string, unknown> }
  }> {
    const route = reactive<{ query: Record<string, unknown> }>({ query })
    routerMock.route = route
    const root = createFakeNode('root')
    const app = renderer.createApp(ReviewView)
    mounted.push(app)
    app.mount(root)
    await flush(6)
    return { root, route }
  }

  it('含子知识点范围：解析 query、按范围加载队列并展示横幅，清空后回到全局队列', async () => {
    const { root, route } = await mountWithQuery({
      tab: ' today ',
      point: ' fx-kp-linked ',
      scope: ' subtree ',
    })

    expect(reviewApiMock.getReviewOverview).toHaveBeenCalled()
    expect(reviewApiMock.getReviewQueue).toHaveBeenCalledWith(undefined, {
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: true,
    })
    expect(useReviewStore().queueScope).toEqual({
      knowledge_point_id: 'fx-kp-linked',
      include_descendants: true,
    })
    const todayTab = allNodes(root).find((node) => node.props.id === 'review-tab-today')
    expect(todayTab?.props['aria-selected']).toBe(true)

    const banner = findBanner(root)
    expect(banner).toBeDefined()
    expect(banner?.props.role).toBe('status')
    expect(textOf(banner!)).toContain(
      '仅显示该知识点（含子知识点）的卡片；每日额度仍按全局计算',
    )
    expect(allNodes(root).some((node) => node.props.class === 'stub-overview')).toBe(true)

    reviewApiMock.getReviewQueue.mockClear()
    tap(findButton(banner!, '查看全部队列'))
    await flush(6)
    expect(routerMock.replace).toHaveBeenCalledWith({
      name: 'review',
      query: { tab: 'today' },
    })
    const lastCall = lastQueueCall()!
    expect(lastCall[0]).toBeUndefined()
    expect(lastCall[1]).toBeUndefined()
    expect(useReviewStore().queueScope).toBeNull()

    // 路由切回全局后横幅消失
    route.query = { tab: 'today' }
    await flush(4)
    expect(findBanner(root)).toBeUndefined()
    expect(lastQueueCall()?.[1]).toBeUndefined()
  })

  it('仅当前知识点与非法 scope 均按 direct 处理，空白 point 忽略范围', async () => {
    const { root, route } = await mountWithQuery({
      tab: 'today',
      point: 'fx-kp-linked',
      scope: 'direct',
    })
    expect(reviewApiMock.getReviewQueue).toHaveBeenCalledWith(undefined, {
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: false,
    })
    expect(textOf(findBanner(root)!)).toContain(
      '仅显示该知识点的卡片；每日额度仍按全局计算',
    )
    expect(textOf(findBanner(root)!)).not.toContain('含子知识点')

    reviewApiMock.getReviewQueue.mockClear()
    route.query = { tab: 'today', point: 'fx-kp-linked', scope: 'branch' }
    await flush(6)
    expect(reviewApiMock.getReviewQueue).toHaveBeenCalledWith(undefined, {
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: false,
    })
    expect(textOf(findBanner(root)!)).toContain(
      '仅显示该知识点的卡片；每日额度仍按全局计算',
    )

    reviewApiMock.getReviewQueue.mockClear()
    route.query = { tab: 'today', point: '   ', scope: 'subtree' }
    await flush(6)
    expect(findBanner(root)).toBeUndefined()
    const lastCall = lastQueueCall()!
    expect(lastCall[0]).toBeUndefined()
    expect(lastCall[1]).toBeUndefined()
    expect(useReviewStore().queueScope).toBeNull()
  })

  it('非法 tab 回退今日全局；卡片页透传裁剪后的课程筛选且不显示范围横幅', async () => {
    const { root, route } = await mountWithQuery({ tab: 'unknown' })
    expect(
      allNodes(root).find((node) => node.props.id === 'review-tab-today')?.props[
        'aria-selected'
      ],
    ).toBe(true)
    expect(findBanner(root)).toBeUndefined()
    expect(reviewApiMock.getReviewQueue).toHaveBeenCalled()
    expect(lastQueueCall()?.[1]).toBeUndefined()

    reviewApiMock.getReviewQueue.mockClear()
    route.query = {
      tab: 'cards',
      course: ' fx-course-ds ',
      point: 'fx-kp-linked',
      scope: 'subtree',
    }
    await flush(6)
    expect(panel(root, 'review-panel-cards')).toBeDefined()
    expect(panel(root, 'review-panel-today')).toBeUndefined()
    const browser = allNodes(root).find((node) => node.props.class === 'stub-card-browser')
    expect(browser?.props.initialCourseId).toBe('fx-course-ds')
    expect(findBanner(root)).toBeUndefined()
    expect(lastQueueCall()?.[1]).toBeUndefined()
  })

  it('概览面板发出的 clear-scope 事件同样清空范围并替换为全局路由', async () => {
    const { root } = await mountWithQuery({
      tab: 'today',
      point: 'fx-kp-linked',
      scope: 'direct',
    })
    reviewApiMock.getReviewQueue.mockClear()
    const clearButton = allNodes(root).find((node) =>
      String(node.props.class ?? '')
        .split(/\s+/)
        .includes('stub-overview-clear'),
    )
    expect(clearButton).toBeDefined()
    tap(clearButton!)
    await flush(6)
    expect(routerMock.replace).toHaveBeenCalledWith({
      name: 'review',
      query: { tab: 'today' },
    })
    expect(lastQueueCall()?.[1]).toBeUndefined()
  })
})
