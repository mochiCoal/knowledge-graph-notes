// @vitest-environment web-node
import { it, expect, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useNotesStore } from '@/stores/notes'
import { allNodes, createFakeNode, renderer, textOf, tap, findButton, flush } from '@/test/webNodeRenderer'
import type { RowMenuAction } from '@/components/common/RowMenu.vue'
import { hundredTitles, workspaceNote, workspacePoints } from '@/test/workspaceFixtures'
import { noteChoices } from '@/utils/noteNavigation'
import PointNoteList from '../PointNoteList.vue'

const showMenu = vi.hoisted(() => vi.fn())
vi.mock('@/components/common/RowMenu.vue', () => ({
  default: { methods: { open: showMenu }, render: () => null },
}))

it('目录列表折叠时仍可新建，模板和空白笔记分别沿用原有入口', async () => {
  setActivePinia(createPinia())
  const notes = useNotesStore()
  notes.selectedPointId = 'P'
  notes.pointNotes = [['A', '课堂笔记']]
  notes.draft.content = '已有正文'
  const create = vi.spyOn(notes, 'startIndependentNote').mockResolvedValue(false)
  const onChooseTemplate = vi.fn()
  const onOpened = vi.fn()
  const root = createFakeNode('root')
  const app = renderer.createApp(PointNoteList, { embedded: true, onChooseTemplate, onOpened })
  app.mount(root)
  tap(findButton(root, '本点笔记'))
  await flush()
  expect(textOf(root)).not.toContain('课堂笔记')
  tap(allNodes(root).find(n => n.props['aria-label'] === '新建笔记')!)
  const actions = showMenu.mock.lastCall![1] as () => RowMenuAction[]
  expect(actions().map(item => item.label)).toEqual(['新建空白笔记', '用模板新建一篇'])
  actions()[1].run()
  expect(onChooseTemplate).toHaveBeenCalledOnce()
  expect(create).not.toHaveBeenCalled()
  notes.draft.content = ''
  expect(actions()[1].label).toBe('使用模板')
  await actions()[0].run()
  expect(create).toHaveBeenCalledWith('P')
  expect(onOpened).not.toHaveBeenCalled()
  app.unmount()
})

it('重名、未命名及 100 篇共享列表，当前项不重读，失败可重试', async () => {
  const labels = noteChoices([['abcdef0',''],['abcdef1',' ']])
  expect(labels.map(x=>x.title)).toEqual(['未命名笔记 · abcdef0','未命名笔记 · abcdef1'])
  setActivePinia(createPinia())
  const notes = useNotesStore()
  notes.knowledgePoints = workspacePoints
  notes.selectedPointId = 'P'
  notes.note = workspaceNote('article-99')
  notes.pointNotes = hundredTitles.map(t => [t.id,t.title])
  const root = createFakeNode('root')
  const app = renderer.createApp(PointNoteList)
  app.mount(root)
  expect((textOf(root).match(/课堂笔记/g) || []).length).toBe(100)
  tap(findButton(root,'article-99'))
  await flush()
  expect(notes.focusEditor).toBe(1)
  const retry = vi.spyOn(notes,'refreshPointNotes').mockResolvedValue()
  notes.listError = '失败'
  await flush()
  tap(findButton(root,'重新加载'))
  expect(retry).toHaveBeenCalledOnce()
  app.unmount()
})
