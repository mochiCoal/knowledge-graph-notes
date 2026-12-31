// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h, reactive } from 'vue'
import ReviewCardBrowser from '../ReviewCardBrowser.vue'
import { useMasteryStore } from '@/stores/mastery'
import type { Course } from '@/types'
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

const coursesApiMock = vi.hoisted(() => ({ list: vi.fn() }))
const reviewApiMock = vi.hoisted(() => ({
  listReviewCards: vi.fn(),
  resyncReviewCards: vi.fn(),
  getOrphanRetentionDays: vi.fn(),
  purgeOrphanedReviewCards: vi.fn(),
  getReviewOverview: vi.fn(),
  getReviewQueue: vi.fn(),
}))
const routerMock = vi.hoisted(() => ({ push: vi.fn(), replace: vi.fn() }))

vi.mock('vue-router', () => ({
  useRoute: () => ({ query: {} }),
  useRouter: () => routerMock,
}))

vi.mock('@/services/courses', () => ({ coursesApi: coursesApiMock }))
vi.mock('@/services/notes', () => ({
  notesApi: { listPointNotes: vi.fn().mockResolvedValue([]) },
}))
vi.mock('@/services/review', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/review')>()
  return { ...actual, reviewApi: reviewApiMock }
})

vi.mock('@/components/common/ConfirmDialog.vue', async () => {
  const { defineComponent, h: render } = await import('vue')
  return {
    default: defineComponent({
      name: 'ConfirmDialogStub',
      props: {
        open: { type: Boolean, default: false },
        title: { type: String, default: '' },
        message: { type: String, default: '' },
        confirmText: { type: String, default: '' },
        busy: { type: Boolean, default: false },
      },
      emits: ['cancel', 'confirm'],
      setup(props, { emit }) {
        return () =>
          props.open
            ? render('div', { class: 'confirm-stub' }, [
                render('span', {}, props.title),
                render('p', {}, props.message),
                render(
                  'button',
                  {
                    type: 'button',
                    class: 'confirm-approve',
                    disabled: props.busy,
                    onClick: () => emit('confirm'),
                  },
                  props.confirmText,
                ),
              ])
            : null
      },
    }),
  }
})

const courseList: Course[] = [
  {
    id: 'fx-course-ds',
    name: '数据结构',
    description: '',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    knowledge_point_count: 1,
    note_count: 1,
  },
  {
    id: 'fx-course-db',
    name: '数据库',
    description: '',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    knowledge_point_count: 1,
    note_count: 1,
  },
]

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
    totals: { active_cards: 2, new_cards: 1, orphaned_cards: 0 },
    next_due_at: null,
    streak_days: 0,
  }
}

function emptyQueue(): ReviewQueueResult {
  return {
    items: [],
    counts: { due_learning: 0, due_review: 0, new_available: 0 },
    next_due_at: null,
    scope: null,
  }
}

describe('ReviewCardBrowser 初始课程筛选与维护操作刷新', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    setActivePinia(createPinia())
    coursesApiMock.list.mockReset()
    for (const fn of Object.values(reviewApiMock)) fn.mockReset()
    coursesApiMock.list.mockResolvedValue(courseList)
    reviewApiMock.listReviewCards.mockResolvedValue({ total: 0, items: [] })
    reviewApiMock.resyncReviewCards.mockResolvedValue({
      notes_scanned: 2,
      cards_created: 3,
      cards_updated: 1,
      cards_orphaned: 0,
      cards_restored: 1,
      orphans_purged: 0,
    })
    reviewApiMock.getOrphanRetentionDays.mockResolvedValue(14)
    reviewApiMock.purgeOrphanedReviewCards.mockResolvedValue({ purged_cards: 2 })
    reviewApiMock.getReviewOverview.mockResolvedValue(makeOverview())
    reviewApiMock.getReviewQueue.mockResolvedValue(emptyQueue())
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  async function mountBrowser(initialCourseId: string | null = null): Promise<{
    root: FakeNode
    state: { initialCourseId: string | null }
  }> {
    const state = reactive<{ initialCourseId: string | null }>({ initialCourseId })
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(ReviewCardBrowser as never, {
            initialCourseId: state.initialCourseId,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    mounted.push(app)
    app.mount(root)
    await flush(6)
    return { root, state }
  }

  it('initialCourseId 自动裁剪并作为首次筛选条件，属性变化时重新加载', async () => {
    const { root, state } = await mountBrowser(' fx-course-ds ')
    expect(coursesApiMock.list).toHaveBeenCalled()
    expect(reviewApiMock.listReviewCards).toHaveBeenCalledTimes(1)
    expect(reviewApiMock.listReviewCards.mock.calls[0]?.[0]).toMatchObject({
      courseId: 'fx-course-ds',
      limit: 20,
      offset: 0,
    })
    expect(textOf(root)).toContain('共 0 张')

    reviewApiMock.listReviewCards.mockClear()
    state.initialCourseId = 'fx-course-db'
    await flush(6)
    expect(reviewApiMock.listReviewCards).toHaveBeenCalledTimes(1)
    expect(reviewApiMock.listReviewCards.mock.calls[0]?.[0]).toMatchObject({
      courseId: 'fx-course-db',
    })

    reviewApiMock.listReviewCards.mockClear()
    state.initialCourseId = '   '
    await flush(6)
    expect(reviewApiMock.listReviewCards).toHaveBeenCalledTimes(1)
    expect(reviewApiMock.listReviewCards.mock.calls[0]?.[0]).toMatchObject({
      courseId: null,
    })
  })

  it('组合选择状态、阶段和课程后，清空会还原三个下拉框并重新加载第一页', async () => {
    const { root } = await mountBrowser()
    const filters = allNodes(root).filter((node) => node.type === 'select')
    expect(filters).toHaveLength(3)
    for (const [index, value] of ['orphaned', 'review', 'fx-course-db'].entries()) {
      const change = filters[index].props.onChange as (event: { target: { value: string } }) => void
      change({ target: { value } })
      await flush()
    }
    expect(reviewApiMock.listReviewCards).toHaveBeenLastCalledWith(
      expect.objectContaining({ status: 'orphaned', phase: 'review', courseId: 'fx-course-db', offset: 0 }),
    )

    reviewApiMock.listReviewCards.mockClear()
    tap(findButton(root, '清空', true))
    await flush()
    expect(filters.map((node) => node.props.value)).toEqual(['', '', ''])
    expect(reviewApiMock.listReviewCards).toHaveBeenCalledTimes(1)
    expect(reviewApiMock.listReviewCards).toHaveBeenCalledWith(
      expect.objectContaining({ status: null, phase: null, courseId: null, offset: 0 }),
    )
  })

  it('清空带关键词的筛选时取消待执行的搜索，不再调度第二次加载', async () => {
    const schedule = vi.fn(() => 1)
    const cancel = vi.fn()
    vi.stubGlobal('Document', class Document {})
    vi.stubGlobal('ShadowRoot', class ShadowRoot {})
    vi.stubGlobal('window', { setTimeout: schedule, clearTimeout: cancel })
    const { root } = await mountBrowser('fx-course-ds')
    const search = allNodes(root).find((node) => node.props.type === 'search')!
    const update = search.props['onUpdate:modelValue'] as (value: string) => void
    update('链表')
    await flush()
    expect(schedule).toHaveBeenCalledTimes(1)
    reviewApiMock.listReviewCards.mockClear()

    tap(findButton(root, '清空', true))
    await flush()
    expect(cancel).toHaveBeenCalledWith(1)
    expect(schedule).toHaveBeenCalledTimes(1)
    expect(reviewApiMock.listReviewCards).toHaveBeenCalledTimes(1)
    expect(reviewApiMock.listReviewCards).toHaveBeenCalledWith(
      expect.objectContaining({ keyword: null, courseId: null }),
    )
  })

  it('重建卡片与清理孤儿卡成功后刷新列表并通知掌握度刷新', async () => {
    const mastery = useMasteryStore()
    const { root } = await mountBrowser(null)
    const initialListCalls = reviewApiMock.listReviewCards.mock.calls.length

    tap(findButton(root, '重建卡片（保留进度）'))
    await flush(2)
    tap(findButton(allNodes(root).find((node) => node.props.class === 'confirm-stub')!, '重建卡片'))
    await flush(6)
    expect(reviewApiMock.resyncReviewCards).toHaveBeenCalledTimes(1)
    expect(mastery.revision).toBe(1)
    expect(reviewApiMock.listReviewCards.mock.calls.length).toBe(initialListCalls + 1)
    expect(reviewApiMock.getReviewOverview).toHaveBeenCalled()
    expect(reviewApiMock.getReviewQueue).toHaveBeenCalled()
    expect(textOf(root)).toContain('卡片重建完成：扫描 2 条笔记')
    expect(textOf(root)).toContain('新增 3 张')

    tap(findButton(root, '清理孤儿卡'))
    await flush(2)
    expect(textOf(root)).toContain('超过 14 天')
    expect(reviewApiMock.purgeOrphanedReviewCards).not.toHaveBeenCalled()
    tap(
      findButton(
        allNodes(root).find((node) => node.props.class === 'confirm-stub')!,
        '清理孤儿卡',
      ),
    )
    await flush(6)
    expect(reviewApiMock.purgeOrphanedReviewCards).toHaveBeenCalledTimes(1)
    expect(reviewApiMock.purgeOrphanedReviewCards).toHaveBeenCalledWith(14)
    expect(mastery.revision).toBe(2)
    expect(textOf(root)).toContain('已清理 2 张超过 14 天的孤儿卡片。')
  })
})
