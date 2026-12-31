<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import AssistantMentionEditor from '@/components/assistant/AssistantMentionEditor.vue'
import AssistantNoteMentionPicker from '@/components/assistant/AssistantNoteMentionPicker.vue'
import { notesApi } from '@/services/notes'
import { studyLimit } from './useMaterialStudy'
import type { StudyQuery } from '@/services/materialStudy'
import type { ChatMentionDraft, ChatMentionInput, ChatMode } from '@/types/assistant'
import {
  AGENT_ORGANIZE_TARGET_HINT,
  AGENT_QUICK_PROMPTS,
  AI_ORGANIZE_DRAFT,
  countAssistantCharacters,
  MAX_ASSISTANT_MESSAGE_CHARS,
} from '@/utils/assistant'
import {
  buildQuickPromptSerialization,
  type MentionInsertResult,
  type MentionQueryInfo,
} from '@/utils/assistantMentionEditor'
import {
  buildMentionPickerItems,
  MENTION_PICKER_DEBOUNCE_MS,
  MENTION_PICKER_DUPLICATE_TEXT,
  MENTION_PICKER_ERROR_TEXT,
  MENTION_PICKER_LIMIT_TEXT,
  MENTION_PICKER_LISTBOX_ID,
  replaceMentionQueryWithToken,
  type MentionPickerItem,
} from '@/utils/assistantMentionPicker'

const props = withDefaults(
  defineProps<{
    modelValue: string
    mentions?: ChatMentionInput[]
    mode: ChatMode
    materialTask?: StudyQuery['mode']
    busy: boolean
    stopping?: boolean
    sending?: boolean
    disabled?: boolean
    disabledReason?: string
  }>(),
  {
    mentions: () => [],
    stopping: false,
    sending: false,
    disabled: false,
    disabledReason: undefined,
  },
)

const emit = defineEmits<{
  'update:modelValue': [value: string]
  'update:mentions': [value: ChatMentionInput[]]
  send: []
  stop: []
  'select-materials': []
}>()

const editorRef = ref<InstanceType<typeof AssistantMentionEditor> | null>(null)
const materialEditor = ref<HTMLTextAreaElement>()
const materialText = computed({
  get: () => props.modelValue,
  set: value => emit('update:modelValue', value),
})
const rootRef = ref<HTMLElement | null>(null)

const pickerOpen = ref(false)
const pickerQuery = ref('')
const pickerRange = ref<MentionQueryInfo | null>(null)
const pickerItems = ref<MentionPickerItem[]>([])
const pickerActiveIndex = ref(0)
const pickerLoading = ref(false)
const pickerError = ref('')
const pickerNotice = ref('')
const PICKER_OPTION_ID_PREFIX = 'assistant-mention-option-'
let pickerTimer: ReturnType<typeof setTimeout> | null = null
let pickerRequestToken = 0

const mentions = computed(() => props.mentions ?? [])
const charCount = computed(() => countAssistantCharacters(props.modelValue))
const limit = computed(() => props.materialTask ? studyLimit : MAX_ASSISTANT_MESSAGE_CHARS)
const overLimit = computed(() => charCount.value > limit.value)
const isEmpty = computed(() => (!props.materialTask || props.materialTask === 'qa') && !props.modelValue.trim())
const needsTargetMention = computed(
  () =>
    props.mode === 'agent' &&
    mentions.value.length === 0 &&
    props.modelValue.trim() === AI_ORGANIZE_DRAFT,
)
const canSend = computed(
  () =>
    !isEmpty.value &&
    !overLimit.value &&
    !needsTargetMention.value &&
    !props.disabled &&
    !props.busy &&
    !props.sending,
)

const sendTitle = computed(() => {
  if (props.sending) return '正在发送…'
  if (props.disabled && props.disabledReason) return props.disabledReason
  if (overLimit.value) return `消息不能超过 ${limit.value} 字`
  if (props.materialTask) return '只在本地检索，核对后再发送'
  if (isEmpty.value) return '请输入问题或整理要求'
  if (needsTargetMention.value) return AGENT_ORGANIZE_TARGET_HINT
  if (props.busy) return '当前会话正在生成回答'
  return '发送（Enter）'
})

function onEditorUpdateModel(value: string) {
  pickerNotice.value = ''
  emit('update:modelValue', value)
}

function onEditorUpdateMentions(value: ChatMentionInput[]) {
  pickerNotice.value = ''
  emit('update:mentions', value)
}

function onEditorSend() {
  if (!canSend.value) return
  closeMentionPicker()
  emit('send')
}

function onMaterialKey(event: KeyboardEvent) {
  if (event.isComposing || event.keyCode === 229 || event.shiftKey || event.key !== 'Enter') return
  event.preventDefault()
  onEditorSend()
}

function cancelPickerTimer() {
  if (pickerTimer !== null) {
    clearTimeout(pickerTimer)
    pickerTimer = null
  }
}

function closePickerState() {
  cancelPickerTimer()
  pickerRequestToken += 1
  pickerOpen.value = false
  pickerRange.value = null
  pickerItems.value = []
  pickerLoading.value = false
  pickerError.value = ''
  pickerActiveIndex.value = 0
}

function closeMentionPicker() {
  if (pickerOpen.value) closePickerState()
}

async function loadPickerItems(query: string, token: number) {
  try {
    const trimmed = query.trim()
    const summaries = trimmed
      ? await notesApi.searchNotes(trimmed)
      : await notesApi.listNotes()
    if (
      token !== pickerRequestToken ||
      !pickerOpen.value ||
      query !== pickerQuery.value
    ) {
      return
    }
    pickerItems.value = buildMentionPickerItems(summaries, query)
    if (pickerActiveIndex.value >= pickerItems.value.length) {
      pickerActiveIndex.value = 0
    }
  } catch {
    if (
      token !== pickerRequestToken ||
      !pickerOpen.value ||
      query !== pickerQuery.value
    ) {
      return
    }
    pickerItems.value = []
    pickerError.value = MENTION_PICKER_ERROR_TEXT
  } finally {
    if (
      token === pickerRequestToken &&
      pickerOpen.value &&
      query === pickerQuery.value
    ) {
      pickerLoading.value = false
    }
  }
}

function schedulePickerSearch(query: string) {
  cancelPickerTimer()
  const token = ++pickerRequestToken
  pickerLoading.value = true
  pickerError.value = ''
  pickerItems.value = []
  pickerActiveIndex.value = 0
  pickerTimer = setTimeout(() => {
    pickerTimer = null
    void loadPickerItems(query, token)
  }, MENTION_PICKER_DEBOUNCE_MS)
}

function retryPickerSearch() {
  if (!pickerOpen.value) return
  cancelPickerTimer()
  const token = ++pickerRequestToken
  pickerLoading.value = true
  pickerError.value = ''
  pickerItems.value = []
  void loadPickerItems(pickerQuery.value, token)
}

function onOpenPicker(query: MentionQueryInfo) {
  if (props.disabled) {
    closePickerState()
    return
  }
  const sameQuery = pickerOpen.value && pickerQuery.value === query.query
  pickerOpen.value = true
  pickerQuery.value = query.query
  pickerRange.value = query
  if (sameQuery) return
  pickerNotice.value = ''
  schedulePickerSearch(query.query)
}

function onClosePicker() {
  closeMentionPicker()
}

function onPickerMove(delta: number) {
  if (!pickerOpen.value || pickerItems.value.length === 0) return
  const total = pickerItems.value.length
  pickerActiveIndex.value =
    (pickerActiveIndex.value + delta + total) % total
}

function onPickerHover(index: number) {
  if (!pickerOpen.value) return
  if (index < 0 || index >= pickerItems.value.length) return
  pickerActiveIndex.value = index
}

function applyPickerReplacement(
  range: MentionQueryInfo,
  note: ChatMentionDraft,
): MentionInsertResult {
  if (typeof editorRef.value?.replaceMentionQuery === 'function') {
    return editorRef.value.replaceMentionQuery(range, note)
  }
  const replacement = replaceMentionQueryWithToken(
    { content: props.modelValue, mentions: mentions.value },
    range,
    note,
  )
  if (replacement.status === 'inserted' && replacement.caretOffset !== null) {
    emit('update:modelValue', replacement.serialized.content)
    emit('update:mentions', replacement.serialized.mentions)
    void nextTick(() => editorRef.value?.focusAtEnd())
  }
  return replacement.status
}

function handlePickerInsertResult(status: MentionInsertResult) {
  if (status === 'inserted') {
    pickerNotice.value = ''
    closeMentionPicker()
    return
  }
  if (status === 'duplicate') {
    pickerNotice.value = MENTION_PICKER_DUPLICATE_TEXT
    closeMentionPicker()
    return
  }
  if (status === 'limit') {
    pickerNotice.value = MENTION_PICKER_LIMIT_TEXT
    return
  }
  closeMentionPicker()
}

function selectPickerItem(item: MentionPickerItem) {
  const range = pickerRange.value
  if (!pickerOpen.value || !range) return
  const status = applyPickerReplacement(range, {
    noteId: item.noteId,
    title: item.title,
  })
  handlePickerInsertResult(status)
}

function onPickerConfirm() {
  if (!pickerOpen.value || pickerLoading.value || pickerError.value) return
  const item = pickerItems.value[pickerActiveIndex.value]
  if (item) selectPickerItem(item)
}

const activePickerOptionId = computed(() => {
  if (
    !pickerOpen.value ||
    pickerLoading.value ||
    pickerError.value ||
    pickerItems.value.length === 0
  ) {
    return undefined
  }
  const index = Math.min(
    Math.max(pickerActiveIndex.value, 0),
    pickerItems.value.length - 1,
  )
  return `${PICKER_OPTION_ID_PREFIX}${index}`
})

function onDocumentPointerDown(event: MouseEvent) {
  if (!pickerOpen.value) return
  const root = rootRef.value
  if (!root || typeof root.contains !== 'function') return
  if (!root.contains(event.target as Node)) closeMentionPicker()
}

onMounted(() => {
  if (typeof document !== 'undefined') {
    document.addEventListener('mousedown', onDocumentPointerDown)
  }
})

onBeforeUnmount(() => {
  cancelPickerTimer()
  pickerRequestToken += 1
  if (typeof document !== 'undefined') {
    document.removeEventListener('mousedown', onDocumentPointerDown)
  }
})

watch(
  () => props.disabled,
  (disabled) => {
    if (disabled) closeMentionPicker()
  },
)

function applyQuickPrompt(prompt: string) {
  closeMentionPicker()
  pickerNotice.value = ''
  if (editorRef.value) {
    editorRef.value.applyQuickPrompt(prompt)
    return
  }
  const next = buildQuickPromptSerialization(props.modelValue, mentions.value, prompt)
  emit('update:modelValue', next.content)
  emit('update:mentions', next.mentions)
  void nextTick(() => editorRef.value?.focusAtEnd())
}

function focus() {
  materialEditor.value?.focus?.()
  editorRef.value?.focus()
}

function focusAtEnd() {
  editorRef.value?.focusAtEnd()
}

function setDraft(text: string, nextMentions: ChatMentionInput[] = []) {
  closeMentionPicker()
  pickerNotice.value = ''
  if (editorRef.value) {
    editorRef.value.setDraft(text, nextMentions)
    return
  }
  emit('update:modelValue', text)
  emit('update:mentions', [...nextMentions])
  void nextTick(() => editorRef.value?.focusAtEnd())
}

function insertMention(note: ChatMentionDraft) {
  return editorRef.value?.insertMention(note) ?? 'invalid'
}

function clear() {
  closeMentionPicker()
  pickerNotice.value = ''
  if (editorRef.value) {
    editorRef.value.clear()
    return
  }
  emit('update:modelValue', '')
  emit('update:mentions', [])
}

defineExpose({ focus, focusAtEnd, setDraft, applyQuickPrompt, insertMention, clear })
</script>

<template>
  <div ref="rootRef" class="composer">
    <slot name="context" />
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
      <div v-if="pickerOpen" class="composer__picker">
        <AssistantNoteMentionPicker
          :items="pickerItems"
          :query="pickerQuery"
          :active-index="pickerActiveIndex"
          :loading="pickerLoading"
          :error="pickerError"
          :mode="props.mode"
          :listbox-id="MENTION_PICKER_LISTBOX_ID"
          :option-id-prefix="PICKER_OPTION_ID_PREFIX"
          @select="selectPickerItem"
          @hover="onPickerHover"
          @retry="retryPickerSearch"
        />
      </div>

      <textarea
        v-if="props.materialTask"
        ref="materialEditor"
        v-model="materialText"
        rows="2"
        class="composer__material"
        aria-label="问题或要求"
        :aria-invalid="overLimit"
        :disabled="props.disabled || props.busy"
        :placeholder="props.materialTask === 'qa' ? '输入问题，尽量包含资料中的关键词…' : '可选，输入重点或要求…'"
        @keydown="onMaterialKey"
      />
      <AssistantMentionEditor
        v-else
        ref="editorRef"
        :model-value="props.modelValue"
        :mentions="props.mentions"
        :mode="props.mode"
        :disabled="props.disabled"
        :invalid="overLimit"
        described-by="assistant-composer-meta"
        :picker-open="pickerOpen"
        :aria-expanded="pickerOpen"
        :aria-controls="pickerOpen ? MENTION_PICKER_LISTBOX_ID : undefined"
        :aria-activedescendant="activePickerOptionId"
        @update:model-value="onEditorUpdateModel"
        @update:mentions="onEditorUpdateMentions"
        @send="onEditorSend"
        @open-picker="onOpenPicker"
        @close-picker="onClosePicker"
        @picker-move="onPickerMove"
        @picker-confirm="onPickerConfirm"
        @picker-close="onClosePicker"
      />

      <div class="composer__footer">
        <div id="assistant-composer-meta" class="composer__meta">
          <button v-if="!props.materialTask && props.mode === 'qa' && !props.busy" type="button"
            class="composer__chip" :disabled="props.sending" @click="emit('select-materials')">
            <AppIcon name="folder" :size="14" /> 选择资料
          </button>
          <slot v-if="props.materialTask" name="tools" />
          <span v-else-if="pickerNotice" class="composer__notice" role="status" aria-live="polite">
            {{ pickerNotice }}
          </span>
          <span
            v-else-if="props.disabled && props.disabledReason"
            class="composer__blocked"
          >
            {{ props.disabledReason }}
          </span>
          <span
            v-else-if="needsTargetMention"
            class="composer__hint composer__hint--warning"
            aria-live="polite"
          >
            {{ AGENT_ORGANIZE_TARGET_HINT }}
          </span>
          <span v-else-if="pickerOpen && !activePickerOptionId" class="composer__hint">
            Esc 关闭
          </span>
          <span v-else-if="pickerOpen" class="composer__hint">
            ↑↓ 切换 · Enter 选择<span class="composer__extra"> · Esc 关闭</span>
          </span>
          <span v-else class="composer__hint">
            <span class="composer__extra">Enter 发送 · Shift+Enter 换行 · </span>@ 选择笔记
          </span>
          <span
            class="composer__count"
            :class="{ 'is-over': overLimit }"
            aria-live="polite"
          >
            {{ charCount }} / {{ limit }}
          </span>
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
          @click="onEditorSend"
        >
          <span v-if="props.sending" class="spinner composer__spinner" aria-hidden="true" />
          <AppIcon v-else :name="props.materialTask ? 'search' : 'arrow-right'" :size="15" />
          <span>{{ props.materialTask ? '本地检索并预览' : '发送' }}</span>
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
  gap: 10px;
  padding: 10px 16px 16px;
  background: var(--color-surface);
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
  font-size: 12px;
}

.composer__chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  color: var(--color-text-secondary);
  font-size: 12px;
  cursor: pointer;
  background: var(--color-surface-soft);
  border: 0;
  border-radius: var(--radius-lg);
  transition:
    background-color var(--transition-fast),
    color var(--transition-fast);
}

.composer__chip:is(:hover, :focus-visible) {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
}

.composer__box {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  background: var(--color-editor);
  border: 1px solid var(--color-border-strong);
  border-radius: var(--radius-xl);
  transition:
    border-color var(--transition-fast),
    box-shadow var(--transition-fast);
}

.composer__material {
  width: 100%;
  padding: 0 2px;
  resize: vertical;
  max-height: min(180px, 24vh);
  font: inherit;
  font-size: 14px;
  line-height: 1.65;
  color: var(--color-text);
  background: transparent;
  border: 0;
  outline: 0;
}

.composer__picker {
  position: absolute;
  width: min(460px, 100%);
  bottom: calc(100% + 8px);
  left: 0;
  z-index: 20;
}

.composer__box:focus-within {
  border-color: var(--color-accent);
  box-shadow: 0 0 0 2px var(--color-accent-soft);
}

.composer__box.is-over-limit {
  border-color: var(--color-danger);
}

.composer__footer {
  display: flex;
  gap: 12px;
  align-items: center;
  padding-left: 2px;
}

.composer__meta {
  display: flex;
  flex: 1;
  flex-wrap: wrap;
  gap: 4px 10px;
  align-items: center;
  min-width: 0;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.composer__count {
  flex: 0 0 auto;
  margin-left: auto;
  font-variant-numeric: tabular-nums;
}

.composer__count.is-over {
  color: var(--color-danger);
  font-weight: 600;
}

.composer__hint--warning,
.composer__blocked,
.composer__notice {
  color: var(--color-warning);
}

.composer__action {
  flex: 0 0 auto;
  gap: 6px;
  min-width: 80px;
  height: 34px;
  padding: 0 14px;
  font-size: 13px;
  border-radius: var(--radius-lg);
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

@container chat (max-width: 520px) {
  .composer {
    padding: 8px 10px 10px;
  }

  .composer__box {
    padding: 10px;
  }

  .composer__footer {
    gap: 8px;
  }

  .composer__extra {
    display: none;
  }
}

@container chat (max-width: 360px) {
  .composer__action {
    min-width: 0;
    padding: 0 10px;
  }

  .composer__chips-label {
    display: none;
  }
}
</style>
