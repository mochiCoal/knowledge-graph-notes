// @vitest-environment web-node
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { nextTick, reactive } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { useNotesStore } from '@/stores/notes'
import { workspaceNote, workspacePoints } from '@/test/workspaceFixtures'
import { allNodes, createFakeNode, findButton, renderer, tap, textOf } from '@/test/webNodeRenderer'
import NoteMetaPanel from '../NoteMetaPanel.vue'

const workspace = reactive({ metaTab: 'outline', toggleMeta: vi.fn() })
const resolveReference = vi.fn()
const push = vi.fn()
const preview = vi.fn()
const summary = vi.fn()
vi.mock('@/stores/workspace', () => ({ useWorkspaceStore: () => workspace }))
vi.mock('vue-router', () => ({ useRouter: () => ({ push }) }))
vi.mock('@/components/common/BaseModal.vue', () => ({ default: { render: () => null } }))
vi.mock('@/services/materials', () => ({ materials: { resolveReference: (href: string) => resolveReference(href) } }))
vi.mock('@/services/review', () => ({
  reviewApi: {
    previewNoteCards: (input: unknown) => preview(input),
    getNoteReviewSummary: (id: string) => summary(id),
  },
}))

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('window', { setTimeout, clearTimeout })
  setActivePinia(createPinia())
  workspace.metaTab = 'outline'
  const notes = useNotesStore()
  notes.knowledgePoints = workspacePoints
  notes.selectedPointId = 'P'
  notes.note = workspaceNote('A')
  notes.draft.content = '[讲义](material://example)'
  notes.saveStatus = 'saved'
  summary.mockResolvedValue({
    active_count: 1, basic_count: 1, cloze_count: 0, orphaned_count: 0,
    due_count: 0, new_count: 1, diagnostics: [],
  })
  preview.mockResolvedValue({ counts: { total: 0, basic: 0, cloze: 0 }, diagnostics: [] })
  resolveReference.mockResolvedValue({ status: 'ok', material_id: 'example', material_name: '算法讲义' })
})

afterEach(() => {
  vi.useRealTimers()
  vi.clearAllMocks()
  vi.unstubAllGlobals()
})

function mountPanel() {
  const onCardMenu = vi.fn()
  const root = createFakeNode('root')
  const app = renderer.createApp(NoteMetaPanel, { onCardMenu })
  app.component('RouterLink', { render: () => null })
  app.mount(root)
  const tabs = allNodes(root).filter(node => node.props.role === 'tab')
  return { app, root, tabs, onCardMenu }
}

it('辅助面板按标签展示资料、关联、标签和复习，切换时清理尚未执行的查询', async () => {
  const { root, tabs, app, onCardMenu } = mountPanel()
  try {
    expect(tabs.map(textOf)).toEqual(['大纲', '知识关联', '复习'])
    expect(tabs[0].props['aria-selected']).toBe(true)
    expect(summary).not.toHaveBeenCalled()
    tap(tabs[1])
    await nextTick()
    expect(textOf(root)).toContain('所属知识点的直接关联')
    expect(textOf(root)).toContain('添加')
    expect(textOf(root)).toContain('关联建议')
    tap(tabs[2])
    await nextTick()
    await vi.advanceTimersByTimeAsync(1000)
    expect(resolveReference).not.toHaveBeenCalled()
    expect(summary).toHaveBeenCalledWith('A')
    expect(preview).toHaveBeenCalledWith({ content: '[讲义](material://example)', noteId: 'A' })
    tap(findButton(root, '制卡', true))
    expect(onCardMenu).toHaveBeenCalledOnce()
    tap(findButton(root, '去复习'))
    expect(push).toHaveBeenCalledWith('/review')
    tap(tabs[1])
    await nextTick()
    await vi.advanceTimersByTimeAsync(220)
    expect(resolveReference).toHaveBeenCalledWith('material://example')
    expect(textOf(root)).toContain('算法讲义')
  } finally { app.unmount() }
})

it('方向键循环切换标签，Home 和 End 同步移动焦点', async () => {
  const { tabs, app } = mountPanel()
  try {
    for (const [from, key, to] of [[0, 'ArrowLeft', 2], [2, 'ArrowRight', 0], [0, 'End', 2], [2, 'Home', 0]] as const) {
      const button = tabs[from]
      const calls = tabs[to].focusCalls
      const currentTarget = { parentElement: { querySelectorAll: () => tabs } }
      ;(button.props.onKeydown as (e: unknown) => void)({ key, currentTarget, preventDefault() {} })
      await nextTick()
      expect(tabs[to].focusCalls).toBe(calls + 1)
      expect(tabs[to].props.tabindex).toBe(0)
      expect(tabs[from].props.tabindex).toBe(-1)
    }
  } finally { app.unmount() }
})
