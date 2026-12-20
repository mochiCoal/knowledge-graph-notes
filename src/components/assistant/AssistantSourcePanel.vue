<script setup lang="ts">
import { nextTick, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import type { ChatSource } from '@/types/assistant'
import { resolveSourceNavigation } from '@/utils/assistantCitations'

const props = defineProps<{
  sources: ChatSource[]
  open: boolean
  activeIndex: number | null
}>()

const emit = defineEmits<{
  'update:open': [open: boolean]
  navigate: [source: ChatSource]
}>()

const itemElements = new Map<number, HTMLElement>()

function setItemRef(index: number, element: unknown) {
  if (element instanceof HTMLElement) {
    itemElements.set(index, element)
  } else {
    itemElements.delete(index)
  }
}

function canNavigate(source: ChatSource): boolean {
  return resolveSourceNavigation(source) !== null
}

function onNavigate(source: ChatSource) {
  if (!canNavigate(source)) return
  emit('navigate', source)
}

watch(
  [() => props.open, () => props.activeIndex],
  async ([isOpen, activeIndex]) => {
    if (!isOpen || activeIndex === null) return
    await nextTick()
    const element = itemElements.get(activeIndex)
    if (element && typeof element.scrollIntoView === 'function') {
      element.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
    }
  },
)
</script>

<template>
  <section class="source-panel">
    <button
      class="source-panel__toggle"
      type="button"
      :aria-expanded="props.open"
      @click="emit('update:open', !props.open)"
    >
      <span class="source-panel__toggle-icon">
        <AppIcon name="library" :size="14" />
      </span>
      <span class="source-panel__toggle-label">参考来源</span>
      <span class="source-panel__count">{{ props.sources.length }}</span>
      <AppIcon
        name="chevron-right"
        :size="14"
        class="source-panel__chevron"
        :class="{ 'is-open': props.open }"
      />
    </button>

    <template v-if="props.open">
      <p class="source-panel__hint">点击来源可跳转到对应笔记、知识点或课程</p>
      <ul class="source-panel__list">
        <li v-for="source in props.sources" :key="`${source.index}-${source.chunk_id}`">
          <button
            :ref="(element) => setItemRef(source.index, element)"
            class="source-item"
            :class="{
              'is-active': props.activeIndex === source.index,
              'is-static': !canNavigate(source),
            }"
            type="button"
            :title="canNavigate(source) ? '打开来源' : undefined"
            @click="onNavigate(source)"
          >
            <span class="source-item__index">[{{ source.index }}]</span>
            <span class="source-item__content">
              <span class="source-item__label">{{ source.label }}</span>
              <span class="source-item__snippet">{{ source.snippet }}</span>
              <span v-if="source.stale" class="source-item__stale">
                <AppIcon name="alert" :size="12" />
                <span>索引可能不是最新</span>
              </span>
            </span>
            <AppIcon
              v-if="canNavigate(source)"
              name="arrow-right"
              :size="14"
              class="source-item__arrow"
            />
          </button>
        </li>
      </ul>
    </template>
  </section>
</template>

<style scoped>
.source-panel {
  margin-top: 10px;
  overflow: hidden;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.source-panel__toggle {
  display: flex;
  gap: 7px;
  align-items: center;
  width: 100%;
  padding: 8px 10px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  text-align: left;
  cursor: pointer;
  background: transparent;
  border: 0;
  transition: color var(--transition-fast);
}

.source-panel__toggle:hover {
  color: var(--color-text);
}

.source-panel__toggle-icon {
  display: inline-flex;
  color: var(--color-text-muted);
}

.source-panel__toggle-label {
  flex: 1;
}

.source-panel__count {
  display: inline-grid;
  place-items: center;
  min-width: 18px;
  height: 17px;
  padding: 0 5px;
  color: var(--color-text-secondary);
  font-size: 10px;
  font-variant-numeric: tabular-nums;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.source-panel__chevron {
  color: var(--color-text-muted);
  transition: transform var(--transition-fast);
}

.source-panel__chevron.is-open {
  transform: rotate(90deg);
}

.source-panel__hint {
  margin: 0;
  padding: 0 10px 7px;
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.source-panel__list {
  display: flex;
  flex-direction: column;
  gap: 1px;
  max-height: 270px;
  margin: 0;
  padding: 0 5px 6px;
  overflow-y: auto;
  list-style: none;
}

.source-item {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  width: 100%;
  padding: 7px 7px;
  color: inherit;
  text-align: left;
  cursor: pointer;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast);
}

.source-item:hover {
  background: var(--color-surface);
}

.source-item.is-active {
  background: var(--color-surface);
  border-color: var(--color-accent-border);
}

.source-item.is-static {
  cursor: default;
}

.source-item.is-static:hover {
  background: transparent;
}

.source-item__index {
  flex: 0 0 auto;
  padding-top: 1px;
  color: var(--color-accent);
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-weight: 600;
}

.source-item__content {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.source-item__label {
  color: var(--color-text);
  font-size: 11.5px;
  font-weight: 500;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.source-item__snippet {
  display: -webkit-box;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 3;
}

.source-item__stale {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  width: fit-content;
  padding: 1px 6px;
  color: var(--color-warning);
  font-size: 10px;
  background: var(--color-warning-soft);
  border-radius: 999px;
}

.source-item__arrow {
  flex: 0 0 auto;
  margin-top: 3px;
  color: var(--color-text-muted);
}
</style>
