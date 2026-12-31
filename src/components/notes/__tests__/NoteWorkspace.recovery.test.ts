// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive } from 'vue'
import { formatDateTime } from '@/utils/format'
import {
  allNodes,
  createFakeNode,
  findButton,
  flush,
  renderer,
  tap,
  textOf,
  type FakeNode,
} from '@/test/webNodeRenderer'

const routerMock = vi.hoisted(() => ({
  route: { query: {} as Record<string, unknown>, name: 'notes' },
  push: vi.fn(),
  replace: vi.fn(),
}))

const stateMock = vi.hoisted(() => ({
  preview: vi.fn(),
  notes: null as Record<string, unknown> | null,
  app: null as Record<string, unknown> | null,
  workspace: null as Record<string, unknown> | null,
  aiCards: null as Record<string, unknown> | null,
}))

vi.mock('vue-router', () => ({
  useRoute: () => routerMock.route,
  useRouter: () => ({ push: routerMock.push, replace: routerMock.replace }),
}))

vi.mock('@/stores/notes', () => ({ useNotesStore: () => stateMock.notes }))
vi.mock('@/stores/app', () => ({ useAppStore: () => stateMock.app }))
vi.mock('@/stores/workspace', () => ({ useWorkspaceStore: () => stateMock.workspace }))
vi.mock('@/stores/aiCards', () => ({ useAiCardsStore: () => stateMock.aiCards }))
vi.mock('@/services/review', () => ({
  parseReviewError: (error: unknown) => ({
    code: null,
    message: error instanceof Error ? error.message : String(error),
  }),
  reviewApi: {
    getNoteReviewSummary: vi.fn(async () => ({ active_count: 0 })),
    previewNoteCards: stateMock.preview,
  },
}))
vi.mock('@/services/trash', () => ({ trashApi: {} }))
vi.mock('@/services/markdownFiles', () => ({ exportNoteToMarkdown: vi.fn() }))
vi.mock('@/utils/markdown', () => ({ renderMarkdown: () => '' }))
vi.mock('@/components/common/BaseModal.vue', () => ({
  default: defineComponent({
    inheritAttrs: false,
    setup: (_, { slots }) => () => h('section', [slots.default?.(), slots.footer?.()]),
  }),
}))

vi.mock('@/components/common/AppIcon.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/common/ConfirmDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return { default: defineComponent({ inheritAttrs: false, setup: () => () => null }) }
})
vi.mock('@/components/notes/AiSelectionCardDialog.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return { default: defineComponent({
    inheritAttrs: false, props: { open: Boolean, session: Object },
    setup: props => () => props.open ? h('div', { class: 'offline-session', session: props.session }) : null,
  }) }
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
vi.mock('@/components/notes/SelectionCardPreviewDialog.vue', () => ({
  default: defineComponent({
    inheritAttrs: false,
    props: { open: Boolean, error: String },
    emits: ['confirm', 'cancel'],
    setup: (props, { emit }) => () => props.open ? h('div', [
      props.error,
      h('button', { onClick: () => emit('confirm') }, '确认卡片'),
      h('button', { onClick: () => emit('cancel') }, '取消卡片'),
    ]) : null,
  }),
}))

import NoteWorkspace from '@/components/notes/NoteWorkspace.vue'

function recoveryBanners(root: FakeNode): FakeNode[] {
  return allNodes(root).filter(
    (node) =>
      node.type === 'div' &&
      typeof node.props.class === 'string' &&
      node.props.class.includes('workspace-banner--recovery'),
  )
}

describe('NoteWorkspace 崩溃草稿恢复横幅（V14 / V15）', () => {
  const mountedApps: Array<{ unmount: () => void }> = []
  const ts = new Date('2026-12-28T10:20:30Z').getTime()

  beforeEach(() => {
    ;(globalThis as unknown as { Document?: unknown }).Document = class Document {}
    const notes: Record<string, unknown> = {
      selectedPointId: 'kp-1',
      selectedPoint: { id: 'kp-1', title: '线性表' },
      selectedCourse: { id: 'course-1', name: '数据结构' },
      selectedPointPath: [{ id: 'kp-1', title: '线性表' }],
      pointNotes: [['note-1', '链表笔记']],
      note: {
        id: 'note-1',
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
      recoveryDraft: null as { title: string; content: string; ts: number } | null,
      restoreRecoveryDraft: vi.fn(),
      discardRecoveryDraft: vi.fn(),
      flushSave: vi.fn(async () => true),
      saveNow: vi.fn(),
      updateTitle: vi.fn(),
      updateContent: vi.fn(),
      retryLoad: vi.fn(),
      dismissError: vi.fn(),
    }
    stateMock.notes = reactive(notes)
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
      closeSession: vi.fn(),
    }
  })

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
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
    for (const node of allNodes(root)) {
      if (node.type === 'textarea') {
        ;(node as unknown as { setSelectionRange: () => void }).setSelectionRange = () => {}
      }
    }
    return root
  }

  it('专注模式按需展开格式栏，进出时保留编辑节点、反向选区和双栏滚动位置', async () => {
    stateMock.app = reactive({ focusMode: false })
    stateMock.workspace = reactive({ ...stateMock.workspace, editorMode: 'split' })
    const root = mountWorkspace()
    await flush()
    const labeled = (label: string) => allNodes(root).find(n => n.props['aria-label'] === label)
    const editor = labeled('Markdown 编辑区')!
    const preview = allNodes(root).filter(n => n.props.class === 'note-pane__inner')[1]
    const position = { selectionStart: 0, selectionEnd: 2, selectionDirection: 'backward', scrollTop: 350, scrollLeft: 12 }
    Object.assign(editor, position)
    Object.assign(preview, { scrollTop: 410 })
    expect(labeled('Markdown 格式')).toBeDefined()
    tap(labeled('进入专注模式')!)
    await flush()
    expect(labeled('Markdown 格式')).toBeUndefined()
    tap(labeled('显示格式栏')!)
    await flush()
    expect(labeled('制卡')).toBeDefined()
    tap(labeled('退出专注模式')!)
    await flush()
    expect(labeled('Markdown 格式')).toBeDefined()
    expect(labeled('隐藏格式栏')).toBeUndefined()
    tap(labeled('进入专注模式')!)
    await flush()
    expect(labeled('Markdown 格式')).toBeUndefined()
    expect(labeled('Markdown 编辑区')).toBe(editor)
    expect(editor).toMatchObject(position)
    expect(preview).toMatchObject({ scrollTop: 410 })
    expect(stateMock.workspace.editorMode).toBe('split')
    expect(stateMock.notes!.updateContent).not.toHaveBeenCalled()
  })

  it('F8 忽略输入法和按键连发，隐藏格式栏时仍可通过选区菜单排版和制卡', async () => {
    vi.stubGlobal('window', { addEventListener: vi.fn(), removeEventListener: vi.fn() })
    stateMock.app = reactive({ focusMode: false })
    const root = mountWorkspace()
    await flush()
    const labeled = (label: string) => allNodes(root).find(n => n.props['aria-label'] === label)
    const press = labeled('笔记编辑区')!.props.onKeydown as (event: unknown) => void
    const event = { key: 'F8', preventDefault: vi.fn() }
    press({ ...event, isComposing: true })
    press({ ...event, keyCode: 229 })
    press({ ...event, key: 'Escape' })
    press({ ...event, ctrlKey: true })
    expect(event.preventDefault).not.toHaveBeenCalled()
    expect(stateMock.app.focusMode).toBe(false)
    press(event)
    press({ ...event, repeat: true })
    await flush()
    expect(labeled('Markdown 格式')).toBeUndefined()
    const editor = labeled('Markdown 编辑区')!
    Object.assign(editor, { selectionStart: 0, selectionEnd: 2, selectionDirection: 'forward' })
    ;(editor.props.onDblclick as (event: unknown) => void)({})
    await flush()
    const menu = labeled('正文选区操作')!
    expect(findButton(menu, '挖空卡')).toBeDefined()
    tap(findButton(menu, '加粗'))
    await flush()
    expect(stateMock.notes!.updateContent).toHaveBeenCalledWith('**正文**')
    press(event)
    await flush()
    expect(labeled('Markdown 格式')).toBeDefined()
  })

  it('切回原篇恢复反向选区和滚动位置', async () => {
    const notes = stateMock.notes!
    notes.sessionKey = 1
    const original = notes.note
    const root = mountWorkspace()
    await flush()
    const area = allNodes(root).find(n => n.type === 'textarea')!
    const setSelectionRange = vi.fn()
    Object.assign(area, { selectionStart: 0, selectionEnd: 2, selectionDirection: 'backward', scrollTop: 350, setSelectionRange })
    notes.note = { id: 'B', title: '另一篇', content: '其他' }
    notes.sessionKey = 2
    await flush()
    expect(setSelectionRange).toHaveBeenLastCalledWith(0, 0, undefined)
    notes.note = original
    notes.sessionKey = 3
    await flush()
    expect(setSelectionRange).toHaveBeenLastCalledWith(0, 2, 'backward')
    expect(area).toMatchObject({ scrollTop: 350 })
  })

  it.each(['应用', '切篇', '继续编辑', '恢复草稿'])('模板预览、取消与重复确认，%s时只接收有效操作', async action => {
    vi.stubGlobal('window', { addEventListener: vi.fn(), removeEventListener: vi.fn(), setTimeout, clearTimeout })
    const notes = stateMock.notes!
    Object.assign(notes, { draft: { title: '保留标题', content: '' }, sessionKey: 1, revision: 1 })
    stateMock.workspace!.sidebarCollapsed = true
    const root = mountWorkspace()
    await flush()
    tap(findButton(root, '本点笔记'))
    await nextTick()
    tap(findButton(root, '使用模板'))
    await nextTick()
    tap(findButton(root, '错题复盘'))
    await nextTick()
    expect(textOf(root)).toContain('## 错误原因')
    tap(findButton(root, '取消'))
    await nextTick()
    expect(notes.updateContent).not.toHaveBeenCalled()
    tap(findButton(root, '本点笔记'))
    await nextTick()
    tap(findButton(root, '使用模板'))
    await nextTick()
    tap(findButton(root, '错题复盘'))
    await nextTick()
    const submit = findButton(root, '使用此模板')
    if (action === '切篇') notes.sessionKey = 2
    if (action === '继续编辑' || action === '恢复草稿') {
      notes.revision = 2
      notes.draft = { title: '保留标题', content: action }
    }
    await nextTick()
    tap(submit)
    tap(submit)
    await flush()
    expect(notes.updateTitle).not.toHaveBeenCalled()
    if (action === '应用') {
      expect(notes.updateContent).toHaveBeenCalledOnce()
      expect(notes.updateContent).toHaveBeenCalledWith(expect.stringContaining('## 错误原因'))
    } else expect(notes.updateContent).not.toHaveBeenCalled()
  })

  it.each(['确认', '取消', '解析器改变答案', '多张卡', '切篇'])('问答选文保留换行和 emoji，%s时不会误写', async action => {
    vi.stubGlobal('window', {
      addEventListener: vi.fn(), removeEventListener: vi.fn(), clearTimeout,
      setTimeout: (fn: () => void, ms: number) => setTimeout(fn, ms === 220 ? 0 : ms),
      requestAnimationFrame: (fn: () => void) => setTimeout(fn, 0),
    })
    const selected = '闭区间 🔍\n左右端点都可能是答案。'
    const draft = reactive({ title: '课堂笔记', content: selected })
    const notes = stateMock.notes!
    Object.assign(notes, {
      draft, sessionKey: 1, revision: 1,
      updateContent: vi.fn((value: string) => { draft.content = value }),
    })
    const card = { kind: 'basic', back_md: action === '解析器改变答案' ? selected.replace('\n', ' ') : selected }
    stateMock.preview.mockReset().mockResolvedValue({ cards: action === '多张卡' ? [card, card] : [card], diagnostics: [] })
    const root = mountWorkspace()
    await flush()
    const area = allNodes(root).find(n => n.type === 'textarea')!
    const setSelectionRange = vi.fn()
    Object.assign(area, { selectionStart: 0, selectionEnd: selected.length, selectionDirection: 'backward', setSelectionRange })
    ;(area.props.onDblclick as (event: unknown) => void)({})
    await nextTick()
    tap(findButton(allNodes(root).find(n => n.props.class === 'selection-menu')!, '问答卡'))
    await flush()
    expect(stateMock.preview).toHaveBeenCalledWith({ content: '问题 :: ' + selected + ' #card', noteId: 'note-1' })
    expect(notes.updateContent).not.toHaveBeenCalled()
    if (action === '取消') {
      tap(findButton(root, '取消卡片'))
      await flush()
      expect(notes.updateContent).not.toHaveBeenCalled()
      expect(setSelectionRange).toHaveBeenLastCalledWith(0, selected.length, 'backward')
      return
    }
    const confirm = findButton(root, '确认卡片')
    tap(confirm)
    tap(confirm)
    await flush()
    if (action === '解析器改变答案' || action === '多张卡') {
      expect(textOf(root)).toContain('无法原样保留答案')
      expect(notes.updateContent).not.toHaveBeenCalled()
      return
    }
    expect(notes.updateContent).toHaveBeenCalledOnce()
    expect(draft.content).toBe(selected + '\n\n问题 :: ' + selected + ' #card')
    const undo = findButton(root, '撤销', true)
    if (action === '切篇') {
      notes.sessionKey = 2
      await nextTick()
      tap(undo)
      expect(notes.updateContent).toHaveBeenCalledOnce()
    } else {
      tap(undo)
      await flush()
      expect(draft.content).toBe(selected)
      expect(setSelectionRange).toHaveBeenLastCalledWith(0, selected.length, 'backward')
    }
  })

  it.each(['saved','failed','changed'])('离线选区制卡，首存 %s，只有有效回执传给对话框', async status => {
    vi.stubGlobal('window', { addEventListener:vi.fn(), removeEventListener:vi.fn(), setTimeout, clearTimeout })
    const notes = stateMock.notes!
    notes.note = null
    notes.sessionKey = 1
    notes.revision = 1
    notes.flushSave = vi.fn(async () => {
      if (status === 'failed') return false
      if (status === 'changed') notes.revision = 2
      notes.note = { id: 'C', content: '正文', title:'课堂' }
      return true
    })
    const root = mountWorkspace()
    await flush()
    const el = allNodes(root).find(n => n.type === 'textarea')!
    Object.assign(el,{selectionStart:0,selectionEnd:2,selectionDirection:'backward'})
    ;(el.props.onDblclick as (e:unknown) => void)({})
    await flush()
    expect(notes.flushSave).not.toHaveBeenCalled()
    const menu = allNodes(root).find(n => n.props.class === 'selection-menu')!
    tap(findButton(menu,'AI 制卡'))
    await flush()
    expect(notes.flushSave).toHaveBeenCalledOnce()
    const dialog = allNodes(root).find(n=>n.props.class === 'offline-session')
    if (status === 'saved') {
      expect(dialog?.props.session).toMatchObject({noteId:'C',selectedText:'正文',selectionStart:0,selectionEnd:2})
    } else expect(dialog).toBeUndefined()
    expect(notes.updateContent).not.toHaveBeenCalled()
  })

  it('默认无镜像时不显示横幅；有匹配 recoveryDraft 时显示时间文案与恢复/丢弃按钮', async () => {
    const root = mountWorkspace()
    await flush()
    expect(recoveryBanners(root)).toHaveLength(0)

    const notes = stateMock.notes!
    notes.recoveryDraft = { title: '旧标题', content: '未保存内容', ts }
    await nextTick()

    const banners = recoveryBanners(root)
    expect(banners).toHaveLength(1)
    expect(banners[0].props.role).toBe('status')
    expect(textOf(banners[0])).toContain(`检测到未保存的草稿 · ${formatDateTime(new Date(ts))}`)
    expect(textOf(banners[0])).not.toContain('未保存内容')

    tap(findButton(root, '恢复草稿', true))
    expect(notes.restoreRecoveryDraft).toHaveBeenCalledTimes(1)
    expect(notes.discardRecoveryDraft).not.toHaveBeenCalled()

    // 模拟 store 恢复后清空 recoveryDraft
    notes.recoveryDraft = null
    await nextTick()
    expect(recoveryBanners(root)).toHaveLength(0)

    notes.recoveryDraft = { title: '旧标题', content: '未保存内容', ts }
    await nextTick()
    tap(findButton(root, '丢弃', true))
    expect(notes.discardRecoveryDraft).toHaveBeenCalledTimes(1)

    notes.recoveryDraft = null
    await nextTick()
    expect(recoveryBanners(root)).toHaveLength(0)
  })
})
