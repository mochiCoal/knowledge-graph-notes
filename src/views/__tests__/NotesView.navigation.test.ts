// @vitest-environment web-node
import { afterEach, expect, it, vi } from 'vitest'
import { reactive } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { createFakeNode, flush, renderer } from '@/test/webNodeRenderer'
import { workspaceNote, workspacePoints } from '@/test/workspaceFixtures'
import NotesView from '../NotesView.vue'

const mocks = vi.hoisted(() => ({
  route: null as any, notes: null as any, leave: null as any,
  replace: vi.fn(), create: vi.fn(), choices: vi.fn(), list: vi.fn(), read: vi.fn(), save: vi.fn(),
}))
vi.mock('vue-router', () => ({
  useRoute: () => mocks.route, useRouter: () => ({ replace: mocks.replace }),
  onBeforeRouteLeave: (guard: unknown) => { mocks.leave = guard },
}))
vi.mock('@/stores/app', () => ({ useAppStore: () => ({}) }))
vi.mock('@/stores/workspace', () => ({ useWorkspaceStore: () => ({ layout: {}, resetTemporaryLayout() {} }) }))
vi.mock('@/stores/notes', () => ({ useNotesStore: () => mocks.notes }))
vi.mock('@/components/notes/NoteMetaPanel.vue', () => ({ default: { render: () => null } }))
vi.mock('@/components/notes/NoteWorkspace.vue', () => ({ default: { render: () => null } }))
vi.mock('@/components/notes/NotesSidebar.vue', () => ({ default: { methods: { startNote: mocks.create }, render: () => null } }))
vi.mock('@/services/notes', () => ({ notesApi: {
  listPointNotes: mocks.list, getNote: mocks.read, saveNote: mocks.save,
  listKnowledgePoints: async () => workspacePoints, listRelations: async () => [],
} }))
vi.mock('@/services/courses', () => ({ coursesApi: { list: async () => [] } }))
vi.mock('@/services/relations', () => ({ relationsApi: { listTypes: async () => [], generateSuggestions: async () => [] } }))
vi.mock('@/services/tags', () => ({ tagsApi: { list: async () => [], listNoteTags: async (id: string) => [{ id }] } }))
vi.mock('@/composables/useNoteNavigation', () => ({ useNoteNavigation: () => ({
  presentChoices: mocks.choices, notifyError: vi.fn(), notifyStale: vi.fn(),
}) }))
afterEach(() => { vi.unstubAllGlobals(); vi.clearAllMocks() })

it('首存单次替换，同页创建、选择取消与失败离开保留原目标', async () => {
  mocks.list.mockResolvedValue([['A','同名'],['B','同名']])
  vi.stubGlobal('window',{ addEventListener() {}, removeEventListener() {}, innerWidth:1280 })
  mocks.route = reactive({ name:'notes', query:{ point:'P',draft:'1',fromReview:'1' }, fullPath:'draft' })
  mocks.notes = reactive({ initialized:false, initialize:vi.fn(), cancelOpen:vi.fn(),
    knowledgePoints:[{id:'P'}], selectedPointId:'P', note:null, createId:'C',
    selectPoint:vi.fn(), flushSave:vi.fn().mockResolvedValue(false) })
  mocks.replace.mockImplementation(({query}) => {
    mocks.route.query = query
    mocks.route.fullPath = JSON.stringify(query)
  })
  const app = renderer.createApp(NotesView)
  app.mount(createFakeNode('root'))
  await flush()
  mocks.notes.note = {id:'C'}
  mocks.notes.createId = null
  await flush()
  expect(mocks.replace).toHaveBeenCalledTimes(1)
  expect(mocks.route.query).toEqual({ point:'P', note:'C', fromReview:'1' })
  expect(mocks.notes.selectPoint).not.toHaveBeenCalled()
  mocks.route.query = {point:'P'}
  mocks.route.fullPath = 'choose'
  await flush()
  expect(mocks.choices).toHaveBeenCalledOnce()
  expect(mocks.route.query.note).toBe('C')
  mocks.route.query = {create:'1'}
  mocks.route.fullPath = 'create'
  await flush()
  expect(mocks.create).toHaveBeenCalledOnce()
  expect(mocks.route.query).toEqual({point:'P',note:'C'})
  expect(await mocks.leave()).toBe(false)
  mocks.notes.flushSave.mockResolvedValue(true)
  expect(await mocks.leave()).toBe(true)
  app.unmount()
})

it('前进与后退按来源和篇目等待落盘，失败回退，旧 draft 路由不重新建篇', async () => {
  const { root, store, visit } = await mountWithStore()
  try {
    store.updateContent('保存前的修改')
    let release!: () => void
    mocks.save.mockReturnValueOnce(new Promise(resolve => {
      release = () => resolve(workspaceNote('A', '保存前的修改'))
    }))
    await visit({ point:'P', note:'B', fromReview:'1' })
    expect(store.note?.id).toBe('A')
    expect(mocks.read).toHaveBeenCalledOnce()
    release()
    await flush()
    expect(store.note?.id).toBe('B')
    expect(store.noteTags[0]?.id).toBe('B')
    store.updateContent('不能丢失')
    mocks.save.mockRejectedValueOnce('保存失败')
    await visit({ point:'P', note:'A', fromNote:'A' })
    expect(mocks.route.query).toEqual({ point:'P', note:'B', fromReview:'1' })
    expect(store.draft.content).toBe('不能丢失')
    expect(store.saveStatus).toBe('error')
    mocks.save.mockResolvedValueOnce(workspaceNote('B', '不能丢失'))
    await visit({ point:'P', note:'A', fromNote:'A' })
    expect(store.note?.id).toBe('A')
    await visit({ point:'P', draft:'1' })
    expect(mocks.choices).toHaveBeenCalledOnce()
    expect(store.createId).toBeNull()
    expect(mocks.route.query).toEqual({ point:'P', note:'A', fromNote:'A' })
  } finally {
    root.unmount()
    store.$dispose()
  }
})

it('助手另建 C 并追加到 A 后重新进入，刷新标题列表和指定原文，保留来源', async () => {
  const { root, store } = await mountWithStore()
  expect(await mocks.leave()).toBe(true)
  root.unmount()
  mocks.list.mockResolvedValue([['A','课堂笔记'],['C','错题复盘'],['B','错题复盘']])
  mocks.read.mockResolvedValueOnce(workspaceNote('A', '课堂笔记\n\n追加的资料'))
  const returned = renderer.createApp(NotesView)
  try {
    returned.mount(createFakeNode('root'))
    await flush()
    expect(store.pointNotes.map(([id]) => id)).toEqual(['A','C','B'])
    expect(store.draft.content).toBe('课堂笔记\n\n追加的资料')
    expect(mocks.read).toHaveBeenLastCalledWith('P', 'A')
    expect(mocks.route.query).toEqual({ point:'P', note:'A', fromNote:'A' })
    expect(mocks.save).not.toHaveBeenCalled()
  } finally {
    returned.unmount()
    store.$dispose()
  }
})

async function mountWithStore() {
  vi.stubGlobal('window', { addEventListener() {}, removeEventListener() {}, innerWidth:1280, setTimeout, clearTimeout })
  setActivePinia(createPinia())
  const { useNotesStore } = await vi.importActual<typeof import('@/stores/notes')>('@/stores/notes')
  const store = useNotesStore()
  mocks.notes = store
  mocks.route = reactive({ name:'notes', query:{ point:'P', note:'A', fromNote:'A' }, fullPath:'A' })
  function update(query: Record<string,string>) {
    mocks.route.query = query
    mocks.route.fullPath = JSON.stringify(query)
  }
  mocks.replace.mockImplementation(({ query }) => update(query))
  mocks.list.mockResolvedValue([['B','错题复盘'],['A','课堂笔记']])
  mocks.read.mockImplementation(async (_, id) => workspaceNote(id))
  const root = renderer.createApp(NotesView)
  root.mount(createFakeNode('root'))
  await flush()
  return { root, store, async visit(query: Record<string,string>) { update(query); await flush() } }
}
