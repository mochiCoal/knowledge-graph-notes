<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { parseReviewError, reviewApi } from '@/services/review'
import type { ReviewStatsResult } from '@/types/review'
import { formatNumber } from '@/utils/format'
import {
  REVIEW_STATS_DEFAULT_DAYS,
  REVIEW_STATS_RANGE_OPTIONS,
  buildReviewDailyChart,
  buildReviewForecastChart,
  buildReviewPhaseBreakdown,
  formatReviewDayLabel,
  formatReviewPercent,
  normalizeReviewStatsDays,
  summarizeReviewDaily,
} from '@/utils/review'

const selectedDays = ref<number>(REVIEW_STATS_DEFAULT_DAYS)
const stats = ref<ReviewStatsResult | null>(null)
const isLoading = ref(false)
const errorMessage = ref<string | null>(null)

let requestToken = 0

const summary = computed(() => (stats.value ? summarizeReviewDaily(stats.value.daily) : null))
const dailyChart = computed(() =>
  stats.value ? buildReviewDailyChart(stats.value.daily) : [],
)
const forecastChart = computed(() =>
  stats.value ? buildReviewForecastChart(stats.value.forecast) : [],
)
const phaseBreakdown = computed(() =>
  buildReviewPhaseBreakdown(stats.value?.phase_counts),
)
const hasDailyActivity = computed(() => (summary.value?.reviewedTotal ?? 0) > 0)
const forecastTotal = computed(() =>
  forecastChart.value.reduce((sum, item) => sum + item.dueCount, 0),
)
const dailyLabelStep = computed(() => {
  if (selectedDays.value <= 7) return 1
  if (selectedDays.value <= 30) return 5
  if (selectedDays.value <= 90) return 15
  return 60
})

function chartDensityClass(): string {
  if (selectedDays.value > 90) return 'is-year'
  if (selectedDays.value > 30) return 'is-quarter'
  return ''
}

function showDayLabel(index: number, total: number): boolean {
  if (total <= 7) return true
  return index === 0 || index === total - 1 || index % dailyLabelStep.value === 0
}

function dailyTooltip(index: number): string {
  const day = stats.value?.daily[index]
  if (!day) return ''
  return (
    `${day.day_key}：共 ${day.reviewed_total} 次（新卡 ${day.new_learned}、` +
    `复习 ${day.review_done}、学习/重学 ${day.learning_reviews}），` +
    `忘记 ${day.again_count} 次，忘记率 ${formatReviewPercent(day.again_rate)}`
  )
}

async function loadStats(days: number = selectedDays.value): Promise<void> {
  const token = ++requestToken
  const normalizedDays = normalizeReviewStatsDays(days)
  isLoading.value = true
  errorMessage.value = null
  try {
    const result = await reviewApi.getReviewStats(normalizedDays)
    if (token !== requestToken) return
    stats.value = result
  } catch (error) {
    if (token !== requestToken) return
    stats.value = null
    errorMessage.value = parseReviewError(error).message
  } finally {
    if (token === requestToken) {
      isLoading.value = false
    }
  }
}

function selectRange(days: number): void {
  if (isLoading.value && days === selectedDays.value) return
  selectedDays.value = normalizeReviewStatsDays(days)
  void loadStats(selectedDays.value)
}

function retry(): void {
  if (isLoading.value) return
  void loadStats(selectedDays.value)
}

onMounted(() => {
  void loadStats(selectedDays.value)
})

onBeforeUnmount(() => {
  requestToken += 1
})
</script>

<template>
  <section class="stats-panel" aria-label="复习统计">
    <header class="stats-header">
      <div>
        <h2>复习统计</h2>
        <p>汇总所选区间内的复习日志、阶段分布与未来 7 天到期预测。</p>
      </div>
      <div class="stats-ranges" role="group" aria-label="统计区间">
        <button
          v-for="days in REVIEW_STATS_RANGE_OPTIONS"
          :key="days"
          type="button"
          class="stats-range"
          :class="{ 'is-active': selectedDays === days }"
          :aria-pressed="selectedDays === days"
          :disabled="isLoading"
          @click="selectRange(days)"
        >
          {{ days }} 天
        </button>
      </div>
    </header>

    <div v-if="errorMessage" class="stats-alert" role="alert">
      <AppIcon name="alert" :size="15" />
      <span class="stats-alert__text">{{ errorMessage }}</span>
      <button type="button" class="stats-alert__retry" :disabled="isLoading" @click="retry">
        重试
      </button>
    </div>

    <div v-if="isLoading && !stats" class="stats-state" role="status">
      <span class="spinner" />
      <span>正在加载复习统计…</span>
    </div>

    <div v-else-if="!stats" class="stats-state stats-state--block">
      <AppIcon name="chart" :size="22" />
      <p>暂时无法获取复习统计。</p>
      <button type="button" class="ghost-button" :disabled="isLoading" @click="retry">
        再试一次
      </button>
    </div>

    <template v-else>
      <div v-if="isLoading" class="stats-refreshing" role="status">
        <span class="spinner" />
        <span>正在更新统计…</span>
      </div>

      <div v-if="summary" class="stats-summary" aria-label="区间汇总">
        <article class="summary-tile">
          <span class="summary-tile__label">复习总次数</span>
          <strong>{{ formatNumber(summary.reviewedTotal) }}</strong>
        </article>
        <article class="summary-tile">
          <span class="summary-tile__label">新卡学习</span>
          <strong>{{ formatNumber(summary.newLearned) }}</strong>
        </article>
        <article class="summary-tile">
          <span class="summary-tile__label">复习完成</span>
          <strong>{{ formatNumber(summary.reviewDone) }}</strong>
        </article>
        <article class="summary-tile">
          <span class="summary-tile__label">学习 / 重学</span>
          <strong>{{ formatNumber(summary.learningReviews) }}</strong>
        </article>
        <article class="summary-tile">
          <span class="summary-tile__label">忘记次数</span>
          <strong>{{ formatNumber(summary.againCount) }}</strong>
        </article>
        <article class="summary-tile">
          <span class="summary-tile__label">忘记率</span>
          <strong>{{ formatReviewPercent(summary.againRate) }}</strong>
          <span class="summary-tile__sub">忘记次数 / 复习总次数</span>
        </article>
        <article class="summary-tile">
          <span class="summary-tile__label">活跃天数</span>
          <strong>{{ formatNumber(summary.activeDays) }} / {{ stats.days }}</strong>
        </article>
      </div>

      <section class="stats-card" aria-label="每日复习趋势">
        <header class="stats-card__head">
          <div>
            <h3>每日复习趋势</h3>
            <p>最近 {{ stats.days }} 天 · 鼠标悬停或查看下方数据表</p>
          </div>
          <div class="chart-legend" aria-hidden="true">
            <span class="chart-legend__item is-new">新卡</span>
            <span class="chart-legend__item is-review">复习</span>
            <span class="chart-legend__item is-learning">学习/重学</span>
          </div>
        </header>

        <div v-if="!hasDailyActivity" class="stats-empty">
          所选区间内暂无复习记录，完成一次评分后会在这里出现趋势。
        </div>

        <div v-else class="chart-scroll" role="img" :aria-label="`最近 ${stats.days} 天每日复习趋势`">
          <div class="daily-chart" :class="chartDensityClass()">
            <div
              v-for="(point, index) in dailyChart"
              :key="point.day_key"
              class="daily-bar"
              :title="dailyTooltip(index)"
              :aria-label="dailyTooltip(index)"
            >
              <div class="daily-bar__plot">
                <div
                  class="daily-bar__stack"
                  :style="{ height: `${point.heightPercent}%` }"
                >
                  <span
                    v-for="segment in point.segments"
                    :key="segment.key"
                    class="daily-bar__segment"
                    :class="`is-${segment.key}`"
                    :style="{ height: `${segment.sharePercent}%` }"
                  />
                </div>
              </div>
              <span class="daily-bar__label">
                {{ showDayLabel(index, dailyChart.length) ? point.label : '' }}
              </span>
            </div>
          </div>
        </div>

        <details class="stats-table-details">
          <summary>查看每日数据表</summary>
          <div class="stats-table-scroll">
            <table class="stats-table">
              <thead>
                <tr>
                  <th scope="col">日期</th>
                  <th scope="col">总次数</th>
                  <th scope="col">新卡</th>
                  <th scope="col">复习</th>
                  <th scope="col">学习/重学</th>
                  <th scope="col">忘记</th>
                  <th scope="col">忘记率</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="day in stats.daily" :key="day.day_key">
                  <th scope="row">{{ day.day_key }}</th>
                  <td>{{ day.reviewed_total }}</td>
                  <td>{{ day.new_learned }}</td>
                  <td>{{ day.review_done }}</td>
                  <td>{{ day.learning_reviews }}</td>
                  <td>{{ day.again_count }}</td>
                  <td>{{ formatReviewPercent(day.again_rate) }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </details>
      </section>

      <div class="stats-columns">
        <section class="stats-card" aria-label="卡片阶段分布">
          <header class="stats-card__head">
            <div>
              <h3>阶段分布</h3>
              <p>全部卡片共 {{ formatNumber(phaseBreakdown.total) }} 张</p>
            </div>
          </header>

          <div v-if="phaseBreakdown.total === 0" class="stats-empty">暂无卡片数据。</div>
          <ul v-else class="phase-list">
            <li v-for="item in phaseBreakdown.items" :key="item.key" class="phase-row">
              <div class="phase-row__top">
                <span class="phase-row__label">
                  <span class="phase-dot" :class="`is-${item.key}`" aria-hidden="true" />
                  {{ item.label }}
                </span>
                <span class="phase-row__value">
                  {{ formatNumber(item.count) }}
                  <span class="phase-row__percent">{{ formatReviewPercent(item.percent / 100) }}</span>
                </span>
              </div>
              <div class="phase-track" aria-hidden="true">
                <div
                  class="phase-track__fill"
                  :class="`is-${item.key}`"
                  :style="{ width: `${item.percent}%` }"
                />
              </div>
            </li>
          </ul>
        </section>

        <section class="stats-card" aria-label="未来 7 天到期预测">
          <header class="stats-card__head">
            <div>
              <h3>未来 7 天预测</h3>
              <p>预计到期 {{ formatNumber(forecastTotal) }} 张（不含新卡）</p>
            </div>
          </header>

          <div class="forecast-chart" role="img" aria-label="未来 7 天到期预测">
            <div
              v-for="point in forecastChart"
              :key="point.day_key"
              class="forecast-col"
              :title="`${point.day_key}：预计到期 ${point.dueCount} 张`"
            >
              <span class="forecast-col__count">{{ point.dueCount }}</span>
              <div class="forecast-col__plot">
                <div
                  class="forecast-col__bar"
                  :style="{ height: `${Math.max(point.heightPercent, point.dueCount > 0 ? 4 : 0)}%` }"
                />
              </div>
              <span class="forecast-col__label">{{ formatReviewDayLabel(point.day_key) }}</span>
            </div>
          </div>
          <p v-if="forecastTotal === 0" class="stats-empty stats-empty--inline">
            未来 7 天暂无到期卡片。
          </p>
        </section>
      </div>
    </template>
  </section>
</template>

<style scoped>
.stats-panel {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
  padding: 22px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
}

.stats-header {
  display: flex;
  flex-wrap: wrap;
  gap: 12px 16px;
  align-items: flex-start;
  justify-content: space-between;
}

.stats-header h2 {
  font-size: 17px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.stats-header p {
  margin-top: 4px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.stats-ranges {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 3px;
  padding: 3px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.stats-range {
  height: 28px;
  padding: 0 11px;
  color: var(--color-text-secondary);
  font-size: 12px;
  font-weight: 500;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.stats-range:hover:not(:disabled) {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.stats-range.is-active {
  color: var(--color-text);
  font-weight: 600;
  background: var(--color-surface);
  border-color: var(--color-border);
  box-shadow: var(--shadow-sm);
}

.stats-range:disabled {
  cursor: progress;
  opacity: 0.65;
}

.stats-alert {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 10px 12px;
  color: var(--color-danger);
  font-size: 12px;
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger);
  border-radius: var(--radius-md);
}

.stats-alert__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.stats-alert__retry {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 12px;
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 3px;
  background: none;
  border: none;
}

.stats-state {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
  padding: 48px 16px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.stats-state--block {
  flex-direction: column;
  text-align: center;
}

.stats-refreshing {
  display: flex;
  gap: 7px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.stats-summary {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(140px, 100%), 1fr));
  gap: 10px;
}

.summary-tile {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  padding: 12px 14px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.summary-tile__label {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.summary-tile strong {
  overflow: hidden;
  color: var(--color-text);
  font-size: 20px;
  font-weight: 650;
  line-height: 1.3;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.summary-tile__sub {
  color: var(--color-text-muted);
  font-size: 10.5px;
  line-height: 1.4;
}

.stats-card {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
  padding: 16px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.stats-card__head {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 12px;
  align-items: flex-start;
  justify-content: space-between;
}

.stats-card__head h3 {
  font-size: 13.5px;
  font-weight: 600;
}

.stats-card__head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.chart-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11px;
}

.chart-legend__item {
  display: inline-flex;
  gap: 5px;
  align-items: center;
}

.chart-legend__item::before {
  width: 8px;
  height: 8px;
  content: '';
  border-radius: 2px;
}

.chart-legend__item.is-new::before {
  background: var(--color-accent);
}

.chart-legend__item.is-review::before {
  background: var(--color-success);
}

.chart-legend__item.is-learning::before {
  background: var(--color-warning);
}

.chart-scroll {
  max-width: 100%;
  padding-bottom: 4px;
  overflow-x: auto;
  overflow-y: hidden;
}

.daily-chart {
  display: flex;
  gap: 4px;
  align-items: flex-end;
  min-width: 100%;
  height: 170px;
  padding-top: 4px;
}

.daily-chart.is-quarter {
  min-width: 620px;
}

.daily-chart.is-year {
  min-width: 980px;
}

.daily-bar {
  display: flex;
  flex: 1 0 8px;
  flex-direction: column;
  gap: 6px;
  align-items: stretch;
  min-width: 8px;
  height: 100%;
}

.daily-bar__plot {
  display: flex;
  flex: 1;
  align-items: flex-end;
  justify-content: center;
  min-height: 0;
}

.daily-bar__stack {
  display: flex;
  flex-direction: column-reverse;
  width: 100%;
  max-width: 22px;
  min-height: 2px;
  overflow: hidden;
  background: var(--color-surface-soft);
  border-radius: 3px 3px 1px 1px;
}

.daily-bar__segment {
  display: block;
  flex: 0 0 auto;
  width: 100%;
  min-height: 0;
}

.daily-bar__segment.is-new {
  background: var(--color-accent);
}

.daily-bar__segment.is-review {
  background: var(--color-success);
}

.daily-bar__segment.is-learning {
  background: var(--color-warning);
}

.daily-bar__label {
  height: 14px;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 9.5px;
  line-height: 14px;
  text-align: center;
  white-space: nowrap;
}

.stats-table-details {
  min-width: 0;
  color: var(--color-text-secondary);
  font-size: 12px;
}

.stats-table-details summary {
  width: fit-content;
  cursor: pointer;
  color: var(--color-accent-strong);
  font-weight: 500;
  list-style-position: inside;
}

.stats-table-scroll {
  max-width: 100%;
  max-height: 260px;
  margin-top: 10px;
  overflow: auto;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.stats-table {
  width: 100%;
  min-width: 520px;
  font-size: 11.5px;
  border-collapse: collapse;
}

.stats-table th,
.stats-table td {
  padding: 6px 10px;
  text-align: left;
  white-space: nowrap;
  border-bottom: 1px solid var(--color-border);
}

.stats-table thead th {
  position: sticky;
  top: 0;
  color: var(--color-text-secondary);
  font-weight: 600;
  background: var(--color-surface-soft);
}

.stats-table tbody th {
  color: var(--color-text);
  font-weight: 500;
}

.stats-table tr:last-child th,
.stats-table tr:last-child td {
  border-bottom: none;
}

.stats-empty {
  padding: 18px 12px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.6;
  text-align: center;
  background: var(--color-surface-soft);
  border: 1px dashed var(--color-border);
  border-radius: var(--radius-md);
}

.stats-empty--inline {
  padding: 8px 10px;
}

.stats-columns {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 14px;
}

.phase-list {
  display: flex;
  flex-direction: column;
  gap: 11px;
}

.phase-row {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.phase-row__top {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 8px;
  align-items: baseline;
  justify-content: space-between;
  font-size: 12px;
}

.phase-row__label {
  display: inline-flex;
  gap: 6px;
  align-items: center;
  color: var(--color-text-secondary);
}

.phase-row__value {
  color: var(--color-text);
  font-weight: 600;
}

.phase-row__percent {
  margin-left: 4px;
  color: var(--color-text-muted);
  font-size: 11px;
  font-weight: 400;
}

.phase-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
}

.phase-dot.is-new,
.phase-track__fill.is-new {
  background: var(--color-accent);
}

.phase-dot.is-learning,
.phase-track__fill.is-learning {
  background: var(--color-warning);
}

.phase-dot.is-relearning,
.phase-track__fill.is-relearning {
  background: var(--color-danger);
}

.phase-dot.is-review,
.phase-track__fill.is-review {
  background: var(--color-success);
}

.phase-dot.is-orphaned,
.phase-track__fill.is-orphaned {
  background: var(--color-text-muted);
}

.phase-track {
  height: 6px;
  overflow: hidden;
  background: var(--color-surface-soft);
  border-radius: 999px;
}

.phase-track__fill {
  height: 100%;
  border-radius: inherit;
  transition: width var(--transition-base);
}

.forecast-chart {
  display: flex;
  gap: 6px;
  align-items: flex-end;
  height: 160px;
  padding-top: 4px;
}

.forecast-col {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  gap: 5px;
  align-items: center;
  min-width: 0;
  height: 100%;
}

.forecast-col__count {
  color: var(--color-text);
  font-size: 11px;
  font-weight: 600;
}

.forecast-col__plot {
  display: flex;
  flex: 1;
  align-items: flex-end;
  justify-content: center;
  width: 100%;
  min-height: 0;
}

.forecast-col__bar {
  width: 100%;
  max-width: 28px;
  background: var(--color-accent);
  border-radius: 4px 4px 1px 1px;
  opacity: 0.85;
}

.forecast-col__label {
  overflow: hidden;
  width: 100%;
  color: var(--color-text-muted);
  font-size: 10px;
  text-align: center;
  white-space: nowrap;
}

@media (max-width: 760px) {
  .stats-columns {
    grid-template-columns: minmax(0, 1fr);
  }
}

@media (max-width: 520px) {
  .stats-panel {
    padding: 16px;
  }

  .stats-ranges {
    width: 100%;
  }

  .stats-range {
    flex: 1 1 auto;
    padding: 0 8px;
  }

  .stats-card {
    padding: 13px;
  }

  .forecast-chart {
    gap: 3px;
  }

  .forecast-col__label {
    font-size: 9px;
  }
}
</style>
