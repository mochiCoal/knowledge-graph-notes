import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useNotesStore } from '@/stores/notes'
import { useMasteryStore } from '@/stores/mastery'
import { buildSelectionCardPlan } from '@/utils/review'
import type { KnowledgePoint, Note } from '@/types'

const notesApiMock = vi.hoisted(() => ({
  getNote: vi.fn(),
  saveNote: vi.fn(),
  deleteNote: vi.fn(),
  restoreNoteVersion: vi.fn(),
}))

vi.mock('@/services/notes', () => ({
  notesApi: notesApiMock,
}))

vi.mock('@/services/courses', () => ({
  coursesApi: {},
}))

vi.mock('@/services/relations', () => ({
  relationsApi: { generateSuggestions: async () => [] },
}))

vi.mock('@/services/tags', () => ({
  tagsApi: { listNoteTags: async () => [] },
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
  notesApiMock.getNote.mockReset()
  notesApiMock.saveNote.mockReset()
  notesApiMock.deleteNote.mockReset()
  notesApiMock.restoreNoteVersion.mockReset()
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
    expect(store.loadFailed).toBe(true)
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
