<script setup lang="ts">
import { computed, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import AssistantActionCard from '@/components/assistant/AssistantActionCard.vue'
import AssistantSourcePanel from '@/components/assistant/AssistantSourcePanel.vue'
import type { ChatMessage, ChatSource } from '@/types/assistant'
import {
  getAssistantMessageRetrievalHint,
  getAssistantMessageStatus,
} from '@/utils/assistant'
import {
  type MentionDisplaySpan,
  getMentionBadgeKind,
  getMentionBadgeLabel,
  splitContentByMentions,
} from '@/utils/assistantMentions'
import {
  findSourceByIndex,
  linkAssistantCitations,
  parseCitationIndex,
} from '@/utils/assistantCitations'
import { renderMarkdown } from '@/utils/markdown'

const props = defineProps<{
  message: ChatMessage
  stopping?: boolean
  actionBusyIds?: Record<string, boolean>
  actionErrors?: Record<string, { code: string | null; message: string }>
  scopedMentionCount?: number
}>()

const emit = defineEmits<{
  retry: [messageId: string]
  'navigate-source': [source: ChatSource]
  'apply-action': [actionId: string]
  'reject-action': [actionId: string]
  'undo-action': [actionId: string]
}>()

const sourcePanelOpen = ref(false)
const activeSourceIndex = ref<number | null>(null)

const isUser = computed(() => props.message.role === 'user')
const isAssistant = computed(() => props.message.role === 'assistant')
const isStreaming = computed(
  () => isAssistant.value && props.message.status === 'streaming',
)
const sources = computed(() => props.message.sources ?? [])
const actions = computed(() => props.message.actions ?? [])
const statusView = computed(() =>
  getAssistantMessageStatus(props.message, { stopping: props.stopping }),
)
const retrievalHint = computed(() =>
  getAssistantMessageRetrievalHint(props.message, {
    scopedMentionCount: props.scopedMentionCount,
  }),
)
const userSegments = computed(() =>
  isUser.value ? splitContentByMentions(props.message.content, props.message.mentions) : [],
)

function mentionKind(mention: MentionDisplaySpan) {
  return getMentionBadgeKind(mention, props.message.mode)
}

function mentionBadgeLabel(mention: MentionDisplaySpan): string {
  return getMentionBadgeLabel(mention, props.message.mode)
}

function mentionChipTitle(mention: MentionDisplaySpan): string {
  const base = `@${mention.note_title}`
  if (mention.note_status === 'trashed') return `${base}（已移入回收站）`
  if (mention.note_status === 'missing') return `${base}（笔记已删除）`
  return base
}

function mentionChipAriaLabel(mention: MentionDisplaySpan): string {
  const role = mentionBadgeLabel(mention)
  const status =
    mention.note_status === 'trashed'
      ? '，已移入回收站'
      : mention.note_status === 'missing'
        ? '，笔记已删除'
        : ''
  return `${role} ${mention.note_title}${status}`
}
const renderedHtml = computed(() => {
  if (!isAssistant.value) return ''
  return renderMarkdown(linkAssistantCitations(props.message.content, sources.value))
})

function onContentClick(event: MouseEvent) {
  const target = event.target
  if (!(target instanceof Element)) return
  const anchor = target.closest('a')
  if (!anchor) return
  const href = anchor.getAttribute('href') ?? ''
  const index = parseCitationIndex(href)
  if (index === null) return
  event.preventDefault()
  const source = findSourceByIndex(sources.value, index)
  if (!source) return
  activeSourceIndex.value = source.index
  sourcePanelOpen.value = true
}

function onSourceNavigate(source: ChatSource) {
  emit('navigate-source', source)
}
</script>

<template>
  <article
    class="message"
    :class="[`message--${props.message.role}`, `message--${props.message.status}`]"
  >
    <template v-if="isUser">
      <div class="message__bubble message__bubble--user">
        <template v-for="(segment, segmentIndex) in userSegments" :key="segmentIndex">
          <span v-if="segment.kind === 'text'" class="message__user-text">
            {{ segment.text }}
          </span>
          <span
            v-else
            class="message-mention-chip"
            :class="`message-mention-chip--${mentionKind(segment.mention)}`"
            :title="mentionChipTitle(segment.mention)"
            :aria-label="mentionChipAriaLabel(segment.mention)"
          >
            <AppIcon
              v-if="segment.mention.note_status !== 'available'"
              name="alert"
              :size="11"
            />
            <span class="message-mention-chip__role">{{ mentionBadgeLabel(segment.mention) }}</span>
            <span class="message-mention-chip__text">{{ segment.text }}</span>
            <span
              v-if="segment.mention.note_status !== 'available'"
              class="message-mention-chip__invalid"
            >
              （已失效）
            </span>
          </span>
        </template>
      </div>
    </template>

    <template v-else-if="isAssistant">
      <div class="assistant-row">
        <span class="assistant-row__avatar" aria-hidden="true">
          <AppIcon name="sparkles" :size="15" />
        </span>

        <div class="assistant-row__body">
          <div
            v-if="props.message.content || isStreaming"
            class="message__bubble message__bubble--assistant"
          >
            <div
              v-if="props.message.content"
              class="message__markdown markdown-body"
              :class="{ 'is-streaming': isStreaming }"
              @click="onContentClick"
              v-html="renderedHtml"
            />
            <div v-else class="assistant-thinking" aria-label="正在思考">
              <span />
              <span />
              <span />
            </div>
          </div>

          <p v-if="retrievalHint" class="message__retrieval-hint">
            <AppIcon name="alert" :size="13" />
            <span>{{ retrievalHint }}</span>
          </p>

          <div v-if="statusView.kind === 'error'" class="message-error" role="alert">
            <AppIcon name="alert" :size="15" class="message-error__icon" />
            <div class="message-error__body">
              <p class="message-error__text">{{ statusView.errorMessage }}</p>
              <code v-if="statusView.errorCode" class="message-error__code">
                {{ statusView.errorCode }}
              </code>
            </div>
            <button
              v-if="statusView.canRetry"
              class="ghost-button message-error__retry"
              type="button"
              @click="emit('retry', props.message.id)"
            >
              重试
            </button>
          </div>

          <div
            v-else-if="statusView.kind"
            class="message-status"
            :class="`message-status--${statusView.kind}`"
          >
            <span
              v-if="statusView.kind === 'generating' || statusView.kind === 'stopping'"
              class="spinner message-status__spinner"
              aria-hidden="true"
            />
            <AppIcon v-else-if="statusView.kind === 'cancelled'" name="minimize" :size="14" />
            <AppIcon v-else-if="statusView.kind === 'interrupted'" name="alert" :size="14" />
            <span>{{ statusView.label }}</span>
          </div>

          <AssistantSourcePanel
            v-if="sources.length > 0"
            v-model:open="sourcePanelOpen"
            :sources="sources"
            :active-index="activeSourceIndex"
            @navigate="onSourceNavigate"
          />

          <div v-if="actions.length > 0" class="message__actions">
            <AssistantActionCard
              v-for="action in actions"
              :key="action.id"
              :action="action"
              :busy="Boolean(props.actionBusyIds?.[action.id])"
              :error-message="props.actionErrors?.[action.id]?.message ?? ''"
              :error-code="props.actionErrors?.[action.id]?.code ?? null"
              @apply="emit('apply-action', $event)"
              @reject="emit('reject-action', $event)"
              @undo="emit('undo-action', $event)"
            />
          </div>
        </div>
      </div>
    </template>
  </article>
</template>

<style scoped>
.message {
  display: flex;
  width: 100%;
}

.message--user {
  justify-content: flex-end;
}

.assistant-row {
  display: flex;
  gap: 10px;
  align-items: flex-start;
  width: 100%;
  min-width: 0;
}

.assistant-row__avatar {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 28px;
  height: 28px;
  margin-top: 2px;
  color: var(--color-accent);

}

.assistant-row__body {
  flex: 1;
  min-width: 0;
  max-width: 88%;
}

.message__bubble {
  max-width: 100%;
  font-size: 14px;
  line-height: 1.7;
  overflow-wrap: anywhere;
}

.message__bubble--user {
  max-width: 82%;
  padding: 10px 13px;
  color: var(--color-text);
  white-space: pre-wrap;
  background: var(--color-accent-soft);
  border-radius: var(--radius-lg);
}

.message__bubble--assistant { padding: 3px 0; }

.message__user-text {
  white-space: pre-wrap;
}

.message-mention-chip {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  padding: 0 6px;
  margin: 0 1px;
  color: var(--color-text);
  font-size: 0.92em;
  line-height: 1.55;
  white-space: nowrap;
  vertical-align: baseline;
  background: var(--color-surface);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.message-mention-chip__role {
  color: var(--color-accent);
  font-size: 10px;
  font-weight: 600;
}

.message-mention-chip--reference {
  border-color: var(--color-border-strong);
}

.message-mention-chip--reference .message-mention-chip__role {
  color: var(--color-text-secondary);
}

.message-mention-chip--scope {
  border-color: var(--color-warning);
}

.message-mention-chip--scope .message-mention-chip__role {
  color: var(--color-warning);
}

.message-mention-chip--invalid {
  color: var(--color-text-muted);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
  border-style: dashed;
}

.message-mention-chip--invalid .message-mention-chip__role,
.message-mention-chip--invalid .message-mention-chip__text {
  color: var(--color-text-muted);
  text-decoration: line-through;
}

.message-mention-chip--invalid svg {
  flex: 0 0 auto;
  color: var(--color-danger);
}

.message-mention-chip__invalid {
  color: var(--color-danger);
  font-size: 10.5px;
}

.message__markdown {
  min-width: 0;
  overflow-wrap: anywhere;
}

.message__markdown.is-streaming > :deep(:last-child)::after {
  display: inline-block;
  width: 2px;
  height: 1em;
  margin-left: 3px;
  vertical-align: -0.14em;
  content: '';
  background: var(--color-accent);
  border-radius: 1px;
  animation: assistant-caret-blink 1.05s steps(2, start) infinite;
}

@keyframes assistant-caret-blink {
  to {
    visibility: hidden;
  }
}

.assistant-thinking {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  height: 20px;
}

.assistant-thinking span {
  width: 6px;
  height: 6px;
  background: var(--color-text-muted);
  border-radius: 50%;
  animation: assistant-thinking-bounce 1.1s ease-in-out infinite;
}

.assistant-thinking span:nth-child(2) {
  animation-delay: 0.15s;
}

.assistant-thinking span:nth-child(3) {
  animation-delay: 0.3s;
}

@keyframes assistant-thinking-bounce {
  0%,
  60%,
  100% {
    opacity: 0.35;
    transform: translateY(0);
  }

  30% {
    opacity: 1;
    transform: translateY(-3px);
  }
}

.message__retrieval-hint {
  display: flex;
  gap: 5px;
  align-items: flex-start;
  margin: 7px 2px 0;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.message__retrieval-hint svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.message-error {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  margin-top: 8px;
  padding: 8px 10px;
  color: var(--color-danger);
  font-size: 12px;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.message-error__icon {
  flex: 0 0 auto;
  margin-top: 2px;
}

.message-error__body {
  display: flex;
  flex: 1;
  flex-wrap: wrap;
  gap: 5px;
  align-items: center;
  min-width: 0;
}

.message-error__text {
  margin: 0;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.message-error__code {
  padding: 1px 5px;
  color: inherit;
  font-family: var(--font-mono);
  font-size: 10px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 4px;
}

.message-error__retry {
  flex: 0 0 auto;
  height: 26px;
  padding: 0 9px;
  font-size: 11.5px;
}

.message__actions {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 9px;
}

.message-status {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  margin-top: 7px;
  margin-left: 2px;
  color: var(--color-text-muted);
  font-size: 11px;
}

.message-status__spinner {
  width: 12px;
  height: 12px;
}

.message-status--cancelled {
  color: var(--color-text-secondary);
}

.message-status--interrupted {
  color: var(--color-warning);
}

@media (prefers-reduced-motion: reduce) {
  .message__markdown.is-streaming > :deep(:last-child)::after,
  .assistant-thinking span {
    animation: none;
  }
}

@container chat (max-width: 620px) {
  .assistant-row__body {
    max-width: 100%;
  }

  .message__bubble--user {
    max-width: 90%;
  }
}
</style>
