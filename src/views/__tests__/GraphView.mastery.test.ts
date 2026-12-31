// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h } from 'vue'
import GraphView from '../GraphView.vue'
import { useGraphStore } from '@/stores/graph'
import { GRAPH_STYLE_STORAGE_KEY } from '@/utils/graphStyle'
import { useMasteryStore } from '@/stores/mastery'
import type {
  Course,
  KnowledgePointNode,
  RelationDetail,
  RelationType,
} from '@/types'
import type {
  CourseMasteryView,
  MasterySummary,
  PointMasteryDetailView,
} from '@/types/mastery'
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

const courseApiMock = vi.hoisted(() => ({ list: vi.fn() }))
const kpApiMock = vi.hoisted(() => ({ tree: vi.fn() }))
const relationsApiMock = vi.hoisted(() => ({
  listByCourse: vi.fn(),
  listTypes: vi.fn(),
}))
const masteryApiMock = vi.hoisted(() => ({
  getCourseMastery: vi.fn(),
  getPointMasteryDetail: vi.fn(),
}))
const routeMock = vi.hoisted(() => ({ query: {} as Record<string, unknown> }))

vi.mock('vue-router', () => ({
  useRoute: () => routeMock,
  useRouter: () => ({ push: vi.fn(), replace: vi.fn() }),
}))

vi.mock('@/services/courses', () => ({ coursesApi: courseApiMock }))
vi.mock('@/services/knowledgePoints', () => ({ knowledgePointsApi: kpApiMock }))
vi.mock('@/services/relations', () => ({ relationsApi: relationsApiMock }))
vi.mock('@/services/mastery', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/mastery')>()
  return { ...actual, masteryApi: masteryApiMock }
})

vi.mock('@/components/graph/GraphCanvas.vue', async () => {
  const { defineComponent, h: render } = await import('vue')
  return {
    default: defineComponent({
      name: 'GraphCanvasStub',
      props: {
        points: { type: Array, default: () => [] },
        masteryByPoint: { type: Object, default: null },
      },
      emits: ['select'],
      setup(props, { emit, expose }) {
        expose({ scheduleFit: vi.fn() })
        return () =>
          render('div', { class: 'stub-canvas', masteryByPoint: props.masteryByPoint }, [
            render(
              'button',
              {
                type: 'button',
                class: 'stub-select-linked',
                onClick: () => emit('select', 'fx-kp-linked'),
              },
              '选择双向链表',
            ),
            render(
              'button',
              {
                type: 'button',
                class: 'stub-select-none',
                onClick: () => emit('select', null),
              },
              '取消选择',
            ),
          ])
      },
    }),
  }
})

vi.mock('@/components/graph/GraphDetailPanel.vue', async () => {
  const { defineComponent, h: render } = await import('vue')
  return {
    default: defineComponent({
      name: 'GraphDetailPanelStub',
      setup() {
        return () => render('div', { class: 'stub-detail' })
      },
    }),
  }
})

const RouterLinkStub = defineComponent({
  name: 'RouterLink',
  props: { to: { type: [String, Object], default: null } },
  setup(props, { slots }) {
    return () => h('a', { class: 'router-link', to: props.to }, slots.default?.())
  },
})

const thresholds = {
  min_reviews_for_stable: 6,
  recent_again_min: 2,
  recent_again_force: 3,
  recent_again_ratio: 0.25,
  window_days: 7,
}

function makeSummary(
  pointId: string,
  title: string,
  status: MasterySummary['status'] = 'stable',
  overrides: Partial<MasterySummary> = {},
): MasterySummary {
  return {
    point_id: pointId,
    course_id: 'fx-course-ds',
    parent_id: null,
    title,
    depth: 0,
    status,
    evidence: {
      active_card_count: 3,
      due_card_count: status === 'due' ? 1 : 0,
      new_card_count: 1,
      reviewed_card_count: 2,
      total_reviews: 8,
      recent_reviews: 7,
      recent_again_count: status === 'needs_consolidation' ? 2 : 0,
      recent_again_rate: status === 'needs_consolidation' ? 2 / 7 : 0,
      last_reviewed_at: '2026-12-20T02:00:00Z',
      window_days: 7,
      window_start_day: '2026-12-15',
      window_end_day: '2026-12-21',
      computed_at: '2026-12-21T02:00:00Z',
    },
    ...overrides,
  }
}

function makeCourseView(
  scope: 'direct' | 'subtree' = 'direct',
  points?: MasterySummary[],
): CourseMasteryView {
  return {
    course_id: 'fx-course-ds',
    scope,
    window_days: 7,
    thresholds,
    computed_at: '2026-12-21T02:00:00Z',
    points:
      points ?? [
        makeSummary('fx-kp-linear', '线性表', 'stable'),
        makeSummary('fx-kp-linked', '双向链表', 'needs_consolidation', {
          parent_id: 'fx-kp-linear',
          depth: 1,
        }),
      ],
  }
}

function makeDetail(
  pointId = 'fx-kp-linked',
  scope: 'direct' | 'subtree' = 'direct',
): PointMasteryDetailView {
  return {
    summary: makeSummary(pointId, '双向链表', 'needs_consolidation', {
      parent_id: 'fx-kp-linear',
      depth: 1,
    }),
    scope,
    thresholds,
    computed_at: '2026-12-21T02:00:00Z',
    daily: [],
    weak_cards: [],
    due_cards: [],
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

const storage = new Map<string, string>()

function installWindow(): void {
  vi.stubGlobal('window', {
    localStorage: {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => {
        storage.set(key, String(value))
      },
      removeItem: (key: string) => {
        storage.delete(key)
      },
    },
    setTimeout: (handler: TimerHandler, timeout?: number) =>
      globalThis.setTimeout(handler, timeout) as unknown as number,
    clearTimeout: (handle: number) => globalThis.clearTimeout(handle),
  })
}

describe('GraphView 学习情况图层', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    storage.clear()
    routeMock.query = {}
    installWindow()
    setActivePinia(createPinia())
    for (const fn of [
      courseApiMock.list,
      kpApiMock.tree,
      relationsApiMock.listByCourse,
      relationsApiMock.listTypes,
      masteryApiMock.getCourseMastery,
      masteryApiMock.getPointMasteryDetail,
    ]) {
      fn.mockReset()
    }

    const course: Course = {
      id: 'fx-course-ds',
      name: '数据结构',
      description: '',
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
      knowledge_point_count: 2,
      note_count: 0,
    }
    const tree: KnowledgePointNode[] = [
      {
        id: 'fx-kp-linear',
        course_id: 'fx-course-ds',
        parent_id: null,
        title: '线性表',
        description: '',
        created_at: '2026-12-01T00:00:00Z',
        updated_at: '2026-12-01T00:00:00Z',
        depth: 0,
        child_count: 1,
        note_count: 0,
        children: [
          {
            id: 'fx-kp-linked',
            course_id: 'fx-course-ds',
            parent_id: 'fx-kp-linear',
            title: '双向链表',
            description: '',
            created_at: '2026-12-01T00:00:00Z',
            updated_at: '2026-12-01T00:00:00Z',
            depth: 1,
            child_count: 0,
            note_count: 1,
            children: [],
          },
        ],
      },
    ]
    const relationType: RelationType = {
      id: 'related',
      label: '相关',
      color: '#2563eb',
      directed: false,
      description: '',
      is_builtin: true,
      sort_order: 0,
      usage_count: 0,
      created_at: '2026-12-01T00:00:00Z',
    }
    const relation: RelationDetail = {
      id: 'fx-rel-1',
      source_id: 'fx-kp-linear',
      target_id: 'fx-kp-linked',
      relation_type: 'related',
      description: '',
      created_at: '2026-12-01T00:00:00Z',
      source_title: '线性表',
      target_title: '双向链表',
      source_course_id: 'fx-course-ds',
      source_course_name: '数据结构',
      target_course_id: 'fx-course-ds',
      target_course_name: '数据结构',
      relation_label: '相关',
      relation_color: '#2563eb',
      directed: false,
    }

    courseApiMock.list.mockResolvedValue([course])
    kpApiMock.tree.mockResolvedValue(tree)
    relationsApiMock.listByCourse.mockResolvedValue([relation])
    relationsApiMock.listTypes.mockResolvedValue([relationType])
    masteryApiMock.getCourseMastery.mockResolvedValue(makeCourseView())
    masteryApiMock.getPointMasteryDetail.mockResolvedValue(makeDetail())
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  async function mountView(): Promise<FakeNode> {
    const root = createFakeNode('root')
    const app = renderer.createApp(GraphView)
    app.component('RouterLink', RouterLinkStub)
    mounted.push(app)
    app.mount(root)
    await flush(6)
    return root
  }

  function canvasNode(root: FakeNode): FakeNode {
    const node = allNodes(root).find((item) =>
      String(item.props.class ?? '')
        .split(/\s+/)
        .includes('stub-canvas'),
    )
    expect(node).toBeDefined()
    return node!
  }

  function checkboxFor(root: FakeNode, label: string): FakeNode {
    const input = allNodes(root).find(
      (node) =>
        node.type === 'input' &&
        node.props.type === 'checkbox' &&
        textOf(node.parent ?? createFakeNode('x')).includes(label),
    )
    expect(input).toBeDefined()
    return input!
  }

  function changeCheckbox(input: FakeNode, checked: boolean): void {
    const handler = input.props.onChange
    expect(typeof handler).toBe('function')
    ;(handler as (event: unknown) => void)({ target: { checked } })
  }

  it('课程和层级保留单选语义，区分仅顶层与全部层级，不改变布局方式', async () => {
    const root = await mountView()
    const graph = useGraphStore()
    graph.setLayout('force')
    graph.courses.push({ ...graph.courses[0], id: 'other', name: '另一门课程' })
    await flush()
    const [course, depth] = allNodes(root).filter(node =>
      node.type === 'select' && String(node.props.class).includes('toolbar-field__select'),
    )
    expect(course.options.map(option => option.value)).toEqual(['fx-course-ds', 'other'])
    expect(depth.options.map(option => option.value)).toEqual(['', '0', '1'])

    const choose = async (control: FakeNode, value: string) => {
      const change = control.props.onChange as (event: unknown) => void
      change({ target: { value } })
      await flush(6)
    }
    await choose(depth, '0')
    expect(graph.maxDepth).toBe(0)
    expect(graph.visiblePoints).toHaveLength(1)
    await choose(depth, '')
    expect(graph.maxDepth).toBeNull()
    expect(graph.visiblePoints).toHaveLength(2)
    await choose(course, 'other')
    expect(graph.activeCourseId).toBe('other')
    expect(kpApiMock.tree).toHaveBeenLastCalledWith('other')
    expect(graph.layout).toBe('force')
  })

  it('图谱样式独立于布局、节点选择和筛选，重启后恢复偏好', async () => {
    storage.set(GRAPH_STYLE_STORAGE_KEY, 'unknown')
    const root = await mountView()
    const graph = useGraphStore()
    expect(graph.styleMode).toBe('card')
    graph.setLayout('force')
    graph.setMaxDepth(1)
    graph.selectPoint('fx-kp-linked')
    const picker = allNodes(root).find(node => node.props['aria-label'] === '图谱样式，当前为经典卡片')!
    expect(picker.props.class).toContain('filter-select')
    const options = allNodes(picker).filter(n => n.type === 'option')
    expect(options.map(n => n.value)).toEqual(['card', 'compact', 'mindmap', 'bubble'])
    expect(options.every(option => allNodes(option).some(node => node.type === 'svg'))).toBe(true)
    ;(picker.props.onChange as (event: unknown) => void)({ target: { value: 'bubble' } })
    await flush(2)
    expect(picker.props['aria-label']).toBe('图谱样式，当前为气泡网络')
    expect(graph.styleMode).toBe('bubble')
    expect(graph.layout).toBe('force')
    expect(graph.maxDepth).toBe(1)
    expect(graph.selectedPointId).toBe('fx-kp-linked')
    expect(useGraphStore(createPinia()).styleMode).toBe('bubble')
  })

  it('默认关闭图层不请求掌握度，打开后持久化并展示图例与统计范围', async () => {
    const root = await mountView()
    expect(masteryApiMock.getCourseMastery).not.toHaveBeenCalled()
    expect(masteryApiMock.getPointMasteryDetail).not.toHaveBeenCalled()
    expect(canvasNode(root).props.masteryByPoint ?? null).toBeNull()
    expect(textOf(root)).not.toContain('学习状态图例')

    const toggle = checkboxFor(root, '学习情况')
    expect(toggle.checked).toBe(false)
    changeCheckbox(toggle, true)
    await flush(6)

    expect(storage.get('kgn:graph:mastery-layer')).toBe('1')
    expect(masteryApiMock.getCourseMastery).toHaveBeenCalledWith('fx-course-ds', false)
    const masteryByPoint = canvasNode(root).props.masteryByPoint as Record<
      string,
      MasterySummary
    >
    expect(masteryByPoint['fx-kp-linked']?.status).toBe('needs_consolidation')
    expect(masteryByPoint['fx-kp-linear']?.status).toBe('stable')

    const legend = allNodes(root).find(
      (node) => node.props['aria-label'] === '学习状态图例',
    )
    expect(legend).toBeDefined()
    const legendText = textOf(legend!)
    for (const label of ['尚无卡片', '数据不足', '表现稳定', '待复习', '需要巩固']) {
      expect(legendText).toContain(label)
    }
    expect(
      allNodes(root).some(
        (node) =>
          String(node.props.class ?? '').includes('mastery-legend__item--danger') &&
          textOf(node).includes('需要巩固'),
      ),
    ).toBe(true)

    const scopeGroup = allNodes(root).find(
      (node) => node.props['aria-label'] === '学习情况统计范围',
    )
    expect(scopeGroup).toBeDefined()
    const direct = findButton(scopeGroup!, '仅当前知识点')
    const subtree = findButton(scopeGroup!, '含子知识点')
    expect(direct.props['aria-pressed']).toBe(true)
    expect(subtree.props['aria-pressed']).toBe(false)

    tap(subtree)
    await flush(6)
    expect(useMasteryStore().includeDescendants).toBe(true)
    expect(masteryApiMock.getCourseMastery).toHaveBeenCalledWith('fx-course-ds', true)
    expect(
      findButton(
        allNodes(root).find(
          (node) => node.props['aria-label'] === '学习情况统计范围',
        )!,
        '含子知识点',
      ).props['aria-pressed'],
    ).toBe(true)
  })

  it('支持图例折叠、选中节点详情联动，关闭后清除数据并恢复原图层', async () => {
    storage.set('kgn:graph:mastery-layer', '1')
    const root = await mountView()
    expect(checkboxFor(root, '学习情况').checked).toBe(true)
    expect(masteryApiMock.getCourseMastery).toHaveBeenCalledWith('fx-course-ds', false)
    expect(canvasNode(root).props.masteryByPoint).toBeTruthy()

    const legendToggle = findButton(root, '图例')
    expect(legendToggle.props['aria-expanded']).toBe(true)
    tap(legendToggle)
    await flush(2)
    expect(
      allNodes(root).some((node) => node.props['aria-label'] === '学习状态图例'),
    ).toBe(false)
    expect(findButton(root, '图例').props['aria-expanded']).toBe(false)

    const selectButton = allNodes(root).find((node) =>
      String(node.props.class ?? '').includes('stub-select-linked'),
    )
    expect(selectButton).toBeDefined()
    tap(selectButton!)
    await flush(6)
    expect(useGraphStore().selectedPointId).toBe('fx-kp-linked')
    expect(masteryApiMock.getPointMasteryDetail).toHaveBeenCalledWith(
      'fx-kp-linked',
      false,
    )

    const toggle = checkboxFor(root, '学习情况')
    changeCheckbox(toggle, false)
    await flush(6)
    expect(storage.get('kgn:graph:mastery-layer')).toBe('0')
    expect(useMasteryStore().courseView).toBeNull()
    expect(useMasteryStore().detail).toBeNull()
    expect(canvasNode(root).props.masteryByPoint ?? null).toBeNull()
    expect(textOf(root)).not.toContain('学习状态图例')
    // 原图谱节点与关联筛选仍保留
    expect(textOf(root)).toContain('相关')
    expect(textOf(root)).toContain('知识点')
  })

  it('展示加载中状态，课程掌握度失败只影响图层并可重试，空数据不报错', async () => {
    const pending = deferred<CourseMasteryView>()
    masteryApiMock.getCourseMastery.mockReset()
    masteryApiMock.getCourseMastery.mockReturnValueOnce(pending.promise)
    const root = await mountView()

    changeCheckbox(checkboxFor(root, '学习情况'), true)
    await flush(2)
    expect(textOf(root)).toContain('学习情况加载中…')

    pending.reject(new Error('MASTERY_QUERY_FAILED: 学习情况查询失败'))
    await flush(6)
    expect(textOf(root)).toContain('学习情况加载失败')
    expect(textOf(root)).toContain('重试')
    expect(canvasNode(root)).toBeDefined()
    expect(textOf(root)).toContain('数据结构')

    masteryApiMock.getCourseMastery.mockResolvedValueOnce(makeCourseView('direct', []))
    tap(findButton(root, '重试'))
    await flush(6)
    expect(textOf(root)).not.toContain('学习情况加载失败')
    expect(useMasteryStore().courseError).toBeNull()
    expect(canvasNode(root).props.masteryByPoint).toEqual({})
  })

  it('掌握度修订号变化时重新拉取课程掌握度与已选知识点详情', async () => {
    storage.set('kgn:graph:mastery-layer', '1')
    const root = await mountView()
    const selectButton = allNodes(root).find((node) =>
      String(node.props.class ?? '').includes('stub-select-linked'),
    )
    tap(selectButton!)
    await flush(6)
    masteryApiMock.getCourseMastery.mockClear()
    masteryApiMock.getPointMasteryDetail.mockClear()

    useMasteryStore().invalidate()
    await flush(6)
    expect(masteryApiMock.getCourseMastery).toHaveBeenCalledWith('fx-course-ds', false)
    expect(masteryApiMock.getPointMasteryDetail).toHaveBeenCalledWith(
      'fx-kp-linked',
      false,
    )
  })
})
