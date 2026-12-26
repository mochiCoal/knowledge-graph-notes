import { describe, expect, it } from 'vitest'
import {
  buildQuickPromptSerialization,
  editorPartsFromSerialized,
  editorTokenBadgeLabel,
  editorTokenRole,
  editorTokenRoleLabel,
  findMentionQuery,
  findMentionQueryForParts,
  plainTextFromClipboard,
  removeAdjacentMention,
  sanitizePastedPlainText,
  sequenceToPlainText,
  serializeEditorSequence,
} from '@/utils/assistantMentionEditor'

describe('editorPartsFromSerialized', () => {
  it('按正文与提及重建文本与 token 片段，并兼容 emoji 偏移', () => {
    expect(
      editorPartsFromSerialized('  @🚀 链表 笔记 整理  ', [
        { noteId: 'note-a', title: '🚀 链表 笔记', startOffset: 0, endOffset: 8 },
      ]),
    ).toEqual([
      { type: 'mention', mention: { noteId: 'note-a', title: '🚀 链表 笔记' } },
      { type: 'text', text: ' 整理' },
    ])
    expect(editorPartsFromSerialized('  纯文本  ', [])).toEqual([
      { type: 'text', text: '纯文本' },
    ])
    expect(editorPartsFromSerialized('   ', [])).toEqual([])
  })

  it('偏移非法时安全回退为纯文本', () => {
    expect(
      editorPartsFromSerialized('@链表笔记', [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 99 },
      ]),
    ).toEqual([{ type: 'text', text: '@链表笔记' }])
  })
})

describe('serializeEditorSequence', () => {
  it('按 DOM 顺序序列化文本、换行、token，按 trim 后正文计算偏移', () => {
    const result = serializeEditorSequence([
      { type: 'text', text: '  ' },
      { type: 'token', noteId: 'note-a', title: '  链表笔记  ' },
      { type: 'text', text: ' 参考 ' },
      { type: 'break' },
      { type: 'token', noteId: 'note-b', title: '🚀 数组 笔记' },
      { type: 'text', text: '  ' },
    ])
    expect(result).toEqual({
      content: '@链表笔记 参考 \n@🚀 数组 笔记',
      mentions: [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
        { noteId: 'note-b', title: '🚀 数组 笔记', startOffset: 10, endOffset: 18 },
      ],
    })
  })

  it('非法 token 退化为普通文本，同 noteId 只保留第一个 token', () => {
    expect(
      serializeEditorSequence([
        { type: 'token', noteId: 'note-a', title: '链表笔记' },
        { type: 'text', text: ' ' },
        { type: 'token', noteId: 'note-a', title: '链表笔记', fallbackText: '@链表笔记' },
        { type: 'text', text: ' ' },
        { type: 'token', noteId: '  ', title: '数组笔记', fallbackText: '@数组笔记' },
        { type: 'text', text: ' ' },
        { type: 'token', noteId: 'note-c', title: '链\n表', fallbackText: '@坏标题' },
      ]),
    ).toEqual({
      content: '@链表笔记 @链表笔记 @数组笔记 @坏标题',
      mentions: [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }],
    })
  })

  it('sequenceToPlainText 将 token 输出为 @标题，便于复制纯文本', () => {
    expect(
      sequenceToPlainText([
        { type: 'text', text: '参考 ' },
        { type: 'token', noteId: 'note-a', title: ' 链表笔记 ' },
        { type: 'break' },
        { type: 'token', noteId: 'note-b', title: '坏\n标题', fallbackText: '@备用' },
      ]),
    ).toBe('参考 @链表笔记\n@备用')
  })
})

describe('buildQuickPromptSerialization', () => {
  it('无提及时等同于替换为提示词', () => {
    expect(buildQuickPromptSerialization('旧问题', [], '整理当前笔记')).toEqual({
      content: '整理当前笔记',
      mentions: [],
    })
  })

  it('保留现有 token 并置前，后接空格与提示词，重算偏移', () => {
    const result = buildQuickPromptSerialization(
      '旧问题 @链表笔记 与 @数组笔记',
      [
        { noteId: 'note-a', title: '链表笔记', startOffset: 4, endOffset: 9 },
        { noteId: 'note-b', title: '数组笔记', startOffset: 12, endOffset: 17 },
      ],
      '整理当前笔记',
    )
    expect(result).toEqual({
      content: '@链表笔记 @数组笔记 整理当前笔记',
      mentions: [
        { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
        { noteId: 'note-b', title: '数组笔记', startOffset: 6, endOffset: 11 },
      ],
    })
  })
})

describe('token 角色标记', () => {
  it('agent 首个 token 为目标、其余参考；qa 统一限定', () => {
    expect(editorTokenRole(0, 'agent')).toBe('target')
    expect(editorTokenRole(1, 'agent')).toBe('reference')
    expect(editorTokenRole(0, 'qa')).toBe('scope')
    expect(editorTokenBadgeLabel('target')).toBe('')
    expect(editorTokenBadgeLabel('reference')).toBe('')
    expect(editorTokenBadgeLabel('scope')).toBe('限定')
    expect(editorTokenRoleLabel('target')).toBe('整理目标')
    expect(editorTokenRoleLabel('reference')).toBe('参考笔记')
    expect(editorTokenRoleLabel('scope')).toBe('限定检索')
  })
})

describe('findMentionQuery', () => {
  it('识别连续非空白查询词与空查询，空白或缺少 @ 时返回 null', () => {
    expect(findMentionQuery('整理 @链表', 7)).toEqual({
      query: '链表',
      startOffset: 3,
      endOffset: 6,
    })
    expect(findMentionQuery('@', 1)).toEqual({
      query: '',
      startOffset: 0,
      endOffset: 1,
    })
    expect(findMentionQuery('参考 @🚀 链', 5)).toEqual({
      query: '🚀',
      startOffset: 3,
      endOffset: 5,
    })
    expect(findMentionQuery('参考 @', 4)).toEqual({
      query: '',
      startOffset: 3,
      endOffset: 4,
    })
    expect(findMentionQuery('整理 @链表 ', 7)).toBeNull()
    expect(findMentionQuery('普通文本', 4)).toBeNull()
    expect(findMentionQuery('', 0)).toBeNull()
  })
})

describe('findMentionQueryForParts', () => {
  const parts = editorPartsFromSerialized('@链表笔记 参考 @数组', [
    { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
  ])

  it('token 内或 token 末尾不触发；文本中的 @ 正常触发并返回全局偏移', () => {
    expect(findMentionQueryForParts(parts, 3)).toBeNull()
    expect(findMentionQueryForParts(parts, 5)).toBeNull()
    expect(findMentionQueryForParts(parts, 12)).toEqual({
      query: '数组',
      startOffset: 9,
      endOffset: 12,
    })
    expect(findMentionQueryForParts(parts, 8)).toBeNull()
  })
})

describe('removeAdjacentMention', () => {
  const mentions = [
    { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
    { noteId: 'note-b', title: '数组笔记', startOffset: 6, endOffset: 11 },
  ]

  it('Backspace 在 token 末尾一次删除整个 token 并调整后续偏移', () => {
    expect(removeAdjacentMention('@链表笔记 @数组笔记后续', mentions, 11, 'backward')).toEqual({
      content: '@链表笔记 后续',
      mentions: [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }],
      caretOffset: 6,
    })
  })

  it('Delete 在 token 开头一次删除整个 token，并处理首尾裁剪', () => {
    expect(removeAdjacentMention('@链表笔记 @数组笔记', mentions, 0, 'forward')).toEqual({
      content: '@数组笔记',
      mentions: [{ noteId: 'note-b', title: '数组笔记', startOffset: 0, endOffset: 5 }],
      caretOffset: 0,
    })
    expect(removeAdjacentMention('@链表笔记 @数组笔记', mentions, 6, 'forward')).toEqual({
      content: '@链表笔记',
      mentions: [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }],
      caretOffset: 5,
    })
  })

  it('光标不紧邻 token 时返回 null', () => {
    expect(removeAdjacentMention('@链表笔记 @数组笔记', mentions, 4, 'backward')).toBeNull()
    expect(removeAdjacentMention('@链表笔记 @数组笔记', mentions, 5, 'forward')).toBeNull()
    expect(removeAdjacentMention('普通文本', [], 0, 'backward')).toBeNull()
  })
})

describe('剪贴板纯文本处理', () => {
  it('规范化换行，不保留富文本', () => {
    expect(sanitizePastedPlainText('a\r\nb\rc')).toBe('a\nb\nc')
  })

  it('优先使用 text/plain；无纯文本时从 HTML 提取并去掉标签与脚本样式', () => {
    expect(plainTextFromClipboard('第一行\r\n第二行', '<b>忽略</b>')).toBe('第一行\n第二行')
    expect(
      plainTextFromClipboard(
        '',
        '<style>.x{color:red}</style><p>参考&nbsp;<b>@链表笔记</b></p><script>alert(1)</script><div>第二行</div>',
      ),
    ).toBe('参考 @链表笔记\n第二行\n')
    expect(plainTextFromClipboard('', '')).toBe('')
  })
})
