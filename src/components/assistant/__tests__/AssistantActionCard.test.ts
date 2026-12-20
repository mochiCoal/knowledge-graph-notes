// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, reactive } from 'vue'
import { createRenderer } from '@vue/runtime-core'
import AssistantActionCard from '../AssistantActionCard.vue'
import type { ChatAction, ChatActionStatus } from '@/types/assistant'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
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

function classText(node: FakeNode): string {
  return JSON.stringify(node.props.class ?? '')
}

function findButton(root: FakeNode, label: string): FakeNode {
  const match = allNodes(root).find(
    (node) => node.type === 'button' && textOf(node).trim() === label,
  )
  expect(match, `未找到按钮：${label}`).toBeDefined()
  return match as FakeNode
}

function allButtons(root: FakeNode): FakeNode[] {
  return allNodes(root).filter((node) => node.type === 'button')
}

function tap(node: FakeNode): void {
  const handler = node.props.onClick
  expect(typeof handler).toBe('function')
  ;(handler as () => void)()
}

function makeAction(overrides: Partial<ChatAction> = {}): ChatAction {
  return {
    id: 'act-1',
    conversation_id: 'c1',
    message_id: 'a1',
    action_type: 'update_note',
    title: '改写笔记：线性表',
    input: { note_id: 'n1' },
    preview: {
      before: { title: '线性表（旧）', content: '第一行\n第二行\n第三行' },
      after: { title: '线性表', content: '第一行\n修改后的第二行\n第三行' },
    },
    status: 'pending',
    result: null,
    undo: null,
    error_message: null,
    created_at: '2026-12-20T00:00:00Z',
    updated_at: '2026-12-20T00:00:00Z',
    decided_at: null,
    ...overrides,
  }
}

describe('AssistantActionCard 状态机与预览（可控 Mock 渲染器）', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  function mountCard(
    action: ChatAction,
    options: {
      busy?: boolean
      errorMessage?: string
      errorCode?: string | null
    } = {},
  ) {
    const root = createFakeNode('root')
    const onApply = vi.fn()
    const onReject = vi.fn()
    const onUndo = vi.fn()
    const app = renderer.createApp(AssistantActionCard, {
      action,
      busy: options.busy ?? false,
      errorMessage: options.errorMessage ?? '',
      errorCode: options.errorCode ?? null,
      onApply,
      onReject,
      onUndo,
    })
    mountedApps.push(app)
    app.mount(root)
    return { root, onApply, onReject, onUndo }
  }

  it('待确认动作展示类型、状态、覆盖提示与红色应用按钮；预览默认折叠，展开显示行级 diff', async () => {
    const { root, onApply, onReject, onUndo } = mountCard(makeAction())
    await flush()

    let text = textOf(root)
    expect(text).toContain('改写笔记')
    expect(text).toContain('待确认')
    expect(text).toContain('改写笔记：线性表')
    expect(text).toContain('将覆盖现有笔记内容')
    expect(text).toContain('查看预览')
    expect(text).not.toContain('修改前')
    expect(allNodes(root).some((node) => classText(node).includes('diff-line--'))).toBe(false)

    const applyButton = findButton(root, '应用')
    const rejectButton = findButton(root, '拒绝')
    expect(classText(applyButton)).toContain('action-card__btn--danger')
    expect(classText(rejectButton)).not.toContain('action-card__btn--danger')
    expect(allButtons(root)).toHaveLength(3)

    tap(applyButton)
    expect(onApply).toHaveBeenCalledWith('act-1')
    tap(rejectButton)
    expect(onReject).toHaveBeenCalledWith('act-1')
    expect(onUndo).not.toHaveBeenCalled()

    tap(findButton(root, '查看预览'))
    await flush()

    text = textOf(root)
    expect(text).toContain('收起预览')
    expect(text).toContain('线性表（旧）')
    expect(text).not.toContain('（未修改）')
    expect(text).toContain('将覆盖现有笔记内容')
    expect(text).toContain('第一行')
    expect(text).toContain('修改后的第二行')

    const nodes = allNodes(root)
    const removedRows = nodes.filter((node) => classText(node).includes('diff-line--removed'))
    const addedRows = nodes.filter((node) => classText(node).includes('diff-line--added'))
    expect(removedRows).toHaveLength(1)
    expect(addedRows).toHaveLength(1)
    expect(textOf(removedRows[0]!)).toContain('第二行')
    expect(textOf(addedRows[0]!)).toContain('修改后的第二行')
  })

  it('已应用仅可撤销，已拒绝/已撤销/失败无操作按钮，失败展示服务端错误', async () => {
    const applied = mountCard(makeAction({ status: 'applied' }))
    await flush()
    expect(textOf(applied.root)).toContain('已应用')
    expect(textOf(applied.root)).not.toContain('将覆盖现有笔记内容')
    expect(allButtons(applied.root).map((button) => textOf(button).trim())).toEqual([
      '查看预览',
      '撤销',
    ])
    tap(findButton(applied.root, '撤销'))
    expect(applied.onUndo).toHaveBeenCalledWith('act-1')
    expect(applied.onApply).not.toHaveBeenCalled()

    const cases: Array<[ChatActionStatus, string]> = [
      ['rejected', '已拒绝'],
      ['undone', '已撤销'],
      ['failed', '失败'],
    ]
    for (const [status, label] of cases) {
      const mounted = mountCard(
        makeAction({
          status,
          error_message: status === 'failed' ? '应用失败：笔记已被删除' : null,
        }),
      )
      await flush()
      const text = textOf(mounted.root)
      expect(text).toContain(label)
      expect(allButtons(mounted.root).map((button) => textOf(button).trim())).toEqual(['查看预览'])
      if (status === 'failed') {
        expect(text).toContain('应用失败：笔记已被删除')
        const alert = allNodes(mounted.root).find((node) => node.props.role === 'alert')
        expect(alert).toBeDefined()
      }
    }
  })

  it('按动作类型渲染新建知识点 / 新建关联 / 贴标签预览', async () => {
    const knowledgePoint = mountCard(
      makeAction({
        id: 'act-kp',
        action_type: 'create_knowledge_point',
        title: '新建知识点：链表',
        preview: {
          course: { id: 'course-1', name: '数据结构' },
          parent: { id: 'kp-0', title: '线性表' },
          title: '链表',
          description: '链式存储结构',
        },
      }),
    )
    await flush()
    tap(findButton(knowledgePoint.root, '查看预览'))
    await flush()
    let text = textOf(knowledgePoint.root)
    expect(text).toContain('新建知识点')
    expect(text).toContain('数据结构')
    expect(text).toContain('线性表')
    expect(text).toContain('链式存储结构')

    const relation = mountCard(
      makeAction({
        id: 'act-rel',
        action_type: 'create_relation',
        title: '新建关联：线性表 → 相关知识 → 树',
        preview: {
          source: { id: 'kp-1', title: '线性表' },
          target: { id: 'kp-2', title: '树' },
          relation_type: 'related',
          relation_label: '相关知识',
          description: '树是非线性结构',
        },
      }),
    )
    await flush()
    tap(findButton(relation.root, '查看预览'))
    await flush()
    text = textOf(relation.root)
    expect(text).toContain('新建关联')
    expect(text).toContain('源知识点')
    expect(text).toContain('相关知识')
    expect(text).toContain('树是非线性结构')

    const tag = mountCard(
      makeAction({
        id: 'act-tag',
        action_type: 'attach_tag',
        title: '给笔记「线性表」贴标签：重点',
        preview: {
          note: { id: 'n1', title: '线性表' },
          tag: { id: null, name: '重点' },
          tag_will_be_created: true,
        },
      }),
    )
    await flush()
    tap(findButton(tag.root, '查看预览'))
    await flush()
    text = textOf(tag.root)
    expect(text).toContain('贴标签')
    expect(text).toContain('线性表')
    expect(text).toContain('应用时将新建标签「重点」')
  })

  it('超长 update_note 展示前后并排预览回退说明', async () => {
    const before = Array.from({ length: 160 }, (_, index) => `旧 ${index + 1}`).join('\n')
    const after = Array.from({ length: 141 }, (_, index) => `新 ${index + 1}`).join('\n')
    const { root } = mountCard(
      makeAction({
        preview: {
          before: { title: '线性表', content: before },
          after: { title: '线性表', content: after },
        },
      }),
    )
    await flush()
    tap(findButton(root, '查看预览'))
    await flush()

    const text = textOf(root)
    expect(text).toContain('文本较长，已回退为前后并排预览（已截断）')
    expect(text).toContain('修改前')
    expect(text).toContain('修改后')
    expect(text).toContain('旧 1')
    expect(text).toContain('新 1')
    expect(allNodes(root).some((node) => classText(node).includes('diff-line--'))).toBe(false)
  })

  it('操作进行中显示 loading、禁用按钮，结束后恢复', async () => {
    const state = reactive({
      busy: false,
      errorMessage: '',
      errorCode: null as string | null,
    })
    const onApply = vi.fn()
    const onReject = vi.fn()
    const onUndo = vi.fn()
    const Harness = defineComponent({
      setup() {
        return () =>
          h(AssistantActionCard, {
            action: makeAction(),
            busy: state.busy,
            errorMessage: state.errorMessage,
            errorCode: state.errorCode,
            onApply: (actionId: string) => {
              onApply(actionId)
              state.busy = true
            },
            onReject,
            onUndo,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Harness)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    tap(findButton(root, '应用'))
    await flush()
    expect(onApply).toHaveBeenCalledWith('act-1')
    expect(state.busy).toBe(true)

    const loadingButton = findButton(root, '应用中…')
    expect(loadingButton.props.disabled).toBe(true)
    expect(loadingButton.props['aria-busy']).toBe('true')
    expect(findButton(root, '拒绝').props.disabled).toBe(true)

    state.busy = false
    await flush()
    expect(textOf(root)).not.toContain('应用中…')
    expect(findButton(root, '应用').props.disabled).toBe(false)
    expect(findButton(root, '拒绝').props.disabled).toBe(false)
  })

  it('内联错误以 alert 展示中文提示与错误码，动作状态与按钮不变', async () => {
    const { root } = mountCard(makeAction(), {
      errorMessage: '笔记已被修改，请重新整理',
      errorCode: 'ACTION_CONFLICT',
    })
    await flush()

    const text = textOf(root)
    expect(text).toContain('待确认')
    expect(text).toContain('笔记已被修改，请重新整理')
    expect(text).toContain('ACTION_CONFLICT')
    const alert = allNodes(root).find((node) => node.props.role === 'alert')
    expect(alert).toBeDefined()
    expect(textOf(alert!)).toContain('笔记已被修改，请重新整理')
    expect(allButtons(root).map((button) => textOf(button).trim())).toEqual([
      '查看预览',
      '应用',
      '拒绝',
    ])
  })
})
