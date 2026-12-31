import { describe, expect, it } from 'vitest'
import { findMatches, replaceAllMatches } from '@/utils/findReplace'

describe('findReplace', () => {
  it('默认不区分大小写并按顺序返回不重叠匹配', () => {
    expect(findMatches('Foo foo FOO foobar', 'foo', false)).toEqual([
      { start: 0, end: 3 },
      { start: 4, end: 7 },
      { start: 8, end: 11 },
      { start: 12, end: 15 },
    ])
    expect(findMatches('Foo foo FOO', 'foo', true)).toEqual([
      { start: 4, end: 7 },
    ])
  })

  it('重叠候选只取不重叠匹配（如 aa 在 aaa 中）', () => {
    expect(findMatches('aaaa', 'aa', false)).toEqual([
      { start: 0, end: 2 },
      { start: 2, end: 4 },
    ])
    expect(findMatches('aaa', 'aa', false)).toEqual([{ start: 0, end: 2 }])
  })

  it('支持中文、emoji 与跨行纯文本匹配（UTF-16 偏移）', () => {
    const source = '你好😀\n世界😀\n你好'
    expect(findMatches(source, '你好', false)).toEqual([
      { start: 0, end: 2 },
      { start: 10, end: 12 },
    ])
    expect(findMatches(source, '😀\n世界', false)).toEqual([
      { start: 2, end: 7 },
    ])
    expect(findMatches(source, '😀', false)).toEqual([
      { start: 2, end: 4 },
      { start: 7, end: 9 },
    ])
  })

  it('空查询不匹配，替换返回原文且 count 为 0', () => {
    expect(findMatches('abc abc', '', false)).toEqual([])
    expect(replaceAllMatches('abc abc', '', 'x', false)).toEqual({
      content: 'abc abc',
      count: 0,
    })
    expect(replaceAllMatches('abc', 'missing', 'x', false)).toEqual({
      content: 'abc',
      count: 0,
    })
  })

  it('全部替换按字面字符串替换，不解释 $ 模式且大小写规则一致', () => {
    expect(replaceAllMatches('aA aa', 'aa', '$&', false)).toEqual({
      content: '$& $&',
      count: 2,
    })
    expect(replaceAllMatches('aA aa', 'aa', '$&', true)).toEqual({
      content: 'aA $&',
      count: 1,
    })
    expect(replaceAllMatches('猫和猫😀猫', '猫', '狗', false)).toEqual({
      content: '狗和狗😀狗',
      count: 3,
    })
  })
})
