// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, reactive, ref } from 'vue'
import { createRenderer } from '@vue/runtime-core'
import AssistantMentionEditor from '../AssistantMentionEditor.vue'
import type { ChatMentionInput } from '@/types/assistant'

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

async function flush(): Promise<void> {
  for (let round = 0; round < 3; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function makeKeyEvent(overrides: Partial<{ key: string; shiftKey: boolean }> = {}) {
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

interface EditorHandle {
  replaceMentionQuery: (
    query: { query: string; startOffset: number; endOffset: number },
    note: { noteId: string; title: string },
  ) => string
  insertMention: (note: { noteId: string; title: string }) => string
}

describe('AssistantMentionEditor 选择器键盘与替换集成', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  function mountEditor(options: {
    content?: string
    mentions?: ChatMentionInput[]
    pickerOpen?: boolean
    disabled?: boolean
  }) {
    const state = reactive({
      content: options.content ?? '',
      mentions: (options.mentions ?? []).map((mention) => ({ ...mention })),
    })
    const editorRef = ref<EditorHandle | null>(null)
    const onSend = vi.fn()
    const onPickerMove = vi.fn()
    const onPickerConfirm = vi.fn()
    const onPickerClose = vi.fn()
    const onClosePicker = vi.fn()
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(AssistantMentionEditor, {
            ref: editorRef as never,
            modelValue: state.content,
            mentions: state.mentions,
            mode: 'agent',
            pickerOpen: options.pickerOpen ?? false,
            disabled: options.disabled ?? false,
            'onUpdate:modelValue': (value: string) => {
              state.content = value
            },
            'onUpdate:mentions': (value: ChatMentionInput[]) => {
              state.mentions = value
            },
            onSend,
            onPickerMove,
            onPickerConfirm,
            onPickerClose,
            onClosePicker,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    mountedApps.push(app)
    app.mount(root)
    const editorNode = allNodes(root).find((node) => node.props.role === 'textbox')
    return {
      root,
      state,
      editorRef,
      editorNode: editorNode as FakeNode,
      onSend,
      onPickerMove,
      onPickerConfirm,
      onPickerClose,
      onClosePicker,
    }
  }

  it('选择器打开时拦截方向键、Enter/Tab 与 Esc，不触发发送', async () => {
    const { editorNode, onSend, onPickerMove, onPickerConfirm, onPickerClose } =
      mountEditor({ content: '@链', pickerOpen: true })
    await flush()
    const keydown = editorNode.props.onKeydown as (event: unknown) => void

    const down = makeKeyEvent({ key: 'ArrowDown' })
    keydown(down)
    expect(down.preventDefault).toHaveBeenCalled()
    expect(onPickerMove).toHaveBeenCalledWith(1)

    const up = makeKeyEvent({ key: 'ArrowUp' })
    keydown(up)
    expect(up.preventDefault).toHaveBeenCalled()
    expect(onPickerMove).toHaveBeenCalledWith(-1)

    const enter = makeKeyEvent({ key: 'Enter' })
    keydown(enter)
    expect(enter.preventDefault).toHaveBeenCalled()
    expect(onPickerConfirm).toHaveBeenCalledTimes(1)
    expect(onSend).not.toHaveBeenCalled()

    const tab = makeKeyEvent({ key: 'Tab' })
    keydown(tab)
    expect(tab.preventDefault).toHaveBeenCalled()
    expect(onPickerConfirm).toHaveBeenCalledTimes(2)
    expect(onSend).not.toHaveBeenCalled()

    const escape = makeKeyEvent({ key: 'Escape' })
    keydown(escape)
    expect(escape.preventDefault).toHaveBeenCalled()
    expect(onPickerClose).toHaveBeenCalledTimes(1)
    expect(onSend).not.toHaveBeenCalled()
  })

  it('replaceMentionQuery 替换查询词、保留已有提及并补空格', async () => {
    const { state, editorRef, onClosePicker } = mountEditor({
      content: '@数组 参考 @链 后续',
      mentions: [{ noteId: 'note-b', title: '数组', startOffset: 0, endOffset: 3 }],
    })
    await flush()
    const result = editorRef.value?.replaceMentionQuery(
      { query: '链', startOffset: 7, endOffset: 9 },
      { noteId: 'note-a', title: '链表笔记' },
    )
    expect(result).toBe('inserted')
    await flush()
    expect(state.content).toBe('@数组 参考 @链表笔记 后续')
    expect(state.mentions).toEqual([
      { noteId: 'note-b', title: '数组', startOffset: 0, endOffset: 3 },
      { noteId: 'note-a', title: '链表笔记', startOffset: 7, endOffset: 12 },
    ])
    expect(onClosePicker).toHaveBeenCalled()
  })

  it('replaceMentionQuery 在重复、非法范围或禁用时安全失败', async () => {
    const duplicate = mountEditor({
      content: '@链表笔记 @链',
      mentions: [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }],
    })
    await flush()
    expect(
      duplicate.editorRef.value?.replaceMentionQuery(
        { query: '链', startOffset: 6, endOffset: 8 },
        { noteId: 'note-a', title: '链表笔记' },
      ),
    ).toBe('duplicate')
    expect(duplicate.state.content).toBe('@链表笔记 @链')

    const invalid = mountEditor({ content: '@链' })
    await flush()
    expect(
      invalid.editorRef.value?.replaceMentionQuery(
        { query: '表', startOffset: 0, endOffset: 2 },
        { noteId: 'note-a', title: '链表笔记' },
      ),
    ).toBe('invalid')
    expect(invalid.state.content).toBe('@链')

    const disabled = mountEditor({ content: '@链', disabled: true })
    await flush()
    expect(
      disabled.editorRef.value?.replaceMentionQuery(
        { query: '链', startOffset: 0, endOffset: 2 },
        { noteId: 'note-a', title: '链表笔记' },
      ),
    ).toBe('disabled')
  })
})
