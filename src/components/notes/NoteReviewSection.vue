<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import { parseReviewError, reviewApi } from '@/services/review'
import { useNotesStore } from '@/stores/notes'
import type { NoteReviewSummary, PreviewNoteCardsResult } from '@/types/review'
import {
  DRAFT_PREVIEW_DEBOUNCE_MS,
  buildDraftPreviewBadges,
  buildNoteReviewSummaryBadges,
  shouldPreviewDraftContent,
} from '@/utils/review'
import NoteReviewDiagnostics from './NoteReviewDiagnostics.vue'

const notes = useNotesStore()
const router = useRouter()
defineProps<{ cardBusy?: boolean }>()
const emit = defineEmits<{ cardMenu: [event: MouseEvent] }>()

const savedSummary = ref<NoteReviewSummary | null>(null)
const savedLoading = ref(false)
const savedError = ref('')

const draftPreview = ref<PreviewNoteCardsResult | null>(null)
const draftLoading = ref(false)
const draftError = ref('')

let savedRequestSeq = 0
let draftRequestSeq = 0
let draftTimer: number | null = null
let lastPreviewedContent: string | null = null

const savedBadges = computed(() =>
  savedSummary.value ? buildNoteReviewSummaryBadges(savedSummary.value) : [],
)
const draftBadges = computed(() =>
  draftPreview.value ? buildDraftPreviewBadges(draftPreview.value.counts) : [],
)
const savedHasContent = computed(() => {
  const summary = savedSummary.value
  if (!summary) return false
  return (
    summary.active_count > 0 ||
    summary.orphaned_count > 0 ||
    summary.diagnostics.length > 0
  )
})
const draftPreviewHasContent = computed(() => {
  const result = draftPreview.value
  if (!result) return false
  return result.counts.total > 0 || result.diagnostics.length > 0
})

watch(
  () => [notes.note?.id ?? null, notes.note?.updated_at ?? null, notes.saveStatus] as const,
  ([noteId, updatedAt, status], previous) => {
    if (previous && previous[0] !== noteId) resetSavedSummary()
    if (!noteId) {
      resetSavedSummary()
      return
    }
    if (status !== 'saved') return
    void loadSavedSummary(noteId, updatedAt)
  },
  { immediate: true },
)

watch(
  () => [notes.sessionKey, notes.draft.content] as const,
  ([pointId, content], oldValue) => {
    const pointChanged = oldValue !== undefined && oldValue[0] !== pointId
    if (pointChanged) {
      resetDraftPreview()
    }
    scheduleDraftPreview(content)
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  cancelDraftTimer()
  draftRequestSeq += 1
  savedRequestSeq += 1
})

function resetSavedSummary(): void {
  savedRequestSeq += 1
  savedSummary.value = null
  savedLoading.value = false
  savedError.value = ''
}

async function loadSavedSummary(noteId: string, updatedAt: string | null): Promise<void> {
  const seq = ++savedRequestSeq
  savedLoading.value = true
  savedError.value = ''

  try {
    const result = await reviewApi.getNoteReviewSummary(noteId)
    if (
      seq !== savedRequestSeq ||
      notes.note?.id !== noteId ||
      notes.note?.updated_at !== updatedAt
    ) {
      return
    }
    savedSummary.value = result
  } catch (error) {
    if (
      seq !== savedRequestSeq ||
      notes.note?.id !== noteId ||
      notes.note?.updated_at !== updatedAt
    ) {
      return
    }
    savedSummary.value = null
    savedError.value = parseReviewError(error).message
  } finally {
    if (seq === savedRequestSeq) {
      savedLoading.value = false
    }
  }
}

function retrySavedSummary(): void {
  if (!notes.note?.id || savedLoading.value) return
  void loadSavedSummary(notes.note.id, notes.note.updated_at)
}

function cancelDraftTimer(): void {
  if (draftTimer !== null) {
    window.clearTimeout(draftTimer)
    draftTimer = null
  }
}

function resetDraftPreview(): void {
  cancelDraftTimer()
  draftRequestSeq += 1
  draftPreview.value = null
  draftLoading.value = false
  draftError.value = ''
  lastPreviewedContent = null
}

function scheduleDraftPreview(content: string): void {
  cancelDraftTimer()
  draftRequestSeq += 1
  draftLoading.value = false
  draftError.value = ''

  if (!content.trim()) {
    draftPreview.value = null
    lastPreviewedContent = null
    return
  }

  draftTimer = window.setTimeout(() => {
    draftTimer = null
    void runDraftPreview()
  }, DRAFT_PREVIEW_DEBOUNCE_MS)
}

async function runDraftPreview(force = false): Promise<void> {
  const content = notes.draft.content
  if (!content.trim()) {
    resetDraftPreview()
    return
  }
  if (!force && !shouldPreviewDraftContent(content, lastPreviewedContent)) return

  cancelDraftTimer()
  const seq = ++draftRequestSeq
  const pointId = notes.selectedPointId
  const noteId = notes.note?.id ?? null
  lastPreviewedContent = content
  draftLoading.value = true
  draftError.value = ''

  try {
    const result = await reviewApi.previewNoteCards({ content, noteId })
    if (
      seq !== draftRequestSeq ||
      notes.selectedPointId !== pointId ||
      notes.draft.content !== content
    ) {
      return
    }
    draftPreview.value = result
  } catch (error) {
    if (
      seq !== draftRequestSeq ||
      notes.selectedPointId !== pointId ||
      notes.draft.content !== content
    ) {
      return
    }
    draftPreview.value = null
    lastPreviewedContent = null
    draftError.value = parseReviewError(error).message
  } finally {
    if (seq === draftRequestSeq) {
      draftLoading.value = false
    }
  }
}

function retryDraftPreview(): void {
  if (draftLoading.value) return
  void runDraftPreview(true)
}

function goReview(): void {
  void router.push('/review')
}
</script>

<template>
  <section
    id="note-review-section"
    class="review-section"
    tabindex="-1"
    aria-label="复习卡片"
  >
    <header class="review-section__header">
      <h3>复习卡片</h3>
      <button type="button" class="review-section__go" aria-label="制卡" aria-haspopup="menu"
        aria-expanded="false" :disabled="notes.isLoadingNote || notes.loadFailed || cardBusy"
        @click="emit('cardMenu', $event)">
        <AppIcon name="cards" :size="14" />
        制卡
      </button>
      <button type="button" class="review-section__go" @click="goReview">
        <AppIcon name="review" :size="12" />
        去复习
      </button>
    </header>

    <div class="review-block">
      <div class="review-block__title">已保存摘要</div>

      <div v-if="savedLoading" class="review-state" role="status">
        <span class="spinner" />
        <span>正在加载摘要…</span>
      </div>
      <div v-else-if="savedError" class="review-inline-error" role="alert">
        <span>{{ savedError }}</span>
        <button type="button" class="review-inline-retry" @click="retrySavedSummary">重试</button>
      </div>
      <p v-else-if="!notes.note" class="meta-hint">
        保存笔记后，这里会显示已落库的复习卡片摘要。
      </p>
      <template v-else-if="savedSummary">
        <div class="review-badges">
          <span
            v-for="badge in savedBadges"
            :key="badge.key"
            class="review-badge"
            :class="`review-badge--${badge.tone}`"
          >
            <span class="review-badge__label">{{ badge.label }}</span>
            <strong class="review-badge__value">{{ badge.value }}</strong>
          </span>
        </div>
        <p v-if="!savedHasContent" class="meta-hint">
          在段落末尾添加 <code>#card</code> 或 <code>#card/cloze</code> 即可制卡。
        </p>
        <NoteReviewDiagnostics :diagnostics="savedSummary.diagnostics" />
      </template>
    </div>

    <div class="review-block review-block--draft">
      <div class="review-block__title">
        <span>草稿预览</span>
        <span class="review-block__tag">实时 · 未保存</span>
        <span v-if="draftLoading" class="review-block__loading" role="status">
          <span class="spinner" />
          正在解析…
        </span>
      </div>

      <div v-if="draftError" class="review-inline-error" role="alert">
        <span>{{ draftError }}</span>
        <button
          type="button"
          class="review-inline-retry"
          :disabled="draftLoading"
          @click="retryDraftPreview"
        >
          重试
        </button>
      </div>
      <template v-else-if="draftPreview">
        <div class="review-badges">
          <span
            v-for="badge in draftBadges"
            :key="badge.key"
            class="review-badge"
            :class="`review-badge--${badge.tone}`"
          >
            <span class="review-badge__label">{{ badge.label }}</span>
            <strong class="review-badge__value">{{ badge.value }}</strong>
          </span>
        </div>
        <p v-if="!draftPreviewHasContent" class="meta-hint">
          未识别到复习卡片，在段落末尾添加 <code>#card</code> 或
          <code>#card/cloze</code> 即可制卡。
        </p>
        <NoteReviewDiagnostics :diagnostics="draftPreview.diagnostics" />
      </template>
      <p v-else-if="!draftLoading" class="meta-hint">
        输入正文后会自动预览草稿中的复习卡片，无需先保存。
      </p>
    </div>
  </section>
</template>

<style scoped>
.review-section {
  scroll-margin-top: 12px;
  padding-top: 2px;
}

.review-section:focus-visible {
  outline: 2px solid var(--color-accent);
  outline-offset: 4px;
  border-radius: var(--radius-sm);
}

.review-section__header {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 9px;
}

.review-section__header h3 {
  margin-right: auto;
  margin-bottom: 0;
  color: var(--color-text-muted);
  font-size: 11.5px;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.review-section__go {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 12px;
  font-weight: 500;
  background: none;
  border: none;
}

.review-section__go:hover {
  text-decoration: underline;
  text-underline-offset: 3px;
}

.review-block {
  padding: 10px 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.review-block + .review-block {
  margin-top: 8px;
}

.review-block--draft {
  border-style: dashed;
}

.review-block__title {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  align-items: center;
  margin-bottom: 7px;
  color: var(--color-text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.review-block__tag {
  padding: 1px 5px;
  color: var(--color-text-muted);
  font-size: 9.5px;
  font-weight: 400;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.review-block__loading {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  margin-left: auto;
  color: var(--color-text-muted);
  font-size: 10px;
  font-weight: 400;
}

.review-block__loading .spinner {
  width: 11px;
  height: 11px;
  border-width: 1.5px;
}

.review-state {
  display: flex;
  gap: 6px;
  align-items: center;
  padding: 4px 0;
  color: var(--color-text-muted);
  font-size: 11px;
}

.review-state .spinner {
  width: 12px;
  height: 12px;
  border-width: 1.5px;
}

.review-badges {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.review-badge {
  display: inline-flex;
  gap: 4px;
  align-items: baseline;
  padding: 2px 6px;
  color: var(--color-text-secondary);
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 5px;
}

.review-badge__label {
  font-size: 10px;
}

.review-badge__value {
  color: var(--color-text);
  font-size: 11.5px;
  font-weight: 650;
}

.review-badge--accent {
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.review-badge--accent .review-badge__value {
  color: var(--color-accent-strong);
}

.review-badge--warning {
  background: var(--color-warning-soft);
  border-color: var(--color-warning-soft);
}

.review-badge--warning .review-badge__value {
  color: var(--color-warning);
}

.review-badge--danger {
  background: var(--color-danger-soft);
  border-color: var(--color-danger-soft);
}

.review-badge--danger .review-badge__value {
  color: var(--color-danger);
}

.review-inline-error {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
  color: var(--color-danger);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.review-inline-retry {
  flex: 0 0 auto;
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 11px;
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 2px;
  background: none;
  border: none;
}

.review-inline-retry:disabled {
  cursor: not-allowed;
  opacity: 0.5;
}

.review-block .meta-hint {
  font-size: 11px;
  line-height: 1.65;
}

.review-block code {
  padding: 1px 4px;
  color: var(--color-text-secondary);
  font-size: 10.5px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 4px;
}
</style>
