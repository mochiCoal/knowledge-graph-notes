<script setup lang="ts">
import { onMounted, ref } from 'vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { menuPosition, type Anchor, type SelectionCardAction } from '@/utils/editorSelection'
import type { FormatCommand } from '@/utils/editorCommands'

const props = defineProps<{ anchor?: Anchor, cards: boolean, multiline: boolean, keyboard: boolean }>()
const emit = defineEmits<{ format: [command: FormatCommand], card: [action: SelectionCardAction], close: [] }>()
const root = ref<HTMLElement>()
const position = ref({left: 6, top: 6})
const compact = ref(false)
const formats = [['bold','加粗'],['italic','斜体'],['inlineCode','代码'],['link','链接']] as const
const cardActions = [['basic','问答卡'],['cloze','挖空卡'],['ai','AI 制卡']] as const

onMounted(() => {
  const el = root.value
  const pane = el?.parentElement
  if (!el || !pane) return
  const box = pane.getBoundingClientRect()
  compact.value = box.width < el.scrollWidth + 16
  const point = props.anchor && {x: props.anchor.x - box.left, y: props.anchor.y - box.top}
  position.value = menuPosition(box.width, box.height, el.offsetWidth, el.offsetHeight, point)
  if (props.keyboard) el.querySelector('button')?.focus({ preventScroll:true })
})
function choose(kind: string) {
  if (kind === 'basic' || kind === 'cloze' || kind === 'ai') emit('card', kind)
  else if (kind) emit('format', { kind } as FormatCommand)
}
</script>

<template>
  <div ref="root" class="selection-menu" role="group" aria-label="正文选区操作"
    :style="{ left:position.left + 'px', top:position.top + 'px' }" @keydown.esc.stop.prevent="emit('close')">
    <template v-for="[kind,label] in formats" :key="kind">
      <button v-if="!compact || kind === 'bold'" type="button" :disabled="kind === 'inlineCode' && multiline"
        :title="kind === 'inlineCode' && multiline ? '行内代码不能跨行' : label"
        @mousedown.prevent @click="emit('format', {kind})">{{ label }}</button>
    </template>
    <template v-if="cards && !compact">
      <button v-for="[action,label] in cardActions" :key="action" type="button" class="card"
        @mousedown.prevent @click="emit('card',action)">{{ label }}</button>
    </template>
    <FilterSelect v-if="compact" model-value="" reset-on-change aria-label="更多选区操作" @update:model-value="choose">
      <option value="" disabled hidden>更多</option>
      <option v-for="[kind,label] in formats.slice(1)" :key="kind" :value="kind"
        :disabled="kind === 'inlineCode' && multiline">{{ label }}</option>
      <template v-if="cards">
        <option v-for="[action,label] in cardActions" :key="action" :value="action">{{ label }}</option>
      </template>
    </FilterSelect>
  </div>
</template>

<style scoped>
.selection-menu { display: flex; position: absolute; z-index: 5; gap: 2px; padding: 4px; border: 1px solid var(--color-border); background: var(--color-editor); border-radius: 10px; box-shadow: 0 4px 18px #0002; width: max-content; max-width: calc(100% - 10px); overflow: auto; }
button { font-size: 12px; white-space: nowrap; color: var(--color-text); padding: 6px; border-radius: 5px; background: var(--color-editor); border: 0; cursor: pointer; }
.filter-select { font-size: 12px; height: 28px; padding-inline: 6px; }
.card { color: var(--color-accent-strong); }
button:hover { background: var(--color-accent-soft); }
button:disabled { opacity: .45; cursor: default; }
:focus-visible { outline: 2px solid var(--color-accent); }
</style>
