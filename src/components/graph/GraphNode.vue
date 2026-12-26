<script setup lang="ts">
import { computed } from 'vue'
import { Handle, Position, type NodeProps } from '@vue-flow/core'
import { useGraphStore } from '@/stores/graph'
import AppIcon from '@/components/common/AppIcon.vue'
import type { GraphNodeData } from '@/types'
import { buildMasterySummaryTitle, getMasteryStatusMeta } from '@/utils/mastery'
import { GRAPH_STYLES } from '@/utils/graphStyle'

const graph = useGraphStore()
const props = defineProps<NodeProps<GraphNodeData>>()
const size = computed(() => GRAPH_STYLES[graph.styleMode])

const depthLabel = computed(() =>
  props.data.point.depth === 0 ? '顶层' : `L${props.data.point.depth}`,
)

const masteryMeta = computed(() =>
  props.data.mastery ? getMasteryStatusMeta(props.data.mastery.status) : null,
)

const accessibleLabel = computed(() =>
  props.data.mastery
    ? buildMasterySummaryTitle(props.data.point.title, props.data.mastery)
    : props.data.pathLabel || props.data.point.title,
)
</script>

<template>
  <div
    class="graph-node"
    :data-style="graph.styleMode"
    :style="{ width: size.width + 'px', height: size.height + 'px' }"
    :class="{
      'graph-node--root': data.point.depth === 0,
      'graph-node--related': data.relationCount > 0,
      'graph-node--selected': graph.selectedPointId === data.point.id,
      'graph-node--dimmed': graph.focusIds && !graph.focusIds.has(data.point.id),
    }"
    :aria-label="accessibleLabel"
    :title="data.pathLabel || data.point.title"
  >
    <!-- 连接点仅用于 Vue Flow 内部识别边的端点，实际几何由边路由的浮动锚点计算 -->
    <Handle type="target" :position="Position.Left" class="graph-node__handle" />
    <Handle type="source" :position="Position.Right" class="graph-node__handle" />

    <header v-if="graph.styleMode === 'card' || masteryMeta" class="graph-node__head">
      <span v-if="graph.styleMode === 'card'" class="graph-node__level">{{ depthLabel }}</span>
      <span class="graph-node__head-right">
        <span
          v-if="masteryMeta && data.mastery"
          class="graph-node__mastery"
          :class="`graph-node__mastery--${masteryMeta.tone}`"
          :title="accessibleLabel"
          :aria-label="accessibleLabel"
        >
          <AppIcon :name="masteryMeta.icon" :size="9" />
          <span class="graph-node__mastery-text">{{ masteryMeta.shortLabel }}</span>
        </span>
        <span v-if="graph.styleMode === 'card' && data.relationCount > 0" class="graph-node__relations">
          <AppIcon name="link" :size="10" />
          {{ data.relationCount }}
        </span>
      </span>
    </header>

    <div class="graph-node__title">
      <span class="graph-node__title-text">{{ data.point.title }}</span>
      <span v-if="data.scope" class="graph-node__scope">{{ data.scope }}</span>
    </div>

    <footer v-if="graph.styleMode === 'card'" class="graph-node__meta">
      <span class="graph-node__meta-item">
        <AppIcon name="tree" :size="10" />
        {{ data.point.child_count }} 子项
      </span>
      <span class="graph-node__meta-item">
        <AppIcon name="notes" :size="10" />
        {{ data.point.note_count }} 笔记
      </span>
    </footer>
  </div>
</template>

<style scoped>
.graph-node {
  box-sizing: border-box;
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 4px;
  margin: auto;
  pointer-events: auto;
  padding: 9px 12px 10px;
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 10px;
  box-shadow: var(--shadow-sm);
  transition:
    border-color var(--transition-fast),
    box-shadow var(--transition-fast),
    opacity var(--transition-fast),
    filter var(--transition-fast);
}

/* 左侧身份色条：顶层用主题色，有语义关联的节点用成功色 */
.graph-node::before {
  content: '';
  position: absolute;
  top: 10px;
  bottom: 10px;
  left: 0;
  width: 3px;
  background: var(--color-border-strong);
  border-radius: 0 3px 3px 0;
  opacity: 0.75;
}

.graph-node--root::before {
  background: var(--color-accent);
  opacity: 1;
}

.graph-node--related:not(.graph-node--root)::before {
  background: var(--color-success);
  opacity: 1;
}

.graph-node:hover {
  border-color: var(--color-accent);
  box-shadow: var(--shadow-md);
}

.graph-node--dimmed {
  opacity: 0.32;
  filter: saturate(0.4);
}

.graph-node--dimmed:hover {
  opacity: 1;
  filter: none;
}

.graph-node--selected {
  border-color: var(--color-accent);
  box-shadow:
    0 0 0 3px var(--color-accent-soft),
    var(--shadow-md);
}

.graph-node--selected::before {
  background: var(--color-accent);
  opacity: 1;
}

.graph-node__head {
  display: flex;
  gap: 6px;
  align-items: center;
  justify-content: space-between;
  min-height: 16px;
}

.graph-node__level {
  color: var(--color-text-muted);
  font-size: 9px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
}

.graph-node--root .graph-node__level {
  color: var(--color-accent-strong);
}

.graph-node__relations {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 2px;
  align-items: center;
  padding: 0 5px;
  color: var(--color-accent-strong);
  font-size: 9.5px;
  font-weight: 600;
  line-height: 15px;
  background: var(--color-accent-soft);
  border-radius: 999px;
}

.graph-node__head-right {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 3px;
  align-items: center;
  min-width: 0;
}

.graph-node__mastery {
  display: inline-flex;
  flex: 0 1 auto;
  gap: 2px;
  align-items: center;
  min-width: 0;
  max-width: 64px;
  padding: 0 4px;
  overflow: hidden;
  font-size: 8.5px;
  font-weight: 600;
  line-height: 15px;
  white-space: nowrap;
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.graph-node__mastery-text {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.graph-node__mastery--muted {
  color: var(--color-mastery-neutral);
  background: var(--color-mastery-neutral-soft);
}

.graph-node__mastery--accent {
  color: var(--color-mastery-insufficient);
  background: var(--color-mastery-insufficient-soft);
  border-color: var(--color-mastery-insufficient-border);
}

.graph-node__mastery--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border-color: color-mix(in srgb, var(--color-warning) 42%, transparent);
}

.graph-node__mastery--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: color-mix(in srgb, var(--color-danger) 42%, transparent);
}

.graph-node__mastery--success {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: color-mix(in srgb, var(--color-success) 42%, transparent);
}

.graph-node__title {
  display: flex;
  gap: 4px;
  align-items: baseline;
  min-width: 0;
  overflow: hidden;
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.35;
  white-space: nowrap;
}

.graph-node__title-text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

.graph-node__scope {
  flex: 0 1 auto;
  min-width: 0;
  max-width: 48%;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 9px;
  font-weight: 500;
  text-overflow: ellipsis;
}

.graph-node__meta {
  display: flex;
  gap: 10px;
  color: var(--color-text-muted);
  font-size: 9px;
  line-height: 1.3;
}

.graph-node__meta-item {
  display: inline-flex;
  gap: 3px;
  align-items: center;
  opacity: 0.85;
}

.graph-node__handle {
  width: 5px;
  height: 5px;
  background: var(--color-accent);
  border: 1px solid var(--color-surface);
  opacity: 0;
  pointer-events: none;
}

.graph-node:not([data-style='card']) {
  gap: 1px;
  padding: 4px 10px;
  border-radius: var(--radius-sm);
}

.graph-node:not([data-style='card']) .graph-node__title {
  font-size: 14px;
  font-weight: 500;
}

.graph-node:not([data-style='card']) .graph-node__head {
  order: 1;
  justify-content: center;
}

.graph-node:not([data-style='card']) .graph-node__mastery {
  font-size: 10px;
}

.graph-node[data-style='compact'] {
  padding-left: 23px;
  border-color: var(--color-border-strong);
}

.graph-node[data-style='compact']::before {
  top: calc(50% - 3px);
  left: 9px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--color-accent);
}

.graph-node[data-style='compact'] .graph-node__head {
  justify-content: flex-start;
}

.graph-node[data-style='compact'].graph-node--root {
  background: var(--shell-selected);
  border-color: var(--color-accent-border);
}

.graph-node[data-style='mindmap']::before,
.graph-node[data-style='bubble']::before {
  display: none;
}

.graph-node:is([data-style='mindmap'], [data-style='bubble']) {
  text-align: center;
}

.graph-node[data-style='mindmap']:not(.graph-node--root) {
  background: var(--color-bg);
  border: 0;
  border-bottom: 2px solid var(--color-accent);
  border-radius: 0;
  box-shadow: none;
}

.graph-node[data-style='bubble'] {
  padding: 8px;
  background: var(--color-surface);
  border: 1.5px solid var(--color-accent-border);
  border-radius: 50%;
}

.graph-node[data-style='bubble'] .graph-node__title {
  display: block;
  font-size: 12px;
  white-space: normal;
  overflow-wrap: anywhere;
}

.graph-node[data-style='bubble'] .graph-node__title-text {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}

.graph-node[data-style='bubble'] .graph-node__scope {
  display: block;
  max-width: 100%;
  white-space: nowrap;
}

.graph-node[data-style='bubble']:has(.graph-node__scope) .graph-node__title-text {
  -webkit-line-clamp: 1;
}

.graph-node:is([data-style='mindmap'], [data-style='bubble']).graph-node--root {
  background: var(--color-accent);
  border-color: var(--color-accent);
}

.graph-node:is([data-style='mindmap'], [data-style='bubble']).graph-node--root :is(.graph-node__title, .graph-node__scope) {
  color: var(--color-accent-contrast);
}

.graph-node:is([data-style='mindmap'], [data-style='bubble']).graph-node--root .graph-node__mastery {
  background: var(--color-surface);
}

.graph-node:not([data-style='card']):is(:hover, .graph-node--selected) {
  border-color: var(--color-accent);
  outline: 2px solid var(--color-accent);
  outline-offset: 3px;
}

.graph-node[data-style='mindmap']:not(.graph-node--root):is(:hover, .graph-node--selected) {
  background: var(--shell-selected);
  outline: none;
}
</style>
