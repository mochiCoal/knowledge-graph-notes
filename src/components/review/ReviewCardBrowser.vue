<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { useNoteNavigation } from '@/composables/useNoteNavigation'
import { parseReviewError, reviewApi } from '@/services/review'
import { useCoursesStore } from '@/stores/courses'
import { useMasteryStore } from '@/stores/mastery'
import { useReviewStore } from '@/stores/review'
import type { ReviewCardListItem, ReviewCardStatus, ReviewPhase } from '@/types/review'
import { formatDate, formatNumber } from '@/utils/format'
import { renderMarkdown } from '@/utils/markdown'
import {
  REVIEW_CARD_STATUS_LABELS,
  REVIEW_PHASE_LABELS,
  buildListReviewCardsInput,
  formatReviewDueDate,
  formatReviewInterval,
  getReviewCardKindLabel,
  getReviewErrorDisplay,
  getReviewPhaseLabel,
} from '@/utils/review'

const PAGE_SIZE = 20
const KEYWORD_DEBOUNCE_MS = 300

const props = defineProps<{
  initialCourseId?: string | null
}>()

const noteNav = useNoteNavigation()
const courses = useCoursesStore()
const mastery = useMasteryStore()
const review = useReviewStore()

const statusFilter = ref<ReviewCardStatus | ''>('')
const phaseFilter = ref<ReviewPhase | ''>('')
const courseFilter = ref(props.initialCourseId?.trim() ?? '')
const keywordInput = ref('')
const keywordFilter = ref('')

const items = ref<ReviewCardListItem[]>([])
const total = ref(0)
const isLoading = ref(false)
const isLoadingMore = ref(false)
const listError = ref<string | null>(null)
const expandedId = ref<string | null>(null)

const rebuildOpen = ref(false)
const rebuildBusy = ref(false)
const purgeOpen = ref(false)
const purgeBusy = ref(false)
const purgeDays = ref<number | null>(null)
const actionNotice = ref<string | null>(null)
const actionError = ref<string | null>(null)

let listRequestToken = 0
let keywordTimer: number | null = null
let suppressFilterWatch = false

const statusOptions: Array<{ value: ReviewCardStatus; label: string }> = [
  { value: 'active', label: REVIEW_CARD_STATUS_LABELS.active },
  { value: 'orphaned', label: REVIEW_CARD_STATUS_LABELS.orphaned },
]

const phaseOptions: Array<{ value: ReviewPhase; label: string }> = (
  Object.keys(REVIEW_PHASE_LABELS) as ReviewPhase[]
).map((value) => ({ value, label: REVIEW_PHASE_LABELS[value] }))

const hasActiveFilters = computed(
  () =>
    statusFilter.value !== '' ||
    phaseFilter.value !== '' ||
    courseFilter.value.trim() !== '' ||
    keywordFilter.value.trim() !== '',
)
const hasMore = computed(() => items.value.length < total.value)
const remainingCount = computed(() => Math.max(total.value - items.value.length, 0))
const isMaintenanceBusy = computed(() => rebuildBusy.value || purgeBusy.value)

function describeError(error: unknown): string {
  const info = parseReviewError(error)
  return getReviewErrorDisplay(info.code, info.message).message
}

function buildCurrentInput(offset: number) {
  return buildListReviewCardsInput(
    {
      status: statusFilter.value,
      phase: phaseFilter.value,
      courseId: courseFilter.value,
      keyword: keywordFilter.value,
    },
    { limit: PAGE_SIZE, offset },
  )
}

async function fetchFirstPage(): Promise<void> {
  const token = ++listRequestToken
  isLoading.value = true
  isLoadingMore.value = false
  listError.value = null
  expandedId.value = null

  try {
    const result = await reviewApi.listReviewCards(buildCurrentInput(0))
    if (token !== listRequestToken) return
    items.value = result.items
    total.value = result.total
  } catch (error) {
    if (token !== listRequestToken) return
    items.value = []
    total.value = 0
    listError.value = describeError(error)
  } finally {
    if (token === listRequestToken) {
      isLoading.value = false
    }
  }
}

async function loadMore(): Promise<void> {
  if (isLoading.value || isLoadingMore.value || !hasMore.value) return
  const token = listRequestToken
  isLoadingMore.value = true
  listError.value = null

  try {
    const result = await reviewApi.listReviewCards(buildCurrentInput(items.value.length))
    if (token !== listRequestToken) return
    const knownIds = new Set(items.value.map((item) => item.card_id))
    items.value = [
      ...items.value,
      ...result.items.filter((item) => !knownIds.has(item.card_id)),
    ]
    total.value = result.total
  } catch (error) {
    if (token !== listRequestToken) return
    listError.value = describeError(error)
  } finally {
    if (token === listRequestToken) {
      isLoadingMore.value = false
    }
  }
}

function applyKeywordNow(): void {
  if (keywordTimer !== null) {
    window.clearTimeout(keywordTimer)
    keywordTimer = null
  }
  const next = keywordInput.value.trim()
  if (next === keywordFilter.value.trim() && hasActiveFilters.value) {
    void fetchFirstPage()
    return
  }
  keywordFilter.value = keywordInput.value
  void fetchFirstPage()
}

async function clearFilters(): Promise<void> {
  suppressFilterWatch = true
  if (keywordTimer !== null) {
    window.clearTimeout(keywordTimer)
    keywordTimer = null
  }
  statusFilter.value = ''
  phaseFilter.value = ''
  courseFilter.value = ''
  keywordInput.value = ''
  keywordFilter.value = ''
  await nextTick()
  suppressFilterWatch = false
  await fetchFirstPage()
}

function toggleExpand(cardId: string): void {
  expandedId.value = expandedId.value === cardId ? null : cardId
}

function openNote(card: ReviewCardListItem): void {
  void noteNav.open(card.knowledge_point_id, card.note_id)
}

function renderedFront(card: ReviewCardListItem): string {
  return renderMarkdown(card.front_md)
}

function renderedBack(card: ReviewCardListItem): string {
  return renderMarkdown(card.back_md)
}

function cardKindLabel(card: ReviewCardListItem): string {
  if (card.kind === 'cloze' && card.cloze_index > 0) {
    return `${getReviewCardKindLabel(card.kind)} #${card.cloze_index}`
  }
  return getReviewCardKindLabel(card.kind)
}

function cardDueLabel(card: ReviewCardListItem): string {
  if (!card.due_at) return card.phase === 'new' ? '尚未学习' : '—'
  return formatReviewDueDate(card.due_at)
}

function openRebuildConfirm(): void {
  if (isMaintenanceBusy.value) return
  actionError.value = null
  actionNotice.value = null
  rebuildOpen.value = true
}

async function openPurgeConfirm(): Promise<void> {
  if (isMaintenanceBusy.value) return
  actionError.value = null
  actionNotice.value = null
  purgeBusy.value = true
  try {
    purgeDays.value = await reviewApi.getOrphanRetentionDays()
    purgeOpen.value = true
  } catch (error) {
    actionError.value = describeError(error)
  } finally {
    purgeBusy.value = false
  }
}

function cancelRebuild(): void {
  if (rebuildBusy.value) return
  rebuildOpen.value = false
}

function cancelPurge(): void {
  if (purgeBusy.value) return
  purgeOpen.value = false
}

async function confirmRebuild(): Promise<void> {
  if (rebuildBusy.value) return
  rebuildBusy.value = true
  actionError.value = null
  actionNotice.value = null

  try {
    const result = await reviewApi.resyncReviewCards()
    rebuildOpen.value = false
    actionNotice.value =
      `卡片重建完成：扫描 ${result.notes_scanned} 条笔记，新增 ${result.cards_created} 张、` +
      `更新 ${result.cards_updated} 张、孤儿化 ${result.cards_orphaned} 张、` +
      `恢复 ${result.cards_restored} 张、清理孤儿 ${result.orphans_purged} 张。`
    await Promise.all([fetchFirstPage(), review.refreshAfterMutation()])
    mastery.invalidate()
  } catch (error) {
    rebuildOpen.value = false
    actionError.value = describeError(error)
  } finally {
    rebuildBusy.value = false
  }
}

async function confirmPurge(): Promise<void> {
  if (purgeBusy.value || purgeDays.value === null) return
  purgeBusy.value = true
  actionError.value = null
  actionNotice.value = null

  try {
    const result = await reviewApi.purgeOrphanedReviewCards(purgeDays.value)
    purgeOpen.value = false
    actionNotice.value =
      result.purged_cards > 0
        ? `已清理 ${result.purged_cards} 张超过 ${purgeDays.value} 天的孤儿卡片。`
        : `没有超过 ${purgeDays.value} 天的孤儿卡片需要清理。`
    await Promise.all([fetchFirstPage(), review.refreshAfterMutation()])
    mastery.invalidate()
  } catch (error) {
    purgeOpen.value = false
    actionError.value = describeError(error)
  } finally {
    purgeBusy.value = false
  }
}

watch(
  [statusFilter, phaseFilter, courseFilter],
  () => {
    if (suppressFilterWatch) return
    void fetchFirstPage()
  },
)

watch(
  () => props.initialCourseId,
  (value) => {
    const next = value?.trim() ?? ''
    if (next === courseFilter.value) return
    courseFilter.value = next
  },
)

watch(keywordInput, () => {
  if (suppressFilterWatch) return
  if (keywordTimer !== null) {
    window.clearTimeout(keywordTimer)
  }
  keywordTimer = window.setTimeout(() => {
    keywordTimer = null
    keywordFilter.value = keywordInput.value
    void fetchFirstPage()
  }, KEYWORD_DEBOUNCE_MS)
})

onMounted(() => {
  void courses.fetchCourses()
  void fetchFirstPage()
})

onBeforeUnmount(() => {
  listRequestToken += 1
  if (keywordTimer !== null) {
    window.clearTimeout(keywordTimer)
    keywordTimer = null
  }
})
</script>

<template>
  <section class="card-browser" aria-label="复习卡片浏览">
    <header class="card-browser__header">
      <div class="card-browser__heading">
        <div class="card-browser__title-row">
          <h2>卡片浏览</h2>
          <span class="total-badge" aria-live="polite">共 {{ formatNumber(total) }} 张</span>
        </div>
        <p class="card-browser__subtitle">
          重建卡片会保留学习进度。
          <template v-if="review.overview">
            · 活跃 {{ formatNumber(review.overview.totals.active_cards) }} 张 · 孤儿
            {{ formatNumber(review.overview.totals.orphaned_cards) }} 张
          </template>
        </p>
      </div>

      <div class="card-browser__actions">
        <button
          type="button"
          class="ghost-button"
          :disabled="isMaintenanceBusy"
          @click="openRebuildConfirm"
        >
          <AppIcon name="refresh" :size="14" />
          重建卡片（保留进度）
        </button>
        <button
          type="button"
          class="ghost-button card-browser__purge"
          :disabled="isMaintenanceBusy"
          @click="openPurgeConfirm"
        >
          <AppIcon name="trash" :size="14" />
          清理孤儿卡
        </button>
      </div>
    </header>

    <div v-if="actionNotice" class="browser-alert browser-alert--success" role="status">
      <AppIcon name="check" :size="15" />
      <span class="browser-alert__text">{{ actionNotice }}</span>
      <button type="button" class="browser-alert__dismiss" @click="actionNotice = null">
        关闭
      </button>
    </div>

    <div v-if="actionError" class="browser-alert browser-alert--error" role="alert">
      <AppIcon name="alert" :size="15" />
      <span class="browser-alert__text">{{ actionError }}</span>
      <button type="button" class="browser-alert__dismiss" @click="actionError = null">
        关闭
      </button>
    </div>

    <form class="browser-filters" aria-label="卡片筛选" @submit.prevent="applyKeywordNow">
      <label class="field filter-field">
        <span class="field__label">状态</span>
        <FilterSelect v-model="statusFilter">
          <option value="">全部状态</option>
          <option v-for="option in statusOptions" :key="option.value" :value="option.value">
            {{ option.label }}
          </option>
        </FilterSelect>
      </label>

      <label class="field filter-field">
        <span class="field__label">阶段</span>
        <FilterSelect v-model="phaseFilter">
          <option value="">全部阶段</option>
          <option v-for="option in phaseOptions" :key="option.value" :value="option.value">
            {{ option.label }}
          </option>
        </FilterSelect>
      </label>

      <label class="field filter-field">
        <span class="field__label">课程</span>
        <FilterSelect
          v-model="courseFilter"
          class="filter-select--course"
          :title="courses.items.find((course) => course.id === courseFilter)?.name"
        >
          <option value="">全部课程</option>
          <option v-for="course in courses.items" :key="course.id" :value="course.id">
            {{ course.name }}
          </option>
        </FilterSelect>
      </label>

      <label class="field filter-field filter-field--keyword">
        <span class="field__label">关键词</span>
        <span class="keyword-box">
          <AppIcon name="search" :size="14" class="keyword-box__icon" />
          <input
            v-model="keywordInput"
            type="search"
            class="input keyword-box__input"
            placeholder="搜索正面、背面或标题路径"
            autocomplete="off"
          />
        </span>
      </label>

      <div class="filter-actions">
        <button type="submit" class="ghost-button filter-action">筛选</button>
        <button
          v-if="hasActiveFilters"
          type="button"
          class="ghost-button filter-action"
          @click="clearFilters"
        >
          清空
        </button>
      </div>
    </form>

    <div v-if="isLoading && !items.length" class="browser-state" role="status">
      <span class="spinner" />
      <span>正在加载复习卡片…</span>
    </div>

    <div v-else-if="listError && !items.length" class="browser-state browser-state--block">
      <AppIcon name="alert" :size="20" />
      <p>{{ listError }}</p>
      <button type="button" class="primary-button" @click="fetchFirstPage">重新加载</button>
    </div>

    <div v-else-if="!items.length" class="browser-state browser-state--block">
      <AppIcon name="library" :size="20" />
      <p>{{ hasActiveFilters ? '没有符合当前筛选条件的卡片。' : '还没有复习卡片。' }}</p>
      <button
        v-if="hasActiveFilters"
        type="button"
        class="ghost-button"
        @click="clearFilters"
      >
        清空筛选
      </button>
    </div>

    <template v-else>
      <div v-if="listError" class="browser-alert browser-alert--error" role="alert">
        <AppIcon name="alert" :size="15" />
        <span class="browser-alert__text">{{ listError }}</span>
        <button
          type="button"
          class="browser-alert__action"
          :disabled="isLoadingMore"
          @click="loadMore"
        >
          重试加载
        </button>
      </div>

      <div class="browser-summary">
        <span>已加载 {{ formatNumber(items.length) }} / {{ formatNumber(total) }} 张</span>
        <span>卡片正反面在展开后渲染，仅作为展示，请回到笔记修改内容</span>
      </div>

      <ul class="card-list" :aria-busy="isLoading || isLoadingMore">
        <li v-for="card in items" :key="card.card_id" class="card-item">
          <article class="card-row">
            <header class="card-row__head">
              <div class="card-row__badges">
                <span class="kind-badge" :class="`kind-badge--${card.kind}`">
                  {{ cardKindLabel(card) }}
                </span>
                <span class="status-badge" :class="`status-badge--${card.status}`">
                  {{ REVIEW_CARD_STATUS_LABELS[card.status] }}
                </span>
                <span class="phase-badge">{{ getReviewPhaseLabel(card.phase) }}</span>
              </div>

              <div class="card-row__head-actions">
                <button
                  type="button"
                  class="ghost-button card-row__button"
                  @click="openNote(card)"
                >
                  打开笔记
                  <AppIcon name="arrow-right" :size="13" />
                </button>
                <button
                  type="button"
                  class="ghost-button card-row__button"
                  :aria-expanded="expandedId === card.card_id"
                  @click="toggleExpand(card.card_id)"
                >
                  {{ expandedId === card.card_id ? '收起' : '展开正反面' }}
                </button>
              </div>
            </header>

            <div class="card-row__front markdown-body" :class="{ 'is-orphaned': card.status === 'orphaned' }"
              v-html="renderedFront(card)" />

            <div class="card-row__meta">
              <span class="meta-chip">
                <AppIcon name="courses" :size="12" />
                {{ card.course_name }}
              </span>
              <span class="meta-chip">
                <AppIcon name="folder" :size="12" />
                {{ card.knowledge_point_title }}
              </span>
              <span class="meta-chip">
                <AppIcon name="notes" :size="12" />
                {{ card.note_title }}
              </span>
              <span v-if="card.heading_path" class="meta-chip">
                <AppIcon name="tag" :size="12" />
                {{ card.heading_path }}
              </span>
            </div>

            <dl class="card-row__stats">
              <div>
                <dt>阶段</dt>
                <dd>{{ getReviewPhaseLabel(card.phase) }}</dd>
              </div>
              <div>
                <dt>到期</dt>
                <dd>{{ cardDueLabel(card) }}</dd>
              </div>
              <div>
                <dt>间隔</dt>
                <dd>{{ formatReviewInterval(card.interval_days) }}</dd>
              </div>
              <div>
                <dt>复习 / 忘记</dt>
                <dd>{{ card.reps }} / {{ card.lapses }}</dd>
              </div>
              <div v-if="card.status === 'orphaned' && card.orphaned_at" class="card-row__stat--orphan">
                <dt>孤儿化时间</dt>
                <dd>{{ formatDate(card.orphaned_at) }}</dd>
              </div>
            </dl>

            <div
              v-if="expandedId === card.card_id"
              class="card-detail"
              :aria-label="`卡片 ${card.card_id} 正反面`"
            >
              <section class="card-face">
                <h3>正面</h3>
                <div class="markdown-body card-face__markdown" v-html="renderedFront(card)" />
              </section>
              <section class="card-face card-face--back">
                <h3>背面</h3>
                <div class="markdown-body card-face__markdown" v-html="renderedBack(card)" />
              </section>
            </div>
          </article>
        </li>
      </ul>

      <div v-if="hasMore" class="load-more">
        <button
          type="button"
          class="primary-button"
          :disabled="isLoadingMore || isLoading"
          @click="loadMore"
        >
          <span v-if="isLoadingMore" class="spinner" />
          <AppIcon v-else name="refresh" :size="14" />
          {{ isLoadingMore ? '正在加载…' : `加载更多（剩余 ${formatNumber(remainingCount)} 张）` }}
        </button>
      </div>
    </template>

    <ConfirmDialog
      :open="rebuildOpen"
      title="重建复习卡片"
      message="将对全部笔记重新解析并同步卡片。内容未变化的卡片会保留既有学习进度（reps、到期时间等）；已删除或改动的内容会按规则孤儿化或匹配恢复。是否继续？"
      confirm-text="重建卡片"
      confirm-tone="primary"
      :busy="rebuildBusy"
      @cancel="cancelRebuild"
      @confirm="confirmRebuild"
    />

    <ConfirmDialog
      :open="purgeOpen"
      title="清理孤儿卡"
      :message="`将永久删除成为孤儿已超过 ${purgeDays} 天的卡片及其复习状态和日志。其余卡片不受影响。是否继续？`"
      confirm-text="清理孤儿卡"
      :busy="purgeBusy"
      @cancel="cancelPurge"
      @confirm="confirmPurge"
    />
  </section>
</template>

<style scoped>
.card-browser {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

.card-browser__header {
  display: flex;
  flex-wrap: wrap;
  gap: 14px 18px;
  align-items: flex-start;
  justify-content: space-between;
  padding-block: 4px;
}

.card-browser__heading {
  display: flex;
  flex: 1 1 300px;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.card-browser__title-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.card-browser__title-row h2 {
  font-size: 16px;
  font-weight: 650;
}

.total-badge {
  padding: 1px 8px;
  color: var(--color-accent-strong);
  font-size: 12px;
  font-weight: 600;
  line-height: 20px;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.card-browser__subtitle {
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.card-browser__actions {
  display: flex;
  flex: 0 1 auto;
  flex-wrap: wrap;
  gap: 8px;
}

.card-browser__purge:hover:not(:disabled) {
  color: var(--color-danger);
  border-color: var(--color-danger);
  background: var(--color-danger-soft);
}

.browser-alert {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 10px 14px;
  font-size: 13px;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
}

.browser-alert--success {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.browser-alert--error {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.browser-alert__text {
  min-width: 0;
  flex: 1;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.browser-alert__dismiss,
.browser-alert__action {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 12px;
  background: none;
  border: none;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.browser-filters {
  display: grid;
  grid-template-columns: repeat(3, minmax(120px, 1fr)) minmax(200px, 2fr) auto;
  gap: 10px 12px;
  align-items: end;
  padding: 14px 16px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.filter-field {
  min-width: 0;
  gap: 4px;
}

.filter-field .filter-select {
  width: 100%;
  height: 36px;
}

.filter-field .filter-select::picker(select) {
  min-width: min(100vw - 16px, anchor-size(width));
}

.keyword-box {
  position: relative;
  display: block;
}

.keyword-box__icon {
  position: absolute;
  top: 50%;
  left: 10px;
  color: var(--color-text-muted);
  pointer-events: none;
  transform: translateY(-50%);
}

.keyword-box__input {
  height: 36px;
  padding: 0 12px 0 30px;
  font-size: 13px;
  background: var(--color-surface);
}

.keyword-box__input:not(:hover, :focus) {
  border-color: var(--color-border);
}

.filter-actions {
  display: flex;
  gap: 6px;
}

.filter-action {
  height: 36px;
  padding: 0 12px;
}

.browser-state {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
  padding: 54px 18px;
  color: var(--color-text-muted);
  font-size: 13px;
}

.browser-state--block {
  flex-direction: column;
  gap: 8px;
  text-align: center;
  background: var(--color-surface);
  border: 1px dashed var(--color-border-strong);
  border-radius: var(--radius-lg);
}

.browser-state--block p {
  max-width: 420px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.browser-state--block .primary-button,
.browser-state--block .ghost-button {
  margin-top: 4px;
}

.browser-summary {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 16px;
  align-items: baseline;
  justify-content: space-between;
  color: var(--color-text-muted);
  font-size: 12px;
}

.card-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.card-item {
  min-width: 0;
}

.card-row {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 15px 18px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  transition: border-color var(--transition-fast), box-shadow var(--transition-fast);
}

.card-row:hover {
  border-color: var(--color-accent-border);
  box-shadow: var(--shadow-sm);
}

.card-row__head {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 12px;
  align-items: flex-start;
  justify-content: space-between;
}

.card-row__badges {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}

.kind-badge,
.status-badge,
.phase-badge {
  display: inline-flex;
  align-items: center;
  min-height: 22px;
  padding: 0 8px;
  font-size: 11px;
  font-weight: 500;
  line-height: 1.3;
  border: 1px solid transparent;
  border-radius: 999px;
}

.kind-badge {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.kind-badge--cloze {
  color: var(--color-text);
  background: var(--color-surface-soft);
  border-color: var(--color-border);
}

.status-badge {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: transparent;
}

.status-badge--orphaned {
  color: var(--color-warning, #9a6700);
  background: var(--color-warning-soft, rgba(210, 153, 34, 0.12));
}

.phase-badge {
  color: var(--color-text-secondary);
  background: var(--color-surface-soft);
  border-color: var(--color-border);
}

.card-row__head-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-left: auto;
}

.card-row__button {
  height: 30px;
  padding: 0 10px;
  font-size: 12px;
}

.card-row__front {
  display: -webkit-box;
  overflow: hidden;
  color: var(--color-text);
  font-size: 13.5px;
  font-weight: 500;
  line-height: 1.65;
  overflow-wrap: anywhere;
  max-height: 8em;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}

.card-row__front :deep(img) {
  max-height: 5em;
  vertical-align: middle;
}

.card-row__front.is-orphaned {
  color: var(--color-text-secondary);
}

.card-row__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 10px;
  align-items: center;
}

.meta-chip {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  min-width: 0;
  color: var(--color-text-muted);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.card-row__stats {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 18px;
  padding-top: 10px;
  margin: 0;
  border-top: 1px solid var(--color-border);
}

.card-row__stats > div {
  display: flex;
  gap: 5px;
  align-items: baseline;
  min-width: 0;
}

.card-row__stats dt {
  color: var(--color-text-muted);
  font-size: 11px;
}

.card-row__stats dd {
  margin: 0;
  color: var(--color-text-secondary);
  font-size: 12px;
  font-weight: 500;
  overflow-wrap: anywhere;
}

.card-row__stat--orphan dd {
  color: var(--color-warning, #9a6700);
}

.card-detail {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
  padding-top: 12px;
  border-top: 1px solid var(--color-border);
}

.card-face {
  min-width: 0;
  padding: 12px 14px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.card-face--back {
  background: var(--color-surface-raised);
}

.card-face h3 {
  margin-bottom: 8px;
  color: var(--color-text-muted);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.04em;
  text-transform: uppercase;
}

.card-face__markdown {
  color: var(--color-text);
  font-size: 13px;
  line-height: 1.7;
  overflow-wrap: anywhere;
}

.load-more {
  display: flex;
  justify-content: center;
  padding: 4px 0 8px;
}

@container page (max-width: 980px) {
  .browser-filters {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }

  .filter-field--keyword {
    grid-column: span 2;
  }

  .filter-actions {
    justify-content: flex-end;
  }
}

@container page (max-width: 680px) {
  .card-browser__header,
  .card-row {
    padding: 14px;
  }

  .card-browser__actions {
    width: 100%;
  }

  .card-browser__actions .ghost-button {
    flex: 1 1 auto;
    padding: 0 10px;
    font-size: 12px;
  }

  .browser-filters {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .filter-field--keyword {
    grid-column: auto;
  }

  .filter-actions {
    grid-column: 1 / -1;
    justify-content: stretch;
  }

  .filter-action {
    flex: 1;
  }

  .card-detail {
    grid-template-columns: minmax(0, 1fr);
  }

  .card-row__head-actions {
    width: 100%;
    margin-left: 0;
  }

  .card-row__button {
    flex: 1;
  }
}

@container page (max-width: 480px) {
  .browser-filters {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
