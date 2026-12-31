import { it, expect } from 'vitest'
import { runFormatCommand as run, shortcut } from '../editorCommands'
import { continueListOnEnter, type StructureKind } from '../markdownEditing'

function format(kind: StructureKind, text: string, end = text.length) {
  return run(text,0,end,{kind})?.content
}

it.each(['1','2','3','4','5','6','B','i','e','l'])('快捷键 %s 使用同一 UTF16 命令', key => {
  const command = shortcut(key)!
  const source = '中文🔍'
  expect(run(source,0,source.length,command)?.content).toContain(source)
  expect(run(source,0,0,command)).not.toBeNull()
  expect(run(source,-1,0,command)).toBeNull()
})
it('空行、混合引用与半开 CRLF 行边界', () => {
  expect(format('quote','> a\r\nb\n末行',7)).toBe('> a\r\n> b\n末行')
  expect(format('quote','> > 甲\n> 乙')).toBe('> 甲\n乙')
  expect(format('quote','')).toBe('> ')
  expect(format('task','')).toBe('- [ ] ')
  expect(format('ordered','\n  \n')).toBeUndefined()
})
it('逐层编号、清空前缀、任务状态和续行', () => {
  expect(format('ordered','- 甲\n  - a\n  - b\n乙\n\n丙')).toBe('1. 甲\n  1. a\n  2. b\n2. 乙\n\n1. 丙')
  expect(format('task','- [x] 甲\n2. 乙')).toBe('- [x] 甲\n- [ ] 乙')
  expect(format('task','- [x] 甲\n- [ ] 乙')).toBe('甲\n乙')
  expect(format('bullet','  1. 甲\n  - [ ] b')).toBe('  - 甲\n  - b')
  expect(format('ordered','1. a\n2. b')).toBe('a\nb')
  expect(continueListOnEnter('- [x] 甲',7,7)?.content).toBe('- [x] 甲\n- [ ] ')
})
it('工具栏缩进保留单行选文，围栏内或横跨围栏整次拒绝', () => {
  expect(run('中🔍文',1,3,{kind:'indent'})).toEqual({content:'  中🔍文',selectionStart:3,selectionEnd:5})
  expect(format('outdent','  中🔍文')).toBe('中🔍文')
  for (const kind of ['task','indent','quote','codeBlock','table'] as const) {
    expect(format(kind,'甲\n~~~\n代码\n~~~\n乙')).toBeUndefined()
    expect(format(kind,'甲',4)).toBeUndefined()
  }
})
it('代码块选中完整行，延长围栏，表格保留原文并选中列名', () => {
  expect(format('codeBlock','甲```乙\r\n丙')).toBe('````\r\n甲```乙\r\n丙\r\n````')
  expect(run('',0,0,{kind:'codeBlock'})).toEqual({content:'```\n\n```',selectionStart:4,selectionEnd:4})
  const result = run('甲\n乙',0,2,{kind:'table'})!
  expect(result.content).toBe('甲\n\n| 列一 | 列二 |\n| --- | --- |\n|     |     |\n\n乙')
  expect(result.content.slice(result.selectionStart,result.selectionEnd)).toBe('列一')
})
