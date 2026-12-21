<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { useNoteNavigation } from '@/composables/useNoteNavigation'
import { REVIEW_UNDO_WINDOW_MS, useReviewStore } from '@/stores/review'
import { renderMarkdown } from '@/utils/markdown'
import {
  REVIEW_RATING_CONFIGS,
  formatReviewCountdown,
  formatReviewDueDate,
  formatReviewInterval,
  formatReviewNextReset,
  getReviewPhaseLabel,
  resolveEmptyQueueReason,
  shouldAutoRefreshForNextDue,
  summarizeTodayReviewAvailability,
  type ReviewRatingConfig,
} from '@/utils/review'
import type { PreviewRating, ReviewRating } from '@/types/review'

const emit = defineEmits<{ exit: [] }>()

const review = useReviewStore()
const noteNav = useNoteNavigation()

const now = ref(Date.now())
const announcement = ref('')
const feedback = ref('')

let clockTimer: number | null = null
let feedbackTimer: number | null = null
let lastAutoRefreshKey: string | null = null

const currentItem = computed(() => review.currentItem)
const preview = computed(() => review.preview)
const frontMarkdown = computed(() => preview.value?.front_md ?? currentItem.value?.front_md ?? '')
const backMarkdown = computed(() => preview.value?.back_md ?? '')
const renderedFront = computed(() => renderMarkdown(frontMarkdown.value))
const renderedBack = computed(() => renderMarkdown(backMarkdown.value))

const ratingOptions = computed<
  Array<{ config: ReviewRatingConfig; intervalLabel: string }>
>(() =>
  REVIEW_RATING_CONFIGS.map((config) => {
    const rating: PreviewRating | undefined = preview.value?.ratings.find(
      (item) => item.rating === config.rating,
    )
    return {
      config,
      intervalLabel: rating?.interval_label || formatReviewInterval(rating?.interval_days),
    }
  }),
)

const progressPercent = computed(() => {
  if (review.batchTotal <= 0) return 0
  return Math.min(100, Math.round((review.batchCompleted / review.batchTotal) * 100))
})

const nextDueAt = computed(() => review.nextDueAt ?? review.overview?.next_due_at ?? null)
const todayLearnable = computed(() =>
  review.overview?.today
    ? summarizeTodayReviewAvailability(review.overview.today).learnableCount
    : 0,
)
const nextDueLabel = computed(() =>
  nextDueAt.value ? formatReviewDueDate(nextDueAt.value, now.value) : '—',
)
const nextDueCountdown = computed(() =>
  nextDueAt.value ? formatReviewCountdown(nextDueAt.value, now.value) : '',
)
const completionReason = computed(() => {
  if (currentItem.value || !review.overview?.today) return null
  return resolveEmptyQueueReason({
    today: review.overview.today,
    totals: review.overview.totals,
    next_due_at: nextDueAt.value,
    queueLength: review.queue.length,
    now: now.value,
  })
})
const completionLimitMessage = computed(() => {
  const reason = completionReason.value
  if (
    !reason ||
    (reason.reason !== 'new_limit' &&
      reason.reason !== 'review_limit' &&
      reason.reason !== 'limits_reached')
  ) {
    return null
  }
  return reason.message
})
const resetLabel = computed(() =>
  review.overview?.today
    ? formatReviewNextReset(review.overview.today.next_reset_at, now.value)
    : '',
)

const canShowAnswer = computed(
  () =>
    currentItem.value !== null &&
    !review.isAnswerRevealed &&
    !review.isPreviewLoading &&
    !review.isSubmitting &&
    !review.isQueueLoading,
)
const canSubmitRating = computed(() => review.canRate && !review.isQueueLoading)
const lastUndoAvailable = computed(
  () => review.lastSubmission !== null && review.isUndoAvailable(now.value),
)
const undoRemaining = computed(() => {
  const last = review.lastSubmission
  if (!last) return '0:00'
  const remainMs = Math.max(0, last.submittedAt + REVIEW_UNDO_WINDOW_MS - now.value)
  const totalSeconds = Math.ceil(remainMs / 1000)
  const minutes = Math.floor(totalSeconds / 60)
  const seconds = totalSeconds % 60
  return `${minutes}:${String(seconds).padStart(2, '0')}`
})

onMounted(() => {
  clockTimer = window.setInterval(() => {
    now.value = Date.now()
  }, 1000)
  window.addEventListener('keydown', onKeydown)
})

watch(
  [
    () => nextDueAt.value,
    () => now.value,
    () => currentItem.value?.card_id ?? null,
    () => completionReason.value?.reason ?? null,
  ],
  ([dueAt, current, cardId, reason]) => {
    if (!dueAt || cardId !== null || !reason) {
      lastAutoRefreshKey = null
      return
    }
    if (review.isQueueLoading || review.isSubmitting || review.isUndoing) return
    if (!shouldAutoRefreshForNextDue(dueAt, current, lastAutoRefreshKey)) return
    lastAutoRefreshKey = dueAt
    void refreshQueue()
  },
)

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
  if (clockTimer !== null) {
    window.clearInterval(clockTimer)
    clockTimer = null
  }
  if (feedbackTimer !== null) {
    window.clearTimeout(feedbackTimer)
    feedbackTimer = null
  }
})

function setFeedback(text: string): void {
  feedback.value = text
  if (feedbackTimer !== null) {
    window.clearTimeout(feedbackTimer)
  }
  feedbackTimer = window.setTimeout(() => {
    feedback.value = ''
    feedbackTimer = null
  }, 4000)
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  const tagName = target.tagName
  return (
    tagName === 'INPUT' ||
    tagName === 'TEXTAREA' ||
    tagName === 'SELECT' ||
    target.isContentEditable
  )
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  return target.closest('button, a, [role="button"], [role="tab"]') !== null
}

function onKeydown(event: KeyboardEvent): void {
  if (!review.isSessionActive) return
  if (event.ctrlKey || event.metaKey || event.altKey) return
  if (isEditableTarget(event.target)) return

  const isSpace = event.code === 'Space' || event.key === ' ' || event.key === 'Spacebar'
  if (isSpace) {
    if (event.repeat) return
    // 保留聚焦按钮/链接时的原生空格激活行为
    if (isInteractiveTarget(event.target)) return
    event.preventDefault()
    if (canShowAnswer.value) {
      void revealAnswer()
    }
    return
  }

  if (event.key >= '1' && event.key <= '4') {
    if (event.repeat || !canSubmitRating.value) return
    event.preventDefault()
    const rating = Number(event.key) as ReviewRating
    void rateCard(rating)
  }
}

async function revealAnswer(): Promise<void> {
  if (!canShowAnswer.value) return
  const result = await review.revealCurrent()
  if (result) {
    announcement.value = '答案已显示'
  }
}

async function rateCard(rating: ReviewRating): Promise<void> {
  if (!canSubmitRating.value || review.isSubmitting) return
  const result = await review.submitRating(rating)
  if (result) {
    announcement.value = result.already_applied
      ? '评分已记录，进入下一张'
      : '评分已保存，进入下一张'
    setFeedback('已保存，计入今日进度')
  }
}

async function retrySubmission(): Promise<void> {
  const pending = review.pendingSubmission
  if (!pending || review.isSubmitting || review.isUndoing) return
  await rateCard(pending.rating)
}

async function refreshQueue(): Promise<void> {
  if (review.isQueueLoading || review.isSubmitting || review.isUndoing) return
  await review.refreshAfterMutation()
}

async function undoLastRating(): Promise<void> {
  if (review.isUndoing || review.isSubmitting || review.isQueueLoading) return
  const result = await review.undoLast()
  if (result) {
    announcement.value = '已撤销上一次评分'
    setFeedback('已撤销上一次评分，已刷新今日进度')
  }
}

function requestExit(): void {
  if (review.isSubmitting) return
  emit('exit')
}

function openSource(): void {
  const item = currentItem.value
  if (!item) return
  void noteNav.open(item.knowledge_point_id, item.note_id, { fromReview: '1' })
}
</script>

<template>
  <section class="review-session" aria-label="复习会话">
    <header class="session-header">
      <div class="session-progress">
        <div class="session-progress__top">
          <div>
            <span class="session-eyebrow">复习会话</span>
            <p class="session-progress__text">
              已完成 {{ review.batchCompleted }} / 本批 {{ review.batchTotal }}
              <template v-if="review.overview">
                · 今日可学 {{ todayLearnable }} 张
              </template>
            </p>
          </div>
          <div class="session-progress__today">
            今日已复习
            <strong>{{ review.overview?.today.review_done ?? 0 }}</strong>
            张
            <template v-if="review.overview">
              · 新卡 {{ review.overview.today.new_done }} /
              {{ review.overview.today.new_limit }}
            </template>
          </div>
        </div>
        <div
          class="session-progress__bar"
          role="progressbar"
          aria-label="本批复习进度"
          :aria-valuemin="0"
          :aria-valuemax="Math.max(review.batchTotal, 0)"
          :aria-valuenow="review.batchCompleted"
        >
          <div class="session-progress__fill" :style="{ width: `${progressPercent}%` }" />
        </div>
      </div>

      <button type="button" class="ghost-button session-exit" @click="requestExit">
        <AppIcon name="x" :size="14" />
        结束会话
      </button>
    </header>

    <div class="review-sr-only" role="status" aria-live="polite" aria-atomic="true">
      {{ announcement }}
    </div>
    <p v-if="feedback" class="session-feedback" role="status">{{ feedback }}</p>

    <div v-if="review.errorMessage && !review.previewError" class="session-error" role="alert">
      <AppIcon name="alert" :size="15" />
      <div class="session-error__body">
        <p class="session-error__text">{{ review.errorMessage }}</p>
        <div class="session-error__actions">
          <button
            v-if="review.pendingSubmission && review.currentItem"
            type="button"
            class="ghost-button session-error__button"
            :disabled="review.isSubmitting || review.isUndoing"
            @click="retrySubmission"
          >
            重试提交
          </button>
          <button
            v-if="
              review.errorAction === 'refresh_queue' ||
              (!review.currentItem && !review.isQueueLoading)
            "
            type="button"
            class="ghost-button session-error__button"
            :disabled="review.isQueueLoading || review.isSubmitting"
            @click="refreshQueue"
          >
            刷新队列
          </button>
          <button
            type="button"
            class="session-error__dismiss"
            @click="review.clearError()"
          >
            关闭
          </button>
        </div>
      </div>
    </div>

    <div
      v-if="review.isQueueLoading || (review.isSubmitting && !currentItem)"
      class="session-state"
      role="status"
    >
      <span class="spinner" />
      <span>正在加载下一批卡片…</span>
    </div>

    <div v-else-if="!currentItem" class="session-complete" role="status">
      <div class="session-complete__icon">
        <AppIcon name="check" :size="24" />
      </div>
      <h2>本批复习完成</h2>
      <p class="session-complete__summary">
        本批已完成 {{ review.batchCompleted }} 张 · 今日已复习
        {{ review.overview?.today.review_done ?? 0 }} 张
      </p>

      <div v-if="completionLimitMessage" class="session-complete__next" role="status">
        <AppIcon name="alert" :size="16" />
        <div>
          <p class="session-complete__due session-complete__due--warning">
            {{ completionLimitMessage }}
          </p>
          <p v-if="resetLabel" class="session-complete__countdown">{{ resetLabel }}</p>
        </div>
      </div>
      <div v-if="nextDueAt" class="session-complete__next">
        <AppIcon name="clock" :size="16" />
        <div>
          <p class="session-complete__due">下次到期：{{ nextDueLabel }}</p>
          <p
            v-if="nextDueCountdown && nextDueCountdown !== '已到期'"
            class="session-complete__countdown"
          >
            有卡片将在 {{ nextDueCountdown }}后再次出现，届时会自动刷新队列
          </p>
          <p v-else class="session-complete__countdown">
            已有卡片到达复习时间，正在等待队列刷新
          </p>
        </div>
      </div>
      <p v-else-if="!completionLimitMessage" class="session-complete__hint">
        当前没有更多待复习卡片，可稍后点击「重新检查」。
      </p>

      <div class="session-complete__actions">
        <button
          type="button"
          class="primary-button"
          :disabled="review.isQueueLoading || review.isSubmitting"
          @click="refreshQueue"
        >
          <span v-if="review.isQueueLoading" class="spinner" />
          <AppIcon v-else name="refresh" :size="14" />
          重新检查
        </button>
        <button type="button" class="ghost-button" @click="requestExit">返回今日</button>
      </div>
    </div>

    <article v-else class="session-card">
      <div class="session-card__meta">
        <span class="session-card__badge">{{ currentItem.knowledge_point_title }}</span>
        <span v-if="currentItem.course_name" class="session-card__badge session-card__badge--soft">
          {{ currentItem.course_name }}
        </span>
        <span class="session-card__badge session-card__badge--soft">
          {{ currentItem.is_new ? '新卡' : getReviewPhaseLabel(currentItem.phase) }}
        </span>
        <div class="session-card__origin">
          <span class="session-card__source" :title="currentItem.note_title">
            {{ currentItem.note_title }}
          </span>
          <button
            type="button"
            class="session-source-link"
            title="查看来源笔记"
            @click="openSource"
          >
            查看来源
          </button>
        </div>
      </div>

      <div class="session-card__content" tabindex="0" aria-label="卡片内容，可滚动">
        <section class="session-face">
          <p class="session-face__label">正面</p>
          <div class="markdown-body session-face__markdown" v-html="renderedFront" />
        </section>

        <section
          v-if="review.isAnswerRevealed && preview"
          class="session-face session-face--back"
          aria-live="polite"
          aria-atomic="true"
        >
          <p class="session-face__label">背面</p>
          <div class="markdown-body session-face__markdown" v-html="renderedBack" />
        </section>
      </div>

      <div class="session-card__actions">
        <div v-if="!review.isAnswerRevealed" class="session-reveal">
          <button
            type="button"
            class="primary-button session-reveal__button"
            :disabled="!canShowAnswer"
            @click="revealAnswer"
          >
            <span v-if="review.isPreviewLoading" class="spinner" />
            <AppIcon v-else name="eye" :size="15" />
            {{ review.isPreviewLoading ? '正在获取答案…' : '显示答案' }}
          </button>
          <p class="session-shortcut-hint"><kbd>空格</kbd> 显示答案</p>
          <p v-if="review.previewError" class="form-error session-preview-error" role="alert">
            {{ review.previewError }}
            <button
              type="button"
              class="session-inline-retry"
              :disabled="review.isPreviewLoading || review.isSubmitting"
              @click="revealAnswer"
            >
              重试
            </button>
          </p>
        </div>

        <div v-else class="session-rating">
          <p class="session-rating__hint">请根据回忆程度选择评分（键盘 1–4）：</p>
          <div class="session-rating__grid">
            <button
              v-for="option in ratingOptions"
              :key="option.config.rating"
              type="button"
              class="rating-button"
              :class="option.config.colorClass"
              :disabled="!canSubmitRating"
              :aria-label="`${option.config.label}，间隔 ${option.intervalLabel}，快捷键 ${option.config.shortcut}`"
              @click="rateCard(option.config.rating)"
            >
              <span class="rating-button__head">
                <span class="rating-button__label">{{ option.config.label }}</span>
                <kbd>{{ option.config.shortcut }}</kbd>
              </span>
              <span class="rating-button__interval">{{ option.intervalLabel }}</span>
              <span v-if="option.config.hint" class="rating-button__hint">
                {{ option.config.hint }}
              </span>
              <span v-else class="rating-button__description">
                {{ option.config.description }}
              </span>
            </button>
          </div>
          <p v-if="review.isSubmitting" class="session-rating__submitting" role="status">
            <span class="spinner" />
            正在提交评分…
          </p>
        </div>
      </div>
    </article>

    <footer v-if="lastUndoAvailable" class="session-footer">
      <button
        type="button"
        class="ghost-button session-undo"
        :disabled="
          review.isUndoing ||
          review.isSubmitting ||
          review.isPreviewLoading ||
          review.isQueueLoading
        "
        @click="undoLastRating"
      >
        <span v-if="review.isUndoing" class="spinner" />
        <AppIcon v-else name="undo" :size="14" />
        {{ review.isUndoing ? '正在撤销…' : '撤销上一次评分' }}
      </button>
      <span class="session-undo__hint">剩余 {{ undoRemaining }} 内可撤销</span>
    </footer>
  </section>
</template>

<style scoped>
.review-session {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 22px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
}

.session-header {
  display: flex;
  gap: 18px;
  align-items: flex-start;
  justify-content: space-between;
}

.session-progress {
  flex: 1;
  min-width: 0;
}

.session-progress__top {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 18px;
  align-items: flex-end;
  justify-content: space-between;
}

.session-eyebrow {
  color: var(--color-accent-strong);
  font-size: 11px;
  font-weight: 650;
  letter-spacing: 0.05em;
}

.session-progress__text {
  margin-top: 2px;
  color: var(--color-text);
  font-size: 14px;
  font-weight: 600;
}

.session-progress__today {
  color: var(--color-text-secondary);
  font-size: 12px;
}

.session-progress__today strong {
  color: var(--color-text);
  font-size: 14px;
}

.session-progress__bar {
  height: 6px;
  margin-top: 10px;
  overflow: hidden;
  background: var(--color-surface-soft);
  border-radius: 999px;
}

.session-progress__fill {
  height: 100%;
  background: var(--color-accent);
  border-radius: inherit;
  transition: width var(--transition-base);
}

.session-exit {
  flex: 0 0 auto;
  height: 32px;
  padding: 0 12px;
  font-size: 12px;
}

.review-sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  white-space: nowrap;
  border: 0;
}

.session-feedback {
  padding: 9px 12px;
  color: var(--color-success);
  font-size: 12px;
  background: var(--color-success-soft);
  border-radius: var(--radius-md);
}

.session-error {
  display: flex;
  gap: 9px;
  align-items: flex-start;
  padding: 11px 13px;
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-radius: var(--radius-md);
}

.session-error__body {
  flex: 1;
  min-width: 0;
}

.session-error__text {
  font-size: 12.5px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.session-error__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  margin-top: 8px;
}

.session-error__button {
  height: 28px;
  padding: 0 10px;
  font-size: 11.5px;
}

.session-error__dismiss {
  padding: 0;
  color: var(--color-danger);
  font-size: 11.5px;
  text-decoration: underline;
  text-underline-offset: 3px;
  background: none;
  border: none;
}

.session-state {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
  padding: 46px 16px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.session-complete {
  display: flex;
  flex-direction: column;
  gap: 10px;
  align-items: center;
  padding: 36px 18px;
  text-align: center;
}

.session-complete__icon {
  display: grid;
  place-items: center;
  width: 52px;
  height: 52px;
  color: var(--color-success);
  background: var(--color-success-soft);
  border-radius: 14px;
}

.session-complete h2 {
  font-size: 17px;
  font-weight: 650;
}

.session-complete__summary {
  color: var(--color-text-secondary);
  font-size: 13px;
}

.session-complete__next {
  display: flex;
  gap: 10px;
  align-items: flex-start;
  padding: 11px 14px;
  color: var(--color-text-secondary);
  text-align: left;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.session-complete__due--warning {
  color: var(--color-warning);
}

.session-complete__due {
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 550;
}

.session-complete__countdown,
.session-complete__hint {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.session-complete__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  justify-content: center;
  margin-top: 6px;
}

.session-card {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.session-card__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
  min-width: 0;
}

.session-card__badge {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  padding: 2px 8px;
  color: var(--color-accent-strong);
  font-size: 11px;
  font-weight: 550;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
  overflow-wrap: anywhere;
}

.session-card__badge--soft {
  color: var(--color-text-secondary);
  background: var(--color-surface-soft);
  border-color: var(--color-border);
}

.session-card__origin {
  display: flex;
  flex: 0 1 auto;
  gap: 8px;
  align-items: center;
  min-width: 0;
  margin-left: auto;
}

.session-card__source {
  min-width: 0;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 11.5px;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.session-source-link {
  flex: 0 0 auto;
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 11.5px;
  font-weight: 600;
  background: none;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.session-card__content {
  display: flex;
  flex-direction: column;
  gap: 18px;
  max-height: min(56vh, 560px);
  padding: 18px;
  overflow: auto;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.session-face {
  min-width: 0;
}

.session-face--back {
  padding-top: 16px;
  border-top: 1px dashed var(--color-border-strong);
}

.session-face__label {
  margin-bottom: 8px;
  color: var(--color-text-muted);
  font-size: 11px;
  font-weight: 650;
  letter-spacing: 0.06em;
}

.session-face__markdown {
  color: var(--color-text);
  font-size: 14px;
  line-height: 1.75;
  overflow-wrap: anywhere;
}

.session-card__actions {
  min-width: 0;
}

.session-reveal {
  display: flex;
  flex-direction: column;
  gap: 8px;
  align-items: center;
}

.session-reveal__button {
  min-width: 170px;
}

.session-shortcut-hint {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.session-preview-error {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  justify-content: center;
  text-align: center;
}

.session-inline-retry {
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 12px;
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 3px;
  background: none;
  border: none;
}

.session-rating {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.session-rating__hint {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.session-rating__grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 10px;
}

.rating-button {
  display: flex;
  flex-direction: column;
  gap: 5px;
  align-items: stretch;
  min-width: 0;
  padding: 12px;
  text-align: left;
  background: var(--rating-bg);
  border: 1px solid var(--rating-color);
  border-radius: var(--radius-md);
  transition:
    transform var(--transition-fast),
    box-shadow var(--transition-fast),
    opacity var(--transition-fast);
}

.rating-button:not(:disabled):hover {
  box-shadow: inset 0 0 0 1px var(--rating-color);
}

.rating-button:not(:disabled):active {
  transform: scale(0.985);
}

.rating-button:disabled {
  cursor: not-allowed;
  opacity: 0.5;
}

.rating-button.review-rating-again {
  --rating-color: var(--color-danger);
  --rating-bg: var(--color-danger-soft);
}

.rating-button.review-rating-hard {
  --rating-color: var(--color-warning);
  --rating-bg: var(--color-warning-soft);
}

.rating-button.review-rating-good {
  --rating-color: var(--color-accent-strong);
  --rating-bg: var(--color-accent-soft);
}

.rating-button.review-rating-easy {
  --rating-color: var(--color-success);
  --rating-bg: var(--color-success-soft);
}

.rating-button__head {
  display: flex;
  gap: 6px;
  align-items: center;
  justify-content: space-between;
}

.rating-button__label {
  color: var(--rating-color);
  font-size: 13.5px;
  font-weight: 650;
}

.rating-button__interval {
  color: var(--color-text);
  font-size: 12px;
  font-weight: 550;
}

.rating-button__hint,
.rating-button__description {
  color: var(--color-text-secondary);
  font-size: 10.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.rating-button__hint {
  color: var(--color-danger);
}

.session-rating__submitting {
  display: flex;
  gap: 8px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 12px;
}

kbd {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 20px;
  padding: 0 5px;
  color: var(--color-text-secondary);
  font-family: var(--font-mono);
  font-size: 10.5px;
  line-height: 1;
  background: var(--color-surface);
  border: 1px solid var(--color-border-strong);
  border-radius: 4px;
}

.session-footer {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 12px;
  align-items: center;
  justify-content: flex-end;
  padding-top: 12px;
  border-top: 1px solid var(--color-border);
}

.session-undo {
  height: 30px;
  padding: 0 11px;
  font-size: 12px;
}

.session-undo__hint {
  color: var(--color-text-muted);
  font-size: 11px;
}

@container page (max-width: 860px) {
  .session-rating__grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@container page (max-width: 640px) {
  .review-session {
    padding: 16px;
  }

  .session-header {
    flex-wrap: wrap;
  }

  .session-exit {
    width: 100%;
  }

  .session-card__origin {
    width: 100%;
    margin-left: 0;
  }

  .session-card__source {
    flex: 1;
    margin-left: 0;
  }

  .session-card__content {
    max-height: min(48vh, 420px);
    padding: 14px;
  }
}

@container page (max-width: 380px) {
  .session-rating__grid {
    grid-template-columns: 1fr;
  }
}
</style>
