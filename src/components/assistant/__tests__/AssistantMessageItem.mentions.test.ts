// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { createRenderer } from '@vue/runtime-core'
import AssistantMessageItem from '../AssistantMessageItem.vue'
import type { ChatAction, ChatMessage, ChatMessageMention } from '@/types/assistant'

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

function makeMention(overrides: Partial<ChatMessageMention> = {}): ChatMessageMention {
  return {
    id: 'mention-1',
    message_id: 'u1',
    note_id: 'note-a',
    note_title: '链表笔记',
    role: 'target',
    start_offset: 0,
    end_offset: 5,
    note_status: 'available',
    ...overrides,
  }
}

function makeMessage(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: 'm1',
    conversation_id: 'c1',
    role: 'user',
    mode: 'agent',
    content: '',
    status: 'complete',
    provider_id: 'p-ollama',
    model: 'qwen2.5:7b',
    retrieval_status: 'skipped',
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

function makeAction(overrides: Partial<ChatAction> = {}): ChatAction {
  return {
    id: 'act-1',
    conversation_id: 'c1',
    message_id: 'a1',
    action_type: 'update_note',
    title: '改写笔记：链表笔记',
    input: { note_id: 'note-a' },
    preview: {
      before: { title: '链表笔记', content: '旧内容' },
      after: { title: '链表笔记', content: '新内容' },
    },
    status: 'pending',
    result: null,
    undo: null,
    error_message: null,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    decided_at: null,
    ...overrides,
  }
}

async function flush(): Promise<void> {
  for (let round = 0; round < 4; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

describe('AssistantMessageItem M9 提及与回归', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  function mountItem(
    message: ChatMessage,
    options: { scopedMentionCount?: number } = {},
  ) {
    const root = createFakeNode('root')
    const onRetry = vi.fn()
    const onNavigateSource = vi.fn()
    const onApplyAction = vi.fn()
    const onRejectAction = vi.fn()
    const onUndoAction = vi.fn()
    const Root = defineComponent({
      setup() {
        return () =>
          h(AssistantMessageItem, {
            message,
            scopedMentionCount: options.scopedMentionCount,
            onRetry,
            onNavigateSource,
            onApplyAction,
            onRejectAction,
            onUndoAction,
          })
      },
    })
    const app = renderer.createApp(Root)
    mountedApps.push(app)
    app.mount(root)
    return {
      root,
      onRetry,
      onNavigateSource,
      onApplyAction,
      onRejectAction,
      onUndoAction,
    }
  }

  it('历史 agent 用户消息按目标/参考展示 chip，文本段保持原样', async () => {
    const message = makeMessage({
      id: 'u1',
      content: '@链表笔记 对比 @数组笔记',
      mentions: [
        makeMention({
          id: 'm-target',
          message_id: 'u1',
          note_id: 'note-a',
          note_title: '链表笔记',
          role: 'target',
          start_offset: 0,
          end_offset: 5,
        }),
        makeMention({
          id: 'm-ref',
          message_id: 'u1',
          note_id: 'note-b',
          note_title: '数组笔记',
          role: 'reference',
          start_offset: 9,
          end_offset: 14,
        }),
      ],
    })
    const { root } = mountItem(message)
    await flush()

    const chips = allNodes(root).filter((node) =>
      classText(node).includes('message-mention-chip '),
    )
    expect(allNodes(root).some((node) => classText(node).includes('message-mention-chip--target'))).toBe(
      true,
    )
    expect(
      allNodes(root).some((node) => classText(node).includes('message-mention-chip--reference')),
    ).toBe(true)
    expect(chips).toHaveLength(2)

    const targetChip = allNodes(root).find((node) =>
      classText(node).includes('message-mention-chip--target'),
    )!
    const refChip = allNodes(root).find((node) =>
      classText(node).includes('message-mention-chip--reference'),
    )!
    expect(textOf(targetChip)).toContain('目标')
    expect(textOf(targetChip)).toContain('@链表笔记')
    expect(targetChip.props.title).toBe('@链表笔记')
    expect(targetChip.props['aria-label']).toBe('目标 链表笔记')
    expect(textOf(refChip)).toContain('参考')
    expect(textOf(refChip)).toContain('@数组笔记')

    const bubble = allNodes(root).find((node) => classText(node).includes('message__bubble--user'))!
    expect(textOf(bubble)).toContain(' 对比 ')
    expect(textOf(bubble).split('@链表笔记').length - 1).toBe(1)
    expect(textOf(bubble).split('@数组笔记').length - 1).toBe(1)
  })

  it('qa 限定 chip 与回收站/已删除失效 chip 展示正确文案与类名', async () => {
    const qaMessage = makeMessage({
      id: 'u-qa',
      mode: 'qa',
      content: '@链表笔记',
      mentions: [
        makeMention({
          message_id: 'u-qa',
          role: 'reference',
          start_offset: 0,
          end_offset: 5,
        }),
      ],
    })
    const qa = mountItem(qaMessage)
    await flush()
    const scopeChip = allNodes(qa.root).find((node) =>
      classText(node).includes('message-mention-chip--scope'),
    )
    expect(scopeChip).toBeDefined()
    expect(textOf(scopeChip!)).toContain('限定')
    expect(textOf(scopeChip!)).toContain('@链表笔记')
    expect(textOf(scopeChip!)).not.toContain('已失效')

    const invalidMessage = makeMessage({
      id: 'u-invalid',
      content: '@回收笔记 @删除笔记',
      mentions: [
        makeMention({
          id: 'm-trashed',
          message_id: 'u-invalid',
          note_id: 'note-t',
          note_title: '回收笔记',
          role: 'reference',
          start_offset: 0,
          end_offset: 5,
          note_status: 'trashed',
        }),
        makeMention({
          id: 'm-missing',
          message_id: 'u-invalid',
          note_id: 'note-m',
          note_title: '删除笔记',
          role: 'reference',
          start_offset: 6,
          end_offset: 11,
          note_status: 'missing',
        }),
      ],
    })
    const invalid = mountItem(invalidMessage)
    await flush()
    const invalidChips = allNodes(invalid.root).filter((node) =>
      classText(node).includes('message-mention-chip--invalid'),
    )
    expect(invalidChips).toHaveLength(2)
    expect(textOf(invalidChips[0])).toContain('@回收笔记')
    expect(textOf(invalidChips[0])).toContain('（已失效）')
    expect(invalidChips[0].props.title).toBe('@回收笔记（已移入回收站）')
    expect(invalidChips[0].props['aria-label']).toBe('失效 回收笔记，已移入回收站')
    expect(textOf(invalidChips[1])).toContain('@删除笔记')
    expect(textOf(invalidChips[1])).toContain('（已失效）')
    expect(invalidChips[1].props.title).toBe('@删除笔记（笔记已删除）')
    expect(invalidChips[1].props['aria-label']).toBe('失效 删除笔记，笔记已删除')

    const bubble = allNodes(invalid.root).find((node) =>
      classText(node).includes('message__bubble--user'),
    )!
    expect(textOf(bubble)).toContain('@回收笔记')
    expect(textOf(bubble)).toContain('@删除笔记')
  })

  it('异常偏移或无提及的历史用户消息回退为纯文本', async () => {
    const broken = mountItem(
      makeMessage({
        id: 'u-broken',
        content: '@链表笔记 内容',
        mentions: [
          makeMention({
            message_id: 'u-broken',
            start_offset: 0,
            end_offset: 20,
          }),
        ],
      }),
    )
    await flush()
    expect(
      allNodes(broken.root).some((node) => classText(node).includes('message-mention-chip')),
    ).toBe(false)
    const brokenBubble = allNodes(broken.root).find((node) =>
      classText(node).includes('message__bubble--user'),
    )!
    expect(textOf(brokenBubble).trim()).toBe('@链表笔记 内容')

    const legacy = mountItem(
      makeMessage({ id: 'u-legacy', content: '普通消息', mentions: [] }),
    )
    await flush()
    expect(
      allNodes(legacy.root).some((node) => classText(node).includes('message-mention-chip')),
    ).toBe(false)
    const legacyBubble = allNodes(legacy.root).find((node) =>
      classText(node).includes('message__bubble--user'),
    )!
    expect(textOf(legacyBubble)).toBe('普通消息')
  })

  it('助手错误消息保留错误码与重试按钮，点击重试回传消息 id', async () => {
    const { root, onRetry } = mountItem(
      makeMessage({
        id: 'a-error',
        role: 'assistant',
        mode: 'agent',
        content: '',
        status: 'error',
        error_code: 'CHAT_MENTION_INVALID',
        error_message: 'CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择',
      }),
    )
    await flush()

    const text = textOf(root)
    expect(text).toContain('所选笔记已失效或提及格式不正确，请移除后重新选择')
    expect(text).toContain('CHAT_MENTION_INVALID')
    const retry = allNodes(root).find(
      (node) => node.type === 'button' && textOf(node).trim() === '重试',
    )
    expect(retry).toBeDefined()
    ;(retry!.props.onClick as () => void)()
    expect(onRetry).toHaveBeenCalledWith('a-error')
  })

  it('动作卡片仍按标题展示且不受 mentions 分段影响', async () => {
    const { root } = mountItem(
      makeMessage({
        id: 'a-action',
        role: 'assistant',
        mode: 'agent',
        content: '',
        status: 'complete',
        actions: [makeAction()],
      }),
    )
    await flush()

    const text = textOf(root)
    expect(text).toContain('改写笔记：链表笔记')
    expect(text).toContain('待确认')
    expect(
      allNodes(root).some((node) => classText(node).includes('message-mention-chip')),
    ).toBe(false)
  })

  it('范围检索为空时 qa 消息展示限定范围提示', async () => {
    const { root } = mountItem(
      makeMessage({
        id: 'a-scoped',
        role: 'assistant',
        mode: 'qa',
        content: '',
        status: 'complete',
        retrieval_status: 'empty',
      }),
      { scopedMentionCount: 1 },
    )
    await flush()
    expect(textOf(root)).toContain('所选笔记范围内未检索到相关内容')
  })
})
