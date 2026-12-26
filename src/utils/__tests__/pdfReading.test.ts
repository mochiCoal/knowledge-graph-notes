import { describe, expect, it } from 'vitest'
import type { PDFDocumentProxy } from 'pdfjs-dist'
import { chapterIndexAt, initialPdfMode, pdfChapters, pdfSelectionRange } from '@/utils/pdfReading'

type OutlineNode = Awaited<ReturnType<PDFDocumentProxy['getOutline']>>[number]

function entry(title: string, dest: OutlineNode['dest'], items: OutlineNode[] = []) {
  return { title, dest, items } as OutlineNode
}

describe('PDF 阅读', () => {
  it('解析内嵌目录、命名目标和页引用，忽略外部链接与无效目标', async () => {
    const chapters = await pdfChapters({
      numPages: 135,
      getOutline: async () => [
        entry('序言', [0]),
        entry('第一章', 'chapter1', [
          entry('损坏的引用', [{ num: 45, gen: 0 }]),
          entry('第一节', [{ num: 46, gen: 0 }]),
          entry('越界', [135]),
          entry('外部链接', null),
        ]),
        entry('附录', [134]),
      ],
      getDestination: async name => name === 'chapter1' ? [2] : null,
      getPageIndex: async ref => {
        if (ref.num === 45) throw Error('invalid reference')
        return 3
      },
    }, new AbortController().signal)
    expect(chapters).toEqual([
      { title: '序言', page: 1, depth: 0 },
      { title: '第一章', page: 3, depth: 0 },
      { title: '第一节', page: 4, depth: 1 },
      { title: '附录', page: 135, depth: 0 },
    ])
    expect(chapterIndexAt(chapters, 134)).toBe(2)
    expect(chapterIndexAt(chapters, 135)).toBe(3)
  })

  it('同页子章节优先，非顺序目录仍指向离当前页最近的起始页', () => {
    const chapters = [
      { page: 10, depth: 0, title: '第二章' },
      { page: 10, depth: 1, title: '第二章第一节' },
      { page: 4, depth: 0, title: '第一章' },
    ]
    expect(chapterIndexAt(chapters, 2)).toBe(-1)
    expect(chapterIndexAt(chapters, 11)).toBe(1)
  })

  it('切换资料时中断旧目录解析', async () => {
    const c = new AbortController()
    c.abort()
    await expect(pdfChapters({
      numPages: 5,
      getOutline: async () => [entry('第一章', [0])],
      getDestination: async () => null,
      getPageIndex: async () => 0,
    }, c.signal)).rejects.toMatchObject({ name: 'AbortError' })
  })

  it('跨页选文保留两端来源，单页选文只记录起始页', () => {
    expect(pdfSelectionRange(2, 5, 5)).toEqual({ locator: 'page:2', endLocator: 'page:5' })
    expect(pdfSelectionRange(4, 4, 5)).toEqual({ locator: 'page:4', endLocator: null })
    expect(pdfSelectionRange(0, 3, 5)).toBeNull()
    expect(pdfSelectionRange(4, 3, 5)).toBeNull()
    expect(pdfSelectionRange(4, 6, 5)).toBeNull()
    expect(pdfSelectionRange(NaN, 1, 5)).toBeNull()
  })

  it('兼容旧版默认适宽和手动缩放，并区分用户显式选择的 100%', () => {
    expect(initialPdfMode(null)).toBe('page-width')
    expect(initialPdfMode(null, 1)).toBe('page-width')
    expect(initialPdfMode(null, 1.25)).toBe('custom')
    expect(initialPdfMode('custom', 1)).toBe('custom')
    expect(initialPdfMode('page-fit', 0.5)).toBe('page-fit')
    expect(initialPdfMode('page-width', 1.5)).toBe('page-width')
    expect(initialPdfMode('invalid', 1.5)).toBe('custom')
  })
})
