<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import type { IconName } from '@/components/common/icons'
import type { ChatAction } from '@/types/assistant'
import {
  getActionButtonLabel,
  getActionButtonLoadingLabel,
  getActionButtons,
  getActionErrorText,
  getActionStatusLabel,
  getActionTypeLabel,
  readAttachTagPreview,
  readCreateKnowledgePointPreview,
  readCreateRelationPreview,
  readUpdateNotePreview,
  type ChatActionButton,
} from '@/utils/assistantActions'
import { computeLineDiff } from '@/utils/lineDiff'

const props = defineProps<{
  action: ChatAction
  busy?: boolean
  errorMessage?: string
  errorCode?: string | null
}>()

const emit = defineEmits<{
  apply: [actionId: string]
  reject: [actionId: string]
  undo: [actionId: string]
}>()

const previewOpen = ref(false)
const pendingButton = ref<ChatActionButton | null>(null)

watch(
  () => props.busy,
  (busy) => {
    if (!busy) pendingButton.value = null
  },
)

const typeLabel = computed(() => getActionTypeLabel(props.action.action_type))
const statusLabel = computed(() => getActionStatusLabel(props.action.status))
const buttons = computed(() => getActionButtons(props.action.status))
const isUpdateNote = computed(() => props.action.action_type === 'update_note')
const errorText = computed(() =>
  getActionErrorText(props.action, props.errorMessage),
)

const iconName = computed<IconName>(() => {
  switch (props.action.action_type) {
    case 'create_knowledge_point':
      return 'plus'
    case 'update_note':
      return 'notes'
    case 'create_relation':
      return 'link'
    case 'attach_tag':
      return 'tag'
    default:
      return 'sparkles'
  }
})

const knowledgePointPreview = computed(() =>
  props.action.action_type === 'create_knowledge_point'
    ? readCreateKnowledgePointPreview(props.action.preview)
    : null,
)

const updateNotePreview = computed(() =>
  isUpdateNote.value ? readUpdateNotePreview(props.action.preview) : null,
)

const lineDiff = computed(() => {
  const preview = updateNotePreview.value
  if (!preview) return null
  return computeLineDiff(preview.beforeContent, preview.afterContent)
})

const relationPreview = computed(() =>
  props.action.action_type === 'create_relation'
    ? readCreateRelationPreview(props.action.preview)
    : null,
)

const tagPreview = computed(() =>
  props.action.action_type === 'attach_tag'
    ? readAttachTagPreview(props.action.preview)
    : null,
)

const rawPreview = computed(() => {
  try {
    return JSON.stringify(props.action.preview ?? null, null, 2)
  } catch {
    return String(props.action.preview ?? '')
  }
})

function buttonClass(button: ChatActionButton): string[] {
  const classes = ['action-card__btn', `action-card__btn--${button}`]
  if (button === 'apply' && isUpdateNote.value) {
    classes.push('action-card__btn--danger')
  }
  return classes
}

function isButtonLoading(button: ChatActionButton): boolean {
  return Boolean(props.busy && pendingButton.value === button)
}

function buttonLabel(button: ChatActionButton): string {
  return isButtonLoading(button)
    ? getActionButtonLoadingLabel(button)
    : getActionButtonLabel(button)
}

function onButtonClick(button: ChatActionButton) {
  if (props.busy) return
  pendingButton.value = button
  if (button === 'apply') emit('apply', props.action.id)
  else if (button === 'reject') emit('reject', props.action.id)
  else emit('undo', props.action.id)
}
</script>

<template>
  <article
    class="action-card"
    :class="[`action-card--${props.action.status}`, { 'is-busy': props.busy }]"
    :aria-busy="props.busy ? 'true' : undefined"
  >
    <header class="action-card__head">
      <div class="action-card__meta">
        <span class="action-card__type">
          <AppIcon :name="iconName" :size="13" />
          <span>{{ typeLabel }}</span>
        </span>
        <span class="action-card__status" :class="`action-card__status--${props.action.status}`">
          {{ statusLabel }}
        </span>
      </div>
      <h4 class="action-card__title">{{ props.action.title }}</h4>
    </header>

    <div class="action-card__toggle-row">
      <button
        type="button"
        class="action-card__toggle"
        :aria-expanded="previewOpen"
        @click="previewOpen = !previewOpen"
      >
        <AppIcon
          name="chevron-right"
          :size="13"
          class="action-card__toggle-icon"
          :class="{ 'is-open': previewOpen }"
        />
        <span>{{ previewOpen ? '收起预览' : '查看预览' }}</span>
      </button>
      <span
        v-if="isUpdateNote && props.action.status === 'pending'"
        class="action-card__overwrite-hint"
      >
        将覆盖现有笔记内容
      </span>
    </div>

    <div
      v-if="previewOpen"
      class="action-card__preview"
      :class="{ 'action-card__preview--danger': isUpdateNote }"
    >
      <template v-if="knowledgePointPreview">
        <dl class="action-card__fields">
          <div class="action-card__field">
            <dt>课程</dt>
            <dd>{{ knowledgePointPreview.courseName }}</dd>
          </div>
          <div class="action-card__field">
            <dt>父知识点</dt>
            <dd>{{ knowledgePointPreview.parentTitle || '顶层知识点' }}</dd>
          </div>
          <div class="action-card__field">
            <dt>标题</dt>
            <dd>{{ knowledgePointPreview.title || '（未命名）' }}</dd>
          </div>
          <div class="action-card__field">
            <dt>描述</dt>
            <dd>{{ knowledgePointPreview.description || '（无描述）' }}</dd>
          </div>
        </dl>
      </template>

      <template v-else-if="updateNotePreview && lineDiff">
        <p
          v-if="props.action.status === 'pending'"
          class="action-card__overwrite-warning"
          role="note"
        >
          <AppIcon name="alert" :size="13" />
          <span>将覆盖现有笔记内容</span>
        </p>

        <div class="action-card__title-change">
          <span class="action-card__field-label">标题</span>
          <template v-if="updateNotePreview.titleChanged">
            <span class="action-card__title-before">
              {{ updateNotePreview.beforeTitle || '（无标题）' }}
            </span>
            <AppIcon name="arrow-right" :size="12" />
            <span class="action-card__title-after">
              {{ updateNotePreview.afterTitle || '（无标题）' }}
            </span>
          </template>
          <span v-else class="action-card__title-same">
            {{ updateNotePreview.afterTitle || '（无标题）' }}（未修改）
          </span>
        </div>

        <div
          v-if="lineDiff.mode === 'lcs'"
          class="action-card__diff"
          role="group"
          aria-label="正文行级差异"
        >
          <p v-if="lineDiff.entries.length === 0" class="action-card__diff-empty">
            正文未修改
          </p>
          <div
            v-for="(entry, index) in lineDiff.entries"
            :key="`${index}-${entry.kind}`"
            class="diff-line"
            :class="`diff-line--${entry.kind}`"
          >
            <span class="diff-line__number">{{ entry.oldLine ?? '' }}</span>
            <span class="diff-line__number">{{ entry.newLine ?? '' }}</span>
            <span class="diff-line__mark" aria-hidden="true">
              {{ entry.kind === 'added' ? '+' : entry.kind === 'removed' ? '-' : ' ' }}
            </span>
            <code class="diff-line__content">{{ entry.content || ' ' }}</code>
          </div>
        </div>

        <div v-else class="action-card__fallback">
          <p class="action-card__fallback-note">
            文本较长，已回退为前后并排预览{{ lineDiff.truncated ? '（已截断）' : '' }}
          </p>
          <div class="action-card__fallback-grid">
            <section class="action-card__fallback-col action-card__fallback-col--before">
              <h5>修改前</h5>
              <pre class="action-card__fallback-code"><code>{{ lineDiff.fallbackBefore.length > 0 ? lineDiff.fallbackBefore.join('\n') : '（空内容）' }}</code></pre>
            </section>
            <section class="action-card__fallback-col action-card__fallback-col--after">
              <h5>修改后</h5>
              <pre class="action-card__fallback-code"><code>{{ lineDiff.fallbackAfter.length > 0 ? lineDiff.fallbackAfter.join('\n') : '（空内容）' }}</code></pre>
            </section>
          </div>
        </div>
      </template>

      <template v-else-if="relationPreview">
        <dl class="action-card__fields">
          <div class="action-card__field">
            <dt>源知识点</dt>
            <dd>{{ relationPreview.sourceTitle }}</dd>
          </div>
          <div class="action-card__field">
            <dt>关联类型</dt>
            <dd>{{ relationPreview.relationLabel }}</dd>
          </div>
          <div class="action-card__field">
            <dt>目标知识点</dt>
            <dd>{{ relationPreview.targetTitle }}</dd>
          </div>
          <div class="action-card__field">
            <dt>描述</dt>
            <dd>{{ relationPreview.description || '（无描述）' }}</dd>
          </div>
        </dl>
        <p class="action-card__relation-flow" aria-label="关联方向">
          <span>{{ relationPreview.sourceTitle }}</span>
          <AppIcon name="arrow-right" :size="12" />
          <span>{{ relationPreview.relationLabel }}</span>
          <AppIcon name="arrow-right" :size="12" />
          <span>{{ relationPreview.targetTitle }}</span>
        </p>
      </template>

      <template v-else-if="tagPreview">
        <dl class="action-card__fields">
          <div class="action-card__field">
            <dt>笔记</dt>
            <dd>{{ tagPreview.noteTitle }}</dd>
          </div>
          <div class="action-card__field">
            <dt>标签名</dt>
            <dd>{{ tagPreview.tagName }}</dd>
          </div>
        </dl>
        <p v-if="tagPreview.tagWillBeCreated" class="action-card__new-tag-hint" role="note">
          应用时将新建标签「{{ tagPreview.tagName }}」
        </p>
      </template>

      <pre v-else class="action-card__raw"><code>{{ rawPreview }}</code></pre>
    </div>

    <p v-if="errorText" class="action-card__error" role="alert">
      <AppIcon name="alert" :size="13" class="action-card__error-icon" />
      <span class="action-card__error-text">{{ errorText }}</span>
      <code v-if="props.errorCode" class="action-card__error-code">{{ props.errorCode }}</code>
    </p>

    <footer v-if="buttons.length > 0" class="action-card__actions">
      <button
        v-for="button in buttons"
        :key="button"
        type="button"
        :class="buttonClass(button)"
        :disabled="props.busy"
        :aria-busy="isButtonLoading(button) ? 'true' : undefined"
        @click="onButtonClick(button)"
      >
        <span v-if="isButtonLoading(button)" class="spinner action-card__spinner" aria-hidden="true" />
        <AppIcon v-else-if="button === 'apply'" name="check" :size="13" />
        <AppIcon v-else-if="button === 'reject'" name="x" :size="13" />
        <AppIcon v-else name="undo" :size="13" />
        <span>{{ buttonLabel(button) }}</span>
      </button>
    </footer>
  </article>
</template>

<style scoped>
.action-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 11px 12px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  box-shadow: var(--shadow-sm);
}

.action-card--pending {
  border-left: 3px solid var(--color-accent);
}

.action-card--applied {
  border-left: 3px solid var(--color-success);
}

.action-card--rejected,
.action-card--undone {
  border-left: 3px solid var(--color-border-strong);
}

.action-card--failed {
  border-left: 3px solid var(--color-danger);
}

.action-card__head {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.action-card__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
  justify-content: space-between;
}

.action-card__type {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  color: var(--color-accent);
  font-size: 11px;
  font-weight: 600;
}

.action-card__status {
  display: inline-flex;
  align-items: center;
  padding: 1px 8px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 18px;
  white-space: nowrap;
  border: 1px solid transparent;
  border-radius: 999px;
}

.action-card__status--pending {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border-color: var(--color-warning);
}

.action-card__status--applied {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.action-card__status--rejected,
.action-card__status--undone {
  color: var(--color-text-muted);
  background: var(--color-surface-soft);
  border-color: var(--color-border);
}

.action-card__status--failed {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.action-card__title {
  margin: 0;
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 600;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.action-card__toggle-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 10px;
  align-items: center;
  justify-content: space-between;
}

.action-card__toggle {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  padding: 0;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  cursor: pointer;
  background: transparent;
  border: 0;
}

.action-card__toggle:hover {
  color: var(--color-accent);
}

.action-card__toggle-icon {
  transition: transform var(--transition-fast);
}

.action-card__toggle-icon.is-open {
  transform: rotate(90deg);
}

.action-card__overwrite-hint {
  color: var(--color-danger);
  font-size: 11px;
  font-weight: 500;
}

.action-card__preview {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 9px 10px;
  background: var(--color-bg);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.action-card__preview--danger {
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.action-card__fields {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
}

.action-card__field {
  display: grid;
  grid-template-columns: 70px minmax(0, 1fr);
  gap: 8px;
  font-size: 11.5px;
  line-height: 1.55;
}

.action-card__field dt {
  color: var(--color-text-muted);
}

.action-card__field dd {
  margin: 0;
  color: var(--color-text);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.action-card__overwrite-warning {
  display: flex;
  gap: 5px;
  align-items: flex-start;
  margin: 0;
  padding: 5px 8px;
  color: var(--color-danger);
  font-size: 11.5px;
  font-weight: 600;
  line-height: 1.5;
  background: var(--color-surface);
  border: 1px solid var(--color-danger);
  border-radius: var(--radius-sm);
}

.action-card__overwrite-warning svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.action-card__title-change {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 7px;
  align-items: center;
  font-size: 11.5px;
  line-height: 1.5;
}

.action-card__field-label {
  color: var(--color-text-muted);
}

.action-card__title-before {
  color: var(--color-danger);
  text-decoration: line-through;
  overflow-wrap: anywhere;
}

.action-card__title-after {
  color: var(--color-success);
  font-weight: 600;
  overflow-wrap: anywhere;
}

.action-card__title-same {
  color: var(--color-text-secondary);
  overflow-wrap: anywhere;
}

.action-card__diff {
  max-height: 320px;
  overflow: auto;
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.action-card__diff-empty {
  margin: 0;
  padding: 8px 10px;
  color: var(--color-text-muted);
  font-family: inherit;
  font-size: 11.5px;
}

.diff-line {
  display: grid;
  grid-template-columns: 34px 34px 16px minmax(0, 1fr);
  gap: 0;
  align-items: stretch;
  min-width: max-content;
  padding-right: 10px;
  border-bottom: 1px solid var(--color-border);
}

.diff-line:last-child {
  border-bottom: 0;
}

.diff-line__number {
  padding: 1px 4px;
  color: var(--color-text-muted);
  font-size: 10.5px;
  text-align: right;
  user-select: none;
  background: var(--color-surface-soft);
  border-right: 1px solid var(--color-border);
}

.diff-line__mark {
  padding: 1px 0;
  color: var(--color-text-muted);
  text-align: center;
  user-select: none;
}

.diff-line__content {
  padding: 1px 6px;
  color: var(--color-text);
  font-family: inherit;
  white-space: pre;
}

.diff-line--removed {
  background: var(--color-danger-soft);
}

.diff-line--removed .diff-line__content,
.diff-line--removed .diff-line__mark {
  color: var(--color-danger);
}

.diff-line--added {
  background: var(--color-success-soft);
}

.diff-line--added .diff-line__content,
.diff-line--added .diff-line__mark {
  color: var(--color-success);
}

.action-card__fallback {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.action-card__fallback-note {
  margin: 0;
  color: var(--color-danger);
  font-size: 11px;
}

.action-card__fallback-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
  min-width: 0;
}

.action-card__fallback-col {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.action-card__fallback-col h5 {
  margin: 0;
  color: var(--color-text-secondary);
  font-size: 11px;
  font-weight: 600;
}

.action-card__fallback-code {
  max-height: 220px;
  margin: 0;
  padding: 7px 8px;
  overflow: auto;
  color: var(--color-text);
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: 1.55;
  white-space: pre;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.action-card__fallback-col--after .action-card__fallback-code {
  border-color: var(--color-success);
}

.action-card__relation-flow {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  align-items: center;
  margin: 0;
  padding: 6px 8px;
  color: var(--color-text-secondary);
  font-size: 11px;
  line-height: 1.5;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  overflow-wrap: anywhere;
}

.action-card__new-tag-hint {
  margin: 0;
  color: var(--color-accent);
  font-size: 11px;
}

.action-card__raw {
  max-height: 220px;
  margin: 0;
  padding: 7px 8px;
  overflow: auto;
  color: var(--color-text-secondary);
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: 1.5;
  white-space: pre-wrap;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.action-card__error {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 7px;
  align-items: flex-start;
  margin: 0;
  padding: 6px 8px;
  color: var(--color-danger);
  font-size: 11.5px;
  line-height: 1.5;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.action-card__error-icon {
  flex: 0 0 auto;
  margin-top: 2px;
}

.action-card__error-text {
  flex: 1 1 160px;
  min-width: 0;
  overflow-wrap: anywhere;
}

.action-card__error-code {
  flex: 0 0 auto;
  padding: 0 5px;
  color: inherit;
  font-family: var(--font-mono);
  font-size: 10px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 4px;
}

.action-card__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  justify-content: flex-end;
}

.action-card__btn {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  justify-content: center;
  height: 28px;
  padding: 0 11px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.action-card__btn:hover:not(:disabled) {
  color: var(--color-text);
  background: var(--color-surface-hover);
  border-color: var(--color-border-strong);
}

.action-card__btn:disabled {
  cursor: not-allowed;
  opacity: 0.55;
}

.action-card__btn--apply {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.action-card__btn--apply:hover:not(:disabled) {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent);
}

.action-card__btn--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.action-card__btn--danger:hover:not(:disabled) {
  color: var(--color-surface);
  background: var(--color-danger);
  border-color: var(--color-danger);
}

.action-card__btn--reject:hover:not(:disabled) {
  color: var(--color-danger);
  border-color: var(--color-danger);
}

.action-card__spinner {
  width: 12px;
  height: 12px;
}

@container chat (max-width: 560px) {
  .action-card__field {
    grid-template-columns: 60px minmax(0, 1fr);
  }

  .action-card__fallback-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .action-card__actions {
    justify-content: stretch;
  }

  .action-card__btn {
    flex: 1 1 88px;
  }
}
</style>
