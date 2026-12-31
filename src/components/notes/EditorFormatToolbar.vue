<script setup lang="ts">
import AppIcon from '@/components/common/AppIcon.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import type { FormatCommand } from '@/utils/editorCommands'

defineProps<{ disabled: boolean }>()
const emit = defineEmits<{ format: [command: FormatCommand], find: [], image: [] }>()

const inline = [
  ['bold', '加粗', 'bold', 'B'],
  ['italic', '斜体', 'italic', 'I'],
  ['inlineCode', '行内代码', 'code', 'E'],
  ['link', '链接', 'link', 'L'],
] as const
const blocks = [
  ['bullet', '无序列表'], ['ordered', '有序列表'], ['task', '任务列表'], ['quote', '引用'],
] as const
const formulas = [['formula', '插入行内公式'], ['equation', '插入独立公式']] as const
const more = [
  ['codeBlock', '代码块'], ['table', '表格'], ['indent', '增加缩进'], ['outdent', '减少缩进'],
] as const

function pick(value: string) {
  if (!value) return
  if (value === 'find') emit('find')
  else if (/^[1-6]$/.test(value)) emit('format', { kind: 'heading', level: Number(value) })
  else emit('format', { kind: value } as FormatCommand)
}
</script>

<template>
  <div class="format-wrap">
    <div class="format-bar" role="group" aria-label="Markdown 格式">
      <label class="picker heading" title="设置标题（Ctrl/Cmd + 1…6）">
        <AppIcon name="heading" :size="16" :stroke-width="2.3" />
        <AppIcon name="chevron-right" class="down" :size="11" />
        <FilterSelect model-value="" reset-on-change aria-label="标题" :disabled="disabled" @update:model-value="pick">
          <option value="" disabled hidden>标题</option>
          <option v-for="n in 6" :key="n" :value="n">{{ n }} 级标题</option>
        </FilterSelect>
      </label>
      <span class="divider" aria-hidden="true" />
      <button
        v-for="[kind, label, icon, key] in inline" :key="kind" :class="kind" type="button"
        :disabled="disabled" :aria-label="label" :title="label + '（Ctrl/Cmd + ' + key + '）'"
        :aria-keyshortcuts="'Control+' + key + ' Meta+' + key"
        @mousedown.prevent @click="emit('format', { kind })"
      >
        <AppIcon :name="icon" :size="16" />
      </button>
      <button type="button" class="image" :disabled="disabled" aria-label="插入图片"
        title="插入图片（也可粘贴截图或拖入图片）" @mousedown.prevent @click="emit('image')">
        <AppIcon name="image" :size="16" />
      </button>
      <button v-for="[kind, label] in formulas" :key="kind" :class="kind" type="button"
        :disabled="disabled" :aria-label="label" :title="label + '（LaTeX）'"
        @mousedown.prevent @click="emit('format', { kind })">
        <AppIcon :name="kind" :size="16" />
      </button>
      <span class="divider blocks" aria-hidden="true" />
      <button
        v-for="[kind, label] in blocks" :key="kind" :class="['blocks', kind]" type="button"
        :disabled="disabled" :aria-label="label" :title="label"
        @mousedown.prevent @click="emit('format', { kind })"
      >
        <AppIcon :name="kind" :size="16" />
      </button>
      <label class="picker" title="更多格式">
        <AppIcon name="more" :size="17" />
        <FilterSelect model-value="" reset-on-change aria-label="更多格式" :disabled="disabled" @update:model-value="pick">
          <option value="" disabled hidden>更多格式</option>
          <option v-for="[kind, label] in more" :key="kind" :value="kind">{{ label }}</option>
          <option value="find">查找替换（Ctrl/Cmd + F）</option>
          <optgroup label="常用格式">
            <option v-for="[kind, label] in [...inline, ...blocks]" :key="kind" :value="kind">{{ label }}</option>
          </optgroup>
        </FilterSelect>
      </label>
      <span class="divider" aria-hidden="true" />
      <button type="button" class="find" aria-label="查找替换" title="查找替换（Ctrl/Cmd + F）"
        :disabled="disabled" @mousedown.prevent @click="emit('find')">
        <AppIcon name="search" :size="15" />
      </button>
      <slot />
    </div>
  </div>
</template>

<style scoped>
.format-wrap {
  container-type: inline-size;
  border-bottom: 1px solid var(--color-border);
  margin-bottom: 6px;
}
.format-bar {
  display: flex;
  align-items: center;
  gap: 2px;
  padding: 3px 22px 6px;
  max-width: 880px;
  margin: auto;
  flex-wrap: wrap;
}
.divider {
  height: 15px;
  width: 1px;
  margin: 0 5px;
  background: var(--color-border);
}
button, .picker, :slotted(.selection-trigger) {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  min-width: 29px;
  height: 28px;
  padding: 0 5px;
  border-radius: 5px;
  color: var(--color-text-secondary);
  background: transparent;
  border: 0;
  font-size: 12px;
  cursor: pointer;
  transition: background-color var(--transition-fast), color var(--transition-fast);
}
.picker { position: relative; }
.down { transform: rotate(90deg); }
/* 保留图标入口，弹层和键盘交互由公共选择框提供。 */
.picker .filter-select {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  opacity: 0;
}
button:hover:not(:disabled), .picker:hover:not(:has(select:disabled)), .picker:has(:focus-visible), :slotted(.selection-trigger:hover:not(:disabled)) {
  background: var(--color-accent-soft);
  color: var(--color-accent-strong);
}
button:focus-visible, .picker:has(:focus-visible), :slotted(.selection-trigger:focus-visible) {
  outline: 2px solid var(--color-accent);
  outline-offset: -1px;
}
button:disabled, .picker:has(select:disabled), :slotted(.selection-trigger:disabled) {
  opacity: .45;
  cursor: not-allowed;
}
@container (max-width: 560px) {
  .format-bar { padding-inline: 10px; gap: 0; }
  .divider { margin: 0 3px; }
}
@container (max-width: 585px) { .find, .task { display: none; } }
@container (max-width: 505px) { .blocks { display: none; } }
@container (max-width: 415px) { .link, .inlineCode { display: none; } }
@container (max-width: 345px) { .italic, .divider { display: none; } }
</style>
