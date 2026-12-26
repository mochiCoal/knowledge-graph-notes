// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { createRenderer } from '@vue/runtime-core'
import AssistantNoteMentionPicker from '../AssistantNoteMentionPicker.vue'
import type { ChatMode } from '@/types/assistant'
import {
  MENTION_PICKER_EMPTY_TEXT,
  MENTION_PICKER_ERROR_TEXT,
  MENTION_PICKER_LISTBOX_ID,
  MENTION_PICKER_LOADING_TEXT,
  MENTION_PICKER_MODE_HINTS,
  type MentionPickerItem,
} from '@/utils/assistantMentionPicker'
import { formatAssistantRelativeTime } from '@/utils/assistant'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
}

function createFakeNode(type: string, text = ''): FakeNode {
  return { type, props: {}, children: [], parent: null, text }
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

async function flush(): Promise<void> {
  for (let round = 0; round < 3; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

const items: MentionPickerItem[] = [
  {
    noteId: 'note-a',
    title: '链表笔记',
    path: '数据结构 / 线性表',
    updatedAt: '2020-01-01T00:00:00Z',
  },
  {
    noteId: 'note-b',
    title: '数组笔记',
    path: '',
    updatedAt: '2020-01-02T00:00:00Z',
  },
]

interface PickerProps {
  items?: MentionPickerItem[]
  query?: string
  activeIndex?: number
  loading?: boolean
  error?: string
  mode?: ChatMode
}

describe('AssistantNoteMentionPicker', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  function mountPicker(props: PickerProps = {}) {
    const onSelect = vi.fn()
    const onHover = vi.fn()
    const onRetry = vi.fn()
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(AssistantNoteMentionPicker, {
            items: props.items ?? items,
            query: props.query,
            activeIndex: props.activeIndex ?? 0,
            loading: props.loading ?? false,
            error: props.error ?? '',
            mode: props.mode ?? 'agent',
            onSelect,
            onHover,
            onRetry,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    mountedApps.push(app)
    app.mount(root)
    return { root, onSelect, onHover, onRetry }
  }

  it('渲染模式提示、单项列表、路径、时间与无障碍选中状态', async () => {
    const { root } = mountPicker({ activeIndex: 1 })
    await flush()
    const text = textOf(root)
    expect(text).toContain(MENTION_PICKER_MODE_HINTS.agent)
    expect(text).toContain('@链表笔记')
    expect(text).toContain('数据结构 / 线性表')
    expect(text).toContain('@数组笔记')
    expect(text).toContain(formatAssistantRelativeTime('2020-01-01T00:00:00Z'))

    const listbox = allNodes(root).find((node) => node.props.role === 'listbox')
    expect(listbox?.props.id).toBe(MENTION_PICKER_LISTBOX_ID)
    expect(listbox?.props['aria-label']).toBe('笔记列表')

    const options = allNodes(root).filter((node) => node.props.role === 'option')
    expect(options).toHaveLength(2)
    expect(options[0]?.props['aria-selected']).toBe('false')
    expect(options[1]?.props['aria-selected']).toBe('true')
    expect(options[1]?.props.id).toBe('assistant-mention-option-1')
    expect(options[1]?.props.class).toContain('is-active')
  })

  it('鼠标按下阻止失焦并选中当前项，悬停切换高亮', async () => {
    const { root, onSelect, onHover } = mountPicker()
    await flush()
    const options = allNodes(root).filter((node) => node.props.role === 'option')
    const event = { preventDefault: vi.fn() }
    ;(options[1]?.props.onMousedown as (event: unknown) => void)(event)
    expect(event.preventDefault).toHaveBeenCalled()
    expect(onSelect).toHaveBeenCalledWith(items[1])
    ;(options[1]?.props.onMousemove as () => void)()
    expect(onHover).toHaveBeenCalledWith(1)
  })

  it('展示加载、空结果、错误与重试状态', async () => {
    const loading = mountPicker({ loading: true, items: [] })
    await flush()
    expect(textOf(loading.root)).toContain(MENTION_PICKER_LOADING_TEXT)
    expect(textOf(loading.root)).not.toContain(MENTION_PICKER_EMPTY_TEXT)

    const recent = mountPicker({ items: [] })
    expect(textOf(recent.root)).toContain('暂无可引用的笔记')

    const empty = mountPicker({ items: [], query: '未命中' })
    await flush()
    expect(textOf(empty.root)).toContain(MENTION_PICKER_EMPTY_TEXT)

    const error = mountPicker({ error: MENTION_PICKER_ERROR_TEXT, items: [] })
    await flush()
    const errorText = textOf(error.root)
    expect(errorText).toContain(MENTION_PICKER_ERROR_TEXT)
    const retryButton = allNodes(error.root).find(
      (node) => node.type === 'button' && textOf(node).trim() === '重试',
    )
    ;(retryButton?.props.onClick as (() => void) | undefined)?.()
    expect(error.onRetry).toHaveBeenCalledTimes(1)
  })

  it('qa 模式展示检索范围提示', async () => {
    const { root } = mountPicker({ mode: 'qa' })
    await flush()
    expect(textOf(root)).toContain(MENTION_PICKER_MODE_HINTS.qa)
  })
})
