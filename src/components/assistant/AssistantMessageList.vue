<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import AssistantMessageItem from '@/components/assistant/AssistantMessageItem.vue'
import AssistantStepProgress from '@/components/assistant/AssistantStepProgress.vue'
import type { ActiveChatRun } from '@/stores/assistant'
import type { ChatMessage, ChatSource } from '@/types/assistant'
import { ASSISTANT_SAMPLE_QUESTIONS } from '@/utils/assistant'
import type { AgentStepEntry, AgentStepSummary } from '@/utils/assistantSteps'

const props = defineProps<{
  messages: ChatMessage[]
  conversationId: string | null
  loading?: boolean
  error?: string
  activeRun?: ActiveChatRun | null
  actionBusyIds?: Record<string, boolean>
  actionErrors?: Record<string, { code: string | null; message: string }>
  steps?: AgentStepEntry[]
  stepSummary?: AgentStepSummary
}>()

const emit = defineEmits<{
  retry: [messageId: string]
  'navigate-source': [source: ChatSource]
  'sample-prompt': [text: string]
  reload: []
  'apply-action': [actionId: string]
  'reject-action': [actionId: string]
  'undo-action': [actionId: string]
}>()

const scroller = ref<HTMLElement | null>(null)
const pinnedToBottom = ref(true)
const previousCount = ref(0)
const BOTTOM_THRESHOLD = 72

function isNearBottom(element: HTMLElement): boolean {
  return element.scrollHeight - element.scrollTop - element.clientHeight <= BOTTOM_THRESHOLD
}

function handleScroll() {
  const element = scroller.value
  if (!element) return
  pinnedToBottom.value = isNearBottom(element)
}

function scrollToBottom(behavior: ScrollBehavior = 'auto') {
  const element = scroller.value
  if (!element) return
  if (typeof element.scrollTo === 'function') {
    element.scrollTo({ top: element.scrollHeight, behavior })
  } else {
    element.scrollTop = element.scrollHeight
  }
}

function jumpToBottom() {
  pinnedToBottom.value = true
  scrollToBottom('smooth')
}

function handleMessagesChange() {
  const nextCount = props.messages.length
  const countChanged = nextCount !== previousCount.value
  previousCount.value = nextCount
  if (countChanged) pinnedToBottom.value = true
  if (pinnedToBottom.value) {
    void nextTick(() => scrollToBottom('auto'))
  }
}

watch(() => props.messages, handleMessagesChange, { deep: true })

watch(
  () => props.steps,
  () => {
    if (pinnedToBottom.value) void nextTick(() => scrollToBottom('auto'))
  },
  { deep: true },
)

watch(
  () => props.conversationId,
  () => {
    previousCount.value = props.messages.length
    pinnedToBottom.value = true
    void nextTick(() => scrollToBottom('auto'))
  },
)

function isStopping(message: ChatMessage): boolean {
  const run = props.activeRun
  return Boolean(
    run &&
      run.status === 'stopping' &&
      run.assistantMessageId === message.id,
  )
}
</script>

<template>
  <div class="message-list">
    <div
      ref="scroller"
      class="message-list__scroll"
      role="log"
      aria-label="对话消息"
      @scroll.passive="handleScroll"
    >
      <div
        v-if="props.loading && props.messages.length === 0"
        class="message-list__state"
        role="status"
      >
        <span class="spinner" />
        <span>正在加载会话…</span>
      </div>

      <div
        v-else-if="props.error && props.messages.length === 0"
        class="message-list__state message-list__state--error"
        role="alert"
      >
        <AppIcon name="alert" :size="20" />
        <p>{{ props.error }}</p>
        <button class="ghost-button" type="button" @click="emit('reload')">重新加载</button>
      </div>

      <div v-else-if="props.messages.length === 0" class="message-list__welcome">
        <span class="message-list__welcome-icon">
          <AppIcon name="assistant" :size="28" />
        </span>
        <h2>有什么可以帮你？</h2>
        <p>围绕课程、知识点与笔记提问，回答会尽量引用你的本地笔记内容。</p>
        <div class="message-list__samples">
          <button
            v-for="question in ASSISTANT_SAMPLE_QUESTIONS"
            :key="question"
            class="sample-card"
            type="button"
            @click="emit('sample-prompt', question)"
          >
            <span>{{ question }}</span>
            <AppIcon name="arrow-right" :size="14" />
          </button>
        </div>
      </div>

      <template v-else>
        <div v-if="props.error" class="message-list__banner" role="alert">
          <AppIcon name="alert" :size="15" />
          <span>{{ props.error }}</span>
          <button class="ghost-button" type="button" @click="emit('reload')">重新加载</button>
        </div>

        <AssistantMessageItem
          v-for="message in props.messages"
          :key="message.id"
          :message="message"
          :stopping="isStopping(message)"
          :action-busy-ids="props.actionBusyIds"
          :action-errors="props.actionErrors"
          @retry="emit('retry', $event)"
          @navigate-source="emit('navigate-source', $event)"
          @apply-action="emit('apply-action', $event)"
          @reject-action="emit('reject-action', $event)"
          @undo-action="emit('undo-action', $event)"
        />
      </template>
    </div>

    <AssistantStepProgress
      v-if="props.stepSummary?.hasSteps"
      :steps="props.steps ?? []"
      :summary="props.stepSummary"
    />

    <button
      v-if="!pinnedToBottom && props.messages.length > 0"
      class="message-list__bottom"
      type="button"
      @click="jumpToBottom"
    >
      <AppIcon name="arrow-right" :size="14" class="message-list__bottom-icon" />
      <span>回到底部</span>
    </button>
  </div>
</template>

<style scoped>
.message-list {
  position: relative;
  display: flex;
  flex: 1;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--color-bg);
}

.message-list__scroll {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 20px;
  min-height: 0;
  padding: 22px 20px;
  overflow-y: auto;
  scroll-behavior: auto;
}

.message-list__state {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 10px;
  align-items: center;
  justify-content: center;
  min-height: 220px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  text-align: center;
}

.message-list__state--error {
  color: var(--color-danger);
}

.message-list__state--error p {
  max-width: 420px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.message-list__state .ghost-button {
  height: 30px;
  font-size: 12px;
}

.message-list__welcome {
  display: flex;
  flex: 1;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  min-height: 240px;
  padding: 24px 12px;
  text-align: center;
}

.message-list__welcome-icon {
  display: grid;
  place-items: center;
  width: 54px;
  height: 54px;
  margin-bottom: 14px;
  color: var(--color-accent);
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 16px;
}

.message-list__welcome h2 {
  margin: 0;
  color: var(--color-text);
  font-size: 18px;
  font-weight: 600;
}

.message-list__welcome p {
  max-width: 420px;
  margin: 8px 0 0;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.65;
}

.message-list__samples {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  justify-content: center;
  max-width: 620px;
  margin-top: 20px;
}

.sample-card {
  display: inline-flex;
  gap: 8px;
  align-items: center;
  padding: 8px 12px;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.4;
  cursor: pointer;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    border-color var(--transition-fast),
    background-color var(--transition-fast),
    color var(--transition-fast);
}

.sample-card:hover {
  color: var(--color-text);
  background: var(--color-surface-hover);
  border-color: var(--color-accent-border);
}

.sample-card svg {
  flex: 0 0 auto;
  color: var(--color-text-muted);
}

.message-list__banner {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 8px 10px;
  color: var(--color-danger);
  font-size: 12px;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.message-list__banner span {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.message-list__banner .ghost-button {
  flex: 0 0 auto;
  height: 26px;
  font-size: 11.5px;
}

.message-list__bottom {
  position: absolute;
  right: 18px;
  bottom: 14px;
  display: inline-flex;
  gap: 5px;
  align-items: center;
  height: 30px;
  padding: 0 11px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  cursor: pointer;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 999px;
  box-shadow: var(--shadow-md);
}

.message-list__bottom:hover {
  color: var(--color-text);
  border-color: var(--color-accent-border);
}

.message-list__bottom-icon {
  transform: rotate(90deg);
}

@media (max-width: 620px) {
  .message-list__scroll {
    padding: 16px 12px;
  }
}
</style>
