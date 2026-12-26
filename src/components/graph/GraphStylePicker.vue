<script setup lang="ts">
import { ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { useGraphStore } from '@/stores/graph'
import { GRAPH_STYLES, GRAPH_STYLE_OPTIONS, type GraphStyle } from '@/utils/graphStyle'

const graph = useGraphStore()
const open = ref(false)
const trigger = ref<HTMLButtonElement | null>(null)

function close(): void {
  open.value = false
  trigger.value?.focus()
}

function choose(style: GraphStyle): void {
  graph.setStyleMode(style)
  close()
}

function onFocusOut(event: FocusEvent): void {
  if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node | null)) {
    open.value = false
  }
}
</script>

<template>
  <div class="graph-styles" @focusout="onFocusOut" @keydown.esc.stop="close">
    <button
      ref="trigger"
      type="button"
      class="ghost-button graph-styles__trigger"
      title="切换图谱样式"
      :aria-expanded="open"
      :aria-label="'图谱样式，当前为' + GRAPH_STYLES[graph.styleMode].label"
      @click="open = !open"
    >
      <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
        <rect x="2" y="2" width="7" height="7" rx="1.5" />
        <circle cx="14.5" cy="5.5" r="3.5" />
        <path d="M2 13h7M2 17h7M14.5 11l4 4-4 4-4-4z" stroke-linejoin="round" />
      </svg>
      {{ GRAPH_STYLES[graph.styleMode].label }}
      <AppIcon class="graph-styles__arrow" name="chevron-right" :size="13" />
    </button>

    <div v-if="open" class="graph-styles__menu" role="group" aria-label="图谱样式">
      <div class="graph-styles__heading">图谱样式</div>
      <button
        v-for="style in GRAPH_STYLE_OPTIONS"
        :key="style"
        type="button"
        class="graph-styles__option"
        :aria-pressed="graph.styleMode === style"
        @click="choose(style)"
      >
        <svg width="60" height="40" viewBox="0 0 60 40" class="graph-styles__sample" aria-hidden="true">
          <g stroke="currentColor" fill="none" stroke-width="1.4">
            <path v-if="style === 'mindmap'" d="M21 20C30 20 26 12 38 12H55M21 20C30 20 26 32 38 32H55" />
            <path v-else d="M14 20C29 20 27 11 43 11M14 20C29 20 27 29 43 29" />
            <g v-if="style === 'bubble'" fill="var(--color-surface)">
              <circle cx="14" cy="20" r="9" fill="currentColor" />
              <circle cx="44" cy="11" r="7" />
              <circle cx="44" cy="29" r="6" />
            </g>
            <g v-else-if="style === 'mindmap'">
              <rect x="4" y="13" width="18" height="14" rx="4" fill="currentColor" />
              <path d="M38 8h13M38 28h11" stroke-width="2" />
            </g>
            <g v-else fill="var(--color-surface)">
              <rect x="3" :y="style === 'card' ? 12 : 15" width="21" :height="style === 'card' ? 16 : 10" rx="2" fill="currentColor" />
              <rect v-for="y in [11, 29]" :key="y" x="36" :y="y - (style === 'card' ? 7 : 4)" width="20" :height="style === 'card' ? 14 : 8" rx="2" />
              <path v-if="style === 'card'" d="M40 9h12M40 13h7M40 27h12M40 31h7" />
            </g>
          </g>
        </svg>
        <span>
          {{ GRAPH_STYLES[style].label }}
          <small>{{ GRAPH_STYLES[style].description }}</small>
        </span>
        <AppIcon v-if="graph.styleMode === style" name="check" :size="16" />
      </button>
    </div>
  </div>
</template>

<style scoped>
.graph-styles {
  position: relative;
}

.graph-styles__trigger {
  padding-inline: 12px;
}

.graph-styles__arrow {
  transform: rotate(90deg);
}

.graph-styles__trigger[aria-expanded='true'] .graph-styles__arrow {
  transform: rotate(-90deg);
}

.graph-styles__menu {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 30;
  width: 264px;
  padding: 6px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
  box-shadow: var(--shadow-pop);
}

.graph-styles__heading {
  padding: 4px 10px 6px;
  color: var(--color-text-muted);
  font-size: 12px;
}

.graph-styles__option {
  display: grid;
  grid-template-columns: 60px 1fr 16px;
  gap: 12px;
  align-items: center;
  width: 100%;
  padding: 9px 10px;
  font-size: 13px;
  text-align: left;
  background: transparent;
  border: 0;
  border-radius: var(--radius-md);
}

.graph-styles__option small {
  display: block;
  color: var(--color-text-muted);
  font-size: 11px;
}

.graph-styles__option:hover {
  background: var(--color-surface-hover);
}

.graph-styles__option[aria-pressed='true'] {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
}

.graph-styles__sample {
  color: var(--color-accent);
}
</style>
