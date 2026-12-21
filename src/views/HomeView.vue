<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { useNoteNavigation } from '@/composables/useNoteNavigation'
import { dashboardApi } from '@/services/dashboard'
import { useReviewStore } from '@/stores/review'
import type { DashboardOverview, RecentNote } from '@/types'
import { formatDateTime, formatNumber } from '@/utils/format'
import { resolveHomeReviewSummary, shouldAutoRefreshForNextDue } from '@/utils/review'

const review = useReviewStore()
const noteNav = useNoteNavigation()
const overview = ref<DashboardOverview | null>(null)
const loading = ref(true)
const error = ref('')
const now = ref(Date.now())
let clockTimer: number | null = null
const attemptedAutoRefreshKeys = new Set<string>()
const latest = computed(() => overview.value?.recent_notes[0])
const recent = computed(() => overview.value?.recent_notes.slice(1, 6))
const reviewSummary = computed(() =>
  review.overview
    ? resolveHomeReviewSummary({
        today: review.overview.today,
        totals: review.overview.totals,
        next_due_at: review.overview.next_due_at,
        now: now.value,
      })
    : null,
)
const date = new Date().toLocaleDateString('zh-CN', { month: 'long', day: 'numeric', weekday: 'long' })
const stats = [
  ['课程', 'course_count', '/courses'],
  ['知识点', 'knowledge_point_count', '/knowledge-points'],
  ['笔记', 'note_count', '/note-library'],
  ['关联', 'relation_count', '/relations'],
  ['标签', 'tag_count', '/tags'],
] as const

function openNote(note: RecentNote) {
  void noteNav.open(note.knowledge_point_id, note.id)
}

async function loadOverview() {
  loading.value = true
  error.value = ''
  try {
    overview.value = await dashboardApi.overview()
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    loading.value = false
  }
}

watch(
  [
    () => reviewSummary.value?.nextDueAt ?? null,
    () => reviewSummary.value?.nextResetAt ?? null,
    () => now.value,
  ],
  () => {
    const summary = reviewSummary.value
    if (!summary || review.isOverviewLoading) return
    const keys: string[] = []
    if (summary.nextDueAt) keys.push(summary.nextDueAt)
    if (summary.nextResetAt) keys.push(summary.nextResetAt)
    const reached = keys.filter(
      key =>
        !attemptedAutoRefreshKeys.has(key) &&
        shouldAutoRefreshForNextDue(key, now.value, null),
    )
    if (reached.length === 0) return
    for (const key of reached) attemptedAutoRefreshKeys.add(key)
    void review.loadOverview()
  },
)

onMounted(() => {
  void loadOverview()
  void review.loadOverview()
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
</script>

<template>
  <div class="page home-page">
    <header class="row">
      <h1>今天 <span>{{ date }}</span></h1>
      <RouterLink v-if="overview?.course_count && latest" to="/notes?create=1" class="primary-button">
        <AppIcon name="plus" :size="16" />新建笔记
      </RouterLink>
    </header>

    <section class="resume" :aria-busy="loading">
      <h2>{{ latest || loading || error ? '继续学习' : '开始学习' }}</h2>
      <p v-if="loading" role="status">正在读取最近笔记…</p>
      <div v-else-if="error" role="alert">笔记加载失败，{{ error }}
        <button class="ghost-button" @click="loadOverview">重试</button>
      </div>
      <template v-else-if="latest">
        <button type="button" class="headline note-link" :title="latest.title" @click="openNote(latest)">
          {{ latest.title }}
        </button>
        <p class="path">{{ latest.course_name }} / {{ latest.knowledge_point_title }} · {{ formatDateTime(latest.updated_at) }}</p>
        <p v-if="latest.excerpt" class="excerpt">{{ latest.excerpt }}</p>
        <button type="button" class="action note-link" @click="openNote(latest)">
          继续阅读 <AppIcon name="arrow-right" :size="16" />
        </button>
      </template>
      <template v-else-if="overview?.course_count">
        <h3>写下第一篇笔记</h3>
        <p>新建一个知识点，或在目录中选择已有知识点开始写作。</p>
        <RouterLink class="primary-button" to="/notes?create=1">新建笔记</RouterLink>
      </template>
      <template v-else>
        <h3>创建第一门课程</h3>
        <p>用课程整理知识点，给每个知识点添加笔记。</p>
        <RouterLink class="primary-button" to="/courses?create=1">创建课程</RouterLink>
      </template>
    </section>

    <section class="review" :aria-busy="review.isOverviewLoading">
      <h2>今日复习</h2>
      <p v-if="review.isOverviewLoading && !reviewSummary" role="status">正在读取复习进度…</p>
      <div v-else-if="review.errorMessage || !reviewSummary" role="alert">
        无法获取复习进度
        <button class="ghost-button" @click="review.loadOverview()">重试</button>
      </div>
      <template v-else>
        <div class="review-metrics">
          <div class="review-metric">
            <span>已到期</span>
            <strong>{{ reviewSummary.dueCount }}<small> 张</small></strong>
          </div>
          <div class="review-metric">
            <span>现在可学</span>
            <strong>{{ reviewSummary.learnableCount }}<small> 张</small></strong>
          </div>
        </div>
        <h3
          class="review-headline"
          :class="{
            'review-headline--warning': reviewSummary.state === 'limit_reached',
            'review-headline--done': reviewSummary.state === 'no_due',
          }"
        >
          {{ reviewSummary.headline }}
        </h3>
        <p v-if="reviewSummary.hint" class="review-hint">{{ reviewSummary.hint }}</p>
        <p class="edited">
          到期学习 {{ reviewSummary.dueLearning }} · 到期复习 {{ reviewSummary.dueReview }} ·
          今日可复习 {{ reviewSummary.reviewableReview }} · 新卡可学 {{ reviewSummary.newAvailable }}
        </p>
        <p v-if="review.overview?.totals.active_cards" class="edited">
          今日已复习 {{ review.overview.today.review_done }} 张
        </p>
        <RouterLink class="action" :to="reviewSummary.actionTo">
          {{ reviewSummary.actionLabel }}<AppIcon name="arrow-right" :size="16" />
        </RouterLink>
      </template>
    </section>

    <template v-if="overview">
      <section v-if="latest" class="recent">
        <header class="row">
          <h2>最近编辑</h2>
          <RouterLink class="action" to="/note-library">查看全部 <AppIcon name="chevron-right" :size="14" /></RouterLink>
        </header>
        <button v-for="note in recent" :key="note.id" type="button" class="entry note-link" @click="openNote(note)">
          <AppIcon name="notes" :size="18" />
          <strong>{{ note.title }}</strong>
          <span class="path">{{ note.course_name }} / {{ note.knowledge_point_title }}</span>
          <time>{{ formatDateTime(note.updated_at) }}</time>
        </button>
        <p v-if="!recent?.length">其他最近编辑的笔记会显示在这里。</p>
      </section>
      <nav v-if="overview.course_count || overview.tag_count" class="summary" aria-label="知识库概览">
        <h2>知识库</h2>
        <RouterLink v-for="[label, key, path] in stats" :key="key" :to="path">
          <span>{{ label }}</span><strong>{{ formatNumber(overview[key]) }}</strong>
        </RouterLink>
      </nav>
    </template>
  </div>
</template>

<style scoped>
.home-page {
  display: grid;
  grid-template-columns: minmax(0, 1fr) clamp(260px, 25%, 420px);
  grid-template-areas: "title title" "resume review" "recent summary";
  gap: 24px clamp(28px, 4cqi, 72px);
  align-items: start;
}
.home-page > header { grid-area: title; }
.resume { grid-area: resume; }
.review { grid-area: review; }
.recent { grid-area: recent; }
.summary { grid-area: summary; }
.row, h1, .action, .summary a { display: flex; align-items: center; gap: 8px; }
.note-link {
  padding: 0;
  text-align: left;
  cursor: pointer;
  background: none;
  border: 0;
}
.note-link:focus-visible { outline: 2px solid var(--color-accent); outline-offset: 3px; border-radius: 4px; }
.row, .summary a { justify-content: space-between; }
h1 { font-size: var(--font-page); gap: 14px; }
h1 span, .edited, time, .path { font-size: 13px; color: var(--color-text-muted); font-weight: 400; }
h2 { font-size: var(--font-section); font-weight: 600; }
h3 { font-size: 19px; }
.resume, .review {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 6px;
  align-self: stretch;
  padding: 20px 0 8px;
  border-top: 2px solid var(--color-text);
  overflow-wrap: anywhere;
}
.review { border-color: var(--color-accent); }
.resume h2, .review h2 { margin-bottom: 8px; font-size: 14px; color: var(--color-text-secondary); }
.headline {
  font-family: 'Songti SC', 'STSong', 'SimSun', serif;
  font-size: clamp(23px, 2cqi, 32px);
  line-height: 1.4;
  font-weight: 700;
}
.excerpt {
  display: -webkit-box;
  overflow: hidden;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 3;
  max-width: 60em;
  margin-top: 8px;
  font-size: 15px;
  line-height: 1.85;
}
.headline:hover, .action, .summary a:hover, .entry:hover strong { color: var(--color-accent-strong); }
.action { font-weight: 500; font-size: 14px; }
.action:hover { text-decoration: underline; text-underline-offset: 4px; }
.resume .primary-button { margin-top: 12px; }
.resume .action, .review .action { margin-top: auto; padding-top: 14px; }
p, .entry, .summary a { color: var(--color-text-secondary); }
.review-metrics { display: flex; gap: 24px; margin: 4px 0 6px; }
.review-metric { display: flex; flex-direction: column; gap: 2px; }
.review-metric span, .review-hint { font-size: 12px; color: var(--color-text-muted); }
.review-metric strong {
  font-size: 30px;
  line-height: 1.2;
  color: var(--color-accent-strong);
  font-variant-numeric: tabular-nums;
}
.review-metric small { font-size: 12px; font-weight: 400; color: var(--color-text-muted); }
.review-headline { font-size: 18px; line-height: 1.45; }
.review-headline--warning { color: var(--color-warning, var(--color-text)); }
.review-headline--done { color: var(--color-success); }
[role=alert] { display: grid; gap: 10px; color: var(--color-danger); }
.summary strong { color: var(--color-text); font-weight: 500; font-variant-numeric: tabular-nums; }
.recent .row, .summary h2 { padding-bottom: 14px; }
.summary a, .entry { min-height: 52px; border-top: 1px solid var(--color-border); }
.entry {
  display: grid;
  grid-template-columns: auto minmax(0, 1.4fr) minmax(0, 1fr) auto;
  align-items: center;
  gap: 12px;
}
.entry strong, .entry .path { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.entry strong { font-weight: 500; color: var(--color-text); }
.entry:hover, .summary a:hover { background: var(--color-surface-soft); }
@container page (max-width: 930px) {
  .entry .path { display: none; }
  .entry { grid-template-columns: auto minmax(0, 1fr) auto; }
}
@container page (max-width: 720px) {
  .home-page {
    grid-template-columns: minmax(0, 1fr);
    grid-template-areas: "title" "resume" "review" "recent" "summary";
    gap: 16px;
  }
  .review { align-items: flex-start; gap: 8px; padding: 12px 0; border-block: 1px solid var(--color-border); }
  .review h2 { margin: 0; }
  .review-metrics { margin: 0; }
  .review p { font-size: 13px; }
  .review .edited { display: none; }
  .review .action { margin: 0; padding: 0; }
  .review-metric strong { font-size: 22px; }
  .summary { display: flex; flex-wrap: wrap; gap: 12px; }
  .summary a { min-height: 32px; border: none; }
  .summary h2 { width: 100%; padding: 0; }
}
@container page (max-width: 450px) {
  h1 span { display: none; }
  time { font-size: 12px; }
}
</style>
