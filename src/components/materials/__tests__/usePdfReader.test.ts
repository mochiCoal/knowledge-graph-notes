import { afterEach, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import type { PDFDocumentProxy } from 'pdfjs-dist'
import { usePdfReader } from '../usePdfReader'

const fixture = vi.hoisted(() => ({ height: 214, anchor: false, scroll: vi.fn() }))
vi.mock('../pdfViewerStyles', () => ({ mountPdfStyles: () => () => {} }))
vi.mock('pdfjs-dist/legacy/build/pdf.mjs', () => ({
  AnnotationMode: { ENABLE: 1 }, AnnotationEditorType: { DISABLE: 0 },
}))
vi.mock('pdfjs-dist/legacy/web/pdf_viewer.mjs', () => {
  class EventBus {
    events = new Map<string, (event: object) => void>()
    on(name: string, listener: (event: object) => void) { this.events.set(name, listener) }
    dispatch(name: string, event: object) { this.events.get(name)?.(event) }
  }
  class PDFViewer {
    pagesPromise = Promise.resolve()
    pagesCount = 2
    currentScale = 1
    page = 1
    get container() { return this.options.container }
    constructor(private options: { container: HTMLDivElement; eventBus: EventBus }) {}
    setDocument(pdf: unknown) { if (pdf) this.options.eventBus.dispatch('pagesinit', {}) }
    getPageView(index: number) { return { height: index === 1 ? fixture.height : 1356 } }
    get currentPageNumber() { return this.page }
    set currentPageNumber(n: number) {
      fixture.scroll(n)
      if (n === this.page) return
      this.page = n
      this.options.eventBus.dispatch('pagechanging', { pageNumber: n })
    }
    set currentScaleValue(_scale: string) {
      // The previous page's tail can be the first visible area while zooming.
      if (fixture.anchor) this.currentPageNumber = 1
    }
    update() {}
  }
  return {
    EventBus, PDFViewer, FindState: {}, PDFFindController: class {},
    PDFLinkService: class { setViewer() {} setDocument() {} },
  }
})

afterEach(() => { vi.unstubAllGlobals() })

it('扫描页适宽与侧栏重排时维持引用定位，不保存过渡页，长页保留滚动位置', async () => {
  let resize: () => void
  vi.stubGlobal('ResizeObserver', class {
    constructor(callback: (entries: unknown[]) => void) {
      resize = () => callback([{ borderBoxSize: [{ blockSize: 500 }] }])
    }
    observe() {}
    disconnect() {}
  })
  vi.stubGlobal('requestAnimationFrame', (fn: () => void) => { fn(); return 1 })
  vi.stubGlobal('cancelAnimationFrame', () => {})
  const page = ref(2)
  const save = vi.fn(() => page.value)
  const reader = usePdfReader(page, ref(1), save)
  reader.container.value = { clientHeight: 500, clientWidth: 760, addEventListener() {} } as unknown as HTMLDivElement
  const controller = new AbortController()
  const pdf = { numPages: 2, getOutline: async () => [] } as unknown as PDFDocumentProxy
  try {
    await reader.attach(pdf, '', undefined, controller.signal)
    fixture.scroll.mockClear()
    resize!()
    expect(fixture.scroll).toHaveBeenCalledWith(2)
    fixture.anchor = true
    reader.scale('page-width')
    expect(page.value).toBe(2)
    expect(save).toHaveReturnedTimes(1)
    expect(save).toHaveReturnedWith(2)
    resize!()
    expect(page.value).toBe(2)
    expect(save).toHaveBeenCalledTimes(1)
    fixture.anchor = false
    reader.go(1)
    expect(page.value).toBe(1)
    fixture.scroll.mockClear()
    resize!()
    expect(fixture.scroll).not.toHaveBeenCalled()
  } finally {
    controller.abort()
    fixture.anchor = false
  }
})
