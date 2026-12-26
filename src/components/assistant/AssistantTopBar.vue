<script setup lang="ts">
import { computed } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import AssistantProviderSelect from '@/components/assistant/AssistantProviderSelect.vue'
import type { ChatMode, MentionNoteStatus } from '@/types/assistant'
import type { InferenceProvider } from '@/types/rag'

const props = defineProps<{
  title: string
  mode: ChatMode
  canUseAgent: boolean
  agentDisabledReason?: string
  agentHint?: string
  providers: InferenceProvider[]
  selectedProviderId: string | null
  providersLoading?: boolean
  savingProvider?: boolean
  topic?: string
  contextKnowledgePointId?: string | null
  targetNoteTitle?: string
  targetNoteStatus?: MentionNoteStatus
  targetNoteRecent?: boolean
}>()

const targetInvalid = computed(
  () =>
    Boolean(props.targetNoteTitle) &&
    (props.targetNoteStatus ?? 'available') !== 'available',
)
const targetLabel = computed(() =>
  props.targetNoteRecent ? '最近整理目标：' : '整理目标：',
)
const targetStatusNote = computed(() => {
  if (!targetInvalid.value) return ''
  return props.targetNoteStatus === 'trashed' ? '（已移入回收站）' : '（笔记已删除）'
})
const targetTitleAttr = computed(() =>
  props.targetNoteTitle
    ? `${targetLabel.value}@${props.targetNoteTitle}${targetStatusNote.value}`
    : '',
)

defineEmits<{
  'toggle-conversations': []
  'mode-change': [mode: ChatMode]
  'provider-change': [providerId: string]
}>()
</script>

<template>
  <header class="assistant-topbar">
    <div class="assistant-topbar__left">
      <button
        class="icon-button assistant-topbar__mobile-toggle"
        type="button"
        title="会话列表"
        aria-label="显示会话列表"
        @click="$emit('toggle-conversations')"
      >
        <AppIcon name="panel-left" :size="18" />
      </button>
      <div class="assistant-topbar__title-wrap">
        <h1 class="assistant-topbar__title" :title="props.title">{{ props.title }}</h1>
        <span
          v-if="props.contextKnowledgePointId"
          class="assistant-topbar__context"
          :title="props.topic || '已带入当前知识点'"
        >
          <AppIcon name="link" :size="12" />
          <span>{{ props.topic || '已带入当前知识点' }}</span>
        </span>
        <span
          v-if="props.targetNoteTitle && (props.targetNoteRecent || targetInvalid)"
          class="assistant-topbar__target"
          :class="{ 'is-invalid': targetInvalid }"
          :title="targetTitleAttr"
        >
          <AppIcon :name="targetInvalid ? 'alert' : 'sparkles'" :size="12" />
          <span class="assistant-topbar__target-text">
            {{ targetLabel }}@{{ props.targetNoteTitle }}
          </span>
          <span v-if="targetInvalid" class="assistant-topbar__target-status">已失效</span>
        </span>
      </div>
    </div>

    <div class="assistant-topbar__right">
      <div class="mode-switch" role="group" aria-label="对话模式">
        <button
          type="button"
          class="mode-switch__btn"
          :class="{ 'is-active': props.mode === 'qa' }"
          :aria-pressed="props.mode === 'qa'"
          @click="$emit('mode-change', 'qa')"
        >
          问答
        </button>
        <button
          type="button"
          class="mode-switch__btn"
          :class="{ 'is-active': props.mode === 'agent' }"
          :aria-pressed="props.mode === 'agent'"
          :disabled="!props.canUseAgent"
          :title="props.agentDisabledReason || '整理当前笔记与知识点'"
          @click="$emit('mode-change', 'agent')"
        >
          整理
        </button>
      </div>

      <AssistantProviderSelect
        :model-value="props.selectedProviderId"
        :providers="props.providers"
        :loading="props.providersLoading"
        :saving="props.savingProvider"
        @update:model-value="$emit('provider-change', $event)"
      />
    </div>

    <p v-if="props.agentHint" class="assistant-topbar__hint" role="note">
      <AppIcon name="alert" :size="13" />
      <span>{{ props.agentHint }}</span>
    </p>
  </header>
</template>

<style scoped>
.assistant-topbar {
  display: flex;
  flex: 0 0 auto;
  flex-wrap: wrap;
  gap: 10px 14px;
  align-items: center;
  justify-content: space-between;
  padding: 12px 18px;
  background: var(--color-surface);
  border-bottom: 1px solid var(--color-border);
}

.assistant-topbar__left {
  display: flex;
  flex: 1 1 180px;
  gap: 8px;
  align-items: center;
  min-width: 0;
}

.assistant-topbar__mobile-toggle {
  display: none;
  flex: 0 0 auto;
  width: 30px;
  height: 30px;
}

.assistant-topbar__title-wrap {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.assistant-topbar__title {
  margin: 0;
  overflow: hidden;
  color: var(--color-text);
  font-size: 14px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.assistant-topbar__context span { overflow: hidden; text-overflow: ellipsis; }
.assistant-topbar__context {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  width: fit-content;
  max-width: 100%;
  color: var(--color-accent);
  font-size: 12px;
  white-space: nowrap;
}

.assistant-topbar__target {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  width: fit-content;
  max-width: 100%;
  color: var(--color-text-secondary);
  font-size: 12px;
  white-space: nowrap;
}

.assistant-topbar__target-text {
  overflow: hidden;
  text-overflow: ellipsis;
}

.assistant-topbar__target.is-invalid {
  color: var(--color-danger);
}

.assistant-topbar__target-status {
  flex: 0 0 auto;
  padding: 0 5px;
  font-size: 10.5px;
  line-height: 1.5;
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger);
  border-radius: 4px;
}

.assistant-topbar__right {
  display: flex;
  flex: 0 0 auto;
  min-width: 0;
  max-width: 100%;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  justify-content: flex-end;
}

.mode-switch {
  display: inline-flex;
  gap: 2px;
  padding: 3px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.mode-switch__btn {
  height: 26px;
  padding: 0 11px;
  color: var(--color-text-secondary);
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.mode-switch__btn:hover:not(:disabled) {
  color: var(--color-text);
}

.mode-switch__btn.is-active {
  color: var(--color-text);
  background: var(--color-surface);
  border-color: var(--color-border);
  box-shadow: var(--shadow-sm);
}

.mode-switch__btn:disabled {
  cursor: not-allowed;
  opacity: 0.45;
}

.assistant-topbar__hint {
  display: flex;
  flex: 1 1 100%;
  gap: 5px;
  align-items: center;
  margin: 0;
  color: var(--color-warning);
  font-size: 11px;
  line-height: 1.5;
}

@container assistant (max-width: 820px) {
  .assistant-topbar__mobile-toggle {
    display: grid;
  }
}

@container chat (max-width: 620px) {
  .assistant-topbar {
    padding: 10px 12px;
  }

  .assistant-topbar__right {
    flex: 1 1 100%;
    justify-content: space-between;
  }
}
</style>
