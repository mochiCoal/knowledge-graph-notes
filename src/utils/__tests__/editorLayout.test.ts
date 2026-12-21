import { describe, expect, it } from 'vitest'
import { editorLayout, type EditorLayoutInput } from '../editorLayout'

const base: EditorLayoutInput = {
  width: 1920, navWidth: 216, railWidth: 60, metaWidth: 288, directoryWidth: 260,
  compact: false, expandNav: false, showMeta: true, showDirectory: true, mode: 'edit',
}

describe('编辑器可用宽度', () => {
  it.each([
    [1920, true, false, true],
    [1440, false, false, true],
    [1280, false, false, true],
    [1100, false, true, true],
    [960, false, true, false],
  ] as const)('宽度 %i 时按顺序临时收起面板', (width, meta, compact, directory) => {
    expect(editorLayout({ ...base, width })).toEqual({ meta, compact, directory })
  })

  it('分屏让出空间，回到编辑模式后恢复用户偏好', () => {
    const input = { ...base, width: 1440, showMeta: false }
    expect(editorLayout({ ...input, mode: 'split' })).toEqual({
      compact: true, directory: false, meta: false,
    })
    expect(editorLayout(input)).toEqual({ compact: false, directory: true, meta: false })
  })

  it('使用实际目录宽度和手动折叠的导航宽度', () => {
    expect(editorLayout({ ...base, width: 1400, compact: true }).meta).toBe(true)
    expect(editorLayout({ ...base, width: 1400, directoryWidth: 380, compact: true }).meta).toBe(false)
  })
})
