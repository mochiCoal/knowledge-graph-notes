<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import { useReviewStore } from '@/stores/review'
import { formatNumber } from '@/utils/format'
import {
  formatReviewCountdown,
  formatReviewDueDate,
  formatReviewNextReset,
  getTodayLimitMessages,
  resolveEmptyQueueReason,
  shouldAutoRefreshForNextDue,
} from '@/utils/review'

const review = useReviewStore()
const router = useRouter()

const now = ref(Date.now())
let clockTimer: number | null = null
let lastAutoRefreshKey: string | null = null

const overview = computed(() => review.overview)
const today = computed(() => review.overview?.today ?? null)
const totals = computed(() => review.overview?.totals ?? null)
const hasQueueItems = computed(() => review.queue.length > 0)
const isLoading = computed(() => review.isOverviewLoading && !overview.value)
const isRefreshing = computed(() => review.isOverviewLoading || review.isQueueLoading)
const nextDueAt = computed(() => review.nextDueAt ?? overview.value?.next_due_at ?? null)
const nextDueLabel = computed(() =>
  nextDueAt.value ? formatReviewDueDate(nextDueAt.value, now.value) : '暂无',
)
const nextDueCountdown = computed(() =>
  nextDueAt.value ? formatReviewCountdown(nextDueAt.value, now.value) : '',
)
const resetLabel = computed(() =>
  today.value ? formatReviewNextReset(today.value.next_reset_at, now.value) : '下次重置：—',
)
const limitMessages = computed(() =>
  today.value ? getTodayLimitMessages(today.value, now.value) : null,
)
const emptyReason = computed(() => {
  if (!today.value) return null
  return resolveEmptyQueueReason({
    today: today.value,
    totals: totals.value,
    next_due_at: nextDueAt.value,
    queueLength: review.queue.length,
    now: now.value,
  })
})

onMounted(() => {
  clockTimer = window.setInterval(() => {
    now.value = Date.now()
  }, 1000)
})

onBeforeUnmount(() => {
  if (clockTimer !== null) {
    window.clearInterval(clockTimer)
    clockTimer = null
  }
})

watch(
  [() => nextDueAt.value, () => now.value, () => emptyReason.value?.reason ?? null],
  ([dueAt, current, reason]) => {
    if (!dueAt || !reason) {
      lastAutoRefreshKey = null
      return
    }
    if (isRefreshing.value) return
    if (!shouldAutoRefreshForNextDue(dueAt, current, lastAutoRefreshKey)) return
    lastAutoRefreshKey = dueAt
    void refreshAll()
  },
)

async function refreshAll(): Promise<void> {
  await review.refreshAfterMutation()
}

async function startReview(): Promise<void> {
  if (!hasQueueItems.value || isRefreshing.value) return
  await review.startSession()
}

function goToNotes(): void {
  void router.push('/notes')
}
</script>

<template>
  <section class="review-overview" aria-label="今日复习概览">
    <header class="review-overview__header">
      <div>
        <h2 class="review-overview__title">今日概览</h2>
        <p class="review-overview__subtitle">
          {{ resetLabel }}
          <template v-if="overview"> · 连续复习 {{ overview.streak_days }} 天</template>
        </p>
      </div>
      <button
        type="button"
        class="ghost-button review-overview__refresh"
        :disabled="isRefreshing"
        @click="refreshAll"
      >
        <span v-if="isRefreshing" class="spinner" />
        <AppIcon v-else name="refresh" :size="14" />
        {{ isRefreshing ? '刷新中…' : '刷新' }}
      </button>
    </header>

    <div v-if="review.errorMessage" class="review-alert" role="alert">
      <AppIcon name="alert" :size="15" />
      <span class="review-alert__text">{{ review.errorMessage }}</span>
      <button
        v-if="review.errorAction !== 'none'"
        type="button"
        class="review-alert__action"
        @click="refreshAll"
      >
        重试
      </button>
    </div>

    <div v-if="isLoading" class="review-state" role="status">
      <span class="spinner" />
      <span>正在加载今日复习…</span>
    </div>

    <div v-else-if="!overview || !today" class="review-state review-state--block">
      <AppIcon name="alert" :size="20" />
      <p>暂时无法获取今日复习概览。</p>
      <button type="button" class="ghost-button" @click="refreshAll">重试</button>
    </div>

    <template v-else>
      <div class="overview-hero">
        <div class="overview-hero__main">
          <span class="overview-hero__eyebrow">今日已复习</span>
          <div class="overview-hero__value">
            {{ formatNumber(today.review_done) }}
            <span>/ {{ formatNumber(today.review_limit) }}</span>
          </div>
          <p class="overview-hero__hint">
            今日复习剩余 {{ formatNumber(today.review_remaining) }} 张 · 新卡已学
            {{ formatNumber(today.new_done) }} / {{ formatNumber(today.new_limit) }}（剩余
            {{ formatNumber(today.new_remaining) }}）
          </p>
        </div>
        <div class="overview-streak" aria-label="连续复习天数">
          <AppIcon name="sparkles" :size="18" />
          <div class="overview-streak__text">
            <span>连续复习</span>
            <strong>{{ overview.streak_days }} 天</strong>
          </div>
        </div>
      </div>

      <div class="overview-grid">
        <article class="overview-stat">
          <div class="overview-stat__label">
            <AppIcon name="sparkles" :size="14" />
            新卡已学
          </div>
          <div class="overview-stat__value">{{ formatNumber(today.new_done) }}</div>
          <p class="overview-stat__sub">
            上限 {{ formatNumber(today.new_limit) }} · 剩余
            {{ formatNumber(today.new_remaining) }}
          </p>
        </article>

        <article class="overview-stat">
          <div class="overview-stat__label">
            <AppIcon name="clock" :size="14" />
            到期学习
          </div>
          <div class="overview-stat__value">{{ formatNumber(today.due_learning) }}</div>
          <p class="overview-stat__sub">待回收的学习 / 重学卡</p>
        </article>

        <article class="overview-stat">
          <div class="overview-stat__label">
            <AppIcon name="review" :size="14" />
            到期复习
          </div>
          <div class="overview-stat__value">{{ formatNumber(today.due_review) }}</div>
          <p class="overview-stat__sub">今日已复习 {{ formatNumber(today.review_done) }} 张</p>
        </article>

        <article class="overview-stat">
          <div class="overview-stat__label">
            <AppIcon name="check" :size="14" />
            已复习
          </div>
          <div class="overview-stat__value">{{ formatNumber(today.review_done) }}</div>
          <p class="overview-stat__sub">
            上限 {{ formatNumber(today.review_limit) }} · 剩余
            {{ formatNumber(today.review_remaining) }}
          </p>
        </article>

        <article class="overview-stat">
          <div class="overview-stat__label">
            <AppIcon name="library" :size="14" />
            活跃卡片
          </div>
          <div class="overview-stat__value">{{ formatNumber(overview.totals.active_cards) }}</div>
          <p class="overview-stat__sub">其中新卡 {{ formatNumber(overview.totals.new_cards) }} 张</p>
        </article>

        <article class="overview-stat">
          <div class="overview-stat__label">
            <AppIcon name="alert" :size="14" />
            孤儿卡片
          </div>
          <div class="overview-stat__value">{{ formatNumber(overview.totals.orphaned_cards) }}</div>
          <p class="overview-stat__sub">笔记改动后暂存的卡片</p>
        </article>
      </div>

      <div class="overview-notices">
        <p v-if="limitMessages?.newLimitMessage" class="overview-notice overview-notice--warning">
          {{ limitMessages.newLimitMessage }}
        </p>
        <p v-if="limitMessages?.reviewLimitMessage" class="overview-notice overview-notice--warning">
          {{ limitMessages.reviewLimitMessage }}
        </p>
        <p class="overview-next-due">
          <AppIcon name="clock" :size="14" />
          <span v-if="nextDueAt">
            下次到期：{{ nextDueLabel }}
            <template v-if="nextDueCountdown && nextDueCountdown !== '已到期'">
              （{{ nextDueCountdown }}后）
            </template>
          </span>
          <span v-else>下次到期：暂无</span>
        </p>
      </div>

      <div class="overview-queue">
        <div v-if="review.isQueueLoading" class="review-state" role="status">
          <span class="spinner" />
          <span>正在检查待复习队列…</span>
        </div>

        <template v-else-if="emptyReason">
          <div class="overview-empty" role="status" :data-reason="emptyReason.reason">
            <div class="overview-empty__icon">
              <AppIcon :name="emptyReason.reason === 'no_cards' ? 'notes' : 'check'" :size="18" />
            </div>
            <div class="overview-empty__body">
              <p class="overview-empty__message">{{ emptyReason.message }}</p>
              <p v-if="emptyReason.hint" class="overview-empty__hint">{{ emptyReason.hint }}</p>
            </div>
          </div>
          <div class="overview-queue__actions">
            <button
              v-if="emptyReason.reason === 'no_cards'"
              type="button"
              class="primary-button"
              @click="goToNotes"
            >
              <AppIcon name="notes" :size="14" />
              去笔记添加卡片
            </button>
            <button
              v-else
              type="button"
              class="ghost-button"
              :disabled="isRefreshing"
              @click="refreshAll"
            >
              <AppIcon name="refresh" :size="14" />
              重新检查
            </button>
          </div>
        </template>

        <div v-else class="overview-queue__ready">
          <div>
            <p class="overview-queue__title">队列已就绪</p>
            <p class="overview-queue__hint">
              当前待复习 {{ review.queue.length }} 张，开始后将逐张显示正面、翻面并评分。
            </p>
          </div>
          <button
            type="button"
            class="primary-button overview-start"
            :disabled="isRefreshing || !hasQueueItems"
            @click="startReview"
          >
            <AppIcon name="review" :size="15" />
            {{ hasQueueItems ? `开始复习（${review.queue.length} 张）` : '开始复习' }}
          </button>
        </div>
      </div>
    </template>
  </section>
</template>

<style scoped>
.review-overview {
  display: flex;
  flex-direction: column;
  gap: 20px;
  padding: 22px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
}

.review-overview__header {
  display: flex;
  gap: 16px;
  align-items: flex-start;
  justify-content: space-between;
}

.review-overview__title {
  font-size: 17px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.review-overview__subtitle {
  margin-top: 4px;
  color: var(--color-text-muted);
  font-size: 12px;
}

.review-overview__refresh {
  height: 32px;
  padding: 0 12px;
  font-size: 12px;
}

.review-alert {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 10px 12px;
  color: var(--color-danger);
  font-size: 12px;
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger-soft);
  border-radius: var(--radius-md);
}

.review-alert__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.review-alert__action {
  flex: 0 0 auto;
  padding: 0;
  color: var(--color-danger);
  font-size: 12px;
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 3px;
  background: none;
  border: none;
}

.review-state {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
  padding: 18px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.review-state--block {
  flex-direction: column;
  padding: 30px 16px;
  text-align: center;
}

.overview-hero {
  display: flex;
  gap: 16px;
  align-items: stretch;
  justify-content: space-between;
  padding: 18px 20px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.overview-hero__main {
  min-width: 0;
}

.overview-hero__eyebrow {
  color: var(--color-text-muted);
  font-size: 11.5px;
  font-weight: 600;
  letter-spacing: 0.04em;
}

.overview-hero__value {
  margin-top: 4px;
  color: var(--color-text);
  font-size: 32px;
  font-weight: 700;
  line-height: 1.15;
  letter-spacing: -0.03em;
}

.overview-hero__value span {
  color: var(--color-text-muted);
  font-size: 16px;
  font-weight: 500;
  letter-spacing: 0;
}

.overview-hero__hint {
  margin-top: 8px;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.65;
}

.overview-streak {
  display: flex;
  flex: 0 0 auto;
  gap: 10px;
  align-items: center;
  align-self: center;
  padding: 10px 14px;
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: var(--radius-md);
}

.overview-streak__text {
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.overview-streak__text span {
  color: var(--color-text-secondary);
  font-size: 11px;
}

.overview-streak__text strong {
  font-size: 15px;
  font-weight: 650;
}

.overview-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(148px, 1fr));
  gap: 10px;
}

.overview-stat {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  padding: 13px 14px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.overview-stat__label {
  display: flex;
  gap: 6px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11.5px;
  font-weight: 500;
}

.overview-stat__value {
  color: var(--color-text);
  font-size: 22px;
  font-weight: 650;
  line-height: 1.25;
}

.overview-stat__sub {
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.overview-notices {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.overview-notice {
  padding: 9px 12px;
  font-size: 12px;
  line-height: 1.5;
  border-radius: var(--radius-md);
}

.overview-notice--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border: 1px solid var(--color-warning-soft);
}

.overview-next-due {
  display: flex;
  gap: 7px;
  align-items: center;
  color: var(--color-text-secondary);
  font-size: 12px;
}

.overview-queue {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding-top: 4px;
}

.overview-empty {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  padding: 16px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.overview-empty__icon {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 38px;
  height: 38px;
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: var(--radius-md);
}

.overview-empty__body {
  min-width: 0;
}

.overview-empty__message {
  color: var(--color-text);
  font-size: 13px;
  font-weight: 550;
  line-height: 1.6;
  white-space: pre-line;
}

.overview-empty__hint {
  margin-top: 4px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.overview-queue__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  justify-content: flex-end;
}

.overview-queue__ready {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
  align-items: center;
  justify-content: space-between;
  padding: 15px 16px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.overview-queue__title {
  color: var(--color-text);
  font-size: 13px;
  font-weight: 600;
}

.overview-queue__hint {
  margin-top: 3px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.overview-start {
  min-width: 160px;
}

@media (max-width: 640px) {
  .review-overview {
    padding: 16px;
  }

  .review-overview__header,
  .overview-hero {
    flex-wrap: wrap;
  }

  .overview-streak {
    align-self: stretch;
  }

  .overview-queue__ready,
  .overview-start {
    width: 100%;
  }

  .overview-start {
    min-width: 0;
  }
}
</style>
