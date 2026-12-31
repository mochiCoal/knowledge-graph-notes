<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import RowMenu from '@/components/common/RowMenu.vue'
import PageHeader from '@/components/common/PageHeader.vue'
import MarkdownImportDialog from '@/components/notes/MarkdownImportDialog.vue'
import { useNoteNavigation } from '@/composables/useNoteNavigation'
import { exportNoteToMarkdown } from '@/services/markdownFiles'
import { notesApi } from '@/services/notes'
import { tagsApi } from '@/services/tags'
import type { NoteSummary, TagSummary } from '@/types'
import { renderMarkdown } from '@/utils/markdown'
import { formatDateTime } from '@/utils/format'

const route = useRoute()
const router = useRouter()
const noteNav = useNoteNavigation()

const notes = ref<NoteSummary[]>([])
const tags = ref<TagSummary[]>([])
const keyword = ref('')
const activeTagId = ref<string | null>(null)
const isLoading = ref(false)
const errorMessage = ref<string | null>(null)
const exportingId = ref<string | null>(null)
const importOpen = ref(false)
const notice = ref<string | null>(null)

const menu = ref<InstanceType<typeof RowMenu> | null>(null)

function noteMenu(event: MouseEvent, note: NoteSummary) {
  const row = event.currentTarget as HTMLElement
  const trigger = row.querySelector<HTMLElement>('[aria-haspopup="menu"]') ?? row
  menu.value?.open(event, [
    { label: '打开笔记', icon: 'notes', run: () => openNote(note) },
    { label: preview.value?.id === note.id ? '关闭预览' : '预览笔记', icon: 'eye', run: () => showPreview(note, trigger) },
    { label: '导出为 Markdown', icon: 'download', run: () => exportNote(note), disabled: exportingId.value !== null },
  ])
}

const preview = ref<NoteSummary | null>(null)
const previewHtml = ref('')
const previewError = ref('')
const previewLoading = ref(false)
const previewPanel = ref<HTMLElement | null>(null)
let previewTrigger: HTMLElement | null = null
let previewRequest = 0

function closePreview(restoreFocus = true) {
  previewRequest++
  preview.value = null
  previewHtml.value = ''
  const trigger = previewTrigger
  previewTrigger = null
  if (restoreFocus) void nextTick(() => trigger?.focus())
}

async function showPreview(note: NoteSummary, trigger: EventTarget | null) {
  if (preview.value?.id === note.id) {
    closePreview()
    return
  }
  const current = ++previewRequest
  previewTrigger = trigger instanceof HTMLElement ? trigger : null
  preview.value = note
  previewHtml.value = ''
  previewError.value = ''
  previewLoading.value = true
  await nextTick()
  previewPanel.value?.focus({ preventScroll: true })
  previewPanel.value?.scrollIntoView({ block: 'nearest' })
  try {
    const result = await notesApi.getNote(note.knowledge_point_id, note.id)
    if (current !== previewRequest) return
    if (result?.id === note.id) previewHtml.value = renderMarkdown(result.content)
    else previewError.value = '笔记已不存在，请刷新列表。'
  } catch (error) {
    if (current === previewRequest) previewError.value = errorText(error)
  } finally {
    if (current === previewRequest) previewLoading.value = false
  }
}

let searchTimer: number | null = null
/** 搜索请求序号：避免慢的旧请求覆盖新结果 */
let requestId = 0

function readTagFromQuery(): string | null {
  const value = route.query.tag
  return typeof value === 'string' && value !== '' ? value : null
}

const isSearching = computed(() => keyword.value.trim() !== '')

const activeTag = computed(
  () => tags.value.find((tag) => tag.id === activeTagId.value) ?? null,
)

/** 过滤条只展示有关联笔记的标签，当前筛选的标签始终保留 */
const filterTags = computed(() =>
  tags.value.filter((tag) => tag.note_count > 0 || tag.id === activeTagId.value),
)

const metaText = computed(() => {
  const scope = activeTag.value ? `标签「${activeTag.value.name}」` : ''

  if (isSearching.value) {
    return scope
      ? `在${scope}中找到 ${notes.value.length} 条与「${keyword.value.trim()}」相关的笔记`
      : `找到 ${notes.value.length} 条与「${keyword.value.trim()}」相关的笔记`
  }

  return scope ? `${scope}下共 ${notes.value.length} 条笔记` : `共 ${notes.value.length} 条笔记`
})

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

async function loadTags(): Promise<void> {
  try {
    tags.value = await tagsApi.overview()
  } catch {
    // 标签筛选属于增强能力，加载失败不影响笔记列表
    tags.value = []
  }
}

async function load(searchKeyword = keyword.value): Promise<void> {
  const currentRequest = ++requestId
  isLoading.value = true
  errorMessage.value = null

  try {
    const trimmed = searchKeyword.trim()
    const tagId = activeTagId.value
    const result = trimmed
      ? await notesApi.searchNotes(trimmed, tagId)
      : await notesApi.listNotes(tagId)

    if (currentRequest === requestId) {
      if (preview.value && !result.some(note => note.id === preview.value?.id)) closePreview(false)
      notes.value = result
    }
  } catch (error) {
    if (currentRequest === requestId) {
      errorMessage.value = errorText(error)
    }
  } finally {
    if (currentRequest === requestId) {
      isLoading.value = false
    }
  }
}

function selectTag(tagId: string | null): void {
  if (tagId === activeTagId.value) return

  const query = { ...route.query }
  if (tagId) {
    query.tag = tagId
  } else {
    delete query.tag
  }

  void router.replace({ query })
}

function scheduleSearch(): void {
  notice.value = null

  if (searchTimer !== null) {
    window.clearTimeout(searchTimer)
  }

  searchTimer = window.setTimeout(() => {
    searchTimer = null
    void load()
  }, 300)
}

function clearSearch(): void {
  keyword.value = ''

  if (searchTimer !== null) {
    window.clearTimeout(searchTimer)
    searchTimer = null
  }

  void load('')
}

function openNote(note: NoteSummary): void {
  void noteNav.open(note.knowledge_point_id, note.id)
}

async function exportNote(note: NoteSummary): Promise<void> {
  if (exportingId.value) return

  exportingId.value = note.id
  errorMessage.value = null

  try {
    const path = await exportNoteToMarkdown(note)
    if (path) {
      notice.value = `已导出「${note.title}」到 ${path}`
    }
  } catch (error) {
    errorMessage.value = errorText(error)
  } finally {
    exportingId.value = null
  }
}

const importReceipt = ref<{ pointId: string, noteId: string } | null>(null)
async function openImported() {
  const target = importReceipt.value
  if (!target) return
  if (await noteNav.open(target.pointId, target.noteId)) importReceipt.value = null
  else notice.value = '已保存，无法打开目标笔记'
}

async function onImported(pointId: string, title: string, noteId: string): Promise<void> {
  importOpen.value = false
  notice.value = `已导入「${title}」`

  importReceipt.value = { pointId, noteId }
  await load()
  await openImported()
}

onMounted(async () => {
  activeTagId.value = readTagFromQuery()
  await Promise.all([loadTags(), load('')])
})

// 标签筛选写进路由，便于从标签管理页直接带标签进入
watch(
  () => route.query.tag,
  () => {
    const next = readTagFromQuery()
    if (next === activeTagId.value) return

    activeTagId.value = next
    void load()
  },
)

onBeforeUnmount(() => {
  if (searchTimer !== null) window.clearTimeout(searchTimer)
})
</script>

<template>
  <div class="page">
    <PageHeader title="笔记库">
      <template #actions>
        <button type="button" class="primary-button" @click="importOpen = true">
          <AppIcon name="upload" :size="16" />
          导入 Markdown
        </button>
      </template>
    </PageHeader>

    <div v-if="errorMessage" class="alert-bar" role="alert">
      <AppIcon name="alert" :size="16" />
      <span>{{ errorMessage }}</span>
      <button type="button" class="alert-bar__dismiss" @click="errorMessage = null">关闭</button>
    </div>

    <div v-if="notice" class="notice-bar" role="status">
      <AppIcon name="check" :size="15" />
      <span>{{ notice }}</span>
      <button v-if="importReceipt" @click="openImported">重试打开</button>
      <button type="button" class="alert-bar__dismiss" @click="notice = null">关闭</button>
    </div>

    <section class="library-bar">
      <div class="search-field">
        <AppIcon name="search" :size="16" class="search-field__icon" />
        <input
          v-model="keyword"
          class="search-field__input"
          type="text"
          placeholder="搜索笔记标题或正文…"
          aria-label="搜索笔记"
          @input="scheduleSearch"
        />
        <button
          v-if="keyword"
          type="button"
          class="search-field__clear"
          aria-label="清空搜索"
          @click="clearSearch"
        >
          <AppIcon name="x" :size="14" />
        </button>
      </div>

      <span class="library-bar__meta">{{ metaText }}</span>
    </section>

    <div v-if="tags.length" class="tag-filters" aria-label="按标签筛选">
      <button
        type="button"
        class="filter-chip"
        :class="{ 'is-active': activeTagId === null }"
        @click="selectTag(null)"
      >
        全部
      </button>
      <button
        v-for="tag in filterTags"
        :key="tag.id"
        type="button"
        class="filter-chip"
        :class="{ 'is-active': activeTagId === tag.id }"
        @click="selectTag(tag.id)"
      >
        #{{ tag.name }}
        <span class="filter-chip__count">{{ tag.note_count }}</span>
      </button>
      <RouterLink to="/tags" class="filter-chip filter-chip--link" title="管理标签">
        <AppIcon name="tag" :size="13" />
        管理标签
      </RouterLink>
    </div>

    <div v-if="isLoading && !notes.length" class="library-state">
      <span class="spinner" />
      <span>正在加载笔记…</span>
    </div>

    <div v-else-if="errorMessage && !notes.length" class="empty-panel library-empty">
      <div class="empty-panel__icon">
        <AppIcon name="alert" :size="20" />
      </div>
      <h3>笔记加载失败</h3>
      <p>{{ errorMessage }}</p>
      <button type="button" class="primary-button" @click="load()">重新加载</button>
    </div>

    <div v-else-if="!notes.length" class="empty-panel library-empty">
      <div class="empty-panel__icon">
        <AppIcon :name="isSearching ? 'search' : 'notes'" :size="22" />
      </div>
      <h3>
        {{
          isSearching
            ? '没有找到匹配的笔记'
            : activeTag
              ? `标签「${activeTag.name}」下没有笔记`
              : '还没有笔记'
        }}
      </h3>
      <p>
        {{
          isSearching
            ? `没有笔记的标题或正文包含「${keyword.trim()}」，换个关键字试试。`
            : activeTag
              ? '给笔记添加这个标签后，它就会出现在这里。'
              : '选择知识点开始写作，或导入 Markdown 文件。'
        }}
      </p>
      <button
        v-if="isSearching"
        type="button"
        class="ghost-button"
        @click="clearSearch"
      >
        清空搜索条件
      </button>
      <button
        v-else-if="activeTag"
        type="button"
        class="ghost-button"
        @click="selectTag(null)"
      >
        查看全部笔记
      </button>
      <RouterLink v-else to="/notes" class="primary-button">
        <AppIcon name="notes" :size="16" />
        前往笔记工作区
      </RouterLink>
    </div>

    <div v-else class="library-results" :class="{ 'has-preview': preview }" @keydown.esc="closePreview()">
      <ul class="note-list" aria-label="笔记列表">
        <li v-for="note in notes" :key="note.id" class="note-item" @contextmenu.prevent="noteMenu($event, note)" :class="{ 'is-selected': preview?.id === note.id }">
          <button type="button" class="note-item__main" @click="openNote(note)" :title="`打开 ${note.title}`">
            <span class="note-item__subject">
              <strong>{{ note.title }}</strong>
              <span v-if="note.excerpt">{{ note.excerpt }}</span>
            </span>
            <span class="note-item__location">
              <span>{{ note.course_name }} / {{ note.knowledge_point_title }}</span>
              <span v-if="note.tag_names.length">#{{ note.tag_names.join('  #') }}</span>
            </span>
            <span class="note-item__meta">
              <time>{{ formatDateTime(note.updated_at) }}</time>
              <span>{{ note.character_count }} 字</span>
            </span>
          </button>
          <div class="note-item__actions">
            <button type="button" class="icon-button" title="预览笔记" :aria-label="`预览 ${note.title}`"
              :aria-pressed="preview?.id === note.id" @click="showPreview(note, $event.currentTarget)">
              <AppIcon name="eye" :size="16" />
            </button>
            <button
              type="button" class="icon-button" title="更多操作" :aria-label="`${note.title} 的更多操作`"
              aria-haspopup="menu" aria-expanded="false" @click="noteMenu($event, note)"
            >
              <span v-if="exportingId === note.id" class="spinner" />
              <AppIcon v-else name="more" :size="17" />
            </button>
          </div>
        </li>
      </ul>
      <aside v-if="preview" :key="preview.id" ref="previewPanel" tabindex="-1" class="note-preview" aria-label="笔记预览">
        <header>
          <button type="button" class="ghost-button" @click="openNote(preview)">打开笔记</button>
          <button type="button" class="icon-button" aria-label="关闭预览" title="关闭预览 (Esc)" @click="closePreview()">
            <AppIcon name="x" :size="17" />
          </button>
        </header>
        <h2>{{ preview.title }}</h2>
        <p>{{ preview.course_name }} / {{ preview.knowledge_point_title }}</p>
        <p v-if="previewLoading" role="status">正在读取笔记…</p>
        <p v-else-if="previewError" role="alert">{{ previewError }}</p>
        <div v-else-if="previewHtml" class="markdown-body" v-html="previewHtml" />
        <p v-else>这篇笔记还没有正文。</p>
      </aside>
    </div>

    <RowMenu ref="menu" />
    <MarkdownImportDialog
      :open="importOpen"
      @close="importOpen = false"
      @imported="onImported"
    />
  </div>
</template>

<style scoped>
.library-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 10px 16px;
  align-items: center;
  justify-content: space-between;
}

.search-field {
  position: relative;
  display: flex;
  flex: 1 1 320px;
  gap: 8px;
  align-items: center;
  min-width: 0;
  height: 38px;
  padding: 0 10px 0 12px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    box-shadow var(--transition-fast);
}

.search-field:focus-within {
  background: var(--color-surface);
  border-color: var(--color-accent);
  box-shadow: 0 0 0 2px var(--color-accent-soft);
}

.search-field__icon {
  flex: 0 0 auto;
  color: var(--color-text-muted);
}

.search-field__input {
  flex: 1;
  min-width: 0;
  height: 100%;
  padding: 0;
  font-size: 13px;
  background: transparent;
  border: none;
  outline: none;
}

.search-field__input::placeholder {
  color: var(--color-text-muted);
}

.search-field__clear {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 22px;
  height: 22px;
  padding: 0;
  color: var(--color-text-muted);
  background: transparent;
  border: none;
  border-radius: 4px;
}

.search-field__clear:hover {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.library-bar__meta {
  overflow-wrap: anywhere;
  color: var(--color-text-muted);
  font-size: 13px;
}

.tag-filters {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}

.filter-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 9px;
  font-size: 13px;
  color: var(--color-text-secondary);
  background: none;
  border: 0;
  border-radius: var(--radius-sm);
  overflow-wrap: anywhere;
}
.filter-chip:hover { background: var(--color-surface-hover); }
.filter-chip.is-active, .note-item.is-selected, [aria-pressed=true] {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
}
.filter-chip__count { font-size: 12px; color: var(--color-text-muted); }
.filter-chip--link { margin-left: auto; }
.library-results {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  align-items: start;
  border-top: 1px solid var(--color-border);
}
.library-results.has-preview { grid-template-columns: minmax(0, 1fr) minmax(0, 1.1fr); }
.note-list { container: entries / inline-size; }
.note-item { display: flex; align-items: center; border-bottom: 1px solid var(--color-border); }
.note-item:hover { background: var(--color-surface-soft); }
.note-item__main {
  display: grid;
  flex: 1;
  grid-template-columns: minmax(0, 1.7fr) minmax(0, 1fr) auto;
  align-items: center;
  gap: 14px;
  padding: 14px 10px;
  min-width: 0;
  font-size: 13px;
  color: var(--color-text-muted);
  text-align: left;
  background: none;
  border: 0;
}
.note-item__main > span { display: grid; gap: 4px; min-width: 0; }
.note-item__main :is(strong, span span) { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.note-item__main strong { font-size: 15px; color: var(--color-text); font-weight: 600; }
.note-item__main:hover strong { color: var(--color-accent-strong); }
.note-item__meta { text-align: right; font-size: 12px; }
.note-item__actions { display: flex; padding-inline: 6px; }
.note-preview {
  position: sticky;
  top: 0;
  padding: 0 clamp(18px, 2cqi, 36px) 32px;
  border-left: 1px solid var(--color-border);
  max-height: calc(100dvh - 112px);
  overflow: auto;
  overflow-wrap: anywhere;
}
.note-preview header {
  position: sticky;
  top: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding-block: 10px;
  background: var(--color-surface);
}
.note-preview .markdown-body { font-size: var(--font-reading); }
.note-preview h2 { margin-top: 20px; font-size: var(--font-page); }
.note-preview > p { color: var(--color-text-muted); margin: 6px 0 24px; font-size: 13px; }
@container entries (max-width: 680px) {
  .note-item__main { grid-template-columns: minmax(0, 1fr); gap: 4px; }
  .note-item__main > .note-item__location { display: flex; gap: 10px; font-size: 12px; }
  .note-item__main > .note-item__meta { display: flex; gap: 10px; }
  .note-item__actions { flex-direction: column; padding: 0; }
}
@container page (max-width: 840px) {
  .library-results.has-preview { grid-template-columns: minmax(0, 1fr); }
  .has-preview .note-list { display: none; }
  .note-preview { position: static; padding-inline: 0; border: 0; max-height: none; overflow: visible; }
}

.library-state {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
  padding: 56px 0;
  color: var(--color-text-muted);
  font-size: 13px;
}

.library-empty {
  gap: 8px;
  padding: 48px 18px;
  background: var(--color-surface);
}

.library-empty .primary-button,
.library-empty .ghost-button {
  margin-top: 6px;
}

.alert-bar,
.notice-bar {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 10px 14px;
  font-size: 12.5px;
  border-radius: var(--radius-sm);
}

.alert-bar {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger);
}

.notice-bar {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent);
}

.alert-bar__dismiss {
  margin-left: auto;
  padding: 0;
  color: inherit;
  font-size: 12px;
  background: none;
  border: none;
  text-decoration: underline;
  text-underline-offset: 3px;
}

</style>
