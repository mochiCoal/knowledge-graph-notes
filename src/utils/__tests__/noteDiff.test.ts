import { describe, expect, it } from 'vitest'
import { diffNoteLines, diffNoteVersions, splitNoteLines } from '@/utils/noteDiff'

describe('noteDiff 行级 LCS 差异', () => {
  it('相同内容、空内容均判定为无差异', () => {
    const same = diffNoteLines('第一行\n第二行', '第一行\n第二行')
    expect(same.hasChanges).toBe(false)
    expect(same.added).toBe(0)
    expect(same.removed).toBe(0)
    expect(same.entries.map((entry) => entry.kind)).toEqual(['equal', 'equal'])

    const empty = diffNoteLines('', '')
    expect(empty.hasChanges).toBe(false)
    expect(empty.entries).toEqual([])
  })

  it('输出 equal / add / remove 行及新旧行号', () => {
    const result = diffNoteLines('A\nB\nC', 'A\nX\nC\nD')
    expect(result.hasChanges).toBe(true)
    expect(result.added).toBe(2)
    expect(result.removed).toBe(1)
    expect(result.entries).toEqual([
      { kind: 'equal', content: 'A', oldLine: 1, newLine: 1 },
      { kind: 'remove', content: 'B', oldLine: 2, newLine: null },
      { kind: 'add', content: 'X', oldLine: null, newLine: 2 },
      { kind: 'equal', content: 'C', oldLine: 3, newLine: 3 },
      { kind: 'add', content: 'D', oldLine: null, newLine: 4 },
    ])
  })

  it('CRLF 归一化并忽略末尾换行差异，保留正文空行', () => {
    expect(diffNoteLines('A\r\n\r\nB\r\n', 'A\n\nB').hasChanges).toBe(false)
    expect(splitNoteLines('A\r\nB\r\n')).toEqual(['A', 'B'])
    expect(splitNoteLines('')).toEqual([])

    const blankChanged = diffNoteLines('A\n\nB', 'A\nB')
    expect(blankChanged.hasChanges).toBe(true)
    expect(blankChanged.entries.some((entry) => entry.kind === 'remove' && entry.content === '')).toBe(true)
  })

  it('纯新增与纯删除块正确计算行号', () => {
    const added = diffNoteLines('A', 'A\nB\nC')
    expect(added.entries).toEqual([
      { kind: 'equal', content: 'A', oldLine: 1, newLine: 1 },
      { kind: 'add', content: 'B', oldLine: null, newLine: 2 },
      { kind: 'add', content: 'C', oldLine: null, newLine: 3 },
    ])

    const removed = diffNoteLines('A\nB\nC', 'A')
    expect(removed.entries).toEqual([
      { kind: 'equal', content: 'A', oldLine: 1, newLine: 1 },
      { kind: 'remove', content: 'B', oldLine: 2, newLine: null },
      { kind: 'remove', content: 'C', oldLine: 3, newLine: null },
    ])
  })

  it('标题不同也会产生差异', () => {
    const same = diffNoteVersions({ title: '标题', content: '正文' }, { title: '标题', content: '正文' })
    expect(same.hasChanges).toBe(false)

    const changed = diffNoteVersions({ title: '旧标题', content: '正文' }, { title: '新标题', content: '正文' })
    expect(changed.hasChanges).toBe(true)
    expect(changed.entries.some((entry) => entry.kind === 'remove' && entry.content === '旧标题')).toBe(true)
    expect(changed.entries.some((entry) => entry.kind === 'add' && entry.content === '新标题')).toBe(true)
  })
})
