<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import PageHeader from '@/components/common/PageHeader.vue'
import type { IconName } from '@/components/common/icons'
import ReviewCardBrowser from '@/components/review/ReviewCardBrowser.vue'
import ReviewOverviewPanel from '@/components/review/ReviewOverviewPanel.vue'
import ReviewSession from '@/components/review/ReviewSession.vue'
import ReviewSettingsPanel from '@/components/review/ReviewSettingsPanel.vue'
import ReviewStatsPanel from '@/components/review/ReviewStatsPanel.vue'
import { useReviewStore } from '@/stores/review'
import {
  buildGlobalReviewRoute,
  parseReviewRouteQuery,
  type ParsedReviewRoute,
  type ReviewTabValue,
} from '@/utils/reviewRoute'

type ReviewTab = ReviewTabValue

interface ReviewTabItem {
  value: ReviewTab
  label: string
  icon: IconName
}

const route = useRoute()
const router = useRouter()
const review = useReviewStore()

const tabItems: ReviewTabItem[] = [
  { value: 'today', label: '今日', icon: 'clock' },
  { value: 'cards', label: '卡片', icon: 'library' },
  { value: 'stats', label: '统计', icon: 'chart' },
  { value: 'settings', label: '设置', icon: 'settings' },
]

const parsedRoute = computed<ParsedReviewRoute>(() =>
  parseReviewRouteQuery(route.query as Record<string, unknown>),
)

const activeTab = ref<ReviewTab>(parsedRoute.value.tab)
const scopedPointId = computed(() =>
  parsedRoute.value.tab === 'today' ? parsedRoute.value.pointId : null,
)
const scopeBannerText = computed(() => {
  if (!scopedPointId.value) return ''
  return parsedRoute.value.includeDescendants
    ? '仅显示该知识点（含子知识点）的卡片；每日额度仍按全局计算'
    : '仅显示该知识点的卡片；每日额度仍按全局计算'
})

function applyRoute(parsed: ParsedReviewRoute): void {
  if (review.isSessionActive) {
    void review.loadOverview()
    return
  }
  if (parsed.tab === 'today' && parsed.pointId) {
    void review.refreshAfterMutation({
      knowledgePointId: parsed.pointId,
      includeDescendants: parsed.includeDescendants,
    })
    return
  }
  void review.refreshAfterMutation(null)
}

watch(
  parsedRoute,
  (parsed) => {
    activeTab.value = parsed.tab
    applyRoute(parsed)
  },
  { immediate: true },
)

function selectTab(tab: ReviewTab): void {
  activeTab.value = tab
}

function clearScope(): void {
  void router.replace(buildGlobalReviewRoute('today'))
  void review.refreshAfterMutation(null)
}

function onTabKeydown(event: KeyboardEvent): void {
  const keys = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End']
  if (!keys.includes(event.key)) return
  event.preventDefault()
  const index = tabItems.findIndex((item) => item.value === activeTab.value)
  let next = index
  if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
    next = (index + tabItems.length - 1) % tabItems.length
  }
  if (event.key === 'ArrowDown' || event.key === 'ArrowRight') {
    next = (index + 1) % tabItems.length
  }
  if (event.key === 'Home') next = 0
  if (event.key === 'End') next = tabItems.length - 1
  activeTab.value = tabItems[next].value
  const buttons = (event.currentTarget as HTMLElement).parentElement?.querySelectorAll<HTMLButtonElement>(
    '[role="tab"]',
  )
  buttons?.[next]?.focus()
}

async function handleExitSession(): Promise<void> {
  review.resetSession()
  await review.refreshAfterMutation()
}
</script>

<template>
  <div class="page review-page">
    <PageHeader title="复习" />

    <div class="review-tabs" role="tablist" aria-label="复习视图">
      <button
        v-for="item in tabItems"
        :id="`review-tab-${item.value}`"
        :key="item.value"
        type="button"
        role="tab"
        class="review-tab"
        :class="{ 'is-active': activeTab === item.value }"
        :aria-selected="activeTab === item.value"
        :aria-controls="`review-panel-${item.value}`"
        :tabindex="activeTab === item.value ? 0 : -1"
        @click="selectTab(item.value)"
        @keydown="onTabKeydown"
      >
        <AppIcon :name="item.icon" :size="15" />
        <span>{{ item.label }}</span>
      </button>
    </div>

    <section
      v-if="activeTab === 'today'"
      id="review-panel-today"
      role="tabpanel"
      aria-labelledby="review-tab-today"
      class="review-panel"
    >
      <div v-if="scopedPointId" class="review-scope-banner" role="status">
        <AppIcon name="folder" :size="14" />
        <span class="review-scope-banner__text">{{ scopeBannerText }}</span>
        <button type="button" class="review-scope-banner__clear" @click="clearScope">
          查看全部队列
        </button>
      </div>
      <ReviewSession v-if="review.isSessionActive" @exit="handleExitSession" />
      <ReviewOverviewPanel v-else @clear-scope="clearScope" />
    </section>

    <section
      v-else-if="activeTab === 'cards'"
      id="review-panel-cards"
      role="tabpanel"
      aria-labelledby="review-tab-cards"
      class="review-panel"
    >
      <ReviewCardBrowser :initial-course-id="parsedRoute.courseId" />
    </section>

    <section
      v-else-if="activeTab === 'stats'"
      id="review-panel-stats"
      role="tabpanel"
      aria-labelledby="review-tab-stats"
      class="review-panel"
    >
      <ReviewStatsPanel />
    </section>

    <section
      v-else
      id="review-panel-settings"
      role="tabpanel"
      aria-labelledby="review-tab-settings"
      class="review-panel"
    >
      <ReviewSettingsPanel />
    </section>
  </div>
</template>

<style scoped>
.review-tabs {
  display: flex;
  gap: 24px;
  border-bottom: 1px solid var(--color-border);
}
.review-tab {
  display: inline-flex;
  font-weight: 500;
  gap: 6px;
  align-items: center;
  padding: 0 4px 10px;
  margin-bottom: -1px;
  color: var(--color-text-secondary);
  background: transparent;
  border: 0;
  border-bottom: 2px solid transparent;
}
.review-tab:hover { color: var(--color-accent); }
.review-tab.is-active {
  color: var(--color-accent-strong);
  border-color: var(--color-accent);
}
.review-panel { min-width: 0; }
.review-scope-banner {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  padding: 9px 12px;
  margin-bottom: 12px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: var(--radius-md);
}
.review-scope-banner__text { flex: 1; min-width: 0; overflow-wrap: anywhere; }
.review-scope-banner__clear {
  flex: 0 0 auto;
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 12.5px;
  font-weight: 600;
  background: none;
  border: none;
  text-decoration: underline;
  text-underline-offset: 3px;
}
@container page (max-width: 480px) {
  .review-tabs { gap: 0; justify-content: space-between; }
}
</style>
