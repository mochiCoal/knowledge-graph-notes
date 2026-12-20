import { describe, expect, it } from 'vitest'
import {
  LINE_DIFF_FALLBACK_MAX_LINES,
  LINE_DIFF_MAX_LINES,
  computeLineDiff,
} from '@/utils/lineDiff'

describe('computeLineDiff 行级差异', () => {
  it('相同文本全部为 same 并保留行号', () => {
    const result = computeLineDiff('第一行\n第二行', '第一行\n第二行')
    expect(result.mode).toBe('lcs')
    expect(result.truncated).toBe(false)
    expect(result.beforeLineCount).toBe(2)
    expect(result.afterLineCount).toBe(2)
    expect(result.entries).toEqual([
      { kind: 'same', content: '第一行', oldLine: 1, newLine: 1 },
      { kind: 'same', content: '第二行', oldLine: 2, newLine: 2 },
    ])
  })

  it('空文本新增与清空删除', () => {
    expect(computeLineDiff('', '甲\n乙')).toMatchObject({
      mode: 'lcs',
      beforeLineCount: 0,
      afterLineCount: 2,
      entries: [
        { kind: 'added', content: '甲', oldLine: null, newLine: 1 },
        { kind: 'added', content: '乙', oldLine: null, newLine: 2 },
      ],
    })
    expect(computeLineDiff('甲\n乙', '')).toMatchObject({
      mode: 'lcs',
      beforeLineCount: 2,
      afterLineCount: 0,
      entries: [
        { kind: 'removed', content: '甲', oldLine: 1, newLine: null },
        { kind: 'removed', content: '乙', oldLine: 2, newLine: null },
      ],
    })
    expect(computeLineDiff('', '').entries).toEqual([])
  })

  it('中间行修改输出 removed + added 并保持共同上下文', () => {
    const result = computeLineDiff('a\nb\nc', 'a\nB\nc')
    expect(result.entries).toEqual([
      { kind: 'same', content: 'a', oldLine: 1, newLine: 1 },
      { kind: 'removed', content: 'b', oldLine: 2, newLine: null },
      { kind: 'added', content: 'B', oldLine: null, newLine: 2 },
      { kind: 'same', content: 'c', oldLine: 3, newLine: 3 },
    ])
  })

  it('兼容 CRLF 与单个结尾换行', () => {
    const result = computeLineDiff('a\r\nb\r\n', 'a\nb\nc\n')
    expect(result.entries).toEqual([
      { kind: 'same', content: 'a', oldLine: 1, newLine: 1 },
      { kind: 'same', content: 'b', oldLine: 2, newLine: 2 },
      { kind: 'added', content: 'c', oldLine: null, newLine: 3 },
    ])
  })

  it('末尾多条空行按真实内容参与差异', () => {
    const result = computeLineDiff('a\n\n', 'a')
    expect(result.entries).toEqual([
      { kind: 'same', content: 'a', oldLine: 1, newLine: 1 },
      { kind: 'removed', content: '', oldLine: 2, newLine: null },
    ])
  })

  it('超过行数上限时回退为前后并排预览并截断', () => {
    const before = Array.from({ length: 160 }, (_, index) => `旧 ${index + 1}`).join('\n')
    const after = Array.from({ length: 141 }, (_, index) => `新 ${index + 1}`).join('\n')
    const result = computeLineDiff(before, after)
    expect(result.mode).toBe('fallback')
    expect(result.entries).toEqual([])
    expect(result.fallbackBefore).toHaveLength(LINE_DIFF_FALLBACK_MAX_LINES)
    expect(result.fallbackAfter).toHaveLength(LINE_DIFF_FALLBACK_MAX_LINES)
    expect(result.fallbackBefore[0]).toBe('旧 1')
    expect(result.fallbackBefore[result.fallbackBefore.length - 1]).toBe(
      `旧 ${LINE_DIFF_FALLBACK_MAX_LINES}`,
    )
    expect(result.truncated).toBe(true)
    expect(result.beforeLineCount).toBe(160)
    expect(result.afterLineCount).toBe(141)
    expect(LINE_DIFF_MAX_LINES).toBe(300)
  })

  it('超过字符上限时回退并截断超长单行', () => {
    const longLine = '字'.repeat(201)
    const before = `${'a'.repeat(20001)}\n${longLine}`
    const after = 'ok'
    const result = computeLineDiff(before, after)
    expect(result.mode).toBe('fallback')
    expect(result.truncated).toBe(true)
    expect(result.fallbackBefore[0]).toBe(`${'a'.repeat(200)}…`)
    expect(result.fallbackBefore[1]).toBe(`${'字'.repeat(200)}…`)
    expect(result.fallbackAfter).toEqual(['ok'])
  })

  it('未超限时单行不会被截断', () => {
    const line = '长'.repeat(300)
    const result = computeLineDiff(line, line)
    expect(result.mode).toBe('lcs')
    expect(result.truncated).toBe(false)
    expect(result.entries[0]?.content).toBe(line)
  })
})
