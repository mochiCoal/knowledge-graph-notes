<script setup lang="ts">
import { computed, ref } from 'vue'
import { renderMarkdown } from '@/utils/markdown'
import type { EditorMode } from '@/types'

const props = withDefaults(
  defineProps<{
    modelValue: string
    mode: EditorMode
    disabled?: boolean
    placeholder?: string
    previewPlaceholder?: string
    ariaLabel?: string
  }>(),
  {
    disabled: false,
    placeholder: '开始记录…\n\n支持 Markdown 标题、列表、引用、代码块与表格。',
    previewPlaceholder: '预览会显示在这里',
    ariaLabel: 'Markdown 编辑区',
  },
)
const emit = defineEmits<{
  'update:modelValue': [value: string]
  keydown: [event: KeyboardEvent]
  scroll: [event: Event]
  linkClick: [href: string]
}>()
const textareaEl = ref<HTMLTextAreaElement | null>(null)
const previewEl = ref<HTMLElement | null>(null)
const rendered = computed(() => renderMarkdown(props.modelValue))
function onInput(event: Event) {
  emit('update:modelValue', (event.target as HTMLTextAreaElement).value)
}
function onPreviewClick(event: MouseEvent) {
  const target = event.target as Element | null
  const anchor =
    target && typeof target.closest === 'function' ? target.closest('a') : null
  const href = anchor?.getAttribute('href') || ''
  if (!href.startsWith('material://')) return
  event.preventDefault()
  emit('linkClick', href)
}
defineExpose({
  get textarea() {
    return textareaEl.value
  },
  get preview() {
    return previewEl.value
  },
})
</script>

<template>
  <div class="note-panes" :class="`note-panes--${mode}`">
    <div v-show="mode !== 'preview'" class="note-pane note-pane--editor">
      <div class="note-pane__inner">
        <textarea
          ref="textareaEl"
          class="note-textarea"
          :disabled="disabled"
          :value="modelValue"
          :aria-label="ariaLabel"
          :placeholder="placeholder"
          spellcheck="false"
          @input="onInput"
          @keydown="emit('keydown', $event)"
          @scroll="emit('scroll', $event)"
        />
      </div>
    </div>
    <div v-show="mode !== 'edit'" class="note-pane note-pane--preview">
      <div ref="previewEl" class="note-pane__inner">
        <article
          v-if="mode !== 'edit' && modelValue.trim()"
          class="markdown-body preview-body"
          v-html="rendered"
          @click="onPreviewClick"
        />
        <p v-else class="preview-placeholder">{{ previewPlaceholder }}</p>
      </div>
    </div>
  </div>
</template>

<style scoped>
.note-panes {
  display: flex;
  flex: 1;
  min-height: 0;
}
.note-pane {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
}
.note-panes--split .note-pane--preview {
  border-left: 1px solid var(--color-border);
}
.note-pane__inner {
  flex: 1;
  min-height: 0;
}
.note-pane--editor .note-pane__inner {
  display: flex;
  justify-content: center;
}
.note-textarea {
  flex: 1;
  width: 100%;
  max-width: 880px;
  height: 100%;
  padding: 4px 28px 96px;
  overflow-y: auto;
  color: var(--color-text);
  font-family: var(--font-mono);
  font-size: var(--font-reading);
  line-height: var(--leading-reading);
  tab-size: 2;
  background: transparent;
  border: none;
  outline: none;
  resize: none;
}
.note-textarea::placeholder {
  color: var(--color-text-muted);
}
.note-pane--preview .note-pane__inner {
  padding: 18px 30px 72px;
  overflow-y: auto;
}
.preview-body {
  font-size: var(--font-reading);
  line-height: var(--leading-reading);
  max-width: 780px;
  margin: 0 auto;
}
.preview-placeholder {
  padding: 32px 0;
  color: var(--color-text-muted);
  font-size: 12.5px;
  text-align: center;
}
@container (max-width: 620px) {
  .note-panes--split {
    flex-direction: column;
  }
  .note-panes--split .note-pane--preview {
    border-top: 1px solid var(--color-border);
    border-left: none;
  }
  .note-textarea {
    padding: 6px 20px 48px;
  }
  .note-pane--preview .note-pane__inner {
    padding: 16px 20px 40px;
  }
}
</style>
