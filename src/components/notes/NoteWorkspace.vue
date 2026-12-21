<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useAppStore } from '@/stores/app'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import MarkdownImportDialog from './MarkdownImportDialog.vue'
import SaveStatusIndicator from './SaveStatusIndicator.vue'
import type { IconName } from '@/components/common/icons'
import { exportNoteToMarkdown } from '@/services/markdownFiles'
import { reviewApi } from '@/services/review'
import { useNotesStore } from '@/stores/notes'
import { useWorkspaceStore } from '@/stores/workspace'
import { buildAssistantOrganizeRoute } from '@/utils/assistant'
import { renderMarkdown } from '@/utils/markdown'
import {
  buildDeleteNoteConfirmDescription,
  formatReviewCardCountBadge,
  insertReviewCardTemplate,
  type ReviewCardTemplateKind,
} from '@/utils/review'
import type { EditorMode } from '@/types'
import type { NoteReviewSummary } from '@/types/review'

const app = useAppStore()
const route = useRoute()
const router = useRouter()
const notes = useNotesStore()
const workspace = useWorkspaceStore()

const DELETE_NOTE_CONFIRM_BASE = '删除后无法恢复，确定要删除这条笔记吗？'

const textareaRef = ref<HTMLTextAreaElement | null>(null)
const previewRef = ref<HTMLElement | null>(null)
const focusLabel = computed(() => app.focusMode ? '退出专注模式' : '进入专注模式')
const source = computed(() => typeof route.query.from === 'string' ? route.query.from : null)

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
const exporting = ref(false)

interface FileNotice {
  type: 'success' | 'error'
  text: string
}

const fileNotice = ref<FileNotice | null>(null)
let noticeTimer: number | null = null

const modes: { value: EditorMode; label: string; icon: IconName }[] = [
  { value: 'edit', label: '编辑', icon: 'pencil' },
  { value: 'split', label: '分屏', icon: 'split' },
  { value: 'preview', label: '预览', icon: 'eye' },
]

const renderedContent = computed(() => renderMarkdown(notes.draft.content))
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

function notify(type: FileNotice['type'], text: string): void {
  fileNotice.value = { type, text }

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
  const target = buildAssistantOrganizeRoute(notes.selectedPointId)
  if (!target) return
  fileNotice.value = null
  if (await notes.flushSave()) await router.push(target)
}

async function onImported(pointId: string, title: string): Promise<void> {
  importOpen.value = false

  try {
    // 目标知识点可能是在其它页面新建的，先刷新目录再切换
    if (!notes.knowledgePoints.some((point) => point.id === pointId)) {
      await notes.refreshCatalog()
    }

    if (pointId !== notes.selectedPointId) {
      await notes.selectPoint(pointId)
    } else {
      await notes.reloadSelectedNote()
    }

    notify('success', `已导入「${title}」`)
  } catch (error) {
    notify('error', error instanceof Error ? error.message : String(error))
  }
}

onBeforeUnmount(() => {
  rememberPosition()
  if (scrollFrame) window.cancelAnimationFrame(scrollFrame)
  if (noticeTimer !== null) window.clearTimeout(noticeTimer)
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

async function insertCardTemplate(kind: ReviewCardTemplateKind): Promise<void> {
  if (!hasSelection.value || notes.isLoadingNote) return

  if (workspace.editorMode === 'preview') {
    workspace.setEditorMode('split')
    await nextTick()
  }

  const content = notes.draft.content
  const textarea = textareaRef.value
  const result = insertReviewCardTemplate(
    content,
    textarea?.selectionStart ?? content.length,
    textarea?.selectionEnd ?? content.length,
    kind,
  )

  notes.updateContent(result.content)
  await nextTick()

  const target = textareaRef.value
  if (!target) return
  target.focus()
  target.setSelectionRange(result.selectionStart, result.selectionEnd)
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
      <button type="button" class="workspace-banner__close" @click="fileNotice = null">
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
              title="在光标处插入问答卡模板"
              aria-label="插入问答卡模板"
              :disabled="notes.isLoadingNote || notes.loadFailed"
              @click="insertCardTemplate('basic')"
            >
              <AppIcon name="plus" :size="12" />
              <span class="template-button__label">问答卡</span>
            </button>
            <button
              type="button"
              class="template-button"
              title="在光标处插入挖空卡模板"
              aria-label="插入挖空卡模板"
              :disabled="notes.isLoadingNote || notes.loadFailed"
              @click="insertCardTemplate('cloze')"
            >
              <AppIcon name="plus" :size="12" />
              <span class="template-button__label">挖空卡</span>
            </button>
          </div>
        </div>
      </div>

      <div class="note-panes" :class="`note-panes--${workspace.editorMode}`">
        <div v-show="workspace.editorMode !== 'preview'" class="note-pane note-pane--editor">
          <div class="note-pane__inner">
            <textarea
              ref="textareaRef"
              class="note-textarea"
              :disabled="notes.isLoadingNote || notes.loadFailed"
              v-model="content"
              spellcheck="false"
              aria-label="Markdown 编辑区"
              placeholder="开始记录…&#10;&#10;支持 Markdown 标题、列表、引用、代码块与表格。"
              @keydown="onEditorKeydown"
              @scroll="onEditorScroll"
            />
          </div>
        </div>

        <div
          v-show="workspace.editorMode !== 'edit'"
          class="note-pane note-pane--preview"
        >
          <div ref="previewRef" class="note-pane__inner">
            <article
              v-if="workspace.editorMode !== 'edit' && notes.draft.content.trim()"
              class="markdown-body preview-body"
              v-html="renderedContent"
            />
            <p v-else class="preview-placeholder">预览会显示在这里</p>
          </div>
        </div>
      </div>
    </template>

    <MarkdownImportDialog
      :open="importOpen"
      :default-point-id="notes.selectedPointId"
      @close="importOpen = false"
      @imported="onImported"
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
.note-textarea:focus-visible { box-shadow: inset 2px 0 var(--color-accent); }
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
