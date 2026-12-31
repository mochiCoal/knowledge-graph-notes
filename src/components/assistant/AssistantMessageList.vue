<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import AssistantMessageItem from '@/components/assistant/AssistantMessageItem.vue'
import AssistantStepProgress from '@/components/assistant/AssistantStepProgress.vue'
import type { ActiveChatRun } from '@/stores/assistant'
import type { ChatMessage, ChatSource } from '@/types/assistant'
import {
  ASSISTANT_SAMPLE_QUESTIONS,
  getAssistantScopedMentionCount,
} from '@/utils/assistant'
import type { AgentStepEntry, AgentStepSummary } from '@/utils/assistantSteps'

const props = defineProps<{
  topic?: string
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

const topicQuestions = [
  '根据笔记解释这个知识点，举一个例子',
  '这个知识点和哪些概念容易混淆？',
  '围绕这个知识点出三道自测题，先不显示答案',
]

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
      <slot v-if="$slots.materials" name="materials" />
      <div
        v-else-if="props.loading && props.messages.length === 0"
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
        <h2>{{ props.topic || '从笔记中提问' }}</h2>
        <p>{{ props.topic ? '可以围绕这个知识点提问。' : '输入课程、知识点或笔记中的关键词。' }}</p>
        <div class="message-list__samples">
          <button
            v-for="question in props.topic ? topicQuestions : ASSISTANT_SAMPLE_QUESTIONS"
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
          v-for="(message, index) in props.messages"
          :key="message.id"
          :message="message"
          :stopping="isStopping(message)"
          :action-busy-ids="props.actionBusyIds"
          :action-errors="props.actionErrors"
          :scoped-mention-count="getAssistantScopedMentionCount(props.messages, index)"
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
  align-items: flex-start;
  justify-content: center;
  min-height: min-content;
  padding: 20px 3cqi;
  overflow-wrap: anywhere;
}
.message-list__welcome h2 { font-size: var(--font-page); margin-bottom: 6px; }
.message-list__welcome p { color: var(--color-text-muted); }
.message-list__samples {
  display: grid;
  width: 100%;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 18px;
  margin-top: 24px;
}
.sample-card {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: space-between;
  padding: 14px 2px;
  text-align: left;
  color: var(--color-text-secondary);
  background: none;
  border: none;
  border-top: 1px solid var(--color-border-strong);
}
.sample-card:hover { color: var(--color-accent-strong); border-color: var(--color-accent); }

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

@container chat (max-width: 780px) {
  .message-list__samples {
    grid-template-columns: 1fr;
    gap: 8px;
  }
  .sample-card { padding: 8px 2px; }
}

@container chat (max-width: 620px) {
  .message-list__scroll {
    padding: 16px 12px;
  }
}
</style>
