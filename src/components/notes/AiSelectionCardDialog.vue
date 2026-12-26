<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import { useAiCardsStore } from '@/stores/aiCards'
import { useNotesStore } from '@/stores/notes'
import type {
  AiCardCandidateDraft,
  AiCardDialogSession,
  AiCardKind,
  ApplyAiCardProposalResult,
} from '@/types/aiCards'
import { sha256Hex } from '@/utils/hash'
import { renderMarkdown } from '@/utils/markdown'
import {
  AI_CARD_CONFLICT_MESSAGE,
  AI_CARD_COUNT_OPTIONS,
  AI_CARD_DEFAULT_COUNT,
  evaluateAiCardDrafts,
  getAiCardDuplicateLabel,
  toAiCardCandidateDraft,
} from '@/utils/aiCards'
import { formatReviewDiagnostic } from '@/utils/review'

const props = defineProps<{
  open: boolean
  session: AiCardDialogSession | null
}>()

const emit = defineEmits<{
  close: []
  applied: [result: ApplyAiCardProposalResult]
  manual: [kind: AiCardKind]
  'open-settings': []
}>()

const aiCards = useAiCardsStore()
const notes = useNotesStore()

const kind = ref<AiCardKind>('basic')
const requestedCount = ref<number>(AI_CARD_DEFAULT_COUNT)
const candidates = ref<AiCardCandidateDraft[]>([])
const applying = ref(false)
const submitting = ref(false)
const closing = ref(false)

const clozeFieldLabel = '挖空文本（需保留一个 {{c1::...}} 标记）'

const providerModel = computed({
  get: () => aiCards.selectedProviderId ?? '',
  set: (value: string) => {
    aiCards.setSelectedProvider(value || null)
  },
})

const validation = computed(() => evaluateAiCardDrafts(candidates.value))
const selectedCount = computed(() => validation.value.selectedCount)
const phase = computed(() => aiCards.phase)
const isGenerating = computed(() => aiCards.isGenerating || submitting.value)
const showConfigLoading = computed(
  () => aiCards.configLoading && !aiCards.configLoaded && phase.value === 'idle',
)
const blockReason = computed(() => aiCards.providerBlockReason)
const errorMessage = computed(() => aiCards.error?.message ?? 'AI 制卡失败，请稍后重试')
const candidateBusy = computed(() => applying.value || closing.value || aiCards.applyBusy)
const configDisabled = computed(
  () => candidateBusy.value || isGenerating.value || phase.value === 'ready',
)
const canInsert = computed(
  () =>
    phase.value === 'ready' &&
    selectedCount.value > 0 &&
    !validation.value.hasBlockingErrors &&
    !candidateBusy.value,
)
const insertLabel = computed(() => `插入选中的 ${selectedCount.value} 张卡片`)
const selectionCharCount = computed(() =>
  props.session ? Array.from(props.session.selectedText).length : 0,
)
const providerOptions = computed(() => aiCards.eligibleProviders)

watch(
  () => props.open,
  (open) => {
    if (!open) return
    applying.value = false
    submitting.value = false
    closing.value = false
    kind.value = 'basic'
    requestedCount.value = AI_CARD_DEFAULT_COUNT
    candidates.value = []
    aiCards.resetSession()
    void aiCards.ensureListeners().catch(() => {})
    void aiCards.loadChatConfig()
  },
  { immediate: true },
)

watch(
  () => aiCards.proposal,
  (next, previous) => {
    if (!next) {
      candidates.value = []
      return
    }
    if (next.status === 'pending' && next.id !== previous?.id) {
      candidates.value = next.candidates.map(toAiCardCandidateDraft)
    }
  },
  { immediate: true },
)

function candidateErrors(index: number): string[] {
  return validation.value.errorsByIndex[index] ?? []
}

function candidatePreview(candidate: AiCardCandidateDraft) {
  return (
    validation.value.previews[candidate.index] ?? {
      frontMd: candidate.frontMd,
      backMd: candidate.backMd,
    }
  )
}

function duplicateLabel(candidate: AiCardCandidateDraft): string | null {
  return getAiCardDuplicateLabel(candidate)
}

function onCandidateEdited(): void {
  aiCards.clearApplyError()
}

function onCandidateFieldInput(
  candidate: AiCardCandidateDraft,
  field: 'front' | 'back' | 'text',
  event: Event,
): void {
  const target = event.target as HTMLInputElement | HTMLTextAreaElement | null
  candidate[field] = target?.value ?? ''
  onCandidateEdited()
}

function onCandidateCheckedChange(candidate: AiCardCandidateDraft, event: Event): void {
  const target = event.target as HTMLInputElement | null
  candidate.checked = target?.checked === true
  onCandidateEdited()
}

function onCountChange(event: Event): void {
  const target = event.target as HTMLSelectElement | null
  const value = Number(target?.value)
  if ((AI_CARD_COUNT_OPTIONS as readonly number[]).includes(value)) {
    requestedCount.value = value
  }
}

function onProviderChange(event: Event): void {
  const target = event.target as HTMLSelectElement | null
  providerModel.value = target?.value ?? ''
}

function rejectCandidate(index: number): void {
  if (candidateBusy.value) return
  candidates.value = candidates.value.filter((candidate) => candidate.index !== index)
  aiCards.clearApplyError()
}

async function startGenerationWithHash(baseContentHash: string): Promise<void> {
  const session = props.session
  if (!session) return
  await aiCards.startGeneration({
    noteId: session.noteId,
    selectionStart: session.selectionStart,
    selectionEnd: session.selectionEnd,
    selectedText: session.selectedText,
    baseContentHash,
    cardKind: kind.value,
    requestedCount: Number(requestedCount.value),
    providerId: aiCards.selectedProviderId,
  })
}

async function handleStart(): Promise<void> {
  if (!props.session || submitting.value || !aiCards.canStart) return
  submitting.value = true
  aiCards.clearApplyError()
  try {
    await startGenerationWithHash(props.session.baseContentHash)
  } finally {
    submitting.value = false
  }
}

async function handleRegenerate(): Promise<void> {
  const session = props.session
  if (!session || submitting.value || !aiCards.canStart) return
  submitting.value = true
  aiCards.clearApplyError()
  try {
    const target = notes.note
    if (!target || target.id !== session.noteId) {
      aiCards.setSelectedFailure({
        code: 'AI_CARD_SELECTION_INVALID',
        message: '笔记已切换，请重新打开 AI 制卡弹窗',
      })
      return
    }
    const saved = await notes.flushSave()
    if (!saved) {
      aiCards.setSelectedFailure({
        code: null,
        message: '当前笔记保存失败，请稍后重试',
      })
      return
    }
    if (!notes.note || notes.note.id !== session.noteId) {
      aiCards.setSelectedFailure({
        code: 'AI_CARD_SELECTION_INVALID',
        message: '笔记已切换，请重新打开 AI 制卡弹窗',
      })
      return
    }
    await startGenerationWithHash(sha256Hex(notes.note.content))
  } finally {
    submitting.value = false
  }
}

async function handleCancelGeneration(): Promise<void> {
  if (!aiCards.canCancelGeneration) return
  await aiCards.cancelGeneration()
}

async function handleCancelClose(): Promise<void> {
  if (applying.value || closing.value || aiCards.applyBusy) return
  closing.value = true
  try {
    await aiCards.closeSession()
    emit('close')
  } finally {
    closing.value = false
  }
}

function handleModalClose(): void {
  if (applying.value || closing.value || aiCards.applyBusy) return
  void handleCancelClose()
}

async function chooseManual(): Promise<void> {
  if (applying.value || closing.value || aiCards.applyBusy) return
  closing.value = true
  const manualKind = kind.value
  try {
    await aiCards.closeSession()
    emit('manual', manualKind)
  } finally {
    closing.value = false
  }
}

async function openSettings(): Promise<void> {
  if (applying.value || closing.value || aiCards.applyBusy) return
  closing.value = true
  try {
    await aiCards.closeSession()
    emit('open-settings')
  } finally {
    closing.value = false
  }
}

async function handleInsert(): Promise<void> {
  if (!props.session || !canInsert.value || applying.value || aiCards.applyBusy) return
  const currentProposal = aiCards.proposal
  if (!currentProposal) return

  applying.value = true
  aiCards.clearApplyError()
  try {
    const session = props.session
    const target = notes.note
    if (!target || target.id !== session.noteId) {
      aiCards.setApplyError('笔记已切换，请重新打开 AI 制卡弹窗')
      return
    }
    const saved = await notes.flushSave()
    if (!saved) {
      aiCards.setApplyError('当前笔记保存失败，请稍后重试')
      return
    }
    if (notes.note?.id !== session.noteId) {
      aiCards.setApplyError('笔记已切换，请重新打开 AI 制卡弹窗')
      return
    }
    const selections = validation.value.selections
    if (selections.length === 0 || validation.value.hasBlockingErrors) return
    const result = await aiCards.applyProposal(currentProposal.id, selections)
    if (result) emit('applied', result)
  } finally {
    applying.value = false
  }
}
</script>

<template>
  <BaseModal
    :open="open"
    title="AI 选文制卡"
    :width="720"
    @close="handleModalClose"
  >
    <div class="ai-card-dialog">
      <section v-if="session" class="ai-selection-summary" aria-label="选中文字">
        <div class="ai-selection-summary__head">
          <div class="ai-selection-summary__meta">
            <span class="ai-selection-summary__label">当前选区</span>
            <span class="ai-selection-summary__title">
              {{ session.noteTitle || '未命名笔记' }}
            </span>
          </div>
          <span class="ai-selection-summary__count">{{ selectionCharCount }} 字</span>
        </div>
        <details class="ai-selection-summary__details">
          <summary>查看选中的文字</summary>
          <pre class="ai-selection-summary__text">{{ session.selectedText }}</pre>
        </details>
      </section>

      <section class="ai-config" aria-label="生成设置">
        <div class="ai-field">
          <span class="ai-field__label">卡片类型</span>
          <div class="ai-segmented" role="group" aria-label="卡片类型">
            <button
              type="button"
              class="ai-segmented__option"
              :class="{ 'is-active': kind === 'basic' }"
              :aria-pressed="kind === 'basic'"
              :disabled="configDisabled"
              @click="kind = 'basic'"
            >
              问答卡
            </button>
            <button
              type="button"
              class="ai-segmented__option"
              :class="{ 'is-active': kind === 'cloze' }"
              :aria-pressed="kind === 'cloze'"
              :disabled="configDisabled"
              @click="kind = 'cloze'"
            >
              挖空卡
            </button>
          </div>
        </div>

        <label class="ai-field ai-field--compact">
          <span class="ai-field__label">生成数量</span>
          <select
            :value="requestedCount"
            class="ai-field__select"
            aria-label="生成数量"
            :disabled="configDisabled"
            @change="onCountChange"
          >
            <option v-for="value in AI_CARD_COUNT_OPTIONS" :key="value" :value="value">
              {{ value }} 张
            </option>
          </select>
        </label>

        <label class="ai-field ai-field--provider">
          <span class="ai-field__label">模型提供方</span>
          <select
            :value="providerModel"
            class="ai-field__select"
            aria-label="模型提供方"
            :disabled="configDisabled || aiCards.configLoading || providerOptions.length === 0"
            @change="onProviderChange"
          >
            <option v-if="providerOptions.length === 0" value="">暂无可用提供方</option>
            <option v-else-if="!providerModel" value="">请选择模型提供方</option>
            <option v-for="provider in providerOptions" :key="provider.id" :value="provider.id">
              {{ provider.label || provider.model }}（{{ provider.model }}）
            </option>
          </select>
        </label>
      </section>

      <p v-if="blockReason && !showConfigLoading" class="ai-provider-reason" role="status">
        <AppIcon name="alert" :size="13" />
        <span>{{ blockReason }}</span>
      </p>

      <section class="ai-state" aria-label="生成状态">
        <div v-if="showConfigLoading" class="ai-state__row" role="status">
          <span class="spinner" />
          <span>正在读取模型配置…</span>
        </div>

        <div v-else-if="isGenerating" class="ai-state__row" role="status">
          <span class="spinner" />
          <span>{{ phase === 'loading_proposal' ? '正在读取候选卡片…' : '正在生成卡片…' }}</span>
          <button
            v-if="phase === 'generating'"
            type="button"
            class="ghost-button"
            :disabled="!aiCards.canCancelGeneration"
            @click="handleCancelGeneration"
          >
            {{ aiCards.cancelling ? '正在取消…' : '取消生成' }}
          </button>
        </div>

        <div v-else-if="phase === 'failed'" class="ai-state__row ai-state__row--failed" role="alert">
          <div class="ai-state__message">{{ errorMessage }}</div>
          <div class="ai-state__actions">
            <button
              type="button"
              class="primary-button"
              :disabled="submitting || !aiCards.canStart"
              @click="handleRegenerate"
            >
              重试
            </button>
            <button type="button" class="ghost-button" :disabled="closing" @click="chooseManual">
              手动制卡
            </button>
            <button
              v-if="blockReason"
              type="button"
              class="ghost-button"
              :disabled="closing"
              @click="openSettings"
            >
              去设置
            </button>
          </div>
        </div>

        <div v-else-if="phase === 'conflict'" class="ai-state__row ai-state__row--conflict" role="alert">
          <div class="ai-state__message">{{ AI_CARD_CONFLICT_MESSAGE }}</div>
          <div class="ai-state__actions">
            <button
              type="button"
              class="primary-button"
              :disabled="submitting || !aiCards.canStart"
              @click="handleRegenerate"
            >
              重新生成
            </button>
            <button
              type="button"
              class="ghost-button"
              :disabled="applying || closing || aiCards.applyBusy"
              @click="handleCancelClose"
            >
              取消
            </button>
          </div>
        </div>

        <div v-else-if="phase === 'cancelled'" class="ai-state__row" role="status">
          <div class="ai-state__message">已取消 AI 制卡</div>
          <div class="ai-state__actions">
            <button
              type="button"
              class="primary-button"
              :disabled="submitting || !aiCards.canStart"
              @click="handleRegenerate"
            >
              重新生成
            </button>
            <button type="button" class="ghost-button" :disabled="closing" @click="chooseManual">
              手动制卡
            </button>
            <button
              v-if="blockReason"
              type="button"
              class="ghost-button"
              :disabled="closing"
              @click="openSettings"
            >
              去设置
            </button>
          </div>
        </div>

        <div v-else-if="phase === 'idle'" class="ai-state__row">
          <div class="ai-state__message">
            {{ blockReason || '选择卡片类型与数量后开始生成。' }}
          </div>
          <div class="ai-state__actions">
            <template v-if="blockReason">
              <button type="button" class="primary-button" :disabled="closing" @click="openSettings">
                去设置
              </button>
              <button type="button" class="ghost-button" :disabled="closing" @click="chooseManual">
                手动制卡
              </button>
            </template>
            <button
              v-else
              type="button"
              class="primary-button"
              :disabled="submitting || !aiCards.canStart"
              @click="handleStart"
            >
              开始生成
            </button>
          </div>
        </div>

        <div v-else-if="phase === 'ready'" class="ai-state__row ai-state__row--ready" role="status">
          <AppIcon name="check" :size="14" />
          <span>已生成 {{ candidates.length }} 张候选卡片，请勾选并检查后插入。</span>
        </div>
      </section>

      <section
        v-if="phase === 'ready' && aiCards.proposal"
        class="ai-candidates"
        aria-label="候选卡片"
      >
        <div v-if="aiCards.applyError" class="ai-dialog-error" role="alert">
          {{ aiCards.applyError }}
        </div>

        <p v-if="candidates.length === 0" class="ai-candidates__empty">
          已拒绝全部候选卡片，请取消并重新生成。
        </p>

        <ol v-else class="ai-candidate-list">
          <li
            v-for="candidate in candidates"
            :key="candidate.index"
            class="ai-candidate"
            :class="{ 'is-unverified': !candidate.evidenceVerified }"
          >
            <div class="ai-candidate__head">
              <label class="ai-candidate__check">
                <input
                  type="checkbox"
                  :checked="candidate.checked"
                  :disabled="!candidate.evidenceVerified || candidateBusy"
                  :aria-label="`选择第 ${candidate.index + 1} 张候选卡片`"
                  @change="onCandidateCheckedChange(candidate, $event)"
                />
                <span>第 {{ candidate.index + 1 }} 张</span>
              </label>
              <span class="ai-candidate__kind">
                {{ candidate.kind === 'cloze' ? '挖空卡' : '问答卡' }}
              </span>
              <span v-if="duplicateLabel(candidate)" class="ai-candidate__duplicate">
                {{ duplicateLabel(candidate) }}
              </span>
              <button
                type="button"
                class="ai-candidate__reject"
                :disabled="candidateBusy"
                @click="rejectCandidate(candidate.index)"
              >
                拒绝
              </button>
            </div>

            <div class="ai-candidate__fields">
              <template v-if="candidate.kind === 'basic'">
                <label class="ai-candidate__field">
                  <span>正面（问题）</span>
                  <input
                    type="text"
                    :value="candidate.front"
                    :disabled="candidateBusy"
                    :aria-label="`第 ${candidate.index + 1} 张候选正面`"
                    @input="onCandidateFieldInput(candidate, 'front', $event)"
                  />
                </label>
                <label class="ai-candidate__field">
                  <span>背面（答案）</span>
                  <textarea
                    rows="2"
                    :value="candidate.back"
                    :disabled="candidateBusy"
                    :aria-label="`第 ${candidate.index + 1} 张候选背面`"
                    @input="onCandidateFieldInput(candidate, 'back', $event)"
                  />
                </label>
              </template>
              <template v-else>
                <label class="ai-candidate__field">
                  <span>{{ clozeFieldLabel }}</span>
                  <textarea
                    rows="2"
                    :value="candidate.text"
                    :disabled="candidateBusy"
                    :aria-label="`第 ${candidate.index + 1} 张候选挖空文本`"
                    @input="onCandidateFieldInput(candidate, 'text', $event)"
                  />
                </label>
              </template>

              <div
                class="ai-candidate__evidence"
                :class="{ 'is-unverified': !candidate.evidenceVerified }"
              >
                <span class="ai-candidate__evidence-label">原文依据</span>
                <span class="ai-candidate__evidence-text">
                  {{ candidate.evidence || '（无）' }}
                </span>
                <span v-if="!candidate.evidenceVerified" class="ai-candidate__warning">
                  原文依据未在选中文字中找到，无法选择该卡片
                </span>
              </div>
            </div>

            <div
              v-if="candidateErrors(candidate.index).length > 0"
              class="ai-candidate__errors"
              role="alert"
            >
              <div v-for="message in candidateErrors(candidate.index)" :key="message">
                {{ message }}
              </div>
            </div>

            <div class="ai-candidate__preview">
              <div class="ai-candidate__preview-title">卡片预览</div>
              <div class="ai-candidate__preview-row">
                <span class="ai-candidate__preview-label">正面</span>
                <div
                  class="markdown-body ai-candidate__preview-content"
                  v-html="renderMarkdown(candidatePreview(candidate).frontMd)"
                />
              </div>
              <div class="ai-candidate__preview-row">
                <span class="ai-candidate__preview-label">背面</span>
                <div
                  class="markdown-body ai-candidate__preview-content"
                  v-html="renderMarkdown(candidatePreview(candidate).backMd)"
                />
              </div>
            </div>

            <ul v-if="candidate.diagnostics.length > 0" class="ai-candidate__diagnostics">
              <li
                v-for="(diagnostic, index) in candidate.diagnostics"
                :key="`${diagnostic.code}-${index}`"
                :class="`is-${diagnostic.severity}`"
              >
                {{ formatReviewDiagnostic(diagnostic) }}
              </li>
            </ul>
          </li>
        </ol>

        <ul
          v-if="aiCards.proposal.diagnostics.length > 0"
          class="ai-candidates__diagnostics"
        >
          <li
            v-for="(diagnostic, index) in aiCards.proposal.diagnostics"
            :key="`${diagnostic.code}-${index}`"
            :class="`is-${diagnostic.severity}`"
          >
            {{ formatReviewDiagnostic(diagnostic) }}
          </li>
        </ul>
      </section>
    </div>

    <template #footer>
      <button
        type="button"
        class="ghost-button"
        :disabled="applying || closing || aiCards.applyBusy"
        @click="handleCancelClose"
      >
        取消
      </button>
      <button
        v-if="phase === 'ready'"
        type="button"
        class="primary-button"
        :disabled="!canInsert"
        @click="handleInsert"
      >
        {{ applying || aiCards.applyBusy ? '正在插入…' : insertLabel }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.ai-card-dialog {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.ai-selection-summary {
  padding: 12px 14px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.ai-selection-summary__head {
  display: flex;
  gap: 12px;
  align-items: center;
  justify-content: space-between;
}

.ai-selection-summary__meta {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.ai-selection-summary__label {
  color: var(--color-text-muted);
  font-size: 11px;
  font-weight: 600;
}

.ai-selection-summary__title {
  overflow: hidden;
  color: var(--color-text);
  font-size: 13px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ai-selection-summary__count {
  flex: 0 0 auto;
  color: var(--color-text-secondary);
  font-size: 11.5px;
}

.ai-selection-summary__details {
  margin-top: 8px;
}

.ai-selection-summary__details summary {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  cursor: pointer;
}

.ai-selection-summary__text {
  max-height: 150px;
  margin: 8px 0 0;
  overflow: auto;
  color: var(--color-text);
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 1.65;
  white-space: pre-wrap;
  word-break: break-word;
}

.ai-config {
  display: flex;
  flex-wrap: wrap;
  gap: 12px 16px;
  align-items: flex-end;
}

.ai-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.ai-field--compact {
  flex: 0 0 96px;
}

.ai-field--provider {
  flex: 1 1 240px;
}

.ai-field__label {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.ai-field__select {
  height: 32px;
  padding: 0 8px;
  color: var(--color-text);
  font-size: 12.5px;
  background: var(--color-bg);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  outline: none;
}

.ai-field__select:focus {
  border-color: var(--color-accent-border);
  box-shadow: 0 0 0 2px var(--color-accent-soft);
}

.ai-field__select:disabled {
  opacity: 0.6;
}

.ai-segmented {
  display: inline-flex;
  gap: 2px;
  padding: 2px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.ai-segmented__option {
  height: 26px;
  padding: 0 10px;
  color: var(--color-text-secondary);
  font-size: 12px;
  background: transparent;
  border: none;
  border-radius: 5px;
}

.ai-segmented__option.is-active {
  color: var(--color-text);
  background: var(--color-surface);
  box-shadow: var(--shadow-sm);
}

.ai-segmented__option:disabled {
  cursor: not-allowed;
  opacity: 0.6;
}

.ai-provider-reason {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  margin: 0;
  padding: 8px 10px;
  color: var(--color-warning, #b45309);
  font-size: 12px;
  line-height: 1.55;
  background: var(--color-warning-soft, rgba(245, 158, 11, 0.12));
  border-radius: var(--radius-sm);
}

.ai-state {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.ai-state__row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 12px;
  align-items: center;
  padding: 10px 12px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.ai-state__row--failed,
.ai-state__row--conflict {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.ai-state__row--ready {
  color: var(--color-success);
  background: var(--color-success-soft);
}

.ai-state__message {
  flex: 1 1 220px;
  min-width: 0;
  line-height: 1.6;
}

.ai-state__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.ai-candidates {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.ai-dialog-error {
  padding: 8px 10px;
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.55;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.ai-candidates__empty {
  padding: 18px 12px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  text-align: center;
}

.ai-candidate-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 0;
  margin: 0;
  list-style: none;
}

.ai-candidate {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  background: var(--color-bg);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.ai-candidate.is-unverified {
  border-color: var(--color-border-strong);
}

.ai-candidate__head {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.ai-candidate__check {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 600;
}

.ai-candidate__kind {
  padding: 1px 6px;
  color: var(--color-text-secondary);
  font-size: 10.5px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.ai-candidate__duplicate {
  padding: 1px 6px;
  color: var(--color-warning, #b45309);
  font-size: 10.5px;
  background: var(--color-warning-soft, rgba(245, 158, 11, 0.12));
  border-radius: 999px;
}

.ai-candidate__reject {
  margin-left: auto;
  padding: 0;
  color: var(--color-text-muted);
  font-size: 11.5px;
  text-decoration: underline;
  background: none;
  border: none;
}

.ai-candidate__reject:hover:not(:disabled) {
  color: var(--color-danger);
}

.ai-candidate__reject:disabled {
  cursor: not-allowed;
  opacity: 0.5;
}

.ai-candidate__fields {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.ai-candidate__field {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.ai-candidate__field > span {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.ai-candidate__field input,
.ai-candidate__field textarea {
  width: 100%;
  padding: 6px 8px;
  color: var(--color-text);
  font-family: inherit;
  font-size: 12.5px;
  line-height: 1.55;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  outline: none;
  resize: vertical;
}

.ai-candidate__field input:focus,
.ai-candidate__field textarea:focus {
  border-color: var(--color-accent-border);
  box-shadow: 0 0 0 2px var(--color-accent-soft);
}

.ai-candidate__field input:disabled,
.ai-candidate__field textarea:disabled {
  opacity: 0.65;
}

.ai-candidate__evidence {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: baseline;
  padding: 6px 8px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-surface-soft);
  border-radius: var(--radius-sm);
}

.ai-candidate__evidence.is-unverified {
  color: var(--color-warning, #b45309);
  background: var(--color-warning-soft, rgba(245, 158, 11, 0.12));
}

.ai-candidate__evidence-label {
  flex: 0 0 auto;
  font-weight: 600;
}

.ai-candidate__evidence-text {
  flex: 1 1 160px;
  min-width: 0;
  word-break: break-word;
}

.ai-candidate__warning {
  flex: 1 0 100%;
  font-size: 11px;
}

.ai-candidate__errors {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 6px 8px;
  color: var(--color-danger);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.ai-candidate__preview {
  padding: 8px 10px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.ai-candidate__preview-title {
  margin-bottom: 6px;
  color: var(--color-text-muted);
  font-size: 11px;
  font-weight: 600;
}

.ai-candidate__preview-row {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  padding: 4px 0;
}

.ai-candidate__preview-label {
  flex: 0 0 28px;
  padding-top: 2px;
  color: var(--color-text-muted);
  font-size: 11px;
}

.ai-candidate__preview-content {
  flex: 1;
  min-width: 0;
  font-size: 12.5px;
  line-height: 1.6;
}

.ai-candidate__diagnostics,
.ai-candidates__diagnostics {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 0;
  margin: 0;
  list-style: none;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.55;
}

.ai-candidate__diagnostics .is-warning,
.ai-candidates__diagnostics .is-warning {
  color: var(--color-warning, #b45309);
}

.ai-candidate__diagnostics .is-error,
.ai-candidates__diagnostics .is-error {
  color: var(--color-danger);
}
</style>
