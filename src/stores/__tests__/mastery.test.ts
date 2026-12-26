import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { MASTERY_LAYER_STORAGE_KEY, useMasteryStore } from '@/stores/mastery'
import type {
  CourseMasteryView,
  MasterySummary,
  PointMasteryDetailView,
} from '@/types/mastery'

const apiMock = vi.hoisted(() => ({
  getCourseMastery: vi.fn(),
  getPointMasteryDetail: vi.fn(),
}))

vi.mock('@/services/mastery', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/mastery')>()
  return {
    ...actual,
    masteryApi: apiMock,
  }
})

const THRESHOLDS = {
  min_reviews_for_stable: 6,
  recent_again_min: 2,
  recent_again_force: 3,
  recent_again_ratio: 0.25,
  window_days: 7,
}

function makeSummary(
  pointId: string,
  status: MasterySummary['status'],
  overrides: Partial<MasterySummary> = {},
): MasterySummary {
  return {
    point_id: pointId,
    course_id: 'fx-course-ds',
    parent_id: null,
    title: `知识点 ${pointId}`,
    depth: 0,
    status,
    evidence: {
      active_card_count: status === 'no_cards' ? 0 : 3,
      due_card_count: status === 'due' ? 1 : 0,
      new_card_count: status === 'no_cards' ? 0 : 1,
      reviewed_card_count: status === 'no_cards' ? 0 : 2,
      total_reviews: status === 'no_cards' ? 0 : 8,
      recent_reviews: status === 'no_cards' ? 0 : 7,
      recent_again_count: status === 'needs_consolidation' ? 2 : 0,
      recent_again_rate: status === 'needs_consolidation' ? 2 / 7 : 0,
      last_reviewed_at: status === 'no_cards' ? null : '2026-12-20T02:00:00Z',
      window_days: 7,
      window_start_day: '2026-12-15',
      window_end_day: '2026-12-21',
      computed_at: '2026-12-21T02:00:00Z',
    },
    ...overrides,
  }
}

function makeCourseView(
  points: MasterySummary[],
  scope: CourseMasteryView['scope'] = 'direct',
): CourseMasteryView {
  return {
    course_id: 'fx-course-ds',
    scope,
    window_days: 7,
    thresholds: THRESHOLDS,
    computed_at: '2026-12-21T02:00:00Z',
    points,
  }
}

function makeDetail(
  summary: MasterySummary,
  overrides: Partial<PointMasteryDetailView> = {},
): PointMasteryDetailView {
  return {
    summary,
    scope: 'direct',
    thresholds: THRESHOLDS,
    computed_at: '2026-12-21T02:00:00Z',
    daily: ['2026-12-15', '2026-12-16', '2026-12-17', '2026-12-18', '2026-12-19', '2026-12-20', '2026-12-21'].map(
      (day_key, index) => ({ day_key, total: index === 0 ? 1 : 0, again: 0 }),
    ),
    weak_cards: [],
    due_cards: [],
    ...overrides,
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

function installStorage(initial: Record<string, string> = {}) {
  const store: Record<string, string> = { ...initial }
  vi.stubGlobal('window', {
    localStorage: {
      getItem: (key: string) => store[key] ?? null,
      setItem: (key: string, value: string) => {
        store[key] = value
      },
      removeItem: (key: string) => {
        delete store[key]
      },
    },
  })
  return store
}

beforeEach(() => {
  setActivePinia(createPinia())
  apiMock.getCourseMastery.mockReset()
  apiMock.getPointMasteryDetail.mockReset()
  installStorage()
})

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('mastery store 图层开关与持久化', () => {
  it('默认关闭并可读取已保存的开启状态', () => {
    const store = useMasteryStore()
    expect(store.layerEnabled).toBe(false)
    expect(store.includeDescendants).toBe(false)

    setActivePinia(createPinia())
    installStorage({ [MASTERY_LAYER_STORAGE_KEY]: '1' })
    const restored = useMasteryStore()
    expect(restored.layerEnabled).toBe(true)
  })

  it('切换开关写入 localStorage，关闭时清空课程与详情数据', async () => {
    const storage = installStorage()
    apiMock.getCourseMastery.mockResolvedValueOnce(
      makeCourseView([makeSummary('kp-1', 'due')]),
    )
    apiMock.getPointMasteryDetail.mockResolvedValueOnce(
      makeDetail(makeSummary('kp-1', 'due')),
    )
    const store = useMasteryStore()
    store.setLayerEnabled(true)
    expect(storage[MASTERY_LAYER_STORAGE_KEY]).toBe('1')
    await store.loadCourseMastery('fx-course-ds')
    await store.loadPointDetail('kp-1')
    expect(store.courseView).not.toBeNull()
    expect(store.detail).not.toBeNull()

    store.setLayerEnabled(false)
    expect(storage[MASTERY_LAYER_STORAGE_KEY]).toBe('0')
    expect(store.courseView).toBeNull()
    expect(store.detail).toBeNull()
    expect(store.courseError).toBeNull()
    expect(store.detailError).toBeNull()

    store.toggleLayer()
    expect(store.layerEnabled).toBe(true)
    expect(storage[MASTERY_LAYER_STORAGE_KEY]).toBe('1')
  })

  it('图层关闭时 loadCourseMastery / loadPointDetail 直接返回 null 不调用接口', async () => {
    const store = useMasteryStore()
    expect(await store.loadCourseMastery('fx-course-ds')).toBeNull()
    expect(await store.loadPointDetail('kp-1')).toBeNull()
    expect(apiMock.getCourseMastery).not.toHaveBeenCalled()
    expect(apiMock.getPointMasteryDetail).not.toHaveBeenCalled()
  })
})

describe('mastery store 课程与详情加载', () => {
  it('按统计范围请求课程掌握度并生成 summaryByPoint', async () => {
    const view = makeCourseView(
      [
        makeSummary('fx-kp-linear', 'no_cards'),
        makeSummary('fx-kp-array', 'no_cards', { parent_id: 'fx-kp-linear', depth: 1 }),
        makeSummary('fx-kp-linked', 'needs_consolidation', {
          parent_id: 'fx-kp-linear',
          depth: 1,
        }),
      ],
      'subtree',
    )
    apiMock.getCourseMastery.mockResolvedValueOnce(view)
    const store = useMasteryStore()
    store.setLayerEnabled(true)
    store.setIncludeDescendants(true)

    const result = await store.loadCourseMastery('fx-course-ds')
    expect(result).toEqual(view)
    expect(apiMock.getCourseMastery).toHaveBeenCalledWith('fx-course-ds', true)
    expect(store.isLoadingCourse).toBe(false)
    expect(store.courseError).toBeNull()
    expect(Object.keys(store.summaryByPoint)).toEqual([
      'fx-kp-linear',
      'fx-kp-array',
      'fx-kp-linked',
    ])
    expect(store.summaryByPoint['fx-kp-linked']?.status).toBe('needs_consolidation')
  })

  it('加载详情并保留 daily / weak_cards / due_cards', async () => {
    const summary = makeSummary('fx-kp-linked', 'needs_consolidation')
    const detail = makeDetail(summary, {
      weak_cards: [
        {
          card_id: 'fx-card-a-due',
          note_id: 'fx-note-a',
          knowledge_point_id: 'fx-kp-linked',
          knowledge_point_title: '链表',
          note_title: '链表笔记',
          front_md: '链表节点包含数据域与指针域。',
          phase: 'review',
          due_at: '2026-12-20T10:00:00Z',
          recent_again_count: 2,
          recent_reviews: 2,
          total_reviews: 5,
          last_reviewed_at: '2026-12-20T02:00:00Z',
        },
      ],
      due_cards: [],
    })
    apiMock.getPointMasteryDetail.mockResolvedValueOnce(detail)
    const store = useMasteryStore()
    store.setLayerEnabled(true)

    expect(await store.loadPointDetail('fx-kp-linked')).toEqual(detail)
    expect(apiMock.getPointMasteryDetail).toHaveBeenCalledWith('fx-kp-linked', false)
    expect(store.detail?.daily).toHaveLength(7)
    expect(store.detail?.weak_cards).toHaveLength(1)
    expect(store.isLoadingDetail).toBe(false)
  })

  it('接口失败时展示解析后的中文提示并可按重试恢复', async () => {
    const summary = makeSummary('fx-kp-linked', 'stable')
    apiMock.getCourseMastery
      .mockRejectedValueOnce(new Error('MASTERY_QUERY_FAILED: 查询课掌握度失败（locked）'))
      .mockResolvedValueOnce(makeCourseView([summary]))
    apiMock.getPointMasteryDetail
      .mockRejectedValueOnce(new Error('MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除'))
      .mockResolvedValueOnce(makeDetail(summary))
    const store = useMasteryStore()
    store.setLayerEnabled(true)

    expect(await store.loadCourseMastery('fx-course-ds')).toBeNull()
    expect(store.courseError).toBe('查询课掌握度失败（locked）')
    expect(store.courseView).toBeNull()

    expect(await store.loadPointDetail('fx-kp-linked')).toBeNull()
    expect(store.detailError).toBe('知识点不存在或已删除')
    expect(store.detail).toBeNull()

    expect(await store.loadCourseMastery('fx-course-ds')).not.toBeNull()
    expect(store.courseError).toBeNull()
    expect(await store.loadPointDetail('fx-kp-linked')).not.toBeNull()
    expect(store.detailError).toBeNull()
  })

  it('丢弃过期请求响应，关闭图层后忽略在途结果', async () => {
    const first = deferred<CourseMasteryView>()
    const second = deferred<CourseMasteryView>()
    const secondView = makeCourseView([makeSummary('fx-kp-linked', 'stable')])
    apiMock.getCourseMastery
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise)
    const store = useMasteryStore()
    store.setLayerEnabled(true)

    const firstCall = store.loadCourseMastery('fx-course-ds')
    const secondCall = store.loadCourseMastery('fx-course-ds')
    expect(store.isLoadingCourse).toBe(true)
    second.resolve(secondView)
    expect(await secondCall).toEqual(secondView)
    first.resolve(makeCourseView([makeSummary('fx-kp-linked', 'due')]))
    expect(await firstCall).toBeNull()
    expect(store.courseView?.points[0]?.status).toBe('stable')
    expect(store.isLoadingCourse).toBe(false)

    const inFlight = deferred<PointMasteryDetailView>()
    apiMock.getPointMasteryDetail.mockReturnValueOnce(inFlight.promise)
    const detailCall = store.loadPointDetail('fx-kp-linked')
    store.setLayerEnabled(false)
    inFlight.resolve(makeDetail(makeSummary('fx-kp-linked', 'stable')))
    expect(await detailCall).toBeNull()
    expect(store.detail).toBeNull()
    expect(store.isLoadingDetail).toBe(false)
  })

  it('invalidate 递增修订号用于 mutation 后刷新', () => {
    const store = useMasteryStore()
    expect(store.revision).toBe(0)
    store.invalidate()
    store.invalidate()
    expect(store.revision).toBe(2)
  })
})
