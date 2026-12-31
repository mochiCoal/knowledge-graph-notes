import { expect, it, vi } from 'vitest'
import { pageLayout, pdfLayout } from '../pdfLayout'
it('combines fragments, orders two columns and sends no text', () => {
  const item = (x: number, y: number, height = 10) => ({
    str: 'private text',
    transform: [0, 0, 0, 0, x, y],
    height,
    hasEOL: true,
  })
  expect(
    pageLayout(
      2,
      [
        { ...item(10, 80, 18), hasEOL: false },
        item(45, 80),
        item(320, 80),
        item(10, 50),
        item(320, 50),
      ],
      600,
    ),
  ).toEqual([
    { page: 2, line: 0, rank: 0, strong: true },
    { page: 2, line: 2, rank: 1, strong: false },
    { page: 2, line: 1, rank: 2, strong: false },
  ])
  expect(pageLayout(1, [{ str: '1 Chapter' }], 600)).toEqual([])
})
it('cancels without retaining the page or requesting the next', async () => {
  const controller = new AbortController()
  const cleanup = vi.fn(),
    getPage = vi.fn(async () => ({
      cleanup,
      getTextContent() {
        controller.abort()
        return { items: [] }
      },
    }))
  await expect(
    pdfLayout({ numPages: 4, getPage } as never, controller.signal, vi.fn()),
  ).rejects.toThrow()
  expect(cleanup).toHaveBeenCalledOnce()
  expect(getPage).toHaveBeenCalledOnce()
})
