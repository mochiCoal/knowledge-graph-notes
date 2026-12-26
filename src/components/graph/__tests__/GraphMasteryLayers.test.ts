// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h, reactive } from 'vue'
import GraphNode from '../GraphNode.vue'
import GraphCanvas from '../GraphCanvas.vue'
import { useGraphStore } from '@/stores/graph'
import { GRAPH_STYLE_OPTIONS } from '@/utils/graphStyle'
import type { GraphNodeData, GraphPoint, RelationDetail } from '@/types'
import type { MasterySummary, MasteryStatus } from '@/types/mastery'
import {
  allNodes,
  createFakeNode,
  flush,
  renderer,
  textOf,
  type FakeNode,
} from '@/test/webNodeRenderer'

const fitViewMock = vi.hoisted(() => vi.fn())
const updateNodeDataMock = vi.hoisted(() => vi.fn())

vi.mock('@vue-flow/core', async () => {
  const { defineComponent, h: render } = await import('vue')
  return {
    VueFlow: defineComponent({
      name: 'VueFlowStub',
      props: { nodes: { type: Array, default: () => [] }, edges: { type: Array, default: () => [] } },
      setup(props, { slots }) {
        return () =>
          render(
            'div',
            { class: 'vue-flow-stub', flowNodes: props.nodes, flowEdges: props.edges },
            slots.default?.(),
          )
      },
    }),
    Panel: defineComponent({
      name: 'PanelStub',
      setup(_props, { slots }) {
        return () => render('div', { class: 'panel-stub' }, slots.default?.())
      },
    }),
    Handle: defineComponent({
      name: 'HandleStub',
      setup() {
        return () => null
      },
    }),
    Position: { Left: 'left', Right: 'right' },
    MarkerType: { ArrowClosed: 'arrowclosed' },
    useVueFlow: () => ({ fitView: fitViewMock, updateNodeData: updateNodeDataMock }),
  }
})

vi.mock('@vue-flow/background', async () => {
  const { defineComponent } = await import('vue')
  return {
    Background: defineComponent({
      name: 'BackgroundStub',
      setup() {
        return () => null
      },
    }),
  }
})

vi.mock('@vue-flow/controls', async () => {
  const { defineComponent } = await import('vue')
  return {
    Controls: defineComponent({
      name: 'ControlsStub',
      setup() {
        return () => null
      },
    }),
  }
})

function makePoint(
  id: string,
  title: string,
  overrides: Partial<GraphPoint> = {},
): GraphPoint {
  return {
    id,
    course_id: 'fx-course-ds',
    parent_id: null,
    title,
    description: '',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    depth: 0,
    child_count: 0,
    note_count: 1,
    ...overrides,
  }
}

function makeMastery(
  pointId: string,
  status: MasteryStatus,
  overrides: Partial<MasterySummary> = {},
): MasterySummary {
  return {
    point_id: pointId,
    course_id: 'fx-course-ds',
    parent_id: 'fx-kp-linear',
    title: '双向链表',
    depth: 1,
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

function makeRelation(): RelationDetail {
  return {
    id: 'fx-rel-linked-array',
    source_id: 'fx-kp-linked',
    target_id: 'fx-kp-array',
    relation_type: 'related',
    description: '',
    created_at: '2026-12-01T00:00:00Z',
    source_title: '双向链表',
    target_title: '数组',
    source_course_id: 'fx-course-ds',
    source_course_name: '数据结构',
    target_course_id: 'fx-course-ds',
    target_course_name: '数据结构',
    relation_label: '相关',
    relation_color: '#2563eb',
    directed: false,
  }
}

describe('GraphNode 掌握度徽标与无障碍标签', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    setActivePinia(createPinia())
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
  })

  function mountNode(data: GraphNodeData): FakeNode {
    const root = createFakeNode('root')
    const app = renderer.createApp(
      defineComponent({
        setup() {
          return () =>
            h(GraphNode as never, {
              id: data.point.id,
              type: 'knowledge',
              data,
              selected: false,
              dragging: false,
              connectable: false,
              events: {},
            })
        },
      }),
    )
    mounted.push(app)
    app.mount(root)
    return root
  }

  it('有掌握度时展示状态短标签、完整 aria-label 与状态色调类', async () => {
    const summary = makeMastery('fx-kp-linked', 'needs_consolidation')
    const root = mountNode({
      point: makePoint('fx-kp-linked', '双向链表', { parent_id: 'fx-kp-linear', depth: 1 }),
      relationCount: 0,
      scope: null,
      pathLabel: '线性表 › 双向链表',
      mastery: summary,
    })
    await flush(2)

    const node = allNodes(root).find((item) =>
      String(item.props.class ?? '')
        .split(/\s+/)
        .includes('graph-node'),
    )
    expect(node).toBeDefined()
    const expectedLabel =
      '双向链表：学习情况「需要巩固」；活跃卡片 3 张，到期 0 张，累计复习 8 次，近 7 天复习 7 次、忘记 2 次（28.6%）'
    expect(node?.props['aria-label']).toBe(expectedLabel)

    const badges = allNodes(root).filter((item) =>
      String(item.props.class ?? '')
        .split(/\s+/)
        .includes('graph-node__mastery'),
    )
    expect(badges).toHaveLength(1)
    expect(badges[0]?.props.class).toContain('graph-node__mastery--danger')
    expect(badges[0]?.props.title).toBe(expectedLabel)
    expect(badges[0]?.props['aria-label']).toBe(expectedLabel)
    expect(textOf(badges[0]!)).toContain('巩固')
  })

  it('不同样式都保留学习状态、同名区分和完整路径，只有卡片显示统计', async () => {
    const root = mountNode({
      point: makePoint('fx-kp-linked', '双向链表', { depth: 1 }),
      relationCount: 2,
      scope: '线性表 #1',
      pathLabel: '线性表 › 双向链表',
      mastery: makeMastery('fx-kp-linked', 'needs_consolidation'),
    })
    const graph = useGraphStore()
    for (const style of GRAPH_STYLE_OPTIONS) {
      graph.setStyleMode(style)
      await flush(2)
      const node = allNodes(root).find((item) => item.props['data-style'] === style)
      expect(node?.props.title).toBe('线性表 › 双向链表')
      expect(textOf(root)).toContain('巩固')
      expect(textOf(root)).toContain('线性表 #1')
      expect(textOf(root).includes('子项')).toBe(style === 'card')
    }
  })

  it('图层关闭（mastery 为空）时不渲染徽标并回退原路径标签', async () => {
    const root = mountNode({
      point: makePoint('fx-kp-linked', '双向链表', { depth: 1 }),
      relationCount: 2,
      scope: null,
      pathLabel: '线性表 › 双向链表',
      mastery: null,
    })
    await flush(2)

    const node = allNodes(root).find((item) =>
      String(item.props.class ?? '')
        .split(/\s+/)
        .includes('graph-node'),
    )
    expect(node?.props['aria-label']).toBe('线性表 › 双向链表')
    const masteryBadge = allNodes(root).find((item) =>
      String(item.props.class ?? '')
        .split(/\s+/)
        .includes('graph-node__mastery'),
    )
    expect(masteryBadge).toBeUndefined()
    // 原有语义关联计数徽标不受影响
    expect(textOf(root)).toContain('2')
  })

  it('五种状态使用对应短标签与色调类', async () => {
    const expected: Record<MasteryStatus, { short: string; tone: string }> = {
      no_cards: { short: '尚无卡片', tone: 'muted' },
      insufficient: { short: '数据不足', tone: 'accent' },
      stable: { short: '稳定', tone: 'success' },
      due: { short: '待复习', tone: 'warning' },
      needs_consolidation: { short: '巩固', tone: 'danger' },
    }
    for (const [status, meta] of Object.entries(expected) as Array<
      [MasteryStatus, { short: string; tone: string }]
    >) {
      const root = mountNode({
        point: makePoint(`kp-${status}`, '节点'),
        relationCount: 0,
        scope: null,
        pathLabel: '节点',
        mastery: makeMastery(`kp-${status}`, status, { title: '节点' }),
      })
      await flush(2)
      const badge = allNodes(root).find((item) =>
        String(item.props.class ?? '')
          .split(/\s+/)
          .includes('graph-node__mastery'),
      )
      expect(badge, status).toBeDefined()
      expect(badge?.props.class).toContain(`graph-node__mastery--${meta.tone}`)
      expect(textOf(badge!)).toContain(meta.short)
    }
  })
})

describe('GraphCanvas 掌握度数据更新不重排、不改关联边颜色', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    setActivePinia(createPinia())
    fitViewMock.mockReset()
    vi.stubGlobal('window', {
      setTimeout: (handler: TimerHandler, timeout?: number) =>
        globalThis.setTimeout(handler, timeout) as unknown as number,
      clearTimeout: (handle: number) => globalThis.clearTimeout(handle),
    })
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  it('仅更新节点 mastery 数据，节点位置与关系边样式保持不变；清空后移除徽标数据', async () => {
    const points = [
      makePoint('fx-kp-linked', '双向链表'),
      makePoint('fx-kp-array', '数组', { depth: 1 }),
    ]
    const relations = [makeRelation()]
    const state = reactive<{
      masteryByPoint: Record<string, MasterySummary> | null
    }>({
      masteryByPoint: {
        'fx-kp-linked': makeMastery('fx-kp-linked', 'needs_consolidation'),
      },
    })
    const root = createFakeNode('root')
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(GraphCanvas as never, {
            points,
            relations,
            layout: 'hierarchy',
            showHierarchyEdges: true,
            showEdgeLabels: false,
            selectedId: null,
            focusIds: null,
            masteryByPoint: state.masteryByPoint,
          })
      },
    })
    const app = renderer.createApp(Wrapper)
    mounted.push(app)
    app.mount(root)
    await flush(2)

    const flow = () =>
      allNodes(root).find((item) =>
        String(item.props.class ?? '')
          .split(/\s+/)
          .includes('vue-flow-stub'),
      )
    const initialNodes = flow()?.props.flowNodes as Array<{
      id: string
      position: { x: number; y: number }
      data: GraphNodeData
    }>
    const initialEdges = flow()?.props.flowEdges as Array<{
      id: string
      style?: Record<string, unknown>
      markerEnd?: unknown
    }>
    expect(initialNodes).toHaveLength(2)
    const linked = initialNodes.find((node) => node.id === 'fx-kp-linked')
    const array = initialNodes.find((node) => node.id === 'fx-kp-array')
    expect(linked?.data.mastery?.status).toBe('needs_consolidation')
    expect(array?.data.mastery ?? null).toBeNull()

    const relationEdge = initialEdges.find((edge) => edge.id === 'relation:fx-rel-linked-array')
    expect(relationEdge?.style?.stroke).toBe('#2563eb')
    const positionsBefore = initialNodes.map((node) => ({ id: node.id, ...node.position }))
    const edgeStyleBefore = { ...(relationEdge?.style ?? {}) }
    const edgeMarkerBefore = relationEdge?.markerEnd

    // 掌握度更新：不触发重新布局，不覆盖关联边颜色
    updateNodeDataMock.mockClear()
    state.masteryByPoint = {
      'fx-kp-linked': makeMastery('fx-kp-linked', 'stable'),
      'fx-kp-array': makeMastery('fx-kp-array', 'due', {
        parent_id: null,
        title: '数组',
        depth: 1,
      }),
    }
    await flush(2)

    const updatedNodes = flow()?.props.flowNodes as typeof initialNodes
    const updatedEdges = flow()?.props.flowEdges as typeof initialEdges
    expect(updatedNodes.map((node) => ({ id: node.id, ...node.position }))).toEqual(
      positionsBefore,
    )
    expect(updatedNodes.find((node) => node.id === 'fx-kp-linked')?.data.mastery?.status).toBe(
      'stable',
    )
    expect(updatedNodes.find((node) => node.id === 'fx-kp-array')?.data.mastery?.status).toBe('due')
    expect(updateNodeDataMock).toHaveBeenCalledWith('fx-kp-linked', {
      mastery: expect.objectContaining({ status: 'stable' }),
    })
    expect(updateNodeDataMock).toHaveBeenCalledWith('fx-kp-array', {
      mastery: expect.objectContaining({ status: 'due' }),
    })
    const updatedRelationEdge = updatedEdges.find(
      (edge) => edge.id === 'relation:fx-rel-linked-array',
    )
    expect(updatedRelationEdge?.style).toEqual(edgeStyleBefore)
    expect(updatedRelationEdge?.markerEnd).toEqual(edgeMarkerBefore)

    // 关闭图层：清空 mastery，布局与关系边保持
    state.masteryByPoint = null
    await flush(2)
    const clearedNodes = flow()?.props.flowNodes as typeof initialNodes
    expect(clearedNodes.every((node) => (node.data.mastery ?? null) === null)).toBe(true)
    expect(updateNodeDataMock).toHaveBeenCalledWith('fx-kp-linked', { mastery: null })
    expect(updateNodeDataMock).toHaveBeenCalledWith('fx-kp-array', { mastery: null })
    expect(clearedNodes.map((node) => ({ id: node.id, ...node.position }))).toEqual(
      positionsBefore,
    )
    expect(
      (flow()?.props.flowEdges as typeof initialEdges).find(
        (edge) => edge.id === 'relation:fx-rel-linked-array',
      )?.style,
    ).toEqual(edgeStyleBefore)
  })
})
