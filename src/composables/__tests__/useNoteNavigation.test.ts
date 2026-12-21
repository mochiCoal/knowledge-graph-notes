import { describe, expect, it, vi } from 'vitest'
import {
  createNoteNavigationState,
  createNoteNavigator,
} from '@/composables/useNoteNavigation'
import { NOTE_SOURCE_STALE_MESSAGE } from '@/utils/noteNavigation'

type NoteList = [string, string][]

function setup(notesByPoint: Record<string, NoteList>) {
  const listPointNotes = vi.fn(async (pointId: string) => notesByPoint[pointId] ?? [])
  const navigate = vi.fn(async () => undefined)
  const state = createNoteNavigationState()
  const nav = createNoteNavigator({ listPointNotes, navigate }, state)
  return { nav, state, listPointNotes, navigate }
}

describe('createNoteNavigator', () => {
  it('已知笔记编号时精确跳转并携带来源参数', async () => {
    const { nav, state, navigate } = setup({
      'kp-1': [
        ['note-b', '笔记 B'],
        ['note-a', '笔记 A'],
      ],
    })

    expect(await nav.open('kp-1', 'note-a', { fromReview: '1' })).toBe(true)
    expect(navigate).toHaveBeenCalledWith({
      name: 'notes',
      query: { fromReview: '1', point: 'kp-1', note: 'note-a' },
    })
    expect(state.notice).toBeNull()
    expect(state.busy).toBe(false)
  })

  it('来源笔记已删除时提示失效并保留当前位置，不跳转到同知识点其他笔记', async () => {
    const { nav, state, navigate } = setup({
      'kp-1': [['note-b', '笔记 B']],
    })

    expect(await nav.open('kp-1', 'note-a')).toBe(false)
    expect(navigate).not.toHaveBeenCalled()
    expect(state.notice).toBe(NOTE_SOURCE_STALE_MESSAGE)
    expect(state.pending).toBeNull()
    expect(state.busy).toBe(false)
  })

  it('只有知识点编号且有多篇笔记时展示选择，选择后再跳转', async () => {
    const { nav, state, navigate } = setup({
      'kp-1': [
        ['note-b', '笔记 B'],
        ['note-a', '笔记 A'],
      ],
    })

    expect(await nav.open('kp-1', undefined, { from: 'kp-0' })).toBe(false)
    expect(navigate).not.toHaveBeenCalled()
    expect(state.pending).toEqual({
      pointId: 'kp-1',
      choices: [
        { noteId: 'note-b', title: '笔记 B' },
        { noteId: 'note-a', title: '笔记 A' },
      ],
      extras: { from: 'kp-0' },
    })

    expect(await nav.chooseNote('note-b')).toBe(true)
    expect(navigate).toHaveBeenCalledWith({
      name: 'notes',
      query: { from: 'kp-0', point: 'kp-1', note: 'note-b' },
    })
    expect(state.pending).toBeNull()
  })

  it('单篇直接打开，空知识点打开知识点工作区，取消选择清空待选状态', async () => {
    const single = setup({ 'kp-1': [['note-a', '笔记 A']] })
    expect(await single.nav.open('kp-1')).toBe(true)
    expect(single.navigate).toHaveBeenCalledWith({
      name: 'notes',
      query: { point: 'kp-1', note: 'note-a' },
    })

    const empty = setup({ 'kp-2': [] })
    expect(await empty.nav.open('kp-2')).toBe(true)
    expect(empty.navigate).toHaveBeenCalledWith({
      name: 'notes',
      query: { point: 'kp-2' },
    })

    const multiple = setup({
      'kp-1': [
        ['note-b', '笔记 B'],
        ['note-a', '笔记 A'],
      ],
    })
    await multiple.nav.open('kp-1')
    expect(multiple.state.pending).not.toBeNull()
    multiple.nav.cancelChoices()
    expect(multiple.state.pending).toBeNull()
    expect(await multiple.nav.chooseNote('note-a')).toBe(false)
  })

  it('读取失败时提示错误且不跳转', async () => {
    const listPointNotes = vi.fn(async () => {
      throw new Error('数据库锁定')
    })
    const navigate = vi.fn(async () => undefined)
    const state = createNoteNavigationState()
    const nav = createNoteNavigator({ listPointNotes, navigate }, state)

    expect(await nav.open('kp-1', 'note-a')).toBe(false)
    expect(navigate).not.toHaveBeenCalled()
    expect(state.notice).toBe('无法打开笔记：数据库锁定')
    expect(state.busy).toBe(false)
  })

  it('连续打开时丢弃过期请求的结果', async () => {
    let resolveFirst!: (value: NoteList) => void
    const firstList = new Promise<NoteList>((resolve) => {
      resolveFirst = resolve
    })
    const listPointNotes = vi
      .fn<(pointId: string) => Promise<NoteList>>()
      .mockReturnValueOnce(firstList)
      .mockResolvedValueOnce([['note-b', '笔记 B']])
    const navigate = vi.fn(async () => undefined)
    const state = createNoteNavigationState()
    const nav = createNoteNavigator({ listPointNotes, navigate }, state)

    const first = nav.open('kp-1', 'note-a')
    const second = nav.open('kp-2', 'note-b')
    expect(await second).toBe(true)
    resolveFirst([['note-a', '笔记 A']])
    expect(await first).toBe(false)

    expect(navigate).toHaveBeenCalledTimes(1)
    expect(navigate).toHaveBeenCalledWith({
      name: 'notes',
      query: { point: 'kp-2', note: 'note-b' },
    })
    expect(state.notice).toBeNull()
    expect(state.busy).toBe(false)
  })
})
