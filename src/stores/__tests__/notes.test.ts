import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useNotesStore } from '@/stores/notes'
import type { KnowledgePoint, Note } from '@/types'

const notesApiMock = vi.hoisted(() => ({
  saveNote: vi.fn(),
  deleteNote: vi.fn(),
}))

vi.mock('@/services/notes', () => ({
  notesApi: notesApiMock,
}))

vi.mock('@/services/courses', () => ({
  coursesApi: {},
}))

vi.mock('@/services/relations', () => ({
  relationsApi: {},
}))

vi.mock('@/services/tags', () => ({
  tagsApi: {},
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
  notesApiMock.saveNote.mockReset()
  notesApiMock.deleteNote.mockReset()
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
})
