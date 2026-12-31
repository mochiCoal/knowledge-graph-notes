<script setup lang="ts">
import { computed, ref } from 'vue'

const props = withDefaults(
  defineProps<{
    query: string
    replacement: string
    caseSensitive: boolean
    matchCount: number
    activeIndex: number
    notice?: string
  }>(),
  {
    notice: '',
  },
)

const emit = defineEmits<{
  'update:query': [value: string]
  'update:replacement': [value: string]
  'update:caseSensitive': [value: boolean]
  previous: []
  next: []
  'replace-current': []
  'replace-all': []
  close: []
}>()

const queryInputEl = ref<HTMLInputElement | null>(null)

const canNavigate = computed(() => Boolean(props.query) && props.matchCount > 0)
const canReplaceCurrent = computed(() => canNavigate.value)
const canReplaceAll = computed(() => Boolean(props.query) && props.matchCount > 0)

const countText = computed(() => {
  if (!props.query) return '共 0 项'
  if (props.matchCount === 0) return '无匹配结果'
  if (props.activeIndex < 0) return `共 ${props.matchCount} 项`
  return `第 ${props.activeIndex + 1} 项，共 ${props.matchCount} 项`
})

function isComposingKey(event: KeyboardEvent): boolean {
  return (
    Boolean(event.isComposing) ||
    (event as KeyboardEvent & { keyCode?: number }).keyCode === 229
  )
}

function focusInput(): void {
  const input = queryInputEl.value
  if (!input || typeof input.focus !== 'function') return
  input.focus()
}

function onQueryInput(event: Event): void {
  emit('update:query', (event.target as HTMLInputElement).value)
}

function onReplacementInput(event: Event): void {
  emit('update:replacement', (event.target as HTMLInputElement).value)
}

function onCaseChange(event: Event): void {
  emit('update:caseSensitive', Boolean((event.target as HTMLInputElement).checked))
}

function onQueryKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Enter' || isComposingKey(event)) return
  event.preventDefault()
  if (event.shiftKey) {
    emit('previous')
  } else {
    emit('next')
  }
}

function onReplacementKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Enter' || isComposingKey(event)) return
  event.preventDefault()
  if (event.shiftKey) {
    emit('previous')
    return
  }
  if (canReplaceCurrent.value) emit('replace-current')
}

// 查找条内 Esc 一律阻止冒泡，避免触发 NotesView 根节点关闭抽屉
function onBarKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape') return
  event.stopPropagation()
  if (isComposingKey(event)) return
  event.preventDefault()
  emit('close')
}

defineExpose({
  focusInput,
  get input() {
    return queryInputEl.value
  },
})
</script>

<template>
  <div
    class="editor-find-bar"
    role="search"
    aria-label="查找替换"
    @keydown="onBarKeydown"
  >
    <div class="find-bar-row">
      <input
        ref="queryInputEl"
        class="find-query-input"
        type="text"
        :value="query"
        placeholder="查找"
        aria-label="查找内容"
        spellcheck="false"
        @input="onQueryInput"
        @keydown="onQueryKeydown"
      />
      <button
        type="button"
        class="find-btn"
        aria-label="上一个匹配"
        :disabled="!canNavigate"
        @click="emit('previous')"
      >
        上一个
      </button>
      <button
        type="button"
        class="find-btn"
        aria-label="下一个匹配"
        :disabled="!canNavigate"
        @click="emit('next')"
      >
        下一个
      </button>
      <span class="find-count" aria-live="polite">{{ countText }}</span>
      <label class="find-case-label">
        <input
          type="checkbox"
          :checked="caseSensitive"
          aria-label="区分大小写"
          @change="onCaseChange"
        />
        <span>区分大小写</span>
      </label>
    </div>
    <div class="find-bar-row">
      <input
        class="find-replacement-input"
        type="text"
        :value="replacement"
        placeholder="替换为"
        aria-label="替换内容"
        spellcheck="false"
        @input="onReplacementInput"
        @keydown="onReplacementKeydown"
      />
      <button
        type="button"
        class="find-btn"
        aria-label="替换当前"
        :disabled="!canReplaceCurrent"
        @click="emit('replace-current')"
      >
        替换
      </button>
      <button
        type="button"
        class="find-btn"
        aria-label="全部替换"
        :disabled="!canReplaceAll"
        @click="emit('replace-all')"
      >
        全部替换
      </button>
      <span v-if="notice" class="find-notice" role="status">{{ notice }}</span>
      <button
        type="button"
        class="find-btn find-close-btn"
        aria-label="关闭查找替换"
        @click="emit('close')"
      >
        关闭
      </button>
    </div>
  </div>
</template>

<style scoped>
.editor-find-bar {
  display: flex;
  flex-shrink: 0;
  flex-direction: column;
  gap: 6px;
  padding: 8px 16px;
  background: var(--color-surface-soft);
  border-bottom: 1px solid var(--color-border);
  font-size: 12px;
  color: var(--color-text);
}
.find-bar-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.find-query-input,
.find-replacement-input {
  min-width: 120px;
  width: 200px;
  max-width: 100%;
  height: 26px;
  padding: 2px 8px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  background: var(--color-surface);
  color: var(--color-text);
  font-size: 12px;
  outline: none;
}
.find-query-input:focus,
.find-replacement-input:focus {
  border-color: var(--color-accent);
}
.find-btn {
  padding: 3px 8px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  background: var(--color-surface);
  color: var(--color-text);
  font-size: 12px;
  cursor: pointer;
  white-space: nowrap;
}
.find-btn:hover:not(:disabled) {
  border-color: var(--color-accent);
  color: var(--color-accent);
}
.find-btn:disabled {
  cursor: not-allowed;
  opacity: 0.5;
}
.find-count {
  min-width: 96px;
  color: var(--color-text-muted);
  white-space: nowrap;
}
.find-case-label {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  cursor: pointer;
  white-space: nowrap;
}
.find-notice {
  color: var(--color-accent);
  white-space: nowrap;
}
</style>
