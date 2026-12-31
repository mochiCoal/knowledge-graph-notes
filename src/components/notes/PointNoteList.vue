<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import RowMenu from '@/components/common/RowMenu.vue'
import { useNotesStore } from '@/stores/notes'
import { noteChoices } from '@/utils/noteNavigation'

const notes = useNotesStore()
const props = defineProps<{ embedded?: boolean }>()
const emit = defineEmits<{ opened: [], chooseTemplate: [] }>()
const list = ref<HTMLElement>()
const createMenu = ref<InstanceType<typeof RowMenu>>()
const expanded = computed(() => !props.embedded || notes.articlesOpen)
const templateLabel = computed(() => notes.draft.content.trim() ? '用模板新建一篇' : '使用模板')
const templateDisabled = computed(() => notes.isLoadingNote || notes.loadFailed)
const rows = computed(() => noteChoices(notes.pointNotes))
watch(() => [notes.note?.id, notes.pointNotes, expanded.value], () => {
  void nextTick(() => list.value?.querySelector?.('[aria-current="true"]')?.scrollIntoView?.({ block: 'nearest' }))
}, { immediate: true })

function showCreateMenu(event: MouseEvent) {
  createMenu.value?.open(event, () => [
    { label: '新建空白笔记', icon: 'notes', run: () => open() },
    { label: templateLabel.value, icon: 'library', disabled: templateDisabled.value, run: () => emit('chooseTemplate') },
  ])
}

async function open(id?: string) {
  if (!notes.selectedPointId) return
  if (id ? await notes.selectPoint(notes.selectedPointId, id) : await notes.startIndependentNote(notes.selectedPointId)) {
    emit('opened')
    await nextTick()
    await nextTick()
    if (id) notes.focusEditor++
    else notes.focusTitle++
  }
}
</script>

<template>
  <div v-if="embedded" class="articles-header">
    <button class="articles-toggle" :aria-expanded="expanded" @click="notes.articlesOpen = !expanded">
      <AppIcon name="chevron-right" :size="13" />
      本点笔记 · {{ rows.length }}
    </button>
    <button class="icon-button" type="button" title="新建笔记" aria-label="新建笔记"
      aria-haspopup="menu" aria-expanded="false" @click="showCreateMenu">
      <AppIcon name="plus" :size="16" />
    </button>
    <RowMenu :key="notes.sessionKey" ref="createMenu" />
  </div>
  <div v-if="expanded" ref="list" class="articles" :class="{ 'articles--dialog': !embedded }" aria-label="当前知识点的笔记">
    <button v-if="notes.createId" aria-current="true" @click="notes.focusEditor++; emit('opened')">新草稿 · 未保存</button>
    <span v-if="notes.listLoading" role="status">正在加载…</span>
    <button v-else-if="notes.listError" @click="notes.refreshPointNotes()">列表加载失败 · 重新加载</button>
    <span v-else-if="!rows.length">还没有笔记</span>
    <button v-for="row in rows" :key="row.noteId" :title="row.title" class="article-row"
      :aria-current="notes.note?.id === row.noteId ? 'true' : undefined" @click="open(row.noteId)">
      <AppIcon name="notes" :size="14" />
      <span>{{ row.title }}</span>
    </button>
  </div>
  <div v-if="!embedded" class="articles-create">
    <button class="ghost-button" @click="open()">＋ 新建笔记</button>
    <button class="ghost-button" :disabled="templateDisabled" @click="emit('chooseTemplate')">{{ templateLabel }}</button>
  </div>
</template>

<style scoped>
.articles { overflow: auto; min-height: 0; padding: 4px 8px 8px; }
.articles--dialog { max-height: 50vh; }
.articles-header, .articles-create { display: flex; gap: 6px; align-items: center; padding: 5px 8px; }
.articles-create { flex-wrap: wrap; border-top: 1px solid var(--color-border); padding-top: 12px; }
.articles-toggle, .articles button { background: transparent; border: none; cursor: pointer; }
.articles-toggle {
  display: flex;
  flex: 1;
  gap: 5px;
  align-items: center;
  padding: 6px;
  font-size: 12px;
  font-weight: 600;
  color: var(--color-text-secondary);
}
.articles-toggle[aria-expanded="true"] .app-icon { transform: rotate(90deg); }
.articles-toggle:hover { color: var(--color-accent-strong); }
button:focus-visible { outline: 2px solid var(--color-accent); outline-offset: -2px; }
.articles > * { display: block; width: 100%; padding: 7px 10px; text-align: left; font-size: 13px; color: var(--color-text-secondary); border-radius: 6px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.articles button:hover, .articles button[aria-current] { background: var(--color-accent-soft); color: var(--color-accent-strong); }
.articles .article-row { display: flex; gap: 7px; align-items: center; }
.article-row span { overflow: hidden; text-overflow: ellipsis; }
button[aria-current] { font-weight: 600; }
</style>
