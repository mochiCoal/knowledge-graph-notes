// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'
import { createPinia, setActivePinia } from 'pinia'

const listKnowledgePointsMock = vi.hoisted(() => vi.fn())
const loadSubtreePreviewMock = vi.hoisted(() => vi.fn())
const restoreSubtreeMock = vi.hoisted(() => vi.fn())

vi.mock('@/services/notes', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/notes')>()
  return {
    ...actual,
    notesApi: { ...actual.notesApi, listKnowledgePoints: listKnowledgePointsMock },
  }
})

vi.mock('@/stores/trash', () => ({
  useTrashStore: () => ({
    actionError: '',
    loadSubtreePreview: loadSubtreePreviewMock,
    restoreSubtree: restoreSubtreeMock,
  }),
}))

vi.mock('@/components/common/BaseModal.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'BaseModalStub',
      props: { open: Boolean, title: String, width: Number },
      emits: ['close'],
      setup(props, { slots }) {
        return () =>
          props.open
            ? h('div', { class: 'mock-modal' }, [
                h('h2', props.title),
                slots.default?.(),
                slots.footer?.(),
              ])
            : null
      },
    }),
  }
})

import { defineComponent, h, reactive } from 'vue'
import TrashSubtreeRestoreDialog from '../TrashSubtreeRestoreDialog.vue'
import type { KnowledgePoint, TrashSubtreeItem, TrashSubtreeRestorePreview } from '@/types'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  value?: string
  checked?: boolean
  listeners: Record<string, Array<(event: unknown) => void>>
  addEventListener: (name: string, handler: (event: unknown) => void) => void
  removeEventListener: (name: string, handler: (event: unknown) => void) => void
  getRootNode: () => null
}

function createFakeNode(type: string, text = ''): FakeNode {
  return {
    type,
    props: {},
    children: [],
    parent: null,
    text,
    listeners: {},
    addEventListener(name, handler) {
      ;(this.listeners[name] ??= []).push(handler)
    },
    removeEventListener(name, handler) {
      const list = this.listeners[name]
      if (!list) return
      const index = list.indexOf(handler)
      if (index >= 0) list.splice(index, 1)
    },
    getRootNode() {
      return null
    },
  }
}

const renderer = createRenderer<FakeNode, FakeNode>({
  patchProp(el, key, _prev, next) {
    el.props[key] = next
    if (key === 'value') el.value = String(next ?? '')
    if (key === 'checked') el.checked = Boolean(next)
  },
  insert(child, parent, anchor) {
    child.parent = parent
    if (anchor) {
      const index = parent.children.indexOf(anchor)
      if (index >= 0) {
        parent.children.splice(index, 0, child)
        return
      }
    }
    parent.children.push(child)
  },
  remove(child) {
    const parent = child.parent
    if (!parent) return
    const index = parent.children.indexOf(child)
    if (index >= 0) parent.children.splice(index, 1)
    child.parent = null
  },
  createElement(type) {
    return createFakeNode(type)
  },
  createText(text) {
    return createFakeNode('#text', text)
  },
  createComment(text) {
    return createFakeNode('#comment', text)
  },
  setText(node, text) {
    node.text = text
  },
  setElementText(node, text) {
    node.children = []
    node.text = text
  },
  parentNode(node) {
    return node.parent
  },
  nextSibling(node) {
    const parent = node.parent
    if (!parent) return null
    const index = parent.children.indexOf(node)
    return parent.children[index + 1] ?? null
  },
  querySelector() {
    return null
  },
  setScopeId(el, id) {
    el.props[id] = true
  },
  cloneNode(node) {
    return { ...node, props: { ...node.props }, children: [], parent: null, listeners: {} }
  },
  insertStaticContent(_content, parent, anchor) {
    const node = createFakeNode('#static')
    node.parent = parent
    if (anchor) {
      const index = parent.children.indexOf(anchor)
      if (index >= 0) {
        parent.children.splice(index, 0, node)
        return [node, node]
      }
    }
    parent.children.push(node)
    return [node, node]
  },
})

function allNodes(node: FakeNode, acc: FakeNode[] = []): FakeNode[] {
  acc.push(node)
  for (const child of node.children) allNodes(child, acc)
  return acc
}

function textOf(node: FakeNode): string {
  if (node.type === '#comment') return ''
  let text = node.text
  for (const child of node.children) text += textOf(child)
  return text
}

async function flush(): Promise<void> {
  for (let round = 0; round < 4; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function findButton(root: FakeNode, label: string): FakeNode {
  const node = allNodes(root).find(
    (item) => item.type === 'button' && textOf(item).trim() === label,
  )
  expect(node).toBeDefined()
  return node as FakeNode
}

function tap(node: FakeNode): void {
  const handler = node.props.onClick
  expect(typeof handler).toBe('function')
  ;(handler as () => void)()
}

function selectRadio(root: FakeNode, value: string): void {
  const input = allNodes(root).find(
    (item) => item.type === 'input' && item.props.type === 'radio' && item.value === value,
  )
  expect(input).toBeDefined()
  for (const other of allNodes(root)) {
    if (other.type === 'input' && other.props.type === 'radio') other.checked = false
  }
  ;(input as FakeNode).checked = true
  for (const handler of (input as FakeNode).listeners.change ?? []) {
    handler({ target: input })
  }
  for (const handler of (input as FakeNode).listeners.input ?? []) {
    handler({ target: input })
  }
}

function makeItem(overrides: Partial<TrashSubtreeItem> = {}): TrashSubtreeItem {
  return {
    batch_id: 'batch-1',
    entity_type: 'knowledge_point',
    root_id: 'kp-deleted',
    root_title: '已删除知识点',
    course_id: 'course-1',
    course_name: '数据结构',
    parent_id: 'kp-parent',
    deleted_at: '2026-12-20T00:00:00Z',
    expire_at: '2027-01-19T00:00:00Z',
    remaining_days: 28,
    note_count: 2,
    card_count: 3,
    relation_count: 2,
    ...overrides,
  }
}

function makePreview(overrides: Partial<TrashSubtreeRestorePreview> = {}): TrashSubtreeRestorePreview {
  return {
    entity_type: 'knowledge_point',
    root_id: 'kp-deleted',
    root_title: '已删除知识点',
    course_exists: true,
    original_parent_id: 'kp-parent',
    original_parent_exists: true,
    duplicate_titles: ['数组'],
    relation_total: 4,
    internal_relation_count: 1,
    external_valid_count: 2,
    missing_relation_count: 1,
    tags_missing_count: 1,
    note_count: 2,
    card_count: 3,
    ...overrides,
  }
}

function makePoint(id: string, title: string): KnowledgePoint {
  return {
    id,
    course_id: 'course-1',
    parent_id: null,
    title,
    description: '',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  }
}

describe('TrashSubtreeRestoreDialog 恢复冲突与选项', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    setActivePinia(createPinia())
    loadSubtreePreviewMock.mockReset()
    restoreSubtreeMock.mockReset()
    listKnowledgePointsMock.mockReset()
    listKnowledgePointsMock.mockResolvedValue([
      makePoint('kp-parent', '线性表'),
      makePoint('kp-other', '树'),
    ])
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
  })

  async function mountDialog(
    item: TrashSubtreeItem,
    handlers: { onRestored?: (result: unknown) => void } = {},
  ): Promise<FakeNode> {
    const state = reactive({ open: false })
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(TrashSubtreeRestoreDialog, {
            open: state.open,
            item,
            onRestored: handlers.onRestored,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    mounted.push(app)
    app.mount(root)
    await flush()
    state.open = true
    await flush()
    await flush()
    return root
  }

  it('展示预览、重名与关联提示，默认沿用原父节点与保留标题', async () => {
    loadSubtreePreviewMock.mockResolvedValueOnce(makePreview())
    const restored = vi.fn()
    restoreSubtreeMock.mockResolvedValueOnce({
      restored_points: 1,
      restored_notes: 2,
      restored_cards: 3,
      restored_relations: 3,
      skipped_relations: 1,
      renamed_root: false,
      root_id: 'kp-deleted',
    })
    const item = makeItem()
    const root = await mountDialog(item, { onRestored: restored })
    const text = textOf(root)
    expect(text).toContain('将恢复的内容')
    expect(text).toContain('原父节点仍然存在')
    expect(text).toContain('目标层级已有同名知识点：数组')
    expect(text).toContain('外部端点已不存在的关联：1 条')
    expect(text).toContain('已删除标签的关联：1 个')

    tap(findButton(root, '确认恢复'))
    await flush()
    expect(restoreSubtreeMock).toHaveBeenCalledWith(item, { onDuplicateTitle: 'keep' })
    expect(restored).toHaveBeenCalledWith(
      expect.objectContaining({ restored_points: 1, skipped_relations: 1 }),
    )
  })

  it('原父节点不存在时默认恢复为根节点，并可切换重名改名', async () => {
    loadSubtreePreviewMock.mockResolvedValueOnce(
      makePreview({ original_parent_id: null, original_parent_exists: false }),
    )
    restoreSubtreeMock.mockResolvedValueOnce({
      restored_points: 1,
      restored_notes: 2,
      restored_cards: 3,
      restored_relations: 2,
      skipped_relations: 1,
      renamed_root: true,
      root_id: 'kp-deleted',
    })
    const item = makeItem()
    const root = await mountDialog(item)
    expect(textOf(root)).toContain('原父节点为课程根节点')

    selectRadio(root, 'rename')
    selectRadio(root, 'root')
    await flush()

    tap(findButton(root, '确认恢复'))
    await flush()
    expect(restoreSubtreeMock).toHaveBeenCalledWith(item, {
      parentId: null,
      onDuplicateTitle: 'rename',
    })
  })

  it('原课程缺失时阻止恢复并提示原因', async () => {
    loadSubtreePreviewMock.mockResolvedValueOnce(
      makePreview({ course_exists: false, duplicate_titles: [] }),
    )
    const item = makeItem()
    const root = await mountDialog(item)
    const text = textOf(root)
    expect(text).toContain('原课程已不存在，无法恢复该知识点')
    const confirm = findButton(root, '确认恢复')
    expect(confirm.props.disabled).toBe(true)
    tap(confirm)
    await flush()
    expect(restoreSubtreeMock).not.toHaveBeenCalled()
  })

  it('预览加载失败展示错误与重试，课程快照无需父节点选项', async () => {
    loadSubtreePreviewMock.mockRejectedValueOnce(
      new Error('TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点'),
    )
    const item = makeItem({ entity_type: 'course', root_title: '数据结构课程' })
    const root = await mountDialog(item)
    expect(textOf(root)).toContain('原课程已不存在，无法恢复该知识点')
    expect(textOf(root)).toContain('重试')
    expect(textOf(root)).not.toContain('恢复位置')

    loadSubtreePreviewMock.mockResolvedValueOnce(
      makePreview({ entity_type: 'course', duplicate_titles: [] }),
    )
    restoreSubtreeMock.mockResolvedValueOnce({
      restored_points: 2,
      restored_notes: 2,
      restored_cards: 3,
      restored_relations: 2,
      skipped_relations: 0,
      renamed_root: false,
      root_id: 'course-1',
    })
    tap(findButton(root, '重试'))
    await flush()
    await flush()
    tap(findButton(root, '确认恢复'))
    await flush()
    expect(restoreSubtreeMock).toHaveBeenCalledWith(item, { onDuplicateTitle: 'keep' })
  })
})
