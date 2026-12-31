<script setup lang="ts">
import FilterSelect from '@/components/common/FilterSelect.vue'
import { useGraphStore } from '@/stores/graph'
import { GRAPH_STYLES, GRAPH_STYLE_OPTIONS } from '@/utils/graphStyle'

const graph = useGraphStore()

function choose(value: string) {
  const style = GRAPH_STYLE_OPTIONS.find(option => option === value)
  if (style) graph.setStyleMode(style)
}
</script>

<template>
  <FilterSelect
    class="graph-styles"
    title="切换图谱样式"
    :aria-label="'图谱样式，当前为' + GRAPH_STYLES[graph.styleMode].label"
    :model-value="graph.styleMode"
    @update:model-value="choose"
  >
    <template #trigger>
      <span class="graph-styles__trigger">
        <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
          <rect x="2" y="2" width="7" height="7" rx="1.5" />
          <circle cx="14.5" cy="5.5" r="3.5" />
          <path d="M2 13h7M2 17h7M14.5 11l4 4-4 4-4-4z" stroke-linejoin="round" />
        </svg>
        {{ GRAPH_STYLES[graph.styleMode].label }}
      </span>
    </template>
    <optgroup label="图谱样式">
      <!-- 与 FilterSelect 的触发器一样，以动态原生标签承载可定制选项。 -->
      <component
        is="option"
        v-for="style in GRAPH_STYLE_OPTIONS"
        :key="style"
        :value="style"
        class="graph-styles__option"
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
      </component>
    </optgroup>
  </FilterSelect>
</template>

<style scoped>
.graph-styles {
  height: 36px;
  padding-inline: 12px;
}
.graph-styles__trigger {
  display: inline-flex;
  gap: 6px;
  align-items: center;
  vertical-align: middle;
}
.graph-styles::picker(select) {
  min-width: min(264px, 100vw - 16px);
  position-area: block-end span-inline-start;
  position-try-fallbacks: flip-block;
  margin-inline-end: 0;
}
.graph-styles__option {
  display: grid;
  grid-template-columns: 60px 1fr;
  gap: 12px;
  align-items: center;
  padding-block: 9px;
}
.graph-styles__option small {
  display: block;
  color: var(--color-text-muted);
  font-size: 11px;
  font-weight: 400;
}
.graph-styles__sample { color: var(--color-accent); }
</style>
