// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'

const notesStoreMock = vi.hoisted(() => ({
  draft: { title: '', content: '' },
  flushSave: vi.fn(),
  restoreVersion: vi.fn(),
}))
const listNoteVersionsMock = vi.hoisted(() => vi.fn())
const getNoteVersionMock = vi.hoisted(() => vi.fn())
const createNoteVersionMock = vi.hoisted(() => vi.fn())

vi.mock('@/stores/notes', () => ({ useNotesStore: () => notesStoreMock }))

vi.mock('@/services/notes', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/notes')>()
  return {
    ...actual,
    notesApi: {
      ...actual.notesApi,
      listNoteVersions: listNoteVersionsMock,
      getNoteVersion: getNoteVersionMock,
      createNoteVersion: createNoteVersionMock,
    },
  }
})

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

vi.mock('@/components/common/ConfirmDialog.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'ConfirmDialogStub',
      props: {
        open: Boolean,
        title: String,
        message: String,
        confirmText: String,
        busy: Boolean,
      },
      emits: ['cancel', 'confirm'],
      setup(props, { emit }) {
        return () =>
          props.open
            ? h('div', { class: 'mock-confirm' }, [
                h('p', props.message),
                h(
                  'button',
                  { type: 'button', onClick: () => emit('confirm') },
                  props.confirmText || '确认',
                ),
              ])
            : null
      },
    }),
  }
})

import { defineComponent, h, reactive } from 'vue'
import NoteHistoryDialog from '../NoteHistoryDialog.vue'
import type { Note, NoteVersionDetail, NoteVersionSummary } from '@/types'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  value?: string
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
  for (let round = 0; round < 5; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function findButton(root: FakeNode, label: string): FakeNode {
  const node = allNodes(root).find(
    (item) => item.type === 'button' && textOf(item).trim() === label,
  )
  expect(node, `未找到按钮：${label}`).toBeDefined()
  return node as FakeNode
}

function tap(node: FakeNode): void {
  const handler = node.props.onClick
  expect(typeof handler).toBe('function')
  ;(handler as () => void)()
}

function typeInto(node: FakeNode, value: string): void {
  node.value = value
  const onInput = node.props.onInput
  if (typeof onInput === 'function') onInput({ target: node })
  for (const handler of node.listeners.input ?? []) handler({ target: node })
}

function summary(id: string, overrides: Partial<NoteVersionSummary> = {}): NoteVersionSummary {
  return {
    id,
    note_id: 'note-1',
    title: '旧标题',
    source: 'auto',
    label: null,
    created_at: '2026-12-20T08:00:00Z',
    char_count: 8,
    content_hash: 'hash',
    ...overrides,
  }
}

function detail(id: string, content: string, overrides: Partial<NoteVersionDetail> = {}): NoteVersionDetail {
  return {
    ...summary(id),
    content,
    ...overrides,
  }
}

function makeRestoredNote(content = '旧内容'): Note {
  return {
    id: 'note-1',
    knowledge_point_id: 'kp-1',
    title: '旧标题',
    content,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-22T00:00:00Z',
  }
}

describe('NoteHistoryDialog 版本对比、保存与恢复', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    vi.stubGlobal('Document', class Document {})
    vi.stubGlobal('ShadowRoot', class ShadowRoot {})
    listNoteVersionsMock.mockReset()
    getNoteVersionMock.mockReset()
    createNoteVersionMock.mockReset()
    notesStoreMock.flushSave.mockReset()
    notesStoreMock.restoreVersion.mockReset()
    notesStoreMock.draft = { title: '当前标题', content: '第一行\n当前修改' }
    listNoteVersionsMock.mockResolvedValue([summary('v1')])
    getNoteVersionMock.mockResolvedValue(detail('v1', '第一行\n旧内容'))
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  async function mountDialog(handlers: { onRestored?: (note: Note) => void; onClose?: () => void } = {}) {
    const state = reactive({ open: false })
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(NoteHistoryDialog, {
            open: state.open,
            noteId: 'note-1',
            onRestored: handlers.onRestored,
            onClose: handlers.onClose,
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

  it('加载版本列表并展示标题与行级差异', async () => {
    const root = await mountDialog()
    expect(listNoteVersionsMock).toHaveBeenCalledWith('note-1', 50, 0)
    expect(getNoteVersionMock).toHaveBeenCalledWith('v1')
    const text = textOf(root)
    expect(text).toContain('保存当前为重要版本')
    expect(text).toContain('自动保存')
    expect(text).toContain('当前稿')
    expect(text).toContain('标题不同：左侧「旧标题」→ 右侧「当前标题」')
    expect(text).toContain('新增 1 行，删除 1 行，未变更 1 行')
    expect(text).toContain('旧内容')
    expect(text).toContain('当前修改')
    expect(textOf(findButton(root, '恢复到所选版本'))).toBe('恢复到所选版本')
  })

  it('恢复所选版本需确认并触发 restored 事件', async () => {
    const restoredNote = makeRestoredNote()
    notesStoreMock.restoreVersion.mockResolvedValueOnce(restoredNote)
    const restored = vi.fn()
    const root = await mountDialog({ onRestored: restored })
    tap(findButton(root, '恢复到所选版本'))
    await flush()
    expect(textOf(root)).toContain('恢复后将用「旧标题」')
    tap(findButton(root, '确认恢复'))
    await flush()
    expect(notesStoreMock.restoreVersion).toHaveBeenCalledWith('v1')
    expect(restored).toHaveBeenCalledWith(restoredNote)
  })

  it('恢复失败时展示中文错误且不触发 restored', async () => {
    notesStoreMock.restoreVersion.mockRejectedValueOnce(new Error('NOTE_TRASHED: 当前笔记已在回收站中'))
    const restored = vi.fn()
    const root = await mountDialog({ onRestored: restored })
    tap(findButton(root, '恢复到所选版本'))
    await flush()
    tap(findButton(root, '确认恢复'))
    await flush()
    expect(textOf(root)).toContain('当前笔记已在回收站中')
    expect(restored).not.toHaveBeenCalled()
  })

  it('创建手动重要版本前先保存当前稿并刷新列表', async () => {
    const v2 = summary('v2', {
      title: '当前标题',
      source: 'manual',
      label: '考前重点',
      char_count: 7,
    })
    notesStoreMock.flushSave.mockResolvedValue(true)
    createNoteVersionMock.mockResolvedValueOnce(v2)
    listNoteVersionsMock.mockResolvedValueOnce([summary('v1')]).mockResolvedValueOnce([v2, summary('v1')])
    getNoteVersionMock.mockImplementation(async (id: string) =>
      id === 'v2' ? detail('v2', '第一行\n当前修改', { title: '当前标题', source: 'manual', label: '考前重点' }) : detail('v1', '第一行\n旧内容'),
    )

    const root = await mountDialog()
    const labelInput = allNodes(root).find((node) => node.props['aria-label'] === '版本标签')
    expect(labelInput).toBeDefined()
    typeInto(labelInput as FakeNode, '  考前重点  ')
    await flush()
    tap(findButton(root, '保存当前版本'))
    await flush()
    await flush()

    expect(notesStoreMock.flushSave).toHaveBeenCalled()
    expect(createNoteVersionMock).toHaveBeenCalledWith('note-1', '考前重点')
    expect(textOf(root)).toContain('已保存为手动重要版本')
    expect(textOf(root)).toContain('手动重要版本')
    expect(textOf(root)).toContain('考前重点')
  })

  it('列表加载失败展示错误并可重试', async () => {
    listNoteVersionsMock
      .mockRejectedValueOnce(new Error('NOTE_NOT_FOUND: 笔记不存在'))
      .mockResolvedValueOnce([summary('v1')])
    const root = await mountDialog()
    expect(textOf(root)).toContain('历史版本加载失败：笔记不存在')
    tap(findButton(root, '重试'))
    await flush()
    await flush()
    expect(textOf(root)).toContain('自动保存')
  })
})
