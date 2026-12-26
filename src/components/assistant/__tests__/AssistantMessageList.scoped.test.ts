// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'
import type { ChatMessage } from '@/types/assistant'

const itemProps = vi.hoisted(() => ({ list: [] as Array<Record<string, unknown>> }))

vi.mock('@/components/assistant/AssistantMessageItem.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'AssistantMessageItemStub',
      inheritAttrs: false,
      props: {
        message: { type: Object, required: true },
        scopedMentionCount: { type: Number, default: undefined },
      },
      setup(props) {
        itemProps.list.push(props as unknown as Record<string, unknown>)
        return () => h('div', { class: 'stub-message-item' })
      },
    }),
  }
})

import AssistantMessageList from '../AssistantMessageList.vue'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  scrollTop: number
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
    scrollTop: 0,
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

function makeMessage(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: 'm1',
    conversation_id: 'c1',
    role: 'assistant',
    mode: 'qa',
    content: '',
    status: 'complete',
    provider_id: 'p-ollama',
    model: 'qwen2.5:7b',
    retrieval_status: 'empty',
    sources: [],
    error_code: null,
    error_message: null,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    actions: [],
    mentions: [],
    ...overrides,
  }
}

describe('AssistantMessageList 范围检索提示透传', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  it('将相邻前一条用户消息的提及数量传给助手消息', async () => {
    itemProps.list = []
    const userWithMentions = makeMessage({
      id: 'u1',
      role: 'user',
      content: '@链表笔记 内容',
      mentions: [
        {
          id: 'm1',
          message_id: 'u1',
          note_id: 'note-a',
          note_title: '链表笔记',
          role: 'reference',
          start_offset: 0,
          end_offset: 5,
          note_status: 'available',
        },
      ],
    })
    const messages = [
      makeMessage({ id: 'legacy-user', role: 'user', content: '旧消息' }),
      makeMessage({ id: 'legacy-assistant' }),
      userWithMentions,
      makeMessage({ id: 'a1' }),
    ]

    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantMessageList, {
      messages,
      conversationId: 'c1',
    })
    mountedApps.push(app)
    app.mount(root)
    await Promise.resolve()

    const byId = new Map(
      itemProps.list.map((item) => [(item.message as ChatMessage).id, item]),
    )
    expect(byId.get('legacy-assistant')?.scopedMentionCount).toBe(0)
    expect(byId.get('a1')?.scopedMentionCount).toBe(1)
  })
})
