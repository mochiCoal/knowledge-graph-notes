<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import PageHeader from '@/components/common/PageHeader.vue'
import type { IconName } from '@/components/common/icons'
import ReviewCardBrowser from '@/components/review/ReviewCardBrowser.vue'
import ReviewOverviewPanel from '@/components/review/ReviewOverviewPanel.vue'
import ReviewSession from '@/components/review/ReviewSession.vue'
import ReviewSettingsPanel from '@/components/review/ReviewSettingsPanel.vue'
import ReviewStatsPanel from '@/components/review/ReviewStatsPanel.vue'
import { useReviewStore } from '@/stores/review'

type ReviewTab = 'today' | 'cards' | 'stats' | 'settings'

interface ReviewTabItem {
  value: ReviewTab
  label: string
  icon: IconName
}

const review = useReviewStore()

const tabItems: ReviewTabItem[] = [
  { value: 'today', label: '今日', icon: 'clock' },
  { value: 'cards', label: '卡片', icon: 'library' },
  { value: 'stats', label: '统计', icon: 'chart' },
  { value: 'settings', label: '设置', icon: 'settings' },
]

const activeTab = ref<ReviewTab>('today')

onMounted(() => {
  if (review.isSessionActive) {
    void review.loadOverview()
  } else {
    void review.refreshAfterMutation()
  }
})

onBeforeUnmount(() => {
  review.resetSession()
})

function selectTab(tab: ReviewTab): void {
  activeTab.value = tab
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
    <PageHeader
      title="复习"
      description="按间隔重复安排每日复习，先回忆再翻面评分，学习进度全部保存在本地。"
    />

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
      <ReviewSession v-if="review.isSessionActive" @exit="handleExitSession" />
      <ReviewOverviewPanel v-else />
    </section>

    <section
      v-else-if="activeTab === 'cards'"
      id="review-panel-cards"
      role="tabpanel"
      aria-labelledby="review-tab-cards"
      class="review-panel"
    >
      <ReviewCardBrowser />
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
.review-page {
  gap: 22px;
}

.review-tabs {
  display: inline-flex;
  align-self: flex-start;
  gap: 3px;
  padding: 3px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.review-tab {
  display: inline-flex;
  gap: 6px;
  align-items: center;
  height: 32px;
  padding: 0 14px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  white-space: nowrap;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.review-tab:hover {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.review-tab.is-active {
  color: var(--color-text);
  font-weight: 600;
  background: var(--color-surface);
  border-color: var(--color-border);
  box-shadow: var(--shadow-sm);
}

.review-tab.is-active :deep(svg) {
  color: var(--color-accent-strong);
}

.review-panel {
  min-width: 0;
}

@media (max-width: 640px) {
  .review-tabs {
    display: flex;
    width: 100%;
    overflow-x: auto;
  }

  .review-tab {
    flex: 1 0 auto;
    justify-content: center;
    padding: 0 10px;
  }
}
</style>
