import { nextTick, ref, shallowRef, type Ref } from 'vue'
import type { PDFDocumentProxy } from 'pdfjs-dist'
import type { EventBus, PDFViewer } from 'pdfjs-dist/legacy/web/pdf_viewer.mjs'
import { clampZoom, MAX_ZOOM, MIN_ZOOM } from '@/utils/materialReading'
import { initialPdfMode, pdfChapters, type PdfChapter, type PdfScaleMode } from '@/utils/pdfReading'

interface FindCount {
  matchesCount: { current: number; total: number }
}

export function usePdfReader(page: Ref<number>, zoom: Ref<number>, save: () => void) {
  const container = ref<HTMLDivElement>()
  const chapters = shallowRef<PdfChapter[]>([])
  const outlineLoading = ref(true)
  const mode = ref<PdfScaleMode>('page-width')
  const searchOpen = ref(false)
  const searchInput = ref<HTMLInputElement>()
  const query = ref('')
  const status = ref('')
  const renderError = ref('')
  const visibleText = ref<string>()
  let viewer: PDFViewer | undefined
  let bus: EventBus | undefined
  let modeKey = ''
  let fitting = false

  function fit(view: PDFViewer, preset: 'page-width' | 'page-fit') {
    const current = view.currentPageNumber
    // PDF.js can anchor a resized short page to the visible tail of the previous page.
    // Ignore the intermediate page changes so they don't clear the current OCR text.
    fitting = true
    try {
      view.currentScaleValue = preset
      if (preset === 'page-fit' || view.currentPageNumber !== current
        || view.getPageView(current - 1)?.height <= view.container.clientHeight) {
        view.currentPageNumber = current
      }
    } finally {
      fitting = false
    }
  }

  function go(value: number) {
    if (!viewer) return
    const target = Math.trunc(value)
    if (target > 0 && target <= viewer.pagesCount) viewer.currentPageNumber = target
  }

  function scale(value: string | number, origin?: number[]) {
    if (!viewer) return
    if (value === 'page-width' || value === 'page-fit') {
      mode.value = value
      fit(viewer, value)
    } else {
      const requested = Number(value)
      if (requested < MIN_ZOOM && zoom.value <= MIN_ZOOM) return
      if (requested > MAX_ZOOM && zoom.value >= MAX_ZOOM) return
      const next = clampZoom(requested)
      mode.value = 'custom'
      const { clientWidth, clientHeight } = viewer.container
      viewer.updateScale({
        scaleFactor: next / viewer.currentScale,
        origin: origin ?? [clientWidth / 2, clientHeight / 2],
        drawingDelay: origin ? 140 : -1,
      })
    }
    try {
      if (modeKey) localStorage.setItem(modeKey, mode.value)
    } catch { /* The numeric zoom is still saved with the reading progress. */ }
    save()
  }

  function rotate() {
    if (!viewer) return
    const current = viewer.currentPageNumber
    viewer.pagesRotation += 90
    viewer.currentPageNumber = current
  }

  function find(again = false, previous = false) {
    const text = query.value.trim()
    status.value = text ? '查找中…' : ''
    if (!text) {
      bus?.dispatch('findbarclose', {})
      return
    }
    bus?.dispatch('find', {
      type: again ? 'again' : '',
      query: text,
      highlightAll: true,
      caseSensitive: false,
      entireWord: false,
      findPrevious: previous,
      matchDiacritics: false,
    })
  }

  function openSearch(text?: string) {
    searchOpen.value = true
    if (text !== undefined) query.value = text
    void nextTick(() => {
      searchInput.value?.focus()
      searchInput.value?.select()
    })
    if (query.value) find()
  }

  function closeSearch() {
    searchOpen.value = false
    bus?.dispatch('findbarclose', {})
    container.value?.focus({ preventScroll: true })
  }

  function keydown(event: KeyboardEvent) {
    if (!viewer || event.isComposing || event.defaultPrevented || event.altKey) return
    const target = event.target as HTMLElement
    if (event.key === 'Escape' && searchOpen.value) {
      event.preventDefault()
      closeSearch()
      return
    }
    if (target !== searchInput.value && target.closest('input,textarea,select,[contenteditable=true],.split-note')) return
    if (event.ctrlKey || event.metaKey) {
      switch (event.key.toLowerCase()) {
        case 'f': openSearch(); break
        case '+':
        case '=': scale(zoom.value + 0.1); break
        case '-': scale(zoom.value - 0.1); break
        case '0': scale('page-width'); break
        default: return
      }
    } else if (target !== searchInput.value && !event.shiftKey) {
      switch (event.key) {
        case 'ArrowLeft':
        case 'PageUp': go(page.value - 1); break
        case 'ArrowRight':
        case 'PageDown': go(page.value + 1); break
        case 'Home': go(1); break
        case 'End': go(viewer.pagesCount); break
        default: return
      }
    } else return
    event.preventDefault()
  }

  async function attach(pdf: PDFDocumentProxy, id: string, savedZoom: number | undefined, signal: AbortSignal) {
    // The viewer module reads the PDF.js runtime installed by preview() at import time.
    const [{ EventBus, PDFLinkService, PDFFindController, PDFViewer, FindState }, { AnnotationMode, AnnotationEditorType }, { mountPdfStyles }] =
      await Promise.all([
        import('pdfjs-dist/legacy/web/pdf_viewer.mjs'),
        import('pdfjs-dist/legacy/build/pdf.mjs'),
        import('./pdfViewerStyles'),
        nextTick(),
      ])
    signal.throwIfAborted()
    const host = container.value!
    const eventBus = new EventBus()
    const linkService = new PDFLinkService({ eventBus, ignoreDestinationZoom: true })
    linkService.externalLinkEnabled = false
    const findController = new PDFFindController({ linkService, eventBus })
    const options = {
      container: host,
      eventBus, linkService, findController,
      abortSignal: signal,
      annotationMode: AnnotationMode.ENABLE,
      annotationEditorMode: AnnotationEditorType.DISABLE,
      enableAutoLinking: false,
      maxCanvasPixels: 12_000_000,
      maxCanvasDim: 8192,
    }
    const syncHeight = mountPdfStyles(host, signal)
    const view = new PDFViewer(options)
    syncHeight(host.clientHeight)
    linkService.setViewer(view)
    linkService.setDocument(pdf)
    modeKey = id ? 'pdf-scale:' + id : ''
    let stored = null
    try {
      if (modeKey) stored = localStorage.getItem(modeKey)
    } catch { /* Storage can be disabled. */ }
    mode.value = initialPdfMode(stored, savedZoom)
    outlineLoading.value = true
    const initialPage = Math.min(page.value, pdf.numPages)
    let resizeFrame = 0
    const observer = new ResizeObserver(([entry]) => {
      syncHeight(Math.floor(entry.borderBoxSize[0].blockSize))
      // Reflowing the pages inside the observer can trigger another layout in the same cycle.
      cancelAnimationFrame(resizeFrame)
      resizeFrame = requestAnimationFrame(() => {
        if (!host.clientWidth || !host.clientHeight || !viewer) return
        if (mode.value !== 'custom') fit(view, mode.value)
        view.update()
      })
    })
    observer.observe(host)
    signal.addEventListener('abort', () => {
      cancelAnimationFrame(resizeFrame)
      observer.disconnect()
      view.setDocument(null)
      linkService.setDocument(null)
      viewer = bus = undefined
      query.value = status.value = renderError.value = ''
      visibleText.value = undefined
      searchOpen.value = false
      chapters.value = []
    }, { once: true })

    // The text layer becomes available before indexing has reached the last page of a book.
    function readVisibleText() {
      const layer: HTMLElement | undefined = view.getPageView(page.value - 1)?.textLayer?.div
      visibleText.value = layer?.isConnected ? layer.innerText.trim() : undefined
    }
    eventBus.on('textlayerrendered', ({ pageNumber }: { pageNumber: number }) => {
      if (pageNumber === page.value) readVisibleText()
    }, { signal })
    eventBus.on('pagechanging', ({ pageNumber }: { pageNumber: number }) => {
      if (!viewer || fitting) return
      page.value = pageNumber
      readVisibleText()
      renderError.value = ''
      save()
    }, { signal })
    eventBus.on('scalechanging', ({ scale }: { scale: number }) => {
      zoom.value = scale
    }, { signal })
    eventBus.on('pagerendered', ({ error, pageNumber }: { error?: unknown; pageNumber: number }) => {
      if (pageNumber === page.value) renderError.value = error ? '第 ' + pageNumber + ' 页渲染失败' : ''
    }, { signal })
    function updateCount({ matchesCount: { current, total } }: FindCount) {
      if (total && query.value.trim()) status.value = current + ' / ' + total
    }
    eventBus.on('updatefindmatchescount', updateCount, { signal })
    eventBus.on('updatefindcontrolstate', (event: FindCount & { state: number; rawQuery: string }) => {
      if (event.rawQuery !== query.value.trim()) return
      if (event.state === FindState.NOT_FOUND) status.value = '未找到'
      else if (event.state !== FindState.PENDING) updateCount(event)
    }, { signal })

    await new Promise<void>((resolve, reject) => {
      signal.addEventListener('abort', () => reject(signal.reason), { once: true })
      eventBus.on('pagesinit', resolve, { once: true, signal })
      view.setDocument(pdf)
      view.pagesPromise.catch(reject)
    })
    signal.throwIfAborted()
    if (mode.value === 'custom') view.currentScale = zoom.value
    else view.currentScaleValue = mode.value
    view.currentPageNumber = initialPage
    page.value = initialPage
    zoom.value = view.currentScale
    viewer = view
    bus = eventBus
    host.addEventListener('wheel', event => {
      if ((!event.ctrlKey && !event.metaKey) || !event.deltaY) return
      event.preventDefault()
      const bounds = host.getBoundingClientRect()
      scale(zoom.value + (event.deltaY < 0 ? 0.1 : -0.1), [event.clientX - bounds.left, event.clientY - bounds.top])
    }, { passive: false, signal })
    void pdfChapters(pdf, signal).then(list => {
      if (!signal.aborted) chapters.value = list
    }).catch(() => { /* Fall back to the page outline. */ }).finally(() => { if (!signal.aborted) outlineLoading.value = false })
  }

  return {
    container, page, zoom, chapters, outlineLoading, mode, renderError, visibleText, searchOpen, searchInput, query, status,
    attach, go, scale, rotate, find, openSearch, closeSearch, keydown,
  }
}
