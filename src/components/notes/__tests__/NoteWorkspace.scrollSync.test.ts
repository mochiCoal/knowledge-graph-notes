// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive } from 'vue'
import { createFakeNode, flush, renderer, type FakeNode } from '@/test/webNodeRenderer'

interface FakeAnchor {
  line: number
  docTop: number
}

interface FakeTextarea {
  scrollTop: number
  scrollHeight: number
  clientHeight: number
  selectionStart: number
  selectionEnd: number
  focus: () => void
  setSelectionRange: (s: number, e: number) => void
}

interface FakePreview {
  scrollTop: number
  scrollHeight: number
  clientHeight: number
  querySelectorAll: (selector: string) => Array<{
    getAttribute: (name: string) => string | null
    getBoundingClientRect: () => { top: number }
  }>
  getBoundingClientRect: () => { top: number }
}

const panesMockState = vi.hoisted(() => ({
  textarea: null as unknown,
  preview: null as unknown,
  emitScroll: null as null | ((event?: unknown) => void),
  closeFind: vi.fn(),
  closeOutline: vi.fn(),
}))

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
}))

vi.mock('vue-router', () => ({
  useRoute: () => routerMock.route,
  useRouter: () => ({ push: routerMock.push, replace: routerMock.replace }),
}))

vi.mock('@/components/notes/MarkdownEditorPanes.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'MarkdownEditorPanesStub',
      props: ['modelValue', 'mode'],
      emits: ['update:modelValue', 'keydown', 'scroll', 'linkClick'],
      setup(_props, { emit, expose }) {
        panesMockState.emitScroll = (event?: unknown) => emit('scroll', event ?? { type: 'scroll' })
        expose({
          get textarea() {
            return panesMockState.textarea
          },
          get preview() {
            return panesMockState.preview
          },
          closeFind: panesMockState.closeFind,
          closeOutline: panesMockState.closeOutline,
        })
        return () => h('div', { class: 'panes-stub' })
      },
    }),
  }
})

vi.mock('@/stores/notes', () => ({ useNotesStore: () => stateMock.notes }))
vi.mock('@/stores/app', () => ({ useAppStore: () => stateMock.app }))
vi.mock('@/stores/workspace', () => ({ useWorkspaceStore: () => stateMock.workspace }))
vi.mock('@/stores/aiCards', () => ({ useAiCardsStore: () => stateMock.aiCards }))
vi.mock('@/services/review', () => ({
  parseReviewError: (error: unknown) => ({
    code: null,
    message: error instanceof Error ? error.message : String(error),
  }),
  reviewApi: { getNoteReviewSummary: vi.fn(async () => ({ active_count: 0 })) },
}))
vi.mock('@/services/trash', () => ({ trashApi: {} }))
vi.mock('@/services/markdownFiles', () => ({ exportNoteToMarkdown: vi.fn() }))
vi.mock('@/utils/markdown', () => ({ renderMarkdown: () => '' }))

vi.mock('@/components/common/AppIcon.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/common/ConfirmDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/notes/AiSelectionCardDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/notes/MarkdownImportDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/notes/NoteHistoryDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/notes/SaveStatusIndicator.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/notes/SelectionCardPreviewDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})

import NoteWorkspace from '@/components/notes/NoteWorkspace.vue'

describe('NoteWorkspace E07 分屏滚动锚点同步（V19 / D11）', () => {
  const mountedApps: Array<{ unmount: () => void }> = []
  let rafCallbacks: Map<number, FrameRequestCallback>
  let rafSeq: number
  let rafSpy: ReturnType<typeof vi.fn>
  let lineHeight: string
  let textareaEl: FakeTextarea
  let previewEl: FakePreview
  let anchorDefs: FakeAnchor[]
  const PREVIEW_VIEW_TOP = 100

  beforeEach(() => {
    ;(globalThis as unknown as { Document?: unknown }).Document = class Document {}
    rafCallbacks = new Map()
    rafSeq = 0
    lineHeight = '20px'
    anchorDefs = []

    rafSpy = vi.fn((cb: FrameRequestCallback) => {
      rafSeq += 1
      rafCallbacks.set(rafSeq, cb)
      return rafSeq
    })
    vi.stubGlobal('window', {
      requestAnimationFrame: rafSpy,
      cancelAnimationFrame: vi.fn((id: number) => {
        rafCallbacks.delete(id)
      }),
      getComputedStyle: () => ({ lineHeight }),
      setTimeout: (fn: () => void, ms?: number) => setTimeout(fn, ms),
      clearTimeout: (id: number) => clearTimeout(id),
    })

    textareaEl = {
      scrollTop: 0,
      scrollHeight: 2200,
      clientHeight: 400,
      selectionStart: 0,
      selectionEnd: 0,
      focus: () => {},
      setSelectionRange: () => {},
    }
    previewEl = {
      scrollTop: 0,
      scrollHeight: 3500,
      clientHeight: 500,
      getBoundingClientRect: () => ({ top: PREVIEW_VIEW_TOP }),
      querySelectorAll: (selector: string) => {
        if (selector !== '[data-source-line]') return []
        return anchorDefs.map((item) => ({
          getAttribute: (name: string) =>
            name === 'data-source-line' ? String(item.line) : null,
          getBoundingClientRect: () => ({
            // 模拟相对文档偏移 docTop 的块：视图 top 随预览 scrollTop 变化
            top: PREVIEW_VIEW_TOP + item.docTop - previewEl.scrollTop,
          }),
        }))
      },
    }
    panesMockState.textarea = textareaEl
    panesMockState.preview = previewEl

    stateMock.notes = {
      selectedPointId: 'kp-1',
      selectedPoint: { id: 'kp-1', title: '线性表' },
      selectedCourse: { id: 'course-1', name: '数据结构' },
      selectedPointPath: [{ id: 'kp-1', title: '线性表' }],
      note: {
        id: 'note-1',
        knowledge_point_id: 'kp-1',
        title: '笔记',
        content: '正文',
        created_at: '2026-01-01T00:00:00Z',
        updated_at: '2026-01-01T00:00:00Z',
      },
      draft: { title: '笔记', content: '正文' },
      saveStatus: 'saved',
      lastSavedAt: '2026-01-01T00:00:00Z',
      isLoadingNote: false,
      loadFailed: false,
      errorMessage: '',
      recoveryDraft: null,
      restoreRecoveryDraft: vi.fn(),
      discardRecoveryDraft: vi.fn(),
      flushSave: vi.fn(async () => true),
      saveNow: vi.fn(),
      updateTitle: vi.fn(),
      updateContent: vi.fn(),
      retryLoad: vi.fn(),
      dismissError: vi.fn(),
    }
    stateMock.app = { focusMode: false }
    stateMock.workspace = reactive({
      editorMode: 'split',
      sidebarCollapsed: false,
      metaOpen: true,
      positions: new Map(),
      toggleSidebar: vi.fn(),
      toggleMeta: vi.fn(),
      setEditorMode: (mode: string) => {
        ;(stateMock.workspace as { editorMode: string }).editorMode = mode
      },
    })
    stateMock.aiCards = {
      undoBanner: null,
      undoBusy: false,
      dismissUndoBanner: vi.fn(),
      undoLastApply: vi.fn(),
      resetSession: vi.fn(),
    }
  })

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
    rafCallbacks.clear()
    vi.unstubAllGlobals()
  })

  function mountWorkspace(): FakeNode {
    const root = createFakeNode('root')
    const app = renderer.createApp(NoteWorkspace)
    app.component(
      'RouterLink',
      defineComponent({ inheritAttrs: false, setup: () => () => h('a') }),
    )
    mountedApps.push(app)
    app.mount(root)
    return root
  }

  function flushRaf(): void {
    const entries = [...rafCallbacks.entries()]
    rafCallbacks.clear()
    for (const [, cb] of entries) cb(performance.now())
  }

  function scrollEditorTo(top: number): void {
    textareaEl.scrollTop = top
    panesMockState.emitScroll?.({ type: 'scroll' })
  }

  it('含代码块/表格的非均匀块高时按源行锚点对齐预览顶部，且连续滚动事件 rAF 不叠加', async () => {
    // 预览各块文档内偏移：行0->0，行20（大代码块后）->1500，行40（表格）->2600，行60->3400
    // 编辑区 editorMax=1800，lineHeight=20px；预览 previewMax=3000
    anchorDefs = [
      { line: 0, docTop: 0 },
      { line: 20, docTop: 1500 },
      { line: 40, docTop: 2600 },
      { line: 60, docTop: 3400 },
    ]
    mountWorkspace()
    await flush()
    flushRaf()
    rafSpy.mockClear()

    scrollEditorTo(200) // 第 10 行 → 在 line0(0) 与 line20(1500) 之间 → 750
    scrollEditorTo(200)
    scrollEditorTo(200)
    expect(rafCallbacks.size).toBe(1)
    expect(rafSpy).toHaveBeenCalledTimes(1)
    flushRaf()
    expect(rafCallbacks.size).toBe(0)
    expect(previewEl.scrollTop).toBe(750)

    // 顶部可见源行为 30（scrollTop=600）：在 line20(1500) 与 line40(2600) 中点 → 2050
    scrollEditorTo(600)
    flushRaf()
    expect(previewEl.scrollTop).toBe(2050)
  })

  it('无锚点或无法读取 lineHeight 时回退比例算法，输出受预览最大滚动范围约束', async () => {
    anchorDefs = []
    mountWorkspace()
    await flush()

    // editorMax=1800，editor.scrollTop=900（一半）→ previewMax=3000 的一半 1500
    scrollEditorTo(900)
    flushRaf()
    expect(previewEl.scrollTop).toBe(1500)

    // 有锚点但 lineHeight 不可用（getComputedStyle 返回空）→ 比例回退
    anchorDefs = [
      { line: 0, docTop: 0 },
      { line: 20, docTop: 2800 },
    ]
    lineHeight = ''
    scrollEditorTo(450) // 1/4
    flushRaf()
    expect(previewEl.scrollTop).toBe(750)
  })

  it('非 split 模式不同步滚动；从 preview 或 edit 切入 split 时立即触发一次 rAF 首次同步', async () => {
    anchorDefs = [{ line: 0, docTop: 0 }, { line: 100, docTop: 3000 }]
    mountWorkspace()
    await flush()

    const workspace = stateMock.workspace as { editorMode: string }
    workspace.editorMode = 'preview'
    await nextTick()
    previewEl.scrollTop = 123
    scrollEditorTo(800)
    flushRaf()
    expect(previewEl.scrollTop).toBe(123)

    // preview → split 首次同步：editorScrollTop=800（行40）在 line0(0) 与 line100(3000) 间 → 1200
    workspace.editorMode = 'split'
    await nextTick()
    flushRaf()
    expect(previewEl.scrollTop).toBe(1200)
  })
})
