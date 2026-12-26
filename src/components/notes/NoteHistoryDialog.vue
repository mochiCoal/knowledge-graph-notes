<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import {
  NOTE_HISTORY_MAX_VERSIONS,
  NOTE_HISTORY_SOURCE_LABELS,
  notesApi,
  parseNoteError,
} from '@/services/notes'
import { useNotesStore } from '@/stores/notes'
import { countCharacters, formatDate } from '@/utils/format'
import { diffNoteLines } from '@/utils/noteDiff'
import type { Note, NoteVersionDetail, NoteVersionSummary } from '@/types'

const CURRENT_ID = '__current__'
const CURRENT_SOURCE_LABEL = '当前稿'

const props = defineProps<{
  open: boolean
  noteId: string | null
}>()

const emit = defineEmits<{
  close: []
  restored: [note: Note]
}>()

const notes = useNotesStore()

const versions = ref<NoteVersionSummary[]>([])
const detailCache = ref<Record<string, NoteVersionDetail>>({})
const isLoadingList = ref(false)
const listError = ref('')
const isLoadingDetail = ref(false)
const detailError = ref('')
const leftId = ref<string>(CURRENT_ID)
const rightId = ref<string>(CURRENT_ID)
const labelInput = ref('')
const creating = ref(false)
const actionError = ref('')
const notice = ref('')
const restoreConfirmOpen = ref(false)
const restoring = ref(false)

let listRequest = 0
let detailRequest = 0

interface CurrentSide {
  id: typeof CURRENT_ID
  title: string
  content: string
  source: 'current'
  label: null
  created_at: null
  char_count: number
  isCurrent: true
}

interface VersionSide {
  id: string
  title: string
  content: string
  source: string
  label: string | null
  created_at: string
  char_count: number
  isCurrent: false
}

type CompareSide = CurrentSide | VersionSide

const currentSide = computed<CurrentSide>(() => ({
  id: CURRENT_ID,
  title: notes.draft.title || notes.note?.title || '当前稿',
  content: notes.draft.content,
  source: 'current',
  label: null,
  created_at: null,
  char_count: countCharacters(notes.draft.content),
  isCurrent: true,
}))

const options = computed<Array<{ id: string; label: string }>>(() => [
  { id: CURRENT_ID, label: `当前稿 · ${currentSide.value.title}` },
  ...[...versions.value].map((version) => ({
    id: version.id,
    label: `${sourceLabel(version.source)} · ${formatDate(version.created_at)} · ${version.title}`,
  })),
])

const leftSide = computed<CompareSide | null>(() => resolveSide(leftId.value))
const rightSide = computed<CompareSide | null>(() => resolveSide(rightId.value))

const diff = computed(() => {
  const left = leftSide.value
  const right = rightSide.value
  if (!left || !right) return null
  return diffNoteLines(left.content, right.content)
})

const titleChanged = computed(
  () => leftSide.value !== null && rightSide.value !== null && leftSide.value.title !== rightSide.value.title,
)

const canRestoreSelected = computed(() => {
  const versionId = rightId.value !== CURRENT_ID ? rightId.value : leftId.value !== CURRENT_ID ? leftId.value : null
  return versionId !== null && versions.value.some((version) => version.id === versionId)
})

const restoreVersionId = computed(() => {
  if (rightId.value !== CURRENT_ID) return rightId.value
  if (leftId.value !== CURRENT_ID) return leftId.value
  return null
})

function sourceLabel(source: string): string {
  if (source === 'current') return CURRENT_SOURCE_LABEL
  return NOTE_HISTORY_SOURCE_LABELS[source] ?? source
}

function sideTime(side: CompareSide): string {
  return side.isCurrent ? '尚未保存' : formatDate(side.created_at)
}

function resolveSide(id: string): CompareSide | null {
  if (id === CURRENT_ID) return currentSide.value
  const detail = detailCache.value[id]
  if (detail) {
    return {
      id: detail.id,
      title: detail.title,
      content: detail.content,
      source: detail.source,
      label: detail.label,
      created_at: detail.created_at,
      char_count: detail.char_count,
      isCurrent: false,
    }
  }
  const summary = versions.value.find((version) => version.id === id)
  if (!summary) return null
  return {
    id: summary.id,
    title: summary.title,
    content: '',
    source: summary.source,
    label: summary.label,
    created_at: summary.created_at,
    char_count: summary.char_count,
    isCurrent: false,
  }
}

function resetState(): void {
  listRequest += 1
  detailRequest += 1
  versions.value = []
  detailCache.value = {}
  isLoadingList.value = false
  listError.value = ''
  isLoadingDetail.value = false
  detailError.value = ''
  leftId.value = CURRENT_ID
  rightId.value = CURRENT_ID
  labelInput.value = ''
  creating.value = false
  actionError.value = ''
  notice.value = ''
  restoreConfirmOpen.value = false
  restoring.value = false
}

async function loadVersions(selectCreatedId?: string): Promise<void> {
  const noteId = props.noteId
  if (!noteId) return
  const request = ++listRequest
  isLoadingList.value = true
  listError.value = ''
  try {
    const list = await notesApi.listNoteVersions(noteId, NOTE_HISTORY_MAX_VERSIONS, 0)
    if (request !== listRequest || props.noteId !== noteId) return
    versions.value = list
    if (selectCreatedId && list.some((item) => item.id === selectCreatedId)) {
      leftId.value = selectCreatedId
    } else if (leftId.value !== CURRENT_ID && !list.some((item) => item.id === leftId.value)) {
      leftId.value = list[0]?.id ?? CURRENT_ID
    } else if (leftId.value === CURRENT_ID) {
      leftId.value = list[0]?.id ?? CURRENT_ID
    }
    if (rightId.value !== CURRENT_ID && !list.some((item) => item.id === rightId.value)) {
      rightId.value = CURRENT_ID
    }
  } catch (error) {
    if (request !== listRequest) return
    listError.value = parseNoteError(error).message
  } finally {
    if (request === listRequest) isLoadingList.value = false
  }
}

async function loadSelectedDetails(): Promise<void> {
  const ids = [leftId.value, rightId.value].filter(
    (id, index, list) =>
      id !== CURRENT_ID && list.indexOf(id) === index && !detailCache.value[id],
  )
  if (ids.length === 0) {
    detailError.value = ''
    isLoadingDetail.value = false
    return
  }
  const request = ++detailRequest
  isLoadingDetail.value = true
  detailError.value = ''
  try {
    const details = await Promise.all(ids.map((id) => notesApi.getNoteVersion(id)))
    if (request !== detailRequest) return
    const next = { ...detailCache.value }
    for (const detail of details) next[detail.id] = detail
    detailCache.value = next
  } catch (error) {
    if (request !== detailRequest) return
    detailError.value = parseNoteError(error).message
  } finally {
    if (request === detailRequest) isLoadingDetail.value = false
  }
}

function retryDetail(): void {
  void loadSelectedDetails()
}

function close(): void {
  emit('close')
}

async function createManualVersion(): Promise<void> {
  const noteId = props.noteId
  if (!noteId || creating.value) return
  const trimmedLabel = labelInput.value.trim()
  if (trimmedLabel.length > 40) {
    actionError.value = '版本标签最多 40 个字'
    return
  }
  creating.value = true
  actionError.value = ''
  notice.value = ''
  try {
    const saved = await notes.flushSave()
    if (!saved) {
      actionError.value = '当前笔记保存失败，请先重试保存再创建重要版本'
      return
    }
    const created = await notesApi.createNoteVersion(noteId, trimmedLabel || null)
    labelInput.value = ''
    notice.value = `已保存为${NOTE_HISTORY_SOURCE_LABELS.manual ?? '手动重要版本'}`
    await loadVersions(created.id)
    await loadSelectedDetails()
  } catch (error) {
    actionError.value = parseNoteError(error).message
  } finally {
    creating.value = false
  }
}

function openRestoreConfirm(): void {
  if (!canRestoreSelected.value || restoring.value) return
  actionError.value = ''
  restoreConfirmOpen.value = true
}

function cancelRestoreConfirm(): void {
  if (!restoring.value) restoreConfirmOpen.value = false
}

async function confirmRestore(): Promise<void> {
  const versionId = restoreVersionId.value
  const noteId = props.noteId
  if (!versionId || !noteId || restoring.value) return

  restoring.value = true
  actionError.value = ''
  notice.value = ''
  try {
    const restored = await notes.restoreVersion(versionId)
    if (restored.id !== noteId) return
    restoreConfirmOpen.value = false
    emit('restored', restored)
  } catch (error) {
    restoreConfirmOpen.value = false
    actionError.value = parseNoteError(error).message
  } finally {
    restoring.value = false
  }
}

function selectSide(side: 'left' | 'right', event: Event): void {
  const value = (event.target as HTMLSelectElement).value
  if (side === 'left') leftId.value = value
  else rightId.value = value
  actionError.value = ''
}

watch(
  () => props.open,
  (open) => {
    if (!open) {
      resetState()
      return
    }
    resetState()
    void loadVersions().then(() => loadSelectedDetails())
  },
)

watch(
  () => props.noteId,
  (id, previous) => {
    if (!props.open || id === previous) return
    resetState()
    void loadVersions().then(() => loadSelectedDetails())
  },
)

watch([leftId, rightId], () => {
  if (!props.open) return
  void loadSelectedDetails()
})

const restoreConfirmMessage = computed(() => {
  const side = restoreVersionId.value ? resolveSide(restoreVersionId.value) : null
  if (!side) return '恢复后将用该版本覆盖当前笔记，恢复前内容会自动保存为历史版本。确定恢复吗？'
  return (
    `恢复后将用「${side.title}」（${sourceLabel(side.source)} · ${sideTime(side)}）的标题与正文覆盖当前笔记，` +
    '恢复前内容会自动保存为历史版本。确定恢复吗？'
  )
})

</script>

<template>
  <BaseModal :open="open" title="历史版本" :width="920" @close="close">
    <div class="history-dialog">
      <div v-if="actionError" class="history-alert" role="alert">
        <AppIcon name="alert" :size="14" />
        <span>{{ actionError }}</span>
      </div>
      <div v-if="notice" class="history-alert history-alert--success" role="status">
        <AppIcon name="check" :size="14" />
        <span>{{ notice }}</span>
      </div>

      <section class="history-create" aria-label="保存当前为重要版本">
        <div class="history-create__text">
          <strong>保存当前为重要版本</strong>
          <span>最多保留 {{ NOTE_HISTORY_MAX_VERSIONS }} 个版本，超出时先清理最早的自动保存版本。</span>
        </div>
        <div class="history-create__form">
          <input
            v-model="labelInput"
            class="input history-create__input"
            type="text"
            maxlength="40"
            placeholder="版本标签（可选，最多 40 字）"
            aria-label="版本标签"
            :disabled="creating || !noteId"
            @keydown.enter.prevent="createManualVersion"
          />
          <button
            type="button"
            class="primary-button"
            :disabled="creating || !noteId"
            @click="createManualVersion"
          >
            {{ creating ? '保存中…' : '保存当前版本' }}
          </button>
        </div>
      </section>

      <div v-if="isLoadingList" class="history-state" role="status">
        <span class="spinner" />
        <span>正在读取历史版本…</span>
      </div>

      <div v-else-if="listError" class="history-state history-state--error" role="alert">
        <AppIcon name="alert" :size="16" />
        <span>历史版本加载失败：{{ listError }}</span>
        <button type="button" class="ghost-button" @click="loadVersions()">重试</button>
      </div>

      <div v-else class="history-content">
        <aside class="history-list" aria-label="历史版本列表">
          <div v-if="versions.length === 0" class="history-empty">
            <AppIcon name="clock" :size="20" />
            <p>还没有历史版本</p>
            <span>修改并保存笔记后会自动记录历史版本，也可以保存当前为重要版本。</span>
          </div>
          <ul v-else class="history-items">
            <li v-for="version in versions" :key="version.id">
              <button
                type="button"
                class="history-item"
                :class="{ 'is-active': leftId === version.id || rightId === version.id }"
                :title="`${sourceLabel(version.source)} · ${version.title}`"
                @click="leftId = version.id"
              >
                <span class="history-item__top">
                  <span class="history-item__source">{{ sourceLabel(version.source) }}</span>
                  <span class="history-item__time">{{ formatDate(version.created_at) }}</span>
                </span>
                <span class="history-item__title">{{ version.title || '（无标题）' }}</span>
                <span v-if="version.label" class="history-item__label">{{ version.label }}</span>
                <span class="history-item__meta">{{ version.char_count }} 字</span>
              </button>
            </li>
          </ul>
        </aside>

        <section class="history-compare" aria-label="版本比较">
          <div class="history-selectors">
            <label class="history-selector">
              <span>左侧版本</span>
              <select :value="leftId" @change="selectSide('left', $event)">
                <option v-for="option in options" :key="`left-${option.id}`" :value="option.id">
                  {{ option.label }}
                </option>
              </select>
            </label>
            <AppIcon name="restore" :size="15" class="history-selectors__swap" />
            <label class="history-selector">
              <span>右侧版本</span>
              <select :value="rightId" @change="selectSide('right', $event)">
                <option v-for="option in options" :key="`right-${option.id}`" :value="option.id">
                  {{ option.label }}
                </option>
              </select>
            </label>
          </div>

          <div v-if="leftSide && rightSide" class="history-meta-grid">
            <div class="history-meta">
              <span class="history-meta__tag">左侧</span>
              <strong :title="leftSide.title">{{ leftSide.title || '（无标题）' }}</strong>
              <span>{{ sourceLabel(leftSide.source) }} · {{ sideTime(leftSide) }} · {{ leftSide.char_count }} 字</span>
            </div>
            <div class="history-meta">
              <span class="history-meta__tag">右侧</span>
              <strong :title="rightSide.title">{{ rightSide.title || '（无标题）' }}</strong>
              <span>{{ sourceLabel(rightSide.source) }} · {{ sideTime(rightSide) }} · {{ rightSide.char_count }} 字</span>
            </div>
          </div>

          <p v-if="titleChanged" class="history-title-change">
            标题不同：左侧「{{ leftSide?.title || '（无标题）' }}」→ 右侧「{{ rightSide?.title || '（无标题）' }}」
          </p>

          <div v-if="isLoadingDetail" class="history-state" role="status">
            <span class="spinner" />
            <span>正在读取版本内容…</span>
          </div>
          <div v-else-if="detailError" class="history-state history-state--error" role="alert">
            <AppIcon name="alert" :size="16" />
            <span>版本内容加载失败：{{ detailError }}</span>
            <button type="button" class="ghost-button" @click="retryDetail">重试</button>
          </div>
          <template v-else>
            <div v-if="diff && !diff.hasChanges" class="history-same" role="status">
              <AppIcon name="check" :size="15" />
              <span>内容一致</span>
            </div>
            <div v-else class="history-diff" aria-label="行级差异">
              <div
                v-for="(entry, index) in diff?.entries ?? []"
                :key="`${index}-${entry.kind}`"
                class="history-diff__line"
                :class="`history-diff__line--${entry.kind}`"
              >
                <span class="history-diff__no">{{ entry.oldLine ?? '' }}</span>
                <span class="history-diff__no">{{ entry.newLine ?? '' }}</span>
                <span class="history-diff__sign">
                  {{ entry.kind === 'add' ? '+' : entry.kind === 'remove' ? '-' : ' ' }}
                </span>
                <span class="history-diff__text">{{ entry.content || ' ' }}</span>
              </div>
            </div>
            <p v-if="diff" class="history-diff-summary">
              新增 {{ diff.added }} 行，删除 {{ diff.removed }} 行，未变更 {{ diff.equal }} 行
            </p>
          </template>
        </section>
      </div>
    </div>

    <template #footer>
      <span v-if="canRestoreSelected" class="history-footer-hint">
        将用所选版本覆盖当前笔记
      </span>
      <button type="button" class="ghost-button" @click="close">关闭</button>
      <button
        type="button"
        class="primary-button"
        :disabled="!canRestoreSelected || restoring || isLoadingDetail"
        @click="openRestoreConfirm"
      >
        {{ restoring ? '恢复中…' : '恢复到所选版本' }}
      </button>
    </template>
  </BaseModal>

  <ConfirmDialog
    :open="restoreConfirmOpen"
    title="恢复历史版本"
    :message="restoreConfirmMessage"
    confirm-text="确认恢复"
    :busy="restoring"
    @cancel="cancelRestoreConfirm"
    @confirm="confirmRestore"
  />
</template>

<style scoped>
.history-dialog {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-height: 240px;
}

.history-alert {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  padding: 9px 11px;
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.55;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.history-alert--success {
  color: var(--color-success);
  background: var(--color-success-soft);
}

.history-create {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: center;
  justify-content: space-between;
  padding: 11px 12px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.history-create__text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 220px;
  font-size: 12px;
}

.history-create__text strong {
  color: var(--color-text);
  font-size: 13px;
}

.history-create__text span {
  color: var(--color-text-muted);
}

.history-create__form {
  display: flex;
  flex: 1 1 320px;
  gap: 8px;
  justify-content: flex-end;
}

.history-create__input {
  flex: 1 1 180px;
  min-width: 0;
  max-width: 320px;
}

.history-state {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: center;
  min-height: 140px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.history-state--error {
  flex-wrap: wrap;
  color: var(--color-danger);
}

.history-content {
  display: grid;
  grid-template-columns: minmax(200px, 260px) minmax(0, 1fr);
  gap: 14px;
  min-height: 0;
}

.history-list {
  min-height: 0;
  max-height: 440px;
  overflow-y: auto;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.history-empty {
  display: flex;
  flex-direction: column;
  gap: 6px;
  align-items: center;
  padding: 30px 16px;
  color: var(--color-text-muted);
  font-size: 12px;
  text-align: center;
}

.history-empty p {
  margin: 0;
  color: var(--color-text-secondary);
  font-size: 13px;
}

.history-items {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
  padding: 6px;
  list-style: none;
}

.history-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  width: 100%;
  padding: 8px 9px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  text-align: left;
  cursor: pointer;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
}

.history-item:hover {
  background: var(--color-surface-hover);
}

.history-item.is-active {
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.history-item__top {
  display: flex;
  gap: 6px;
  justify-content: space-between;
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.history-item__source {
  color: var(--color-accent-strong);
  font-weight: 600;
}

.history-item__title {
  overflow: hidden;
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 500;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.history-item__label {
  color: var(--color-text-secondary);
  overflow-wrap: anywhere;
}

.history-compare {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  min-height: 0;
}

.history-selectors {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
  gap: 8px;
  align-items: end;
}

.history-selectors__swap {
  margin-bottom: 8px;
  color: var(--color-text-muted);
}

.history-selector {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  color: var(--color-text-muted);
  font-size: 11px;
}

.history-selector select {
  width: 100%;
  min-width: 0;
  height: 30px;
  padding: 0 8px;
  overflow: hidden;
  color: var(--color-text);
  font-size: 12px;
  text-overflow: ellipsis;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.history-meta-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.history-meta {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding: 8px 10px;
  color: var(--color-text-muted);
  font-size: 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.history-meta strong {
  overflow: hidden;
  color: var(--color-text);
  font-size: 12.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.history-meta__tag {
  color: var(--color-accent-strong);
  font-weight: 600;
}

.history-title-change {
  margin: 0;
  padding: 7px 9px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
  background: var(--color-warning-soft, var(--color-surface-soft));
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.history-same {
  display: flex;
  gap: 6px;
  align-items: center;
  padding: 10px 12px;
  color: var(--color-success);
  font-size: 12.5px;
  background: var(--color-success-soft);
  border-radius: var(--radius-sm);
}

.history-diff {
  max-height: 300px;
  overflow: auto;
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.65;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.history-diff__line {
  display: grid;
  grid-template-columns: 32px 32px 18px minmax(0, 1fr);
  gap: 4px;
  padding: 1px 8px;
  align-items: start;
}

.history-diff__line--add {
  color: var(--color-success);
  background: var(--color-success-soft);
}

.history-diff__line--remove {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.history-diff__no {
  color: var(--color-text-muted);
  font-size: 10.5px;
  line-height: 1.85;
  text-align: right;
  user-select: none;
}

.history-diff__sign {
  font-weight: 700;
  text-align: center;
  user-select: none;
}

.history-diff__text {
  min-width: 0;
  overflow-wrap: anywhere;
  white-space: pre-wrap;
}

.history-diff-summary {
  margin: 0;
  color: var(--color-text-muted);
  font-size: 11px;
}

.history-footer-hint {
  flex: 1;
  min-width: 0;
  color: var(--color-text-muted);
  font-size: 11.5px;
  text-align: left;
}

@media (max-width: 720px) {
  .history-content {
    grid-template-columns: 1fr;
  }

  .history-list {
    max-height: 160px;
  }
}
</style>
