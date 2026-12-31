<script setup lang="ts">
import { computed, shallowRef, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import type { OutlineItem } from '@/utils/markdownOutline'

const props = defineProps<{
  items: OutlineItem[]
  activeIndex?: number
  embedded?: boolean
  canDock?: boolean
}>()

const emit = defineEmits<{
  select: [item: OutlineItem, index: number]
  close: []
  dock: []
}>()

const rootEl = shallowRef<HTMLElement | null>(null)
const listEl = shallowRef<HTMLUListElement | null>(null)
const firstLevel = computed(() => props.embedded
  ? props.items.reduce((level, item) => Math.min(level, item.level), 6)
  : 1)

// 只移动目录列表，避免 scrollIntoView 连带滚动正文或外层工作区。
watch([listEl, () => props.activeIndex], ([list, index], [previousList]) => {
  if (!list || index == null || index < 0 || !list.clientHeight) return
  const row = list.children[index] as HTMLElement | undefined
  if (!row) return
  const top = row.offsetTop
  const bottom = top + row.offsetHeight
  if (list === previousList && top >= list.scrollTop && bottom <= list.scrollTop + list.clientHeight) return
  list.scrollTop = Math.max(0, (top + bottom - list.clientHeight) / 2)
}, { flush: 'post' })

function isComposingKey(event: KeyboardEvent): boolean {
  return (
    Boolean(event.isComposing) ||
    (event as KeyboardEvent & { keyCode?: number }).keyCode === 229
  )
}

function onPanelKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return
  event.stopPropagation()
  if (isComposingKey(event)) return
  event.preventDefault()
  emit('close')
}

function itemLabel(item: OutlineItem): string {
  return item.text || `H${item.level} 空标题`
}

defineExpose({
  get root() {
    return rootEl.value
  },
})
</script>

<template>
  <div
    ref="rootEl"
    class="editor-outline-panel"
    :class="{ 'is-embedded': embedded }"
    role="region"
    aria-label="文章目录"
    @keydown="onPanelKeydown"
  >
    <button v-if="canDock" class="outline-pin" type="button" @click="emit('dock')">
      <AppIcon name="panel-right" :size="14" />在侧栏打开大纲
    </button>
    <ul v-if="props.items.length" ref="listEl" class="outline-list">
      <li v-for="(item, index) in props.items" :key="`${item.line}-${index}`" class="outline-list-item">
        <button
          type="button"
          class="outline-item"
          :aria-current="index === props.activeIndex ? 'location' : undefined"
          :style="{ paddingLeft: `${(item.level - firstLevel) * 12 + 12}px` }"
          :title="itemLabel(item)"
          :aria-label="`跳转到标题：${itemLabel(item)}`"
          @click="emit('select', item, index)"
        >
          <span class="outline-item-text">{{ item.text || '（空标题）' }}</span>
        </button>
      </li>
    </ul>
    <p v-else-if="embedded" class="outline-empty">
      暂无标题
      <span>使用格式栏的标题菜单，或在行首输入「## 」添加标题。</span>
    </p>
    <p v-else class="outline-empty">暂无标题</p>
  </div>
</template>

<style scoped>
.editor-outline-panel {
  display: flex;
  flex-direction: column;
  min-height: 0;
  max-height: inherit;
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 10px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12);
  color: var(--color-text);
  font-size: 12.5px;
}
.editor-outline-panel.is-embedded {
  flex: 1;
  border: none;
  border-radius: 0;
  box-shadow: none;
}
.is-embedded .outline-list { padding: 10px 8px; }
.is-embedded .outline-item {
  padding-block: 8px;
  border-radius: var(--radius-sm);
  font-size: 13px;
}
.is-embedded .outline-item[aria-current="location"] {
  box-shadow: inset 2px 0 var(--color-accent);
}
.outline-pin {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: flex-end;
  gap: 5px;
  padding: 8px 12px;
  background: transparent;
  color: var(--color-text-secondary);
  border: none;
  border-bottom: 1px solid var(--color-border);
  font-size: 12px;
}
.outline-pin:hover { color: var(--color-accent-strong); background: var(--color-surface-soft); }
.outline-list {
  position: relative;
  flex: 1;
  min-height: 0;
  margin: 0;
  padding: 6px 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  list-style: none;
}
.outline-list-item {
  margin: 0;
}
.outline-item {
  display: block;
  width: 100%;
  padding-top: 5px;
  padding-right: 12px;
  padding-bottom: 5px;
  border: none;
  background: transparent;
  color: var(--color-text);
  text-align: left;
  font-size: 12.5px;
  cursor: pointer;
}
.outline-item:hover {
  background: var(--color-surface-soft);
}
.outline-item[aria-current="location"] {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  font-weight: 600;
}
.outline-item-text {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.outline-empty {
  margin: 0;
  padding: 20px 12px;
  color: var(--color-text-muted);
  text-align: center;
}
.outline-empty span { display: block; padding: 8px 10px; font-size: 12px; line-height: 1.7; }
</style>
