<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import BaseModal from '@/components/common/BaseModal.vue'
import { materials, type ReferenceResolution } from '@/services/materials'
import { notesApi } from '@/services/notes'
import type { KnowledgePoint, KnowledgeRelation } from '@/types'
import AppIcon from '@/components/common/AppIcon.vue'
import NoteReviewSection from '@/components/notes/NoteReviewSection.vue'
import { useNotesStore } from '@/stores/notes'
import { useWorkspaceStore, type MetaTab } from '@/stores/workspace'
import { formatDateTime } from '@/utils/format'
import { extractMaterialReferences } from '@/utils/materialReading'
import type { RelationSuggestion, Tag } from '@/types'

const notes = useNotesStore()
const workspace = useWorkspaceStore()
defineProps<{ cardBusy?: boolean }>()
const emit = defineEmits<{ cardMenu: [event: MouseEvent] }>()
const outlineTarget = ref<HTMLElement | null>(null)
defineExpose({ outlineTarget })

const tabs: { id: MetaTab; label: string }[] = [
  { id: 'outline', label: '大纲' },
  { id: 'knowledge', label: '知识关联' },
  { id: 'review', label: '复习' },
]

function navigateTabs(event: KeyboardEvent, index: number) {
  if (event.isComposing) return
  const count = tabs.length
  let next: number
  switch (event.key) {
    case 'ArrowRight': next = (index + 1) % count; break
    case 'ArrowLeft': next = (index + count - 1) % count; break
    case 'Home': next = 0; break
    case 'End': next = count - 1; break
    default: return
  }
  event.preventDefault()
  workspace.metaTab = tabs[next].id
  const tab = event.currentTarget as HTMLButtonElement
  tab.parentElement?.querySelectorAll('button')[next]?.focus()
}

const router = useRouter()
const choices = ref<[string, string][]>([])
const destination = ref<KnowledgePoint | null>(null)
const relationError = ref('')
const origin = computed(() => ({
  from: notes.selectedPointId ?? undefined,
  fromNote: notes.note?.id,
}))

function direction(relation: KnowledgeRelation) {
  if (!notes.relationTypeOf(relation.relation_type)?.directed) return '↔'
  return relation.source_id === notes.selectedPointId ? '→' : '←'
}

const pointPaths = computed(() => {
  const byId = new Map(notes.knowledgePoints.map(point => [point.id, point]))
  const courses = new Map(notes.courses.map(course => [course.id, course.name]))
  return notes.relatedItems.map(({ point }) => {
    const path = []
    const seen = new Set<string>()
    let parent = point.parent_id
    while (parent && !seen.has(parent)) {
      seen.add(parent)
      const item = byId.get(parent)
      if (!item) break
      path.unshift(item.title)
      parent = item.parent_id
    }
    return [courses.get(point.course_id), ...path].join(' / ')
  })
})

async function openRelated(point: KnowledgePoint) {
  relationError.value = ''
  destination.value = point
  try {
    const result = await notesApi.listPointNotes(point.id)
    if (point.id !== destination.value?.id) return
    if (!result.length) {
      await router.push({
        name: 'knowledge-points', params: { courseId: point.course_id },
        query: { point: point.id, ...origin.value },
      })
    } else if (result.length === 1) {
      await openNote(result[0][0])
    } else {
      choices.value = result
    }
  } catch (error) {
    relationError.value = errorText(error)
  }
}

async function openNote(id: string) {
  const target = destination.value
  choices.value = []
  if (!target || !await notes.flushSave() || destination.value?.id !== target.id) return
  await router.push({ name: 'notes', query: { point: target.id, note: id, ...origin.value } })
}

const tagInput = ref('')
const tagError = ref('')
const removingTagId = ref<string | null>(null)

const suggestionBusyId = ref<string | null>(null)
const suggestionError = ref('')
const suggestionNotice = ref('')

const materialReferences = computed(() => extractMaterialReferences(notes.draft.content))
const references = ref<ReferenceResolution[]>([])
const referencesLoading = ref(false)
const referencesError = ref('')
let referencesToken = 0
let referencesTimer: number | null = null

function scheduleResolveReferences() {
  if (referencesTimer !== null) {
    window.clearTimeout(referencesTimer)
    referencesTimer = null
  }
  const token = ++referencesToken
  if (workspace.metaTab !== 'knowledge') return
  const list = materialReferences.value
  referencesError.value = ''
  if (!list.length) {
    references.value = []
    referencesLoading.value = false
    return
  }
  referencesLoading.value = true
  referencesTimer = window.setTimeout(() => {
    referencesTimer = null
    void Promise.all(list.map((raw) => materials.resolveReference(raw)))
      .then((resolved) => {
        if (token === referencesToken) references.value = resolved
      })
      .catch((error) => {
        if (token === referencesToken) referencesError.value = errorText(error)
      })
      .finally(() => {
        if (token === referencesToken) referencesLoading.value = false
      })
  }, 220)
}

watch(
  () => workspace.metaTab === 'knowledge' ? [notes.sessionKey, materialReferences.value.join('\n')] : null,
  scheduleResolveReferences,
  { immediate: true },
)

onBeforeUnmount(() => {
  referencesToken++
  if (referencesTimer !== null) window.clearTimeout(referencesTimer)
})

async function openReference(item: ReferenceResolution) {
  referencesError.value = ''
  if (item.status !== 'ok' || !item.material_id) {
    referencesError.value = item.reason || '来源资料已失效'
    return
  }
  try {
    if (notes.note) await notes.flushSave()
  } catch {
    // 保存失败不阻止回跳阅读来源
  }
  const query: Record<string, string> = { material: item.material_id }
  if (item.locator) query.locator = item.locator
  await router.push({ name: 'materials', query })
}

const hasSelection = computed(() => notes.selectedPoint !== null)

watch(
  () => notes.sessionKey,
  () => {
    references.value = []
    tagInput.value = ''
    tagError.value = ''
    destination.value = null
    choices.value = []
    relationError.value = ''
    suggestionBusyId.value = null
    suggestionError.value = ''
    suggestionNotice.value = ''
  },
)

const updatedLabel = computed(() =>
  notes.note ? formatDateTime(notes.note.updated_at) : '尚未保存',
)

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function suggestionTitle(suggestion: RelationSuggestion): string {
  return suggestion.source_id === notes.selectedPointId
    ? suggestion.target_title
    : suggestion.source_title
}

function scorePercent(score: number): number {
  return Math.max(1, Math.min(100, Math.round(score * 100)))
}

async function submitTag(): Promise<void> {
  const value = tagInput.value.trim()
  const session = notes.sessionKey
  if (!value) return

  tagError.value = ''

  try {
    await notes.addTagToNote(value)
    if (session === notes.sessionKey) tagInput.value = ''
  } catch (error) {
    if (session === notes.sessionKey) tagError.value = errorText(error)
  }
}

async function removeTag(tag: Tag): Promise<void> {
  if (removingTagId.value) return
  const session = notes.sessionKey

  removingTagId.value = tag.id
  tagError.value = ''

  try {
    await notes.removeTagFromNote(tag)
  } catch (error) {
    if (session === notes.sessionKey) tagError.value = errorText(error)
  } finally {
    removingTagId.value = null
  }
}

async function refreshSuggestions(): Promise<void> {
  suggestionError.value = ''
  suggestionNotice.value = ''
  await notes.refreshSuggestions()
}

async function acceptSuggestion(suggestion: RelationSuggestion): Promise<void> {
  if (suggestionBusyId.value) return

  suggestionBusyId.value = suggestion.id
  suggestionError.value = ''
  suggestionNotice.value = ''

  try {
    await notes.acceptSuggestion(suggestion.id)
    suggestionNotice.value = `已建立与「${suggestionTitle(suggestion)}」的关联`
  } catch (error) {
    suggestionError.value = errorText(error)
  } finally {
    suggestionBusyId.value = null
  }
}

async function rejectSuggestion(suggestion: RelationSuggestion): Promise<void> {
  if (suggestionBusyId.value) return

  suggestionBusyId.value = suggestion.id
  suggestionError.value = ''
  suggestionNotice.value = ''

  try {
    await notes.rejectSuggestion(suggestion.id)
    suggestionNotice.value = '已忽略该建议'
  } catch (error) {
    suggestionError.value = errorText(error)
  } finally {
    suggestionBusyId.value = null
  }
}
</script>

<template>
  <aside class="note-meta" aria-label="笔记辅助信息">
    <header class="note-meta__header">
      <div class="meta-tabs" role="tablist" aria-label="笔记辅助信息">
        <button
          v-for="(tab, index) in tabs"
          :id="'meta-tab-' + tab.id"
          :key="tab.id"
          type="button"
          role="tab"
          aria-controls="note-meta-content"
          :aria-selected="workspace.metaTab === tab.id"
          :tabindex="workspace.metaTab === tab.id ? 0 : -1"
          @click="workspace.metaTab = tab.id"
          @keydown="navigateTabs($event, index)"
        >{{ tab.label }}</button>
      </div>
      <button
        type="button"
        class="icon-button"
        title="隐藏辅助面板"
        aria-label="隐藏辅助面板"
        @click="workspace.toggleMeta()"
      >
        <AppIcon name="x" :size="15" />
      </button>
    </header>

    <div id="note-meta-content" class="meta-content" role="tabpanel" :aria-labelledby="'meta-tab-' + workspace.metaTab">
      <div v-if="!hasSelection" class="empty-panel note-meta__empty">
        <div class="empty-panel__icon">
          <AppIcon name="tag" :size="18" />
        </div>
        <h3>未选择知识点</h3>
        <p>选择知识点并打开笔记后，可查看大纲、知识关联和复习卡片。</p>
      </div>

      <p v-else-if="notes.loadFailed" class="meta-section">请先重新读取笔记。</p>
      <div v-else-if="workspace.metaTab === 'outline'" ref="outlineTarget" class="meta-outline" />
      <div v-else-if="workspace.metaTab === 'review'" key="review" class="note-meta__body">
        <NoteReviewSection :card-busy="cardBusy" @card-menu="emit('cardMenu', $event)" />
      </div>
      <div v-else key="knowledge" class="note-meta__body">
        <section class="meta-section">
          <h3>所属知识点</h3>
          <div class="point-card">
            <div class="point-card__title">{{ notes.selectedPoint?.title }}</div>
            <div class="point-card__course">{{ notes.selectedCourse?.name }}</div>
            <p v-if="notes.selectedPoint?.description" class="point-card__description">
              {{ notes.selectedPoint.description }}
            </p>
          </div>
          <p class="meta-stat">
            更新于 {{ updatedLabel }} · {{ notes.characterCount }} 字
          </p>
        </section>

        <section class="meta-section">
          <h3>
            资料引用
            <span class="meta-count">{{ materialReferences.length }}</span>
          </h3>
          <p v-if="referencesLoading" class="meta-hint" role="status">正在解析资料来源…</p>
          <p v-else-if="referencesError" class="form-error" role="alert">{{ referencesError }}</p>
          <ul v-if="references.length" class="material-ref-list">
            <li v-for="item in references" :key="item.href || item.reason || 'ref'">
              <button
                v-if="item.status === 'ok' && item.material_id"
                type="button"
                class="material-ref"
                @click="openReference(item)"
              >
                <AppIcon name="library" :size="14" />
                <span class="material-ref__body">
                  <strong>{{ item.material_name || '资料' }}</strong>
                  <small>
                    {{ item.locator_label || '全文' }}
                    <template v-if="item.course_name"> · {{ item.course_name }}</template>
                  </small>
                </span>
              </button>
              <div v-else class="material-ref material-ref--invalid" role="note">
                <AppIcon name="alert" :size="14" />
                <span class="material-ref__body">
                  <strong>来源资料已失效</strong>
                  <small>{{ item.reason || '来源不可用' }}</small>
                </span>
              </div>
            </li>
          </ul>
          <p v-else-if="!materialReferences.length && !referencesLoading" class="meta-hint">
            笔记中还没有资料来源引用。
          </p>
        </section>

        <section class="meta-section">
          <h3>
            所属知识点的直接关联
            <span class="meta-count">{{ notes.relatedItems.length }}</span>
          </h3>

          <ul v-if="notes.relatedItems.length" class="related-list">
            <li v-for="(item, index) in notes.relatedItems" :key="item.relation.id">
              <button
                type="button"
                class="related-item"
                @click="openRelated(item.point)"
              >
                <span
                  class="related-item__dot"
                  :style="{ background: notes.relationColor(item.relation.relation_type) }"
                />
                <span class="related-item__type">
                  {{ notes.relationLabel(item.relation.relation_type) }} {{ direction(item.relation) }}
                </span>
                <span class="related-item__title">
                  {{ item.point.title }}
                  <small>{{ pointPaths[index] }}</small>
                </span>
              </button>
            </li>
          </ul>
          <p v-else class="meta-hint">暂无直接关联。</p>

          <p v-if="relationError" class="form-error" role="alert">{{ relationError }}</p>
          <BaseModal :open="choices.length > 1" title="选择要打开的笔记" @close="choices = []">
            <button v-for="[id, title] in choices" :key="id" class="related-item" @click="openNote(id)">
              <AppIcon name="notes" :size="15" />{{ title }}
            </button>
          </BaseModal>
          <RouterLink
            :to="{ name: 'graph', query: { point: notes.selectedPointId, course: notes.selectedCourse?.id, ...origin } }"
            class="meta-link"
          >
            <AppIcon name="graph" :size="13" />在图谱中查看
          </RouterLink>
          <RouterLink
            :to="{ name: 'relations', query: { point: notes.selectedPointId, course: notes.selectedCourse?.id, create: notes.relatedItems.length ? undefined : '1' } }"
            class="meta-link"
          >
            <AppIcon name="link" :size="12" />
            {{ notes.relatedItems.length ? '管理关联' : '创建关联' }}
          </RouterLink>
        </section>

        <section class="meta-section">
          <h3>标签</h3>

          <div v-if="notes.noteTags.length" class="tag-list">
            <span v-for="tag in notes.noteTags" :key="tag.id" class="tag-chip">
              {{ tag.name }}
              <button
                type="button"
                class="tag-chip__remove"
                :title="`移除标签 ${tag.name}`"
                :aria-label="`移除标签 ${tag.name}`"
                :disabled="removingTagId === tag.id"
                @click="removeTag(tag)"
              >
                <AppIcon name="x" :size="11" />
              </button>
            </span>
          </div>
          <p v-else class="meta-hint">还没有标签，输入名称即可添加。</p>

          <form class="tag-form" @submit.prevent="submitTag">
            <input
              v-model="tagInput"
              class="input tag-form__input"
              type="text"
              maxlength="30"
              list="note-tag-options"
              placeholder="添加标签…"
              aria-label="添加标签"
            />
            <datalist id="note-tag-options">
              <option v-for="tag in notes.allTags" :key="tag.id" :value="tag.name" />
            </datalist>
            <button
              type="submit"
              class="ghost-button tag-form__submit"
              :disabled="!tagInput.trim()"
            >
              添加
            </button>
          </form>
          <p v-if="tagError" class="form-error">{{ tagError }}</p>

          <RouterLink to="/tags" class="meta-link">
            <AppIcon name="tag" :size="12" />
            管理全部标签
          </RouterLink>
        </section>

        <section class="meta-section">
          <h3>
            关联建议
            <button
              type="button"
              class="section-action"
              :disabled="notes.isLoadingSuggestions"
              @click="refreshSuggestions"
            >
              刷新
            </button>
          </h3>

          <div v-if="notes.isLoadingSuggestions" class="suggestion-state">
            <span class="spinner" />
            <span>正在分析文本…</span>
          </div>
          <p v-else-if="notes.suggestionsError" class="form-error">
            {{ notes.suggestionsError }}
          </p>
          <p v-else-if="!notes.suggestions.length" class="meta-hint">
            暂无合适的关联建议。补充知识点描述或笔记内容后，可点击「刷新」重新分析。
          </p>
          <ul v-else class="suggestion-list">
            <li
              v-for="suggestion in notes.suggestions"
              :key="suggestion.id"
              class="meta-suggestion"
            >
              <div class="meta-suggestion__head">
                <span class="meta-suggestion__title" :title="suggestionTitle(suggestion)">
                  {{ suggestionTitle(suggestion) }}
                </span>
                <span class="meta-suggestion__score">
                  {{ scorePercent(suggestion.score) }}%
                </span>
              </div>
              <p class="meta-suggestion__reason">
                {{ suggestion.reasons.join('；') }}
              </p>
              <div class="meta-suggestion__actions">
                <button
                  type="button"
                  class="ghost-button meta-suggestion__button"
                  :disabled="suggestionBusyId !== null"
                  @click="rejectSuggestion(suggestion)"
                >
                  忽略
                </button>
                <button
                  type="button"
                  class="primary-button meta-suggestion__button"
                  :disabled="suggestionBusyId !== null"
                  @click="acceptSuggestion(suggestion)"
                >
                  {{ suggestionBusyId === suggestion.id ? '处理中…' : '接受' }}
                </button>
              </div>
            </li>
          </ul>

          <p v-if="suggestionNotice" class="meta-success">{{ suggestionNotice }}</p>
          <p v-if="suggestionError" class="form-error">{{ suggestionError }}</p>
        </section>
      </div>
    </div>
  </aside>
</template>

<style scoped>
.note-meta {
  display: flex;
  flex: 0 0 var(--meta-width);
  flex-direction: column;
  width: var(--meta-width);
  height: 100%;
  overflow: hidden;
  background: var(--color-surface);
  border-left: 1px solid var(--color-border);
  transition:
    background-color var(--transition-base),
    border-color var(--transition-base);
}

.note-meta__header {
  display: flex;
  flex: 0 0 auto;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
  height: 44px;
  padding: 0 8px 0 12px;
  border-bottom: 1px solid var(--color-border);
}

.meta-tabs {
  display: flex;
  flex: 1;
  align-self: stretch;
  justify-content: space-around;
}
.meta-tabs button {
  padding: 2px 9px 0;
  color: var(--color-text-secondary);
  font-size: 13px;
  border: none;
  border-bottom: 2px solid transparent;
  background: transparent;
}
.meta-tabs button:hover { color: var(--color-text); }
.meta-tabs button[aria-selected="true"] {
  color: var(--color-accent-strong);
  border-bottom-color: var(--color-accent);
  font-weight: 600;
}
.meta-tabs button:focus-visible { outline-offset: -3px; }
@media (prefers-reduced-motion: no-preference) {
  .note-meta { animation: panel-enter var(--transition-base); }
  .meta-tabs button { transition: color var(--transition-fast), border-color var(--transition-fast); }
  .meta-outline, .note-meta__body { animation: tab-enter var(--transition-fast); }
}
@keyframes panel-enter {
  from { opacity: 0.6; transform: translateX(6px); }
}
@keyframes tab-enter {
  from { opacity: 0.35; }
}
.meta-content, .meta-outline {
  display: flex;
  flex: 1;
  flex-direction: column;
  min-height: 0;
}

.note-meta__body {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 22px;
  padding: 18px 16px 40px;
  overflow-y: auto;
}

.note-meta__empty {
  padding-top: 40px;
}

.meta-section h3 {
  display: flex;
  gap: 6px;
  align-items: center;
  margin-bottom: 8px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.meta-count {
  padding: 0 6px;
  font-size: 10px;
  font-weight: 500;
  line-height: 16px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.section-action {
  margin-left: auto;
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 10.5px;
  font-weight: 400;
  background: none;
  border: none;
}

.section-action:hover:not(:disabled) {
  text-decoration: underline;
  text-underline-offset: 3px;
}

.section-action:disabled {
  cursor: not-allowed;
  opacity: 0.5;
}

.point-card {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 10px 12px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.point-card__title {
  font-size: 13px;
  font-weight: 500;
}

.point-card__course {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.point-card__description {
  margin-top: 6px;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.6;
}

.meta-stat {
  margin-top: 8px;
  color: var(--color-text-muted);
  font-size: 11px;
}

.tag-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-bottom: 10px;
}

.tag-chip {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  height: 24px;
  padding: 0 4px 0 9px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.tag-chip__remove {
  display: grid;
  place-items: center;
  width: 16px;
  height: 16px;
  padding: 0;
  color: var(--color-text-muted);
  background: transparent;
  border: none;
  border-radius: 50%;
}

.tag-chip__remove:hover {
  color: var(--color-danger);
  background: var(--color-surface-hover);
}

.tag-form {
  display: flex;
  gap: 6px;
}

.tag-form__input {
  flex: 1;
  min-width: 0;
  height: 30px;
  padding: 0 9px;
  font-size: 12px;
}

.tag-form__submit {
  height: 30px;
  padding: 0 10px;
  font-size: 12px;
}

.meta-hint {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.7;
}

.meta-link {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  margin-top: 9px;
  color: var(--color-accent-strong);
  font-size: 11px;
}

.meta-link + .meta-link { margin-left: 16px; }

.meta-link:hover {
  text-decoration: underline;
  text-underline-offset: 3px;
}

.meta-success {
  margin-top: 7px;
  color: var(--color-success);
  font-size: 11px;
  line-height: 1.5;
}

.related-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.material-ref-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.material-ref {
  display: flex;
  gap: 7px;
  align-items: flex-start;
  width: 100%;
  padding: 7px 9px;
  text-align: left;
  color: var(--color-text);
  background: transparent;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  transition: background-color var(--transition-fast);
}

.material-ref:hover {
  background: var(--color-surface-hover);
}

.material-ref--invalid {
  color: var(--color-text-muted);
  border-style: dashed;
}

.material-ref__body {
  display: grid;
  gap: 2px;
  min-width: 0;
  overflow-wrap: anywhere;
}

.material-ref__body strong {
  font-size: 12.5px;
  font-weight: 600;
}

.material-ref__body small {
  color: var(--color-text-muted);
  font-size: 11px;
}

.related-item {
  display: flex;
  gap: 7px;
  align-items: center;
  width: 100%;
  padding: 7px 9px;
  text-align: left;
  background: transparent;
  border: none;
  border-radius: 6px;
  transition: background-color var(--transition-fast);
}

.related-item:hover {
  background: var(--color-surface-hover);
}

.related-item__dot {
  flex: 0 0 auto;
  width: 6px;
  height: 6px;
  border-radius: 50%;
}

.related-item__title {
  flex: 1;
  overflow: hidden;
  color: var(--color-text);
  font-size: 12.5px;
  overflow-wrap: anywhere;
}

.related-item__title small {
  display: block;
  color: var(--color-text-muted);
  font-size: 11px;
}

.related-item__type {
  flex: 0 0 auto;
  color: var(--color-text-muted);
  font-size: 12px;
}

.suggestion-state {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 8px 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.suggestion-list {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.meta-suggestion {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 9px 10px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.meta-suggestion__head {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
}

.meta-suggestion__title {
  overflow: hidden;
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.meta-suggestion__score {
  flex: 0 0 auto;
  color: var(--color-accent-strong);
  font-size: 10.5px;
  font-weight: 600;
}

.meta-suggestion__reason {
  color: var(--color-text-muted);
  font-size: 10.5px;
  line-height: 1.55;
}

.meta-suggestion__actions {
  display: flex;
  gap: 5px;
  justify-content: flex-end;
  margin-top: 2px;
}

.meta-suggestion__button {
  height: 25px;
  padding: 0 9px;
  font-size: 10.5px;
}
</style>
