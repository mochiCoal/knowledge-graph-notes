import { describe, expect, it } from 'vitest'
import {
  NOTE_SOURCE_STALE_MESSAGE,
  buildNoteRoute,
  normalizeNoteRouteExtras,
  noteRouteExtras,
  resolveNoteTarget,
} from '@/utils/noteNavigation'

describe('resolveNoteTarget', () => {
  it('已知笔记编号时精确匹配，不受更新时间排序影响', () => {
    const notes: [string, string][] = [
      ['note-b', '笔记 B'],
      ['note-a', '笔记 A'],
    ]
    expect(resolveNoteTarget(notes, 'note-a')).toEqual({ kind: 'exact', noteId: 'note-a' })
    expect(resolveNoteTarget(notes, ' note-b ')).toEqual({ kind: 'exact', noteId: 'note-b' })
  })

  it('指定的笔记已删除时返回 stale，不会退回到其他笔记', () => {
    expect(resolveNoteTarget([['note-b', '笔记 B']], 'note-a')).toEqual({ kind: 'stale' })
    expect(NOTE_SOURCE_STALE_MESSAGE).toContain('失效')
  })

  it('只有知识点编号时按笔记数量返回空、单篇或多篇选择', () => {
    expect(resolveNoteTarget([], null)).toEqual({ kind: 'empty' })
    expect(resolveNoteTarget([['note-a', '  ']])).toEqual({
      kind: 'single',
      noteId: 'note-a',
      title: '未命名笔记',
    })
    expect(
      resolveNoteTarget([
        ['note-b', '笔记 B'],
        ['note-a', '笔记 A'],
      ]),
    ).toEqual({
      kind: 'choose',
      choices: [
        { noteId: 'note-b', title: '笔记 B' },
        { noteId: 'note-a', title: '笔记 A' },
      ],
    })
  })
})

describe('笔记路由构建', () => {
  it('组合知识点、笔记与来源参数，并过滤空白与保留键', () => {
    expect(
      buildNoteRoute('kp-1', ' note-a ', {
        point: 'other',
        note: 'other',
        fromReview: '1',
        from: 'kp-2',
        fromNote: 'note-x',
        empty: '   ',
      }),
    ).toEqual({
      name: 'notes',
      query: {
        fromReview: '1',
        from: 'kp-2',
        fromNote: 'note-x',
        point: 'kp-1',
        note: 'note-a',
      },
    })
    expect(buildNoteRoute('kp-1', '   ')).toEqual({
      name: 'notes',
      query: { point: 'kp-1' },
    })
  })

  it('只从现有路由查询中提取有效的来源参数', () => {
    expect(
      noteRouteExtras({
        point: 'kp-1',
        note: 'note-a',
        fromReview: '1',
        from: 'kp-0',
        fromNote: 123,
        tag: 'tag-1',
      }),
    ).toEqual({ fromReview: '1', from: 'kp-0' })
    expect(normalizeNoteRouteExtras({ fromReview: '  ' })).toEqual({})
  })
})
