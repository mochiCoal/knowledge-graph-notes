<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useAppStore } from '@/stores/app'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import AiSelectionCardDialog from './AiSelectionCardDialog.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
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
import { buildNoteRoute, noteRouteExtras } from '@/utils/noteNavigation'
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

const app = useAppStore()
const route = useRoute()
const router = useRouter()
const notes = useNotesStore()
const aiCards = useAiCardsStore()
const workspace = useWorkspaceStore()

const DELETE_NOTE_CONFIRM_BASE = '删除后笔记会移入回收站，可在保留期限内恢复。确定要删除这条笔记吗？'

const panesRef = ref<InstanceType<typeof MarkdownEditorPanes> | null>(null)
const textareaRef = computed<HTMLTextAreaElement | null>(() => panesRef.value?.textarea ?? null)
const previewRef = computed<HTMLElement | null>(() => panesRef.value?.preview ?? null)
const focusLabel = computed(() => app.focusMode ? '退出专注模式' : '进入专注模式')
const source = computed(() => typeof route.query.from === 'string' ? route.query.from : null)
const fromReview = computed(() => route.query.fromReview === '1')

function toggleFocus() {
  const editor = textareaRef.value
  const preview = previewRef.value
  const top = editor?.scrollTop ?? 0
  const reading = preview?.scrollTop ?? 0
  app.focusMode = !app.focusMode
  void nextTick(() => {
    if (editor && workspace.editorMode !== 'preview') {
      editor.focus({ preventScroll: true })
      editor.scrollTop = top
    }
    if (preview) preview.scrollTop = reading
  })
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
  scrollTop: number
  previewScrollTop: number
}

interface SelectionCardSession extends EditorViewSnapshot {
  pointId: string | null
  noteId: string | null
  baseContent: string
}

interface CardInsertionUndo extends EditorViewSnapshot {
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
const courseName = computed(() => notes.selectedCourse?.name ?? '')
const pointPath = computed(() => notes.selectedPointPath)
const pathTitle = computed(() =>
  [courseName.value, ...pointPath.value.map((point) => point.title)]
    .filter(Boolean)
    .join(' / '),
)
const reviewCardCount = computed(() => reviewSummary.value?.active_count ?? 0)
const reviewCountLabel = computed(() => formatReviewCardCountBadge(reviewCardCount.value))
const reviewEntryTitle = computed(() => {
  if (!notes.note) return '保存笔记后可在辅助面板预览复习卡片'
  if (!reviewSummary.value) return '查看复习卡片'
  if (reviewCardCount.value > 0) return `查看 ${reviewCardCount.value} 张已保存的复习卡片`
  return '当前没有已保存的复习卡片'
})
const deleteConfirmDescription = computed(() =>
  deleteError.value ? `删除失败：${deleteError.value}` : deleteConfirmMessage.value,
)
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

// 分屏模式下让预览跟随编辑器滚动（按比例同步，足够直观且不会互相抢占）
let scrollFrame = 0

function onEditorScroll(): void {
  if (workspace.editorMode !== 'split' || scrollFrame) return

  scrollFrame = window.requestAnimationFrame(() => {
    scrollFrame = 0

    const editor = textareaRef.value
    const preview = previewRef.value
    if (!editor || !preview) return

    const editorMax = editor.scrollHeight - editor.clientHeight
    const previewMax = preview.scrollHeight - preview.clientHeight
    if (editorMax <= 0 || previewMax <= 0) return

    preview.scrollTop = (editor.scrollTop / editorMax) * previewMax
  })
}

watch(() => workspace.editorMode, (mode, previous) => {
  if (mode === 'split' && previous === 'edit') onEditorScroll()
})

// 在 DOM 换文前保存原文位置。按笔记 ID 区分同一知识点下的文章。
function rememberPosition(id = notes.note?.id) {
  const el = textareaRef.value
  if (!el || !id) return
  workspace.positions.set(id, {
    start: el.selectionStart, end: el.selectionEnd,
    top: el.scrollTop, preview: previewRef.value?.scrollTop ?? 0,
  })
}

function restorePosition() {
  const saved = notes.note && workspace.positions.get(notes.note.id)
  void nextTick(() => {
    const el = textareaRef.value
    if (el) {
      el.setSelectionRange(saved?.start ?? 0, saved?.end ?? 0)
      el.scrollTop = saved?.top ?? 0
    }
    if (previewRef.value) previewRef.value.scrollTop = saved?.preview ?? 0
  })
}

onMounted(restorePosition)
watch(() => notes.isLoadingNote, loading => {
  if (!loading) restorePosition()
})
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

async function onImported(pointId: string, title: string, noteId: string): Promise<void> {
  importOpen.value = false

  try {
    // 目标知识点可能是在其它页面新建的，先刷新目录再切换
    if (!notes.knowledgePoints.some((point) => point.id === pointId)) {
      await notes.refreshCatalog()
    }

    if (pointId === notes.selectedPointId && notes.note?.id === noteId) {
      await notes.reloadSelectedNote()
    } else {
      await notes.selectPoint(pointId, noteId)
    }
    if (route.name === 'notes') {
      await router.replace(buildNoteRoute(pointId, noteId, noteRouteExtras(route.query)))
    }

    notify('success', `已导入「${title}」`)
  } catch (error) {
    notify('error', error instanceof Error ? error.message : String(error))
  }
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
  () => [notes.selectedPointId, notes.note?.id ?? null] as const,
  ([pointId, noteId], previous) => {
    if (previous && (previous[0] !== pointId || previous[1] !== noteId)) {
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
  if (!workspace.metaOpen) workspace.toggleMeta()

  void nextTick(() => {
    window.requestAnimationFrame(() => {
      const section = document.getElementById('note-review-section')
      if (!section) return
      section.scrollIntoView({ behavior: 'smooth', block: 'start' })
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
  const apply = () => {
    const target = textareaRef.value
    if (target) {
      if (workspace.editorMode !== 'preview') {
        target.focus({ preventScroll: true })
      }
      target.setSelectionRange(snapshot.selectionStart, snapshot.selectionEnd)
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

function openSelectionCardPreview(
  kind: ReviewCardTemplateKind,
  content: string,
  start: number,
  end: number,
  textarea: HTMLTextAreaElement | null,
): void {
  cardSession = {
    pointId: notes.selectedPointId,
    noteId: notes.note?.id ?? null,
    baseContent: content,
    selectionStart: start,
    selectionEnd: end,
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
    session.noteId === (notes.note?.id ?? null)
  if (!sameTarget || !canApplySelectionCardPlan(plan, notes.draft.content)) {
    cardDialogError.value = '笔记内容在制卡期间已变化，请取消后重新选择文字制卡。'
    cardDialogCards.value = []
    cardDialogDiagnostics.value = []
    cardPreviewedPlan = null
    return
  }

  const undo: CardInsertionUndo = {
    pointId: session.pointId,
    noteId: session.noteId,
    previousContent: session.baseContent,
    appliedContent: plan.content,
    cardCount: cardDialogCards.value.length,
    selectionStart: session.selectionStart,
    selectionEnd: session.selectionEnd,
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
    undo.noteId !== (notes.note?.id ?? null) ||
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
    scrollTop: textarea?.scrollTop ?? 0,
    previewScrollTop: previewRef.value?.scrollTop ?? 0,
  }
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

  deleteConfirmMessage.value = description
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
    await notes.deleteCurrentNote()
    confirmDeleteOpen.value = false
    deleteConfirmMessage.value = DELETE_NOTE_CONFIRM_BASE
    let retentionDays = 30
    try {
      retentionDays = (await trashApi.getSettings()).retention_days
    } catch {
      // 设置读取失败时按默认 30 天提示
    }
    notify('success', `已移入回收站，可保留 ${retentionDays} 天内恢复`, '/trash')
    try {
      await notes.refreshCatalog()
    } catch {
      // 目录计数刷新失败不影响删除结果
    }
  } catch (error) {
    deleteError.value = error instanceof Error ? error.message : String(error)
  } finally {
    deleting.value = false
  }
}
</script>

<template>
  <section class="note-workspace" aria-label="笔记编辑区">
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
        class="review-entry"
        to="/review"
      >
        <AppIcon name="undo" :size="15" />
        <span class="review-entry__label">返回复习</span>
      </RouterLink>
      <div class="note-toolbar__right">
        <SaveStatusIndicator
          v-if="hasSelection"
          :status="notes.saveStatus"
          :saved-at="notes.lastSavedAt"
          @retry="notes.saveNow()"
        />

        <div class="mode-switch" role="group" aria-label="视图模式">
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
          type="button"
          class="icon-button"
          title="导入 Markdown"
          aria-label="导入 Markdown"
          :disabled="!hasSelection || notes.isLoadingNote || notes.loadFailed"
          @click="openImport"
        >
          <AppIcon name="upload" :size="16" />
        </button>

        <button
          type="button"
          class="icon-button"
          title="导出 Markdown"
          aria-label="导出 Markdown"
          :disabled="(!notes.note && !notes.draft.content.trim()) || exporting"
          @click="exportNote"
        >
          <AppIcon name="download" :size="16" />
        </button>

        <button
          type="button"
          class="review-entry"
          title="用 AI 整理当前笔记"
          aria-label="用 AI 整理当前笔记"
          :disabled="!hasSelection || notes.isLoadingNote || notes.loadFailed"
          @click="openAiOrganize"
        >
          <AppIcon name="sparkles" :size="15" />
          <span class="review-entry__label">AI 整理</span>
        </button>

        <button
          type="button"
          class="review-entry"
          :class="{ 'review-entry--empty': reviewSummary !== null && reviewCardCount === 0 }"
          :title="reviewEntryTitle"
          :aria-label="reviewEntryTitle"
          :disabled="!hasSelection || notes.isLoadingNote || notes.loadFailed"
          @click="openReviewSection"
        >
          <AppIcon name="review" :size="15" />
          <span class="review-entry__label">复习卡片</span>
          <span v-if="reviewSummary" class="review-entry__badge">{{ reviewCountLabel }}</span>
        </button>

        <button
          type="button"
          class="icon-button"
          title="历史版本"
          aria-label="历史版本"
          :disabled="!notes.note || notes.isLoadingNote || notes.loadFailed"
          @click="openHistory"
        >
          <AppIcon name="clock" :size="16" />
        </button>

        <button
          v-if="notes.note"
          type="button"
          class="icon-button"
          title="删除笔记"
          aria-label="删除笔记"
          :disabled="deleting"
          @click="openDeleteConfirm"
        >
          <AppIcon name="trash" :size="16" />
        </button>

        <button
          type="button"
          class="review-entry"
          :aria-label="focusLabel"
          :title="focusLabel"
          :aria-pressed="app.focusMode"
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
      </div>
    </header>

    <div v-if="workspace.editorMode === 'split' && hasSelection" class="split-hint">
      分屏较窄，可切换到<button @click="workspace.setEditorMode('preview')">单栏预览</button>
    </div>

    <div v-if="notes.errorMessage || notes.loadFailed" class="workspace-banner" role="alert">
      <AppIcon name="alert" :size="14" />
      <span class="workspace-banner__text">{{ notes.errorMessage || '读取笔记失败' }}</span>
      <button v-if="notes.loadFailed" class="workspace-banner__close" @click="notes.retryLoad()">重新读取</button>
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
      <p>在左侧展开课程，选择一个知识点，即可编辑对应的 Markdown 笔记。</p>
      <button
        v-if="workspace.sidebarCollapsed"
        type="button"
        class="ghost-button"
        @click="workspace.toggleSidebar()"
      >
        展开目录
      </button>
    </div>

    <template v-else>
      <div class="note-heading">
        <div class="note-path" :title="pathTitle">
          <span class="note-path__course">{{ courseName }}</span>
          <template v-for="(point, index) in pointPath" :key="point.id">
            <AppIcon name="chevron-right" :size="11" class="note-path__sep" />
            <span
              class="note-path__node"
              :class="{ 'is-current': index === pointPath.length - 1 }"
            >
              {{ point.title }}
            </span>
          </template>
        </div>

        <div class="note-title-row">
          <input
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
          <div class="template-actions" role="group" aria-label="插入制卡模板">
            <button
              type="button"
              class="template-button"
              title="插入问答卡；有选区时以选区为答案并先预览"
              aria-label="插入问答卡模板"
              :disabled="notes.isLoadingNote || notes.loadFailed || cardDialogOpen || aiDialogOpen || aiDialogOpening"
              @click="insertCardTemplate('basic')"
            >
              <AppIcon name="plus" :size="12" />
              <span class="template-button__label">问答卡</span>
            </button>
            <button
              type="button"
              class="template-button"
              title="插入挖空卡；有选区时在副本中挖空并先预览"
              aria-label="插入挖空卡模板"
              :disabled="notes.isLoadingNote || notes.loadFailed || cardDialogOpen || aiDialogOpen || aiDialogOpening"
              @click="insertCardTemplate('cloze')"
            >
              <AppIcon name="plus" :size="12" />
              <span class="template-button__label">挖空卡</span>
            </button>
            <button
              type="button"
              class="template-button"
              :class="{ 'template-button--ai': aiDialogOpen }"
              title="选中正文后用 AI 生成复习卡片"
              aria-label="AI 制卡"
              :disabled="notes.isLoadingNote || notes.loadFailed || cardDialogOpen || aiDialogOpen || aiDialogOpening"
              @click="openAiCardDialog"
            >
              <AppIcon name="sparkles" :size="12" />
              <span class="template-button__label">
                {{ aiDialogOpening ? '保存中…' : 'AI 制卡' }}
              </span>
            </button>
          </div>
        </div>
      </div>

      <MarkdownEditorPanes
        ref="panesRef"
        v-model="content"
        :mode="workspace.editorMode"
        :disabled="notes.isLoadingNote || notes.loadFailed"
        aria-label="Markdown 编辑区"
        @keydown="onEditorKeydown"
        @scroll="onEditorScroll"
        @link-click="openMaterialReference"
      />
    </template>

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

.note-toolbar {
  display: flex;
  flex: 0 0 auto;
  gap: 8px;
  align-items: center;
  min-height: 46px;
  flex-wrap: wrap;
  padding: 0 10px;
  background: var(--color-editor);
  border-bottom: 1px solid var(--color-border);
}

.note-path {
  display: flex;
  gap: 4px;
  align-items: center;
  min-width: 0;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 11.5px;
  white-space: nowrap;
}

.note-path--muted {
  color: var(--color-text-muted);
}

.note-path__course {
  flex: 0 1 auto;
  max-width: 160px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.note-path__node {
  flex: 0 1 auto;
  overflow: hidden;
  text-overflow: ellipsis;
}

.note-path__node.is-current {
  color: var(--color-text);
  font-weight: 500;
}

.note-path__sep {
  flex: 0 0 auto;
  color: var(--color-border-strong);
}

.note-toolbar__right {
  display: flex;
  flex: 1;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 7px;
  align-items: center;
  margin-left: auto;
}

.mode-switch {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.mode-switch__option {
  display: inline-flex;
  gap: 4px;
  align-items: center;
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
  color: var(--color-text);
  background: var(--color-surface);
  box-shadow: var(--shadow-sm);
}

.review-entry {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 5px;
  align-items: center;
  height: 30px;
  padding: 0 8px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  text-decoration: none;
  white-space: nowrap;
  background: transparent;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.review-entry:hover:not(:disabled) {
  color: var(--color-text);
  background: var(--color-surface-hover);
  border-color: var(--color-accent-border);
}

.review-entry:disabled {
  cursor: not-allowed;
  opacity: 0.4;
}

.review-entry__badge {
  padding: 0 5px;
  color: var(--color-accent-strong);
  font-size: 10px;
  font-weight: 600;
  line-height: 17px;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.review-entry--empty .review-entry__badge {
  color: var(--color-text-muted);
  background: var(--color-surface-soft);
  border-color: var(--color-border);
}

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
  flex-direction: column;
  gap: 8px;
  width: 100%;
  max-width: 880px;
  margin: 0 auto;
  padding: 30px 28px 16px;
}

.note-title-row {
  display: flex;
  flex: 0 0 auto;
  gap: 12px;
  align-items: center;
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

.template-actions {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 4px;
  align-items: center;
}

.template-button {
  display: inline-flex;
  gap: 3px;
  align-items: center;
  height: 26px;
  padding: 0 8px;
  color: var(--color-text-secondary);
  font-size: 11px;
  font-weight: 500;
  white-space: nowrap;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.template-button:hover:not(:disabled) {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.template-button--ai {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.template-button:disabled {
  cursor: not-allowed;
  opacity: 0.45;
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

@container (max-width: 880px) {
  .mode-switch__label {
    display: none;
  }
}

@container (max-width: 640px) {
  .template-button__label {
    display: none;
  }

  .template-button {
    padding: 0 6px;
  }
}

/* 编辑区本身较窄时（例如窗口被压缩或辅助面板展开），分屏改为上下排列 */
@container (max-width: 800px) {
  .review-entry__label {
    display: none;
  }

  .review-entry {
    padding: 0 6px;
  }
}

@container (max-width: 520px) {
  .review-entry__badge {
    display: none;
  }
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
.mode-switch__option.is-active { color: var(--color-accent-strong); font-weight: 600; }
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
