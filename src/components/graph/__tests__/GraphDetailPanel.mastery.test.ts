// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h } from 'vue'
import GraphDetailPanel from '../GraphDetailPanel.vue'
import { useGraphStore } from '@/stores/graph'
import { useMasteryStore } from '@/stores/mastery'
import type { Course, KnowledgePointNode, RelationDetail, RelationType } from '@/types'
import type {
  MasteryCardItem,
  MasteryDailyPoint,
  MasteryStatus,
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

const routerMock = vi.hoisted(() => ({
  push: vi.fn(),
  replace: vi.fn(),
}))
const notesApiMock = vi.hoisted(() => ({
  listPointNotes: vi.fn(),
}))
const masteryApiMock = vi.hoisted(() => ({
  getCourseMastery: vi.fn(),
  getPointMasteryDetail: vi.fn(),
}))

vi.mock('vue-router', () => ({
  useRoute: () => ({ query: {} }),
  useRouter: () => routerMock,
}))

vi.mock('@/services/notes', () => ({ notesApi: notesApiMock }))

vi.mock('@/services/mastery', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/mastery')>()
  return { ...actual, masteryApi: masteryApiMock }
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
  status: MasteryStatus,
  overrides: Partial<MasterySummary> = {},
): MasterySummary {
  return {
    point_id: 'fx-kp-linked',
    course_id: 'fx-course-ds',
    parent_id: 'fx-kp-linear',
    title: '双向链表',
    depth: 1,
    status,
    evidence: {
      active_card_count: 3,
      due_card_count: status === 'due' ? 2 : 0,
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

function makeDaily(): MasteryDailyPoint[] {
  const totals = [1, 0, 2, 3, 4, 1, 2]
  const again = [0, 0, 1, 1, 2, 0, 1]
  return totals.map((total, index) => ({
    day_key: `2026-12-${String(15 + index).padStart(2, '0')}`,
    total,
    again: again[index] ?? 0,
  }))
}

function makeCard(overrides: Partial<MasteryCardItem> = {}): MasteryCardItem {
  return {
    card_id: 'fx-card-1',
    note_id: 'fx-note-a',
    knowledge_point_id: 'fx-kp-linked',
    knowledge_point_title: '双向链表',
    note_title: '链表笔记（旧版）',
    front_md: '双向链表的插入删除复杂度？',
    phase: 'review',
    due_at: '2026-12-20T00:00:00Z',
    recent_again_count: 2,
    recent_reviews: 3,
    total_reviews: 5,
    last_reviewed_at: '2026-12-20T02:00:00Z',
    ...overrides,
  }
}

function makeDetail(
  status: MasteryStatus = 'needs_consolidation',
  options: {
    scope?: 'direct' | 'subtree'
    weakCards?: MasteryCardItem[]
    dueCards?: MasteryCardItem[]
    daily?: MasteryDailyPoint[]
    summary?: Partial<MasterySummary>
  } = {},
): PointMasteryDetailView {
  return {
    summary: makeSummary(status, options.summary),
    scope: options.scope ?? 'direct',
    thresholds,
    computed_at: '2026-12-21T02:00:00Z',
    daily: options.daily ?? makeDaily(),
    weak_cards: options.weakCards ?? [],
    due_cards: options.dueCards ?? [],
  }
}

const course: Course = {
  id: 'fx-course-ds',
  name: '数据结构',
  description: '基础数据结构',
  created_at: '2026-12-01T00:00:00Z',
  updated_at: '2026-12-01T00:00:00Z',
  knowledge_point_count: 2,
  note_count: 1,
}

const relationType: RelationType = {
  id: 'related',
  label: '相关',
  color: '#2563eb',
  directed: false,
  description: '',
  is_builtin: true,
  sort_order: 0,
  usage_count: 1,
  created_at: '2026-12-01T00:00:00Z',
}

const relation: RelationDetail = {
  id: 'fx-rel-1',
  source_id: 'fx-kp-linked',
  target_id: 'fx-kp-linear',
  relation_type: 'related',
  description: '',
  created_at: '2026-12-01T00:00:00Z',
  source_title: '双向链表',
  target_title: '线性表',
  source_course_id: 'fx-course-ds',
  source_course_name: '数据结构',
  target_course_id: 'fx-course-ds',
  target_course_name: '数据结构',
  relation_label: '相关',
  relation_color: '#2563eb',
  directed: false,
}

function seedGraph(): void {
  const graph = useGraphStore()
  const tree: KnowledgePointNode[] = [
    {
      id: 'fx-kp-linear',
      course_id: 'fx-course-ds',
      parent_id: null,
      title: '线性表',
      description: '线性结构',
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
          description: '双向链表描述',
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
  graph.courses = [course]
  graph.activeCourseId = 'fx-course-ds'
  graph.tree = tree
  graph.relations = [relation]
  graph.types = [relationType]
  graph.activeTypeIds = ['related']
  graph.selectedPointId = 'fx-kp-linked'
}

describe('GraphDetailPanel 学习情况证据、追溯与跳转', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    setActivePinia(createPinia())
    routerMock.push.mockReset()
    routerMock.replace.mockReset()
    notesApiMock.listPointNotes.mockReset()
    masteryApiMock.getCourseMastery.mockReset()
    masteryApiMock.getPointMasteryDetail.mockReset()
    notesApiMock.listPointNotes.mockResolvedValue([
      ['fx-note-a', '链表笔记（旧版）'],
      ['fx-note-b', '链表笔记（新版）'],
    ])
    seedGraph()
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
  })

  async function mountPanel(): Promise<FakeNode> {
    const root = createFakeNode('root')
    const app = renderer.createApp(GraphDetailPanel)
    app.component('RouterLink', RouterLinkStub)
    mounted.push(app)
    app.mount(root)
    await flush(4)
    return root
  }

  function links(root: FakeNode): FakeNode[] {
    return allNodes(root).filter(
      (node) =>
        node.type === 'a' &&
        String(node.props.class ?? '')
          .split(/\s+/)
          .includes('router-link'),
    )
  }

  function linkTo(root: FakeNode, label: string): Record<string, unknown> {
    const link = links(root).find((node) => textOf(node).includes(label))
    expect(link, `未找到链接：${label}`).toBeDefined()
    return link!.props.to as Record<string, unknown>
  }

  function masterySection(root: FakeNode): FakeNode | undefined {
    return allNodes(root).find((node) => node.props['aria-label'] === '学习情况')
  }

  function cardNodes(root: FakeNode, listLabel: string): FakeNode[] {
    const list = allNodes(root).find((node) => node.props['aria-label'] === listLabel)
    expect(list, `未找到列表：${listLabel}`).toBeDefined()
    return allNodes(list!).filter((node) =>
      String(node.props.class ?? '')
        .split(/\s+/)
        .includes('graph-mastery__card'),
    )
  }

  it('需要巩固：展示证据、规则、7 天趋势、错卡与到期卡片，且可回看原文与进入范围队列', async () => {
    const longFront = `  第一行\n第二行 ${'长文本描述'.repeat(30)} `
    const weakCards = [
      makeCard({
        card_id: 'fx-card-weak-1',
        note_id: 'fx-note-a',
        front_md: longFront,
        recent_again_count: 3,
      }),
      makeCard({
        card_id: 'fx-card-weak-2',
        note_id: 'fx-note-stale',
        knowledge_point_title: '线性表',
        note_title: '',
        front_md: '线性表的顺序存储特点？',
        recent_again_count: 2,
      }),
    ]
    const dueCards = [
      makeCard({
        card_id: 'fx-card-due-1',
        note_id: 'fx-note-b',
        note_title: '链表笔记（新版）',
        front_md: '循环链表判空条件？',
      }),
      makeCard({
        card_id: 'fx-card-due-2',
        note_id: 'fx-note-a',
        front_md: '双向链表删除节点步骤？',
      }),
    ]
    const mastery = useMasteryStore()
    mastery.layerEnabled = true
    mastery.includeDescendants = true
    mastery.detail = makeDetail('needs_consolidation', {
      scope: 'subtree',
      weakCards,
      dueCards,
    })
    mastery.courseView = {
      course_id: 'fx-course-ds',
      scope: 'subtree',
      window_days: 7,
      thresholds,
      computed_at: '2026-12-21T02:00:00Z',
      points: [mastery.detail.summary],
    }

    const root = await mountPanel()
    const section = masterySection(root)
    expect(section).toBeDefined()
    const sectionText = textOf(section!)
    expect(sectionText).toContain('学习情况')
    expect(sectionText).toContain('含子知识点')
    expect(sectionText).toContain('需要巩固')
    expect(sectionText).toContain('2026-12-15 ~ 2026-12-21')
    expect(sectionText).toContain('活跃卡片')
    expect(sectionText).toContain('3 张')
    expect(sectionText).toContain('到期卡片')
    expect(sectionText).toContain('近 7 天复习')
    expect(sectionText).toContain('7 次')
    expect(sectionText).toContain('近 7 天忘记')
    expect(sectionText).toContain('2 次')
    expect(sectionText).toContain('28.6%')
    expect(sectionText).toContain('累计复习')
    expect(sectionText).toContain('8 次')
    expect(sectionText).toContain('判定规则：近 7 天忘记 ≥2 次且占比 ≥25%，或忘记 ≥3 次')

    // 7 天趋势：完整 7 根柱，含复习/忘记提示
    const trend = allNodes(root).find(
      (node) => node.props['aria-label'] === '近 7 天复习趋势',
    )
    expect(trend).toBeDefined()
    const days = allNodes(trend!).filter((node) =>
      String(node.props.class ?? '')
        .split(/\s+/)
        .includes('graph-mastery__day'),
    )
    expect(days).toHaveLength(7)
    expect(days[4]?.props.title).toBe('2026-12-19：复习 4 次，忘记 2 次')

    // 错卡列表默认折叠，点击后展开且不重复计入到期列表
    const weakButton = findButton(section!, '查看错卡')
    expect(weakButton.props['aria-expanded']).toBe(false)
    expect(
      allNodes(root).some((node) => node.props['aria-label'] === '近 7 天错卡'),
    ).toBe(false)
    tap(weakButton)
    await flush(2)
    expect(findButton(section!, '查看错卡').props['aria-expanded']).toBe(true)
    const weakList = allNodes(root).find(
      (node) => node.props['aria-label'] === '近 7 天错卡',
    )
    expect(weakList).toBeDefined()
    expect(textOf(weakList!)).toContain('近 7 天错卡（2）')
    expect(cardNodes(root, '近 7 天错卡')).toHaveLength(2)
    expect(cardNodes(root, '到期卡片')).toHaveLength(2)
    // 错卡与到期卡片是独立列表，展示各自条目，不重复渲染同一卡片条目
    expect(
      allNodes(root)
        .filter((node) =>
          String(node.props.class ?? '')
            .split(/\s+/)
            .includes('graph-mastery__card'),
        )
        .map((node) => textOf(node))
        .filter((text) => text.includes('线性表的顺序存储特点？')),
    ).toHaveLength(1)

    const weakItems = cardNodes(root, '近 7 天错卡')
    const firstWeakText = textOf(weakItems[0]!)
    expect(firstWeakText).toContain('第一行 第二行')
    expect(firstWeakText).toContain('…')
    expect(firstWeakText).toContain('忘记 3 次 · 链表笔记（旧版）')
    const secondWeakText = textOf(weakItems[1]!)
    expect(secondWeakText).toContain('线性表的顺序存储特点？')
    expect(secondWeakText).toContain('忘记 2 次 · 线性表')

    const dueText = textOf(cardNodes(root, '到期卡片')[0]!)
    expect(dueText).toContain('循环链表判空条件？')
    expect(dueText).toContain('链表笔记（新版）')

    // 范围与全部卡片链接
    expect(linkTo(root, '进入复习队列')).toEqual({
      name: 'review',
      query: { tab: 'today', point: 'fx-kp-linked', scope: 'subtree' },
    })
    expect(linkTo(root, '查看全部卡片')).toEqual({
      name: 'review',
      query: { tab: 'cards', course: 'fx-course-ds', point: 'fx-kp-linked' },
    })
    const dueReviewLink = links(root).find((node) => textOf(node).includes('复习此卡'))
    expect(dueReviewLink?.props.to).toEqual({
      name: 'review',
      query: { tab: 'today', point: 'fx-kp-linked', scope: 'direct' },
    })

    // 回看原文：定位到原笔记（精确匹配 card.note_id）
    tap(findButton(cardNodes(root, '近 7 天错卡')[0]!, '回看原文'))
    await flush(4)
    expect(notesApiMock.listPointNotes).toHaveBeenCalledWith('fx-kp-linked')
    expect(routerMock.push).toHaveBeenCalledWith({
      name: 'notes',
      query: { point: 'fx-kp-linked', note: 'fx-note-a' },
    })

    // 迟到/失效笔记不跳转
    routerMock.push.mockClear()
    tap(findButton(cardNodes(root, '近 7 天错卡')[1]!, '回看原文'))
    await flush(4)
    expect(notesApiMock.listPointNotes).toHaveBeenLastCalledWith('fx-kp-linked')
    expect(routerMock.push).not.toHaveBeenCalled()
  })

  it('五种状态展示对应的操作路径', async () => {
    const expected: Record<
      MasteryStatus,
      { label: string; actions: string[]; scoped: boolean }
    > = {
      no_cards: { label: '尚无卡片', actions: ['从笔记制卡'], scoped: false },
      insufficient: { label: '数据不足', actions: ['开始学习'], scoped: true },
      due: { label: '待复习', actions: ['进入复习队列'], scoped: true },
      needs_consolidation: {
        label: '需要巩固',
        actions: ['查看错卡', '进入复习队列'],
        scoped: true,
      },
      stable: { label: '表现稳定', actions: ['查看趋势', '继续学习'], scoped: true },
    }

    for (const [status, meta] of Object.entries(expected) as Array<
      [MasteryStatus, { label: string; actions: string[]; scoped: boolean }]
    >) {
      const mastery = useMasteryStore()
      mastery.layerEnabled = true
      mastery.includeDescendants = false
      mastery.detail = makeDetail(status)
      mastery.courseView = null
      const root = await mountPanel()
      const section = masterySection(root)
      expect(section, status).toBeDefined()
      expect(textOf(section!)).toContain(meta.label)
      for (const action of meta.actions) {
        if (action === '查看错卡' || action === '查看趋势') {
          expect(findButton(section!, action), `${status}:${action}`).toBeDefined()
        } else {
          const to = linkTo(root, action)
          if (status === 'no_cards') {
            expect(to).toEqual({ name: 'notes', query: { point: 'fx-kp-linked' } })
          } else {
            expect(to).toEqual({
              name: 'review',
              query: { tab: 'today', point: 'fx-kp-linked', scope: 'direct' },
            })
          }
        }
      }
      expect(meta.scoped).toBe(status !== 'no_cards')
      expect(linkTo(root, '查看全部卡片')).toEqual({
        name: 'review',
        query: { tab: 'cards', course: 'fx-course-ds', point: 'fx-kp-linked' },
      })
      // 非需要巩固状态不展示错卡按钮/列表
      expect(
        allNodes(root).some((node) => node.props['aria-label'] === '近 7 天错卡'),
      ).toBe(false)
      if (status === 'stable') {
        tap(findButton(section!, '查看趋势'))
        await flush(1)
      }
      while (mounted.length > 0) mounted.pop()?.unmount()
    }
  })

  it('详情错误可重试、加载中、无数据与关闭图层时保护原详情', async () => {
    const mastery = useMasteryStore()
    mastery.layerEnabled = true
    mastery.includeDescendants = false
    mastery.detail = null
    mastery.detailError = '学习情况加载失败，请稍后重试'
    masteryApiMock.getPointMasteryDetail.mockResolvedValueOnce(makeDetail('stable'))
    let root = await mountPanel()
    let section = masterySection(root)
    expect(textOf(section!)).toContain('学习情况加载失败，请稍后重试')
    tap(findButton(section!, '重试'))
    await flush(4)
    expect(masteryApiMock.getPointMasteryDetail).toHaveBeenCalledWith(
      'fx-kp-linked',
      false,
    )
    expect(mastery.detailError).toBeNull()
    expect(textOf(masterySection(root)!)).toContain('表现稳定')
    while (mounted.length > 0) mounted.pop()?.unmount()

    // 加载中
    mastery.detail = null
    mastery.isLoadingDetail = true
    root = await mountPanel()
    expect(textOf(masterySection(root)!)).toContain('正在加载学习情况…')
    while (mounted.length > 0) mounted.pop()?.unmount()

    // 无数据（含错位详情不作为当前节点摘要）
    mastery.isLoadingDetail = false
    mastery.detail = makeDetail('stable', { summary: { point_id: 'fx-kp-other' } })
    root = await mountPanel()
    section = masterySection(root)
    expect(textOf(section!)).toContain('暂无该知识点的学习情况数据。')
    expect(
      allNodes(root).some((node) => textOf(node).includes('开始学习')),
    ).toBe(false)
    while (mounted.length > 0) mounted.pop()?.unmount()

    // 关闭图层：隐藏学习情况但保留原有关联与快捷操作
    useMasteryStore().layerEnabled = false
    root = await mountPanel()
    expect(masterySection(root)).toBeUndefined()
    expect(textOf(root)).toContain('线性表')
    expect(textOf(root)).toContain('管理知识点关联')
    expect(linkTo(root, '在笔记中打开')).toEqual({
      name: 'notes',
      query: { point: 'fx-kp-linked' },
    })
  })
})
