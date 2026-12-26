// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h } from 'vue'
import ReviewOverviewPanel from '../ReviewOverviewPanel.vue'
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
const routerMock = vi.hoisted(() => ({ push: vi.fn() }))

vi.mock('vue-router', () => ({ useRouter: () => routerMock }))

vi.mock('@/services/review', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/review')>()
  return { ...actual, reviewApi: reviewApiMock }
})

function makeOverview(overrides: {
  activeCards?: number
  totalNewCards?: number
  nextDueAt?: string | null
} = {}): ReviewOverview {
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
    totals: {
      active_cards: overrides.activeCards ?? 0,
      new_cards: overrides.totalNewCards ?? 0,
      orphaned_cards: 0,
    },
    next_due_at: overrides.nextDueAt ?? null,
    streak_days: 0,
  }
}

function scopedEmptyResult(scope: {
  knowledgePointId?: string
  includeDescendants?: boolean
} | null): ReviewQueueResult {
  return {
    items: [],
    counts: { due_learning: 0, due_review: 0, new_available: 0 },
    next_due_at: null,
    scope: scope?.knowledgePointId
      ? {
          knowledge_point_id: scope.knowledgePointId,
          include_descendants: Boolean(scope.includeDescendants),
        }
      : null,
  }
}

describe('ReviewOverviewPanel 范围空状态', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    vi.stubGlobal('window', {
      setInterval: (handler: TimerHandler, timeout?: number) =>
        globalThis.setInterval(handler, timeout) as unknown as number,
      clearInterval: (handle: number) => globalThis.clearInterval(handle),
      setTimeout: (handler: TimerHandler, timeout?: number) =>
        globalThis.setTimeout(handler, timeout) as unknown as number,
      clearTimeout: (handle: number) => globalThis.clearTimeout(handle),
    })
    setActivePinia(createPinia())
    routerMock.push.mockReset()
    reviewApiMock.getReviewOverview.mockReset()
    reviewApiMock.getReviewQueue.mockReset()
    reviewApiMock.getReviewOverview.mockResolvedValue(makeOverview())
    reviewApiMock.getReviewQueue.mockImplementation(
      (_limit: number | null | undefined, scope?: { knowledgePointId?: string; includeDescendants?: boolean } | null) =>
        Promise.resolve(scopedEmptyResult(scope ?? null)),
    )
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  async function mountPanel(): Promise<{
    root: FakeNode
    clearSpy: ReturnType<typeof vi.fn>
  }> {
    const clearSpy = vi.fn()
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(ReviewOverviewPanel, {
            onClearScope: clearSpy,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    mounted.push(app)
    app.mount(root)
    await flush(6)
    return { root, clearSpy }
  }

  it('范围队列为空时展示 scoped_empty 与清空/重试操作，重新检查保留范围', async () => {
    const review = useReviewStore()
    await review.refreshAfterMutation({
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: true,
    })
    reviewApiMock.getReviewQueue.mockClear()
    const { root, clearSpy } = await mountPanel()

    const empty = allNodes(root).find(
      (node) => node.props['data-reason'] === 'scoped_empty',
    )
    expect(empty).toBeDefined()
    expect(empty?.props.role).toBe('status')
    const emptyText = textOf(empty!)
    expect(emptyText).toContain('当前知识点暂无待学 / 待复习卡片')
    expect(emptyText).toContain('每日额度仍按全局计算')
    expect(textOf(root)).toContain('查看全部队列')
    expect(textOf(root)).toContain('重新检查')

    tap(findButton(root, '查看全部队列'))
    expect(clearSpy).toHaveBeenCalledTimes(1)

    tap(findButton(root, '重新检查'))
    await flush(4)
    expect(reviewApiMock.getReviewQueue).toHaveBeenCalledWith(undefined, {
      knowledgePointId: 'fx-kp-linked',
      includeDescendants: true,
    })
    expect(review.queueScope).toEqual({
      knowledge_point_id: 'fx-kp-linked',
      include_descendants: true,
    })
  })

  it('全局队列为空时不误用 scoped_empty 文案，保留原空状态', async () => {
    const review = useReviewStore()
    reviewApiMock.getReviewOverview.mockResolvedValueOnce(makeOverview())
    reviewApiMock.getReviewQueue.mockResolvedValueOnce(scopedEmptyResult(null))
    await review.refreshAfterMutation(null)
    const { root } = await mountPanel()

    expect(
      allNodes(root).some((node) => node.props['data-reason'] === 'scoped_empty'),
    ).toBe(false)
    const empty = allNodes(root).find((node) => node.props['data-reason'] === 'no_cards')
    expect(empty).toBeDefined()
    expect(textOf(empty!)).toContain('暂无卡片，去笔记中添加 #card')
    expect(textOf(root)).toContain('去笔记添加卡片')
    expect(textOf(root)).not.toContain('查看全部队列')
    tap(findButton(root, '去笔记添加卡片'))
    expect(routerMock.push).toHaveBeenCalledWith('/notes')
  })
})
