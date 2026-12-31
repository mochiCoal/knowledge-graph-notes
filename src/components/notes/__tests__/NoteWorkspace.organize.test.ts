// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { createRenderer } from '@vue/runtime-core'
import type { RowMenuAction } from '@/components/common/RowMenu.vue'

const routerMock = vi.hoisted(() => ({
  route: { query: {} as Record<string, unknown>, name: 'notes' },
  push: vi.fn(),
  replace: vi.fn(),
}))

const stateMock = vi.hoisted(() => ({
  notes: null as Record<string, unknown> | null,
  app: null as Record<string, unknown> | null,
  workspace: null as Record<string, unknown> | null,
  aiCards: null as Record<string, unknown> | null,
  order: [] as string[],
}))

const reviewMock = vi.hoisted(() => ({
  getNoteReviewSummary: vi.fn(async (_noteId: string) => ({ active_count: 0 })),
}))
const showMenu = vi.hoisted(() => vi.fn())
vi.mock('@/components/common/RowMenu.vue', () => ({
  default: { methods: { open: showMenu }, render: () => null },
}))

vi.mock('vue-router', () => ({
  useRoute: () => routerMock.route,
  useRouter: () => ({ push: routerMock.push, replace: routerMock.replace }),
}))

vi.mock('@/stores/notes', () => ({
  useNotesStore: () => stateMock.notes,
}))
vi.mock('@/stores/app', () => ({
  useAppStore: () => stateMock.app,
}))
vi.mock('@/stores/workspace', () => ({
  useWorkspaceStore: () => stateMock.workspace,
}))
vi.mock('@/stores/aiCards', () => ({
  useAiCardsStore: () => stateMock.aiCards,
}))
vi.mock('@/services/review', () => ({
  parseReviewError: (error: unknown) => ({
    code: null,
    message: error instanceof Error ? error.message : String(error),
  }),
  reviewApi: reviewMock,
}))
vi.mock('@/services/trash', () => ({ trashApi: {} }))
vi.mock('@/services/markdownFiles', () => ({ exportNoteToMarkdown: vi.fn() }))
vi.mock('@/utils/markdown', () => ({ renderMarkdown: () => '' }))

vi.mock('@/components/common/AppIcon.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'Stub0',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})
vi.mock('@/components/common/ConfirmDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'Stub1',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})
vi.mock('@/components/notes/AiSelectionCardDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'Stub2',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})
vi.mock('@/components/notes/MarkdownImportDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'Stub3',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})
vi.mock('@/components/notes/NoteHistoryDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'Stub4',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})
vi.mock('@/components/notes/SaveStatusIndicator.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'Stub5',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})
vi.mock('@/components/notes/SelectionCardPreviewDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'Stub6',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})

import NoteWorkspace from '@/components/notes/NoteWorkspace.vue'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  setSelectionRange: (start: number, end: number) => void
  focus: (options?: unknown) => void
  scrollIntoView: (options?: unknown) => void
  value: string
  style: Record<string, string>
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
    setSelectionRange: () => {},
    focus: () => {},
    scrollIntoView: () => {},
    value: '',
    style: {},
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

async function flush(): Promise<void> {
  for (let round = 0; round < 6; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

describe('NoteWorkspace AI 整理入口', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    ;(globalThis as unknown as { Document?: unknown }).Document = class Document {}
    stateMock.order = []
    routerMock.push.mockReset().mockImplementation(async () => {
      stateMock.order.push('push')
    })
    routerMock.replace.mockReset()
    reviewMock.getNoteReviewSummary.mockReset().mockResolvedValue({ active_count: 0 })

    const notes: Record<string, unknown> = {
      selectedPointId: 'kp-1',
      selectedPoint: { id: 'kp-1', title: '线性表' },
      selectedCourse: { id: 'course-1', name: '数据结构' },
      selectedPointPath: [{ id: 'kp-1', title: '线性表' }],
      note: {
        id: 'note-old',
        knowledge_point_id: 'kp-1',
        title: '链表笔记',
        content: '正文',
        created_at: '2026-01-01T00:00:00Z',
        updated_at: '2026-01-01T00:00:00Z',
      },
      draft: { title: '链表笔记', content: '正文' },
      saveStatus: 'saved',
      lastSavedAt: '2026-01-01T00:00:00Z',
      isLoadingNote: false,
      loadFailed: false,
      errorMessage: '',
      flushSave: vi.fn(async () => {
        stateMock.order.push('flush')
        notes.note = {
          ...(notes.note as Record<string, unknown>),
          id: 'note-new',
          updated_at: '2026-01-02T00:00:00Z',
        }
        return true
      }),
      saveNow: vi.fn(),
      updateTitle: vi.fn(),
      updateContent: vi.fn(),
      retryLoad: vi.fn(),
      dismissError: vi.fn(),
    }
    stateMock.notes = notes
    stateMock.app = { focusMode: false }
    stateMock.workspace = {
      sidebarCollapsed: false,
      metaOpen: true,
      editorMode: 'edit',
      positions: new Map(),
      toggleSidebar: vi.fn(),
      toggleMeta: vi.fn(),
      setEditorMode: vi.fn(),
    }
    stateMock.aiCards = {
      undoBanner: null,
      undoBusy: false,
      dismissUndoBanner: vi.fn(),
      undoLastApply: vi.fn(),
      resetSession: vi.fn(),
    }
  })

  afterEach(() => {
    showMenu.mockReset()
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  function mountWorkspace() {
    const root = createFakeNode('root')
    const app = renderer.createApp(NoteWorkspace)
    app.component(
      'RouterLink',
      defineComponent({
        inheritAttrs: false,
        setup() {
          return () => h('a')
        },
      }),
    )
    mountedApps.push(app)
    app.mount(root)
    return root
  }

  function openMenu(root: FakeNode, name: string): RowMenuAction[] {
    const button = allNodes(root).find(
      (node) =>
        node.type === 'button' &&
        node.props['aria-label'] === name,
    )
    expect(button).toBeDefined()
    ;(button!.props.onClick as () => void)()
    const actions = showMenu.mock.lastCall![1] as () => RowMenuAction[]
    return actions()
  }

  async function clickAiOrganize(root: FakeNode): Promise<void> {
    const ai = openMenu(root, '更多操作').find(item => item.label === 'AI 整理')!
    expect(ai.disabled).toBeFalsy()
    await ai.run()
  }

  it('编辑时仅保留常用操作，制卡与笔记管理分组，删除沿用确认入口', async () => {
    const root = mountWorkspace()
    await flush()
    const actions = openMenu(root, '更多操作')
    expect(actions.map(a => a.label)).toEqual([
      'AI 整理', expect.stringContaining('复习卡片'), '导入 Markdown', '导出 Markdown', '历史版本', '删除笔记',
    ])
    expect(actions[actions.length - 1]?.danger).toBe(true)
    expect(openMenu(root, '制卡').map(a => a.label)).toEqual(['插入问答卡模板', '插入挖空卡模板', 'AI 制卡'])
    expect(allNodes(root).some(n => n.props.class === 'toolbar-link point-picker')).toBe(false)
  })

  it('预览时更多菜单保留制卡入口，未保存的新笔记不能查看历史或删除', async () => {
    stateMock.workspace!.editorMode = 'preview'
    stateMock.notes!.note = null
    const root = mountWorkspace()
    await flush()
    const actions = openMenu(root, '更多操作')
    expect(actions.map(a => a.label)).toContain('插入问答卡模板')
    expect(actions.map(a => a.label)).not.toContain('删除笔记')
    expect(actions.find(a => a.label === '历史版本')?.disabled).toBe(true)
  })

  it('先 flushSave 再携带最新 noteId 跳转学习助手整理路由', async () => {
    const root = mountWorkspace()
    await flush()

    await clickAiOrganize(root)
    await flush()

    expect(stateMock.order).toEqual(['flush', 'push'])
    expect(routerMock.push).toHaveBeenCalledWith({
      path: '/assistant',
      query: {
        mode: 'agent',
        kp: 'kp-1',
        draft: '整理当前笔记',
        note: 'note-new',
      },
    })
  })

  it('flushSave 失败时不跳转', async () => {
    ;(stateMock.notes!.flushSave as ReturnType<typeof vi.fn>).mockResolvedValue(false)
    const root = mountWorkspace()
    await flush()

    await clickAiOrganize(root)
    await flush()

    expect(stateMock.notes!.flushSave).toHaveBeenCalledTimes(1)
    expect(routerMock.push).not.toHaveBeenCalled()
  })
})
