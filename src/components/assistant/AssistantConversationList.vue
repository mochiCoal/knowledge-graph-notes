<script setup lang="ts">
import AppIcon from '@/components/common/AppIcon.vue'
import type { ChatConversationSummary } from '@/types/assistant'
import { formatAssistantRelativeTime } from '@/utils/assistant'

const props = defineProps<{
  conversations: ChatConversationSummary[]
  currentId: string | null
  loading?: boolean
  error?: string
  deletingId?: string | null
}>()

defineEmits<{
  back: []
  create: []
  select: [conversationId: string]
  rename: [conversation: ChatConversationSummary]
  delete: [conversation: ChatConversationSummary]
  retry: []
}>()
</script>

<template>
  <aside class="conversation-list" aria-label="对话列表">
    <div class="conversation-list__head">
      <div class="conversation-list__heading">
        <span>对话</span>
        <button class="conversation-list__back ghost-button" type="button" @click="$emit('back')">
          返回对话
          <AppIcon name="arrow-right" :size="14" />
        </button>
      </div>
      <button class="ghost-button conversation-list__new" type="button" @click="$emit('create')">
        <AppIcon name="plus" :size="15" />
        <span>新建对话</span>
      </button>
    </div>

    <div class="conversation-list__body">
      <div
        v-if="props.loading && props.conversations.length === 0"
        class="conversation-list__state"
        role="status"
      >
        <span class="spinner" />
        <span>正在读取会话…</span>
      </div>

      <div
        v-else-if="props.error"
        class="conversation-list__state conversation-list__state--error"
        role="alert"
      >
        <AppIcon name="alert" :size="18" />
        <p>{{ props.error }}</p>
        <button class="ghost-button" type="button" @click="$emit('retry')">重试</button>
      </div>

      <div v-else-if="props.conversations.length === 0" class="conversation-list__empty">
        <AppIcon name="notes" :size="26" />
        <p>还没有对话</p>
        <span>点击「新建对话」开始提问</span>
      </div>

      <ul v-else class="conversation-list__items">
        <li
          v-for="item in props.conversations"
          :key="item.id"
          class="conversation-item"
          :class="{
            'is-active': item.id === props.currentId,
            'is-deleting': props.deletingId === item.id,
          }"
        >
          <button
            class="conversation-item__main"
            type="button"
            :aria-current="item.id === props.currentId ? 'page' : undefined"
            @click="$emit('select', item.id)"
          >
            <span class="conversation-item__top">
              <span class="conversation-item__title">{{ item.title }}</span>
              <span
                v-if="item.pending_action_count > 0"
                class="conversation-item__badge"
                :title="`${item.pending_action_count} 个待确认操作`"
                :aria-label="`${item.pending_action_count} 个待确认操作`"
              >
                {{ item.pending_action_count }}
              </span>
            </span>
            <span class="conversation-item__meta">
              <span>{{ formatAssistantRelativeTime(item.updated_at) }}</span>
              <span v-if="item.message_count > 0">{{ item.message_count }} 条消息</span>
            </span>
            <span v-if="item.last_message_preview" class="conversation-item__preview">
              {{ item.last_message_preview }}
            </span>
          </button>

          <div class="conversation-item__actions">
            <button
              class="icon-button conversation-item__action"
              type="button"
              title="重命名对话"
              aria-label="重命名对话"
              @click.stop="$emit('rename', item)"
            >
              <AppIcon name="pencil" :size="14" />
            </button>
            <button
              class="icon-button conversation-item__action conversation-item__action--danger"
              type="button"
              title="删除对话"
              aria-label="删除对话"
              :disabled="props.deletingId === item.id"
              @click.stop="$emit('delete', item)"
            >
              <span v-if="props.deletingId === item.id" class="spinner conversation-item__spinner" />
              <AppIcon v-else name="trash" :size="14" />
            </button>
          </div>
        </li>
      </ul>
    </div>
  </aside>
</template>

<style scoped>
.conversation-list {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--color-surface-soft);
  border-right: 1px solid var(--color-border);
}

.conversation-list__head {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  gap: 10px;
  padding: 14px 12px 12px;
  border-bottom: 1px solid var(--color-border);
}

.conversation-list__heading {
  display: flex;
  gap: 7px;
  align-items: center;
  padding: 0 2px;
  color: var(--color-text);
  font-size: 13px;
  font-weight: 600;
}

.conversation-list__new {
  justify-content: center;
  width: 100%;
  height: 32px;
  font-size: 12px;
}

.conversation-list__body {
  flex: 1;
  min-height: 0;
  padding: 8px;
  overflow-y: auto;
}

.conversation-list__state,
.conversation-list__empty {
  display: flex;
  flex-direction: column;
  gap: 8px;
  align-items: center;
  justify-content: center;
  min-height: 180px;
  padding: 20px 14px;
  color: var(--color-text-muted);
  font-size: 12px;
  text-align: center;
}

.conversation-list__state {
  flex-direction: row;
  min-height: 120px;
}

.conversation-list__state--error {
  flex-direction: column;
  color: var(--color-danger);
}

.conversation-list__state--error p {
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.conversation-list__state--error .ghost-button {
  height: 28px;
  font-size: 12px;
}

.conversation-list__empty p {
  color: var(--color-text-secondary);
  font-size: 14px;
  font-weight: 500;
}

.conversation-list__empty span {
  font-size: 12px;
  line-height: 1.5;
}

.conversation-list__items {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.conversation-item {
  position: relative;
  display: flex;
  align-items: stretch;
  border: 1px solid transparent;
  border-radius: var(--radius-md);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast);
}

.conversation-item:hover {
  background: var(--color-surface-hover);
}

.conversation-item.is-active {
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.conversation-item.is-deleting {
  opacity: 0.65;
}

.conversation-item__main {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  padding: 9px 10px;
  color: inherit;
  text-align: left;
  cursor: pointer;
  background: transparent;
  border: 0;
}

.conversation-item__top {
  display: flex;
  gap: 6px;
  align-items: center;
  min-width: 0;
  padding-right: 46px;
}

.conversation-item__title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  color: var(--color-text);
  font-size: 14px;
  font-weight: 500;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.conversation-item.is-active .conversation-item__title {
  font-weight: 600;
}

.conversation-item__badge {
  display: inline-grid;
  flex: 0 0 auto;
  place-items: center;
  min-width: 17px;
  height: 17px;
  padding: 0 5px;
  color: var(--color-warning);
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  background: var(--color-warning-soft);
  border-radius: 999px;
}

.conversation-item__meta {
  display: flex;
  gap: 8px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 12px;
}

.conversation-item__meta span + span::before {
  margin-right: 8px;
  content: '·';
}

.conversation-item__preview {
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.45;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.conversation-item__actions {
  position: absolute;
  top: 6px;
  right: 6px;
  display: flex;
  gap: 2px;
  opacity: 0;
  transition: opacity var(--transition-fast);
}

.conversation-item:hover .conversation-item__actions,
.conversation-item:focus-within .conversation-item__actions {
  opacity: 1;
}

.conversation-item__action {
  width: 24px;
  height: 24px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
}

.conversation-item__action--danger:hover {
  color: var(--color-danger);
  border-color: var(--color-danger);
}

.conversation-item__spinner {
  width: 12px;
  height: 12px;
}

.conversation-list__back {
  display: none;
  height: 28px;
  margin-left: auto;
  font-size: 12px;
}

@container assistant (max-width: 820px) {
  .conversation-list__back { display: inline-flex; }
  .conversation-list { border-right: none; }
}

@media (hover: none) {
  .conversation-item__actions {
    opacity: 1;
  }
}
</style>
