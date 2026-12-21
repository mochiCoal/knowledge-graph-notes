<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import type { ChatMode } from '@/types/assistant'
import {
  AGENT_QUICK_PROMPTS,
  countAssistantCharacters,
  MAX_ASSISTANT_MESSAGE_CHARS,
} from '@/utils/assistant'

const props = defineProps<{
  modelValue: string
  mode: ChatMode
  busy: boolean
  stopping?: boolean
  sending?: boolean
  disabled?: boolean
  disabledReason?: string
}>()

const emit = defineEmits<{
  'update:modelValue': [value: string]
  send: []
  stop: []
}>()

const textareaRef = ref<HTMLTextAreaElement | null>(null)
const isComposing = ref(false)
const MAX_TEXTAREA_HEIGHT = 180

const charCount = computed(() => countAssistantCharacters(props.modelValue))
const overLimit = computed(() => charCount.value > MAX_ASSISTANT_MESSAGE_CHARS)
const isEmpty = computed(() => !props.modelValue.trim())
const canSend = computed(
  () => !isEmpty.value && !overLimit.value && !props.disabled && !props.busy && !props.sending,
)

const placeholder = computed(() => {
  return props.mode === 'agent'
    ? '描述你想如何整理当前笔记或知识点…'
    : '输入问题…'
})

const sendTitle = computed(() => {
  if (props.sending) return '正在发送…'
  if (props.disabled && props.disabledReason) return props.disabledReason
  if (overLimit.value) return `消息不能超过 ${MAX_ASSISTANT_MESSAGE_CHARS} 字`
  if (isEmpty.value) return '请输入问题或整理要求'
  if (props.busy) return '当前会话正在生成回答'
  return '发送（Enter）'
})

function resizeTextarea() {
  const element = textareaRef.value
  if (!element) return
  element.style.height = 'auto'
  const nextHeight = Math.min(element.scrollHeight, MAX_TEXTAREA_HEIGHT)
  element.style.height = `${nextHeight}px`
  element.style.overflowY = element.scrollHeight > MAX_TEXTAREA_HEIGHT ? 'auto' : 'hidden'
}

watch(
  () => props.modelValue,
  () => {
    void nextTick(resizeTextarea)
  },
)

// 输入内容不变时，切换面板和缩放窗口也会改变换行数。
let observer: ResizeObserver | undefined
onMounted(() => {
  resizeTextarea()
  if (!textareaRef.value || typeof ResizeObserver === 'undefined') return
  let lastWidth = textareaRef.value.offsetWidth
  observer = new ResizeObserver(() => {
    const width = textareaRef.value?.offsetWidth
    if (!width || width === lastWidth) return
    lastWidth = width
    resizeTextarea()
  })
  observer.observe(textareaRef.value)
})
onBeforeUnmount(() => observer?.disconnect())

function onInput(event: Event) {
  emit('update:modelValue', (event.target as HTMLTextAreaElement).value)
}

function onCompositionStart() {
  isComposing.value = true
}

function onCompositionEnd() {
  isComposing.value = false
}

function onKeydown(event: KeyboardEvent) {
  if (event.key !== 'Enter' || event.shiftKey) return
  if (event.isComposing || isComposing.value || event.keyCode === 229) return
  event.preventDefault()
  if (!canSend.value) return
  emit('send')
}

function applyQuickPrompt(prompt: string) {
  emit('update:modelValue', prompt)
  void nextTick(() => {
    textareaRef.value?.focus()
    resizeTextarea()
  })
}

function focus() {
  textareaRef.value?.focus()
}

function setDraft(text: string) {
  emit('update:modelValue', text)
  void nextTick(() => {
    resizeTextarea()
    textareaRef.value?.focus()
  })
}

defineExpose({ focus, setDraft })
</script>

<template>
  <div class="composer">
    <div v-if="props.mode === 'agent'" class="composer__chips" aria-label="整理快捷指令">
      <span class="composer__chips-label">快捷整理</span>
      <button
        v-for="prompt in AGENT_QUICK_PROMPTS"
        :key="prompt"
        class="composer__chip"
        type="button"
        @click="applyQuickPrompt(prompt)"
      >
        {{ prompt }}
      </button>
    </div>

    <div class="composer__box" :class="{ 'is-over-limit': overLimit }">
      <textarea
        ref="textareaRef"
        class="composer__input"
        rows="1"
        :value="props.modelValue"
        :placeholder="placeholder"
        :aria-invalid="overLimit"
        aria-label="输入消息"
        @input="onInput"
        @keydown="onKeydown"
        @compositionstart="onCompositionStart"
        @compositionend="onCompositionEnd"
      />

      <div class="composer__footer">
        <div class="composer__footer-left">
          <span
            class="composer__count"
            :class="{ 'is-over': overLimit }"
            aria-live="polite"
          >
            {{ charCount }} / {{ MAX_ASSISTANT_MESSAGE_CHARS }}
          </span>
          <span v-if="props.disabled && props.disabledReason" class="composer__blocked">
            {{ props.disabledReason }}
          </span>
          <span v-else class="composer__hint">Enter 发送 · Shift+Enter 换行</span>
        </div>

        <button
          v-if="props.busy"
          class="composer__action composer__action--stop"
          type="button"
          :disabled="props.stopping"
          @click="emit('stop')"
        >
          <span v-if="props.stopping" class="spinner composer__spinner" aria-hidden="true" />
          <span v-else class="composer__stop-square" aria-hidden="true" />
          <span>{{ props.stopping ? '正在停止' : '停止' }}</span>
        </button>

        <button
          v-else
          class="primary-button composer__action"
          type="button"
          :disabled="!canSend"
          :title="sendTitle"
          @click="emit('send')"
        >
          <span v-if="props.sending" class="spinner composer__spinner" aria-hidden="true" />
          <AppIcon v-else name="arrow-right" :size="15" />
          <span>发送</span>
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.composer {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  gap: 8px;
  padding: 12px 16px 14px;
  background: var(--color-surface);
  border-top: 1px solid var(--color-border);
}

.composer__chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}

.composer__chips-label {
  margin-right: 2px;
  color: var(--color-text-muted);
  font-size: 11px;
}

.composer__chip {
  height: 26px;
  padding: 0 10px;
  color: var(--color-accent);
  font-size: 12px;
  cursor: pointer;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast);
}

.composer__chip:hover {
  background: var(--color-surface-hover);
  border-color: var(--color-accent);
}

.composer__box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 9px 10px 8px;
  background: var(--color-bg);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    border-color var(--transition-fast),
    box-shadow var(--transition-fast);
}

.composer__box:focus-within {
  border-color: var(--color-accent-border);
  box-shadow: 0 0 0 2px var(--color-accent-soft);
}

.composer__box.is-over-limit {
  border-color: var(--color-danger);
}

.composer__input {
  width: 100%;
  max-height: 180px;
  min-height: 22px;
  padding: 2px 2px 0;
  overflow-y: hidden;
  color: var(--color-text);
  font: inherit;
  font-size: 14px;
  line-height: 1.6;
  resize: none;
  background: transparent;
  border: 0;
  outline: none;
}

.composer__input::placeholder {
  color: var(--color-text-muted);
}

.composer__footer {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: space-between;
}

.composer__footer-left {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 10px;
  align-items: center;
  min-width: 0;
}

.composer__count {
  flex: 0 0 auto;
  color: var(--color-text-muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}

.composer__count.is-over {
  color: var(--color-danger);
  font-weight: 600;
}

.composer__hint,
.composer__blocked {
  font-size: 12px;
  line-height: 1.45;
}

.composer__hint {
  color: var(--color-text-muted);
}

.composer__blocked {
  color: var(--color-warning);
  overflow-wrap: anywhere;
}

.composer__action {
  flex: 0 0 auto;
  gap: 6px;
  min-width: 74px;
  height: 32px;
  padding: 0 13px;
  font-size: 12px;
}

.composer__action:disabled {
  cursor: not-allowed;
  opacity: 0.55;
}

.composer__action--stop {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--color-danger);
  font-weight: 500;
  cursor: pointer;
  background: var(--color-danger-soft);
  border: 1px solid transparent;
  border-radius: var(--radius-md);
  transition:
    border-color var(--transition-fast),
    opacity var(--transition-fast);
}

.composer__action--stop:hover:not(:disabled) {
  border-color: var(--color-danger);
}

.composer__spinner {
  width: 13px;
  height: 13px;
}

.composer__stop-square {
  width: 10px;
  height: 10px;
  background: currentColor;
  border-radius: 2px;
}

@container chat (max-width: 620px) {
  .composer {
    padding: 10px 12px 12px;
  }

  .composer__hint {
    display: none;
  }
}
</style>
