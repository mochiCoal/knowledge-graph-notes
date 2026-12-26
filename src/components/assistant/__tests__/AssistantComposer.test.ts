// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, reactive, ref } from 'vue'
import { createRenderer } from '@vue/runtime-core'
import AssistantComposer from '../AssistantComposer.vue'
import type {
  ChatMentionDraft,
  ChatMentionInput,
  ChatMode,
} from '@/types/assistant'
import type { MentionInsertResult } from '@/utils/assistantMentionEditor'
import { AGENT_ORGANIZE_TARGET_HINT } from '@/utils/assistant'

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

function findButton(root: FakeNode, label: string): FakeNode {
  const match = allNodes(root).find(
    (node) => node.type === 'button' && textOf(node).trim() === label,
  )
  expect(match, `未找到按钮：${label}`).toBeDefined()
  return match as FakeNode
}

function tap(node: FakeNode): void {
  const handler = node.props.onClick
  expect(typeof handler).toBe('function')
  ;(handler as () => void)()
}

function findEditor(root: FakeNode): FakeNode {
  const match = allNodes(root).find((node) => node.props.role === 'textbox')
  expect(match).toBeDefined()
  return match as FakeNode
}

function eventHandler(node: FakeNode, eventName: string): ((event: unknown) => void) | undefined {
  const target = `on${eventName.toLowerCase()}`
  for (const [key, value] of Object.entries(node.props)) {
    if (key.toLowerCase() === target && typeof value === 'function') {
      return value as (event: unknown) => void
    }
  }
  return undefined
}

function makeKeyEvent(
  overrides: Partial<{
    key: string
    shiftKey: boolean
    ctrlKey: boolean
    metaKey: boolean
    altKey: boolean
    isComposing: boolean
    keyCode: number
  }> = {},
) {
  return {
    key: 'Enter',
    shiftKey: false,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    isComposing: false,
    keyCode: 13,
    preventDefault: vi.fn(),
    ...overrides,
  }
}

interface ComposerHandle {
  focus: () => void
  focusAtEnd: () => void
  setDraft: (text: string, mentions?: ChatMentionInput[]) => void
  applyQuickPrompt: (prompt: string) => void
  insertMention: (note: ChatMentionDraft) => MentionInsertResult
  clear: () => void
}

interface MountOptions {
  content?: string
  mentions?: ChatMentionInput[]
  mode?: ChatMode
  busy?: boolean
  stopping?: boolean
  sending?: boolean
  disabled?: boolean
  disabledReason?: string
}

describe('AssistantComposer 提及编辑器集成', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  function mountComposer(options: MountOptions = {}) {
    const state = reactive({
      content: options.content ?? '',
      mentions: (options.mentions ?? []).map((mention) => ({ ...mention })),
    })
    const onSend = vi.fn()
    const onStop = vi.fn()
    const composerRef = ref<ComposerHandle | null>(null)
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(AssistantComposer, {
            ref: composerRef as never,
            modelValue: state.content,
            mentions: state.mentions,
            mode: options.mode ?? 'agent',
            busy: options.busy ?? false,
            stopping: options.stopping ?? false,
            sending: options.sending ?? false,
            disabled: options.disabled ?? false,
            disabledReason: options.disabledReason,
            'onUpdate:modelValue': (value: string) => {
              state.content = value
            },
            'onUpdate:mentions': (value: ChatMentionInput[]) => {
              state.mentions = value
            },
            onSend,
            onStop,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    mountedApps.push(app)
    app.mount(root)
    return { root, state, composerRef, onSend, onStop }
  }

  it('渲染 contenteditable 编辑器与无障碍属性、占位文案和 @ 提示', async () => {
    const { root } = mountComposer({ mode: 'agent' })
    await flush()

    const editor = findEditor(root)
    expect(editor.props.role).toBe('textbox')
    expect(editor.props['aria-multiline']).toBe('true')
    expect(editor.props['aria-label']).toBe('输入消息')
    expect(editor.props.contenteditable).toBe('true')
    expect(editor.props['aria-invalid']).toBe('false')
    expect(editor.props['aria-describedby']).toBe('assistant-composer-meta')
    expect(editor.props['aria-expanded']).toBe('false')
    expect(editor.props['data-placeholder']).toBe(
      '描述你想如何整理笔记…输入 @ 选择笔记',
    )
    expect(textOf(root)).toContain('Enter 发送 · Shift+Enter 换行 · @ 选择笔记')
    expect(textOf(root)).toContain('0 / 4000')

    const qa = mountComposer({ mode: 'qa' })
    await flush()
    expect(findEditor(qa.root).props['data-placeholder']).toBe(
      '输入问题…输入 @ 限定笔记',
    )
    expect(textOf(qa.root)).not.toContain('快捷整理')
  })

  it('agent 无提及的快捷整理草稿禁用发送并提示目标；IME 组合态不拦截 Enter', async () => {
    const { root, onSend } = mountComposer({
      mode: 'agent',
      content: '整理当前笔记',
    })
    await flush()

    expect(textOf(root)).toContain(AGENT_ORGANIZE_TARGET_HINT)
    const sendButton = findButton(root, '发送')
    expect(sendButton.props.disabled).toBe(true)
    expect(sendButton.props.title).toBe(AGENT_ORGANIZE_TARGET_HINT)

    let editor = findEditor(root)
    const keydown = eventHandler(editor, 'keydown')!
    const enter = makeKeyEvent()
    keydown(enter)
    expect(enter.preventDefault).toHaveBeenCalled()
    expect(onSend).not.toHaveBeenCalled()

    const compositionStart = eventHandler(editor, 'compositionstart')!
    const compositionEnd = eventHandler(editor, 'compositionend')!
    compositionStart({})
    const imeEnter = makeKeyEvent({ isComposing: true })
    keydown(imeEnter)
    expect(imeEnter.preventDefault).not.toHaveBeenCalled()
    expect(onSend).not.toHaveBeenCalled()

    compositionEnd({})
    const compatEnter = makeKeyEvent({ keyCode: 229 })
    keydown(compatEnter)
    expect(compatEnter.preventDefault).not.toHaveBeenCalled()

    const withMention = mountComposer({
      mode: 'agent',
      content: '@链表笔记 整理当前笔记',
      mentions: [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      ],
    })
    await flush()
    expect(textOf(withMention.root)).not.toContain(AGENT_ORGANIZE_TARGET_HINT)
    expect(findButton(withMention.root, '发送').props.disabled).toBe(false)

    editor = findEditor(withMention.root)
    const sendKeydown = eventHandler(editor, 'keydown')!
    const sendEnter = makeKeyEvent()
    sendKeydown(sendEnter)
    expect(sendEnter.preventDefault).toHaveBeenCalled()
    expect(withMention.onSend).toHaveBeenCalledTimes(1)

    const shiftEnter = makeKeyEvent({ shiftKey: true })
    sendKeydown(shiftEnter)
    expect(shiftEnter.preventDefault).toHaveBeenCalled()
    expect(withMention.onSend).toHaveBeenCalledTimes(1)

    tap(findButton(withMention.root, '发送'))
    expect(withMention.onSend).toHaveBeenCalledTimes(2)
  })

  it('快捷指令保留 mentions 并置前重算偏移', async () => {
    const { root, state } = mountComposer({
      mode: 'agent',
      content: '@链表笔记 旧问题',
      mentions: [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      ],
    })
    await flush()

    tap(findButton(root, '整理当前笔记'))
    await flush()
    expect(state.content).toBe('@链表笔记 整理当前笔记')
    expect(state.mentions).toEqual([
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
    ])
    expect(textOf(root)).not.toContain(AGENT_ORGANIZE_TARGET_HINT)
  })

  it('insertMention 去重与 5 篇上限，外部 setDraft / clear 同步', async () => {
    const { composerRef, state } = mountComposer({
      mode: 'agent',
      content: '整理笔记',
    })
    await flush()

    expect(
      composerRef.value?.insertMention({ noteId: 'note-a', title: '链表笔记' }),
    ).toBe('inserted')
    await flush()
    expect(state.content).toBe('整理笔记 @链表笔记')
    expect(state.mentions).toEqual([
      { noteId: 'note-a', title: '链表笔记', startOffset: 5, endOffset: 10 },
    ])

    expect(
      composerRef.value?.insertMention({ noteId: 'note-a', title: '链表笔记' }),
    ).toBe('duplicate')
    await flush()
    expect(state.mentions).toHaveLength(1)

    for (const [index, noteId] of ['note-b', 'note-c', 'note-d', 'note-e'].entries()) {
      expect(
        composerRef.value?.insertMention({
          noteId,
          title: `笔记${index + 2}`,
        }),
      ).toBe('inserted')
    }
    await flush()
    expect(state.mentions).toHaveLength(5)

    expect(
      composerRef.value?.insertMention({ noteId: 'note-f', title: '第六篇' }),
    ).toBe('limit')
    await flush()
    expect(state.content).not.toContain('@第六篇')

    composerRef.value?.setDraft('@数组笔记 整理当前笔记', [
      { noteId: 'note-b', title: '数组笔记', startOffset: 0, endOffset: 5 },
    ])
    await flush()
    expect(state.content).toBe('@数组笔记 整理当前笔记')
    expect(state.mentions).toEqual([
      { noteId: 'note-b', title: '数组笔记', startOffset: 0, endOffset: 5 },
    ])

    composerRef.value?.clear()
    await flush()
    expect(state.content).toBe('')
    expect(state.mentions).toEqual([])
  })

  it('撤销与重做恢复内容、提及与光标快照', async () => {
    const { root, state, composerRef } = mountComposer({
      mode: 'agent',
      content: '整理当前笔记',
    })
    await flush()

    expect(
      composerRef.value?.insertMention({ noteId: 'note-a', title: '链表笔记' }),
    ).toBe('inserted')
    await flush()
    expect(state.content).toBe('整理当前笔记 @链表笔记')
    expect(state.mentions).toHaveLength(1)

    let keydown = eventHandler(findEditor(root), 'keydown')!
    const undo = makeKeyEvent({ key: 'z', ctrlKey: true })
    keydown(undo)
    await flush()
    expect(undo.preventDefault).toHaveBeenCalled()
    expect(state.content).toBe('整理当前笔记')
    expect(state.mentions).toEqual([])

    keydown = eventHandler(findEditor(root), 'keydown')!
    const redo = makeKeyEvent({ key: 'z', ctrlKey: true, shiftKey: true })
    keydown(redo)
    await flush()
    expect(redo.preventDefault).toHaveBeenCalled()
    expect(state.content).toBe('整理当前笔记 @链表笔记')
    expect(state.mentions).toEqual([
      { noteId: 'note-a', title: '链表笔记', startOffset: 7, endOffset: 12 },
    ])
  })

  it('超限禁用发送并标记 aria-invalid，busy 时显示停止按钮', async () => {
    const { root, onStop } = mountComposer({
      mode: 'qa',
      content: '字'.repeat(4001),
    })
    await flush()

    expect(textOf(root)).toContain('4001 / 4000')
    const sendButton = findButton(root, '发送')
    expect(sendButton.props.disabled).toBe(true)
    expect(sendButton.props.title).toBe('消息不能超过 4000 字')
    expect(findEditor(root).props['aria-invalid']).toBe('true')

    const busy = mountComposer({
      mode: 'qa',
      content: '继续',
      busy: true,
      stopping: false,
    })
    await flush()
    const busyButtons = allNodes(busy.root)
      .filter((node) => node.type === 'button')
      .map((node) => textOf(node).trim())
    expect(busyButtons).toEqual(['停止'])
    tap(findButton(busy.root, '停止'))
    expect(busy.onStop).toHaveBeenCalledTimes(1)
    expect(findEditor(busy.root).props.contenteditable).toBe('true')
    void onStop

    const disabled = mountComposer({
      mode: 'qa',
      content: '问题',
      disabled: true,
      disabledReason: '请先配置模型提供方',
    })
    await flush()
    const disabledEditor = findEditor(disabled.root)
    expect(disabledEditor.props.contenteditable).toBe('false')
    expect(disabledEditor.props['aria-disabled']).toBe('true')
    expect(findButton(disabled.root, '发送').props.disabled).toBe(true)
    expect(findButton(disabled.root, '发送').props.title).toBe('请先配置模型提供方')
    expect(textOf(disabled.root)).toContain('请先配置模型提供方')
  })
})
