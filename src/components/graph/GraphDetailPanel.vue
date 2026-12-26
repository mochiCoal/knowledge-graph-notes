<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import { useNoteNavigation } from '@/composables/useNoteNavigation'
import { materials, message, type PointMaterialLink } from '@/services/materials'
import { useGraphStore } from '@/stores/graph'
import { useMasteryStore } from '@/stores/mastery'
import type { MasteryCardItem, MasterySummary } from '@/types/mastery'
import { materialRangeLabel } from '@/utils/materialReading'
import {
  MASTERY_RULE_TEXT,
  buildMasteryTrend,
  formatMasteryCardExcerpt,
  formatMasteryRate,
  getMasteryStatusMeta,
} from '@/utils/mastery'
import { formatReviewDueDate } from '@/utils/review'
import {
  buildReviewCardsRoute,
  buildScopedReviewRoute,
} from '@/utils/reviewRoute'

const store = useGraphStore()
const mastery = useMasteryStore()
const noteNav = useNoteNavigation()
const router = useRouter()

const selected = computed(() => store.selectedPoint)
const path = computed(() => store.selectedPointPath)
const relations = computed(() => store.selectedRelations)

const showWeakCards = ref(false)
const weakListRef = ref<HTMLElement | null>(null)
const trendRef = ref<HTMLElement | null>(null)
const pointMaterials = ref<PointMaterialLink[]>([])
const materialsLoading = ref(false)
const materialsError = ref('')
let materialsToken = 0

const depthLabel = computed(() => {
  const point = selected.value
  if (!point) return ''
  return point.depth === 0 ? '顶层知识点' : `第 ${point.depth} 级`
})

const selectedDetail = computed(() => {
  const point = selected.value
  const detail = mastery.detail
  if (!point || !detail || detail.summary.point_id !== point.id) return null
  return detail
})

const selectedSummary = computed<MasterySummary | null>(() => {
  const point = selected.value
  if (!point) return null
  if (selectedDetail.value) return selectedDetail.value.summary
  return mastery.summaryByPoint[point.id] ?? null
})

const masteryMeta = computed(() =>
  selectedSummary.value ? getMasteryStatusMeta(selectedSummary.value.status) : null,
)

const scopeLabel = computed(() => {
  const detail = selectedDetail.value
  if (detail) return detail.scope === 'subtree' ? '含子知识点' : '仅当前知识点'
  return mastery.includeDescendants ? '含子知识点' : '仅当前知识点'
})

const trendPoints = computed(() =>
  selectedDetail.value ? buildMasteryTrend(selectedDetail.value.daily) : [],
)

const scopedReviewRoute = computed(() => {
  const point = selected.value
  if (!point) return null
  return buildScopedReviewRoute(point.id, mastery.includeDescendants)
})

const allCardsRoute = computed(() => {
  const point = selected.value
  if (!point) return null
  return buildReviewCardsRoute(store.activeCourseId, point.id)
})

watch(
  () => selected.value?.id ?? null,
  (id) => {
    showWeakCards.value = false
    pointMaterials.value = []
    materialsError.value = ''
    const token = ++materialsToken
    if (!id) {
      materialsLoading.value = false
      return
    }
    materialsLoading.value = true
    void materials
      .pointMaterials(id)
      .then((list) => {
        if (token === materialsToken) pointMaterials.value = list
      })
      .catch((e) => {
        if (token === materialsToken) materialsError.value = message(e)
      })
      .finally(() => {
        if (token === materialsToken) materialsLoading.value = false
      })
  },
  { immediate: true },
)

function openMaterial(link: PointMaterialLink): void {
  const query: Record<string, string> = { material: link.material_id }
  if (link.locator) query.locator = link.locator
  void router.push({ name: 'materials', query })
}

async function retryMasteryDetail(): Promise<void> {
  const point = selected.value
  if (!point) return
  await mastery.loadPointDetail(point.id)
}

function revealWeakCards(): void {
  showWeakCards.value = true
  void nextTick(() => {
    weakListRef.value?.scrollIntoView?.({ behavior: 'smooth', block: 'nearest' })
  })
}

function focusTrend(): void {
  trendRef.value?.scrollIntoView?.({ behavior: 'smooth', block: 'nearest' })
}

function openWeakCardNote(card: MasteryCardItem): void {
  void noteNav.open(card.knowledge_point_id, card.note_id)
}

function dueCardLabel(card: MasteryCardItem): string {
  return formatReviewDueDate(card.due_at, selectedDetail.value?.computed_at)
}

function directionLabel(outgoing: boolean, directed: boolean): string {
  if (!directed) return '↔'
  return outgoing ? '→' : '←'
}
</script>

<template>
  <aside class="graph-detail" aria-label="图谱详情">
    <template v-if="selected">
      <header class="graph-detail__head">
        <div class="graph-detail__title">
          <span class="graph-detail__eyebrow">{{ depthLabel }}</span>
          <h2>{{ selected.title }}</h2>
        </div>
        <button
          type="button"
          class="icon-button"
          title="取消选择"
          aria-label="取消选择"
          @click="store.selectPoint(null)"
        >
          <AppIcon name="x" :size="15" />
        </button>
      </header>

      <div class="graph-detail__body">
        <nav class="graph-path" aria-label="知识点路径">
          <template v-for="(item, index) in path" :key="item.id">
            <span v-if="index > 0" class="graph-path__sep" aria-hidden="true">/</span>
            <button
              type="button"
              class="graph-path__item"
              :class="{ 'is-current': item.id === selected.id }"
              @click="store.revealPoint(item.id)"
            >
              {{ item.title }}
            </button>
          </template>
        </nav>

        <div class="graph-stats">
          <div class="graph-stat">
            <strong>{{ selected.child_count }}</strong>
            <span>直接子项</span>
          </div>
          <div class="graph-stat">
            <strong>{{ selected.note_count }}</strong>
            <span>直接笔记</span>
          </div>
          <div class="graph-stat">
            <strong>{{ store.selectedRelationCount }}</strong>
            <span>语义关联</span>
          </div>
          <div class="graph-stat">
            <strong>{{ selected.depth === 0 ? '顶层' : selected.depth }}</strong>
            <span>目录层级</span>
          </div>
        </div>

        <section class="graph-section">
          <h3>知识点描述</h3>
          <p class="graph-description" :class="{ 'is-empty': !selected.description }">
            {{ selected.description || '暂无描述，可到知识点详情中补充。' }}
          </p>
        </section>

        <section class="graph-section">
          <h3>
            关联知识点
            <span class="graph-section__count">{{ relations.length }}</span>
          </h3>

          <ul v-if="relations.length" class="graph-relations">
            <li v-for="item in relations" :key="item.relation.id">
              <button
                type="button"
                class="graph-relation"
                :title="item.relation.description || item.otherPoint.title"
                @click="store.revealPoint(item.otherPoint.id)"
              >
                <span
                  class="graph-relation__dot"
                  :style="{ background: item.relation.relation_color }"
                />
                <span class="graph-relation__body">
                  <span class="graph-relation__title">{{ item.otherPoint.title }}</span>
                  <span class="graph-relation__meta">
                    {{ item.relation.relation_label }}
                    <span class="graph-relation__direction">
                      {{ directionLabel(item.outgoing, item.relation.directed) }}
                    </span>
                  </span>
                </span>
                <AppIcon name="chevron-right" :size="13" class="graph-relation__arrow" />
              </button>
            </li>
          </ul>
          <p v-else class="graph-hint">
            暂无语义关联。可以到知识关联页手动创建，或接受系统推荐的关联建议。
          </p>
        </section>

        <section class="graph-section">
          <h3>
            关联资料
            <span class="graph-section__count">{{ pointMaterials.length }}</span>
          </h3>
          <div v-if="materialsLoading" class="graph-hint" role="status">正在读取关联资料…</div>
          <p v-else-if="materialsError" class="graph-hint" role="alert">{{ materialsError }}</p>
          <ul v-else-if="pointMaterials.length" class="graph-relations">
            <li v-for="link in pointMaterials" :key="link.material_id">
              <button
                type="button"
                class="graph-relation"
                :title="`${link.material_name} · ${materialRangeLabel(link.kind, link.locator, link.end_locator) || '全文'}`"
                @click="openMaterial(link)"
              >
                <AppIcon name="library" :size="14" />
                <span class="graph-relation__body">
                  <span class="graph-relation__title">{{ link.material_name }}</span>
                  <span class="graph-relation__meta">
                    {{ materialRangeLabel(link.kind, link.locator, link.end_locator) || '全文' }}
                  </span>
                </span>
                <AppIcon name="chevron-right" :size="13" class="graph-relation__arrow" />
              </button>
            </li>
          </ul>
          <p v-else class="graph-hint">暂无关联资料。</p>
        </section>

        <section v-if="mastery.layerEnabled" class="graph-section graph-mastery" aria-label="学习情况">
          <h3>
            学习情况
            <span v-if="selectedSummary" class="graph-mastery__scope">{{ scopeLabel }}</span>
          </h3>

          <div v-if="mastery.isLoadingDetail && !selectedDetail" class="graph-mastery__state" role="status">
            <span class="spinner" />
            正在加载学习情况…
          </div>

          <div v-else-if="mastery.detailError" class="graph-mastery__error" role="alert">
            <AppIcon name="alert" :size="14" />
            <span class="graph-mastery__error-text">{{ mastery.detailError }}</span>
            <button type="button" class="graph-mastery__retry" @click="retryMasteryDetail">
              重试
            </button>
          </div>

          <template v-else-if="selectedSummary && masteryMeta">
            <div class="graph-mastery__status">
              <span
                class="graph-mastery__badge"
                :class="`graph-mastery__badge--${masteryMeta.tone}`"
                :title="masteryMeta.description"
              >
                <AppIcon :name="masteryMeta.icon" :size="12" />
                {{ masteryMeta.label }}
              </span>
              <span class="graph-mastery__window">
                {{ selectedSummary.evidence.window_start_day }} ~ {{ selectedSummary.evidence.window_end_day }}
              </span>
            </div>

            <p class="graph-mastery__description">{{ masteryMeta.description }}</p>

            <dl class="graph-mastery__evidence">
              <div>
                <dt>活跃卡片</dt>
                <dd>{{ selectedSummary.evidence.active_card_count }} 张</dd>
              </div>
              <div>
                <dt>到期卡片</dt>
                <dd>{{ selectedSummary.evidence.due_card_count }} 张</dd>
              </div>
              <div>
                <dt>近 {{ selectedSummary.evidence.window_days }} 天复习</dt>
                <dd>{{ selectedSummary.evidence.recent_reviews }} 次</dd>
              </div>
              <div>
                <dt>近 {{ selectedSummary.evidence.window_days }} 天忘记</dt>
                <dd>
                  {{ selectedSummary.evidence.recent_again_count }} 次
                  （{{ formatMasteryRate(selectedSummary.evidence) }}）
                </dd>
              </div>
              <div>
                <dt>累计复习</dt>
                <dd>{{ selectedSummary.evidence.total_reviews }} 次</dd>
              </div>
            </dl>

            <p class="graph-mastery__rule">
              判定规则：{{ MASTERY_RULE_TEXT }}
            </p>

            <div class="graph-mastery__actions">
              <RouterLink
                v-if="selectedSummary.status === 'no_cards'"
                :to="{ name: 'notes', query: { point: selected.id } }"
                class="primary-button graph-mastery__action"
              >
                <AppIcon name="notes" :size="13" />
                从笔记制卡
              </RouterLink>

              <template v-else-if="selectedSummary.status === 'insufficient'">
                <RouterLink
                  v-if="scopedReviewRoute"
                  :to="scopedReviewRoute"
                  class="primary-button graph-mastery__action"
                >
                  <AppIcon name="review" :size="13" />
                  开始学习
                </RouterLink>
              </template>

              <template v-else-if="selectedSummary.status === 'due'">
                <RouterLink
                  v-if="scopedReviewRoute"
                  :to="scopedReviewRoute"
                  class="primary-button graph-mastery__action"
                >
                  <AppIcon name="review" :size="13" />
                  进入复习队列
                </RouterLink>
              </template>

              <template v-else-if="selectedSummary.status === 'needs_consolidation'">
                <button
                  type="button"
                  class="primary-button graph-mastery__action"
                  :aria-expanded="showWeakCards"
                  @click="revealWeakCards"
                >
                  <AppIcon name="alert" :size="13" />
                  查看错卡
                </button>
                <RouterLink
                  v-if="scopedReviewRoute"
                  :to="scopedReviewRoute"
                  class="ghost-button graph-mastery__action"
                >
                  <AppIcon name="review" :size="13" />
                  进入复习队列
                </RouterLink>
              </template>

              <template v-else-if="selectedSummary.status === 'stable'">
                <button
                  type="button"
                  class="ghost-button graph-mastery__action"
                  @click="focusTrend"
                >
                  <AppIcon name="chart" :size="13" />
                  查看趋势
                </button>
                <RouterLink
                  v-if="scopedReviewRoute"
                  :to="scopedReviewRoute"
                  class="primary-button graph-mastery__action"
                >
                  <AppIcon name="review" :size="13" />
                  继续学习
                </RouterLink>
              </template>

              <RouterLink
                v-if="allCardsRoute"
                :to="allCardsRoute"
                class="ghost-button graph-mastery__action"
              >
                <AppIcon name="library" :size="13" />
                查看全部卡片
              </RouterLink>
            </div>

            <div
              v-if="selectedDetail"
              ref="trendRef"
              class="graph-mastery__trend"
              aria-label="近 7 天复习趋势"
            >
              <h4>近 {{ selectedSummary.evidence.window_days }} 天趋势</h4>
              <div class="graph-mastery__bars">
                <div
                  v-for="day in trendPoints"
                  :key="day.day_key"
                  class="graph-mastery__day"
                  :title="`${day.day_key}：复习 ${day.total} 次，忘记 ${day.again} 次`"
                >
                  <div class="graph-mastery__bar-track">
                    <span
                      class="graph-mastery__bar-total"
                      :style="{ height: `${day.heightPercent}%` }"
                    />
                    <span
                      class="graph-mastery__bar-again"
                      :style="{ height: `${day.againHeightPercent}%` }"
                    />
                  </div>
                  <span class="graph-mastery__day-label">{{ day.label }}</span>
                </div>
              </div>
            </div>

            <div
              v-if="selectedSummary.status === 'needs_consolidation' && showWeakCards"
              ref="weakListRef"
              class="graph-mastery__cards"
              aria-label="近 7 天错卡"
            >
              <h4>近 7 天错卡（{{ selectedDetail?.weak_cards.length ?? 0 }}）</h4>
              <p v-if="!selectedDetail" class="graph-mastery__empty">正在加载错卡…</p>
              <p v-else-if="selectedDetail.weak_cards.length === 0" class="graph-mastery__empty">
                近 7 天没有需要巩固的错卡。
              </p>
              <ul v-else class="graph-mastery__card-list">
                <li v-for="card in selectedDetail.weak_cards" :key="card.card_id" class="graph-mastery__card">
                  <p class="graph-mastery__card-front" :title="card.front_md">
                    {{ formatMasteryCardExcerpt(card) }}
                  </p>
                  <p class="graph-mastery__card-meta">
                    忘记 {{ card.recent_again_count }} 次 · {{ card.note_title || card.knowledge_point_title }}
                  </p>
                  <button
                    type="button"
                    class="ghost-button graph-mastery__card-button"
                    @click="openWeakCardNote(card)"
                  >
                    <AppIcon name="notes" :size="12" />
                    回看原文
                  </button>
                </li>
              </ul>
            </div>

            <div
              v-if="selectedDetail && selectedDetail.due_cards.length > 0"
              class="graph-mastery__cards"
              aria-label="到期卡片"
            >
              <h4>到期卡片（{{ selectedDetail.due_cards.length }}）</h4>
              <ul class="graph-mastery__card-list">
                <li v-for="card in selectedDetail.due_cards" :key="card.card_id" class="graph-mastery__card">
                  <p class="graph-mastery__card-front" :title="card.front_md">
                    {{ formatMasteryCardExcerpt(card) }}
                  </p>
                  <p class="graph-mastery__card-meta">
                    {{ dueCardLabel(card) }} · {{ card.note_title || card.knowledge_point_title }}
                  </p>
                  <RouterLink
                    :to="buildScopedReviewRoute(card.knowledge_point_id, false)"
                    class="ghost-button graph-mastery__card-button"
                  >
                    <AppIcon name="review" :size="12" />
                    复习此卡
                  </RouterLink>
                </li>
              </ul>
            </div>
          </template>

          <p v-else-if="!mastery.isLoadingDetail" class="graph-hint">
            暂无该知识点的学习情况数据。
          </p>
        </section>

        <section class="graph-section">
          <h3>快捷操作</h3>
          <div class="graph-actions">
            <RouterLink
              :to="{ name: 'notes', query: { point: selected.id } }"
              class="ghost-button graph-actions__button"
            >
              <AppIcon name="notes" :size="14" />
              在笔记中打开
            </RouterLink>
            <RouterLink
              :to="{
                name: 'knowledge-points',
                params: { courseId: store.activeCourseId ?? undefined },
                query: { point: selected.id },
              }"
              class="ghost-button graph-actions__button"
            >
              <AppIcon name="tree" :size="14" />
              查看知识点详情
            </RouterLink>
            <RouterLink
              :to="{ name: 'relations', query: { point: selected.id } }"
              class="ghost-button graph-actions__button"
            >
              <AppIcon name="link" :size="14" />
              管理知识点关联
            </RouterLink>
          </div>
        </section>
      </div>
    </template>

    <template v-else>
      <header class="graph-detail__head">
        <div class="graph-detail__title">
          <span class="graph-detail__eyebrow">当前课程</span>
          <h2>{{ store.activeCourse?.name ?? '图谱概览' }}</h2>
        </div>
      </header>

      <div class="graph-detail__body">
        <p v-if="store.activeCourse?.description" class="graph-description">
          {{ store.activeCourse.description }}
        </p>
        <p v-else class="graph-hint">点击图中的任意知识点节点，查看详情与关联。</p>

        <div class="graph-stats">
          <div class="graph-stat">
            <strong>{{ store.visiblePoints.length }}</strong>
            <span>当前节点</span>
          </div>
          <div class="graph-stat">
            <strong>{{ store.hierarchyEdgeCount }}</strong>
            <span>层级连线</span>
          </div>
          <div class="graph-stat">
            <strong>{{ store.visibleRelations.length }}</strong>
            <span>语义连线</span>
          </div>
          <div class="graph-stat">
            <strong>{{ store.activeTypeIds.length }}</strong>
            <span>启用类型</span>
          </div>
        </div>

        <section class="graph-section">
          <h3>读图说明</h3>
          <ul class="graph-guide">
            <li>
              <span class="graph-guide__line graph-guide__line--hierarchy" />
              虚线表示知识点之间的父子层级，由目录结构自动生成。
            </li>
            <li>
              <span class="graph-guide__dot" />
              实线表示语义关联，颜色对应关联类型，箭头表示有向关系。
            </li>
            <li>
              <AppIcon name="graph" :size="13" />
              滚轮缩放、拖拽空白平移、拖动节点调整位置；「重新布局」可恢复自动布局。
            </li>
            <li>
              <AppIcon name="link" :size="13" />
              选中节点会高亮一跳关联并淡出其余节点；「全部标签」可显示所有关系标签。
            </li>
            <li>
              <AppIcon name="sparkles" :size="13" />
              关联类型与知识点内容来自本地 SQLite，筛选只影响当前视图。
            </li>
          </ul>
        </section>

        <section class="graph-section">
          <h3>关联类型</h3>
          <div v-if="store.types.length" class="graph-type-list">
            <span
              v-for="type in store.types"
              :key="type.id"
              class="graph-type"
              :class="{ 'is-off': !store.isTypeActive(type.id) }"
            >
              <span class="graph-type__dot" :style="{ background: type.color }" />
              {{ type.label }}
              <span class="graph-type__count">
                {{ store.typeUsageOf(type.id) }}
              </span>
            </span>
          </div>
          <p v-else class="graph-hint">还没有关联类型，请先到知识关联页创建。</p>
        </section>

        <RouterLink
          v-if="store.activeCourseId"
          :to="{ name: 'course-detail', params: { courseId: store.activeCourseId } }"
          class="graph-course-link"
        >
          查看课程详情
          <AppIcon name="arrow-right" :size="13" />
        </RouterLink>
      </div>
    </template>
  </aside>
</template>

<style scoped>
.graph-detail {
  display: flex;
  flex: 0 0 326px;
  flex-direction: column;
  width: 326px;
  min-width: 0;
  overflow: hidden;
  background: var(--color-surface);
  border-left: 1px solid var(--color-border);
}

.graph-detail__head {
  display: flex;
  flex: 0 0 auto;
  gap: 10px;
  align-items: flex-start;
  justify-content: space-between;
  padding: 18px 14px 14px 18px;
  border-bottom: 1px solid var(--color-border);
}

.graph-detail__title {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.graph-detail__eyebrow {
  color: var(--color-text-muted);
  font-size: 10px;
  font-weight: 500;
  letter-spacing: 0.06em;
}

.graph-detail__title h2 {
  overflow: hidden;
  color: var(--color-text);
  font-size: 16px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.graph-detail__body {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 18px;
  padding: 16px 18px 28px;
  overflow-y: auto;
}

.graph-path {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 4px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11px;
}

.graph-path__item {
  max-width: 150px;
  padding: 0;
  overflow: hidden;
  color: var(--color-text-secondary);
  font-size: 11px;
  white-space: nowrap;
  text-overflow: ellipsis;
  background: none;
  border: none;
}

.graph-path__item:hover {
  color: var(--color-accent-strong);
  text-decoration: underline;
  text-underline-offset: 3px;
}

.graph-path__item.is-current {
  color: var(--color-text);
  font-weight: 500;
}

.graph-path__sep {
  color: var(--color-border-strong);
}

.graph-stats {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 7px;
}

.graph-stat {
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: 9px 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.graph-stat strong {
  overflow: hidden;
  font-size: 16px;
  font-weight: 600;
  line-height: 1.3;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.graph-stat span {
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.graph-section {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding-top: 14px;
  border-top: 1px solid var(--color-border);
}

.graph-section h3 {
  display: flex;
  gap: 6px;
  align-items: center;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  font-weight: 600;
}

.graph-section__count {
  padding: 0 6px;
  color: var(--color-text-muted);
  font-size: 10px;
  font-weight: 500;
  line-height: 16px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.graph-description {
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.7;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.graph-description.is-empty {
  color: var(--color-text-muted);
}

.graph-hint {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.7;
}

.graph-relations {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.graph-relation {
  display: flex;
  gap: 8px;
  align-items: center;
  width: 100%;
  padding: 7px 8px;
  text-align: left;
  background: transparent;
  border: none;
  border-radius: 6px;
  transition: background-color var(--transition-fast);
}

.graph-relation:hover {
  background: var(--color-surface-hover);
}

.graph-relation__dot {
  flex: 0 0 auto;
  width: 7px;
  height: 7px;
  border-radius: 50%;
}

.graph-relation__body {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.graph-relation__title {
  overflow: hidden;
  color: var(--color-text);
  font-size: 12px;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.graph-relation__meta {
  color: var(--color-text-muted);
  font-size: 10px;
}

.graph-relation__direction {
  margin-left: 3px;
  color: var(--color-accent-strong);
}

.graph-relation__arrow {
  flex: 0 0 auto;
  color: var(--color-text-muted);
}

.graph-actions {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.graph-actions__button {
  justify-content: flex-start;
  height: 30px;
  padding: 0 10px;
  font-size: 11.5px;
}

.graph-guide {
  display: flex;
  flex-direction: column;
  gap: 8px;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.65;
}

.graph-guide li {
  display: flex;
  gap: 7px;
  align-items: flex-start;
}

.graph-guide svg {
  flex: 0 0 auto;
  margin-top: 1px;
  color: var(--color-text-muted);
}

.graph-guide__line {
  flex: 0 0 auto;
  width: 18px;
  margin-top: 8px;
  border-top: 1.5px solid var(--color-border-strong);
}

.graph-guide__line--hierarchy {
  border-top-style: dashed;
}

.graph-guide__dot {
  flex: 0 0 auto;
  width: 7px;
  height: 7px;
  margin-top: 5px;
  background: var(--color-accent);
  border-radius: 50%;
}

.graph-type-list {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.graph-type {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  padding: 0 7px;
  color: var(--color-text-secondary);
  font-size: 10.5px;
  line-height: 20px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.graph-type.is-off {
  opacity: 0.42;
}

.graph-type__dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
}

.graph-type__count {
  color: var(--color-text-muted);
  font-size: 9.5px;
}

.graph-mastery__scope {
  padding: 0 6px;
  color: var(--color-text-muted);
  font-size: 9.5px;
  font-weight: 500;
  line-height: 16px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.graph-mastery__state {
  display: flex;
  gap: 6px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11px;
}

.graph-mastery__error {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  padding: 8px 9px;
  color: var(--color-danger);
  font-size: 11px;
  line-height: 1.5;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.graph-mastery__error-text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.graph-mastery__retry {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 11px;
  font-weight: 600;
  background: none;
  border: none;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.graph-mastery__status {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
  justify-content: space-between;
}

.graph-mastery__badge {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  padding: 2px 8px;
  font-size: 11px;
  font-weight: 600;
  line-height: 18px;
  white-space: nowrap;
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.graph-mastery__badge--muted {
  color: var(--color-mastery-neutral);
  background: var(--color-mastery-neutral-soft);
}

.graph-mastery__badge--accent {
  color: var(--color-mastery-insufficient);
  background: var(--color-mastery-insufficient-soft);
  border-color: var(--color-mastery-insufficient-border);
}

.graph-mastery__badge--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border-color: color-mix(in srgb, var(--color-warning) 42%, transparent);
}

.graph-mastery__badge--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: color-mix(in srgb, var(--color-danger) 42%, transparent);
}

.graph-mastery__badge--success {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: color-mix(in srgb, var(--color-success) 42%, transparent);
}

.graph-mastery__window {
  color: var(--color-text-muted);
  font-size: 10px;
  white-space: nowrap;
}

.graph-mastery__description {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.6;
}

.graph-mastery__evidence {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 6px;
  margin: 0;
}

.graph-mastery__evidence div {
  padding: 6px 8px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.graph-mastery__evidence dt {
  color: var(--color-text-muted);
  font-size: 9.5px;
}

.graph-mastery__evidence dd {
  margin: 2px 0 0;
  color: var(--color-text);
  font-size: 12px;
  font-weight: 600;
  line-height: 1.45;
  overflow-wrap: anywhere;
}

.graph-mastery__rule {
  padding: 6px 8px;
  color: var(--color-text-muted);
  font-size: 10px;
  line-height: 1.55;
  background: var(--color-surface-soft);
  border-left: 2px solid var(--color-border-strong);
  border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
}

.graph-mastery__actions {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.graph-mastery__action {
  justify-content: flex-start;
  height: 30px;
  padding: 0 10px;
  font-size: 11.5px;
}

.graph-mastery__trend,
.graph-mastery__cards {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding-top: 10px;
  border-top: 1px dashed var(--color-border);
}

.graph-mastery__trend h4,
.graph-mastery__cards h4 {
  color: var(--color-text-secondary);
  font-size: 10.5px;
  font-weight: 600;
}

.graph-mastery__bars {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 4px;
  align-items: end;
}

.graph-mastery__day {
  display: flex;
  flex-direction: column;
  gap: 3px;
  align-items: center;
  min-width: 0;
}

.graph-mastery__bar-track {
  position: relative;
  width: 100%;
  max-width: 18px;
  height: 42px;
  overflow: hidden;
  background: var(--color-surface-soft);
  border-radius: 3px;
}

.graph-mastery__bar-total,
.graph-mastery__bar-again {
  position: absolute;
  right: 0;
  bottom: 0;
  left: 0;
}

.graph-mastery__bar-total {
  background: var(--color-accent-soft);
  border-top: 1px solid var(--color-accent);
}

.graph-mastery__bar-again {
  background: var(--color-danger);
  opacity: 0.85;
}

.graph-mastery__day-label {
  max-width: 100%;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 8.5px;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.graph-mastery__empty {
  color: var(--color-text-muted);
  font-size: 11px;
}

.graph-mastery__card-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.graph-mastery__card {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.graph-mastery__card-front {
  color: var(--color-text);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.graph-mastery__card-meta {
  color: var(--color-text-muted);
  font-size: 10px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.graph-mastery__card-button {
  align-self: flex-start;
  height: 24px;
  padding: 0 8px;
  font-size: 10.5px;
}

.graph-course-link {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  margin-top: auto;
  padding-top: 8px;
  color: var(--color-accent-strong);
  font-size: 11px;
}

.graph-course-link:hover {
  text-decoration: underline;
  text-underline-offset: 3px;
}

@media (max-width: 1120px) {
  .graph-detail {
    flex-basis: 292px;
    width: 292px;
  }
}
</style>
