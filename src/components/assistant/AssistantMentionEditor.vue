<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { ICON_PATHS } from '@/components/common/icons'
import type {
  ChatMentionDraft,
  ChatMentionInput,
  ChatMode,
} from '@/types/assistant'
import {
  computeMentionOffsets,
  MAX_CHAT_MENTIONS,
  normalizeMentionTitle,
  type MentionPart,
} from '@/utils/assistantMentions'
import {
  buildQuickPromptSerialization,
  editorPartsFromSerialized,
  editorTokenBadgeLabel,
  editorTokenRole,
  editorTokenRoleLabel,
  findMentionQueryForParts,
  plainTextFromClipboard,
  removeAdjacentMention,
  sequenceToPlainText,
  serializeEditorSequence,
  type EditorSequenceNode,
  type MentionInsertResult,
  type MentionQueryInfo,
} from '@/utils/assistantMentionEditor'
import { replaceMentionQueryWithToken } from '@/utils/assistantMentionPicker'

const props = withDefaults(
  defineProps<{
    modelValue: string
    mentions?: ChatMentionInput[]
    mode: ChatMode
    disabled?: boolean
    invalid?: boolean
    describedBy?: string
    ariaExpanded?: boolean
    ariaControls?: string
    ariaActivedescendant?: string
    pickerOpen?: boolean
  }>(),
  {
    mentions: () => [],
    disabled: false,
    invalid: false,
    describedBy: undefined,
    ariaExpanded: false,
    ariaControls: undefined,
    ariaActivedescendant: undefined,
    pickerOpen: false,
  },
)

const emit = defineEmits<{
  'update:modelValue': [value: string]
  'update:mentions': [value: ChatMentionInput[]]
  send: []
  'open-picker': [query: MentionQueryInfo]
  'close-picker': []
  'picker-move': [delta: number]
  'picker-confirm': []
  'picker-close': []
}>()

interface SerializedDraft {
  content: string
  mentions: ChatMentionInput[]
}

interface EditorHistoryEntry extends SerializedDraft {
  caretOffset: number | null
}

interface CommitOptions {
  emit?: boolean
  caret?: number | 'end' | null
  recordHistory?: boolean
  resetHistory?: boolean
}

interface CaretSegment {
  node: Node
  kind: 'text' | 'break' | 'token'
  start: number
  length: number
}

const MAX_HISTORY = 100
const BLOCK_TAGS = new Set(['DIV', 'P', 'LI', 'TR', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6'])

const editorRef = ref<HTMLDivElement | null>(null)
const isComposing = ref(false)
let mentionInstanceCounter = 0
let history: EditorHistoryEntry[] = []
let historyIndex = -1
let suppressQueryDetection = false

function cloneMentions(mentions: readonly ChatMentionInput[]): ChatMentionInput[] {
  return mentions.map((mention) => ({ ...mention }))
}

function sameMentions(
  left: readonly ChatMentionInput[],
  right: readonly ChatMentionInput[],
): boolean {
  if (left.length !== right.length) return false
  return left.every((mention, index) => {
    const other = right[index]!
    return (
      mention.noteId === other.noteId &&
      mention.title === other.title &&
      mention.startOffset === other.startOffset &&
      mention.endOffset === other.endOffset
    )
  })
}

function normalizeSerialized(
  content: string,
  mentions: readonly ChatMentionInput[] = [],
): SerializedDraft {
  return computeMentionOffsets(editorPartsFromSerialized(content, mentions))
}

function isSameSerialized(left: SerializedDraft, right: SerializedDraft): boolean {
  return left.content === right.content && sameMentions(left.mentions, right.mentions)
}

let lastSerialized: SerializedDraft = normalizeSerialized(
  props.modelValue,
  props.mentions ?? [],
)

const placeholder = computed(() =>
  props.mode === 'agent'
    ? '描述你想如何整理笔记…输入 @ 选择笔记'
    : '输入问题…输入 @ 限定笔记',
)

function isDomElement(value: unknown): value is HTMLElement {
  return (
    Boolean(value) &&
    typeof value === 'object' &&
    typeof (value as { appendChild?: unknown }).appendChild === 'function'
  )
}

function hasDomDocument(): boolean {
  return typeof document !== 'undefined'
}

function hasDomWindow(): boolean {
  return typeof window !== 'undefined'
}

function tokenPlainText(element: Element): string {
  const rawTitle = element.getAttribute('data-note-title') ?? ''
  const title = normalizeMentionTitle(rawTitle) ?? rawTitle
  return `@${title}`
}

function nodePlainText(node: Node): string {
  if (node.nodeType === 3) {
    return (node as Text).data ?? ''
  }
  if (node.nodeType !== 1) return ''
  const element = node as HTMLElement
  if (element.classList?.contains('mention-token')) {
    return tokenPlainText(element)
  }
  if (element.tagName === 'BR') return '\n'
  let text = ''
  for (const child of Array.from(element.childNodes ?? [])) {
    text += nodePlainText(child)
  }
  return text
}

function sequenceEndsWithBreak(sequence: readonly EditorSequenceNode[]): boolean {
  const last = sequence[sequence.length - 1]
  if (!last) return false
  if (last.type === 'break') return true
  return last.type === 'text' && (last.text ?? '').endsWith('\n')
}

function domRootToSequence(root: HTMLElement): EditorSequenceNode[] {
  const sequence: EditorSequenceNode[] = []
  const pushText = (text: string) => {
    if (!text) return
    const last = sequence[sequence.length - 1]
    if (last && last.type === 'text') {
      last.text = `${last.text ?? ''}${text}`
      return
    }
    sequence.push({ type: 'text', text })
  }

  const walk = (node: Node) => {
    if (node.nodeType === 3) {
      pushText((node as Text).data ?? '')
      return
    }
    if (node.nodeType !== 1) return
    const element = node as HTMLElement
    if (element.classList?.contains('mention-token')) {
      const rawTitle = element.getAttribute('data-note-title') ?? ''
      const labelElement = element.querySelector?.('.mention-token__title') as HTMLElement | null
      const fallbackText = labelElement?.textContent ?? element.textContent ?? ''
      sequence.push({
        type: 'token',
        noteId: element.getAttribute('data-note-id') ?? '',
        title: rawTitle,
        fallbackText,
      })
      return
    }
    if (element.tagName === 'BR') {
      sequence.push({ type: 'break' })
      return
    }
    const isBlock = BLOCK_TAGS.has(element.tagName)
    if (isBlock && sequence.length > 0 && !sequenceEndsWithBreak(sequence)) {
      sequence.push({ type: 'break' })
    }
    for (const child of Array.from(element.childNodes ?? [])) {
      walk(child)
    }
    if (isBlock && sequence.length > 0 && !sequenceEndsWithBreak(sequence)) {
      sequence.push({ type: 'break' })
    }
  }

  for (const child of Array.from(root.childNodes ?? [])) {
    walk(child)
  }
  return sequence
}

function getCurrentSerialized(): SerializedDraft {
  const root = editorRef.value
  if (isDomElement(root) && hasDomDocument()) {
    return serializeEditorSequence(domRootToSequence(root))
  }
  return { content: lastSerialized.content, mentions: cloneMentions(lastSerialized.mentions) }
}

function createTokenIcon(name: 'notes' | 'x'): SVGSVGElement {
  const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  icon.setAttribute('viewBox', '0 0 24 24')
  icon.setAttribute('aria-hidden', 'true')
  icon.innerHTML = ICON_PATHS[name]
  return icon
}

function createTokenElement(note: ChatMentionDraft): HTMLElement {
  const token = document.createElement('span')
  mentionInstanceCounter += 1
  token.className = 'mention-token'
  token.setAttribute('contenteditable', 'false')
  token.setAttribute('data-note-id', note.noteId)
  token.setAttribute('data-note-title', note.title)
  token.setAttribute('data-mention-id', `mention-${mentionInstanceCounter}`)
  token.setAttribute('aria-label', `笔记：${note.title}`)

  const titleSpan = document.createElement('span')
  titleSpan.className = 'mention-token__title'
  titleSpan.textContent = `@${note.title}`

  const badge = document.createElement('span')
  badge.className = 'mention-token__badge'
  badge.setAttribute('aria-hidden', 'true')

  const remove = document.createElement('button')
  remove.type = 'button'
  remove.className = 'mention-token__remove'
  remove.title = '移除引用'
  remove.setAttribute('aria-label', `移除引用：${note.title}`)
  remove.appendChild(createTokenIcon('x'))
  remove.addEventListener('mousedown', (event) => event.preventDefault())
  // 键盘激活按钮时，避免 Enter 同时触发编辑器发送。
  remove.addEventListener('keydown', (event) => event.stopPropagation())
  remove.addEventListener('click', (event) => {
    event.stopPropagation()
    if (props.disabled || isComposing.value) return
    const current = getCurrentSerialized()
    const mention = current.mentions.find((item) => item.noteId === note.noteId)
    if (mention) deleteMentionAt(current, mention.startOffset, 'forward')
  })

  token.append(createTokenIcon('notes'), titleSpan, badge, remove)
  return token
}

function applyTokenRoles() {
  const root = editorRef.value
  if (!isDomElement(root) || !hasDomDocument()) return
  const tokens = Array.from(root.querySelectorAll('.mention-token')) as HTMLElement[]
  tokens.forEach((token, index) => {
    const role = editorTokenRole(index, props.mode)
    token.classList.remove(
      'mention-token--target',
      'mention-token--reference',
      'mention-token--scope',
    )
    token.classList.add(`mention-token--${role}`)
    token.setAttribute('data-role', role)
    const rawTitle = token.getAttribute('data-note-title') ?? ''
    const title = normalizeMentionTitle(rawTitle) ?? rawTitle
    const roleLabel = editorTokenRoleLabel(role)
    token.setAttribute('aria-label', `笔记：${title}（${roleLabel}）`)
    token.setAttribute('title', `@${title} · ${roleLabel}`)
    const badge = token.querySelector('.mention-token__badge') as HTMLElement | null
    if (badge) {
      badge.textContent = editorTokenBadgeLabel(role)
    }
    const remove = token.querySelector<HTMLButtonElement>('.mention-token__remove')
    if (remove) remove.disabled = props.disabled
  })
}

function applySelectionRange(range: Range) {
  if (!hasDomWindow()) return
  const selection = window.getSelection?.()
  if (!selection) return
  selection.removeAllRanges()
  selection.addRange(range)
}

function setCaretAtEnd(root?: HTMLElement | null) {
  const element = root ?? editorRef.value
  if (!isDomElement(element) || !hasDomDocument() || !hasDomWindow()) return
  const selection = window.getSelection?.()
  if (!selection) return
  const range = document.createRange()
  range.selectNodeContents(element)
  range.collapse(false)
  applySelectionRange(range)
}

function collectCaretSegments(root: HTMLElement): CaretSegment[] {
  const segments: CaretSegment[] = []
  let cursor = 0

  const walk = (node: Node) => {
    if (node.nodeType === 3) {
      const data = (node as Text).data ?? ''
      const length = [...data].length
      if (length === 0) return
      segments.push({ node, kind: 'text', start: cursor, length })
      cursor += length
      return
    }
    if (node.nodeType !== 1) return
    const element = node as HTMLElement
    if (element.classList?.contains('mention-token')) {
      const length = [...tokenPlainText(element)].length
      segments.push({ node: element, kind: 'token', start: cursor, length })
      cursor += length
      return
    }
    if (element.tagName === 'BR') {
      segments.push({ node: element, kind: 'break', start: cursor, length: 1 })
      cursor += 1
      return
    }
    for (const child of Array.from(element.childNodes ?? [])) {
      walk(child)
    }
  }

  for (const child of Array.from(root.childNodes ?? [])) {
    walk(child)
  }
  return segments
}

function placeCaretAtSegment(segment: CaretSegment, localOffset: number) {
  if (!hasDomDocument() || !hasDomWindow()) return
  if (segment.kind === 'text' && segment.node.nodeType === 3) {
    const data = (segment.node as Text).data ?? ''
    const utf16Offset = [...data].slice(0, localOffset).join('').length
    const range = document.createRange()
    range.setStart(segment.node, utf16Offset)
    range.collapse(true)
    applySelectionRange(range)
    return
  }
  const parent = segment.node.parentNode
  if (!parent) return
  const index = Array.from(parent.childNodes ?? []).indexOf(segment.node as ChildNode)
  const after = localOffset >= segment.length || (segment.kind === 'token' && localOffset > 0)
  const range = document.createRange()
  const point = after ? index + 1 : index
  range.setStart(parent, Math.max(0, Math.min(point, parent.childNodes.length)))
  range.collapse(true)
  applySelectionRange(range)
}

function setCaretOffset(root: HTMLElement, offsetChars: number) {
  const segments = collectCaretSegments(root)
  if (segments.length === 0) {
    setCaretAtEnd(root)
    return
  }
  const total = segments[segments.length - 1]!.start + segments[segments.length - 1]!.length
  const target = Math.max(0, Math.min(offsetChars, total))
  for (const segment of segments) {
    if (target <= segment.start) {
      placeCaretAtSegment(segment, 0)
      return
    }
    if (target <= segment.start + segment.length) {
      placeCaretAtSegment(segment, target - segment.start)
      return
    }
  }
  setCaretAtEnd(root)
}

function plainTextBefore(
  root: HTMLElement,
  container: Node,
  utf16Offset: number,
): string {
  let result = ''
  let found = false

  const walk = (node: Node) => {
    if (found) return
    if (node === container) {
      if (node.nodeType === 3) {
        result += ((node as Text).data ?? '').slice(0, utf16Offset)
        found = true
        return
      }
      const children = Array.from(node.childNodes ?? [])
      const limit = Math.max(0, Math.min(utf16Offset, children.length))
      for (let index = 0; index < limit; index += 1) {
        result += nodePlainText(children[index]!)
      }
      found = true
      return
    }
    if (node.nodeType === 3) {
      result += (node as Text).data ?? ''
      return
    }
    if (node.nodeType !== 1) return
    const element = node as HTMLElement
    if (element.classList?.contains('mention-token')) {
      result += tokenPlainText(element)
      return
    }
    if (element.tagName === 'BR') {
      result += '\n'
      return
    }
    for (const child of Array.from(element.childNodes ?? [])) {
      walk(child)
      if (found) return
    }
  }

  walk(root)
  return result
}

function getCaretPlainOffset(): number | null {
  const root = editorRef.value
  if (!isDomElement(root) || !hasDomWindow()) return null
  const selection = window.getSelection?.()
  if (!selection || selection.rangeCount === 0) return null
  const range = selection.getRangeAt(0)
  if (!range.collapsed) return null
  if (!root.contains(range.startContainer)) return null
  return [...plainTextBefore(root, range.startContainer, range.startOffset)].length
}

function getCaretContentOffset(): number | null {
  const root = editorRef.value
  if (!isDomElement(root)) return null
  const rawCaret = getCaretPlainOffset()
  if (rawCaret === null) return null
  const rawText = nodePlainText(root)
  const leadingUtf16 = rawText.length - rawText.trimStart().length
  const leadingChars = [...rawText.slice(0, leadingUtf16)].length
  return Math.max(0, rawCaret - leadingChars)
}

function renderSerialized(
  serialized: SerializedDraft,
  caret?: number | 'end' | null,
): SerializedDraft {
  const parts = editorPartsFromSerialized(serialized.content, serialized.mentions)
  const canonical = computeMentionOffsets(parts)
  lastSerialized = canonical

  const root = editorRef.value
  if (!isDomElement(root) || !hasDomDocument()) return canonical

  while (root.firstChild) {
    root.removeChild(root.firstChild)
  }
  for (const part of parts) {
    if (part.type === 'text') {
      root.appendChild(document.createTextNode(part.text))
    } else {
      root.appendChild(createTokenElement(part.mention))
    }
  }
  const lastNode = root.lastChild
  if (
    lastNode &&
    lastNode.nodeType === 1 &&
    (lastNode as HTMLElement).classList?.contains('mention-token')
  ) {
    root.appendChild(document.createTextNode(' '))
  }
  applyTokenRoles()

  if (caret === 'end') {
    setCaretAtEnd(root)
  } else if (typeof caret === 'number') {
    setCaretOffset(root, caret)
  }
  return canonical
}

function emitUpdates(serialized: SerializedDraft) {
  emit('update:modelValue', serialized.content)
  emit('update:mentions', cloneMentions(serialized.mentions))
}

function resetHistory(serialized: SerializedDraft, caretOffset: number | null = null) {
  history = [
    {
      content: serialized.content,
      mentions: cloneMentions(serialized.mentions),
      caretOffset,
    },
  ]
  historyIndex = 0
}

function recordHistory(serialized: SerializedDraft, caretOffset: number | null) {
  const current = historyIndex >= 0 ? history[historyIndex] : null
  if (
    current &&
    current.content === serialized.content &&
    sameMentions(current.mentions, serialized.mentions)
  ) {
    current.caretOffset = caretOffset
    return
  }
  history = history.slice(0, historyIndex + 1)
  history.push({
    content: serialized.content,
    mentions: cloneMentions(serialized.mentions),
    caretOffset,
  })
  if (history.length > MAX_HISTORY) {
    history.shift()
  }
  historyIndex = history.length - 1
}

function commitSerialized(
  serialized: SerializedDraft,
  options: CommitOptions = {},
): SerializedDraft {
  const canonical = renderSerialized(serialized, options.caret ?? null)
  if (options.resetHistory) {
    resetHistory(canonical, getCaretPlainOffset())
  } else if (options.recordHistory) {
    recordHistory(canonical, getCaretPlainOffset())
  }
  if (options.emit !== false) {
    emitUpdates(canonical)
  }
  return canonical
}

function restoreHistoryEntry(entry: EditorHistoryEntry) {
  const canonical = renderSerialized(
    { content: entry.content, mentions: cloneMentions(entry.mentions) },
    entry.caretOffset ?? 'end',
  )
  emitUpdates(canonical)
  focusEditor()
}

function undo() {
  if (historyIndex <= 0) return
  historyIndex -= 1
  const entry = history[historyIndex]
  if (entry) restoreHistoryEntry(entry)
}

function redo() {
  if (historyIndex >= history.length - 1) return
  historyIndex += 1
  const entry = history[historyIndex]
  if (entry) restoreHistoryEntry(entry)
}

function syncFromDom(options: { recordHistory?: boolean; detectQuery?: boolean } = {}) {
  const root = editorRef.value
  if (!isDomElement(root) || !hasDomDocument()) return
  const serialized = serializeEditorSequence(domRootToSequence(root))
  const changed = !isSameSerialized(serialized, lastSerialized)
  // 剪切或选区删除也可能改变第一篇笔记。
  if (serialized.mentions.length < lastSerialized.mentions.length) applyTokenRoles()
  lastSerialized = serialized
  if (changed) {
    emitUpdates(serialized)
    if (options.recordHistory) {
      recordHistory(serialized, getCaretPlainOffset())
    }
  }
  if (options.detectQuery) {
    detectMentionQuery(serialized)
  }
}

function detectMentionQuery(serialized: SerializedDraft) {
  if (props.disabled || suppressQueryDetection) {
    emit('close-picker')
    return
  }
  const caret = getCaretContentOffset()
  if (caret === null) {
    emit('close-picker')
    return
  }
  const parts = editorPartsFromSerialized(serialized.content, serialized.mentions)
  const query = findMentionQueryForParts(parts, caret)
  if (query) {
    emit('open-picker', query)
  } else {
    emit('close-picker')
  }
}

function insertMentionFallback(
  current: SerializedDraft,
  note: ChatMentionDraft,
): SerializedDraft {
  const parts = editorPartsFromSerialized(current.content, current.mentions)
  const nextParts: MentionPart[] = [...parts]
  if (
    nextParts.length > 0 &&
    nextParts[nextParts.length - 1]!.type === 'mention'
  ) {
    nextParts.push({ type: 'text', text: ' ' })
  }
  nextParts.push({ type: 'mention', mention: note })
  if (nextParts.length > 1 && nextParts[nextParts.length - 2]!.type === 'text') {
    const textPart = nextParts[nextParts.length - 2] as Extract<MentionPart, { type: 'text' }>
    if (!/\s$/u.test(textPart.text)) {
      nextParts.splice(nextParts.length - 2, 1, {
        type: 'text',
        text: `${textPart.text} `,
      })
    }
  }
  return computeMentionOffsets(nextParts)
}

function replaceMentionQuery(
  query: MentionQueryInfo,
  note: ChatMentionDraft,
): MentionInsertResult {
  if (props.disabled) return 'disabled'
  const current = getCurrentSerialized()
  const replacement = replaceMentionQueryWithToken(current, query, note)
  if (replacement.status !== 'inserted' || replacement.caretOffset === null) {
    return replacement.status
  }
  suppressQueryDetection = false
  commitSerialized(replacement.serialized, {
    recordHistory: true,
    emit: true,
    caret: replacement.caretOffset,
  })
  focusEditor()
  emit('close-picker')
  return 'inserted'
}

function insertMention(note: ChatMentionDraft): MentionInsertResult {
  if (props.disabled) return 'disabled'
  const noteId = note.noteId.trim()
  const title = normalizeMentionTitle(note.title)
  if (!noteId || !title) return 'invalid'
  const current = getCurrentSerialized()
  if (current.mentions.some((mention) => mention.noteId === noteId)) {
    return 'duplicate'
  }
  if (current.mentions.length >= MAX_CHAT_MENTIONS) {
    return 'limit'
  }

  const root = editorRef.value
  if (!isDomElement(root) || !hasDomDocument() || !hasDomWindow()) {
    const next = insertMentionFallback(current, { noteId, title })
    commitSerialized(next, { recordHistory: true, emit: true, caret: 'end' })
    emit('close-picker')
    return 'inserted'
  }

  const selection = window.getSelection?.()
  let targetRange: Range | null = null
  if (selection && selection.rangeCount > 0) {
    const candidate = selection.getRangeAt(0)
    if (root.contains(candidate.startContainer) && root.contains(candidate.endContainer)) {
      targetRange = candidate
    }
  }

  const token = createTokenElement({ noteId, title })
  if (targetRange) {
    targetRange.deleteContents()
    targetRange.insertNode(token)
    const trailingSpace = document.createTextNode(' ')
    const parent = token.parentNode
    if (parent) {
      parent.insertBefore(trailingSpace, token.nextSibling)
    }
    const after = document.createRange()
    after.setStartAfter(trailingSpace)
    after.collapse(true)
    applySelectionRange(after)
  } else {
    root.appendChild(token)
    root.appendChild(document.createTextNode(' '))
    setCaretAtEnd(root)
  }
  applyTokenRoles()
  syncFromDom({ recordHistory: true })
  focusEditor()
  emit('close-picker')
  return 'inserted'
}

function applyQuickPrompt(prompt: string) {
  const current = getCurrentSerialized()
  const next = buildQuickPromptSerialization(current.content, current.mentions, prompt)
  suppressQueryDetection = false
  commitSerialized(next, { recordHistory: true, emit: true, caret: 'end' })
  focusEditor()
  setCaretAtEnd()
  emit('close-picker')
}

function setDraft(content: string, mentions: readonly ChatMentionInput[] = []) {
  const normalized = normalizeSerialized(content, mentions)
  suppressQueryDetection = false
  commitSerialized(normalized, { resetHistory: true, emit: true })
  focusEditor()
  setCaretAtEnd()
}

function clear() {
  setDraft('', [])
}

function focusEditor() {
  const root = editorRef.value
  if (!isDomElement(root)) return
  if (typeof root.focus === 'function') {
    root.focus()
  }
}

function focus() {
  focusEditor()
}

function focusAtEnd() {
  focusEditor()
  setCaretAtEnd()
  void nextTick(() => {
    setCaretAtEnd()
  })
}

function getSerialized(): SerializedDraft {
  return getCurrentSerialized()
}

function onInput(event: Event) {
  if (isComposing.value || (event as InputEvent).isComposing) return
  suppressQueryDetection = false
  syncFromDom({ recordHistory: true, detectQuery: true })
}

function onCompositionStart() {
  isComposing.value = true
}

function onCompositionEnd() {
  isComposing.value = false
  suppressQueryDetection = false
  syncFromDom({ recordHistory: true, detectQuery: true })
}

function onEditorClick() {
  if (!props.pickerOpen || props.disabled) return
  detectMentionQuery(getCurrentSerialized())
}

function onEditorBlur() {
  if (props.pickerOpen) emit('close-picker')
}

function scheduleQueryRecheck() {
  void nextTick(() => {
    if (props.disabled || isComposing.value) return
    detectMentionQuery(getCurrentSerialized())
  })
}

function insertPlainTextAtSelection(text: string) {
  const root = editorRef.value
  if (!isDomElement(root) || !hasDomDocument() || !hasDomWindow()) return
  const selection = window.getSelection?.()
  if (selection && selection.rangeCount > 0) {
    const range = selection.getRangeAt(0)
    if (root.contains(range.startContainer) && root.contains(range.endContainer)) {
      range.deleteContents()
      const node = document.createTextNode(text)
      range.insertNode(node)
      const after = document.createRange()
      after.setStartAfter(node)
      after.collapse(true)
      applySelectionRange(after)
      return
    }
  }
  root.appendChild(document.createTextNode(text))
  setCaretAtEnd(root)
}

function insertLineBreakAtSelection() {
  insertPlainTextAtSelection('\n')
  // Chromium 需要末行占位，否则光标会回到换行符之前。序列化会裁掉末尾空行。
  const root = editorRef.value
  if (isDomElement(root) && root.lastChild?.nodeName !== 'BR' && nodePlainText(root).endsWith('\n')) {
    root.appendChild(document.createElement('br'))
  }
  syncFromDom({ recordHistory: true, detectQuery: true })
}

function handleAtomicTokenDeletion(direction: 'backward' | 'forward'): boolean {
  const root = editorRef.value
  if (!isDomElement(root) || !hasDomWindow()) return false
  const selection = window.getSelection?.()
  if (!selection || selection.rangeCount === 0) return false
  const range = selection.getRangeAt(0)
  if (!range.collapsed || !root.contains(range.startContainer)) return false
  const caret = getCaretContentOffset()
  if (caret === null) return false
  return deleteMentionAt(getCurrentSerialized(), caret, direction)
}

function deleteMentionAt(
  current: SerializedDraft,
  caret: number,
  direction: 'backward' | 'forward',
): boolean {
  const root = editorRef.value
  if (!root) return false
  const removed = removeAdjacentMention(current.content, current.mentions, caret, direction)
  if (!removed) return false
  commitSerialized(removed, {
    recordHistory: true,
    emit: true,
    caret: removed.caretOffset,
  })
  focusEditor()
  setCaretOffset(root, removed.caretOffset)
  emit('close-picker')
  return true
}

function onKeydown(event: KeyboardEvent) {
  if (event.isComposing || isComposing.value || event.keyCode === 229) return
  if (props.disabled) return
  const modifier = event.ctrlKey || event.metaKey
  const key = event.key.toLowerCase()

  if (modifier && !event.altKey && key === 'z') {
    event.preventDefault()
    if (event.shiftKey) redo()
    else undo()
    return
  }
  if (modifier && !event.altKey && key === 'y') {
    event.preventDefault()
    redo()
    return
  }

  if (props.pickerOpen) {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      emit('picker-move', 1)
      return
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      emit('picker-move', -1)
      return
    }
    if (event.key === 'Enter' || event.key === 'Tab') {
      event.preventDefault()
      emit('picker-confirm')
      return
    }
    if (event.key === 'Escape') {
      event.preventDefault()
      suppressQueryDetection = true
      emit('picker-close')
      return
    }
    if (
      event.key === 'ArrowLeft' ||
      event.key === 'ArrowRight' ||
      event.key === 'Home' ||
      event.key === 'End'
    ) {
      scheduleQueryRecheck()
      return
    }
  }

  if (event.key === 'Enter') {
    if (event.shiftKey) {
      event.preventDefault()
      insertLineBreakAtSelection()
      return
    }
    event.preventDefault()
    emit('send')
    return
  }

  if (event.key === 'Backspace' || event.key === 'Delete') {
    const direction = event.key === 'Backspace' ? 'backward' : 'forward'
    if (handleAtomicTokenDeletion(direction)) {
      event.preventDefault()
    }
  }
}

function getEditorRange(): Range | null {
  const root = editorRef.value
  if (!isDomElement(root) || !hasDomWindow()) return null
  const selection = window.getSelection?.()
  if (!selection || selection.rangeCount === 0) return null
  const range = selection.getRangeAt(0)
  if (!root.contains(range.startContainer) || !root.contains(range.endContainer)) {
    return null
  }
  return range
}

function selectionPlainText(root: HTMLElement, range: Range): string {
  if (range.collapsed || !hasDomDocument()) return ''
  const fragment = range.cloneContents()
  const container = document.createElement('div')
  container.appendChild(fragment)
  const sequence = domRootToSequence(container)
  void root
  return sequenceToPlainText(sequence)
}

function onCopy(event: ClipboardEvent) {
  const root = editorRef.value
  if (!isDomElement(root)) return
  const range = getEditorRange()
  if (!range || range.collapsed) return
  event.preventDefault()
  const text = selectionPlainText(root, range)
  event.clipboardData?.setData('text/plain', text)
}

function onCut(event: ClipboardEvent) {
  const root = editorRef.value
  if (!isDomElement(root) || !hasDomWindow()) return
  const range = getEditorRange()
  if (!range || range.collapsed) return
  event.preventDefault()
  const text = selectionPlainText(root, range)
  event.clipboardData?.setData('text/plain', text)
  range.deleteContents()
  range.collapse(true)
  applySelectionRange(range)
  syncFromDom({ recordHistory: true, detectQuery: false })
}

function onPaste(event: ClipboardEvent) {
  event.preventDefault()
  const clipboard = event.clipboardData
  if (!clipboard) return
  const text = plainTextFromClipboard(
    clipboard.getData('text/plain'),
    clipboard.getData('text/html'),
  )
  if (!text) return
  insertPlainTextAtSelection(text)
  syncFromDom({ recordHistory: true, detectQuery: false })
}

function applyExternalState(content: string, mentions: readonly ChatMentionInput[]) {
  const normalized = normalizeSerialized(content, mentions)
  commitSerialized(normalized, { resetHistory: true, emit: false })
}

onMounted(() => {
  commitSerialized(lastSerialized, { resetHistory: true, emit: false })
})

watch(
  () => props.modelValue,
  (value) => {
    if (value.trim() === lastSerialized.content) return
    applyExternalState(value, props.mentions ?? [])
  },
)

watch(
  () => props.mentions,
  (value) => {
    const next = value ?? []
    if (sameMentions(next, lastSerialized.mentions)) return
    applyExternalState(props.modelValue, next)
  },
  { deep: true },
)

watch([() => props.mode, () => props.disabled], applyTokenRoles)

defineExpose({
  focus,
  focusAtEnd,
  setDraft,
  insertMention,
  replaceMentionQuery,
  applyQuickPrompt,
  clear,
  getSerialized,
})
</script>

<template>
  <div
    ref="editorRef"
    class="mention-editor"
    :class="{ 'is-disabled': props.disabled, 'is-composing': isComposing }"
    :contenteditable="props.disabled ? 'false' : 'true'"
    role="textbox"
    aria-multiline="true"
    aria-label="输入消息"
    :data-placeholder="placeholder"
    :aria-invalid="props.invalid ? 'true' : 'false'"
    :aria-describedby="props.describedBy"
    :aria-expanded="props.ariaExpanded ? 'true' : 'false'"
    :aria-controls="props.ariaControls"
    :aria-activedescendant="props.ariaActivedescendant"
    :aria-disabled="props.disabled ? 'true' : 'false'"
    spellcheck="false"
    @input="onInput"
    @keydown="onKeydown"
    @click="onEditorClick"
    @blur="onEditorBlur"
    @compositionstart="onCompositionStart"
    @compositionend="onCompositionEnd"
    @copy="onCopy"
    @cut="onCut"
    @paste="onPaste"
    @drop.prevent
    @dragover.prevent
  ></div>
</template>

<style scoped>
.mention-editor {
  width: 100%;
  min-height: 44px;
  max-height: min(180px, 24vh);
  padding: 0 2px;
  overflow-x: hidden;
  overflow-y: auto;
  color: var(--color-text);
  font: inherit;
  font-size: 14px;
  line-height: 1.8;
  caret-color: var(--color-accent);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  word-break: break-word;
  cursor: text;
  background: transparent;
  border: 0;
  outline: none;
}

.mention-editor:empty::before {
  color: var(--color-text-muted);
  pointer-events: none;
  content: attr(data-placeholder);
}

.mention-editor.is-disabled {
  cursor: not-allowed;
  opacity: 0.65;
}

.mention-editor.is-composing {
  text-decoration: underline;
  text-decoration-color: transparent;
}

.mention-editor :deep(.mention-token) {
  display: inline-flex;
  gap: 6px;
  align-items: center;
  max-width: min(300px, 100% - 4px);
  margin: 2px;
  padding: 3px 4px 3px 9px;
  font-size: 13px;
  font-weight: 500;
  line-height: 1.5;
  color: var(--color-accent-strong);
  white-space: nowrap;
  vertical-align: middle;
  cursor: default;
  background: var(--color-accent-soft);
  border-radius: var(--radius-lg);
}

.mention-editor :deep(.mention-token svg) {
  flex: none;
  width: 16px;
  height: 16px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.8;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.mention-editor :deep(.mention-token--reference) {
  color: var(--color-text-secondary);
  background: var(--color-surface-hover);
}

.mention-editor :deep(.mention-token__title) {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.mention-editor :deep(.mention-token__badge) {
  flex: none;
  padding: 0 5px;
  font-size: 11px;
  line-height: 18px;
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-radius: var(--radius-sm);
}

.mention-editor :deep(.mention-token__badge:empty) {
  display: none;
}

.mention-editor :deep(.mention-token__remove) {
  display: grid;
  flex: none;
  place-items: center;
  width: 24px;
  height: 24px;
  padding: 0;
  color: inherit;
  background: transparent;
  border: 0;
  border-radius: var(--radius-md);
  outline-offset: -2px;
  transition: background-color var(--transition-fast);
}

.mention-editor :deep(.mention-token__remove:is(:hover, :focus-visible)) {
  background: var(--color-accent-border);
}

.mention-editor :deep(.mention-token__remove:disabled) {
  display: none;
}
</style>
