// @vitest-environment web-node
import { expect, it, vi } from 'vitest'
import { h, nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { allNodes, createFakeNode, renderer } from '@/test/webNodeRenderer'
import { workspaceLongText, workspaceNote, workspacePoints, hundredTitles } from '@/test/workspaceFixtures'
import { useNotesStore } from '@/stores/notes'
import { renderPreviewMarkdown } from '@/utils/markdownPreview'
import MarkdownEditorPanes from '../MarkdownEditorPanes.vue'

const api = vi.hoisted(() => ({
  listPointNotes: vi.fn(async () => [
    ['B', '错题复盘'], ['A', '课堂笔记'], ...hundredTitles.slice(2).map(t => [t.id, t.title]),
  ]),
  getNote: vi.fn(async (_point: string, id: string) => workspaceNote(id)),
  saveNote: vi.fn(async (p: { noteId: string, content: string }) => workspaceNote(p.noteId, p.content)),
}))
vi.mock('@/services/notes', () => ({ notesApi: api }))
vi.mock('@/services/tags', () => ({ tagsApi: { listNoteTags: async () => [] } }))
vi.mock('@/services/relations', () => ({ relationsApi: { generateSuggestions: async () => [] } }))
vi.mock('@/utils/markdownPreview', async importOriginal => {
  const actual = await importOriginal<typeof import('@/utils/markdownPreview')>()
  return { renderPreviewMarkdown: vi.fn(actual.renderPreviewMarkdown) }
})

it('长文分屏连续输入与选区变化，随后按 ID 交替切篇', async () => {
  const clock = performance.now.bind(performance)
  vi.useFakeTimers()
  vi.stubGlobal('window', globalThis)
  setActivePinia(createPinia())
  const notes = useNotesStore()
  notes.knowledgePoints = workspacePoints
  const render = vi.mocked(renderPreviewMarkdown)
  try {
    for (const length of [50000, 100000]) {
      const times = []
      for (let run = 0; run < 5; run++) {
        const content = workspaceLongText(length)
        notes.selectedPointId = 'P'
        notes.note = workspaceNote('A', content)
        Object.assign(notes.draft, { title: notes.note.title, content })
        const app = renderer.createApp({ render: () => h(MarkdownEditorPanes, {
          mode: 'split', modelValue: notes.draft.content, 'onUpdate:modelValue': notes.updateContent,
        }) })
        const root = createFakeNode('root')
        app.mount(root)
        const el = allNodes(root).find(n => n.type === 'textarea')!
        const target = el as unknown as HTMLTextAreaElement
        const event = (key: string) => (el.props[key] as ((e: unknown) => void) | undefined)?.({ target, currentTarget: target })
        vi.clearAllMocks()
        const start = clock()
        for (let i = 0; i < 20; i++) {
          if (i) await vi.advanceTimersByTimeAsync(50)
          target.value = notes.draft.content + '测'
          event('onInput')
          await nextTick()
        }
        await vi.advanceTimersByTimeAsync(149)
        expect(render).toHaveBeenCalledTimes(0)
        await vi.advanceTimersByTimeAsync(1)
        expect(render).toHaveBeenCalledTimes(1)
        await vi.advanceTimersByTimeAsync(649)
        expect(api.saveNote).toHaveBeenCalledTimes(0)
        await vi.advanceTimersByTimeAsync(1)
        expect(api.saveNote).toHaveBeenCalledTimes(1)
        expect(api.listPointNotes).not.toHaveBeenCalled()
        if (run >= 2) times.push(+(clock() - start).toFixed(2))
        for (let i = 0; i < 20; i++) {
          target.selectionStart = i
          target.selectionEnd = i + 5
          event('onSelect')
          event('onPointerup')
          await vi.advanceTimersByTimeAsync(50)
        }
        await vi.advanceTimersByTimeAsync(1000)
        expect(render).toHaveBeenCalledTimes(1)
        expect(api.saveNote).toHaveBeenCalledTimes(1)
        expect(api.listPointNotes).not.toHaveBeenCalled()
        app.unmount()
      }
      console.info('UTF16', length, 'ms', times, 'median', times.sort((a,b) => a-b)[1])
    }
    vi.clearAllMocks()
    await notes.refreshPointNotes()
    expect(notes.pointNotes).toHaveLength(100)
    expect(api.listPointNotes).toHaveBeenCalledTimes(1)
    expect(api.getNote).not.toHaveBeenCalled()
    vi.clearAllMocks()
    for (let i = 0; i < 20; i++) await notes.selectPoint('P', i % 2 ? 'A' : 'B')
    expect(notes.note?.id).toBe('A')
    expect(api.getNote).toHaveBeenCalledTimes(20)
    expect(api.listPointNotes).not.toHaveBeenCalled()
    console.info('100 titles: 1 initial query, 20 switches: 20 note reads, 0 extra list queries, final A')
  } finally {
    notes.$dispose()
    vi.useRealTimers()
    vi.unstubAllGlobals()
  }
}, 20000)
