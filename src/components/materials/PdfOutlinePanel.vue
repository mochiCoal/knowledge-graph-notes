<script setup lang="ts">
import { computed, ref, watch, nextTick } from 'vue'
import { visibleTree, labels, partial, rangeText } from '@/utils/pdfOutline'
import type { OutlineController } from './usePdfOutline'

const props = defineProps<{ o: OutlineController; loading: boolean; embedded: boolean }>()
const search = ref(''),
  folded = ref(new Set<number>()),
  list = ref<HTMLElement>()
const rows = computed(() => (props.o.ai && !props.o.saved?.current ? [] : props.o.active))
const tree = computed(() => visibleTree(rows.value, folded.value, search.value, props.o.current))
const branches = computed(() => rows.value.map((e, i) => e.depth < (rows.value[i + 1]?.depth ?? 0)))
const version = computed(() => props.o.saved?.current)
const hasBranches = computed(() => branches.value.includes(true))
const restore = ref(false)
let lastManual = 0
function toggle(i: number) {
  if (folded.value.has(i)) folded.value.delete(i)
  else folded.value.add(i)
}
function manual() {
  lastManual = Date.now()
}
watch(
  () => [props.o.ai, props.o.saved?.revision],
  () => {
    search.value = ''
    folded.value.clear()
    restore.value = false
  },
)
watch(
  () => tree.value.current,
  async () => {
    if (search.value || Date.now() - lastManual < 3500) return
    await nextTick()
    list.value?.querySelector?.('[aria-current="page"]')?.scrollIntoView({ block: 'nearest' })
  },
)
</script>

<template>
  <section class="outline-panel" @wheel.passive="manual" @pointerdown="manual" @keydown="manual">
    <div class="switch">
      <button :aria-pressed="!o.ai" @click="o.select(false)">原始目录</button>
      <button :aria-pressed="o.ai" @click="o.select(true)">AI 目录</button>
    </div>
    <small v-if="o.readError || o.saved?.warning" role="alert">{{
      o.readError || o.saved?.warning
    }}</small>
    <small v-if="o.notice" role="status">{{ o.notice }}</small>
    <small v-if="!o.ai && loading">正在解析内嵌目录…</small>
    <small v-else-if="!o.ai && !embedded">未找到内嵌目录 · 按 PDF 页码浏览</small>
    <p v-if="o.ai && !version">
      从原文章节还原目录，核对页码和层级后保存在本机。确认前只在本地分析。
    </p>
    <template v-if="o.ai && version">
      <small
        >已保存 · {{ labels[version.levels] }} · {{ version.entries.length }} 项 · 按页跳转</small
      >
      <details v-if="o.doc && partial(version, o.doc.total)">
        <summary>部分目录 · 已访问 {{ version.coverage.visited }} / {{ o.doc.total }} 页</summary>
        缺字 {{ rangeText(version.coverage.missing) }}，OCR 补足
        {{ rangeText(version.coverage.ocr) }}
        <span v-if="version.coverage.visited < o.doc.total"
          >，未访问 {{ version.coverage.visited + 1 }}–{{ o.doc.total }}</span
        >
      </details>
    </template>
    <button v-if="o.busy || o.progress || o.draft" class="action" @click="o.drawer = true">
      {{ o.draft ? '继续编辑草稿' : o.busy || '查看生成计划' }}
      <span v-if="o.progress?.batches"
        >{{ o.progress.done }} / {{ o.progress.batches.length }}</span
      >
    </button>
    <div v-else-if="o.saved" class="actions">
      <button v-if="o.ai && version" @click="o.edit">编辑</button>
      <button class="action" @click="o.open">{{ version ? '重新生成' : '生成 AI 目录' }}</button>
      <button v-if="o.ai && o.saved.can_restore" @click="restore = true">恢复上一版</button>
    </div>
    <div v-if="restore" class="actions">
      <small>确认交换当前版与上一版？</small>
      <button :disabled="o.saving" @click="o.save(true)">确认恢复</button
      ><button @click="restore = false">取消</button>
      <small role="alert">{{ o.problem }}</small>
    </div>
    <template v-if="rows.length">
      <div class="actions">
        <input
          v-model="search"
          type="search"
          placeholder="搜索章节…"
          aria-label="搜索章节"
          @keydown.esc.prevent.stop="search = ''"
        />
        <button v-if="search" @click="search = ''">清空</button>
        <button
          v-else-if="hasBranches"
          @click="
            folded = folded.size ? new Set() : new Set(branches.flatMap((b, i) => (b ? [i] : [])))
          "
        >
          {{ folded.size ? '全部展开' : '全部折叠' }}
        </button>
      </div>
      <small v-if="!tree.indices.length">未找到章节</small>
      <div ref="list" class="tree">
        <div
          v-for="i of tree.indices"
          :key="i"
          class="row"
          :style="{ paddingLeft: Math.min(rows[i].depth, 5) * 11 + 'px' }"
        >
          <button
            v-if="branches[i] && !search"
            class="fold"
            :aria-expanded="!folded.has(i)"
            :aria-label="(folded.has(i) ? '展开' : '折叠') + rows[i].title"
            @click="toggle(i)"
          >
            {{ folded.has(i) ? '▸' : '▾' }}
          </button>
          <span v-else-if="hasBranches" class="marker" aria-hidden="true"></span>
          <button
            class="jump"
            :title="rows[i].title"
            :aria-current="i === tree.current ? 'page' : undefined"
            @click="o.jump(i)"
          >
            <span>{{ rows[i].title }}</span><small>{{ rows[i].page }}</small>
          </button>
        </div>
      </div>
    </template>
  </section>
</template>
<style scoped>
.outline-panel {
  display: grid;
  gap: 8px;
  min-width: 0;
  font-size: 12px;
  overflow-wrap: anywhere;
}
.switch,
.actions,
.row,
.jump {
  display: flex;
  gap: 4px;
  align-items: center;
  min-width: 0;
}
.switch {
  padding: 3px;
  border-radius: 8px;
  background: var(--color-surface-soft);
}
.switch button {
  flex: 1;
  border: 0;
  background: transparent;
}
.switch button[aria-pressed='true'],
.action,
.jump[aria-current] {
  background: var(--color-accent-soft);
  color: var(--color-accent-strong);
  font-weight: 600;
}
.actions {
  flex-wrap: wrap;
}
button,
input {
  font: inherit;
  padding: 6px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  background: var(--color-surface);
  color: inherit;
}
input {
  width: 60px;
  min-width: 0;
  flex: 1;
}
button,
summary {
  cursor: pointer;
}
.fold,
.marker {
  flex: 0 0 16px;
  padding: 4px 0;
}
.jump,
.fold {
  border: none;
  background: transparent;
}
.jump {
  justify-content: space-between;
  flex: 1;
  text-align: left;
  line-height: 1.55;
  font-size: 13px;
}
.jump span {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.jump small {
  font-variant-numeric: tabular-nums;
}
p,
small,
details {
  line-height: 1.65;
  font-size: 12px;
  color: var(--color-text-secondary);
  margin: 0;
}
button:hover {
  background: var(--color-surface-hover);
}
</style>
