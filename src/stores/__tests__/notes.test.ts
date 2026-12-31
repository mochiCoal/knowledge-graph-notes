import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useNotesStore } from '@/stores/notes'
import { useMasteryStore } from '@/stores/mastery'
import { buildSelectionCardPlan } from '@/utils/review'
import type { KnowledgePoint, Note } from '@/types'

it('删除失败保留活动文章，成功后依次定位下一篇、上一篇和首篇待写', async () => {
  const store = prepareStore()
  const ids = ['A','note-1','B']
  const rows = (): [string,string][] => ids.map(id => [id,id])
  store.pointNotes = rows()
  notesApiMock.listPointNotes.mockImplementation(async () => rows())
  notesApiMock.deleteNote.mockRejectedValueOnce('失败').mockImplementation(async id => { ids.splice(ids.indexOf(id),1) })
  notesApiMock.getNote.mockImplementation(async (_,id) => makeNote(id,id,'2026-05-03'))
  await expect(store.deleteCurrentNote()).rejects.toBe('失败')
  expect(store.note?.id).toBe('note-1')
  await store.deleteCurrentNote()
  expect(store.note?.id).toBe('B')
  await store.deleteCurrentNote()
  expect(store.note?.id).toBe('A')
  await store.deleteCurrentNote()
  expect(store.createId).toBeTruthy()
  expect(store.pointNotes).toEqual([])
})

describe('独立草稿', () => {
  it('空白复用同一意图，只有标题也可以成篇，标签强制首存', async () => {
    const store = prepareStore()
    await store.startIndependentNote('kp-1')
    const first = store.createId
    store.updateContent('  ')
    store.updateTitle(' ')
    await store.saveNow()
    await store.startIndependentNote('kp-1')
    expect(store.createId).toBe(first)
    expect(notesApiMock.createIndependentNote).not.toHaveBeenCalled()
    store.updateTitle('  课堂  ')
    await vi.advanceTimersByTimeAsync(799)
    expect(notesApiMock.createIndependentNote).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(store.note?.id).toBe(first)
    expect(store.note?.title).toBe('课堂')
    await store.startIndependentNote('kp-1')
    const next = store.createId
    await store.addTagToNote('考试')
    expect(next).not.toBe(first)
    expect(notesApiMock.attach).toHaveBeenCalledWith(next,'exam')
    expect(notesApiMock.createIndependentNote).toHaveBeenCalledTimes(2)
  })

  it.each([true, false])('首存 X 期间输入 Y，丢失回执 %s，重试保持首个请求', async lost => {
    const store = prepareStore()
    await store.startIndependentNote('kp-1')
    const id = store.createId!
    const session = store.sessionKey
    const gate = deferred<Note>()
    notesApiMock.createIndependentNote.mockReturnValueOnce(gate.promise)
    notesApiMock.saveNote.mockResolvedValue({ ...makeNote(id,'Y','2026-05-03'), title: '知识点' })
    store.updateContent('X')
    const one = store.saveNow()
    const two = store.saveNow()
    store.updateContent('Y')
    const flush = store.flushSave()
    if (lost) gate.reject('断开')
    else gate.resolve({ ...makeNote(id,'X','2026-05-03'), title: '知识点' })
    await Promise.all([one,two])
    expect(await flush).toBe(!lost)
    if (lost) {
      expect(store.saveStatus).toBe('error')
      expect(store.createId).toBe(id)
      expect(await store.flushSave()).toBe(true)
      expect(notesApiMock.createIndependentNote.mock.calls[0]).toEqual(notesApiMock.createIndependentNote.mock.calls[1])
    }
    expect(notesApiMock.createIndependentNote).toHaveBeenCalledTimes(lost ? 2 : 1)
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)
    expect(notesApiMock.saveNote).toHaveBeenCalledWith(expect.objectContaining({ noteId:id, content:'Y' }))
    expect(store.draft.content).toBe('Y')
    expect(store.sessionKey).toBe(session)
    expect(store.note?.content).toBe('Y')
  })

  it('明确回滚后同 ID 可提交修正内容，失败阻止另建', async () => {
    const store = prepareStore()
    await store.startIndependentNote('kp-1')
    const id = store.createId
    store.updateContent('错误')
    notesApiMock.createIndependentNote.mockRejectedValueOnce('NOTE_CREATE_ROLLED_BACK: 失败')
    expect(await store.startIndependentNote('kp-1')).toBe(false)
    expect(store.draft.content).toBe('错误')
    store.updateContent('修正')
    expect(await store.flushSave()).toBe(true)
    expect(store.note).toMatchObject({ id, content:'修正' })
  })
})

const notesApiMock = vi.hoisted(() => ({
  getNote: vi.fn(),
  listPointNotes: vi.fn(async () => [] as [string,string][]),
  listNoteTags: vi.fn(),
  createIndependentNote: vi.fn(),
  checkNoteCreation: vi.fn(),
  attach: vi.fn(),
  saveNote: vi.fn(),
  deleteNote: vi.fn(),
  restoreNoteVersion: vi.fn(),
  listKnowledgePoints: vi.fn(async () => [] as KnowledgePoint[]),
  listRelations: vi.fn(async () => []),
}))

vi.mock('@/services/notes', () => ({
  notesApi: notesApiMock,
}))

vi.mock('@/services/courses', () => ({
  coursesApi: { list: async () => [] },
}))

vi.mock('@/services/relations', () => ({
  relationsApi: { generateSuggestions: async () => [], listTypes: async () => [] },
}))

vi.mock('@/services/tags', () => ({
  tagsApi: { create: async () => ({ id: 'exam' }), attachToNote: notesApiMock.attach, listNoteTags: notesApiMock.listNoteTags, list: async () => [] },
}))

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

function makePoint(): KnowledgePoint {
  return {
    id: 'kp-1',
    course_id: 'course-1',
    parent_id: null,
    title: '知识点',
    description: '',
    created_at: '2026-05-01T00:00:00Z',
    updated_at: '2026-05-01T00:00:00Z',
  }
}

function makeNote(id: string, content: string, updatedAt: string): Note {
  return {
    id,
    knowledge_point_id: 'kp-1',
    title: '笔记',
    content,
    created_at: '2026-05-01T00:00:00Z',
    updated_at: updatedAt,
  }
}

function prepareStore() {
  const store = useNotesStore()
  store.knowledgePoints = [makePoint()]
  store.selectedPointId = 'kp-1'
  store.note = makeNote('note-1', '初始内容', '2026-05-01T00:00:00Z')
  store.draft.title = '笔记'
  store.draft.content = '初始内容'
  store.saveStatus = 'saved'
  return store
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('window', {
    setTimeout: (handler: TimerHandler, timeout?: number) =>
      globalThis.setTimeout(handler, timeout) as unknown as number,
    clearTimeout: (handle: number) => globalThis.clearTimeout(handle),
    clearInterval: (handle: number) => globalThis.clearInterval(handle),
    setInterval: (handler: TimerHandler, timeout?: number) =>
      globalThis.setInterval(handler, timeout) as unknown as number,
    localStorage: {
      getItem: () => null,
      setItem: () => {},
      removeItem: () => {},
    },
  })
  setActivePinia(createPinia())
  notesApiMock.createIndependentNote.mockReset().mockImplementation(async p => ({
    ...makeNote(p.createId, p.content, '2026-05-03T00:00:00Z'), title: p.title,
  }))
  notesApiMock.attach.mockReset()
  notesApiMock.getNote.mockReset()
  notesApiMock.listPointNotes.mockReset().mockResolvedValue([])
  notesApiMock.listNoteTags.mockReset().mockResolvedValue([])
  notesApiMock.saveNote.mockReset()
  notesApiMock.deleteNote.mockReset()
  notesApiMock.restoreNoteVersion.mockReset()
  notesApiMock.listKnowledgePoints.mockReset().mockResolvedValue([])
  notesApiMock.listRelations.mockReset().mockResolvedValue([])
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

describe('notes store 保存与删除竞态', () => {
  it('并发调用 saveNow 时串行执行，并保存最新草稿内容', async () => {
    const store = prepareStore()
    const firstSave = deferred<Note>()
    const secondSave = deferred<Note>()

    notesApiMock.saveNote
      .mockReturnValueOnce(firstSave.promise)
      .mockReturnValueOnce(secondSave.promise)

    store.updateContent('第一次修改')
    const firstCall = store.saveNow()
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)
    expect(notesApiMock.saveNote.mock.calls[0][0].content).toBe('第一次修改')

    store.updateContent('第二次修改')
    const secondCall = store.saveNow()
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)

    firstSave.resolve(makeNote('note-1', '第一次修改', '2026-05-01T00:00:01Z'))
    await firstCall
    await Promise.resolve()

    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(2)
    expect(notesApiMock.saveNote.mock.calls[1][0].content).toBe('第二次修改')

    secondSave.resolve(makeNote('note-1', '第二次修改', '2026-05-01T00:00:02Z'))
    await secondCall

    expect(store.note?.content).toBe('第二次修改')
    expect(store.saveStatus).toBe('saved')
  })

  it('deleteCurrentNote 等待在途保存完成后再删除，避免保存写回已删笔记', async () => {
    const store = prepareStore()
    const saveGate = deferred<Note>()
    const order: string[] = []

    notesApiMock.saveNote.mockImplementation(() => {
      order.push('save:start')
      return saveGate.promise
    })
    notesApiMock.deleteNote.mockImplementation(() => {
      order.push('delete')
      return Promise.resolve()
    })

    store.updateContent('删除前修改')
    const saveCall = store.saveNow()
    expect(order).toEqual(['save:start'])

    const deleteCall = store.deleteCurrentNote()
    await Promise.resolve()
    expect(order).toEqual(['save:start'])

    saveGate.resolve(makeNote('note-1', '删除前修改', '2026-05-01T00:00:03Z'))
    await Promise.all([saveCall, deleteCall])

    expect(order).toEqual(['save:start', 'delete'])
    expect(store.note).toBeNull()
    expect(store.draft.content).toBe('')
  })

  it('restoreVersion 等待在途保存落盘后调用后端恢复并覆盖草稿', async () => {
    const store = prepareStore()
    const saveGate = deferred<Note>()
    const order: string[] = []

    notesApiMock.saveNote.mockImplementation(() => {
      order.push('save:start')
      return saveGate.promise
    })
    notesApiMock.restoreNoteVersion.mockImplementation(async () => {
      order.push('restore')
      return {
        note: makeNote('note-1', '历史内容', '2026-05-02T00:00:00Z'),
        sync: { created: 0, updated: 0, deleted: 0, orphaned: 0 },
        pre_restore_version_id: 'v-pre',
      }
    })

    store.updateContent('尚未保存的新内容')
    const saveCall = store.saveNow()
    const restoreCall = store.restoreVersion('v-old')
    await Promise.resolve()
    expect(order).toEqual(['save:start'])

    saveGate.resolve(makeNote('note-1', '尚未保存的新内容', '2026-05-01T00:00:05Z'))
    await Promise.all([saveCall, restoreCall])

    expect(order).toEqual(['save:start', 'restore'])
    expect(notesApiMock.restoreNoteVersion).toHaveBeenCalledWith('note-1', 'v-old')
    expect(store.note?.content).toBe('历史内容')
    expect(store.draft.content).toBe('历史内容')
    expect(store.saveStatus).toBe('saved')
  })

  it('restoreVersion 在当前草稿保存失败时中止恢复', async () => {
    const store = prepareStore()
    notesApiMock.saveNote.mockRejectedValueOnce(new Error('写入失败'))
    store.updateContent('保存失败内容')
    await expect(store.restoreVersion('v-old')).rejects.toThrow('当前笔记保存失败')
    expect(notesApiMock.restoreNoteVersion).not.toHaveBeenCalled()
  })
})

describe('长文写作与精确定位', () => {
  it('同点和跨点读取交错，迟到的标签、标题列表与错误都不替换最后一篇', async () => {
    const store = prepareStore()
    store.knowledgePoints.push({ ...makePoint(), id: 'other' })
    const first = deferred<[string, string][]>()
    const tagsA = deferred<unknown[]>()
    const tagsB = deferred<unknown[]>()
    notesApiMock.listPointNotes.mockReturnValueOnce(first.promise).mockResolvedValue([['C', '标题C']])
    notesApiMock.getNote.mockImplementation(async (point, id) => ({
      ...makeNote(id, id, '2026-05-03'), knowledge_point_id: point, title: '标题' + id,
    }))
    notesApiMock.listNoteTags.mockReturnValueOnce(tagsA.promise).mockReturnValueOnce(tagsB.promise)
      .mockResolvedValue([{ id: 'tag-C' }])
    const a = store.selectPoint('kp-1', 'A')
    await vi.advanceTimersByTimeAsync(0)
    const b = store.selectPoint('kp-1', 'B')
    await vi.advanceTimersByTimeAsync(0)
    expect(await store.selectPoint('other', 'C')).toBe(true)
    first.resolve([['A', '旧标题']])
    tagsA.resolve([{ id: 'tag-A' }])
    tagsB.reject('旧请求失败')
    expect(await Promise.all([a, b])).toEqual([false, false])
    expect(store.draft).toMatchObject({ title: '标题C', content: 'C' })
    expect(store.pointNotes).toEqual([['C', '标题C']])
    expect(store.noteTags).toEqual([{ id: 'tag-C' }])
    expect(store.errorMessage).toBeNull()
    await store.selectPoint('other', 'C')
    expect(notesApiMock.getNote).toHaveBeenCalledTimes(3)
  })

  it('首存成功后标题列表刷新失败，仅重读列表，不重复创建或更新', async () => {
    const store = prepareStore()
    await store.startIndependentNote('kp-1')
    const id = store.createId!
    notesApiMock.listPointNotes.mockRejectedValueOnce('列表读取失败').mockResolvedValue([[id, '新文']])
    store.updateTitle('新文')
    expect(await store.flushSave()).toBe(true)
    expect(store.listError).toBeTruthy()
    expect(store.saveStatus).toBe('saved')
    await store.refreshPointNotes()
    expect(store.listError).toBe('')
    expect(store.pointNotes).toEqual([[id, '新文']])
    expect(notesApiMock.createIndependentNote).toHaveBeenCalledOnce()
    expect(notesApiMock.saveNote).not.toHaveBeenCalled()
  })

  it.each(['首存','更新'])('%s失败时保持会话、草稿和错误状态，重试成功才能切换', async operation => {
    const store = prepareStore()
    if (operation === '首存') await store.startIndependentNote('kp-1')
    const write = operation === '首存' ? notesApiMock.createIndependentNote : notesApiMock.saveNote
    const key = store.sessionKey
    store.updateContent('未保存的文字')
    write.mockRejectedValue('写入失败')
    expect(await store.selectPoint('kp-1', 'B')).toBe(false)
    expect(await store.startIndependentNote('kp-1')).toBe(false)
    expect(await store.flushSave()).toBe(false)
    expect(store.sessionKey).toBe(key)
    expect(store.saveStatus).toBe('error')
    expect(store.draft.content).toBe('未保存的文字')
    expect(notesApiMock.getNote).not.toHaveBeenCalled()
    write.mockImplementation(async p => ({ ...makeNote(p.createId ?? p.noteId, p.content, '2026-05-03'), title: p.title }))
    notesApiMock.getNote.mockResolvedValue(makeNote('B', '另一篇', '2026-05-02'))
    expect(await store.selectPoint('kp-1', 'B')).toBe(true)
    expect(store.note?.id).toBe('B')
  })

  it('中文连续输入合并保存，失败保留长文和原笔记，重试清除失败提示', async () => {
    const store = prepareStore()
    const content = '事务隔离与并发控制。'.repeat(2000)
    notesApiMock.saveNote.mockRejectedValueOnce(new Error('写入失败'))
    store.updateContent(content)
    await vi.advanceTimersByTimeAsync(500)
    store.updateContent(content + '中文')
    await vi.advanceTimersByTimeAsync(800)
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)
    expect(store.saveStatus).toBe('error')
    expect(store.draft.content).toBe(content + '中文')
    notesApiMock.saveNote.mockResolvedValueOnce(makeNote('note-1', content + '中文', '2026-05-02'))
    await store.saveNow()
    expect(store.errorMessage).toBeNull()
    expect(store.saveStatus).toBe('saved')
    expect(store.note?.content).toBe(content + '中文')
  })

  it('同一知识点内切换文章，迟到的读取结果不会覆盖当前文章', async () => {
    const store = prepareStore()
    const slow = deferred<Note>()
    notesApiMock.getNote.mockReturnValueOnce(slow.promise)
      .mockResolvedValueOnce(makeNote('note-3', '第三篇', '2026-05-03'))
    const first = store.selectPoint('kp-1', 'note-2')
    await Promise.resolve()
    await store.selectPoint('kp-1', 'note-3')
    slow.resolve(makeNote('note-2', '第二篇', '2026-05-02'))
    await first
    expect(notesApiMock.getNote).toHaveBeenLastCalledWith('kp-1', 'note-3')
    expect(store.note?.id).toBe('note-3')
    expect(store.draft.content).toBe('第三篇')
  })

  it('指定文章读取失败只重试读取，不把空白草稿写回其他文章', async () => {
    const store = prepareStore()
    notesApiMock.getNote.mockRejectedValueOnce(new Error('读取失败'))
    await store.selectPoint('kp-1', 'note-2')
    expect(store.loadFailed).toBe(false)
    expect(store.retryTarget?.noteId).toBe('note-2')
    expect(store.note?.id).toBe('note-1')
    expect(store.draft.content).toBe('初始内容')
    await store.flushSave()
    expect(notesApiMock.saveNote).not.toHaveBeenCalled()
    notesApiMock.getNote.mockResolvedValueOnce(makeNote('note-2', '第二篇', '2026-05-02'))
    await store.retryLoad()
    expect(store.loadFailed).toBe(false)
    expect(store.draft.content).toBe('第二篇')
  })

  it('选区制卡确认后自动保存候选正文，撤销后再次自动保存恢复原文', async () => {
    const store = prepareStore()
    const baseContent = '事务隔离级别包括读未提交、读已提交、可重复读和串行化。'
    store.draft.content = baseContent
    const selected = '可重复读和串行化'
    const start = baseContent.indexOf(selected)
    const plan = buildSelectionCardPlan({
      kind: 'basic',
      content: baseContent,
      selectionStart: start,
      selectionEnd: start + selected.length,
      front: '哪些隔离级别能避免幻读？',
    })

    notesApiMock.saveNote.mockImplementation(async (payload) =>
      makeNote(
        payload.noteId ?? 'note-1',
        payload.content,
        `2026-05-02T00:00:0${notesApiMock.saveNote.mock.calls.length}Z`,
      ),
    )

    store.updateContent(plan.content)
    expect(store.saveStatus).toBe('dirty')
    await vi.advanceTimersByTimeAsync(800)
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)
    expect(notesApiMock.saveNote.mock.calls[0][0].content).toBe(plan.content)
    expect(plan.content.startsWith(baseContent)).toBe(true)
    expect(store.note?.content).toBe(plan.content)

    store.updateContent(plan.baseContent)
    await vi.advanceTimersByTimeAsync(800)
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(2)
    expect(notesApiMock.saveNote.mock.calls[1][0].content).toBe(baseContent)
    expect(store.note?.content).toBe(baseContent)
    expect(store.draft.content).toBe(baseContent)
  })
})

describe('notes store 变更后通知掌握度刷新', () => {
  it('保存、删除与恢复历史版本成功后递增掌握度修订号', async () => {
    const store = prepareStore()
    const mastery = useMasteryStore()

    notesApiMock.saveNote.mockResolvedValueOnce(makeNote('note-1', '保存后', '2026-05-02T00:00:01Z'))
    store.updateContent('保存后')
    await store.saveNow()
    expect(mastery.revision).toBe(1)

    notesApiMock.restoreNoteVersion.mockResolvedValueOnce({
      note: makeNote('note-1', '历史版本', '2026-05-02T00:00:02Z'),
      sync: { created: 0, updated: 0, deleted: 0, orphaned: 0 },
      pre_restore_version_id: 'v-pre',
    })
    await store.restoreVersion('v-old')
    expect(mastery.revision).toBe(2)

    notesApiMock.deleteNote.mockResolvedValueOnce(undefined)
    await store.deleteCurrentNote()
    expect(mastery.revision).toBe(3)
  })
})

describe('E05 崩溃草稿恢复镜像（V13–V15 / D9）', () => {
  const MIRROR_KEY = 'kgn:notes:draft-mirror'
  let storageMap: Map<string, string>
  let setItemSpy: ReturnType<typeof vi.fn>

  function seedMirror(partial: Record<string, unknown> = {}): void {
    storageMap.set(
      MIRROR_KEY,
      JSON.stringify({
        version: 1,
        pointId: 'kp-1',
        noteId: 'note-1',
        title: '崩溃标题',
        content: '崩溃正文 #秘密标记',
        ts: 1766900000000,
        ...partial,
      }),
    )
  }

  function readMirrorRaw(): Record<string, unknown> | null {
    const raw = storageMap.get(MIRROR_KEY)
    return raw ? (JSON.parse(raw) as Record<string, unknown>) : null
  }

  beforeEach(() => {
    storageMap = new Map()
    const memoryStorage = {
      get length() { return storageMap.size },
      key: (i: number) => [...storageMap.keys()][i] ?? null,
      getItem: vi.fn((key: string) => storageMap.get(key) ?? null),
      setItem: vi.fn((key: string, value: string) => {
        storageMap.set(key, value)
      }),
      removeItem: vi.fn((key: string) => {
        storageMap.delete(key)
      }),
    }
    setItemSpy = memoryStorage.setItem
    const win = globalThis.window as unknown as Record<string, unknown>
    win.localStorage = memoryStorage
    win.addEventListener = vi.fn()
    win.removeEventListener = vi.fn()

    notesApiMock.saveNote.mockImplementation(async (payload) => ({
      ...makeNote(payload.noteId ?? 'note-1', payload.content, '2026-05-02T00:00:00Z'),
      title: payload.title,
    }))
    notesApiMock.getNote.mockImplementation(async () => makeNote('note-1', '初始内容', '2026-05-01T00:00:00Z'))
  })

  afterEach(() => {
    vi.clearAllTimers()
    vi.restoreAllMocks()
  })

  it('新稿节流、首存前强制写入，接收回执后移交 v1', async () => {
    const store = prepareStore()
    await store.startIndependentNote('kp-1')
    const id = store.createId!
    const key = 'kgn:notes:new-draft:' + id
    store.updateContent('初稿')
    vi.advanceTimersByTime(399)
    expect(storageMap.has(key)).toBe(false)
    vi.advanceTimersByTime(1)
    expect(storageMap.get(key)).toContain('初稿')
    store.updateContent('X')
    const gate = deferred<Note>()
    notesApiMock.createIndependentNote.mockReturnValueOnce(gate.promise)
    const save = store.saveNow()
    expect(storageMap.get(key)).toContain('X')
    store.updateContent('Y')
    gate.resolve(makeNote(id,'X','2026-05-01'))
    await save
    expect(storageMap.has(key)).toBe(false)
    expect(readMirrorRaw()).toMatchObject({ noteId:id,content:'Y' })
  })

  it.each(['missing','saved','different','invalid','error'])('重启核对新稿 %s 不覆盖活动文章', async state => {
    const store = prepareStore()
    const key = 'kgn:notes:new-draft:uuid'
    storageMap.set(key, JSON.stringify({ version:2, kind:'new', pointId:'kp-1', createId:'uuid', title:'笔记', content:'X', ts:1 }))
    const check = notesApiMock.checkNoteCreation.mockReset()
    if (state === 'error') check.mockRejectedValue('offline')
    else if (state === 'different' || state === 'saved') check.mockResolvedValue({ status:'saved', note:makeNote('uuid',state === 'saved' ? 'X' : 'Y','t') })
    else check.mockResolvedValue({ status:state })
    await store.scanPendingDrafts()
    expect(store.draft.content).toBe('初始内容')
    expect(storageMap.has(key)).toBe(state !== 'saved')
    if (state === 'saved') return expect(store.pendingDrafts).toHaveLength(0)
    const item = store.pendingDrafts[0]
    expect(item.state).toBe(state)
    if (state === 'missing') {
      expect(await store.recoverPending(item)).toBe(true)
      expect(store.createId).toBe('uuid')
    } else if (state === 'different' || state === 'invalid') {
      expect(await store.recoverPending(item)).toBe(false)
      expect(await store.recoverPending(item,'kp-1')).toBe(true)
      expect(store.createId).not.toBe('uuid')
    } else {
      expect(await store.recoverPending(item,'kp-1')).toBe(false)
      store.discardPending(item)
      expect(storageMap.has(key)).toBe(false)
    }
    expect(notesApiMock.saveNote).not.toHaveBeenCalled()
  })

  it('V13：编辑后 400ms 节流写入固定单槽且结构字段正确，窗口内多次编辑只写一次最新值', () => {
    const store = prepareStore()
    const startTs = Date.now()
    store.updateTitle('未保存新标题')
    vi.advanceTimersByTime(200)
    expect(storageMap.has(MIRROR_KEY)).toBe(false)

    store.updateContent('第一次输入')
    vi.advanceTimersByTime(100)
    store.updateContent('最终输入内容')

    // 节流而非防抖：首个编辑后满 400ms 即写入最新草稿，窗口内不重复写
    vi.advanceTimersByTime(100)
    expect(storageMap.has(MIRROR_KEY)).toBe(true)
    expect(readMirrorRaw()).toEqual({
      version: 1,
      pointId: 'kp-1',
      noteId: 'note-1',
      title: '未保存新标题',
      content: '最终输入内容',
      ts: startTs + 400,
    })
    const mirrorWrites = setItemSpy.mock.calls.filter(([key]) => key === MIRROR_KEY)
    expect(mirrorWrites).toHaveLength(1)
  })

  it('V13：800ms 自动保存成功且草稿与已保存一致时清除镜像；内容改回已保存值也直接清镜像', async () => {
    const store = prepareStore()
    store.updateContent('待自动保存的内容')
    await vi.advanceTimersByTimeAsync(400)
    expect(storageMap.has(MIRROR_KEY)).toBe(true)

    await vi.advanceTimersByTimeAsync(400)
    expect(store.saveStatus).toBe('saved')
    expect(store.draft.content).toBe('待自动保存的内容')
    expect(storageMap.has(MIRROR_KEY)).toBe(false)

    // 再偏离后改回当前已保存内容：400ms 到点不写镜像且清理预置旧槽
    seedMirror({ content: '旧残留' })
    store.updateContent('临时偏离内容')
    await vi.advanceTimersByTimeAsync(100)
    store.updateTitle('笔记')
    store.updateContent(store.note!.content)
    await vi.advanceTimersByTimeAsync(300)
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
    expect(store.recoveryDraft).toBeNull()
  })

  it('V13/V15：保存失败保留镜像，错误文案与控制台不含镜像正文，重试成功后清除', async () => {
    const secret = '机密正文-SECRET-TOKEN'
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const logSpy = vi.spyOn(console, 'log').mockImplementation(() => {})

    const store = prepareStore()
    notesApiMock.saveNote.mockRejectedValueOnce(new Error('磁盘写入失败'))
    store.updateContent(secret)
    await vi.advanceTimersByTimeAsync(400)
    expect(storageMap.has(MIRROR_KEY)).toBe(true)

    await vi.advanceTimersByTimeAsync(400)
    expect(store.saveStatus).toBe('error')
    expect(store.errorMessage).not.toContain(secret)
    expect(readMirrorRaw()?.content).toBe(secret)

    await store.saveNow()
    expect(store.saveStatus).toBe('saved')
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
    for (const spy of [errorSpy, warnSpy, logSpy]) {
      for (const call of spy.mock.calls) {
        expect(JSON.stringify(call)).not.toContain(secret)
      }
    }
  })

  it('V14/V15：加载检测到 point/note 匹配镜像时展示；不匹配不提示；与已加载一致则静默清除', async () => {
    seedMirror()
    const store = prepareStore()
    await store.retryLoad()
    expect(store.recoveryDraft).toEqual({
      title: '崩溃标题',
      content: '崩溃正文 #秘密标记',
      ts: 1766900000000,
    })
    // 提示期间不主动删镜像
    expect(storageMap.has(MIRROR_KEY)).toBe(true)

    seedMirror({ pointId: 'kp-other' })
    await store.retryLoad()
    expect(store.recoveryDraft).toBeNull()

    seedMirror({ noteId: 'note-other' })
    await store.retryLoad()
    expect(store.recoveryDraft).toBeNull()

    seedMirror({ title: '笔记', content: '初始内容' })
    await store.retryLoad()
    expect(store.recoveryDraft).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
  })

  it('V14：noteId 为 null 的未落盘新笔记镜像可检测、恢复并经 800ms 自动保存落盘', async () => {
    seedMirror({ noteId: null, title: '未落盘标题', content: '未落盘正文' })
    notesApiMock.getNote.mockResolvedValue(null)
    const previous = notesApiMock.saveNote.mock.calls.length

    const store = useNotesStore()
    store.knowledgePoints = [makePoint()]
    store.selectedPointId = 'kp-1'
    store.note = null
    store.draft.title = '知识点'
    store.draft.content = ''
    store.saveStatus = 'idle'

    await store.retryLoad()
    expect(store.recoveryDraft?.content).toBe('未落盘正文')

    store.restoreRecoveryDraft()
    expect(store.draft.title).toBe('未落盘标题')
    expect(store.draft.content).toBe('未落盘正文')
    expect(store.recoveryDraft).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
    expect(store.saveStatus).toBe('dirty')

    await vi.advanceTimersByTimeAsync(800)
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(previous)
    expect(notesApiMock.createIndependentNote).toHaveBeenCalledTimes(1)
    expect(notesApiMock.createIndependentNote.mock.calls[0][0]).toMatchObject({
      createId: expect.any(String),
      knowledgePointId: 'kp-1',
      title: '未落盘标题',
      content: '未落盘正文',
    })
    expect((store as unknown as { note: Note | null }).note?.id).toBe(notesApiMock.createIndependentNote.mock.calls[0][0].createId)
    expect(store.saveStatus).toBe('saved')
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
  })

  it('V14：恢复覆盖草稿并自动保存；丢弃仅清镜像不改草稿；继续编辑自动隐藏横幅并清旧镜像', async () => {
    // 1) 恢复
    seedMirror()
    const store = prepareStore()
    await store.retryLoad()
    store.restoreRecoveryDraft()
    expect(store.draft.title).toBe('崩溃标题')
    expect(store.draft.content).toBe('崩溃正文 #秘密标记')
    expect(store.recoveryDraft).toBeNull()
    expect(store.saveStatus).toBe('dirty')
    await vi.advanceTimersByTimeAsync(800)
    expect(store.saveStatus).toBe('saved')
    const calls = notesApiMock.saveNote.mock.calls
    expect(calls[calls.length - 1][0].content).toBe('崩溃正文 #秘密标记')
    expect(storageMap.has(MIRROR_KEY)).toBe(false)

    // 2) 丢弃
    seedMirror({ content: '应被丢弃的内容' })
    await store.retryLoad()
    expect(store.recoveryDraft).not.toBeNull()
    store.discardRecoveryDraft()
    expect(store.recoveryDraft).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
    expect(store.draft.content).toBe('初始内容')
    const callsBeforeDiscardWait = notesApiMock.saveNote.mock.calls.length
    await vi.advanceTimersByTimeAsync(800)
    expect(notesApiMock.saveNote.mock.calls.length).toBe(callsBeforeDiscardWait)

    // 3) 横幅期间用户直接继续编辑
    seedMirror({ content: '旧崩溃残留内容' })
    await store.retryLoad()
    expect(store.recoveryDraft?.content).toBe('旧崩溃残留内容')
    store.updateContent('用户手动继续写的内容')
    expect(store.recoveryDraft).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
    await vi.advanceTimersByTimeAsync(400)
    expect(readMirrorRaw()?.content).toBe('用户手动继续写的内容')
  })

  it('V15：损坏 JSON / 版本不符在检测时被忽略并删除，旧镜像不被保留', async () => {
    storageMap.set(MIRROR_KEY, '{broken-json')
    const store = prepareStore()
    await store.retryLoad()
    expect(store.recoveryDraft).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)

    seedMirror({ version: 2 })
    await store.retryLoad()
    expect(store.recoveryDraft).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
  })

  it('V15：reloadSelectedNote、applyRestoredNote、deleteCurrentNote、clearSelection（refreshCatalog）均清镜像', async () => {
    // reloadSelectedNote（导入 Markdown 刷新）
    seedMirror({ content: '导入前旧镜像' })
    notesApiMock.getNote.mockResolvedValue(makeNote('note-1', '导入后的内容', '2026-05-04T00:00:00Z'))
    const store = prepareStore()
    await store.retryLoad()
    expect(store.recoveryDraft).not.toBeNull()
    await store.reloadSelectedNote()
    expect(store.recoveryDraft).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
    expect(store.draft.content).toBe('导入后的内容')

    // applyRestoredNote（历史版本恢复）
    store.updateContent('恢复历史前的修改')
    await vi.advanceTimersByTimeAsync(400)
    expect(storageMap.has(MIRROR_KEY)).toBe(true)
    store.applyRestoredNote(makeNote('note-1', '历史版本正文', '2026-05-05T00:00:00Z'))
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
    expect(store.recoveryDraft).toBeNull()

    // deleteCurrentNote
    store.updateContent('删除前的修改')
    await vi.advanceTimersByTimeAsync(400)
    expect(storageMap.has(MIRROR_KEY)).toBe(true)
    notesApiMock.deleteNote.mockResolvedValueOnce(undefined)
    await store.deleteCurrentNote()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)

    // clearSelection 通过 refreshCatalog 内部触发
    notesApiMock.getNote.mockResolvedValue(makeNote('note-1', '初始内容', '2026-05-01T00:00:00Z'))
    await store.selectPoint('kp-1', 'note-1')
    store.updateContent('知识点将被移除前的修改')
    await vi.advanceTimersByTimeAsync(400)
    expect(storageMap.has(MIRROR_KEY)).toBe(true)
    notesApiMock.listKnowledgePoints.mockResolvedValueOnce([])
    await store.refreshCatalog()
    expect(store.selectedPointId).toBeNull()
    expect(storageMap.has(MIRROR_KEY)).toBe(false)
  })

  it('V15：pagehide 与 visibilitychange(hidden) 在 400ms 前立即兜底写入；visible 不强制写', () => {
    const windowHandlers = new Map<string, () => void>()
    const docHandlers = new Map<string, () => void>()
    const fakeDocument = {
      visibilityState: 'visible',
      addEventListener: vi.fn((name: string, fn: () => void) => {
        docHandlers.set(name, fn)
      }),
      removeEventListener: vi.fn(),
    }
    vi.stubGlobal('document', fakeDocument)
    const win = globalThis.window as unknown as Record<string, unknown>
    win.addEventListener = vi.fn((name: string, fn: () => void) => {
      windowHandlers.set(name, fn)
    })
    win.removeEventListener = vi.fn()

    // 在创建 store 之后再手动触发其注册的监听回调
    const store = prepareStore()
    store.updateContent('隐藏页面前的输入')
    vi.advanceTimersByTime(50)
    expect(storageMap.has(MIRROR_KEY)).toBe(false)

    expect(windowHandlers.has('pagehide')).toBe(true)
    windowHandlers.get('pagehide')?.()
    expect(readMirrorRaw()?.content).toBe('隐藏页面前的输入')

    store.updateContent('切到后台时的输入')
    vi.advanceTimersByTime(50)
    expect(readMirrorRaw()?.content).toBe('隐藏页面前的输入')

    const docAddSpy = fakeDocument.addEventListener as ReturnType<typeof vi.fn>
    for (const [name, fn] of docAddSpy.mock.calls as Array<[string, () => void]>) {
      if (name === 'visibilitychange') docHandlers.set(name, fn)
    }
    fakeDocument.visibilityState = 'hidden'
    docHandlers.get('visibilitychange')?.()
    expect(readMirrorRaw()?.content).toBe('切到后台时的输入')

    store.updateContent('重新可见后的输入')
    fakeDocument.visibilityState = 'visible'
    docHandlers.get('visibilitychange')?.()
    expect(readMirrorRaw()?.content).toBe('切到后台时的输入')
  })

  it('V15：localStorage 读写删全部抛错时编辑与 800ms 自动保存不受影响且不输出正文', async () => {
    const secret = '配额满时的机密正文-XYZ'
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const logSpy = vi.spyOn(console, 'log').mockImplementation(() => {})

    const win = globalThis.window as unknown as Record<string, unknown>
    win.localStorage = {
      getItem: () => {
        throw new Error('denied')
      },
      setItem: () => {
        throw new Error('QuotaExceededError')
      },
      removeItem: () => {
        throw new Error('denied')
      },
    }

    const store = prepareStore()
    store.updateContent(secret)
    await vi.advanceTimersByTimeAsync(1200)
    expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)
    expect(store.saveStatus).toBe('saved')
    expect(store.draft.content).toBe(secret)
    expect(store.errorMessage).toBeNull()

    seedMirror()
    await store.retryLoad()
    expect(store.recoveryDraft).toBeNull()
    for (const spy of [errorSpy, warnSpy, logSpy]) {
      for (const call of spy.mock.calls) {
        expect(JSON.stringify(call)).not.toContain(secret)
      }
    }
  })
})
