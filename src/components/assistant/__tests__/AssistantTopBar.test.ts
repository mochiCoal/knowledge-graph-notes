// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'
import AssistantTopBar from '../AssistantTopBar.vue'
import type { InferenceProvider } from '@/types/rag'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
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
    addEventListener: () => {},
    removeEventListener: () => {},
    getRootNode: () => null,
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
    return { ...node, props: { ...node.props }, children: [], parent: null }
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

function classText(node: FakeNode): string {
  return JSON.stringify(node.props.class ?? '')
}

const provider: InferenceProvider = {
  id: 'p-ollama',
  kind: 'ollama',
  label: '本地 Ollama',
  base_url: 'http://127.0.0.1:11434',
  model: 'qwen2.5:7b',
  api_key_ref: null,
  has_api_key: false,
  capabilities: {},
  timeout_ms: 60000,
  enabled: true,
  is_builtin: true,
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
}

describe('AssistantTopBar', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  function mountBar(props: Record<string, unknown> = {}) {
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantTopBar, {
      title: '学习助手',
      mode: 'agent',
      canUseAgent: true,
      providers: [provider],
      selectedProviderId: 'p-ollama',
      ...props,
    })
    mountedApps.push(app)
    app.mount(root)
    return root
  }

  function modelSelect(root: FakeNode) {
    return allNodes(root).find(
      (node) => node.type === 'select' && node.props['aria-label'] === '对话模型',
    )!
  }

  it('对话模型使用统一下拉，显示完整名称并按模型 ID 切换', () => {
    const onProviderChange = vi.fn()
    const other = { ...provider, id: 'p-other', model: 'qwen3:4b-instruct' }
    const select = modelSelect(mountBar({ providers: [provider, other], onProviderChange }))
    expect(classText(select)).toContain('filter-select')
    expect(select.props.value).toBe(provider.id)
    expect(select.props.title).toBe('本地 Ollama · qwen2.5:7b')
    expect(textOf(select)).toContain('本地 Ollama · qwen3:4b-instruct')
    ;(select.props.onChange as (event: unknown) => void)({ target: { value: other.id } })
    expect(onProviderChange).toHaveBeenCalledExactlyOnceWith(other.id)
  })

  it('没有选择时显示提示，未配置模型、加载和保存期间禁用下拉', () => {
    const unselected = modelSelect(mountBar({ selectedProviderId: null }))
    expect(unselected.props.value).toBe('')
    expect(unselected.props.disabled).toBe(false)
    expect(textOf(unselected)).toContain('选择对话模型')

    const empty = modelSelect(mountBar({ providers: [], selectedProviderId: null }))
    expect(textOf(empty)).toContain('暂无可用对话模型')
    expect(empty.props.disabled).toBe(true)
    expect(modelSelect(mountBar({ providersLoading: true })).props.disabled).toBe(true)
    expect(modelSelect(mountBar({ savingProvider: true })).props.disabled).toBe(true)
  })

  it('新对话不重复展示草稿中的整理目标，保留知识点', () => {
    const root = mountBar({
      title: '新对话',
      contextKnowledgePointId: 'kp-1',
      topic: '线性表',
      targetNoteTitle: '链表笔记',
      targetNoteStatus: 'available',
    })

    expect(textOf(root)).toContain('新对话')
    expect(textOf(root)).not.toContain('链表笔记')
    expect(
      allNodes(root).some((node) => classText(node).includes('assistant-topbar__target')),
    ).toBe(false)

    const context = allNodes(root).find((node) =>
      classText(node).includes('assistant-topbar__context'),
    )!
    expect(textOf(context)).toContain('线性表')
  })

  it('历史回退目标使用「最近整理目标：」前缀', () => {
    const root = mountBar({
      targetNoteTitle: '数组笔记',
      targetNoteStatus: 'available',
      targetNoteRecent: true,
    })
    const target = allNodes(root).find((node) =>
      classText(node).includes('assistant-topbar__target'),
    )!
    expect(textOf(target)).toContain('最近整理目标：@数组笔记')
  })

  it('回收站与已删除目标显示失效状态与对应 tooltip 文案', () => {
    const trashedRoot = mountBar({
      targetNoteTitle: '链表笔记',
      targetNoteStatus: 'trashed',
    })
    const trashed = allNodes(trashedRoot).find((node) =>
      classText(node).includes('assistant-topbar__target'),
    )!
    expect(classText(trashed)).toContain('is-invalid')
    expect(textOf(trashed)).toContain('整理目标：@链表笔记')
    expect(textOf(trashed)).toContain('已失效')
    expect(trashed.props.title).toBe('整理目标：@链表笔记（已移入回收站）')

    const missingRoot = mountBar({
      targetNoteTitle: '链表笔记',
      targetNoteStatus: 'missing',
      targetNoteRecent: true,
    })
    const missing = allNodes(missingRoot).find((node) =>
      classText(node).includes('assistant-topbar__target'),
    )!
    expect(classText(missing)).toContain('is-invalid')
    expect(missing.props.title).toBe('最近整理目标：@链表笔记（笔记已删除）')
  })

  it('无目标时不渲染目标 chip', () => {
    const root = mountBar({ contextKnowledgePointId: 'kp-1', topic: '线性表' })
    expect(
      allNodes(root).some((node) => classText(node).includes('assistant-topbar__target')),
    ).toBe(false)
  })
})
