import { describe, expect, it } from 'vitest'
import type { ChatMessageMention } from '@/types/assistant'
import {
  CHAT_MENTION_INVALID_CODE,
  CHAT_MENTION_INVALID_MESSAGE,
  CHAT_MENTION_REQUIRED_CODE,
  CHAT_MENTION_REQUIRED_MESSAGE,
  MAX_CHAT_MENTIONS,
  MENTION_TITLE_MAX_CHARS,
  computeMentionOffsets,
  fromMessageMentionsForRetry,
  getMentionBadgeKind,
  getMentionBadgeLabel,
  insertMentionIntoContent,
  normalizeMentionTitle,
  roleForMentions,
  splitContentByMentions,
  toMentionInputs,
  validateMentionsForSend,
  type MentionDisplaySpan,
} from '@/utils/assistantMentions'

function makeDisplayMention(
  overrides: Partial<MentionDisplaySpan> = {},
): MentionDisplaySpan {
  return {
    note_id: 'note-a',
    note_title: '链表笔记',
    role: 'target',
    start_offset: 0,
    end_offset: 5,
    note_status: 'available',
    ...overrides,
  }
}

function makeMessageMention(
  overrides: Partial<ChatMessageMention> = {},
): ChatMessageMention {
  return {
    id: 'mention-1',
    message_id: 'message-1',
    note_id: 'note-a',
    note_title: '链表笔记',
    role: 'target',
    start_offset: 0,
    end_offset: 5,
    note_status: 'available',
    ...overrides,
  }
}

describe('normalizeMentionTitle', () => {
  it('裁剪首尾空白并保留中文、emoji 与内部空格', () => {
    expect(normalizeMentionTitle('  链表笔记  ')).toBe('链表笔记')
    expect(normalizeMentionTitle('🚀 链表 笔记')).toBe('🚀 链表 笔记')
    expect(normalizeMentionTitle('链 表')).toBe('链 表')
    expect(normalizeMentionTitle('长'.repeat(MENTION_TITLE_MAX_CHARS))).toBe(
      '长'.repeat(MENTION_TITLE_MAX_CHARS),
    )
  })

  it('拒绝空标题、超长标题、换行与控制字符', () => {
    for (const value of [
      '',
      '   ',
      '长'.repeat(MENTION_TITLE_MAX_CHARS + 1),
      '链\n表',
      '链\r表',
      '链\t表',
      '链\u0000表',
      '链\u007f表',
    ]) {
      expect(normalizeMentionTitle(value)).toBeNull()
    }
  })
})

describe('computeMentionOffsets 与 toMentionInputs', () => {
  it('按 trim 后正文的 Unicode 标量计算偏移并规范化标题与 noteId', () => {
    const result = computeMentionOffsets([
      { type: 'text', text: '  ' },
      {
        type: 'mention',
        mention: { noteId: ' note-a ', title: '  链表笔记  ' },
      },
      { type: 'text', text: ' 整理当前笔记  ' },
    ])
    expect(result).toEqual({
      content: '@链表笔记 整理当前笔记',
      mentions: [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      ],
    })
  })

  it('emoji 与空格标题按 Unicode 标量计数', () => {
    const result = computeMentionOffsets([
      { type: 'text', text: '参考 ' },
      {
        type: 'mention',
        mention: { noteId: 'note-b', title: '🚀 链表 笔记' },
      },
      { type: 'text', text: ' 总结 ' },
    ])
    expect(result.content).toBe('参考 @🚀 链表 笔记 总结')
    expect([...result.content]).toHaveLength(14)
    expect(result.mentions).toEqual([
      { noteId: 'note-b', title: '🚀 链表 笔记', startOffset: 3, endOffset: 11 },
    ])
  })

  it('支持多个提及并保持顺序，toMentionInputs 返回同一列表', () => {
    const parts = [
      { type: 'mention' as const, mention: { noteId: 'note-a', title: '链表笔记' } },
      { type: 'text' as const, text: ' 和 ' },
      { type: 'mention' as const, mention: { noteId: 'note-b', title: '数组笔记' } },
      { type: 'text' as const, text: ' 比较' },
    ]
    const result = computeMentionOffsets(parts)
    expect(result).toEqual({
      content: '@链表笔记 和 @数组笔记 比较',
      mentions: [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
        { noteId: 'note-b', title: '数组笔记', startOffset: 8, endOffset: 13 },
      ],
    })
    expect(toMentionInputs(parts)).toEqual(result.mentions)
  })

  it('纯文本裁剪首尾空白，空白内容与非法 token 安全处理', () => {
    expect(
      computeMentionOffsets([{ type: 'text', text: '  普通 文本  ' }]),
    ).toEqual({ content: '普通 文本', mentions: [] })
    expect(computeMentionOffsets([{ type: 'text', text: '   ' }])).toEqual({
      content: '',
      mentions: [],
    })
    expect(
      computeMentionOffsets([
        { type: 'mention', mention: { noteId: '  ', title: '链表笔记' } },
        { type: 'text', text: ' 后续' },
      ]),
    ).toEqual({ content: '@链表笔记 后续', mentions: [] })
    expect(
      computeMentionOffsets([
        { type: 'mention', mention: { noteId: 'note-a', title: '链\n表' } },
        { type: 'text', text: ' 后续' },
      ]),
    ).toEqual({ content: '@链\n表 后续', mentions: [] })
  })
})

describe('validateMentionsForSend', () => {
  it('接受单个与多个合法提及（中文、emoji、空格与 trim 后偏移）', () => {
    expect(
      validateMentionsForSend('@链表笔记 @🚀 链表 笔记 参考整理', [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
        { noteId: 'note-b', title: '🚀 链表 笔记', startOffset: 6, endOffset: 14 },
      ]),
    ).toBeNull()
    expect(
      validateMentionsForSend('  @链表笔记 整理  ', [
        { noteId: 'note-a', title: ' 链表笔记 ', startOffset: 0, endOffset: 5 },
      ]),
    ).toBeNull()
    expect(validateMentionsForSend('普通问题', [])).toBeNull()
  })

  it('agent 整理快捷指令无提及时返回 CHAT_MENTION_REQUIRED', () => {
    expect(validateMentionsForSend('整理当前笔记', [], { mode: 'agent' })).toEqual({
      code: CHAT_MENTION_REQUIRED_CODE,
      message: CHAT_MENTION_REQUIRED_MESSAGE,
    })
    expect(validateMentionsForSend('整理当前笔记', [], { mode: 'qa' })).toBeNull()
    expect(validateMentionsForSend('请帮我整理当前笔记', [], { mode: 'agent' })).toBeNull()
    expect(
      validateMentionsForSend(
        '@链表笔记 整理当前笔记',
        [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }],
        { mode: 'agent' },
      ),
    ).toBeNull()
  })

  it('拒绝超量、重复、非法标题、非法偏移、乱序、重叠与 span 不匹配', () => {
    const invalid = {
      code: CHAT_MENTION_INVALID_CODE,
      message: CHAT_MENTION_INVALID_MESSAGE,
    }
    const six = Array.from({ length: MAX_CHAT_MENTIONS + 1 }, () => ({
      noteId: 'note-a',
      title: '链表笔记',
      startOffset: 0,
      endOffset: 5,
    }))
    expect(validateMentionsForSend('@链表笔记', six)).toEqual(invalid)

    const checkInvalid = (
      content: string,
      mentions: Array<{
        noteId: string
        title: string
        startOffset: number
        endOffset: number
      }>,
    ) => {
      expect(validateMentionsForSend(content, mentions)).toEqual(invalid)
    }

    checkInvalid('@链表笔记', [
      { noteId: '  ', title: '链表笔记', startOffset: 0, endOffset: 5 },
    ])
    checkInvalid('@链表笔记 @链表笔记', [
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      { noteId: 'note-a', title: '链表笔记', startOffset: 6, endOffset: 11 },
    ])
    for (const badTitle of ['   ', '长'.repeat(201), '链\n表', '链\t表']) {
      checkInvalid('@任意标题', [
        { noteId: 'note-a', title: badTitle, startOffset: 0, endOffset: 5 },
      ])
    }
    for (const [startOffset, endOffset] of [
      [-1, 3],
      [0, 0],
      [3, 1],
      [0, 6],
      [0, 99],
      [0.5, 3],
    ]) {
      checkInvalid('@链表笔记', [
        { noteId: 'note-a', title: '链表笔记', startOffset, endOffset },
      ])
    }
    checkInvalid('@链表笔记 @数组笔记', [
      { noteId: 'note-b', title: '数组笔记', startOffset: 6, endOffset: 11 },
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
    ])
    checkInvalid('@链表笔记链表', [
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      { noteId: 'note-b', title: '链表', startOffset: 4, endOffset: 6 },
    ])
    checkInvalid('@别的笔记', [
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
    ])
  })
})

describe('splitContentByMentions', () => {
  it('无提及或空内容时渲染纯文本，兼容 undefined', () => {
    expect(splitContentByMentions('  🚀 纯文本  ', undefined)).toEqual([
      { kind: 'text', text: '🚀 纯文本', startOffset: 0, endOffset: 5 },
    ])
    expect(splitContentByMentions('   ', [])).toEqual([])
    expect(splitContentByMentions('', [])).toEqual([])
  })

  it('按 Unicode 偏移分段并保留目标、参考与失效状态', () => {
    const target = makeDisplayMention()
    const trashed = makeDisplayMention({
      note_id: 'note-b',
      note_title: '🚀 链表 笔记',
      role: 'reference',
      start_offset: 9,
      end_offset: 17,
      note_status: 'trashed',
    })
    const content = '  @链表笔记 参考 @🚀 链表 笔记 总结  '
    expect(splitContentByMentions(content, [target, trashed])).toEqual([
      {
        kind: 'mention',
        text: '@链表笔记',
        mention: target,
        startOffset: 0,
        endOffset: 5,
      },
      {
        kind: 'text',
        text: ' 参考 ',
        startOffset: 5,
        endOffset: 9,
      },
      {
        kind: 'mention',
        text: '@🚀 链表 笔记',
        mention: trashed,
        startOffset: 9,
        endOffset: 17,
      },
      {
        kind: 'text',
        text: ' 总结',
        startOffset: 17,
        endOffset: 20,
      },
    ])

    const emojiPrefix = '🚀 @链表笔记'
    const emojiMention = makeDisplayMention({ start_offset: 2, end_offset: 7 })
    expect(splitContentByMentions(emojiPrefix, [emojiMention])).toEqual([
      { kind: 'text', text: '🚀 ', startOffset: 0, endOffset: 2 },
      {
        kind: 'mention',
        text: '@链表笔记',
        mention: emojiMention,
        startOffset: 2,
        endOffset: 7,
      },
    ])
  })

  it('偏移越界、乱序、重叠、重复、标题非法或 span 不匹配时回退纯文本', () => {
    const fallback = (content: string) => {
      const trimmed = content.trim()
      return [
        { kind: 'text' as const, text: trimmed, startOffset: 0, endOffset: [...trimmed].length },
      ]
    }

    expect(splitContentByMentions('  @别的笔记  ', [makeDisplayMention()])).toEqual(
      fallback('  @别的笔记  '),
    )
    expect(
      splitContentByMentions('@链表笔记', [
        makeDisplayMention({ start_offset: 0, end_offset: 99 }),
      ]),
    ).toEqual(fallback('@链表笔记'))
    expect(
      splitContentByMentions('@链表笔记', [
        makeDisplayMention({ start_offset: -1, end_offset: 5 }),
      ]),
    ).toEqual(fallback('@链表笔记'))
    expect(
      splitContentByMentions('@链表笔记 @数组笔记', [
        makeDisplayMention({
          note_id: 'note-b',
          note_title: '数组笔记',
          role: 'reference',
          start_offset: 6,
          end_offset: 11,
        }),
        makeDisplayMention(),
      ]),
    ).toEqual(fallback('@链表笔记 @数组笔记'))
    expect(
      splitContentByMentions('@链表笔记链表', [
        makeDisplayMention(),
        makeDisplayMention({
          note_id: 'note-b',
          role: 'reference',
          start_offset: 4,
          end_offset: 6,
        }),
      ]),
    ).toEqual(fallback('@链表笔记链表'))
    expect(
      splitContentByMentions('@链表笔记 @链表笔记', [
        makeDisplayMention(),
        makeDisplayMention({ start_offset: 6, end_offset: 11 }),
      ]),
    ).toEqual(fallback('@链表笔记 @链表笔记'))
    expect(
      splitContentByMentions('@链\n表', [
        makeDisplayMention({
          note_title: '链\n表',
          start_offset: 0,
          end_offset: 4,
        }),
      ]),
    ).toEqual(fallback('@链\n表'))
    const tooMany = Array.from({ length: MAX_CHAT_MENTIONS + 1 }, (_, index) =>
      makeDisplayMention({
        note_id: `note-${index}`,
        start_offset: 0,
        end_offset: 5,
      }),
    )
    expect(splitContentByMentions('@链表笔记', tooMany)).toEqual(fallback('@链表笔记'))
  })
})

describe('角色与展示辅助', () => {
  it('agent 首个提及为目标，其余为参考；qa 全部为参考', () => {
    expect(roleForMentions(0, 'agent')).toBe('target')
    expect(roleForMentions(1, 'agent')).toBe('reference')
    expect(roleForMentions(0, 'qa')).toBe('reference')
    expect(roleForMentions(2, 'qa')).toBe('reference')
  })

  it('区分目标、参考、限定与失效徽标', () => {
    expect(getMentionBadgeKind({ role: 'target', note_status: 'available' }, 'agent')).toBe(
      'target',
    )
    expect(
      getMentionBadgeKind({ role: 'reference', note_status: 'available' }, 'agent'),
    ).toBe('reference')
    expect(getMentionBadgeKind({ role: 'reference', note_status: 'available' }, 'qa')).toBe(
      'scope',
    )
    expect(getMentionBadgeKind({ role: 'target', note_status: 'trashed' }, 'agent')).toBe(
      'invalid',
    )
    expect(getMentionBadgeKind({ role: 'reference', note_status: 'missing' }, 'qa')).toBe(
      'invalid',
    )

    expect(getMentionBadgeLabel({ role: 'target', note_status: 'available' }, 'agent')).toBe(
      '目标',
    )
    expect(
      getMentionBadgeLabel({ role: 'reference', note_status: 'available' }, 'agent'),
    ).toBe('参考')
    expect(getMentionBadgeLabel({ role: 'reference', note_status: 'available' }, 'qa')).toBe(
      '限定',
    )
    expect(getMentionBadgeLabel({ role: 'target', note_status: 'trashed' }, 'agent')).toBe(
      '失效',
    )
  })
})

describe('fromMessageMentionsForRetry', () => {
  it('将历史提及映射为 camelCase 入参并按偏移排序，保留失效项', () => {
    expect(
      fromMessageMentionsForRetry([
        makeMessageMention({
          id: 'm2',
          note_id: 'note-b',
          note_title: '数组笔记',
          role: 'reference',
          start_offset: 6,
          end_offset: 11,
          note_status: 'trashed',
        }),
        makeMessageMention(),
      ]),
    ).toEqual([
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      { noteId: 'note-b', title: '数组笔记', startOffset: 6, endOffset: 11 },
    ])
    expect(fromMessageMentionsForRetry([])).toEqual([])
    expect(fromMessageMentionsForRetry(undefined)).toEqual([])
    expect(fromMessageMentionsForRetry(null)).toEqual([])
  })
})

describe('insertMentionIntoContent', () => {
  it('替换查询词、补空格并返回 trim 后偏移', () => {
    expect(
      insertMentionIntoContent('@链 整理', 0, 2, {
        noteId: 'note-a',
        title: '链表笔记',
      }),
    ).toEqual({
      content: '@链表笔记 整理',
      mention: { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      selectionOffset: 6,
    })

    const emoji = insertMentionIntoContent('🚀 @链', 2, 4, {
      noteId: 'note-a',
      title: '链表笔记',
    })
    expect(emoji).toEqual({
      content: '🚀 @链表笔记 ',
      mention: { noteId: 'note-a', title: '链表笔记', startOffset: 2, endOffset: 7 },
      selectionOffset: 8,
    })
    expect(validateMentionsForSend(emoji!.content, [emoji!.mention])).toBeNull()

    const leading = insertMentionIntoContent('  @链', 2, 4, {
      noteId: 'note-a',
      title: '链表笔记',
    })
    expect(leading).toEqual({
      content: '  @链表笔记 ',
      mention: { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      selectionOffset: 8,
    })
    expect(validateMentionsForSend(leading!.content, [leading!.mention])).toBeNull()

    const existingSpace = insertMentionIntoContent('@链 后续', 0, 2, {
      noteId: 'note-a',
      title: '链表笔记',
    })
    expect(existingSpace).toEqual({
      content: '@链表笔记 后续',
      mention: { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      selectionOffset: 6,
    })
  })

  it('非法选区、标题或 noteId 返回 null', () => {
    const mention = { noteId: 'note-a', title: '链表笔记' }
    expect(insertMentionIntoContent('abc', -1, 1, mention)).toBeNull()
    expect(insertMentionIntoContent('abc', 2, 1, mention)).toBeNull()
    expect(insertMentionIntoContent('abc', 0, 4, mention)).toBeNull()
    expect(insertMentionIntoContent('abc', 0.5, 1, mention)).toBeNull()
    expect(insertMentionIntoContent('@链', 0, 2, { noteId: ' ', title: '链表笔记' })).toBeNull()
    expect(insertMentionIntoContent('@链', 0, 2, { noteId: 'note-a', title: ' ' })).toBeNull()
    expect(
      insertMentionIntoContent('@链', 0, 2, { noteId: 'note-a', title: '链\n表' }),
    ).toBeNull()
  })
})
