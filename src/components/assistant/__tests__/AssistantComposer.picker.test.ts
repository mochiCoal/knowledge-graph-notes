// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, reactive, ref } from 'vue'
import { createRenderer } from '@vue/runtime-core'
import type { NoteSummary } from '@/types'
import type { ChatMentionInput, ChatMode } from '@/types/assistant'
import AssistantComposer from '../AssistantComposer.vue'
import {
  MENTION_PICKER_DUPLICATE_TEXT,
  MENTION_PICKER_EMPTY_TEXT,
  MENTION_PICKER_ERROR_TEXT,
  MENTION_PICKER_LIMIT_TEXT,
  MENTION_PICKER_LISTBOX_ID,
  MENTION_PICKER_LOADING_TEXT,
  MENTION_PICKER_MODE_HINTS,
} from '@/utils/assistantMentionPicker'

const pickerTest = vi.hoisted(() => ({
  notesList: async (..._args: unknown[]): Promise<NoteSummary[]> => [],
  notesSearch: async (..._args: unknown[]): Promise<NoteSummary[]> => [],
  editor: {
    emit: null as ((event: string, ...args: unknown[]) => void) | null,
    props: null as Record<string, unknown> | null,
    replaceResult: 'inserted' as 'inserted' | 'duplicate' | 'limit' | 'invalid' | 'disabled',
    replaceCalls: [] as Array<{ query: unknown; note: unknown }>,
    focusCalls: 0,
    focusAtEndCalls: 0,
  },
}))

vi.mock('@/services/notes', () => ({
  notesApi: {
    listNotes: (...args: unknown[]) => pickerTest.notesList(...args),
    searchNotes: (...args: unknown[]) => pickerTest.notesSearch(...args),
  },
}))

vi.mock('@/components/assistant/AssistantMentionEditor.vue', async () => {
  const { defineComponent: define, h: render } = await import('vue')
  return {
    default: define({
      name: 'AssistantMentionEditorStub',
      props: {
        modelValue: { type: String, default: '' },
        mentions: { type: Array, default: () => [] },
        mode: { type: String, default: 'agent' },
        disabled: { type: Boolean, default: false },
        invalid: { type: Boolean, default: false },
        describedBy: { type: String, default: undefined },
        pickerOpen: { type: Boolean, default: false },
        ariaExpanded: { type: Boolean, default: false },
        ariaControls: { type: String, default: undefined },
        ariaActivedescendant: { type: String, default: undefined },
      },
      emits: [
        'update:modelValue',
        'update:mentions',
        'send',
        'open-picker',
        'close-picker',
        'picker-move',
        'picker-confirm',
        'picker-close',
      ],
      setup(props, { emit, expose }) {
        pickerTest.editor.emit = emit as (event: string, ...args: unknown[]) => void
        pickerTest.editor.props = props as unknown as Record<string, unknown>
        expose({
          focus: () => {
            pickerTest.editor.focusCalls += 1
          },
          focusAtEnd: () => {
            pickerTest.editor.focusAtEndCalls += 1
          },
          setDraft: () => {},
          applyQuickPrompt: () => {},
          insertMention: () => 'inserted',
          clear: () => {},
          replaceMentionQuery: (query: unknown, note: unknown) => {
            pickerTest.editor.replaceCalls.push({ query, note })
            return pickerTest.editor.replaceResult
          },
        })
        return () => render('div', { class: 'stub-editor' }, props.modelValue)
      },
    }),
  }
})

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

async function flushMicrotasks(): Promise<void> {
  for (let round = 0; round < 8; round += 1) await Promise.resolve()
}

async function advance(ms: number): Promise<void> {
  await flushMicrotasks()
  vi.advanceTimersByTime(ms)
  await flushMicrotasks()
}

function makeSummary(index: number, overrides: Partial<NoteSummary> = {}): NoteSummary {
  return {
    id: `note-${index}`,
    knowledge_point_id: `kp-${index}`,
    title: `笔记 ${index}`,
    excerpt: `不应展示的摘要 ${index}`,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: `2026-12-${String(index).padStart(2, '0')}T00:00:00Z`,
    knowledge_point_title: `知识点 ${index}`,
    course_id: `course-${index}`,
    course_name: `课程 ${index}`,
    character_count: 10,
    tag_names: [],
    ...overrides,
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

interface MountOptions {
  content?: string
  mentions?: ChatMentionInput[]
  mode?: ChatMode
  disabled?: boolean
}

describe('AssistantComposer @ 笔记选择器', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    vi.useFakeTimers()
    pickerTest.notesList = async () => []
    pickerTest.notesSearch = async () => []
    pickerTest.editor.replaceResult = 'inserted'
    pickerTest.editor.replaceCalls = []
    pickerTest.editor.focusCalls = 0
    pickerTest.editor.focusAtEndCalls = 0
    pickerTest.editor.emit = null
    pickerTest.editor.props = null
  })

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
    vi.useRealTimers()
  })

  function mountComposer(options: MountOptions = {}) {
    const state = reactive({
      content: options.content ?? '',
      mentions: (options.mentions ?? []).map((mention) => ({ ...mention })),
    })
    const composerRef = ref<Record<string, unknown> | null>(null)
    const onSend = vi.fn()
    const onStop = vi.fn()
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(AssistantComposer, {
            ref: composerRef as never,
            modelValue: state.content,
            mentions: state.mentions,
            mode: options.mode ?? 'agent',
            busy: false,
            disabled: options.disabled ?? false,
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
    return { root, state, onSend, onStop }
  }

  function emitEditor(event: string, ...args: unknown[]) {
    pickerTest.editor.emit?.(event, ...args)
  }

  async function openPicker(query = '') {
    emitEditor('open-picker', {
      query,
      startOffset: 0,
      endOffset: query.length + 1,
    })
    await flushMicrotasks()
  }

  function findOptionByTitle(root: FakeNode, title: string): FakeNode {
    const match = allNodes(root).find(
      (node) =>
        node.props.role === 'option' && textOf(node).includes(`@${title}`),
    )
    expect(match, `未找到选项：${title}`).toBeDefined()
    return match as FakeNode
  }

  it('输入 @ 触发防抖加载：loading 后 listNotes 排序并截断 12 条，绑定 aria', async () => {
    const listSpy = vi.fn(async () =>
      Array.from({ length: 14 }, (_, index) => makeSummary(14 - index)),
    )
    pickerTest.notesList = listSpy
    const { root } = mountComposer({ content: '@' })
    await flushMicrotasks()
    expect(pickerTest.editor.props?.pickerOpen).toBe(false)

    await openPicker('')
    expect(pickerTest.editor.props?.pickerOpen).toBe(true)
    expect(pickerTest.editor.props?.ariaExpanded).toBe(true)
    expect(pickerTest.editor.props?.ariaControls).toBe(MENTION_PICKER_LISTBOX_ID)
    expect(pickerTest.editor.props?.ariaActivedescendant).toBeUndefined()
    expect(textOf(root)).toContain(MENTION_PICKER_LOADING_TEXT)
    expect(textOf(root)).toContain('最近笔记')
    expect(textOf(root)).not.toContain('Enter 发送')
    expect(textOf(root)).toContain(MENTION_PICKER_MODE_HINTS.agent)

    await advance(100)
    expect(listSpy).not.toHaveBeenCalled()
    await advance(50)
    expect(listSpy).toHaveBeenCalledTimes(1)

    const options = allNodes(root).filter((node) => node.props.role === 'option')
    expect(options).toHaveLength(12)
    expect(textOf(root)).toContain('Enter 选择')
    expect(textOf(root)).toContain('@笔记 14')
    expect(textOf(root)).toContain('课程 14 / 知识点 14')
    expect(textOf(root)).not.toContain('正文摘要')
    expect(textOf(root)).not.toContain('@笔记 2')
    expect(pickerTest.editor.props?.ariaActivedescendant).toBe(
      'assistant-mention-option-0',
    )
  })

  it('查询变化重置防抖，输入停止后只请求最终查询', async () => {
    const searchSpy = vi.fn(async () => [makeSummary(1, { title: '链表笔记' })])
    pickerTest.notesSearch = searchSpy
    const { root } = mountComposer({ content: '@链表' })
    await flushMicrotasks()

    await openPicker('链')
    await advance(100)
    await openPicker('链表')
    await advance(149)
    expect(searchSpy).not.toHaveBeenCalled()
    await advance(1)
    expect(searchSpy).toHaveBeenCalledTimes(1)
    expect(searchSpy).toHaveBeenCalledWith('链表')
    expect(textOf(root)).toContain('搜索「链表」')
    expect(allNodes(root).filter((node) => node.type === 'mark').map(textOf)).toEqual(['链表'])
    expect(textOf(root)).toContain('@链表笔记')
  })

  it('旧查询响应返回较晚时不覆盖新查询结果', async () => {
    const pending = new Map<string, ReturnType<typeof deferred<NoteSummary[]>>>()
    const searchSpy = vi.fn((query: string) => {
      const request = deferred<NoteSummary[]>()
      pending.set(query, request)
      return request.promise
    })
    pickerTest.notesSearch = searchSpy as unknown as (...args: unknown[]) => Promise<NoteSummary[]>
    const { root } = mountComposer({ content: '@' })
    await flushMicrotasks()

    await openPicker('a')
    await advance(150)
    expect(searchSpy).toHaveBeenCalledWith('a')

    await openPicker('ab')
    await advance(150)
    expect(searchSpy).toHaveBeenCalledWith('ab')

    pending.get('ab')?.resolve([makeSummary(2, { title: '新结果笔记' })])
    await flushMicrotasks()
    expect(textOf(root)).toContain('@新结果笔记')

    pending.get('a')?.resolve([makeSummary(1, { title: '旧结果笔记' })])
    await flushMicrotasks()
    expect(textOf(root)).toContain('@新结果笔记')
    expect(textOf(root)).not.toContain('@旧结果笔记')
  })

  it('键盘上下切换选择项，确认后替换查询并关闭选择器', async () => {
    pickerTest.notesList = async () => [
      makeSummary(1, { title: '链表笔记', updated_at: '2026-12-05T00:00:00Z' }),
      makeSummary(2, { title: '数组笔记', updated_at: '2026-12-04T00:00:00Z' }),
    ]
    const { root } = mountComposer({ content: '@' })
    await flushMicrotasks()
    await openPicker('')
    await advance(150)
    expect(pickerTest.editor.props?.ariaActivedescendant).toBe(
      'assistant-mention-option-0',
    )

    emitEditor('picker-move', 1)
    await flushMicrotasks()
    expect(pickerTest.editor.props?.ariaActivedescendant).toBe(
      'assistant-mention-option-1',
    )
    const options = allNodes(root).filter((node) => node.props.role === 'option')
    expect(options[1]?.props['aria-selected']).toBe('true')

    emitEditor('picker-move', 1)
    await flushMicrotasks()
    expect(pickerTest.editor.props?.ariaActivedescendant).toBe(
      'assistant-mention-option-0',
    )

    emitEditor('picker-move', -1)
    await flushMicrotasks()
    emitEditor('picker-confirm')
    await flushMicrotasks()
    expect(pickerTest.editor.replaceCalls).toEqual([
      {
        query: { query: '', startOffset: 0, endOffset: 1 },
        note: { noteId: 'note-2', title: '数组笔记' },
      },
    ])
    expect(pickerTest.editor.props?.pickerOpen).toBe(false)
    expect(pickerTest.editor.props?.ariaExpanded).toBe(false)
    expect(pickerTest.editor.props?.ariaControls).toBeUndefined()
    expect(pickerTest.editor.props?.ariaActivedescendant).toBeUndefined()
    expect(textOf(root)).not.toContain(MENTION_PICKER_MODE_HINTS.agent)
  })

  it('鼠标按下选项选中并关闭，悬停更新高亮', async () => {
    pickerTest.notesList = async () => [
      makeSummary(1, { title: '链表笔记', updated_at: '2026-12-05T00:00:00Z' }),
      makeSummary(2, { title: '数组笔记', updated_at: '2026-12-04T00:00:00Z' }),
    ]
    const { root } = mountComposer({ content: '@' })
    await flushMicrotasks()
    await openPicker('')
    await advance(150)

    const second = findOptionByTitle(root, '数组笔记')
    ;(second.props.onMousemove as () => void)()
    await flushMicrotasks()
    expect(second.props['aria-selected']).toBe('true')

    const event = { preventDefault: vi.fn() }
    ;(second.props.onMousedown as (event: unknown) => void)(event)
    expect(event.preventDefault).toHaveBeenCalled()
    await flushMicrotasks()
    expect(pickerTest.editor.replaceCalls[0]).toEqual({
      query: { query: '', startOffset: 0, endOffset: 1 },
      note: { noteId: 'note-2', title: '数组笔记' },
    })
    expect(pickerTest.editor.props?.pickerOpen).toBe(false)
  })

  it('重复选择提示并关闭选择器，保留原内容', async () => {
    pickerTest.notesSearch = async () => [makeSummary(1, { title: '链表笔记' })]
    pickerTest.editor.replaceResult = 'duplicate'
    const { root, state } = mountComposer({
      content: '@链表笔记 整理',
      mentions: [{ noteId: 'note-1', title: '链表笔记', startOffset: 0, endOffset: 5 }],
    })
    await flushMicrotasks()
    await openPicker('链')
    await advance(150)
    emitEditor('picker-confirm')
    await flushMicrotasks()
    expect(textOf(root)).toContain(MENTION_PICKER_DUPLICATE_TEXT)
    expect(pickerTest.editor.props?.pickerOpen).toBe(false)
    expect(state.content).toBe('@链表笔记 整理')
    expect(state.mentions).toHaveLength(1)
  })

  it('达到 5 篇上限时提示且不插入，选择器保持打开', async () => {
    pickerTest.notesList = async () => [makeSummary(1, { title: '链表笔记' })]
    pickerTest.editor.replaceResult = 'limit'
    const { root } = mountComposer({ content: '@' })
    await flushMicrotasks()
    await openPicker('')
    await advance(150)
    emitEditor('picker-confirm')
    await flushMicrotasks()
    expect(textOf(root)).toContain(MENTION_PICKER_LIMIT_TEXT)
    expect(pickerTest.editor.props?.pickerOpen).toBe(true)
    expect(pickerTest.editor.props?.ariaExpanded).toBe(true)
  })

  it('空结果显示提示，错误显示重试并重新加载', async () => {
    pickerTest.notesSearch = async () => []
    const empty = mountComposer({ content: '@zz' })
    await flushMicrotasks()
    await openPicker('zz')
    await advance(150)
    expect(textOf(empty.root)).toContain(MENTION_PICKER_EMPTY_TEXT)
    expect(textOf(empty.root)).toContain('Esc 关闭')
    expect(textOf(empty.root)).not.toContain('Enter 选择')

    let calls = 0
    pickerTest.notesList = async () => {
      calls += 1
      if (calls === 1) throw new Error('加载失败')
      return [makeSummary(2, { title: '恢复笔记' })]
    }
    const error = mountComposer({ content: '@' })
    await flushMicrotasks()
    await openPicker('')
    await advance(150)
    expect(textOf(error.root)).toContain(MENTION_PICKER_ERROR_TEXT)
    const retry = allNodes(error.root).find(
      (node) => node.type === 'button' && textOf(node).trim() === '重试',
    )
    expect(retry).toBeDefined()
    ;(retry?.props.onClick as (() => void) | undefined)?.()
    await flushMicrotasks()
    expect(calls).toBe(2)
    expect(textOf(error.root)).toContain('@恢复笔记')
    expect(textOf(error.root)).not.toContain(MENTION_PICKER_ERROR_TEXT)
  })

  it('关闭选择器会取消待执行搜索，禁用态不打开选择器', async () => {
    const searchSpy = vi.fn(async () => [])
    pickerTest.notesSearch = searchSpy
    const { root } = mountComposer({ content: '@链' })
    await flushMicrotasks()
    await openPicker('链')
    emitEditor('close-picker')
    await flushMicrotasks()
    expect(pickerTest.editor.props?.pickerOpen).toBe(false)
    await advance(200)
    expect(searchSpy).not.toHaveBeenCalled()
    expect(textOf(root)).not.toContain(MENTION_PICKER_MODE_HINTS.agent)

    const disabled = mountComposer({ content: '@', disabled: true })
    await flushMicrotasks()
    await openPicker('')
    expect(pickerTest.editor.props?.pickerOpen).toBe(false)
    expect(textOf(disabled.root)).not.toContain(MENTION_PICKER_MODE_HINTS.agent)
  })

  it('qa 模式展示检索范围提示', async () => {
    pickerTest.notesList = async () => [makeSummary(1, { title: '链表笔记' })]
    const { root } = mountComposer({ content: '@', mode: 'qa' })
    await flushMicrotasks()
    await openPicker('')
    expect(textOf(root)).toContain(MENTION_PICKER_MODE_HINTS.qa)
  })
})
