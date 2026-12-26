import { describe, expect, it } from 'vitest'
import type { NoteSummary } from '@/types'
import {
  buildMentionPickerItems,
  MENTION_PICKER_MODE_HINTS,
  replaceMentionQueryWithToken,
} from '@/utils/assistantMentionPicker'

function makeSummary(index: number, overrides: Partial<NoteSummary> = {}): NoteSummary {
  return {
    id: `note-${index}`,
    knowledge_point_id: `kp-${index}`,
    title: `笔记 ${index}`,
    excerpt: `正文摘要 ${index}`,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: `2026-12-${String(index).padStart(2, '0')}T00:00:00Z`,
    knowledge_point_title: `知识点 ${index}`,
    course_id: `course-${index}`,
    course_name: `课程 ${index}`,
    character_count: 10,
    tag_names: [],
    ...overrides,
  }
}

describe('buildMentionPickerItems', () => {
  it('空查询按更新时间降序，最多 12 条，不包含正文摘要', () => {
    const summaries = Array.from({ length: 14 }, (_, index) =>
      makeSummary(14 - index),
    )
    const items = buildMentionPickerItems(summaries, '')
    expect(items).toHaveLength(12)
    expect(items[0]).toEqual({
      noteId: 'note-14',
      title: '笔记 14',
      path: '课程 14 / 知识点 14',
      updatedAt: '2026-12-14T00:00:00Z',
    })
    expect(items[11]?.noteId).toBe('note-3')
    expect(items[0]).not.toHaveProperty('excerpt')
  })

  it('非空查询保留后端相关性顺序，跳过无效标题与重复笔记', () => {
    const items = buildMentionPickerItems(
      [
        makeSummary(1, { title: '  数组  ' }),
        makeSummary(2, { title: '坏\n标题' }),
        makeSummary(1, { title: '重复' }),
        makeSummary(3, { title: '   ', course_name: '', knowledge_point_title: '仅知识点' }),
        makeSummary(4, { title: '链表', course_name: '', knowledge_point_title: '线性表' }),
      ],
      ' 数组 ',
    )
    expect(items).toEqual([
      {
        noteId: 'note-1',
        title: '数组',
        path: '课程 1 / 知识点 1',
        updatedAt: '2026-12-01T00:00:00Z',
      },
      {
        noteId: 'note-4',
        title: '链表',
        path: '线性表',
        updatedAt: '2026-12-04T00:00:00Z',
      },
    ])
  })

  it('暴露 agent / qa 模式提示', () => {
    expect(MENTION_PICKER_MODE_HINTS.agent).toBe('第一个 @ 笔记为整理目标，其余作为参考')
    expect(MENTION_PICKER_MODE_HINTS.qa).toBe('将在所选笔记范围内检索回答')
  })
})

describe('replaceMentionQueryWithToken', () => {
  it('替换 @查询词 为 token，已有空白不重复补并重算偏移', () => {
    const result = replaceMentionQueryWithToken(
      { content: '整理 @链 后续', mentions: [] },
      { query: '链', startOffset: 3, endOffset: 5 },
      { noteId: 'note-a', title: '链表笔记' },
    )
    expect(result).toEqual({
      status: 'inserted',
      serialized: {
        content: '整理 @链表笔记 后续',
        mentions: [{ noteId: 'note-a', title: '链表笔记', startOffset: 3, endOffset: 8 }],
      },
      caretOffset: 9,
    })
  })

  it('位于末尾时补一个空格并将光标移到空格后', () => {
    const result = replaceMentionQueryWithToken(
      { content: '整理 @链', mentions: [] },
      { query: '链', startOffset: 3, endOffset: 5 },
      { noteId: 'note-a', title: '🚀 链表' },
    )
    expect(result.status).toBe('inserted')
    expect(result.serialized).toEqual({
      content: '整理 @🚀 链表',
      mentions: [{ noteId: 'note-a', title: '🚀 链表', startOffset: 3, endOffset: 8 }],
    })
    expect(result.caretOffset).toBe(9)
  })

  it('保留已有 token 并重新计算全部偏移', () => {
    const result = replaceMentionQueryWithToken(
      {
        content: '@数组 参考 @链',
        mentions: [{ noteId: 'note-b', title: '数组', startOffset: 0, endOffset: 3 }],
      },
      { query: '链', startOffset: 7, endOffset: 9 },
      { noteId: 'note-a', title: '新笔记' },
    )
    expect(result.status).toBe('inserted')
    expect(result.serialized).toEqual({
      content: '@数组 参考 @新笔记',
      mentions: [
        { noteId: 'note-b', title: '数组', startOffset: 0, endOffset: 3 },
        { noteId: 'note-a', title: '新笔记', startOffset: 7, endOffset: 11 },
      ],
    })
    expect(result.caretOffset).toBe(12)
  })

  it('查询范围非法、重复、超量时安全失败', () => {
    const base = { content: '整理 @链', mentions: [] }
    const query = { query: '链', startOffset: 3, endOffset: 5 }
    expect(
      replaceMentionQueryWithToken(base, { ...query, query: '表' }, {
        noteId: 'note-a',
        title: '链表',
      }).status,
    ).toBe('invalid')
    expect(
      replaceMentionQueryWithToken(
        { content: '@数组 @链', mentions: [{ noteId: 'note-b', title: '数组', startOffset: 0, endOffset: 3 }] },
        { query: '@链', startOffset: 4, endOffset: 6 },
        { noteId: 'note-a', title: '链表' },
      ).status,
    ).toBe('invalid')
    expect(
      replaceMentionQueryWithToken(
        {
          content: '@数组 @链',
          mentions: [{ noteId: 'note-b', title: '数组', startOffset: 0, endOffset: 3 }],
        },
        { query: '链', startOffset: 5, endOffset: 7 },
        { noteId: 'note-b', title: '数组' },
      ).status,
    ).toBe('duplicate')
    const sixMentions = Array.from({ length: 5 }, (_, index) => ({
      noteId: `note-${index}`,
      title: `笔记${index}`,
      startOffset: 0,
      endOffset: 4,
    }))
    expect(
      replaceMentionQueryWithToken(
        { content: '整理 @链', mentions: sixMentions },
        query,
        { noteId: 'note-new', title: '新笔记' },
      ).status,
    ).toBe('limit')
    expect(
      replaceMentionQueryWithToken(base, query, { noteId: ' ', title: '新笔记' }).status,
    ).toBe('invalid')
  })
})
