import { describe, expect, it } from 'vitest'

import {
  computeMinimalDiff,
  continueListOnEnter,
  indentSelection,
  insertLink,
  isInsideFencedCode,
  toggleBold,
  toggleHeading,
  toggleInlineCode,
  toggleItalic,
} from '@/utils/markdownEditing'

describe('行内格式命令（toggleBold / toggleItalic / toggleInlineCode）', () => {
  it('加粗：包裹选区并保持选中，再次触发移除标记', () => {
    const wrapped = toggleBold('hello world', 6, 11)
    expect(wrapped).toEqual({ content: 'hello **world**', selectionStart: 8, selectionEnd: 13 })

    const restored = toggleBold('hello **world**', 8, 13)
    expect(restored).toEqual({ content: 'hello world', selectionStart: 6, selectionEnd: 11 })
  })

  it('加粗：选区正好包含标记或紧邻两侧标记时移除', () => {
    expect(toggleBold('**bold**', 0, 8)).toEqual({
      content: 'bold',
      selectionStart: 0,
      selectionEnd: 4,
    })
    expect(toggleBold('**bold**', 2, 6)).toEqual({
      content: 'bold',
      selectionStart: 0,
      selectionEnd: 4,
    })
  })

  it('加粗：空选区插入占位并把光标放在中间，再触发移除', () => {
    const inserted = toggleBold('ab', 1, 1)
    expect(inserted).toEqual({ content: 'a****b', selectionStart: 3, selectionEnd: 3 })
    expect(toggleBold('a****b', 3, 3)).toEqual({
      content: 'ab',
      selectionStart: 1,
      selectionEnd: 1,
    })
  })

  it('中文与 emoji：按 UTF-16 偏移定位选区', () => {
    const source = '你好😀世界'
    const wrapped = toggleBold(source, 2, 5)
    expect(wrapped).toEqual({ content: '你好**😀世**界', selectionStart: 4, selectionEnd: 7 })
    expect(wrapped!.selectionEnd - wrapped!.selectionStart).toBe(3)

    const restored = toggleBold('你好**😀世**界', 4, 7)
    expect(restored).toEqual({ content: source, selectionStart: 2, selectionEnd: 5 })
  })

  it('加粗：多行选区整段包裹并保持跨行选中', () => {
    const wrapped = toggleBold('one\ntwo', 0, 7)
    expect(wrapped).toEqual({ content: '**one\ntwo**', selectionStart: 2, selectionEnd: 9 })
    expect(toggleBold('**one\ntwo**', 2, 9)).toEqual({
      content: 'one\ntwo',
      selectionStart: 0,
      selectionEnd: 7,
    })
  })

  it('斜体：包裹与取消，空选区插入占位', () => {
    const wrapped = toggleItalic('hello', 0, 5)
    expect(wrapped).toEqual({ content: '*hello*', selectionStart: 1, selectionEnd: 6 })
    expect(toggleItalic('*hello*', 1, 6)).toEqual({
      content: 'hello',
      selectionStart: 0,
      selectionEnd: 5,
    })

    expect(toggleItalic('ab', 1, 1)).toEqual({ content: 'a**b', selectionStart: 2, selectionEnd: 2 })
    expect(toggleItalic('a**b', 2, 2)).toEqual({ content: 'ab', selectionStart: 1, selectionEnd: 1 })
    expect(toggleItalic('*hi*', 0, 4)).toEqual({ content: 'hi', selectionStart: 0, selectionEnd: 2 })
  })

  it('斜体与加粗共用星号：不把加粗标记误判为斜体', () => {
    const italicInBold = toggleItalic('**bold**', 2, 6)
    expect(italicInBold).toEqual({ content: '***bold***', selectionStart: 3, selectionEnd: 7 })
    expect(toggleItalic('***bold***', 3, 7)).toEqual({
      content: '**bold**',
      selectionStart: 2,
      selectionEnd: 6,
    })

    const fullBoldSelected = toggleItalic('**bold**', 0, 8)
    expect(fullBoldSelected).toEqual({ content: '***bold***', selectionStart: 1, selectionEnd: 9 })
    expect(toggleItalic('***bold***', 1, 9)).toEqual({
      content: '**bold**',
      selectionStart: 0,
      selectionEnd: 8,
    })

    // 三连星内部的文字：取消斜体只去掉一颗星，加粗保留
    const unwrapItalic = toggleItalic('***bold***', 3, 7)
    expect(unwrapItalic).toEqual({ content: '**bold**', selectionStart: 2, selectionEnd: 6 })
  })

  it('加粗与斜体混用：在斜体上叠加加粗并可还原', () => {
    const boldOnItalic = toggleBold('*bold*', 1, 5)
    expect(boldOnItalic).toEqual({ content: '***bold***', selectionStart: 3, selectionEnd: 7 })
    expect(toggleBold('***bold***', 3, 7)).toEqual({
      content: '*bold*',
      selectionStart: 1,
      selectionEnd: 5,
    })
  })

  it('行内代码：包裹、取消；选区含换行时不处理', () => {
    const wrapped = toggleInlineCode('const x = 1', 6, 7)
    expect(wrapped).toEqual({ content: 'const `x` = 1', selectionStart: 7, selectionEnd: 8 })
    expect(toggleInlineCode('const `x` = 1', 7, 8)).toEqual({
      content: 'const x = 1',
      selectionStart: 6,
      selectionEnd: 7,
    })

    expect(toggleInlineCode('', 0, 0)).toEqual({
      content: '``',
      selectionStart: 1,
      selectionEnd: 1,
    })
    expect(toggleInlineCode('``', 1, 1)).toEqual({
      content: '',
      selectionStart: 0,
      selectionEnd: 0,
    })
    expect(toggleInlineCode('`x`', 0, 3)).toEqual({ content: 'x', selectionStart: 0, selectionEnd: 1 })

    expect(toggleInlineCode('a\nb', 0, 3)).toBeNull()
    expect(toggleInlineCode('a\nb', 0, 1)).toEqual({
      content: '`a`\nb',
      selectionStart: 1,
      selectionEnd: 2,
    })
  })

  it('围栏代码块内不生效，代码块之后恢复正常', () => {
    const fenced = '```\nhello\n```'
    expect(toggleBold(fenced, 5, 8)).toBeNull()
    expect(toggleBold(fenced, 5, 5)).toBeNull()
    expect(toggleItalic(fenced, 5, 8)).toBeNull()
    expect(toggleInlineCode(fenced, 5, 8)).toBeNull()

    const withTail = '```\na\n```\nhello'
    const tailStart = withTail.indexOf('hello')
    expect(toggleBold(withTail, tailStart, withTail.length)).toEqual({
      content: '```\na\n```\n**hello**',
      selectionStart: tailStart + 2,
      selectionEnd: tailStart + 7,
    })
  })

  it('非法范围返回 null', () => {
    expect(toggleBold('abc', -1, 1)).toBeNull()
    expect(toggleBold('abc', 2, 1)).toBeNull()
    expect(toggleBold('abc', 0, 4)).toBeNull()
    expect(toggleItalic('abc', 1.5 as number, 2)).toBeNull()
  })
})

describe('insertLink', () => {
  it('无选区生成 []()，光标位于方括号内', () => {
    const result = insertLink('see ', 4, 4)
    expect(result).toEqual({ content: 'see []()', selectionStart: 5, selectionEnd: 5 })
  })

  it('有选区生成 [选区]()，光标位于圆括号内', () => {
    const result = insertLink('see text here', 4, 8)
    expect(result).toEqual({ content: 'see [text]() here', selectionStart: 11, selectionEnd: 11 })
    expect(result!.content[10]).toBe('(')
    expect(result!.content[11]).toBe(')')
  })

  it('围栏代码块内与非法范围返回 null', () => {
    expect(insertLink('```\nx\n```', 4, 5)).toBeNull()
    expect(insertLink('abc', 3, 1)).toBeNull()
  })
})

describe('toggleHeading', () => {
  it('当前行添加前缀并保持光标相对位置', () => {
    expect(toggleHeading('hello', 2, 2, 2)).toEqual({
      content: '## hello',
      selectionStart: 5,
      selectionEnd: 5,
    })
  })

  it('空行也加前缀，光标落在前缀之后', () => {
    expect(toggleHeading('', 0, 0, 3)).toEqual({
      content: '### ',
      selectionStart: 4,
      selectionEnd: 4,
    })
    const source = 'a\n\nb'
    expect(toggleHeading(source, 2, 2, 3)).toEqual({
      content: 'a\n### \nb',
      selectionStart: 6,
      selectionEnd: 6,
    })
  })

  it('同级标题取消前缀，不同级别替换前缀', () => {
    expect(toggleHeading('## title', 5, 5, 2)).toEqual({
      content: 'title',
      selectionStart: 2,
      selectionEnd: 2,
    })
    expect(toggleHeading('### title', 9, 9, 1)).toEqual({
      content: '# title',
      selectionStart: 7,
      selectionEnd: 7,
    })
    expect(toggleHeading('##', 0, 0, 2)).toEqual({ content: '', selectionStart: 0, selectionEnd: 0 })
  })

  it('多行选区跳过空行并归一化各行级别，选区继续覆盖这些行', () => {
    const source = '# A\n\nplain\n### C'
    const result = toggleHeading(source, 0, source.length, 2)
    expect(result).toEqual({
      content: '## A\n\n## plain\n## C',
      selectionStart: 0,
      selectionEnd: 19,
    })
  })

  it('选区结束在下一行行首时不改动下一行', () => {
    const result = toggleHeading('aa\nbb', 0, 3, 2)
    expect(result).toEqual({
      content: '## aa\nbb',
      selectionStart: 3,
      selectionEnd: 6,
    })
  })

  it('选区中的空行跳过（非空选区）', () => {
    const result = toggleHeading('a\n\nb', 0, 4, 2)
    expect(result).toEqual({
      content: '## a\n\n## b',
      selectionStart: 3,
      selectionEnd: 10,
    })
  })

  it('区分标题前缀：7 个 # 与无空格的 # 不算标题前缀', () => {
    expect(toggleHeading('####### x', 0, 0, 1)).toEqual({
      content: '# ####### x',
      selectionStart: 2,
      selectionEnd: 2,
    })
    const tag = toggleHeading('#tag', 0, 4, 1)
    expect(tag).toEqual({ content: '# #tag', selectionStart: 2, selectionEnd: 6 })
  })

  it('围栏代码块内的行被跳过，整段都在代码块内时返回 null', () => {
    const fenced = '```\n# not heading\n```'
    expect(toggleHeading(fenced, 0, fenced.length, 1)).toBeNull()

    const mixed = '# top\n```\n# inside\n```'
    const result = toggleHeading(mixed, 0, mixed.length, 2)
    expect(result).toEqual({
      content: '## top\n```\n# inside\n```',
      selectionStart: 0,
      selectionEnd: mixed.length + 1,
    })
  })

  it('非法级别与非法范围返回 null', () => {
    expect(toggleHeading('a', 0, 0, 0)).toBeNull()
    expect(toggleHeading('a', 0, 0, 7)).toBeNull()
    expect(toggleHeading('a', 0, 0, 1.5)).toBeNull()
    expect(toggleHeading('a', 2, 2, 1)).toBeNull()
  })
})

describe('continueListOnEnter', () => {
  it('无序列表沿用前缀与缩进', () => {
    expect(continueListOnEnter('- item', 6, 6)).toEqual({
      content: '- item\n- ',
      selectionStart: 9,
      selectionEnd: 9,
    })
    expect(continueListOnEnter('* item', 6, 6)).toEqual({
      content: '* item\n* ',
      selectionStart: 9,
      selectionEnd: 9,
    })
    expect(continueListOnEnter('+ item', 6, 6)).toEqual({
      content: '+ item\n+ ',
      selectionStart: 9,
      selectionEnd: 9,
    })
    expect(continueListOnEnter('  - child', 9, 9)).toEqual({
      content: '  - child\n  - ',
      selectionStart: 14,
      selectionEnd: 14,
    })
  })

  it('任务列表续行输出未勾选标记并保留缩进', () => {
    expect(continueListOnEnter('- [ ] todo', 10, 10)).toEqual({
      content: '- [ ] todo\n- [ ] ',
      selectionStart: 17,
      selectionEnd: 17,
    })
    expect(continueListOnEnter('- [x] done', 10, 10)).toEqual({
      content: '- [x] done\n- [ ] ',
      selectionStart: 17,
      selectionEnd: 17,
    })
    expect(continueListOnEnter('  * [X] sub', 11, 11)).toEqual({
      content: '  * [X] sub\n  - [ ] ',
      selectionStart: 20,
      selectionEnd: 20,
    })
  })

  it('有序列表数字递增并保持分隔符与缩进', () => {
    expect(continueListOnEnter('1. first', 8, 8)).toEqual({
      content: '1. first\n2. ',
      selectionStart: 12,
      selectionEnd: 12,
    })
    expect(continueListOnEnter('9) nine', 7, 7)).toEqual({
      content: '9) nine\n10) ',
      selectionStart: 12,
      selectionEnd: 12,
    })
    expect(continueListOnEnter('  1) item', 9, 9)).toEqual({
      content: '  1) item\n  2) ',
      selectionStart: 15,
      selectionEnd: 15,
    })
  })

  it('光标在行中时在光标处换行并生成下一项前缀', () => {
    expect(continueListOnEnter('- abcd', 4, 4)).toEqual({
      content: '- ab\n- cd',
      selectionStart: 7,
      selectionEnd: 7,
    })
  })

  it('空列表项按 Enter 退出列表：删除前缀并把光标放到行首', () => {
    expect(continueListOnEnter('- ', 2, 2)).toEqual({
      content: '',
      selectionStart: 0,
      selectionEnd: 0,
    })
    expect(continueListOnEnter('a\n- ', 4, 4)).toEqual({
      content: 'a\n',
      selectionStart: 2,
      selectionEnd: 2,
    })
    expect(continueListOnEnter('  - ', 4, 4)).toEqual({
      content: '',
      selectionStart: 0,
      selectionEnd: 0,
    })
    expect(continueListOnEnter('- [ ] ', 6, 6)).toEqual({
      content: '',
      selectionStart: 0,
      selectionEnd: 0,
    })
    expect(continueListOnEnter('- [x] ', 6, 6)).toEqual({
      content: '',
      selectionStart: 0,
      selectionEnd: 0,
    })
    expect(continueListOnEnter('1. ', 3, 3)).toEqual({
      content: '',
      selectionStart: 0,
      selectionEnd: 0,
    })
  })

  it('非列表行、非空选区返回 null', () => {
    expect(continueListOnEnter('plain', 5, 5)).toBeNull()
    expect(continueListOnEnter('-no space', 9, 9)).toBeNull()
    expect(continueListOnEnter('*italic*', 8, 8)).toBeNull()
    expect(continueListOnEnter('1.no space', 10, 10)).toBeNull()
    expect(continueListOnEnter('- item', 0, 3)).toBeNull()
  })

  it('围栏代码块内不续行，代码块之后恢复正常', () => {
    const fenced = '```\n- item\n```'
    expect(continueListOnEnter(fenced, 10, 10)).toBeNull()

    const withTail = '```\n- item\n```\n- after'
    const result = continueListOnEnter(withTail, withTail.length, withTail.length)
    expect(result).toEqual({
      content: '```\n- item\n```\n- after\n- ',
      selectionStart: 25,
      selectionEnd: 25,
    })
  })
})

describe('indentSelection', () => {
  it('缩进：空选区在光标处插入 2 个空格', () => {
    expect(indentSelection('abc', 1, 1, false)).toEqual({
      content: 'a  bc',
      selectionStart: 3,
      selectionEnd: 3,
    })
  })

  it('缩进：单行选区用 2 个空格替换选区文字', () => {
    expect(indentSelection('abcdef', 1, 4, false)).toEqual({
      content: 'a  ef',
      selectionStart: 3,
      selectionEnd: 3,
    })
  })

  it('缩进：跨行选区为每个非空行行首加 2 个空格并保持选区', () => {
    expect(indentSelection('one\ntwo', 0, 7, false)).toEqual({
      content: '  one\n  two',
      selectionStart: 2,
      selectionEnd: 11,
    })

    // 中间的空行跳过，不增加空格
    expect(indentSelection('a\n\nb', 0, 4, false)).toEqual({
      content: '  a\n\n  b',
      selectionStart: 2,
      selectionEnd: 8,
    })
  })

  it('反缩进：移除最多 2 个空格或 1 个制表符，无缩进返回 null', () => {
    expect(indentSelection('  abc', 4, 4, true)).toEqual({
      content: 'abc',
      selectionStart: 2,
      selectionEnd: 2,
    })
    expect(indentSelection(' abc', 4, 4, true)).toEqual({
      content: 'abc',
      selectionStart: 3,
      selectionEnd: 3,
    })
    expect(indentSelection('\tabc', 4, 4, true)).toEqual({
      content: 'abc',
      selectionStart: 3,
      selectionEnd: 3,
    })
    // 光标落在被移除的空格内部时对齐到新行首
    expect(indentSelection('  abc', 1, 1, true)).toEqual({
      content: 'abc',
      selectionStart: 0,
      selectionEnd: 0,
    })
    expect(indentSelection('abc', 3, 3, true)).toBeNull()
  })

  it('反缩进：多行选区逐行处理并映射选区', () => {
    expect(indentSelection('  a\n  b\n    c', 0, 13, true)).toEqual({
      content: 'a\nb\n  c',
      selectionStart: 0,
      selectionEnd: 7,
    })
    expect(indentSelection('  a\nb\n   c', 0, 10, true)).toEqual({
      content: 'a\nb\n c',
      selectionStart: 0,
      selectionEnd: 6,
    })
    expect(indentSelection('a\nb', 0, 3, true)).toBeNull()
  })

  it('非法范围返回 null', () => {
    expect(indentSelection('abc', -1, 0, false)).toBeNull()
    expect(indentSelection('abc', 2, 1, true)).toBeNull()
  })
})

describe('computeMinimalDiff', () => {
  function applyDiff(before: string, diff: { start: number; end: number; inserted: string }): string {
    return before.slice(0, diff.start) + diff.inserted + before.slice(diff.end)
  }

  it('插入、删除、包裹与相同文本给出最小区间且应用后一致', () => {
    const insert = computeMinimalDiff('abc', 'a  bc')
    expect(insert).toEqual({ start: 1, end: 1, inserted: '  ' })
    expect(applyDiff('abc', insert)).toBe('a  bc')

    const remove = computeMinimalDiff('a  b', 'ab')
    expect(remove).toEqual({ start: 1, end: 3, inserted: '' })
    expect(applyDiff('a  b', remove)).toBe('ab')

    const wrap = computeMinimalDiff('hello world', 'hello **world**')
    expect(wrap).toEqual({ start: 6, end: 11, inserted: '**world**' })
    expect(applyDiff('hello world', wrap)).toBe('hello **world**')

    const unwrap = computeMinimalDiff('**bold**', 'bold')
    expect(unwrap).toEqual({ start: 0, end: 8, inserted: 'bold' })
    expect(applyDiff('**bold**', unwrap)).toBe('bold')

    const same = computeMinimalDiff('abc', 'abc')
    expect(applyDiff('abc', same)).toBe('abc')
  })

  it('emoji 边界不拆开 UTF-16 代理项对', () => {
    const replaceEmoji = computeMinimalDiff('a😀b', 'a😁b')
    expect(replaceEmoji).toEqual({ start: 1, end: 3, inserted: '😁' })
    expect(applyDiff('a😀b', replaceEmoji)).toBe('a😁b')

    // 低代理项相同、高代理项不同的边界也不能把区间切在低代理项前
    const before = '😀'
    const after = `\uD83E${before[1]}`
    const pairDiff = computeMinimalDiff(before, after)
    expect(pairDiff).toEqual({ start: 0, end: 2, inserted: after })
    expect(applyDiff(before, pairDiff)).toBe(after)
  })
})

describe('isInsideFencedCode', () => {
  it('反引号围栏：开闭围栏行与内容行都在代码块内，之后恢复', () => {
    const source = '```ts\nconst a = 1\n## not heading\n```\nafter'
    expect(isInsideFencedCode(source, 0)).toBe(true)
    expect(isInsideFencedCode(source, source.indexOf('const'))).toBe(true)
    expect(isInsideFencedCode(source, source.indexOf('## not heading'))).toBe(true)
    expect(isInsideFencedCode(source, source.lastIndexOf('```'))).toBe(true)
    expect(isInsideFencedCode(source, source.indexOf('after'))).toBe(false)
    expect(isInsideFencedCode(source, source.length)).toBe(false)
  })

  it('波浪线围栏与未闭合围栏（延伸到文末）', () => {
    const tilde = '~~~\ncode\n~~~\nout'
    expect(isInsideFencedCode(tilde, tilde.indexOf('code'))).toBe(true)
    expect(isInsideFencedCode(tilde, tilde.indexOf('out'))).toBe(false)

    const unclosed = '```\ncode\ntext'
    expect(isInsideFencedCode(unclosed, unclosed.indexOf('text'))).toBe(true)
  })

  it('更长围栏不能被更短的围栏关闭；反引号 info 含反引号不算围栏', () => {
    const longer = '````\n```\ncode\n````\nafter'
    expect(isInsideFencedCode(longer, longer.indexOf('code'))).toBe(true)
    expect(isInsideFencedCode(longer, longer.indexOf('after'))).toBe(false)

    const inlineLike = '```not`fence\n# heading'
    expect(isInsideFencedCode(inlineLike, inlineLike.indexOf('# heading'))).toBe(false)
  })

  it('允许最多 3 个前导空格，4 个空格不算围栏', () => {
    const indented = '   ```\ncode\n   ```\nout'
    expect(isInsideFencedCode(indented, indented.indexOf('code'))).toBe(true)
    expect(isInsideFencedCode(indented, indented.indexOf('out'))).toBe(false)

    const indentedCode = '    ```\ncode'
    expect(isInsideFencedCode(indentedCode, indentedCode.indexOf('code'))).toBe(false)
  })
})
