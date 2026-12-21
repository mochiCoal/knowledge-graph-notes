<script setup lang="ts">
import { computed } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import type { CardDiagnostic, PreviewNoteCard } from '@/types/review'
import {
  formatReviewDiagnostic,
  isSelectionCardPreviewConfirmable,
  type ReviewCardTemplateKind,
} from '@/utils/review'
import { renderMarkdown } from '@/utils/markdown'

const props = withDefaults(
  defineProps<{
    open: boolean
    kind: ReviewCardTemplateKind
    front: string
    cards: PreviewNoteCard[]
    diagnostics: CardDiagnostic[]
    loading: boolean
    error: string
    busy?: boolean
  }>(),
  {
    busy: false,
  },
)

const emit = defineEmits<{
  'update:front': [value: string]
  cancel: []
  retry: []
  confirm: []
}>()

const title = computed(() => (props.kind === 'basic' ? '问答卡预览' : '挖空卡预览'))
const frontModel = computed({
  get: () => props.front,
  set: (value: string) => emit('update:front', value),
})
const confirmable = computed(() =>
  !props.loading &&
  !props.error &&
  isSelectionCardPreviewConfirmable(props.cards.length, props.diagnostics),
)
const confirmLabel = computed(() => {
  const count = props.cards.length
  return count > 0 ? `确认插入 ${count} 张卡` : '确认插入'
})

function requestCancel(): void {
  if (props.busy) return
  emit('cancel')
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="560" @close="requestCancel">
    <div class="card-preview-dialog">
      <p class="card-preview-dialog__hint">
        选中的原文会保留在笔记中，确认后只插入下方预览的卡片。
      </p>

      <label v-if="kind === 'basic'" class="front-field">
        <span class="front-field__label">问题（卡片正面）</span>
        <input
          v-model="frontModel"
          class="front-field__input"
          type="text"
          maxlength="200"
          placeholder="输入问题，例如：什么是事务隔离？"
          aria-label="问答卡问题"
        />
      </label>

      <section class="preview-block" aria-label="卡片预览">
        <div class="preview-block__title">卡片预览</div>

        <div v-if="loading" class="preview-state" role="status">
          <span class="spinner" />
          <span>正在解析预览…</span>
        </div>

        <div v-else-if="error" class="preview-error" role="alert">
          <span>{{ error }}</span>
          <button type="button" class="preview-retry" @click="emit('retry')">重试</button>
        </div>

        <p v-else-if="cards.length === 0" class="preview-empty">
          当前选区无法生成有效复习卡，请调整选区或问题后重试。
        </p>

        <ol v-else class="preview-cards">
          <li
            v-for="(card, index) in cards"
            :key="`${card.block_index}-${card.kind}-${card.cloze_index}-${index}`"
            class="preview-card"
          >
            <div class="preview-card__head">
              <span class="preview-card__index">卡 {{ index + 1 }}</span>
              <span class="preview-card__kind">
                {{ card.kind === 'cloze' ? '挖空' : '问答' }}
              </span>
            </div>
            <div class="preview-card__row">
              <span class="preview-card__label">正面</span>
              <div
                class="markdown-body preview-card__content"
                v-html="renderMarkdown(card.front_md)"
              />
            </div>
            <div class="preview-card__row">
              <span class="preview-card__label">背面</span>
              <div
                class="markdown-body preview-card__content"
                v-html="renderMarkdown(card.back_md)"
              />
            </div>
          </li>
        </ol>

        <ul v-if="diagnostics.length" class="preview-diagnostics">
          <li
            v-for="(diagnostic, index) in diagnostics"
            :key="`${diagnostic.line}-${diagnostic.column}-${index}`"
            class="preview-diagnostics__item"
            :class="`preview-diagnostics__item--${diagnostic.severity}`"
          >
            {{ formatReviewDiagnostic(diagnostic) }}
          </li>
        </ul>
      </section>
    </div>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="busy" @click="requestCancel">
        取消
      </button>
      <button
        type="button"
        class="primary-button"
        :disabled="!confirmable || busy"
        @click="emit('confirm')"
      >
        {{ busy ? '处理中…' : confirmLabel }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.card-preview-dialog {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.card-preview-dialog__hint {
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.65;
}

.front-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.front-field__label {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.front-field__input {
  height: 34px;
  padding: 0 10px;
  color: var(--color-text);
  font-size: 12.5px;
  background: var(--color-bg);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  outline: none;
}

.front-field__input:focus {
  border-color: var(--color-accent-border);
  box-shadow: 0 0 0 2px var(--color-accent-soft);
}

.preview-block {
  padding: 11px 12px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.preview-block__title {
  margin-bottom: 9px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.preview-state {
  display: flex;
  gap: 6px;
  align-items: center;
  padding: 4px 0;
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.preview-state .spinner {
  width: 12px;
  height: 12px;
  border-width: 1.5px;
}

.preview-error {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
  color: var(--color-danger);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.preview-retry {
  flex: 0 0 auto;
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 11.5px;
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 2px;
  background: none;
  border: none;
}

.preview-empty {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.6;
}

.preview-cards {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0;
  margin: 0;
  list-style: none;
}

.preview-card {
  padding: 9px 10px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.preview-card__head {
  display: flex;
  gap: 6px;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 7px;
}

.preview-card__index {
  color: var(--color-text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.preview-card__kind {
  padding: 1px 6px;
  color: var(--color-accent-strong);
  font-size: 10px;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.preview-card__row {
  display: flex;
  gap: 8px;
  align-items: flex-start;
}

.preview-card__row + .preview-card__row {
  margin-top: 6px;
  padding-top: 6px;
  border-top: 1px dashed var(--color-border);
}

.preview-card__label {
  flex: 0 0 auto;
  padding-top: 2px;
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.preview-card__content {
  flex: 1;
  min-width: 0;
  color: var(--color-text);
  font-size: 12px;
  line-height: 1.65;
  overflow-wrap: anywhere;
}

.preview-card__content :deep(p) {
  margin: 0;
}

.preview-card__content :deep(p + p) {
  margin-top: 6px;
}

.preview-diagnostics {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 0;
  margin: 9px 0 0;
  list-style: none;
}

.preview-diagnostics__item {
  color: var(--color-warning);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.preview-diagnostics__item--error {
  color: var(--color-danger);
}
</style>
