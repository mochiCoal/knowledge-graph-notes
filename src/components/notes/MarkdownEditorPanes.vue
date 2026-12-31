<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, toRaw, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import EditorSelectionMenu from './EditorSelectionMenu.vue'
import { validSelection, type Anchor, type EditorSelectionSnapshot, type SelectionCardAction } from '@/utils/editorSelection'
import EditorFormatToolbar from './EditorFormatToolbar.vue'
import { useNoteImages } from './useNoteImages'
import { runFormatCommand, shortcut, type FormatCommand } from '@/utils/editorCommands'
import EditorFindBar from './EditorFindBar.vue'
import EditorOutlinePanel from './EditorOutlinePanel.vue'
import { renderPreviewMarkdown } from '@/utils/markdownPreview'
import { extractMarkdownOutline, type OutlineItem } from '@/utils/markdownOutline'
import { currentHeadingIndex, measureEditorHeadings } from '@/utils/outlinePosition'
import {
  computeMinimalDiff,
  continueListOnEnter,
  indentSelection,
  type TextEditResult,
} from '@/utils/markdownEditing'
import {
  findMatches as findTextMatches,
  replaceAllMatches as replaceAllTextMatches,
  type FindMatch,
} from '@/utils/findReplace'
import type { EditorMode } from '@/types'

const props = withDefaults(
  defineProps<{
    modelValue: string
    mode: EditorMode
    disabled?: boolean
    placeholder?: string
    previewPlaceholder?: string
    ariaLabel?: string
    sessionKey?: string | number
    allowCards?: boolean
    cardBusy?: boolean
    outlineTarget?: HTMLElement | null
    canDockOutline?: boolean
    hideFormatBar?: boolean
    overlayOpen?: boolean
  }>(),
  {
    disabled: false,
    placeholder: '开始记录…\n\n可粘贴截图或拖入图片，用 $…$ 写行内公式，$$…$$ 写独立公式。',
    previewPlaceholder: '预览会显示在这里',
    ariaLabel: 'Markdown 编辑区',
  },
)
const emit = defineEmits<{
  'update:modelValue': [value: string]
  keydown: [event: KeyboardEvent]
  scroll: [event: Event]
  linkClick: [href: string]
  card: [action: SelectionCardAction, selection: EditorSelectionSnapshot]
  cardMenu: [event: MouseEvent]
  dockOutline: []
  outlineJump: []
  closeDockedOutline: []
}>()
const textareaEl = ref<HTMLTextAreaElement | null>(null)
const previewEl = ref<HTMLElement | null>(null)

// E06 预览渲染降频（D10）：split 输入 150ms 防抖，切模式与外部正文变化立即渲染
const PREVIEW_RENDER_DELAY = 150
const rendered = ref('')
let previewTimer: ReturnType<typeof setTimeout> | null = null
const composing = ref(false)
const formatNotice = ref('')
watch(() => props.sessionKey, () => {
  composing.value = false
  formatNotice.value = ''
  closeFind(false)
  closeOutline(false)
})
let lastEmittedValue: string | null = null

function clearPreviewTimer(): void {
  if (previewTimer !== null) {
    clearTimeout(previewTimer)
    previewTimer = null
  }
}

function renderPreviewNow(): void {
  clearPreviewTimer()
  lastEmittedValue = null
  rendered.value = renderPreviewMarkdown(props.modelValue)
}

function schedulePreviewRender(): void {
  clearPreviewTimer()
  previewTimer = setTimeout(() => {
    previewTimer = null
    lastEmittedValue = null
    if (props.mode !== 'split') return
    rendered.value = renderPreviewMarkdown(props.modelValue)
  }, PREVIEW_RENDER_DELAY)
}

if (props.mode !== 'edit') renderPreviewNow()

watch(
  () => props.mode,
  (mode) => {
    clearPreviewTimer()
    lastEmittedValue = null
    if (mode !== 'edit') renderPreviewNow()
  },
)

watch(
  () => props.modelValue,
  (value) => {
    if (props.mode === 'edit') {
      clearPreviewTimer()
      return
    }
    const fromEditor = lastEmittedValue !== null && value === lastEmittedValue
    if (fromEditor) lastEmittedValue = null
    if (props.mode === 'split' && fromEditor) {
      schedulePreviewRender()
    } else {
      // 切笔记、历史恢复、制卡插入、撤销等非直接输入变更立即刷新
      renderPreviewNow()
    }
  },
)

// D3：按 Esc 后下一次 Tab 放行焦点；其它按键、输入、点击或失焦恢复拦截
let tabPassArmed = false
// D13：程序化 execCommand 同步触发的原生 input 不重复 emit，由写回流程统一 emit 一次
let applyingCommand = false

function readEditorValue(el: HTMLTextAreaElement): string {
  return typeof el.value === 'string' ? el.value : props.modelValue
}

function selectionStartOf(el: HTMLTextAreaElement): number {
  return typeof el.selectionStart === 'number' ? el.selectionStart : 0
}

function selectionEndOf(el: HTMLTextAreaElement): number {
  return typeof el.selectionEnd === 'number' ? el.selectionEnd : selectionStartOf(el)
}

function writeSelection(el: HTMLTextAreaElement, start: number, end: number): void {
  if (typeof el.setSelectionRange === 'function') {
    el.setSelectionRange(start, end)
  }
}

function resetTabPass(): void {
  tabPassArmed = false
}

const menu = ref<{ snapshot: EditorSelectionSnapshot, anchor?: Anchor, keyboard: boolean } | null>(null)
let revision = 0
let selectionTimer: ReturnType<typeof setTimeout> | undefined
let dragging = false

function dismissSelection() {
  clearTimeout(selectionTimer)
  selectionTimer = undefined
  if (!menu.value) return
  menu.value = null
  window.removeEventListener?.('resize', dismissSelection)
  window.removeEventListener?.('scroll', dismissSelection, true)
  window.removeEventListener?.('pointerdown', outsideSelection, true)
  window.removeEventListener?.('focusin', outsideSelection, true)
}

function outsideSelection(event: Event) {
  const target = event.target as Element | null
  if (target !== toRaw(textareaEl.value) && !target?.closest?.('.selection-menu, .format-bar')) dismissSelection()
}

function canSelect() {
  return !props.disabled && !props.overlayOpen && props.mode !== 'preview' && !composing.value &&
    !findOpen.value && !outlineOpen.value
}

function showSelection(anchor?: Anchor, keyboard = false) {
  dismissSelection()
  const el = textareaEl.value
  if (!el || !canSelect()) return
  const start = selectionStartOf(el), end = selectionEndOf(el)
  const snapshot: EditorSelectionSnapshot = {
    sessionKey: props.sessionKey, revision, start, end, text: readEditorValue(el).slice(start,end),
    direction: el.selectionDirection ?? 'none', scrollTop: el.scrollTop, scrollLeft: el.scrollLeft,
  }
  if (!validSelection(snapshot, readEditorValue(el), props.sessionKey, revision)) {
    if (keyboard) formatNotice.value = '请先在正文中选择文字'
    return
  }
  formatNotice.value = ''
  menu.value = { snapshot, anchor, keyboard }
  window.addEventListener?.('resize', dismissSelection)
  window.addEventListener?.('scroll', dismissSelection, true)
  window.addEventListener?.('pointerdown', outsideSelection, true)
  window.addEventListener?.('focusin', outsideSelection, true)
}

function pointerSelection(e: MouseEvent) {
  dragging = false
  showSelection({ x:e.clientX, y:e.clientY })
}

function keySelection(event: KeyboardEvent) {
  if (dragging || event.isComposing || !canSelect() || event.key === 'Escape') return
  if (!event.shiftKey && event.key !== 'Shift' && !((event.ctrlKey || event.metaKey) && event.key?.toLowerCase() === 'a')) return
  dismissSelection()
  selectionTimer = setTimeout(() => showSelection(), 100)
}

function restoreSelection() {
  const el = textareaEl.value
  const saved = menu.value?.snapshot
  dismissSelection()
  if (!el || !saved || !canSelect() || saved.start !== selectionStartOf(el) || saved.end !== selectionEndOf(el) ||
      !validSelection(saved, readEditorValue(el), props.sessionKey, revision)) {
    formatNotice.value = '选区已变化，请重新选择文字'
    return
  }
  el.focus?.({preventScroll:true})
  el.setSelectionRange?.(saved.start,saved.end,saved.direction)
  el.scrollTop = saved.scrollTop
  el.scrollLeft = saved.scrollLeft
  return saved
}

function selectionFormat(command: FormatCommand) {
  if (restoreSelection()) format(command)
}

function selectionCard(action: SelectionCardAction) {
  const saved = restoreSelection()
  if (saved && props.allowCards) emit('card',action,saved)
}

function onInput(event: Event) {
  dismissSelection()
  tabPassArmed = false
  formatNotice.value = ''
  if (applyingCommand) return
  const value = (event.target as HTMLTextAreaElement).value
  lastEmittedValue = value
  emit('update:modelValue', value)
}

function applyEditResult(result: TextEditResult | null, el: HTMLTextAreaElement): void {
  if (!result) return

  // insertText 作用于当前焦点。查找条仍有焦点时直接写正文，避免把差异文本插入查找或替换框。
  if (
    typeof document !== 'undefined' &&
    document.activeElement === toRaw(el) &&
    typeof document.execCommand === 'function' &&
    typeof el.setSelectionRange === 'function'
  ) {
    const diff = computeMinimalDiff(readEditorValue(el), result.content)
    let succeeded = false
    applyingCommand = true
    try {
      el.setSelectionRange(diff.start, diff.end)
      succeeded = document.execCommand('insertText', false, diff.inserted) === true
    } catch {
      succeeded = false
    } finally {
      applyingCommand = false
    }

    if (succeeded && readEditorValue(el) === result.content) {
      writeSelection(el, result.selectionStart, result.selectionEnd)
      lastEmittedValue = result.content
      emit('update:modelValue', result.content)
      return
    }
  }

  // 回退：直接改值并恢复选区，再 emit('update:modelValue') 进入既有草稿流
  if (readEditorValue(el) !== result.content) {
    el.value = result.content
  }
  writeSelection(el, result.selectionStart, result.selectionEnd)
  lastEmittedValue = result.content
  emit('update:modelValue', result.content)
}

const { imageHover, insertImages, pasteImage, dragImages, dropImages } = useNoteImages(
  textareaEl, formatNotice,
  () => !props.disabled && !props.overlayOpen && props.mode !== 'preview' && !composing.value,
  () => props.sessionKey,
  (result, el) => { dismissSelection(); applyEditResult(result, el) },
)

function format(command: FormatCommand, event?: KeyboardEvent) {
  const el = textareaEl.value
  if (!el || props.disabled || composing.value || props.mode === 'preview') return
  dismissSelection()
  const direction = el.selectionDirection
  const result = runFormatCommand(readEditorValue(el), selectionStartOf(el), selectionEndOf(el), command)
  if (!result) {
    if (!event) formatNotice.value = '此处不能应用该格式，请检查选区、缩进或代码围栏'
    return
  }
  event?.preventDefault()
  formatNotice.value = ''
  if (!event) el.focus?.({ preventScroll: true })
  applyEditResult(result, el)
  if (direction === 'backward' && result.selectionStart !== result.selectionEnd) {
    el.setSelectionRange?.(result.selectionStart, result.selectionEnd, direction)
  }
}

function handleCommandKeydown(event: KeyboardEvent): void {
  const el = textareaEl.value
  if (!el) return
  const value = readEditorValue(el)
  const start = selectionStartOf(el)
  const end = selectionEndOf(el)

  let result: TextEditResult | null = null
  if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey) {
    const command = shortcut(event.key)
    if (command) format(command, event)
    return
  } else if (
    event.key === 'Enter' &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.altKey &&
    !event.shiftKey
  ) {
    result = continueListOnEnter(value, start, end)
  }

  if (!result) return
  event.preventDefault()
  applyEditResult(result, el)
}

// ---------- E03 查找替换（D6：纯文本、不重叠、默认不区分大小写、100ms 防抖） ----------
const FIND_DEBOUNCE_DELAY = 100

const findOpen = ref(false)
const findQuery = ref('')
const findReplacement = ref('')
const findCaseSensitive = ref(false)
const findMatches = ref<FindMatch[]>([])
const findActiveIndex = ref(-1)
const findNotice = ref('')
const findBarRef = ref<InstanceType<typeof EditorFindBar> | null>(null)
let savedFindSelection: { start: number; end: number } | null = null
let findTimer: ReturnType<typeof setTimeout> | null = null

function clampOffset(value: number, length: number): number {
  return Math.min(Math.max(Number.isFinite(value) ? value : 0, 0), length)
}

function clearFindTimer(): void {
  if (findTimer !== null) {
    clearTimeout(findTimer)
    findTimer = null
  }
}

function currentSource(): string {
  return textareaEl.value ? readEditorValue(textareaEl.value) : props.modelValue
}

function recomputeFindMatches(): void {
  findMatches.value = findQuery.value
    ? findTextMatches(currentSource(), findQuery.value, findCaseSensitive.value)
    : []
}

function readLineHeight(el: HTMLTextAreaElement): number | null {
  if (typeof window === 'undefined' || typeof window.getComputedStyle !== 'function') return null
  try {
    const style = window.getComputedStyle(el)
    const lineHeight = Number.parseFloat(style?.lineHeight ?? '')
    return Number.isFinite(lineHeight) && lineHeight > 0 ? lineHeight : null
  } catch {
    return null
  }
}

/** 让 offset 所在行在 textarea 可视区域内；无布局信息时退化为比例滚动 */
function scrollTextareaToOffset(el: HTMLTextAreaElement, offset: number, measuredTop?: number): void {
  if (typeof el.scrollTop !== 'number') return
  const value = readEditorValue(el)
  const target = clampOffset(offset, value.length)
  const clientHeight = typeof el.clientHeight === 'number' ? el.clientHeight : 0
  const scrollHeight = typeof el.scrollHeight === 'number' ? el.scrollHeight : 0
  const maxScroll = Math.max(0, scrollHeight - clientHeight)
  const lineHeight = readLineHeight(el)

  let lineTop: number
  if (lineHeight !== null) {
    if (measuredTop !== undefined) {
      lineTop = measuredTop
    } else {
      let line = 0
      for (let index = 0; index < target; index += 1) {
        if (value[index] === '\n') line += 1
      }
      lineTop = line * lineHeight
    }
    const viewTop = el.scrollTop
    if (
      clientHeight > 0 &&
      lineTop >= viewTop &&
      lineTop + lineHeight <= viewTop + clientHeight
    ) {
      return
    }
    const desired = Math.max(0, lineTop - clientHeight / 3)
    el.scrollTop = maxScroll > 0 ? Math.min(maxScroll, desired) : desired
    return
  }

  lineTop = value.length > 0 ? (target / value.length) * scrollHeight : 0
  const viewTop = el.scrollTop
  if (
    clientHeight > 0 &&
    lineTop >= viewTop &&
    lineTop <= viewTop + clientHeight
  ) {
    return
  }
  const desired = Math.max(0, lineTop - clientHeight / 3)
  el.scrollTop = maxScroll > 0 ? Math.min(maxScroll, desired) : desired
}

/** 在 textarea 中选中当前匹配（不改变焦点，避免把焦点从查找输入框抢走） */
function highlightMatchAt(index: number): void {
  const el = textareaEl.value
  const match = findMatches.value[index]
  if (!el || !match) return
  const length = readEditorValue(el).length
  const start = clampOffset(match.start, length)
  const end = clampOffset(Math.max(start, match.end), length)
  writeSelection(el, start, end)
  scrollTextareaToOffset(el, start)
}

function selectMatchFromAnchor(anchor: number): void {
  const list = findMatches.value
  if (list.length === 0) {
    findActiveIndex.value = -1
    return
  }
  const found = list.findIndex((match) => match.start >= anchor)
  const index = found === -1 ? 0 : found
  findActiveIndex.value = index
  highlightMatchAt(index)
}

function openFind(): void {
  if (props.disabled) return
  tabPassArmed = false
  if (!findOpen.value) {
    const el = textareaEl.value
    savedFindSelection = el
      ? { start: selectionStartOf(el), end: selectionEndOf(el) }
      : { start: 0, end: 0 }
    findOpen.value = true
    findNotice.value = ''
    clearFindTimer()
    recomputeFindMatches()
    selectMatchFromAnchor(savedFindSelection.end)
  }
  void nextTick(() => {
    findBarRef.value?.focusInput()
  })
}

function closeFind(restoreFocus = true): void {
  if (!findOpen.value) return
  clearFindTimer()
  findOpen.value = false
  findQuery.value = ''
  findReplacement.value = ''
  findCaseSensitive.value = false
  findMatches.value = []
  findActiveIndex.value = -1
  findNotice.value = ''
  const saved = savedFindSelection
  savedFindSelection = null

  if (restoreFocus) {
    const el = textareaEl.value
    if (el) {
      if (typeof el.focus === 'function') el.focus()
      if (saved) {
        const length = readEditorValue(el).length
        const start = clampOffset(saved.start, length)
        writeSelection(el, start, clampOffset(Math.max(start, saved.end), length))
      }
    }
  }
}

function moveFind(delta: number): void {
  if (!findOpen.value) return
  findNotice.value = ''
  clearFindTimer()
  recomputeFindMatches()
  const count = findMatches.value.length
  if (count === 0) {
    findActiveIndex.value = -1
    return
  }
  const next =
    findActiveIndex.value < 0
      ? delta > 0
        ? 0
        : count - 1
      : (findActiveIndex.value + delta + count) % count
  findActiveIndex.value = next
  highlightMatchAt(next)
}

function replaceCurrentMatch(): void {
  const el = textareaEl.value
  if (!el || props.disabled || !findQuery.value) return
  clearFindTimer()
  recomputeFindMatches()
  const list = findMatches.value
  if (list.length === 0) {
    findActiveIndex.value = -1
    return
  }
  const index =
    findActiveIndex.value < 0 || findActiveIndex.value >= list.length
      ? 0
      : findActiveIndex.value
  const match = list[index]
  const value = readEditorValue(el)
  const start = clampOffset(match.start, value.length)
  const end = clampOffset(Math.max(start, match.end), value.length)
  const replacement = findReplacement.value
  const content = value.slice(0, start) + replacement + value.slice(end)

  const nextMatches = findTextMatches(
    content,
    findQuery.value,
    findCaseSensitive.value,
  )
  const advanceFrom = start + replacement.length
  let nextIndex = nextMatches.findIndex((item) => item.start >= advanceFrom)
  if (nextIndex === -1 && nextMatches.length > 0) nextIndex = 0
  const nextSelection =
    nextIndex >= 0
      ? { start: nextMatches[nextIndex].start, end: nextMatches[nextIndex].end }
      : { start: advanceFrom, end: advanceFrom }

  findNotice.value = ''
  findMatches.value = nextMatches
  findActiveIndex.value = nextIndex
  applyEditResult(
    {
      content,
      selectionStart: nextSelection.start,
      selectionEnd: nextSelection.end,
    },
    el,
  )
  scrollTextareaToOffset(el, nextSelection.start)
  // 最后一项替换后按钮会被禁用，先把焦点留在查找条内，Esc 才能还原选区。
  if (!nextMatches.length) findBarRef.value?.focusInput()
}

function replaceAllInNote(): void {
  const el = textareaEl.value
  if (!el || props.disabled || !findQuery.value) return
  clearFindTimer()
  const value = readEditorValue(el)
  const { content, count } = replaceAllTextMatches(
    value,
    findQuery.value,
    findReplacement.value,
    findCaseSensitive.value,
  )
  findNotice.value = `已替换 ${count} 处`
  if (count === 0) {
    findMatches.value = []
    findActiveIndex.value = -1
    return
  }
  const length = content.length
  const start = clampOffset(selectionStartOf(el), length)
  const end = clampOffset(Math.max(start, selectionEndOf(el)), length)
  findMatches.value = findTextMatches(
    content,
    findQuery.value,
    findCaseSensitive.value,
  )
  findActiveIndex.value = findMatches.value.length > 0 ? 0 : -1
  applyEditResult(
    { content, selectionStart: start, selectionEnd: end },
    el,
  )
  if (!findMatches.value.length) findBarRef.value?.focusInput()
}

watch([findQuery, findCaseSensitive], () => {
  if (!findOpen.value) return
  findNotice.value = ''
  clearFindTimer()
  findTimer = setTimeout(() => {
    findTimer = null
    if (!findOpen.value) return
    recomputeFindMatches()
    const el = textareaEl.value
    const anchor = el ? selectionEndOf(el) : (savedFindSelection?.end ?? 0)
    selectMatchFromAnchor(anchor)
  }, FIND_DEBOUNCE_DELAY)
})

// 正文外部修改（制卡、历史恢复、导入或继续输入）后重算匹配并收敛索引，不抢占焦点与光标
watch(
  () => props.modelValue,
  () => {
    if (!findOpen.value) return
    clearFindTimer()
    findTimer = setTimeout(() => {
      findTimer = null
      if (!findOpen.value) return
      recomputeFindMatches()
      const count = findMatches.value.length
      const el = textareaEl.value
      if (el) {
        const length = readEditorValue(el).length
        const start = selectionStartOf(el)
        const end = selectionEndOf(el)
        if (start > length || end > length) {
          const nextStart = clampOffset(start, length)
          writeSelection(el, nextStart, clampOffset(Math.max(nextStart, end), length))
        }
      }
      if (count === 0 || findActiveIndex.value < 0) {
        findActiveIndex.value = -1
      } else if (findActiveIndex.value >= count) {
        findActiveIndex.value = count - 1
      }
    }, FIND_DEBOUNCE_DELAY)
  },
)

// ---------- E04 大纲与标题跳转（D7：Markdown-it token 顺序与预览标题按序对应） ----------
const OUTLINE_REFRESH_DELAY = 150
const OUTLINE_HOVER_DELAY = 160
const OUTLINE_LEAVE_DELAY = 200

const outlineOpen = ref(false)
// 仅浮动目录占用编辑器的 Esc 和选区状态。侧栏与它共用解析、测量、定位。
const trackingOutline = computed(() => outlineOpen.value || !!props.outlineTarget)
const outlineItems = ref<OutlineItem[]>([])
const activeOutlineIndex = ref(-1)
let headingTops: number[] = []
let measuredWidth = 0
let measuredHeight = 0
let outlineJump: { index: number; scrollTop: number } | null = null
const outlineDock = ref<HTMLElement | null>(null)
const outlineToggleEl = ref<HTMLButtonElement | null>(null)
const outlinePanel = ref<InstanceType<typeof EditorOutlinePanel> | null>(null)
let hoverOnly = false
let hoverTimer: ReturnType<typeof setTimeout> | null = null
let outlineTimer: ReturnType<typeof setTimeout> | null = null

function clearHoverTimer(): void {
  if (hoverTimer !== null) clearTimeout(hoverTimer)
  hoverTimer = null
}

function onOutlineEnter(event: PointerEvent): void {
  if (event.pointerType !== 'mouse' || event.buttons || props.disabled) return
  clearHoverTimer()
  if (outlineOpen.value) return
  hoverTimer = setTimeout(() => openOutline(true), OUTLINE_HOVER_DELAY)
}

function onOutlineLeave(): void {
  clearHoverTimer()
  if (hoverOnly) hoverTimer = setTimeout(() => closeOutline(false), OUTLINE_LEAVE_DELAY)
}

function clearOutlineTimer(): void {
  if (outlineTimer !== null) {
    clearTimeout(outlineTimer)
    outlineTimer = null
  }
}

function refreshOutline(): void {
  outlineItems.value = extractMarkdownOutline(props.modelValue)
  measureOutline()
}

function previewHeadingTop(container: HTMLElement, heading: HTMLElement): number {
  if (container.getBoundingClientRect && heading.getBoundingClientRect) {
    return heading.getBoundingClientRect().top - container.getBoundingClientRect().top + (container.scrollTop || 0)
  }
  return heading.offsetTop
}

function outlinePane(): HTMLElement | null {
  return props.mode === 'preview' ? previewEl.value : textareaEl.value
}

function measureOutline(): void {
  const pane = outlinePane()
  if (!pane) return
  measuredWidth = pane.clientWidth
  measuredHeight = pane.scrollHeight
  if (props.mode === 'preview') {
    const headings = pane.querySelectorAll?.<HTMLElement>('h1, h2, h3, h4, h5, h6') ?? []
    headingTops = Array.from(headings, (heading) => previewHeadingTop(pane, heading))
  } else {
    const editor = textareaEl.value!
    headingTops = measureEditorHeadings(editor, outlineItems.value, readLineHeight(editor) ?? 0)
  }
  updateOutlinePosition(pane)
}

function updateOutlinePosition(pane: HTMLElement): void {
  // 跳转后标题可能位于视口中部，实际滚动前保留用户选中的条目。
  if (outlineJump && outlineJump.scrollTop !== pane.scrollTop) outlineJump = null
  if (!trackingOutline.value) return
  const index = outlineJump?.index ?? currentHeadingIndex(pane, headingTops)
  activeOutlineIndex.value = Math.min(index, outlineItems.value.length - 1)
}

function onPaneScroll(source: 'editor' | 'preview', event: Event): void {
  dismissSelection()
  if (source === 'editor') emit('scroll', event)
  if ((source === 'preview') !== (props.mode === 'preview')) return
  if ((!trackingOutline.value && !outlineJump) || outlineTimer !== null) return
  const pane = outlinePane()
  if (!pane) return
  if (trackingOutline.value && (pane.clientWidth !== measuredWidth || pane.scrollHeight !== measuredHeight)) {
    measureOutline()
  } else {
    updateOutlinePosition(pane)
  }
}

function containsNode(ancestor: unknown, target: unknown): boolean {
  if (!ancestor || !target) return false
  const rawAncestor = toRaw(ancestor)
  let current: unknown = target
  const seen = new Set<unknown>()
  while (current && !seen.has(current)) {
    seen.add(current)
    if (current === rawAncestor || toRaw(current) === rawAncestor) return true
    const rawCurrent = toRaw(current) as { parentNode?: unknown; parent?: unknown }
    current = rawCurrent.parentNode ?? rawCurrent.parent ?? null
  }
  return false
}

function onDocumentMousedown(event: Event): void {
  if (!outlineOpen.value || containsNode(outlineDock.value, event.target)) return
  // 外部点击关闭面板，焦点交给被点击目标自然处理
  closeOutline(false)
}

function onOutlineEscape(event: KeyboardEvent): void {
  if (!outlineOpen.value || event.key !== 'Escape' || event.isComposing || event.defaultPrevented) return
  // 悬停时键盘焦点可能还在预览区外，关闭时不抢走原有焦点。
  closeOutline(false)
}

function bindOutlineListeners(bind: boolean): void {
  if (typeof document === 'undefined' || typeof document.addEventListener !== 'function') return
  if (bind) {
    document.addEventListener('mousedown', onDocumentMousedown)
    document.addEventListener('keydown', onOutlineEscape)
  } else if (typeof document.removeEventListener === 'function') {
    document.removeEventListener('mousedown', onDocumentMousedown)
    document.removeEventListener('keydown', onOutlineEscape)
  }
}

function openOutline(fromHover = false): void {
  clearHoverTimer()
  if (props.disabled || props.outlineTarget) return
  hoverOnly = fromHover
  if (!fromHover) tabPassArmed = false
  if (outlineOpen.value) return
  clearOutlineTimer()
  outlineOpen.value = true
  refreshOutline()
  bindOutlineListeners(true)
  // 入口展开后隐藏。用键盘或点击打开时把焦点交给面板，悬停时保留原焦点。
  if (!fromHover && typeof document !== 'undefined' && document.activeElement === outlineToggleEl.value) {
    void nextTick(() => outlinePanel.value?.root?.focus?.({ preventScroll: true }))
  }
}

function closeOutline(restoreFocus = true): void {
  clearHoverTimer()
  hoverOnly = false
  if (!outlineOpen.value) return
  clearOutlineTimer()
  bindOutlineListeners(false)
  outlineOpen.value = false
  outlineItems.value = []
  headingTops = []
  activeOutlineIndex.value = -1

  if (restoreFocus) {
    const el = textareaEl.value
    if (props.mode !== 'preview' && el && typeof el.focus === 'function') {
      el.focus({ preventScroll: true })
    } else {
      const toggle = outlineToggleEl.value
      if (toggle && typeof toggle.focus === 'function') {
        void nextTick(() => {
          if (!outlineOpen.value) toggle.focus({ preventScroll: true })
        })
      } else if (el && typeof el.focus === 'function') {
        el.focus()
      }
    }
  }
}

function lineStartOffset(value: string, line: number): number {
  const targetLine = Number.isFinite(line) ? Math.max(0, Math.floor(line)) : 0
  let offset = 0
  for (let index = 0; index < targetLine; index += 1) {
    const nextBreak = value.indexOf('\n', offset)
    if (nextBreak === -1) return value.length
    offset = nextBreak + 1
  }
  return offset
}

function onOutlineSelect(item: OutlineItem, index: number): void {
  if (props.disabled) return
  if (outlineTimer !== null) {
    clearOutlineTimer()
    refreshOutline()
    const current = outlineItems.value[index]
    if (!current || current.text !== item.text || current.level !== item.level) return
    item = current
  }
  if (props.mode === 'preview') {
    const container = previewEl.value
    if (!container || typeof container.querySelectorAll !== 'function') return
    const headings = container.querySelectorAll('h1, h2, h3, h4, h5, h6')
    const heading = headings?.[index] as HTMLElement | undefined
    if (!heading) return

    const top = previewHeadingTop(container, heading)
    if (!Number.isFinite(top) || typeof container.scrollTop !== 'number') return
    container.scrollTop = Math.max(0, top)
  } else {
    const el = textareaEl.value
    if (!el) return
    tabPassArmed = false
    const offset = lineStartOffset(readEditorValue(el), item.line)
    if (typeof el.focus === 'function') el.focus()
    writeSelection(el, offset, offset)
    scrollTextareaToOffset(el, offset, headingTops[index])
  }
  activeOutlineIndex.value = index
  outlineJump = { index, scrollTop: outlinePane()!.scrollTop }
  if (props.outlineTarget) emit('outlineJump')
}

watch(() => props.mode, () => {
  outlineJump = null
  if (trackingOutline.value) measureOutline()
}, { flush: 'post' })

function syncDockedOutline() {
  clearOutlineTimer()
  closeOutline(false)
  outlineJump = null
  if (props.outlineTarget && !props.disabled) refreshOutline()
  else {
    outlineItems.value = []
    activeOutlineIndex.value = -1
    headingTops = []
  }
}

onMounted(() => { if (props.outlineTarget) syncDockedOutline() })
watch(() => props.outlineTarget, syncDockedOutline, { flush: 'post' })
watch([() => props.sessionKey, () => props.disabled], () => {
  if (props.outlineTarget) syncDockedOutline()
}, { flush: 'post' })

watch(
  () => props.modelValue,
  () => {
    outlineJump = null
    if (!trackingOutline.value || props.disabled) return
    clearOutlineTimer()
    outlineTimer = setTimeout(() => {
      outlineTimer = null
      if (!trackingOutline.value || props.disabled) return
      refreshOutline()
    }, OUTLINE_REFRESH_DELAY)
  },
)

watch(
  () => props.disabled,
  (disabled) => {
    if (disabled) {
      closeFind(false)
      closeOutline(false)
    }
  },
)

onBeforeUnmount(() => {
  clearFindTimer()
  clearHoverTimer()
  clearOutlineTimer()
  clearPreviewTimer()
  bindOutlineListeners(false)
})

watch(() => props.modelValue, () => { revision++; dismissSelection() }, { flush: 'sync' })
watch(() => [props.sessionKey, props.mode, props.disabled, props.overlayOpen, composing.value, findOpen.value, outlineOpen.value], () => {
  dragging = false
  dismissSelection()
})
onBeforeUnmount(dismissSelection)

function onTextareaKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && menu.value && !event.isComposing) {
    event.preventDefault()
    event.stopPropagation()
    restoreSelection()
    tabPassArmed = true
    return
  }
  if (event.key !== 'Tab') dismissSelection()
  if (!event.isComposing && !composing.value && !props.disabled) {
    if (
      (event.ctrlKey || event.metaKey) &&
      !event.altKey &&
      event.key.toLowerCase() === 'f'
    ) {
      event.preventDefault()
      tabPassArmed = false
      openFind()
    } else if (event.key === 'Escape') {
      tabPassArmed = false
      if (findOpen.value) {
        // 查找条打开时 Esc 优先关闭查找条（D3）
        event.preventDefault()
        event.stopPropagation()
        closeFind(true)
      } else if (outlineOpen.value) {
        event.preventDefault()
        event.stopPropagation()
        closeOutline(true)
      } else {
        // 查找条与目录均未打开时仅设置 Tab 放行标志，不阻止冒泡
        tabPassArmed = true
      }
    } else if (
      event.key === 'Tab' &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey
    ) {
      if (tabPassArmed) {
        tabPassArmed = false
      } else {
        tabPassArmed = false
        event.preventDefault()
        const el = textareaEl.value
        if (el) {
          applyEditResult(
            indentSelection(
              readEditorValue(el),
              selectionStartOf(el),
              selectionEndOf(el),
              event.shiftKey,
            ),
            el,
          )
        }
      }
    } else {
      tabPassArmed = false
      handleCommandKeydown(event)
    }
  }

  // Ctrl/Cmd+S 等透传给父级；未拦截的按键保持原生行为与冒泡（如全局 Ctrl/Cmd+K）
  emit('keydown', event)
}

function onPreviewClick(event: MouseEvent) {
  const target = event.target as Element | null
  const anchor =
    target && typeof target.closest === 'function' ? target.closest('a') : null
  const href = anchor?.getAttribute('href') || ''
  if (!href.startsWith('material://')) return
  event.preventDefault()
  emit('linkClick', href)
}
defineExpose({
  applyTemplate(result: TextEditResult) {
    const el = textareaEl.value
    if (!el || props.disabled || props.modelValue.trim() || readEditorValue(el).trim()) return false
    el.focus()
    applyEditResult(result, el)
    return true
  },
  openFind,
  closeFind,
  openOutline,
  closeOutline,
  get textarea() {
    return textareaEl.value
  },
  get preview() {
    return previewEl.value
  },
})
</script>

<template>
  <div class="editor-shell" :class="{ 'has-docked-outline': outlineTarget }">
    <Teleport v-if="outlineTarget" :to="outlineTarget">
      <EditorOutlinePanel
        embedded
        :items="outlineItems"
        :active-index="activeOutlineIndex"
        @select="onOutlineSelect"
        @close="emit('closeDockedOutline')"
      />
    </Teleport>
    <div
      v-else
      ref="outlineDock"
      class="outline-dock"
      @pointerenter="onOutlineEnter"
      @pointerleave="onOutlineLeave"
    >
      <button
        v-show="!outlineOpen"
        ref="outlineToggleEl"
        type="button"
        class="outline-toggle"
        :disabled="disabled"
        aria-label="目录"
        title="文章目录"
        :aria-expanded="outlineOpen"
        @pointerdown="clearHoverTimer"
        @click="openOutline()"
      >
        <span v-for="line in 5" :key="line" class="outline-stroke" aria-hidden="true" />
      </button>
      <EditorOutlinePanel
        v-if="outlineOpen"
        ref="outlinePanel"
        class="editor-outline-float"
        tabindex="-1"
        :can-dock="canDockOutline"
        @dock="emit('dockOutline')"
        :items="outlineItems"
        :active-index="activeOutlineIndex"
        @select="onOutlineSelect"
        @close="closeOutline(true)"
      />
    </div>
    <div class="note-panes" :class="`note-panes--${mode}`">
      <div v-show="mode !== 'preview'" class="note-pane note-pane--editor">
        <EditorFormatToolbar v-if="mode !== 'preview' && !hideFormatBar" :disabled="disabled || composing"
          @format="format" @find="openFind" @image="insertImages()">
          <button type="button" class="selection-trigger" aria-label="选区操作" title="选区操作"
            :disabled="disabled || composing" @mousedown.prevent @click="showSelection(undefined, true)">
            <AppIcon name="selection" :size="17" />
          </button>
          <button v-if="allowCards" type="button" class="selection-trigger card-trigger"
            aria-label="制卡" title="制卡" aria-haspopup="menu" aria-expanded="false"
            :disabled="disabled || composing || cardBusy" @mousedown.prevent
            @click="dismissSelection(); emit('cardMenu', $event)">
            <AppIcon name="cards" :size="16" />
            <span>制卡</span>
            <AppIcon name="chevron-right" :size="11" class="card-arrow" />
          </button>
        </EditorFormatToolbar>
        <span v-if="formatNotice" class="format-notice" role="status">{{ formatNotice }}</span>
        <EditorFindBar
          v-if="findOpen"
          ref="findBarRef"
          :query="findQuery"
          :replacement="findReplacement"
          :case-sensitive="findCaseSensitive"
          :match-count="findMatches.length"
          :active-index="findActiveIndex"
          :notice="findNotice"
          @update:query="findQuery = $event"
          @update:replacement="findReplacement = $event"
          @update:case-sensitive="findCaseSensitive = $event"
          @previous="moveFind(-1)"
          @next="moveFind(1)"
          @replace-current="replaceCurrentMatch"
          @replace-all="replaceAllInNote"
          @close="closeFind(true)"
        />
        <div class="note-pane__inner">
          <EditorSelectionMenu v-if="menu" :anchor="menu.anchor" :keyboard="menu.keyboard"
            :cards="!!allowCards" :multiline="menu.snapshot.text.includes('\n')"
            @format="selectionFormat" @card="selectionCard" @close="restoreSelection" />
          <textarea
            ref="textareaEl"
            class="note-textarea"
            :class="{ 'is-image-drop': imageHover }"
            :disabled="disabled"
            :value="modelValue"
            :aria-label="ariaLabel"
            :placeholder="placeholder"
            spellcheck="false"
            @compositionstart="composing = true"
            @compositionend="composing = false"
            @input="onInput"
            @paste="pasteImage"
            @dragover="dragImages"
            @dragleave="imageHover = false"
            @drop="dropImages"
            @keydown="onTextareaKeydown"
            @keyup="keySelection"
            @pointerdown="dragging = true; dismissSelection()"
            @pointerup="pointerSelection"
            @pointercancel="dragging = false; dismissSelection()"
            @dblclick="pointerSelection"
            @select="menu && (menu.snapshot.start !== selectionStartOf(textareaEl!) || menu.snapshot.end !== selectionEndOf(textareaEl!)) && dismissSelection()"
            @click="resetTabPass"
            @blur="resetTabPass"
            @scroll="onPaneScroll('editor', $event)"
          />
        </div>
      </div>
      <div v-show="mode !== 'edit'" class="note-pane note-pane--preview">
        <div ref="previewEl" class="note-pane__inner" @scroll="onPaneScroll('preview', $event)">
          <article
            v-if="mode !== 'edit' && modelValue.trim()"
            class="markdown-body preview-body"
            v-html="rendered"
            @click="onPreviewClick"
          />
          <p v-else class="preview-placeholder">{{ previewPlaceholder }}</p>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.card-trigger { margin-left: auto; white-space: nowrap; }
.card-arrow { transform: rotate(90deg); }
@container (max-width: 365px) { .card-trigger span, .card-arrow { display: none; } }
.format-notice { color: var(--color-text-secondary); font-size: 12px; padding: 0 20px 4px; }
.editor-shell {
  --outline-gutter: 40px;
  position: relative;
  display: flex;
  flex: 1;
  min-height: 0;
  flex-direction: column;
}
.editor-shell.has-docked-outline { --outline-gutter: 28px; }
.outline-dock {
  position: absolute;
  inset: clamp(8px, 7%, 40px) 10px 10px 10px;
  z-index: 1;
  display: flex;
  flex-direction: row-reverse;
  align-items: flex-start;
  pointer-events: none;
}
.outline-toggle {
  display: flex;
  flex: 0 0 26px;
  flex-direction: column;
  align-items: flex-end;
  gap: 7px;
  padding: 10px 5px;
  color: var(--color-text-muted);
  background: transparent;
  border: none;
  border-radius: 7px;
  pointer-events: auto;
  transition: color var(--transition-fast), background-color var(--transition-fast);
}
.outline-stroke {
  width: 16px;
  height: 2px;
  border-radius: 2px;
  background: currentColor;
  opacity: 0.75;
}
.outline-stroke:nth-child(2),
.outline-stroke:nth-child(5) {
  width: 11px;
}
.outline-stroke:nth-child(3) {
  width: 7px;
}
.outline-toggle:hover:not(:disabled),
.outline-toggle:focus-visible {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
}
.outline-toggle:disabled {
  visibility: hidden;
}
.editor-outline-float {
  pointer-events: auto;
  width: 280px;
  min-width: 0;
  /* 13 行标题加上下留白与边框，居中时首尾不露出半行文字。 */
  max-height: min(100%, 404px);
}
.note-panes {
  display: flex;
  flex: 1;
  min-height: 0;
}
.note-pane {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
}
.note-panes--split .note-pane--preview {
  border-left: 1px solid var(--color-border);
}
.note-pane__inner {
  flex: 1;
  min-height: 0;
}
.note-pane--editor .note-pane__inner {
  position: relative;
  display: flex;
  justify-content: center;
}
.note-panes--edit .note-pane__inner,
.note-panes--preview .note-pane__inner,
.note-panes--edit .format-wrap,
.note-panes--edit .editor-find-bar {
  width: 100%;
  max-width: var(--writing-width, none);
  margin-inline: auto;
}
.note-textarea {
  flex: 1;
  width: 100%;
  max-width: 880px;
  height: 100%;
  padding: 4px 28px 96px;
  overflow-y: auto;
  color: var(--color-text);
  font-family: var(--font-mono);
  font-size: var(--font-reading);
  line-height: var(--leading-reading);
  tab-size: 2;
  background: transparent;
  border: none;
  outline: none;
  resize: none;
}
.note-textarea.is-image-drop {
  outline: 2px dashed var(--color-accent);
  outline-offset: -5px;
  background: var(--color-accent-soft);
}
.note-textarea::placeholder {
  color: var(--color-text-muted);
}
.note-panes--edit .note-textarea,
.note-panes--edit .editor-find-bar {
  padding-right: var(--outline-gutter);
}
.note-pane--preview .note-pane__inner {
  padding: 18px var(--outline-gutter) 72px var(--writing-inset, 30px);
  overflow-y: auto;
}
.preview-body {
  font-size: var(--font-reading);
  line-height: var(--leading-reading);
  max-width: 780px;
  margin: 0 auto;
}
.preview-placeholder {
  padding: 32px 0;
  color: var(--color-text-muted);
  font-size: 12.5px;
  text-align: center;
}
@container (max-width: 620px) {
  .note-panes--split {
    flex-direction: column;
  }
  .note-panes--split .note-pane--preview {
    border-top: 1px solid var(--color-border);
    border-left: none;
  }
  .note-textarea {
    padding: 6px var(--outline-gutter) 48px 20px;
  }
  .editor-find-bar {
    padding-right: var(--outline-gutter);
  }
  .note-pane--preview .note-pane__inner {
    padding: 16px var(--outline-gutter) 40px 20px;
  }
}
</style>
