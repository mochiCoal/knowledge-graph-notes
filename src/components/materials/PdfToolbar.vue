<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { MAX_ZOOM, MIN_ZOOM } from '@/utils/materialReading'
import type { usePdfReader } from './usePdfReader'

const props = defineProps<{
  reader: ReturnType<typeof usePdfReader>
  total: number
  sideOpen: boolean
  noteOpen: boolean
  fullscreen: boolean
  temporary?: boolean
  selected: boolean
  canWrite: boolean
}>()
const emit = defineEmits<{
  sidebar: []; notes: []; fullscreen: []; excerpt: []; write: []; card: []
  chapters: []; links: []; structure: []
}>()
const { page, zoom, mode, query, status, searchOpen, scale, go, find, openSearch, closeSearch } = props.reader
const more = ref<HTMLDivElement>()
const expanded = ref(false)

function dismiss(event: Event) {
  if (!more.value?.contains(event.target as Node)) expanded.value = false
}
function closeMenu(event: KeyboardEvent) {
  if (event.key !== 'Escape' || !expanded.value || more.value?.closest('[inert]')) return
  if (event.target instanceof Element && event.target.tagName === 'OPTION') return
  event.preventDefault()
  expanded.value = false
  more.value?.querySelector('button')?.focus()
}
onMounted(() => {
  document.addEventListener('pointerdown', dismiss)
  document.addEventListener('keydown', closeMenu, true)
})
onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', dismiss)
  document.removeEventListener('keydown', closeMenu, true)
})

function jump(event: Event) {
  const input = event.target as HTMLInputElement
  if (input.value) go(Math.min(props.total, Math.max(1, Math.trunc(Number(input.value)))))
  input.value = String(page.value)
}
</script>

<template>
  <div class="pdf-tools" role="group" aria-label="PDF 阅读工具">
    <div class="group">
      <button type="button" :aria-pressed="sideOpen" :title="sideOpen ? '收起侧栏' : '展开侧栏'"
        :aria-label="sideOpen ? '收起侧栏' : '展开侧栏'" @click="emit('sidebar')">
        <AppIcon name="panel-left" :size="18" />
      </button>
      <button type="button" :aria-pressed="searchOpen" title="查找正文 (Ctrl+F)" aria-label="查找正文"
        @click="searchOpen ? closeSearch() : openSearch()">
        <AppIcon name="search" :size="18" />
      </button>
    </div>
    <div class="group pages">
      <button type="button" :disabled="page <= 1" aria-label="上一页" title="上一页 (Page Up)" @click="go(page - 1)">
        <AppIcon name="chevron-right" :size="17" class="back" />
      </button>
      <input type="number" min="1" :max="total" :value="page" aria-label="跳转页码"
        @focus="($event.target as HTMLInputElement).select()" @change="jump"
        @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" />
      <span>/ {{ total }}</span>
      <button type="button" :disabled="page >= total" aria-label="下一页" title="下一页 (Page Down)" @click="go(page + 1)">
        <AppIcon name="chevron-right" :size="17" />
      </button>
    </div>
    <div class="group">
      <button type="button" :disabled="zoom <= MIN_ZOOM" aria-label="缩小" title="缩小 (Ctrl+−)" @click="scale(zoom - 0.1)">
        <AppIcon name="minimize" :size="18" />
      </button>
      <FilterSelect aria-label="页面缩放" title="缩放和适应方式" :model-value="mode" @update:model-value="scale($event)">
        <option value="page-width">适合宽度{{ mode === 'page-width' ? ' · ' + Math.round(zoom * 100) + '%' : '' }}</option>
        <option value="page-fit">适合整页{{ mode === 'page-fit' ? ' · ' + Math.round(zoom * 100) + '%' : '' }}</option>
        <option v-if="mode === 'custom'" value="custom" hidden>{{ Math.round(zoom * 100) }}%</option>
        <option v-for="n in [50, 75, 100, 125, 150, 200, 250, 300]" :key="n" :value="n / 100">{{ n }}%</option>
      </FilterSelect>
      <button type="button" :disabled="zoom >= MAX_ZOOM" aria-label="放大" title="放大 (Ctrl++)" @click="scale(zoom + 0.1)">
        <AppIcon name="plus" :size="17" />
      </button>
      <button type="button" aria-label="顺时针旋转" title="顺时针旋转 90°" @click="reader.rotate">
        <AppIcon name="refresh" :size="16" />
      </button>
    </div>
    <div class="group actions">
      <template v-if="!temporary">
        <button type="button" :disabled="!canWrite" :class="{ picked: selected }" @mousedown.prevent @click="emit('excerpt')">
          {{ selected ? '摘录所选' : '摘录本页' }}
        </button>
        <button v-if="selected" type="button" class="picked" @mousedown.prevent @click="emit('write')">
          写入笔记
        </button>
        <button type="button" :disabled="!canWrite" :class="{ picked: selected }" @mousedown.prevent @click="emit('card')">
          {{ selected ? '选文制卡' : '本页制卡' }}
        </button>
        <button type="button" :aria-pressed="noteOpen" title="分屏笔记" aria-label="分屏笔记" @click="emit('notes')">
          <AppIcon name="split" :size="16" /><span class="note-label">分屏笔记</span>
        </button>
        <div ref="more" class="more">
          <button type="button" aria-label="更多阅读工具" title="更多阅读工具与 OCR" :aria-expanded="expanded" @click="expanded = !expanded">
            <AppIcon name="more" :size="18" />
          </button>
          <div v-if="expanded" class="menu">
            <button type="button" @click="expanded = false; emit('chapters')">章节转 Markdown</button>
            <button type="button" @click="expanded = false; emit('links')">关联与标签</button>
            <button type="button" @click="expanded = false; emit('structure')">提取课程结构</button>
            <slot />
          </div>
        </div>
      </template>
      <button type="button" :aria-label="fullscreen ? '退出全屏' : '全屏'" :title="fullscreen ? '退出全屏 (Esc)' : '全屏'"
        @click="emit('fullscreen')">
        <AppIcon :name="fullscreen ? 'restore' : 'focus'" :size="17" />
      </button>
    </div>
  </div>
  <div v-if="searchOpen" class="find" role="search">
    <AppIcon name="search" :size="16" />
    <input :ref="reader.searchInput" v-model="query" type="search" aria-label="查找 PDF 正文" placeholder="查找 PDF 正文"
      @input="!($event as InputEvent).isComposing && find()"
      @keydown.enter="!$event.isComposing && find(true, $event.shiftKey)" />
    <span role="status">{{ status }}</span>
    <button type="button" :disabled="!query.trim()" aria-label="上一处" title="上一处 (Shift+Enter)" @click="find(true, true)">
      <AppIcon name="chevron-right" :size="16" class="back" />
    </button>
    <button type="button" :disabled="!query.trim()" aria-label="下一处" title="下一处 (Enter)" @click="find(true)">
      <AppIcon name="chevron-right" :size="16" />
    </button>
    <button type="button" aria-label="关闭查找" title="关闭查找 (Esc)" @click="closeSearch">
      <AppIcon name="x" :size="16" />
    </button>
  </div>
</template>

<style scoped>
.pdf-tools, .group, .find, button {
  display: flex;
  align-items: center;
  gap: 4px;
}
.pdf-tools, .find {
  flex-wrap: wrap;
  padding: 7px 12px;
  border-bottom: 1px solid var(--color-border);
  background: var(--color-surface);
  color: var(--color-text-secondary);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  user-select: none;
}
.group + .group:not(.actions) {
  padding-left: 8px;
  margin-left: 4px;
  border-left: 1px solid var(--color-border);
}
.actions { margin-left: auto; }
button, input, .menu :slotted(button) {
  border: 1px solid transparent;
  border-radius: 6px;
  height: 30px;
  padding: 0 6px;
  justify-content: center;
  background: transparent;
  color: inherit;
  cursor: pointer;
}
.filter-select, .menu :slotted(.filter-select) { height: 30px; }
input {
  color: var(--color-text);
  background: var(--color-surface-soft);
  border-color: var(--color-border);
}
button:hover:not(:disabled), .menu :slotted(button:hover) { background: var(--color-surface-hover); }
button[aria-pressed=true], button.picked, button[aria-expanded=true] {
  background: var(--color-accent-soft);
  color: var(--color-accent-strong);
}
button:disabled { opacity: 0.4; cursor: default; }
.back { transform: rotate(180deg); }
.pages input { width: 4em; text-align: center; cursor: text; appearance: textfield; }
.pages input::-webkit-inner-spin-button, .pages input::-webkit-outer-spin-button { appearance: none; }
.pages span { padding-inline: 3px; white-space: nowrap; }
.find { justify-content: end; }
.find input { width: min(270px, 42%); cursor: text; }
.find span { min-width: 64px; text-align: center; }
.more { position: relative; }
.menu {
  position: absolute;
  right: 0;
  top: calc(100% + 6px);
  z-index: 5;
  width: 206px;
  padding: 6px;
  display: grid;
  gap: 3px;
  background: var(--color-surface-raised);
  color: var(--color-text);
  box-shadow: var(--shadow-pop);
  border: 1px solid var(--color-border);
  border-radius: 9px;
}
.menu button { justify-content: start; }
@container (max-width: 860px) {
  .note-label { display: none; }
  .pdf-tools { padding: 6px; }
  .group { gap: 1px; }
}
</style>
