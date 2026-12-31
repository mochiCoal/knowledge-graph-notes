<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  materials,
  message,
  type Material,
  type MaterialBookmark,
  type MaterialExcerpt,
  type MaterialReadingState,
  type MaterialSection,
} from '@/services/materials'
import { preview, safeMarkdown, type Preview, type Block } from '@/utils/materialPreview'
import {
  buildMaterialChapters,
  buildOutline,
  clampZoom,
  formatLocator,
  locatorLabel,
  materialRangeLabel,
  nearestElementByAttr,
  parseLocator,
  splitTextSections,
  stepZoom,
  writeMaterialIndex,
  validLocator,
  type MaterialChapter,
} from '@/utils/materialReading'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import MaterialNoteSplit from './MaterialNoteSplit.vue'
import MaterialWriteDialog from './MaterialWriteDialog.vue'
import MaterialStructureDialog from './MaterialStructureDialog.vue'
import { usePageOcr } from './usePageOcr'
import { usePdfReader } from './usePdfReader'
import { pdfSelectionRange } from '@/utils/pdfReading'
import PdfOutlinePanel from './PdfOutlinePanel.vue'
import PdfOutlineDialog from './PdfOutlineDialog.vue'
import { usePdfOutline } from './usePdfOutline'
import { useRouter } from 'vue-router'
import PdfThumbnails from './PdfThumbnails.vue'
import PdfToolbar from './PdfToolbar.vue'

interface SelectionInfo {
  locator: string
  endLocator: string | null
  quote: string
  chapter: string
}

const props = defineProps<{
  item: Material
  temporary?: boolean
  focusLocator?: string
  highlight?: string
}>()
const emit = defineEmits<{
  error: [reason: string]; ready: []; 'manage-links': []; sample: [sections: MaterialSection[]]; structured: []
  'index-changed': []
}>()

const THUMB_LIMIT = 120
const root = ref<HTMLElement>()
const scroller = ref<HTMLElement>()
const router = useRouter()
const indexing = ref(false)
const doc = shallowRef<Preview>()
const blocks = shallowRef<Block[]>([])
const sections = ref<MaterialSection[]>([])
const page = ref(1)
const structureOpen = ref(false)
const { text: ocrText, language, issue: ocrIssue, job: ocrJob, cancel: cancelOcr, start: recognizePage } =
  usePageOcr(() => !props.temporary && doc.value?.render && props.item.kind === 'pdf'
    ? { id: props.item.id, page: page.value, render: doc.value.render }
    : null)
async function startOcr() {
  if (await recognizePage()) {
    if (aiOutline.task && !aiOutline.draft) {
      void aiOutline.stop(false)
      aiOutline.problem = 'OCR 已更新，请重新分析'
    }
    emit('index-changed')
  }
}
const structureSections = computed(() => ocrText.value
  ? [...sections.value, { locator: 'page:' + page.value, title: '', content: ocrText.value }]
  : sections.value)
function structured(notice: string) {
  structureOpen.value = false
  actionNotice.value = notice
  emit('structured')
}
const zoom = ref(1)
const raw = ref(false)
const problem = ref('')
const busy = ref(true)
const pdfReader = usePdfReader(page, zoom, () => scheduleSave())
const { chapters: pdfChapters, renderError, visibleText } = pdfReader
const sideOpen = ref(true)
const sideTab = ref<'outline' | 'thumbs' | 'bookmarks' | 'excerpts'>('outline')
const sideError = ref('')
const indexHint = ref('')
const state = shallowRef<MaterialReadingState | null>(null)
const stateLoaded = ref(false)
const bookmarks = ref<MaterialBookmark[]>([])
const bookmarkTitle = ref('')
const excerpts = ref<MaterialExcerpt[]>([])
const excerptsLoading = ref(false)
const excerptsError = ref('')
const selection = ref<SelectionInfo | null>(null)
const actionError = ref('')
const actionNotice = ref('')
const chaptersOpen = ref(false)
const writeOpen = ref(false)
const writeMode = ref<'excerpt' | 'note' | 'card'>('excerpt')
const writeLocator = ref('')
const writeEndLocator = ref<string | null>(null)
const writeChapter = ref('')
const writeQuote = ref('')
const writeMarkdown = ref('')
const noteOpen = ref(false)
let restoreSidebar = false

function togglePdfNotes() {
  if (noteOpen.value) {
    if (restoreSidebar) sideOpen.value = true
    restoreSidebar = false
  } else {
    restoreSidebar = sideOpen.value
    sideOpen.value = false
  }
  noteOpen.value = !noteOpen.value
}
const fullscreen = ref(false)
const pseudoFullscreen = ref(false)
const isFullscreen = computed(() => fullscreen.value || pseudoFullscreen.value)

const textSections = computed(() =>
  doc.value?.text !== undefined ? splitTextSections(doc.value.text, props.item.kind) : [],
)
const outline = computed(() =>
  buildOutline(props.item.kind, doc.value?.total || 0, sections.value, doc.value?.text || ''),
)
const pdfOutline = computed(() => {
  if (props.item.kind !== 'pdf') return []
  if (pdfChapters.value.length) return pdfChapters.value
  return outline.value.map(entry => ({
    title: entry.title, page: parseLocator(entry.locator)!.value, depth: 0,
  }))
})
const aiOutline = usePdfOutline(page, pdfOutline, pdfChapters, pdfReader.go)
defineExpose({ allowExit: aiOutline.guard })

async function rebuildOutlineIndex() {
  if (indexing.value || !doc.value?.pdf) return
  const token = serial
  indexing.value = true
  try {
    await aiOutline.stop(false)
    if (token === serial) await autoIndex(props.item, token)
  } finally {
    if (token === serial) indexing.value = false
  }
}
function outlineOcr() {
  aiOutline.drawer = false
  void aiOutline.stop(false)
  void startOcr()
}
const thumbCards = computed(() => {
  if (props.item.kind !== 'pptx' && props.item.kind !== 'docx') return []
  return sections.value.slice(0, THUMB_LIMIT).map((section) => ({
    locator: section.locator,
    title: section.title || locatorLabel(props.item.kind, section.locator),
    excerpt: section.content.replace(/\s+/g, ' ').slice(0, 100),
  }))
})
const chapters = computed(() => buildMaterialChapters(props.item.kind, sections.value))

function chapterTitleFor(locator: string): string {
  const target = parseLocator(locator)
  if (!target) return ''
  if (target.tag === 'page') {
    return aiOutline.titleAt(target.value) || (aiOutline.ai && aiOutline.saved?.current ? '' : sections.value[target.value - 1]?.title || '')
  }
  const hit = chapters.value.find((chapter) => {
    const start = parseLocator(chapter.locator)
    const end = parseLocator(chapter.endLocator)
    return !!start && !!end && target.value >= start.value && target.value <= end.value
  })
  return hit?.title || ''
}

const pageSelection = computed<SelectionInfo | null>(() => {
  const kind = props.item.kind
  if (props.temporary || (kind !== 'pdf' && kind !== 'pptx')) return null
  const locator = formatLocator(kind, page.value)
  if (kind === 'pdf') {
    const quote = sections.value[page.value - 1]?.content.trim() || visibleText.value
    if (quote) return { locator, endLocator: null, quote, chapter: chapterTitleFor(locator) }
    if (ocrText.value) return { locator, endLocator: null, quote: ocrText.value, chapter: 'OCR 识别文本' }
    return null
  }
  const matched = sections.value.filter(
    (section) => parseLocator(section.locator)?.value === page.value,
  )
  let quote = matched
    .map((section) => section.content.trim())
    .filter(Boolean)
    .join('\n\n')
    .trim()
  if (!quote) {
    quote = blocks.value
      .map((block) => (block.text || '').trim())
      .filter(Boolean)
      .join('\n')
      .trim()
  }
  if (!quote) return null
  return { locator, endLocator: null, quote, chapter: chapterTitleFor(locator) }
})
const currentSelection = computed(() => selection.value || pageSelection.value)

let controller = new AbortController()
let serial = 0
let saveTimer: number | null = null
let pendingSave: { id: string; locator: string; zoom: number } | null = null
let disposed = false
let excerptsSerial = 0

function fail(e: unknown) {
  problem.value = message(e)
  busy.value = false
  emit('error', problem.value)
}

function currentLocator(): string | null {
  const kind = props.item.kind
  if (kind === 'pdf' || kind === 'pptx') return formatLocator(kind, page.value)
  if (kind === 'docx') {
    const found = nearestElementByAttr(scroller.value, 'block', 24)
    return validLocator(kind, found) ? found : formatLocator(kind, 0)
  }
  if (kind === 'md' || kind === 'txt') {
    if (raw.value) return formatLocator(kind, 0)
    const found = nearestElementByAttr(scroller.value, 'offset', 24)
    return validLocator(kind, found) ? found : formatLocator(kind, 0)
  }
  return null
}

function flushSave() {
  if (saveTimer !== null) {
    window.clearTimeout(saveTimer)
    saveTimer = null
  }
  const pending = pendingSave
  pendingSave = null
  if (!pending || props.temporary) return
  void materials.saveProgress(pending.id, pending.locator, pending.zoom).catch(() => {})
}

function scheduleSave(delay = 450) {
  if (props.temporary || !doc.value || disposed) return
  const locator = currentLocator()
  if (!locator || !validLocator(props.item.kind, locator)) return
  pendingSave = { id: props.item.id, locator, zoom: clampZoom(zoom.value) }
  if (saveTimer !== null) window.clearTimeout(saveTimer)
  saveTimer = window.setTimeout(flushSave, delay)
}

function onScroll() {
  if (props.item.kind === 'docx' || props.item.kind === 'md' || props.item.kind === 'txt') {
    scheduleSave(450)
  }
}

function drawPage() {
  blocks.value = doc.value?.page?.(page.value) || []
}

async function scrollToLocator(locator: string, smooth = true): Promise<boolean> {
  const kind = props.item.kind
  if (!validLocator(kind, locator)) return false
  const parsed = parseLocator(locator)!
  if (parsed.tag === 'page' || parsed.tag === 'slide') {
    if (page.value !== parsed.value) selection.value = null
    if (parsed.tag === 'page') {
      if (!doc.value?.pdf || parsed.value > doc.value.total) return false
      pdfReader.go(parsed.value)
      return true
    }
    page.value = parsed.value
    drawPage()
    scroller.value?.scrollTo({ top: 0 })
    return true
  }
  await nextTick()
  const container = scroller.value
  if (!container) return false
  const attr = parsed.tag === 'block' ? 'block' : 'offset'
  const nodes = Array.from(container.querySelectorAll<HTMLElement>(`[data-${attr}]`))
  let target: HTMLElement | undefined
  for (const el of nodes) {
    const value = Number(el.dataset[attr])
    if (!Number.isFinite(value)) continue
    if (attr === 'offset') {
      if (value <= parsed.value) target = el
      else if (!target) {
        target = el
        break
      } else break
    } else if (value === parsed.value) {
      target = el
      break
    } else if (value > parsed.value && !target) {
      target = el
    }
  }
  if (!target) return false
  const containerRect = container.getBoundingClientRect()
  const rect = target.getBoundingClientRect()
  const top = Math.max(0, container.scrollTop + rect.top - containerRect.top - 8)
  container.scrollTo({ top, behavior: smooth ? 'smooth' : 'auto' })
  return true
}

async function jumpToLocator(locator: string, smooth = true) {
  sideError.value = ''
  if (await scrollToLocator(locator, smooth)) scheduleSave(0)
  else sideError.value = '无法定位到该位置'
}

function locateHighlight(word: string) {
  const lower = word.trim().toLowerCase()
  if (!lower) return
  const hit = sections.value.find(
    (section) =>
      section.content.toLowerCase().includes(lower) || section.title.toLowerCase().includes(lower),
  )
  if (hit && validLocator(props.item.kind, hit.locator)) void jumpToLocator(hit.locator)
}

function closestFromNode(node: Node, selector: string): HTMLElement | null {
  const element = node.nodeType === 1 ? (node as Element) : node.parentElement
  return element?.closest<HTMLElement>(selector) || null
}

function locateSelection(range: Range, quote: string): SelectionInfo | null {
  const kind = props.item.kind
  if (kind === 'pdf' || kind === 'pptx') {
    const locator = formatLocator(kind, page.value)
    const isOcr = closestFromNode(range.startContainer, '.ocr-text')
    if (kind === 'pdf' && !isOcr) {
      const start = closestFromNode(range.startContainer, '[data-page-number]')
      const end = closestFromNode(range.endContainer, '[data-page-number]')
      const source = pdfSelectionRange(Number(start?.dataset.pageNumber), Number(end?.dataset.pageNumber), doc.value?.total || 0)
      return source && { ...source, quote, chapter: chapterTitleFor(source.locator) }
    }
    return { locator, endLocator: null, quote, chapter: isOcr ? 'OCR 识别文本' : chapterTitleFor(locator) }
  }
  if (kind === 'docx') {
    const startEl = closestFromNode(range.startContainer, '[data-block]')
    const endEl = closestFromNode(range.endContainer, '[data-block]') || startEl
    if (!startEl) return null
    const startValue = Number(startEl.dataset.block)
    const endValue = endEl ? Number(endEl.dataset.block) : startValue
    if (!Number.isFinite(startValue) || !Number.isFinite(endValue)) return null
    const locator = formatLocator('docx', startValue)
    const endLocator = endValue > startValue ? formatLocator('docx', endValue) : null
    return { locator, endLocator, quote, chapter: chapterTitleFor(locator) }
  }
  if (kind === 'md' || kind === 'txt') {
    if (raw.value) {
      const end = Math.max(0, quote.length)
      return {
        locator: formatLocator(kind, 0),
        endLocator: end > 0 ? formatLocator(kind, end) : null,
        quote,
        chapter: chapters.value[0]?.title || '',
      }
    }
    const startEl = closestFromNode(range.startContainer, '[data-offset]')
    const endEl = closestFromNode(range.endContainer, '[data-offset]') || startEl
    if (!startEl) return null
    const startOffset = Number(startEl.dataset.offset)
    const endBase = endEl ? Number(endEl.dataset.offset) : startOffset
    if (!Number.isFinite(startOffset) || !Number.isFinite(endBase)) return null
    const startSection = textSections.value.find((section) => section.offset === startOffset)
    let endOffset: number
    if (endBase === startOffset) {
      const limit = startSection ? startSection.end : startOffset + quote.length
      endOffset = Math.min(startOffset + quote.length, Math.max(startOffset + 1, limit))
    } else {
      const endSection = textSections.value.find((section) => section.offset === endBase)
      endOffset = endSection ? endSection.end : endBase + quote.length
    }
    const locator = formatLocator(kind, startOffset)
    const endLocator = endOffset > startOffset ? formatLocator(kind, endOffset) : null
    return { locator, endLocator, quote, chapter: chapterTitleFor(locator) }
  }
  return null
}

function captureSelection() {
  if (props.temporary) return
  const container = scroller.value
  if (
    !container ||
    typeof window === 'undefined' ||
    typeof window.getSelection !== 'function'
  ) {
    selection.value = null
    return
  }
  const sel = window.getSelection()
  if (!sel || sel.rangeCount === 0 || sel.isCollapsed) {
    selection.value = null
    return
  }
  const range = sel.getRangeAt(0)
  if (!container.contains(range.commonAncestorContainer)) {
    selection.value = null
    return
  }
  const quote = sel.toString().replace(/\r\n/g, '\n').trim()
  if (!quote) {
    selection.value = null
    return
  }
  selection.value = locateSelection(range, quote)
}

async function refreshExcerpts(materialId = props.item.id) {
  const token = ++excerptsSerial
  excerptsError.value = ''
  if (props.temporary || !materialId) {
    excerpts.value = []
    excerptsLoading.value = false
    return
  }
  excerptsLoading.value = true
  try {
    const list = await materials.excerpts(materialId)
    if (token !== excerptsSerial || props.item.id !== materialId) return
    excerpts.value = list
  } catch (e) {
    if (token === excerptsSerial) excerptsError.value = message(e)
  } finally {
    if (token === excerptsSerial) excerptsLoading.value = false
  }
}

function openWriteDialog(mode: 'excerpt' | 'note' | 'card', payload: SelectionInfo | null) {
  if (!payload) {
    actionError.value = '请先在正文中选中要处理的文本'
    return
  }
  actionError.value = ''
  actionNotice.value = ''
  writeMode.value = mode
  writeLocator.value = payload.locator
  writeEndLocator.value = payload.endLocator
  writeChapter.value = payload.chapter
  writeQuote.value = payload.quote
  writeMarkdown.value = ''
  writeOpen.value = true
}

function openExcerptWrite() {
  openWriteDialog('excerpt', currentSelection.value)
}

function openCardWrite() {
  openWriteDialog('card', currentSelection.value)
}

function openChapterWrite(chapter: MaterialChapter) {
  chaptersOpen.value = false
  openWriteDialog('note', {
    locator: chapter.locator,
    endLocator: chapter.endLocator,
    quote: '',
    chapter: chapter.title,
  })
  if (writeOpen.value) writeMarkdown.value = chapter.markdown
}

function writeQuoteToNote(source: SelectionInfo, note = '') {
  const quoteMd = source.quote
    .replace(/\r\n/g, '\n')
    .split('\n')
    .map((line) => `> ${line}`)
    .join('\n')
  openWriteDialog('note', source)
  writeMarkdown.value = note ? `${quoteMd}\n\n${note}` : quoteMd
}

function writeExcerptToNote(excerpt: MaterialExcerpt) {
  writeQuoteToNote({
    locator: excerpt.locator,
    endLocator: excerpt.end_locator,
    quote: excerpt.quote,
    chapter: excerpt.chapter,
  }, excerpt.note.trim())
}

async function removeExcerpt(excerpt: MaterialExcerpt) {
  excerptsError.value = ''
  actionNotice.value = ''
  try {
    await materials.removeExcerpt(excerpt.id)
    excerpts.value = excerpts.value.filter((entry) => entry.id !== excerpt.id)
    actionNotice.value = '已删除摘录'
  } catch (e) {
    excerptsError.value = message(e)
  }
}

function onWriteSaved(notice: string) {
  actionError.value = ''
  actionNotice.value = notice
  void refreshExcerpts()
}

async function autoIndex(item: Material, token: number) {
  try {
    if (!doc.value) return
    const count = await writeMaterialIndex(item, doc.value, sections.value)
    if (token !== serial || !state.value) return
    state.value = { ...state.value, indexed: true, section_count: count }
    emit('index-changed')
    indexHint.value = ''
  } catch (e) {
    if (token === serial) indexHint.value = '全文索引未建立，可在资料菜单中重建：' + message(e)
  }
}

async function load() {
  flushSave()
  aiOutline.reset()
  indexing.value = true
  serial++
  const token = serial
  controller.abort()
  controller = new AbortController()
  const signal = controller.signal
  doc.value = undefined
  blocks.value = []
  sections.value = []
  structureOpen.value = false
  bookmarks.value = []
  state.value = null
  stateLoaded.value = false
  indexHint.value = ''
  sideError.value = ''
  problem.value = ''
  busy.value = true
  raw.value = false
  page.value = 1
  zoom.value = 1
  noteOpen.value = false
  bookmarkTitle.value = ''
  excerpts.value = []
  excerptsLoading.value = false
  excerptsError.value = ''
  selection.value = null
  actionError.value = ''
  actionNotice.value = ''
  chaptersOpen.value = false
  writeOpen.value = false
  const item = props.item
  if (item.kind === 'pdf') sideOpen.value = !props.temporary
  void refreshExcerpts(item.id)
  try {
    const statePromise = props.temporary
      ? Promise.resolve(null)
      : materials.readingState(item.id).catch(() => null)
    const result = await preview(item, !!props.temporary, signal)
    if (token !== serial) return
    const savedState = await statePromise
    if (token !== serial) return
    state.value = savedState
    stateLoaded.value = true
    bookmarks.value = savedState?.bookmarks || []
    if (item.size > 1024 * 1024 && item.kind === 'md') raw.value = true
    zoom.value = clampZoom(savedState?.progress?.zoom ?? 1)
    doc.value = result
    const initial = validLocator(item.kind, props.focusLocator)
      ? props.focusLocator!
      : validLocator(item.kind, savedState?.progress?.locator)
        ? savedState!.progress!.locator
        : null
    const parsedInitial = parseLocator(initial)
    if (parsedInitial && (parsedInitial.tag === 'page' || parsedInitial.tag === 'slide')) {
      page.value = Math.min(parsedInitial.value, result.total)
    }
    if (result.pdf) {
      if (!props.temporary && !item.missing) void aiOutline.load({id:item.id,digest:item.digest,total:result.total},result.pdf)
      await pdfReader.attach(result.pdf, props.temporary ? '' : item.id, savedState?.progress?.zoom, signal)
      if (token !== serial) return
      if (props.highlight) pdfReader.openSearch(props.highlight)
    } else {
      drawPage()
    }
    let extractionFailed = false
    let sectionsTask: Promise<MaterialSection[]>
    if (result.text !== undefined) {
      sections.value = splitTextSections(result.text, item.kind)
      sectionsTask = Promise.resolve(sections.value)
    } else if (result.sections) {
      sectionsTask = result
        .sections()
        .then((list) => {
          if (token === serial) sections.value = list
          return list
        })
        .catch(() => {
          extractionFailed = true
          if (token === serial) indexHint.value = '解析未完成，已保留原索引'
          return []
        })
    } else {
      sectionsTask = Promise.resolve([])
    }
    await nextTick()
    if (token !== serial) return
    if (initial && parsedInitial && parsedInitial.tag !== 'page' && parsedInitial.tag !== 'slide') {
      await scrollToLocator(initial, false)
    }
    if (token !== serial) return
    busy.value = false
    emit('ready')
    void sectionsTask.then(async () => {
      if (token !== serial) return
      if (props.temporary) emit('sample', sections.value.slice(0, 12))
      if (!extractionFailed && state.value && !state.value.indexed && !props.temporary) await autoIndex(item, token)
      if (token !== serial) return
      indexing.value = false
      if (!result.pdf && props.highlight && !initial) locateHighlight(props.highlight)
    })
  } catch (e) {
    if (token === serial) fail(e)
  }
}

function go(n: number) {
  const next = Math.min(doc.value?.total || 1, Math.max(1, Math.trunc(n) || 1))
  if (next !== page.value) selection.value = null
  page.value = next
  drawPage()
  scroller.value?.scrollTo({ top: 0 })
  scheduleSave(0)
}

function scale(delta: number) {
  zoom.value = stepZoom(zoom.value, delta)
  scheduleSave(0)
}

function toggleRaw() {
  raw.value = !raw.value
  scheduleSave(0)
}

async function toggleFullscreen() {
  const el = root.value
  if (!el) return
  if (typeof document !== 'undefined' && document.fullscreenElement === el) {
    try {
      await document.exitFullscreen()
    } catch {
      /* 忽略退出全屏失败 */
    }
    return
  }
  if (pseudoFullscreen.value) {
    pseudoFullscreen.value = false
    return
  }
  // Keep teleported excerpt and card dialogs visible over the PDF workspace.
  if (!doc.value?.pdf && typeof el.requestFullscreen === 'function') {
    try {
      await el.requestFullscreen()
      return
    } catch {
      /* 环境不允许原生全屏时使用页内全屏 */
    }
  }
  pseudoFullscreen.value = true
}

function syncFullscreen() {
  fullscreen.value = typeof document !== 'undefined' && !!root.value && document.fullscreenElement === root.value
}

async function addBookmark() {
  if (props.temporary || !doc.value) return
  const locator = currentLocator()
  if (!locator) return
  sideError.value = ''
  try {
    const created = await materials.addBookmark(props.item.id, bookmarkTitle.value.trim(), locator)
    bookmarks.value = [...bookmarks.value, created]
    if (state.value) state.value = { ...state.value, bookmarks: bookmarks.value }
    bookmarkTitle.value = ''
  } catch (e) {
    sideError.value = message(e)
  }
}

async function removeBookmark(id: string) {
  sideError.value = ''
  try {
    await materials.deleteBookmark(id)
    bookmarks.value = bookmarks.value.filter((item) => item.id !== id)
    if (state.value) state.value = { ...state.value, bookmarks: bookmarks.value }
  } catch (e) {
    sideError.value = message(e)
  }
}

function readerKeydown(event: KeyboardEvent) {
  const el = root.value
  if (!doc.value?.pdf || !el || el.closest('[inert]')) return
  const scope = el.closest('[role="dialog"]') || el
  if (!(event.target instanceof Element) || !scope.contains(event.target)) return
  if (event.target.tagName === 'OPTION') return
  if (event.key === 'Escape' && aiOutline.drawer) {
    event.preventDefault()
    aiOutline.escape()
    return
  }
  if (event.target.closest('.outline-drawer,.outline-panel')) return
  if (event.key === 'Escape' && el.querySelector('.pdf-tools [aria-expanded="true"]')) return
  pdfReader.keydown(event)
  if (!event.defaultPrevented && event.key === 'Escape' && pseudoFullscreen.value) {
    event.preventDefault()
    pseudoFullscreen.value = false
  }
}

watch(
  () => props.item.id,
  () => void load(),
  { immediate: true },
)
watch(
  () => props.focusLocator,
  (locator) => {
    if (locator && doc.value) void jumpToLocator(locator, false)
  },
)
watch(
  () => props.highlight,
  (word) => {
    if (word && doc.value?.pdf) pdfReader.openSearch(word)
    else if (word && doc.value && !props.focusLocator) locateHighlight(word)
  },
)
watch([page, zoom], () => {
  if (doc.value?.pdf) selection.value = null
})
onMounted(() => {
  document.addEventListener('fullscreenchange', syncFullscreen)
  document.addEventListener('keydown', readerKeydown, true)
})
onBeforeUnmount(() => {
  disposed = true
  serial++
  excerptsSerial++
  controller.abort()
  flushSave()
  if (typeof document !== 'undefined') {
    document.removeEventListener('fullscreenchange', syncFullscreen)
    document.removeEventListener('keydown', readerKeydown, true)
    if (document.fullscreenElement === root.value) void document.exitFullscreen().catch(() => {})
  }
})
</script>

<template>
  <section
    ref="root"
    class="preview"
    :class="{ 'is-fullscreen': isFullscreen, 'is-pseudo': pseudoFullscreen, 'is-pdf': item.kind === 'pdf' }"
  >
    <PdfOutlineDialog v-if="doc?.pdf && aiOutline.doc" :o="aiOutline" :name="item.name" :page="page"
      :index-hint="indexHint" :indexing="indexing || pdfReader.outlineLoading.value" @rebuild="rebuildOutlineIndex"
      @ocr="outlineOcr" @settings="router.push({ name: 'settings' })" />
    <PdfToolbar v-if="doc?.pdf" :reader="pdfReader" :total="doc.total"
      :side-open="sideOpen" :note-open="noteOpen" :fullscreen="isFullscreen" :temporary="temporary"
      :selected="!!selection" :can-write="!!currentSelection"
      @sidebar="sideOpen = !sideOpen" @notes="togglePdfNotes" @fullscreen="toggleFullscreen"
      @write="selection && writeQuoteToNote(selection)"
      @excerpt="openExcerptWrite" @card="openCardWrite" @links="emit('manage-links')"
      @chapters="chaptersOpen = true" @structure="structureOpen = true">
      <small class="ocr-label">扫描页文字识别</small>
      <FilterSelect v-model="language" :disabled="!!ocrJob" aria-label="OCR 识别语言">
        <option value="">系统识别语言</option>
        <option value="zh-CN">简体中文</option>
        <option value="en-US">英语</option>
      </FilterSelect>
      <button v-if="ocrJob" type="button" @click="cancelOcr">取消识别</button>
      <button v-else type="button" @click="selection = null; startOcr()">
        {{ ocrText || ocrIssue ? '重试本页 OCR' : '本页 OCR' }}
      </button>
    </PdfToolbar>
    <div class="tools" v-else-if="doc">
      <button type="button" @click="sideOpen = !sideOpen">
        {{ sideOpen ? '收起侧栏' : '目录' }}
      </button>
      <template v-if="item.kind === 'pptx'">
        <button type="button" :disabled="page <= 1" @click="go(page - 1)">上一页</button>
        <input
          type="number"
          aria-label="跳转页码"
          min="1"
          :max="doc.total"
          :value="page"
          @change="go(Number(($event.target as HTMLInputElement).value))"
        />
        / {{ doc.total }} 张
        <button type="button" :disabled="page >= doc.total" @click="go(page + 1)">下一页</button>
      </template>
      <button type="button" @click="scale(-0.25)" aria-label="缩小">−</button>
      {{ Math.round(zoom * 100) }}%
      <button type="button" @click="scale(0.25)" aria-label="放大">＋</button>
      <button v-if="item.kind === 'md'" type="button" @click="toggleRaw">
        {{ raw ? '渲染阅读' : '查看原文' }}
      </button>
      <button type="button" @click="toggleFullscreen">
        {{ isFullscreen ? '退出全屏' : '全屏' }}
      </button>
      <button v-if="!temporary" type="button" @click="noteOpen = !noteOpen">
        {{ noteOpen ? '收起笔记' : '分屏笔记' }}
      </button>
      <button
        v-if="!temporary"
        type="button"
        :disabled="!currentSelection"
        :title="currentSelection ? '摘录当前选中文本' : '请先在正文中选中文本'"
        @click="openExcerptWrite"
      >
        摘录所选
      </button>
      <button
        v-if="!temporary"
        type="button"
        :disabled="!currentSelection"
        :title="currentSelection ? '将当前选中文本制作为复习卡' : '请先在正文中选中文本'"
        @click="openCardWrite"
      >
        选文制卡
      </button>
      <button v-if="!temporary" type="button" @click="chaptersOpen = true">章节转 Markdown</button>
      <button v-if="!temporary" type="button" @click="emit('manage-links')">关联与标签</button>
      <small v-if="doc.page">内容预览 · 复杂排版请打开原件</small>
      <button v-if="!temporary && !isFullscreen" type="button" @click="structureOpen = true">提取课程结构</button>
      <small v-if="item.kind === 'txt'">UTF-8 文本</small>
    </div>
    <p v-if="renderError" class="alert-bar alert-bar--error" role="alert">
      {{ renderError }} <button type="button" class="ghost-button" @click="load">重新加载</button>
    </p>
    <p v-if="ocrJob" role="status" class="action-notice">
      正在本机识别第 {{ page }} 页，离开本页将取消识别
      <button type="button" class="ghost-button" @click="cancelOcr">取消识别</button>
    </p>
    <p v-if="ocrIssue" class="alert-bar alert-bar--error" role="alert">{{ ocrIssue }}</p>
    <MaterialStructureDialog v-if="structureOpen" :item="item" :sections="structureSections"
      @close="structureOpen = false" @saved="structured" />
    <div v-if="highlight && item.kind !== 'pdf'" class="highlight-bar" role="status">
      搜索命中：<strong>{{ highlight }}</strong>
    </div>
    <p v-if="actionError" class="alert-bar alert-bar--error" role="alert">{{ actionError }}</p>
    <p v-if="actionNotice" class="action-notice" role="status">{{ actionNotice }}</p>
    <div v-if="problem" class="alert-bar alert-bar--error">
      {{ problem }} <button type="button" class="ghost-button" @click="load">重试预览</button>
    </div>
    <div v-if="busy" role="status" class="tools">正在读取文档…</div>
    <div class="workspace">
      <aside v-if="doc && sideOpen" class="side" aria-label="阅读导航">
        <div class="tabs" role="tablist">
          <button
            type="button"
            :class="{ active: sideTab === 'outline' }"
            @click="sideTab = 'outline'"
          >
            目录
          </button>
          <button
            type="button"
            :class="{ active: sideTab === 'thumbs' }"
            @click="sideTab = 'thumbs'"
          >
            缩略图
          </button>
          <button
            type="button"
            :class="{ active: sideTab === 'bookmarks' }"
            @click="sideTab = 'bookmarks'"
          >
            书签 {{ bookmarks.length ? '(' + bookmarks.length + ')' : '' }}
          </button>
          <button
            v-if="!temporary"
            type="button"
            :class="{ active: sideTab === 'excerpts' }"
            @click="sideTab = 'excerpts'"
          >
            摘录 {{ excerpts.length ? '(' + excerpts.length + ')' : '' }}
          </button>
        </div>
        <div class="side-body">
          <PdfOutlinePanel v-if="sideTab === 'outline' && doc.pdf && !temporary && !item.missing"
            :o="aiOutline" :loading="pdfReader.outlineLoading.value" :embedded="!!pdfChapters.length" />
          <template v-else-if="sideTab === 'outline' && doc.pdf">
            <button v-for="(entry, index) in pdfOutline" :key="index" type="button"
              class="outline-item pdf-chapter" :aria-current="index === aiOutline.current ? 'page' : undefined"
              :title="entry.title" :style="{ paddingLeft: (8 + Math.min(entry.depth, 4) * 12) + 'px' }"
              @click="pdfReader.go(entry.page)">
              <span>{{ entry.title }}</span><small>{{ entry.page }}</small>
            </button>
          </template>
          <template v-else-if="sideTab === 'outline'">
            <p v-if="!outline.length" class="hint">暂无目录</p>
            <button
              v-for="(entry, index) in outline"
              :key="entry.locator + '-' + index"
              type="button"
              class="outline-item"
              @click="jumpToLocator(entry.locator)"
            >
              {{ entry.title }}
            </button>
          </template>
          <template v-else-if="sideTab === 'thumbs'">
            <PdfThumbnails v-if="doc.pdf" :doc="doc" :page="page" @go="pdfReader.go" />
            <template v-else-if="item.kind === 'pptx' || item.kind === 'docx'">
              <p v-if="!thumbCards.length" class="hint">暂无缩略图</p>
              <button
                v-for="card in thumbCards"
                :key="card.locator"
                type="button"
                class="thumb-card"
                @click="jumpToLocator(card.locator)"
              >
                <strong>{{ card.title }}</strong>
                <small>{{ card.excerpt }}</small>
              </button>
            </template>
            <p v-else class="hint">文本资料请使用目录导航</p>
          </template>
          <template v-else-if="sideTab === 'excerpts'">
            <p v-if="excerptsError" class="warn" role="alert">{{ excerptsError }}</p>
            <p v-if="excerptsLoading" role="status">正在读取摘录…</p>
            <p v-else-if="!excerpts.length" class="hint">
              还没有摘录。选中正文后点击上方「摘录所选」。
            </p>
            <div v-for="excerpt in excerpts" :key="excerpt.id" class="excerpt-row">
              <button type="button" class="excerpt-main" @click="jumpToLocator(excerpt.locator)">
                <strong>{{ excerpt.chapter || '摘录' }}</strong>
                <small>
                  {{ materialRangeLabel(item.kind, excerpt.locator, excerpt.end_locator) || '全文' }}
                </small>
                <small>{{ excerpt.quote.replace(/\s+/g, ' ').slice(0, 80) }}</small>
              </button>
              <div class="excerpt-actions">
                <button type="button" @click="writeExcerptToNote(excerpt)">写入笔记</button>
                <button
                  type="button"
                  class="remove"
                  aria-label="删除摘录"
                  @click="removeExcerpt(excerpt)"
                >
                  ×
                </button>
              </div>
            </div>
          </template>
          <template v-else>
            <small v-if="!temporary && stateLoaded">
              全文索引：{{
                state?.indexed ? '已建立（' + state.section_count + ' 段）' : '未建立'
              }}
            </small>
            <small v-if="indexHint" class="warn">{{ indexHint }}</small>
            <p v-if="temporary" class="hint">导入暂存阶段不会保存阅读进度、书签和分屏草稿</p>
            <template v-else>
              <div class="bookmark-add">
                <input
                  v-model="bookmarkTitle"
                  maxlength="120"
                  placeholder="书签标题（可选）"
                  aria-label="书签标题"
                  @keydown.enter.prevent="addBookmark"
                />
                <button type="button" :disabled="!doc" @click="addBookmark">添加当前位置</button>
              </div>
              <p v-if="sideError" class="warn" role="alert">{{ sideError }}</p>
              <p v-if="!bookmarks.length" class="hint">还没有书签</p>
              <div v-for="bookmark in bookmarks" :key="bookmark.id" class="bookmark-row">
                <button type="button" @click="jumpToLocator(bookmark.locator)">
                  {{ bookmark.title }}
                  <small>{{ locatorLabel(item.kind, bookmark.locator) }}</small>
                </button>
                <button
                  type="button"
                  class="remove"
                  aria-label="删除书签"
                  @click="removeBookmark(bookmark.id)"
                >
                  ×
                </button>
              </div>
            </template>
          </template>
        </div>
      </aside>
      <div class="main">
        <article v-if="doc?.pdf" ref="scroller" class="pdf-body"
          @mouseup="captureSelection" @keyup="captureSelection">
          <details v-if="ocrText" class="ocr-text" open>
            <summary>第 {{ page }} 页 · OCR 识别文本（请核对下方原图）</summary>
            <p>{{ ocrText }}</p>
          </details>
          <div class="pdf-frame">
            <div :ref="pdfReader.container" class="pdf-scroll" tabindex="0" aria-label="PDF 正文">
              <div class="pdfViewer"></div>
            </div>
            <div v-if="visibleText === '' && !ocrText && !ocrJob && !ocrIssue" class="scan-hint">
              <span>{{ temporary ? '本页没有可选文字，归档后可识别' : '本页没有可选文字' }}</span>
              <button v-if="!temporary" type="button" @click="startOcr">本页 OCR</button>
            </div>
          </div>
        </article>
        <article v-else
          ref="scroller"
          @scroll.passive="onScroll"
          @mouseup="captureSelection"
          @keyup="captureSelection"
        >
          <div v-if="doc?.text !== undefined" class="text-body" :style="{ zoom }">
            <template v-if="!raw">
              <template v-if="item.kind === 'md'">
                <div
                  v-for="section in textSections"
                  :key="section.locator"
                  class="text-section markdown-body"
                  :data-offset="section.offset"
                  v-html="safeMarkdown(section.content)"
                ></div>
              </template>
              <template v-else>
                <div
                  v-for="section in textSections"
                  :key="section.locator"
                  class="text-section text-section--plain"
                  :data-offset="section.offset"
                >
                  <pre>{{ section.content }}</pre>
                </div>
              </template>
            </template>
            <pre v-else class="raw-text" data-offset="0">{{ doc.text }}</pre>
          </div>
          <div
            v-else-if="doc"
            class="blocks"
            :style="{ zoom }"
          >
            <template v-for="(block, i) in blocks" :key="page + '-' + i">
              <img v-if="block.image" :src="block.image" alt="内嵌图片" />
              <table v-else-if="block.table">
                <tbody>
                  <tr v-for="(row, r) in block.table" :key="r">
                    <td v-for="(cell, k) in row" :key="k">{{ cell }}</td>
                  </tr>
                </tbody>
              </table>
              <h3
                v-else-if="block.heading"
                :data-block="item.kind === 'docx' ? i : undefined"
              >
                {{ block.text }}
              </h3>
              <p v-else :data-block="item.kind === 'docx' ? i : undefined">{{ block.text }}</p>
            </template>
          </div>
        </article>
      </div>
      <MaterialNoteSplit
        v-if="noteOpen && !temporary"
        class="split-note"
        :material-id="item.id"
        :material-name="item.name"
        @close="doc?.pdf ? togglePdfNotes() : noteOpen = false"
      />
    </div>
    <BaseModal
      :open="chaptersOpen"
      title="按章节转 Markdown"
      :width="720"
      @close="chaptersOpen = false"
    >
      <div class="chapter-dialog">
        <p v-if="!chapters.length" class="hint">
          当前资料暂无可转换的章节，请等待正文解析完成或使用选区摘录。
        </p>
        <div v-for="chapter in chapters" :key="chapter.key" class="chapter-row">
          <div>
            <strong>{{ chapter.title }}</strong>
            <small>
              {{ materialRangeLabel(item.kind, chapter.locator, chapter.endLocator) || '全文' }}
            </small>
            <small>{{ chapter.markdown.replace(/\s+/g, ' ').slice(0, 100) }}</small>
          </div>
          <button type="button" class="ghost-button" @click="openChapterWrite(chapter)">
            写入笔记
          </button>
        </div>
      </div>
      <template #footer>
        <button type="button" class="primary-button" @click="chaptersOpen = false">关闭</button>
      </template>
    </BaseModal>
    <MaterialWriteDialog
      v-if="!temporary"
      :open="writeOpen"
      :mode="writeMode"
      :material="item"
      :locator="writeLocator"
      :end-locator="writeEndLocator"
      :chapter="writeChapter"
      :quote="writeQuote"
      :markdown="writeMarkdown"
      @close="writeOpen = false"
      @saved="onWriteSaved"
    />
  </section>
</template>

<style scoped>
.preview {
  position: relative;
  height: 100%;
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 10px;
  overflow: hidden;
}
.preview.is-fullscreen,
.preview.is-pseudo {
  position: fixed;
  inset: 0;
  z-index: 1000;
  border-radius: 0;
  height: 100dvh;
}
.is-pdf {
  container-type: inline-size;
  min-width: 0;
}
.pdf-body {
  display: flex;
  flex-direction: column;
  padding: 0;
  overflow: hidden;
}
.pdf-frame {
  position: relative;
  flex: 1;
  min-height: 0;
  isolation: isolate;
}
.scan-hint {
  position: absolute;
  bottom: 14px;
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  align-items: center;
  gap: 10px;
  width: max-content;
  max-width: 96%;
  padding: 5px 12px;
  border-radius: 8px;
  border: 1px solid var(--color-border);
  background: var(--color-surface-raised);
  color: var(--color-text-muted);
  font-size: 12px;
  box-shadow: var(--shadow-md);
}
.scan-hint button {
  border: none;
  background: transparent;
  color: var(--color-accent);
}
.is-pdf .side {
  width: 236px;
  flex-basis: 236px;
  background: var(--color-surface);
}
.is-pdf .tabs {
  flex-wrap: nowrap;
  padding: 7px 5px;
  gap: 2px;
}
.is-pdf .tabs button {
  min-width: 0;
  white-space: nowrap;
  border: 0;
  flex: 1 1 auto;
}
.is-pdf .tabs button.active {
  background: var(--color-accent-soft);
}
.is-pdf .side-body {
  gap: 3px;
  min-height: 0;
}
.side .pdf-chapter {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  padding-block: 7px;
  color: var(--color-text-secondary);
  font-size: 13px;
}
.pdf-chapter span {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.pdf-chapter small {
  font-variant-numeric: tabular-nums;
  color: var(--color-text-muted);
}
.side .pdf-chapter:hover {
  background: var(--color-surface-hover);
}
.side .pdf-chapter[aria-current] {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  font-weight: 600;
}
.ocr-label {
  border-top: 1px solid var(--color-border);
  padding: 7px;
  color: var(--color-text-muted);
}
.ocr-text {
  padding: 12px;
  border: 1px solid var(--color-border);
  background: var(--color-surface);
  max-height: 35vh;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.ocr-text summary { cursor: pointer; color: var(--color-accent); }
.tools {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  padding: 8px 12px;
  font-size: 13px;
  background: var(--color-surface-soft);
  color: var(--color-text-secondary);
}
.tools button,
.tools input,
.side button,
.side input {
  padding: 4px 8px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 6px;
  color: inherit;
}
.tools input {
  width: 68px;
}
.highlight-bar {
  padding: 6px 12px;
  font-size: 12.5px;
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-bottom: 1px solid var(--color-border);
}
.action-notice {
  margin: 0;
  padding: 6px 12px;
  font-size: 12.5px;
  color: var(--color-accent);
  background: var(--color-accent-soft);
  border-bottom: 1px solid var(--color-border);
}
.excerpt-row {
  display: grid;
  gap: 4px;
  padding: 6px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  background: var(--color-surface);
}
.side .excerpt-main {
  display: grid;
  gap: 2px;
  text-align: left;
  border: none;
  background: transparent;
  padding: 0;
  overflow-wrap: anywhere;
}
.side .excerpt-main:hover strong {
  color: var(--color-accent);
}
.excerpt-main small {
  color: var(--color-text-muted);
  font-size: 11.5px;
  overflow-wrap: anywhere;
}
.excerpt-actions {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 4px;
}
.side .excerpt-actions .remove {
  border: none;
  background: transparent;
  color: var(--color-danger);
}
.chapter-dialog {
  display: grid;
  gap: 8px;
  max-height: 60vh;
  overflow: auto;
}
.chapter-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 10px;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  background: var(--color-surface);
}
.chapter-row > div {
  display: grid;
  gap: 2px;
  min-width: 0;
  overflow-wrap: anywhere;
}
.chapter-row small {
  color: var(--color-text-muted);
  font-size: 12px;
}
.workspace {
  display: flex;
  flex: 1;
  min-height: 0;
}
.side {
  display: flex;
  flex-direction: column;
  width: 220px;
  flex: 0 0 220px;
  border-right: 1px solid var(--color-border);
  background: var(--color-surface-soft);
  min-height: 0;
}
.tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 8px;
  border-bottom: 1px solid var(--color-border);
}
.tabs button {
  flex: 1;
  min-width: 56px;
  font-size: 12px;
  padding: 4px 2px;
}
.tabs button.active {
  border-color: var(--color-accent);
  color: var(--color-accent);
  font-weight: 600;
}
.side-body {
  flex: 1;
  overflow: auto;
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12.5px;
}
.side .outline-item {
  text-align: left;
  border: none;
  background: transparent;
  padding: 5px 6px;
  border-radius: 6px;
  overflow-wrap: anywhere;
}
.side .outline-item:hover {
  background: var(--color-surface);
  color: var(--color-accent);
}
.side .thumb-card {
  display: grid;
  gap: 3px;
  text-align: left;
  background: var(--color-surface);
  padding: 6px;
}
.side .thumb-card strong {
  font-size: 12px;
  overflow-wrap: anywhere;
}
.side .thumb-card small,
.hint {
  color: var(--color-text-muted);
  font-size: 11.5px;
  overflow-wrap: anywhere;
}
.bookmark-add {
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.side .bookmark-add input {
  width: 100%;
  box-sizing: border-box;
}
.bookmark-row {
  display: flex;
  align-items: center;
  gap: 4px;
}
.side .bookmark-row > button:first-child {
  flex: 1;
  text-align: left;
  border: none;
  background: transparent;
  padding: 4px;
  overflow-wrap: anywhere;
}
.side .bookmark-row .remove {
  border: none;
  background: transparent;
  color: var(--color-danger);
}
.warn {
  color: var(--color-danger);
}
.main {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  min-height: 0;
}
article {
  flex: 1;
  overflow: auto;
  padding: 18px;
  line-height: 1.8;
  overflow-wrap: anywhere;
}
.split-note {
  width: 38%;
  min-width: 280px;
  flex: 0 0 38%;
  margin: 8px;
  height: auto;
}
.text-body {
  display: grid;
  gap: 4px;
}
.text-section--plain pre {
  margin: 0;
  white-space: pre-wrap;
  font-family: inherit;
}
.raw-text {
  white-space: pre-wrap;
}
pre {
  white-space: pre-wrap;
}
img {
  max-width: 100%;
  display: block;
  margin: 10px auto;
}
table {
  border-collapse: collapse;
  width: 100%;
}
td {
  border: 1px solid var(--color-border-strong);
  padding: 6px;
}
@container (max-width: 760px) {
  .workspace { position: relative; }
  .is-pdf .workspace { flex-direction: row; }
  .is-pdf .side {
    position: absolute;
    inset: 0 auto 0 0;
    z-index: 2;
    max-height: none;
    box-shadow: var(--shadow-pop);
  }
}
@media (max-width: 760px) {
  .workspace {
    flex-direction: column;
  }
  .side {
    width: auto;
    flex: none;
    max-height: 180px;
    border-right: none;
    border-bottom: 1px solid var(--color-border);
  }
  .split-note {
    width: auto;
    flex: 1;
  }
}
</style>
