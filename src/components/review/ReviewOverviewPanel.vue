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
  summarizeReviewQueueBatch,
} from '@/utils/review'

const review = useReviewStore()
const router = useRouter()

const emit = defineEmits<{
  'clear-scope': []
}>()

const now = ref(Date.now())
let clockTimer: number | null = null
let lastAutoRefreshKey: string | null = null

const overview = computed(() => review.overview)
const today = computed(() => review.overview?.today ?? null)
const totals = computed(() => review.overview?.totals ?? null)
const hasQueueItems = computed(() => review.queue.length > 0)
const isScoped = computed(() => review.queueScope !== null)
const scopedEmpty = computed(
  () => isScoped.value && review.queue.length === 0 && !review.isQueueLoading,
)
const queueBatch = computed(() =>
  summarizeReviewQueueBatch(review.queue.length, review.queueCounts),
)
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

function clearScope(): void {
  emit('clear-scope')
}
</script>

<template>
  <section class="review-overview" aria-label="今日复习概览">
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
      <div class="overview-queue">
        <div v-if="review.isQueueLoading" class="review-state" role="status">
          <span class="spinner" />
          <span>正在检查待复习队列…</span>
        </div>

        <template v-else-if="scopedEmpty">
          <div class="overview-empty" role="status" data-reason="scoped_empty">
            <div class="overview-empty__icon">
              <AppIcon name="check" :size="18" />
            </div>
            <div class="overview-empty__body">
              <p class="overview-empty__message">当前知识点暂无待学 / 待复习卡片</p>
              <p class="overview-empty__hint">
                每日额度仍按全局计算；可以切换到全部队列，或回到笔记继续添加卡片。
              </p>
            </div>
          </div>
          <div class="overview-queue__actions">
            <button type="button" class="ghost-button" @click="clearScope">
              <AppIcon name="review" :size="14" />
              查看全部队列
            </button>
            <button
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
            <p class="overview-queue__title">
              <template v-if="queueBatch.truncated">
                本批 {{ formatNumber(queueBatch.batchCount) }} 张 · 今日可学 {{ formatNumber(queueBatch.totalLearnable) }} 张
              </template>
              <template v-else>待复习 {{ formatNumber(queueBatch.batchCount) }} 张</template>
            </p>
            <p class="overview-queue__hint">
              到期学习 {{ formatNumber(today.due_learning) }} 张 · 到期复习 {{ formatNumber(today.due_review) }} 张
            </p>
          </div>
          <button
            type="button"
            class="primary-button overview-start"
            :disabled="isRefreshing || !hasQueueItems"
            @click="startReview"
          >
            <AppIcon name="review" :size="15" />
            开始复习
          </button>
        </div>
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

      <section class="overview-progress" aria-label="今日进度">
        <header>
          <h2>今日进度</h2>
          <span>连续复习 {{ overview.streak_days }} 天</span>
          <button type="button" class="ghost-button" :disabled="isRefreshing" @click="refreshAll">
            <span v-if="isRefreshing" class="spinner" />
            <AppIcon v-else name="refresh" :size="14" />
            {{ isRefreshing ? '刷新中…' : '刷新' }}
          </button>
        </header>
        <div class="overview-grid">
          <div class="progress-item">
            <p>已复习 <strong>{{ formatNumber(today.review_done) }}</strong> / {{ formatNumber(today.review_limit) }}</p>
            <progress aria-label="今日复习进度" :max="today.review_limit || 1" :value="today.review_done" />
            <span>剩余额度 {{ formatNumber(today.review_remaining) }} 张</span>
          </div>
          <div class="progress-item">
            <p>已学新卡 <strong>{{ formatNumber(today.new_done) }}</strong> / {{ formatNumber(today.new_limit) }}</p>
            <progress aria-label="今日新卡进度" :max="today.new_limit || 1" :value="today.new_done" />
            <span>剩余额度 {{ formatNumber(today.new_remaining) }} 张</span>
          </div>
        </div>
        <p>{{ resetLabel }}</p>
      </section>

      <details class="overview-details">
        <summary>卡片明细</summary>
        <dl>
          <div><dt>到期学习</dt><dd>{{ formatNumber(today.due_learning) }}</dd></div>
          <div><dt>到期复习</dt><dd>{{ formatNumber(today.due_review) }}</dd></div>
          <div><dt>活跃卡片</dt><dd>{{ formatNumber(overview.totals.active_cards) }}（含新卡 {{ formatNumber(overview.totals.new_cards) }} 张）</dd></div>
          <div><dt>孤儿卡片（笔记改动后暂存）</dt><dd>{{ formatNumber(overview.totals.orphaned_cards) }}</dd></div>
        </dl>
      </details>
    </template>
  </section>
</template>

<style scoped>
.review-overview {
  display: flex;
  flex-direction: column;
  gap: 14px;
  overflow-wrap: anywhere;
  font-variant-numeric: tabular-nums;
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

.overview-queue, .overview-queue__ready, .overview-empty, .overview-progress header {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 14px;
}
.overview-queue {
  padding: 24px clamp(18px, 2cqi, 36px);
  background: var(--color-surface-soft);
  border-left: 3px solid var(--color-accent);
  justify-content: space-between;
}
.overview-queue__ready { width: 100%; justify-content: space-between; }
.overview-start { height: 40px; padding-inline: 22px; font-size: 14px; }
.overview-empty { flex: 1 1 240px; flex-wrap: nowrap; }
.overview-empty__icon { color: var(--color-accent); }
.overview-queue__title, .overview-empty__message { font-size: 20px; font-weight: 600; }
.overview-queue__hint, .overview-empty__hint { margin-top: 6px; color: var(--color-text-secondary); }
.overview-notices, .overview-progress, .overview-details {
  font-size: 13px;
  color: var(--color-text-muted);
}
.overview-notice--warning { padding: 6px 0; color: var(--color-warning); }
.overview-next-due { display: flex; gap: 6px; align-items: center; }
.overview-progress, .overview-details { padding-block: 18px; border-top: 1px solid var(--color-border); }
.overview-progress h2 { font-size: var(--font-section); color: var(--color-text); }
.overview-progress button { margin-left: auto; height: 30px; }
.overview-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(280px, 100%), 1fr));
  gap: 18px 5%;
  margin: 18px 0;
}
.progress-item p { color: var(--color-text-secondary); font-size: 14px; }
.progress-item strong { font-size: 18px; margin-left: 8px; color: var(--color-text); }
.progress-item progress {
  display: block;
  width: 100%;
  height: 6px;
  margin: 10px 0;
  appearance: none;
  border: 0;
  border-radius: 4px;
  overflow: hidden;
  accent-color: var(--color-accent);
}
.progress-item progress::-webkit-progress-bar { background: var(--color-surface-hover); }
.progress-item progress::-webkit-progress-value { background: var(--color-accent); }
.overview-details summary { cursor: pointer; color: var(--color-text-secondary); font-size: 14px; }
.overview-details dl { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(250px, 100%), 1fr)); gap: 8px 32px; }
.overview-details dl div { display: flex; justify-content: space-between; gap: 6px; }
.overview-details dd { color: var(--color-text); margin: 0; }
</style>
