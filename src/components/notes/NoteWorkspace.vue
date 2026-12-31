<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useAppStore } from '@/stores/app'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import RowMenu, { type RowMenuAction } from '@/components/common/RowMenu.vue'
import AiSelectionCardDialog from './AiSelectionCardDialog.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import MarkdownImportDialog from './MarkdownImportDialog.vue'
import MarkdownEditorPanes from './MarkdownEditorPanes.vue'
import NoteHistoryDialog from './NoteHistoryDialog.vue'
import SaveStatusIndicator from './SaveStatusIndicator.vue'
import SelectionCardPreviewDialog from './SelectionCardPreviewDialog.vue'
import type { IconName } from '@/components/common/icons'
import { exportNoteToMarkdown } from '@/services/markdownFiles'
import { materials, message as materialErrorMessage } from '@/services/materials'
import { parseReviewError, reviewApi } from '@/services/review'
import { trashApi } from '@/services/trash'
import { useAiCardsStore } from '@/stores/aiCards'
import { useNotesStore } from '@/stores/notes'
import { useWorkspaceStore } from '@/stores/workspace'
import { buildAssistantOrganizeRoute } from '@/utils/assistant'
import {
  AI_CARD_NO_SELECTION_MESSAGE,
  AI_CARD_SELECTION_CHANGED_MESSAGE,
  AI_CARD_UNDONE_MESSAGE,
  formatAiCardApplyBanner,
} from '@/utils/aiCards'
import { sha256Hex } from '@/utils/hash'
import { formatDateTime } from '@/utils/format'
import { computeAnchorScrollTop, type PreviewAnchor } from '@/utils/scrollSync'
import {
  DEFAULT_SELECTION_CARD_FRONT,
  buildDeleteNoteConfirmDescription,
  buildSelectionCardPlan,
  canApplySelectionCardPlan,
  formatReviewCardCountBadge,
  insertReviewCardTemplate,
  isSelectionCardPreviewConfirmable,
  type ReviewCardTemplateKind,
  type SelectionCardPlan,
} from '@/utils/review'
import type { EditorMode } from '@/types'
import type { AiCardDialogSession, AiCardKind } from '@/types/aiCards'
import type {
  CardDiagnostic,
  NoteReviewSummary,
  PreviewNoteCard,
} from '@/types/review'

import type { EditorSelectionSnapshot, SelectionCardAction } from '@/utils/editorSelection'
import PointNoteList from './PointNoteList.vue'
import NoteTemplateDialog from './NoteTemplateDialog.vue'
import { buildNoteTemplate, type NoteTemplateId } from '@/utils/noteTemplates'
import BaseModal from '@/components/common/BaseModal.vue'
import { noteChoices } from '@/utils/noteNavigation'

defineProps<{ outlineTarget?: HTMLElement | null }>()
defineEmits<{ newNote: [] }>()
const app = useAppStore()
const route = useRoute()
const router = useRouter()
const notes = useNotesStore()
const actionMenu = ref<InstanceType<typeof RowMenu>>()
const listOpen = ref(false)
const recoveryTargets = ref<Record<string, string>>({})
const titleField = ref<HTMLInputElement>()
const templateTarget = ref<{ session: number, revision: number, separate: boolean } | null>(null)
function chooseTemplate() {
  if (!notes.selectedPointId || notes.isLoadingNote || notes.loadFailed) return
  listOpen.value = false
  workspace.drawer = null
  templateTarget.value = { session: notes.sessionKey, revision: notes.revision, separate: !!notes.draft.content.trim() }
}

async function useTemplate(id: NoteTemplateId) {
  const target = templateTarget.value
  if (!target) return
  templateTarget.value = null
  const point = notes.selectedPointId
  if (!point || target.session !== notes.sessionKey || target.revision !== notes.revision) {
    notify('error', '笔记已变化，请重新选择模板')
    return
  }
  if (target.separate && !await notes.startIndependentNote(point)) return
  const key = notes.sessionKey
  const revision = notes.revision
  if (workspace.editorMode === 'preview') workspace.setEditorMode('edit')
  await nextTick()
  await nextTick()
  if (key !== notes.sessionKey || revision !== notes.revision || !panesRef.value?.applyTemplate(buildNoteTemplate(id))) {
    notify('error', '正文已变化，请重新选择模板')
  }
}
const aiCards = useAiCardsStore()
const workspace = useWorkspaceStore()

const DELETE_NOTE_CONFIRM_BASE = '删除后笔记会移入回收站，可在保留期限内恢复。确定要删除这条笔记吗？'

const panesRef = ref<InstanceType<typeof MarkdownEditorPanes> | null>(null)
const textareaRef = computed<HTMLTextAreaElement | null>(() => panesRef.value?.textarea ?? null)
watch(() => notes.focusTitle, () => nextTick(() => {
  titleField.value?.focus()
  titleField.value?.select?.()
}))
watch(() => notes.focusEditor, () => nextTick(() => textareaRef.value?.focus()))
const previewRef = computed<HTMLElement | null>(() => panesRef.value?.preview ?? null)
const focusLabel = computed(() => app.focusMode ? '退出专注模式' : '进入专注模式')
const focusTools = ref(false)
const hideFormatBar = computed(() => app.focusMode && !focusTools.value)
const formatBarLabel = computed(() => hideFormatBar.value ? '显示格式栏' : '隐藏格式栏')
const source = computed(() => typeof route.query.from === 'string' ? route.query.from : null)
const fromReview = computed(() => route.query.fromReview === '1')

function toggleFocus() {
  const key = notes.sessionKey
  const editor = textareaRef.value
  const preview = previewRef.value
  const active = typeof document !== 'undefined' ? document.activeElement : null
  const keepFocus = active === titleField.value || active?.closest?.('.editor-find-bar')
  const top = editor?.scrollTop ?? 0
  const left = editor?.scrollLeft ?? 0
  const reading = preview?.scrollTop ?? 0
  // 保留原输入节点和原生选区，布局变化时只恢复视口，不重新写入正文。
  focusTools.value = false
  app.focusMode = !app.focusMode
  void nextTick(() => {
    if (key !== notes.sessionKey) return
    if (editor && editor === textareaRef.value && workspace.editorMode !== 'preview') {
      if (!keepFocus && active !== editor) editor.focus({ preventScroll: true })
      editor.scrollTop = top
      editor.scrollLeft = left
    }
    if (preview && preview === previewRef.value) preview.scrollTop = reading
  })
}

function expandDirectory() {
  if (app.focusMode) toggleFocus()
  if (workspace.sidebarCollapsed) workspace.toggleSidebar()
}
const confirmDeleteOpen = ref(false)
const deleteConfirmMessage = ref(DELETE_NOTE_CONFIRM_BASE)
const deleting = ref(false)
const deleteError = ref('')

const reviewSummary = ref<NoteReviewSummary | null>(null)
let reviewSummaryNoteId: string | null = null
let reviewSummaryRequest = 0
let deleteSummaryRequest = 0

const importOpen = ref(false)
const historyOpen = ref(false)
const exporting = ref(false)

interface EditorViewSnapshot {
  selectionStart: number
  selectionEnd: number
  direction: HTMLTextAreaElement['selectionDirection']
  scrollTop: number
  previewScrollTop: number
}

interface SelectionCardSession extends EditorViewSnapshot {
  key: number
  revision: number
  pointId: string | null
  noteId: string | null
  baseContent: string
}

interface CardInsertionUndo extends EditorViewSnapshot {
  key: number
  pointId: string | null
  noteId: string | null
  previousContent: string
  appliedContent: string
  cardCount: number
}

const cardDialogOpen = ref(false)
const cardDialogKind = ref<ReviewCardTemplateKind>('basic')
const cardDialogFront = ref(DEFAULT_SELECTION_CARD_FRONT)
const cardDialogCards = ref<PreviewNoteCard[]>([])
const cardDialogDiagnostics = ref<CardDiagnostic[]>([])
const cardDialogLoading = ref(false)
const cardDialogError = ref('')
let cardSession: SelectionCardSession | null = null
let cardPreviewedPlan: SelectionCardPlan | null = null
let cardPreviewRequest = 0
let cardPreviewTimer: number | null = null
const cardUndo = ref<CardInsertionUndo | null>(null)

const aiDialogOpen = ref(false)
const aiDialogOpening = ref(false)
const aiDialogSession = ref<AiCardDialogSession | null>(null)
const aiDialogViewSnapshot = ref<EditorViewSnapshot | null>(null)

interface FileNotice {
  type: 'success' | 'error'
  text: string
  actionLabel?: string
  actionTo?: string
}

const fileNotice = ref<FileNotice | null>(null)
let noticeTimer: number | null = null

const modes: { value: EditorMode; label: string; icon: IconName }[] = [
  { value: 'edit', label: '编辑', icon: 'pencil' },
  { value: 'split', label: '分屏', icon: 'split' },
  { value: 'preview', label: '预览', icon: 'eye' },
]

const hasSelection = computed(() => notes.selectedPoint !== null)
const pathParts = computed(() =>
  [notes.selectedCourse?.name, ...notes.selectedPointPath.map(point => point.title)].filter(Boolean),
)
const pathTitle = computed(() => pathParts.value.join(' / '))
const parentPath = computed(() => pathParts.value.slice(0, -1).join(' › '))
const reviewCardCount = computed(() => reviewSummary.value?.active_count ?? 0)
const reviewCountLabel = computed(() => formatReviewCardCountBadge(reviewCardCount.value))
const reviewEntryTitle = computed(() => {
  if (!notes.note) return '保存笔记后可在辅助面板预览复习卡片'
  if (!reviewSummary.value) return '查看复习卡片'
  if (reviewCardCount.value > 0) return `查看 ${reviewCardCount.value} 张已保存的复习卡片`
  return '当前没有已保存的复习卡片'
})
const cardBusy = computed(() => cardDialogOpen.value || aiDialogOpen.value || aiDialogOpening.value)
const overlayOpen = computed(() => !!templateTarget.value || listOpen.value || importOpen.value ||
  historyOpen.value || confirmDeleteOpen.value || cardBusy.value)

function onWorkspaceKeydown(event: KeyboardEvent) {
  if (event.key !== 'F8' || event.defaultPrevented || event.isComposing || event.keyCode === 229 ||
      event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || overlayOpen.value) return
  event.preventDefault()
  if (!event.repeat) toggleFocus()
}

function showCardMenu(event: MouseEvent) {
  actionMenu.value?.open(event, cardActions)
}
defineExpose({ chooseTemplate, showCardMenu, cardBusy })

function createCard(kind: SelectionCardAction) {
  if (workspace.drawer === 'meta') workspace.drawer = null
  if (kind === 'ai') return openAiCardDialog()
  return insertCardTemplate(kind)
}

function cardActions(): RowMenuAction[] {
  const disabled = notes.isLoadingNote || notes.loadFailed || cardBusy.value
  return [
    { label: '插入问答卡模板', icon: 'plus', disabled, run: () => createCard('basic') },
    { label: '插入挖空卡模板', icon: 'plus', disabled, run: () => createCard('cloze') },
    { label: 'AI 制卡', title: '选中正文后用 AI 生成复习卡片', icon: 'sparkles', disabled, run: () => createCard('ai') },
  ]
}

function noteActions(): RowMenuAction[] {
  const disabled = !hasSelection.value || notes.isLoadingNote || notes.loadFailed
  const actions: RowMenuAction[] = [
    { label: 'AI 整理', title: '用 AI 整理当前笔记', icon: 'sparkles', disabled, run: openAiOrganize },
    {
      label: reviewSummary.value ? `复习卡片 · ${reviewCountLabel.value}` : '复习卡片',
      title: reviewEntryTitle.value, icon: 'review', disabled, run: openReviewSection,
    },
    { label: '导入 Markdown', icon: 'upload', disabled, run: openImport },
    {
      label: '导出 Markdown', icon: 'download', run: exportNote,
      disabled: (!notes.note && !notes.draft.content.trim()) || exporting.value,
    },
    { label: '历史版本', icon: 'clock', disabled: disabled || !notes.note, run: openHistory },
  ]
  // 格式栏不可见时，仍可从这里制卡。
  if ((workspace.editorMode === 'preview' || hideFormatBar.value) && hasSelection.value) actions.push(...cardActions())
  if (notes.note) actions.push({
    label: '删除笔记', icon: 'trash', danger: true, disabled: deleting.value, run: openDeleteConfirm,
  })
  return actions
}
const deleteConfirmDescription = computed(() =>
  deleteError.value ? `删除失败：${deleteError.value}` : deleteConfirmMessage.value,
)
const recoveryDraftText = computed(() => {
  const recovery = notes.recoveryDraft
  if (!recovery) return ''
  const time = formatDateTime(new Date(recovery.ts))
  return time ? `检测到未保存的草稿 · ${time}` : '检测到未保存的草稿'
})
const aiUndoBannerText = computed(() => {
  const banner = aiCards.undoBanner
  if (!banner) return ''
  if (banner.status === 'applied') {
    return formatAiCardApplyBanner({
      insertedCount: banner.insertedCount,
      actualNewCount: banner.actualNewCount,
      restoredCount: banner.restoredCount,
    })
  }
  if (banner.status === 'undone') return AI_CARD_UNDONE_MESSAGE
  return banner.error || '撤销失败，请稍后重试'
})

// v-model 在中文输入法组合结束后才提交，避免把候选拼音写入自动保存。
const title = computed({ get: () => notes.draft.title, set: notes.updateTitle })
const content = computed({ get: () => notes.draft.content, set: notes.updateContent })

function onEditorKeydown(event: KeyboardEvent): void {
  if (event.isComposing) return
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's') {
    event.preventDefault()
    void notes.saveNow()
  }
}

// 分屏模式下让预览按源行锚点跟随编辑器滚动（D11：仅 split、仅编辑→预览、锚点缺失回退比例）
let scrollFrame = 0

function readEditorLineHeight(el: HTMLTextAreaElement): number | null {
  if (typeof window === 'undefined' || typeof window.getComputedStyle !== 'function') return null
  try {
    const lineHeight = Number.parseFloat(window.getComputedStyle(el)?.lineHeight ?? '')
    return Number.isFinite(lineHeight) && lineHeight > 0 ? lineHeight : null
  } catch {
    return null
  }
}

function collectPreviewAnchors(preview: HTMLElement): PreviewAnchor[] {
  if (typeof preview.querySelectorAll !== 'function') return []
  const nodes = preview.querySelectorAll('[data-source-line]')
  if (!nodes) return []
  const hasContainerRect = typeof preview.getBoundingClientRect === 'function'
  const containerTop = hasContainerRect ? preview.getBoundingClientRect().top : 0
  const scrollTop = typeof preview.scrollTop === 'number' ? preview.scrollTop : 0
  const result: PreviewAnchor[] = []
  for (let index = 0; index < nodes.length; index += 1) {
    const node = nodes[index] as HTMLElement | undefined
    if (!node || typeof node.getAttribute !== 'function') continue
    const rawLine = node.getAttribute('data-source-line')
    if (rawLine === null || rawLine === '') continue
    const line = Number(rawLine)
    if (!Number.isFinite(line) || line < 0) continue

    let top: number | null = null
    if (hasContainerRect && typeof node.getBoundingClientRect === 'function') {
      top = node.getBoundingClientRect().top - containerTop + scrollTop
    } else if (typeof node.offsetTop === 'number' && Number.isFinite(node.offsetTop)) {
      top = node.offsetTop
    }
    if (top !== null) result.push({ line, top })
  }
  return result
}

function onEditorScroll(): void {
  if (workspace.editorMode !== 'split' || scrollFrame) return

  scrollFrame = window.requestAnimationFrame(() => {
    scrollFrame = 0
    if (workspace.editorMode !== 'split') return

    const editor = textareaRef.value
    const preview = previewRef.value
    if (!editor || !preview) return

    const editorMax = editor.scrollHeight - editor.clientHeight
    const previewMax = preview.scrollHeight - preview.clientHeight
    if (editorMax <= 0 || previewMax <= 0) return

    const lineHeight = readEditorLineHeight(editor)
    const topLine = lineHeight !== null ? Math.floor(editor.scrollTop / lineHeight) : 0
    const anchors = lineHeight !== null ? collectPreviewAnchors(preview) : []
    preview.scrollTop = computeAnchorScrollTop({
      anchors,
      topLine,
      editorScrollTop: editor.scrollTop,
      editorMaxScroll: editorMax,
      previewMaxScroll: previewMax,
    })
  })
}

watch(() => workspace.editorMode, (mode, previous) => {
  if (mode === 'split' && previous !== 'split') onEditorScroll()
})

// 在 DOM 换文前保存原文位置。按笔记 ID 区分同一知识点下的文章。
function rememberPosition(id = notes.note?.id) {
  const el = textareaRef.value
  if (!el || !id) return
  workspace.positions.set(id, {
    start: el.selectionStart, end: el.selectionEnd, direction: el.selectionDirection,
    top: el.scrollTop, preview: previewRef.value?.scrollTop ?? 0,
  })
}

function restorePosition() {
  const saved = notes.note && workspace.positions.get(notes.note.id)
  void nextTick(() => {
    const el = textareaRef.value
    if (el) {
      el.setSelectionRange(saved?.start ?? 0, saved?.end ?? 0, saved?.direction)
      el.scrollTop = saved?.top ?? 0
    }
    if (previewRef.value) previewRef.value.scrollTop = saved?.preview ?? 0
  })
}

onMounted(restorePosition)
watch(() => notes.sessionKey, restorePosition)
watch(() => notes.note?.id, (id, previous) => {
  if (previous && id !== previous) rememberPosition(previous)
}, { flush: 'sync' })

watch(
  () => [notes.note?.id ?? null, notes.note?.updated_at ?? null, notes.saveStatus] as const,
  ([noteId, updatedAt, status]) => {
    if (!noteId) {
      reviewSummaryRequest += 1
      reviewSummaryNoteId = null
      reviewSummary.value = null
      return
    }
    if (status !== 'saved') return
    void loadToolbarReviewSummary(noteId, updatedAt)
  },
  { immediate: true },
)

function notify(type: FileNotice['type'], text: string, actionTo?: string): void {
  fileNotice.value = { type, text, actionLabel: actionTo ? '查看回收站' : undefined, actionTo }

  if (noticeTimer !== null) {
    window.clearTimeout(noticeTimer)
    noticeTimer = null
  }

  if (type === 'success') {
    noticeTimer = window.setTimeout(() => {
      fileNotice.value = null
      noticeTimer = null
    }, 5000)
  }
}

async function openHistory(): Promise<void> {
  if (!notes.note || notes.isLoadingNote || notes.loadFailed) return
  fileNotice.value = null
  if (await notes.flushSave()) historyOpen.value = true
  else notify('error', '当前笔记保存失败，请先重试保存再查看历史版本。')
}

function onHistoryRestored(): void {
  historyOpen.value = false
  cardUndo.value = null
  notify('success', '已恢复到该版本，恢复前内容已保存为历史版本')
}

async function openImport(): Promise<void> {
  if (!hasSelection.value) return

  fileNotice.value = null
  // 先把当前草稿落盘，避免导入覆盖后丢失未保存的编辑
  if (await notes.flushSave()) importOpen.value = true
}

async function exportNote(): Promise<void> {
  if (exporting.value) return
  if (!notes.note && !notes.draft.content.trim()) return

  exporting.value = true

  try {
    const saved = await notes.flushSave()
    if (!saved) {
      notify('error', '当前笔记保存失败，请先重试保存再导出。')
      return
    }

    const current = notes.note
    if (!current) {
      notify('error', '笔记尚未保存，无法导出。')
      return
    }

    const path = await exportNoteToMarkdown(current)
    if (path) {
      notify('success', `已导出到 ${path}`)
    }
  } catch (error) {
    notify('error', error instanceof Error ? error.message : String(error))
  } finally {
    exporting.value = false
  }
}

async function openAiOrganize(): Promise<void> {
  if (!hasSelection.value) return
  fileNotice.value = null
  if (!(await notes.flushSave())) return
  const target = buildAssistantOrganizeRoute(notes.selectedPointId, notes.note?.id ?? null)
  if (target) await router.push(target)
}

async function openMaterialReference(href: string): Promise<void> {
  try {
    const resolved = await materials.resolveReference(href)
    if (resolved.status !== 'ok' || !resolved.material_id) {
      notify('error', resolved.reason || '来源资料已失效')
      return
    }
    try {
      if (notes.note) await notes.flushSave()
    } catch {
      // 保存失败不阻止回跳阅读来源
    }
    const query: Record<string, string> = { material: resolved.material_id }
    if (resolved.locator) query.locator = resolved.locator
    await router.push({ name: 'materials', query })
  } catch (error) {
    notify('error', materialErrorMessage(error))
  }
}

const importReceipt = ref<{ pointId: string, title: string, noteId: string } | null>(null)
async function onImported(pointId: string, title: string, noteId: string): Promise<void> {
  importOpen.value = false
  importReceipt.value = { pointId, title, noteId }
  if (!notes.knowledgePoints.some(point => point.id === pointId)) await notes.refreshCatalog()
  const ok = await notes.selectPoint(pointId, noteId, true, true)
  if (!ok) {
    notify('error', '已保存「' + title + '」，无法打开目标笔记')
    return
  }
  importReceipt.value = null
  void notes.refreshPointNotes()
  notify('success', '已导入「' + title + '」')
}

watch(
  () => notes.draft.content,
  (content) => {
    if (cardUndo.value && content !== cardUndo.value.appliedContent) {
      cardUndo.value = null
    }
  },
)

watch(
  () => notes.sessionKey,
  (key, previous) => {
    if (previous !== key) {
      listOpen.value = false
      if (fileNotice.value?.type === 'success') fileNotice.value = null
      if (templateTarget.value) {
        templateTarget.value = null
        notify('error', '笔记已切换，请重新选择模板')
      }
      confirmDeleteOpen.value = false
      deleteSummaryRequest++
      panesRef.value?.closeFind(false)
      panesRef.value?.closeOutline(false)
      cardUndo.value = null
      historyOpen.value = false
      aiCards.dismissUndoBanner()
      if (cardDialogOpen.value) {
        clearSelectionCardDialogState()
      }
      if (aiDialogOpen.value) {
        void aiCards.closeSession()
        clearAiCardDialogState()
      }
    }
  },
)

watch(cardDialogFront, () => {
  if (!cardDialogOpen.value || cardDialogKind.value !== 'basic' || !cardSession) return
  scheduleSelectionCardPreview()
})

onBeforeUnmount(() => {
  rememberPosition()
  if (aiDialogOpen.value) {
    void aiCards.closeSession()
    clearAiCardDialogState()
  }
  if (scrollFrame) window.cancelAnimationFrame(scrollFrame)
  if (noticeTimer !== null) window.clearTimeout(noticeTimer)
  clearCardPreviewTimer()
  cardPreviewRequest += 1
  reviewSummaryRequest += 1
  deleteSummaryRequest += 1
})

async function loadToolbarReviewSummary(
  noteId: string,
  updatedAt: string | null,
): Promise<void> {
  const seq = ++reviewSummaryRequest
  if (reviewSummaryNoteId !== noteId) {
    reviewSummaryNoteId = noteId
    reviewSummary.value = null
  }

  try {
    const result = await reviewApi.getNoteReviewSummary(noteId)
    if (
      seq !== reviewSummaryRequest ||
      notes.note?.id !== noteId ||
      notes.note?.updated_at !== updatedAt ||
      reviewSummaryNoteId !== noteId
    ) {
      return
    }
    reviewSummary.value = result
  } catch {
    if (
      seq !== reviewSummaryRequest ||
      notes.note?.id !== noteId ||
      notes.note?.updated_at !== updatedAt ||
      reviewSummaryNoteId !== noteId
    ) {
      return
    }
    reviewSummary.value = null
  }
}

function openReviewSection(): void {
  if (!hasSelection.value) return
  if (app.focusMode) toggleFocus()
  workspace.showMeta('review')

  void nextTick(() => {
    window.requestAnimationFrame(() => {
      const section = document.getElementById('note-review-section')
      if (!section) return
      const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
      section.scrollIntoView({ behavior: reduced ? 'auto' : 'smooth', block: 'start' })
      section.focus({ preventScroll: true })
    })
  })
}

function clearCardPreviewTimer(): void {
  if (cardPreviewTimer !== null) {
    window.clearTimeout(cardPreviewTimer)
    cardPreviewTimer = null
  }
}

function clearSelectionCardDialogState(): void {
  clearCardPreviewTimer()
  cardPreviewRequest += 1
  cardDialogOpen.value = false
  cardDialogLoading.value = false
  cardDialogError.value = ''
  cardDialogCards.value = []
  cardDialogDiagnostics.value = []
  cardPreviewedPlan = null
  cardSession = null
}

function clearAiCardDialogState(): void {
  aiDialogOpen.value = false
  aiDialogSession.value = null
  aiDialogViewSnapshot.value = null
}

function restoreEditorView(snapshot: EditorViewSnapshot): void {
  const key = notes.sessionKey
  const apply = () => {
    if (key !== notes.sessionKey) return
    const target = textareaRef.value
    if (target) {
      if (workspace.editorMode !== 'preview') {
        target.focus({ preventScroll: true })
      }
      target.setSelectionRange(snapshot.selectionStart, snapshot.selectionEnd, snapshot.direction)
      target.scrollTop = snapshot.scrollTop
    }
    if (previewRef.value) previewRef.value.scrollTop = snapshot.previewScrollTop
  }

  void nextTick(() => {
    apply()
    window.requestAnimationFrame(() => {
      if (!cardDialogOpen.value && !aiDialogOpen.value) apply()
    })
  })
}

function currentSelectionCardPlan(): SelectionCardPlan | null {
  const session = cardSession
  if (!session) return null
  return buildSelectionCardPlan({
    kind: cardDialogKind.value,
    content: session.baseContent,
    selectionStart: session.selectionStart,
    selectionEnd: session.selectionEnd,
    preserveAnswer: true,
    front: cardDialogFront.value,
  })
}

async function runCardPreview(): Promise<void> {
  if (!cardDialogOpen.value || !cardSession) return

  clearCardPreviewTimer()
  const plan = currentSelectionCardPlan()
  if (!plan) return

  const seq = ++cardPreviewRequest
  cardPreviewedPlan = null
  cardDialogLoading.value = true
  cardDialogError.value = ''
  cardDialogCards.value = []
  cardDialogDiagnostics.value = []

  try {
    const result = await reviewApi.previewNoteCards({
      content: plan.cardParagraph,
      noteId: notes.note?.id ?? null,
    })
    if (seq !== cardPreviewRequest || !cardDialogOpen.value || !cardSession) return
    // 问答卡只能有一张。段落、标记或首尾空白被解析器改写时不能提交不同的答案。
    if (plan.kind === 'basic' && (result.cards.length !== 1 || result.cards[0]?.kind !== 'basic' ||
        result.cards[0].back_md !== plan.selectedText)) {
      cardDialogCards.value = []
      cardDialogDiagnostics.value = []
      cardDialogError.value = '无法原样保留答案。请取消后重新选择同一段内的文字，避开首尾空白和制卡标记。'
      return
    }
    cardDialogCards.value = result.cards
    cardDialogDiagnostics.value = result.diagnostics
    cardPreviewedPlan = plan
  } catch (error) {
    if (seq !== cardPreviewRequest || !cardDialogOpen.value) return
    cardDialogCards.value = []
    cardDialogDiagnostics.value = []
    cardPreviewedPlan = null
    cardDialogError.value = parseReviewError(error).message
  } finally {
    if (seq === cardPreviewRequest) {
      cardDialogLoading.value = false
    }
  }
}

function scheduleSelectionCardPreview(): void {
  if (!cardDialogOpen.value || !cardSession) return

  clearCardPreviewTimer()
  cardPreviewRequest += 1
  cardPreviewedPlan = null
  cardDialogLoading.value = true
  cardDialogError.value = ''
  cardDialogCards.value = []
  cardDialogDiagnostics.value = []

  cardPreviewTimer = window.setTimeout(() => {
    cardPreviewTimer = null
    void runCardPreview()
  }, 220)
}

function cardFromSelection(action: SelectionCardAction, snapshot: EditorSelectionSnapshot) {
  if (snapshot.sessionKey !== notes.sessionKey || notes.draft.content.slice(snapshot.start, snapshot.end) !== snapshot.text ||
      !snapshot.text.trim() || notes.isLoadingNote || notes.loadFailed || cardDialogOpen.value || aiDialogOpen.value || aiDialogOpening.value) return
  if (action === 'ai') void openAiCardDialog()
  else openSelectionCardPreview(action, notes.draft.content, snapshot.start, snapshot.end, textareaRef.value)
}

function openSelectionCardPreview(
  kind: ReviewCardTemplateKind,
  content: string,
  start: number,
  end: number,
  textarea: HTMLTextAreaElement | null,
): void {
  cardSession = {
    key: notes.sessionKey,
    revision: notes.revision,
    pointId: notes.selectedPointId,
    noteId: notes.note?.id ?? null,
    baseContent: content,
    selectionStart: start,
    selectionEnd: end,
    direction: textarea?.selectionDirection ?? 'none',
    scrollTop: textarea?.scrollTop ?? 0,
    previewScrollTop: previewRef.value?.scrollTop ?? 0,
  }
  cardDialogKind.value = kind
  cardDialogFront.value = DEFAULT_SELECTION_CARD_FRONT
  cardDialogCards.value = []
  cardDialogDiagnostics.value = []
  cardDialogError.value = ''
  cardDialogLoading.value = false
  cardPreviewedPlan = null
  cardDialogOpen.value = true

  if (kind === 'basic') {
    scheduleSelectionCardPreview()
  } else {
    void runCardPreview()
  }
}

function cancelSelectionCardDialog(): void {
  if (!cardDialogOpen.value) return
  const session = cardSession
  clearSelectionCardDialogState()
  if (session) restoreEditorView(session)
}

async function confirmSelectionCardInsert(): Promise<void> {
  if (!cardDialogOpen.value || !cardSession || !cardPreviewedPlan) return
  if (
    !isSelectionCardPreviewConfirmable(
      cardDialogCards.value.length,
      cardDialogDiagnostics.value,
    )
  ) {
    return
  }

  const session = cardSession
  const plan = cardPreviewedPlan
  const sameTarget =
    session.pointId === notes.selectedPointId &&
    session.key === notes.sessionKey && session.revision === notes.revision &&
    (!session.noteId || session.noteId === notes.note?.id)
  if (!sameTarget || !canApplySelectionCardPlan(plan, notes.draft.content)) {
    cardDialogError.value = '笔记内容在制卡期间已变化，请取消后重新选择文字制卡。'
    cardDialogCards.value = []
    cardDialogDiagnostics.value = []
    cardPreviewedPlan = null
    return
  }

  const undo: CardInsertionUndo = {
    key: session.key,
    pointId: session.pointId,
    noteId: session.noteId,
    previousContent: session.baseContent,
    appliedContent: plan.content,
    cardCount: cardDialogCards.value.length,
    selectionStart: session.selectionStart,
    selectionEnd: session.selectionEnd,
    direction: session.direction,
    scrollTop: session.scrollTop,
    previewScrollTop: session.previewScrollTop,
  }

  if (workspace.editorMode === 'preview') {
    workspace.setEditorMode('split')
  }
  notes.updateContent(plan.content)
  clearSelectionCardDialogState()
  cardUndo.value = undo
  await nextTick()
  restoreEditorView(undo)
}

function undoCardInsertion(): void {
  const undo = cardUndo.value
  if (!undo) return

  if (
    undo.pointId !== notes.selectedPointId ||
    undo.key !== notes.sessionKey ||
    (undo.noteId && undo.noteId !== notes.note?.id) ||
    notes.draft.content !== undo.appliedContent
  ) {
    cardUndo.value = null
    return
  }

  cardUndo.value = null
  notes.updateContent(undo.previousContent)
  restoreEditorView(undo)
  notify('success', `已撤销插入 ${undo.cardCount} 张复习卡片`)
}

async function insertCardTemplate(kind: ReviewCardTemplateKind): Promise<void> {
  if (!hasSelection.value || notes.isLoadingNote || notes.loadFailed) return
  if (cardDialogOpen.value || aiDialogOpen.value || aiDialogOpening.value) return

  const content = notes.draft.content
  const textarea = textareaRef.value
  const start = textarea?.selectionStart ?? content.length
  const end = textarea?.selectionEnd ?? content.length

  if (end > start) {
    openSelectionCardPreview(kind, content, start, end, textarea)
    return
  }

  if (workspace.editorMode === 'preview') {
    workspace.setEditorMode('split')
    await nextTick()
  }

  const result = insertReviewCardTemplate(content, start, end, kind)
  notes.updateContent(result.content)
  await nextTick()

  const target = textareaRef.value
  if (!target) return
  target.focus()
  target.setSelectionRange(result.selectionStart, result.selectionEnd)
}

async function openAiCardDialog(): Promise<void> {
  if (aiDialogOpening.value || aiDialogOpen.value || cardDialogOpen.value) return
  if (notes.isLoadingNote || notes.loadFailed) return
  if (!hasSelection.value) return

  const content = notes.draft.content
  const textarea = textareaRef.value
  const start = textarea?.selectionStart ?? content.length
  const end = textarea?.selectionEnd ?? content.length
  if (end <= start) {
    notify('error', AI_CARD_NO_SELECTION_MESSAGE)
    return
  }

  const selectedText = content.slice(start, end)
  const snapshot: EditorViewSnapshot = {
    selectionStart: start,
    selectionEnd: end,
    direction: textarea?.selectionDirection ?? 'none',
    scrollTop: textarea?.scrollTop ?? 0,
    previewScrollTop: previewRef.value?.scrollTop ?? 0,
  }
  const key = notes.sessionKey
  const revision = notes.revision
  const targetPointId = notes.selectedPointId
  const targetNoteId = notes.note?.id ?? null
  aiDialogOpening.value = true

  try {
    const saved = await notes.flushSave()
    if (!saved) {
      notify('error', '当前笔记保存失败，请先重试保存后再使用 AI 制卡。')
      return
    }
    if (
      key !== notes.sessionKey || revision !== notes.revision ||
      textarea?.selectionStart !== start || textarea.selectionEnd !== end ||
      notes.selectedPointId !== targetPointId ||
      !notes.note ||
      (targetNoteId !== null && notes.note.id !== targetNoteId)
    ) {
      notify('error', AI_CARD_SELECTION_CHANGED_MESSAGE)
      return
    }
    const savedContent = notes.note.content
    if (
      notes.draft.content !== content ||
      savedContent !== content ||
      savedContent.slice(start, end) !== selectedText
    ) {
      notify('error', AI_CARD_SELECTION_CHANGED_MESSAGE)
      return
    }

    aiDialogSession.value = {
      noteId: notes.note.id,
      noteTitle: notes.note.title || notes.draft.title || '未命名笔记',
      selectionStart: start,
      selectionEnd: end,
      selectedText,
      baseContentHash: sha256Hex(savedContent),
    }
    aiDialogViewSnapshot.value = snapshot
    aiDialogOpen.value = true
  } finally {
    aiDialogOpening.value = false
  }
}

function closeAiCardDialog(): void {
  const snapshot = aiDialogViewSnapshot.value
  clearAiCardDialogState()
  if (snapshot) restoreEditorView(snapshot)
}

function onAiCardDialogClose(): void {
  closeAiCardDialog()
}

function onAiCardApplied(): void {
  cardUndo.value = null
  const snapshot = aiDialogViewSnapshot.value
  clearAiCardDialogState()
  aiCards.resetSession()
  if (snapshot) restoreEditorView(snapshot)
}

function onAiCardManual(kind: AiCardKind): void {
  const session = aiDialogSession.value
  const snapshot = aiDialogViewSnapshot.value
  clearAiCardDialogState()
  if (!session || notes.note?.id !== session.noteId) {
    if (snapshot) restoreEditorView(snapshot)
    return
  }
  if (workspace.editorMode === 'preview') {
    workspace.setEditorMode('split')
  }
  openSelectionCardPreview(
    kind,
    notes.draft.content,
    session.selectionStart,
    session.selectionEnd,
    textareaRef.value,
  )
  if (cardSession && snapshot) {
    cardSession.direction = snapshot.direction
    cardSession.scrollTop = snapshot.scrollTop
    cardSession.previewScrollTop = snapshot.previewScrollTop
  }
}

function onAiCardOpenSettings(): void {
  closeAiCardDialog()
  void router.push({ path: '/settings', query: { section: 'assistant' } })
}

async function undoAiCardApply(): Promise<void> {
  await aiCards.undoLastApply()
}

async function openDeleteConfirm(): Promise<void> {
  if (deleting.value || confirmDeleteOpen.value) return
  const target = notes.note
  if (!target) return

  const requestId = ++deleteSummaryRequest
  deleteError.value = ''
  let description = DELETE_NOTE_CONFIRM_BASE

  try {
    const summary = await reviewApi.getNoteReviewSummary(target.id)
    if (requestId !== deleteSummaryRequest) return
    description = buildDeleteNoteConfirmDescription(DELETE_NOTE_CONFIRM_BASE, summary)
  } catch {
    if (requestId !== deleteSummaryRequest) return
  }

  if (requestId !== deleteSummaryRequest) return
  if (deleting.value || confirmDeleteOpen.value) return
  if (notes.note?.id !== target.id) return

  const name = noteChoices(notes.pointNotes).find(row => row.noteId === target.id)?.title ?? target.title
  deleteConfirmMessage.value = pathTitle.value + ' › ' + name + '（' + target.id.slice(0, 8) + '）\n' + description
  deleteError.value = ''
  confirmDeleteOpen.value = true
}

function cancelDeleteConfirm(): void {
  confirmDeleteOpen.value = false
  if (!deleting.value) {
    deleteError.value = ''
    deleteConfirmMessage.value = DELETE_NOTE_CONFIRM_BASE
  }
}

async function confirmDelete(): Promise<void> {
  if (deleting.value) return

  deleting.value = true
  deleteError.value = ''

  try {
    const deletedId = notes.note?.id
    await notes.deleteCurrentNote()
    if (deletedId) workspace.positions.delete(deletedId)
    confirmDeleteOpen.value = false
    deleteConfirmMessage.value = DELETE_NOTE_CONFIRM_BASE
    let retentionDays = 30
    try {
      retentionDays = (await trashApi.getSettings()).retention_days
    } catch {
      // 设置读取失败时按默认 30 天提示
    }
    notify('success', `已移入回收站，可保留 ${retentionDays} 天内恢复`, '/trash')
  } catch (error) {
    deleteError.value = error instanceof Error ? error.message : String(error)
  } finally {
    deleting.value = false
  }
}
</script>

<template>
  <section class="note-workspace" :class="{ 'is-focused': app.focusMode }"
    aria-label="笔记编辑区" @keydown="onWorkspaceKeydown">
    <header class="note-toolbar">
      <button
        v-if="!app.focusMode"
        type="button"
        class="icon-button"
        :class="{ 'is-active': !workspace.sidebarCollapsed }"
        :title="workspace.sidebarCollapsed ? '展开目录' : '收起目录'"
        :aria-label="workspace.sidebarCollapsed ? '展开目录' : '收起目录'"
        @click="workspace.toggleSidebar()"
      >
        <AppIcon name="panel-left" :size="17" />
      </button>

      <RouterLink
        v-if="source"
        class="icon-button"
        :to="{ name: 'notes', query: { point: source, note: route.query.fromNote } }"
        title="返回原笔记"
        aria-label="返回原笔记"
      >
        <AppIcon name="undo" :size="16" />
      </RouterLink>
      <RouterLink
        v-if="fromReview"
        class="toolbar-link"
        to="/review"
        aria-label="返回复习"
        title="返回复习"
      >
        <AppIcon name="undo" :size="15" />
        <span>返回复习</span>
      </RouterLink>

      <nav v-if="hasSelection" class="note-path" :title="pathTitle" :aria-label="pathTitle">
        <span v-if="parentPath" class="note-path__parents">{{ parentPath }}</span>
        <span v-if="parentPath" class="note-path__sep" aria-hidden="true">›</span>
        <span class="note-path__current">{{ notes.selectedPoint?.title }}</span>
      </nav>
      <button
        v-if="hasSelection && workspace.sidebarCollapsed"
        type="button"
        class="toolbar-link point-picker"
        aria-haspopup="dialog"
        @click="listOpen = true"
      >
        本点笔记 {{ notes.pointNotes?.length ?? 0 }}
        <AppIcon name="chevron-right" :size="12" />
      </button>

      <div class="note-toolbar__right">
        <SaveStatusIndicator
          v-if="hasSelection"
          :status="notes.saveStatus"
          :saved-at="notes.lastSavedAt"
          @retry="notes.saveNow()"
        />

        <div class="mode-switch" :data-mode="workspace.editorMode" role="group" aria-label="视图模式">
          <button
            v-for="mode in modes"
            :key="mode.value"
            type="button"
            class="mode-switch__option"
            :class="{ 'is-active': workspace.editorMode === mode.value }"
            :aria-pressed="workspace.editorMode === mode.value"
            :aria-label="mode.label"
            :title="mode.label"
            @click="workspace.setEditorMode(mode.value)"
          >
            <AppIcon :name="mode.icon" :size="14" />
            <span class="mode-switch__label">{{ mode.label }}</span>
          </button>
        </div>

        <button
          v-if="app.focusMode && hasSelection && workspace.editorMode !== 'preview'"
          type="button"
          class="icon-button format-toggle"
          :class="{ 'is-active': focusTools }"
          :aria-label="formatBarLabel"
          :title="formatBarLabel"
          :aria-pressed="focusTools"
          @mousedown.prevent
          @click="focusTools = !focusTools"
        >
          <span aria-hidden="true">Aa</span>
        </button>
        <button
          type="button"
          :class="app.focusMode ? 'toolbar-link' : 'icon-button'"
          :aria-label="focusLabel"
          :title="focusLabel + '（F8）'"
          aria-keyshortcuts="F8"
          :aria-pressed="app.focusMode"
          @mousedown.prevent
          @click="toggleFocus"
        >
          <AppIcon :name="app.focusMode ? 'restore' : 'focus'" :size="17" />
          <span v-if="app.focusMode">退出专注</span>
        </button>
        <button
          v-if="!app.focusMode"
          type="button"
          class="icon-button"
          :class="{ 'is-active': workspace.metaOpen }"
          :title="workspace.metaOpen ? '隐藏辅助面板' : '显示辅助面板'"
          :aria-label="workspace.metaOpen ? '隐藏辅助面板' : '显示辅助面板'"
          @click="workspace.toggleMeta()"
        >
          <AppIcon name="panel-right" :size="16" />
        </button>
        <button
          type="button"
          class="icon-button"
          title="更多操作"
          aria-label="更多操作"
          :disabled="!hasSelection"
          aria-haspopup="menu"
          aria-expanded="false"
          @click="actionMenu?.open($event, noteActions)"
        >
          <AppIcon name="more" :size="18" />
        </button>
        <RowMenu :key="notes.sessionKey" ref="actionMenu" />
      </div>
    </header>

    <div v-if="workspace.editorMode === 'split' && hasSelection" class="split-hint">
      分屏较窄，可切换到<button @click="workspace.setEditorMode('preview')">单栏预览</button>
    </div>

    <div v-for="item in notes.pendingDrafts" :key="item.createId" class="workspace-banner workspace-banner--recovery pending-draft" role="status">
      <span>发现未保存的新笔记 · {{ notes.pathLabel(item.pointId) }} · {{ formatDateTime(new Date(item.ts)) }}</span>
      <span v-if="item.state === 'checking'">正在核对…</span>
      <button v-else-if="item.state === 'error'" @click="notes.checkPending(item)">核对失败，重试</button>
      <button v-else-if="item.state === 'missing'" @click="notes.recoverPending(item)">恢复为独立草稿</button>
      <template v-else>
        <details>
          <summary>{{ item.state === 'invalid' ? '原目标失效，查看本机稿' : '内容不同，核对版本' }}</summary>
          <pre>本机 · {{ item.title }}{{ '\n' + item.content }}</pre>
          <pre v-if="item.saved">已存 · {{ item.saved.title }}{{ '\n' + item.saved.content }}</pre>
        </details>
        <FilterSelect :model-value="recoveryTargets[item.createId] ?? ''" class="select" aria-label="另存到知识点"
          @update:model-value="recoveryTargets[item.createId] = $event">
          <option disabled value="">选择另存位置</option>
          <option v-for="point in notes.knowledgePoints" :key="point.id" :value="point.id">{{ notes.pathLabel(point.id) }}</option>
        </FilterSelect>
        <button :disabled="!recoveryTargets[item.createId]" @click="notes.recoverPending(item, recoveryTargets[item.createId])">确认另存为新篇</button>
      </template>
      <button v-if="item.createId !== notes.createId" @click="notes.discardPending(item)">丢弃本机稿</button>
    </div>
    <div
      v-if="notes.recoveryDraft"
      class="workspace-banner workspace-banner--recovery"
      role="status"
    >
      <span class="workspace-banner__text" :title="recoveryDraftText">
        {{ recoveryDraftText }}
      </span>
      <button type="button" class="workspace-banner__action" @click="notes.restoreRecoveryDraft()">
        恢复草稿
      </button>
      <button type="button" class="workspace-banner__close" @click="notes.discardRecoveryDraft()">
        丢弃
      </button>
    </div>

    <div v-if="notes.errorMessage || notes.loadFailed" class="workspace-banner" role="alert">
      <AppIcon name="alert" :size="14" />
      <span class="workspace-banner__text">{{ notes.errorMessage || '读取笔记失败' }}</span>
      <button v-if="notes.retryTarget" class="workspace-banner__close" @click="notes.retryLoad()">重新读取</button>
      <button v-else type="button" class="workspace-banner__close" @click="notes.dismissError()">
        关闭
      </button>
    </div>

    <div
      v-if="fileNotice"
      class="workspace-banner"
      :class="{ 'workspace-banner--success': fileNotice.type === 'success' }"
      :role="fileNotice.type === 'error' ? 'alert' : 'status'"
    >
      <AppIcon :name="fileNotice.type === 'success' ? 'sparkles' : 'alert'" :size="14" />
      <button v-if="importReceipt" @click="onImported(importReceipt.pointId, importReceipt.title, importReceipt.noteId)">重试打开</button>
      <span class="workspace-banner__text" :title="fileNotice.text">{{ fileNotice.text }}</span>
      <RouterLink
        v-if="fileNotice.actionTo"
        :to="fileNotice.actionTo"
        class="workspace-banner__action"
        @click="fileNotice = null"
      >
        {{ fileNotice.actionLabel ?? '查看' }}
      </RouterLink>
      <button type="button" class="workspace-banner__close" @click="fileNotice = null">
        关闭
      </button>
    </div>

    <div
      v-if="cardUndo"
      class="workspace-banner workspace-banner--success"
      role="status"
    >
      <AppIcon name="sparkles" :size="14" />
      <span class="workspace-banner__text">
        已插入 {{ cardUndo.cardCount }} 张复习卡片
      </span>
      <button type="button" class="workspace-banner__action" @click="undoCardInsertion">
        撤销
      </button>
      <button type="button" class="workspace-banner__close" @click="cardUndo = null">
        关闭
      </button>
    </div>

    <div
      v-if="aiCards.undoBanner"
      class="workspace-banner"
      :class="{ 'workspace-banner--success': aiCards.undoBanner.status !== 'error' }"
      :role="aiCards.undoBanner.status === 'error' ? 'alert' : 'status'"
    >
      <AppIcon
        :name="aiCards.undoBanner.status === 'error' ? 'alert' : 'sparkles'"
        :size="14"
      />
      <span class="workspace-banner__text" :title="aiUndoBannerText">
        {{ aiUndoBannerText }}
      </span>
      <button
        v-if="aiCards.undoBanner.status === 'applied' && aiCards.undoBanner.undoAvailable"
        type="button"
        class="workspace-banner__action"
        :disabled="aiCards.undoBusy"
        @click="undoAiCardApply"
      >
        {{ aiCards.undoBusy ? '撤销中…' : '撤销' }}
      </button>
      <button
        type="button"
        class="workspace-banner__close"
        :disabled="aiCards.undoBusy"
        @click="aiCards.dismissUndoBanner"
      >
        关闭
      </button>
    </div>

    <div v-if="!hasSelection" class="workspace-empty">
      <div class="workspace-empty__icon">
        <AppIcon name="notes" :size="26" />
      </div>
      <h2>选择知识点开始记录</h2>
      <button class="primary-button" @click="$emit('newNote')">＋ 新建笔记</button>
      <p>在左侧展开课程，选择一个知识点，即可编辑对应的 Markdown 笔记。</p>
      <button
        v-if="workspace.sidebarCollapsed"
        type="button"
        class="ghost-button"
        @click="expandDirectory"
      >
        展开目录
      </button>
    </div>

    <template v-else>
      <BaseModal v-if="listOpen" open title="当前知识点的笔记" @close="listOpen = false">
        <PointNoteList @opened="listOpen = false" @choose-template="chooseTemplate" />
      </BaseModal>
      <div class="note-heading">
        <input
          ref="titleField"
          class="note-title"
          type="text"
          :disabled="notes.isLoadingNote || notes.loadFailed"
          v-model="title"
          maxlength="200"
          placeholder="笔记标题"
          aria-label="笔记标题"
        />
        <span v-if="notes.isLoadingNote" class="note-title__loading">
          <span class="spinner" />
        </span>
      </div>

      <MarkdownEditorPanes
        ref="panesRef"
        :session-key="notes.sessionKey"
        allow-cards
        :card-busy="cardBusy"
        @card-menu="showCardMenu"
        :outline-target="outlineTarget"
        :can-dock-outline="!app.focusMode"
        :hide-format-bar="hideFormatBar"
        @dock-outline="workspace.showMeta('outline')"
        @outline-jump="workspace.drawer = null"
        @close-docked-outline="workspace.toggleMeta()"
        :overlay-open="overlayOpen"
        @card="cardFromSelection"
        v-model="content"
        :mode="workspace.editorMode"
        :disabled="notes.isLoadingNote || notes.loadFailed"
        aria-label="Markdown 编辑区"
        @keydown="onEditorKeydown"
        @scroll="onEditorScroll"
        @link-click="openMaterialReference"
      />
    </template>

    <NoteTemplateDialog v-if="templateTarget" :separate="templateTarget.separate" @close="templateTarget = null" @apply="useTemplate" />
    <MarkdownImportDialog
      :open="importOpen"
      :default-point-id="notes.selectedPointId"
      @close="importOpen = false"
      @imported="onImported"
    />

    <NoteHistoryDialog
      :open="historyOpen"
      :note-id="notes.note?.id ?? null"
      @close="historyOpen = false"
      @restored="onHistoryRestored"
    />

    <ConfirmDialog
      :open="confirmDeleteOpen"
      title="删除笔记"
      :message="deleteConfirmDescription"
      :busy="deleting"
      confirm-text="删除笔记"
      @cancel="cancelDeleteConfirm"
      @confirm="confirmDelete"
    />

    <SelectionCardPreviewDialog
      v-model:front="cardDialogFront"
      :open="cardDialogOpen"
      :kind="cardDialogKind"
      :cards="cardDialogCards"
      :diagnostics="cardDialogDiagnostics"
      :loading="cardDialogLoading"
      :error="cardDialogError"
      @cancel="cancelSelectionCardDialog"
      @retry="runCardPreview"
      @confirm="confirmSelectionCardInsert"
    />

    <AiSelectionCardDialog
      :open="aiDialogOpen"
      :session="aiDialogSession"
      @close="onAiCardDialogClose"
      @applied="onAiCardApplied"
      @manual="onAiCardManual"
      @open-settings="onAiCardOpenSettings"
    />
  </section>
</template>

<style scoped>
.pending-draft details { min-width: 0; max-width: 100%; }
.pending-draft select { width: auto; max-width: 100%; }
.pending-draft pre { white-space: pre-wrap; overflow-wrap: anywhere; }
.pending-draft button, .pending-draft summary { color: inherit; cursor: pointer; text-decoration: underline; }
.note-workspace {
  position: relative;
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  min-width: 0;
  height: 100%;
  overflow: hidden;
  background: var(--color-editor);
  container-type: inline-size;
  transition: background-color var(--transition-base);
}

.note-workspace.is-focused:not(:has(.note-panes--split)) {
  --writing-width: 800px;
  --writing-inset: 28px;
}
.is-focused .note-toolbar {
  padding-inline: clamp(10px, 2vw, 32px);
  border-bottom-color: transparent;
}
.is-focused .note-path { flex: 0 1 auto; }
.is-focused .note-path__current { min-width: 0; }
.format-toggle {
  font-size: 15px;
  font-weight: 600;
  letter-spacing: -0.04em;
}
.is-focused .toolbar-link[aria-pressed="true"] {
  color: var(--color-accent-strong);
  font-weight: 500;
}

.note-toolbar {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px;
  min-height: 44px;
  padding: 5px 10px;
  border-bottom: 1px solid var(--color-border);
  transition: border-color var(--transition-base);
}
.note-path {
  display: flex;
  flex: 1 1 0;
  gap: 5px;
  align-items: center;
  min-width: 0;
  color: var(--color-text-muted);
  font-size: 12px;
  white-space: nowrap;
  overflow: hidden;
}
.note-path span {
  overflow: hidden;
  text-overflow: ellipsis;
}
.note-path__parents { flex: 0 2 auto; }
.note-path__sep { flex: none; }
.note-path__current {
  flex: 0 1 auto;
  min-width: min(40%, 95px);
  color: var(--color-text-secondary);
  font-weight: 500;
}
.note-toolbar__right {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 5px;
  align-items: center;
  margin-left: auto;
}
.note-toolbar__right :deep(.save-status) { margin-right: 5px; }
.note-toolbar__right :deep(.save-status--saved) { color: var(--color-text-muted); }

.mode-switch {
  position: relative;
  display: inline-grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 2px;
  padding: 2px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.mode-switch::before {
  content: '';
  position: absolute;
  inset: 2px auto 2px 2px;
  width: calc((100% - 8px) / 3);
  background: var(--color-surface);
  border-radius: 5px;
  box-shadow: var(--shadow-sm);
  pointer-events: none;
}
.mode-switch[data-mode="split"]::before { transform: translateX(calc(100% + 2px)); }
.mode-switch[data-mode="preview"]::before { transform: translateX(calc(200% + 4px)); }
.mode-switch__option {
  position: relative;
  display: inline-flex;
  gap: 4px;
  align-items: center;
  justify-content: center;
  height: 24px;
  padding: 0 7px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  background: transparent;
  border: none;
  border-radius: 5px;
  transition:
    background-color var(--transition-fast),
    color var(--transition-fast);
}

.mode-switch__option:hover {
  color: var(--color-text);
}

.mode-switch__option.is-active {
  color: var(--color-accent-strong);
  font-weight: 600;
}

.toolbar-link {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 4px;
  align-items: center;
  height: 30px;
  padding: 0 6px;
  color: var(--color-text-secondary);
  font-size: 12px;
  text-decoration: none;
  white-space: nowrap;
  background: transparent;
  border: none;
  border-radius: var(--radius-sm);
  transition: background-color var(--transition-fast), color var(--transition-fast);
}
.toolbar-link:hover {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
}
.point-picker .app-icon { transform: rotate(90deg); }

.workspace-banner {
  display: flex;
  flex: 0 0 auto;
  gap: 8px;
  align-items: center;
  padding: 8px 14px;
  color: var(--color-danger);
  font-size: 12px;
  background: var(--color-danger-soft);
}

.workspace-banner__text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.workspace-banner__close {
  padding: 0;
  color: var(--color-danger);
  font-size: 11.5px;
  text-decoration: underline;
  background: none;
  border: none;
}

.workspace-banner--success {
  color: var(--color-success);
  background: var(--color-success-soft);
}

.workspace-banner--success .workspace-banner__close {
  color: var(--color-success);
}

.workspace-banner--recovery {
  color: var(--color-text);
  background: var(--color-surface-soft);
  border-bottom: 1px solid var(--color-border);
}

.workspace-banner--recovery .workspace-banner__action {
  color: var(--color-accent);
  cursor: pointer;
}

.workspace-banner--recovery .workspace-banner__close {
  color: var(--color-text-muted);
  cursor: pointer;
}

.workspace-banner__action {
  flex: 0 0 auto;
  padding: 0;
  color: var(--color-success);
  font-size: 11.5px;
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 2px;
  background: none;
  border: none;
}

.workspace-banner__action:disabled,
.workspace-banner__close:disabled {
  cursor: not-allowed;
  opacity: 0.55;
}

.note-toolbar .icon-button:disabled {
  cursor: not-allowed;
  opacity: 0.4;
}

.workspace-empty {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 8px;
  align-items: center;
  justify-content: center;
  padding: 40px 24px;
  text-align: center;
}

.workspace-empty__icon {
  display: grid;
  place-items: center;
  width: 54px;
  height: 54px;
  margin-bottom: 4px;
  color: var(--color-text-muted);
  background: var(--color-surface-soft);
  border-radius: 14px;
}

.workspace-empty h2 {
  font-size: 15px;
  font-weight: 600;
}

.workspace-empty p {
  max-width: 320px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.7;
}

.workspace-empty .ghost-button {
  margin-top: 8px;
}

.note-heading {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  gap: 12px;
  width: 100%;
  max-width: var(--writing-width, 880px);
  margin: 0 auto;
  padding: 24px 28px 12px;
}
@container (min-width: 621px) {
  .is-focused .note-heading { padding-block: clamp(24px, 5vh, 56px) 18px; }
}

@media (prefers-reduced-motion: no-preference) {
  .mode-switch::before { transition: transform var(--transition-base); }
  .note-workspace :deep(.selection-menu),
  .note-workspace :deep(.editor-outline-float),
  .note-workspace :deep(.editor-find-bar),
  .is-focused :deep(.format-bar) {
    animation: tools-enter var(--transition-fast);
  }
  .note-workspace :deep(.selection-menu button) {
    transition: background-color var(--transition-fast), color var(--transition-fast);
  }
  .is-focused .note-heading, .is-focused .point-picker {
    animation: focus-enter var(--transition-base);
  }
  .note-title { transition: box-shadow var(--transition-fast); }
  .note-toolbar__right :deep(.save-status--saved .app-icon) {
    animation: saved-check var(--transition-base);
  }
}
@keyframes focus-enter {
  from { opacity: 0.65; transform: translateY(4px); }
}
@keyframes tools-enter {
  from { opacity: 0; transform: translateY(-3px); }
}
@keyframes saved-check {
  from { opacity: 0.4; transform: scale(0.78); }
}

.note-title {
  flex: 1;
  min-width: 0;
  padding: 0;
  color: var(--color-text);
  font-size: var(--font-document-title);
  font-weight: 700;
  line-height: 1.3;
  letter-spacing: -0.025em;
  background: transparent;
  border: none;
}

.note-title:focus {
  outline: none;
}

.note-title::placeholder {
  color: var(--color-text-muted);
  font-weight: 500;
}

.note-title__loading {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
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
  display: flex;
  justify-content: center;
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

.note-textarea::placeholder {
  color: var(--color-text-muted);
}

.note-pane--preview .note-pane__inner {
  padding: 18px 30px 72px;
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

@container (max-width: 760px) {
  .note-path__parents, .note-path__sep { display: none; }
  .mode-switch__option .app-icon { display: none; }
}
@container (max-width: 620px) {
  .note-path { display: none; }
  .toolbar-link > span { display: none; }
  .note-toolbar, .is-focused .note-toolbar { padding-inline: 5px; }
}
@container (max-width: 510px) {
  .mode-switch__label { display: none; }
  .mode-switch__option .app-icon { display: block; }
  .mode-switch__option { padding-inline: 5px; }
  .note-toolbar__right { gap: 2px; }
}

@container (max-width: 620px) {
  .note-heading {
    padding: 12px 18px 6px 20px;
  }

  .note-panes--split {
    flex-direction: column;
  }

  .note-panes--split .note-pane--preview {
    border-top: 1px solid var(--color-border);
    border-left: none;
  }

  .note-textarea {
    padding: 6px 20px 48px;
  }

  .note-pane--preview .note-pane__inner {
    padding: 16px 20px 40px;
  }
}
.note-workspace:has(.note-panes--split) .note-heading { max-width: none; }
.note-title:focus-visible { box-shadow: 0 2px var(--color-accent); }
.split-hint { display: none; }
@container (max-width: 1060px) {
  .split-hint {
    display: block;
    padding: 4px 20px;
    color: var(--color-text-secondary);
    font-size: 12px;
    background: var(--color-surface-soft);
  }
  .split-hint button {
    color: var(--color-accent-strong);
    border: 0;
    background: none;
    text-decoration: underline;
  }
}
</style>
