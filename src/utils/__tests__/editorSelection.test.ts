import { expect, it } from 'vitest'
import { menuPosition, validSelection, type EditorSelectionSnapshot } from '../editorSelection'

it('UTF16 方向、会话与版本、空白和截断范围校验', () => {
  const s: EditorSelectionSnapshot = { sessionKey:'S',revision:1,start:1,end:3,text:'🔍',direction:'backward',scrollTop:20,scrollLeft:1 }
  expect(validSelection(s,'一🔍','S',1)).toBe(true)
  expect(validSelection(s,'一🔍','S',2)).toBe(false)
  expect(validSelection(s,'一🔍','T',1)).toBe(false)
  expect(validSelection(s,'一','S',1)).toBe(false)
  expect(validSelection({...s,text:'  '},'一  ','S',1)).toBe(false)
})
it('选区上方、翻到下方、视口限位和键盘位置', () => {
  expect(menuPosition(300,200,100,40)).toEqual({left:6,top:6})
  expect(menuPosition(300,200,100,40,{ x:0,y:0 })).toEqual({left:0,top:14})
  expect(menuPosition(300,200,100,40,{ x:300,y:200 })).toEqual({left:196,top:148})
})
