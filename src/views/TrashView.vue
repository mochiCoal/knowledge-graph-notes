<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import MaterialPanel from '@/components/materials/MaterialPanel.vue'
import AppIcon from '@/components/common/AppIcon.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import PageHeader from '@/components/common/PageHeader.vue'
import type { IconName } from '@/components/common/icons'
import TrashSubtreeRestoreDialog from '@/components/notes/TrashSubtreeRestoreDialog.vue'
import { useCoursesStore } from '@/stores/courses'
import { useGraphStore } from '@/stores/graph'
import { useKnowledgePointsStore } from '@/stores/knowledgePoints'
import { useNotesStore } from '@/stores/notes'
import { useTrashStore, type TrashTab } from '@/stores/trash'
import { formatDate } from '@/utils/format'
import type {
  TrashNoteItem,
  TrashSubtreeItem,
  TrashSubtreeRestoreResult,
} from '@/types'

const materialCount = ref(0)
const materialPanel = ref<InstanceType<typeof MaterialPanel>>()
const trash = useTrashStore()
const notesStore = useNotesStore()
const coursesStore = useCoursesStore()
const knowledgePointsStore = useKnowledgePointsStore()
const graphStore = useGraphStore()

const emptyConfirmOpen = ref(false)
const purgeNoteTarget = ref<TrashNoteItem | null>(null)
const purgeSubtreeTarget = ref<TrashSubtreeItem | null>(null)
const restoreItem = ref<TrashSubtreeItem | null>(null)
const restoreDialogOpen = ref(false)
const purgeBusy = ref(false)

const tabItems = computed<Array<{ value: TrashTab; label: string; icon: IconName; count: number }>>(
  () => [
    { value: 'notes', label: '笔记', icon: 'notes', count: trash.notes.length },
    { value: 'subtrees', label: '知识点与课程', icon: 'tree', count: trash.subtrees.length },
  ],
)

const emptyConfirmMessage = computed(
  () =>
    `确定清空回收站吗？将彻底删除回收站中的 ${trash.notes.length} 条笔记、` +
    `${trash.subtrees.length} 个知识点或课程快照、${materialCount.value} 份独立资料及课程附带原件，删除后无法恢复，笔记历史版本、卡片与评分记录也会一并清除。`,
)

const purgeNoteMessage = computed(() => {
  const target = purgeNoteTarget.value
  if (!target) return ''
  return (
    `确定彻底删除笔记「${target.title}」吗？删除后无法恢复，笔记的历史版本、` +
    `标签关系、复习卡片与评分记录也会一并永久清除。`
  )
})

const purgeSubtreeMessage = computed(() => {
  const target = purgeSubtreeTarget.value
  if (!target) return ''
  const label = target.entity_type === 'course' ? '课程' : '知识点'
  return (
    `确定彻底删除${label}「${target.root_title}」的回收站快照吗？删除后无法恢复，` +
    `快照中的 ${target.note_count} 条笔记、${target.card_count} 张卡片及其版本与评分记录也会永久清除。`
  )
})

const activeLoading = computed(() =>
  trash.activeTab === 'notes' ? trash.isLoadingNotes : trash.isLoadingSubtrees,
)

onMounted(() => {
  void trash.initialize()
})

function selectTab(tab: TrashTab): void {
  void trash.selectTab(tab)
}

function onTabKeydown(event: KeyboardEvent): void {
  const keys = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End']
  if (!keys.includes(event.key)) return
  event.preventDefault()
  const items = tabItems.value
  const index = items.findIndex((item) => item.value === trash.activeTab)
  let next = index
  if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
    next = (index + items.length - 1) % items.length
  }
  if (event.key === 'ArrowDown' || event.key === 'ArrowRight') next = (index + 1) % items.length
  if (event.key === 'Home') next = 0
  if (event.key === 'End') next = items.length - 1
  selectTab(items[next]!.value)
  const buttons = (event.currentTarget as HTMLElement)
    .closest('[role="tablist"]')
    ?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
  buttons?.[next]?.focus()
}

function openEmptyConfirm(): void {
  if ((!trash.hasAnyTrash && !materialCount.value) || trash.emptyBusy) return
  emptyConfirmOpen.value = true
}

function cancelEmptyConfirm(): void {
  if (!trash.emptyBusy) emptyConfirmOpen.value = false
}

async function confirmEmpty(): Promise<void> {
  if (trash.emptyBusy) return
  const ok = await trash.emptyAll()
  await materialPanel.value?.refresh()
  emptyConfirmOpen.value = false
  if (ok) await refreshAfterNoteTrashChange()
}

function openPurgeNote(item: TrashNoteItem): void {
  purgeNoteTarget.value = item
}

function cancelPurgeNote(): void {
  if (!purgeBusy.value) purgeNoteTarget.value = null
}

async function confirmPurgeNote(): Promise<void> {
  const target = purgeNoteTarget.value
  if (!target || purgeBusy.value) return
  purgeBusy.value = true
  try {
    await trash.purgeNote(target)
    purgeNoteTarget.value = null
  } finally {
    purgeBusy.value = false
  }
}

function openPurgeSubtree(item: TrashSubtreeItem): void {
  purgeSubtreeTarget.value = item
}

function cancelPurgeSubtree(): void {
  if (!purgeBusy.value) purgeSubtreeTarget.value = null
}

async function confirmPurgeSubtree(): Promise<void> {
  const target = purgeSubtreeTarget.value
  if (!target || purgeBusy.value) return
  purgeBusy.value = true
  try {
    const ok = await trash.purgeSubtree(target)
    purgeSubtreeTarget.value = null
    if (ok) await refreshAfterSubtreeChange()
  } finally {
    purgeBusy.value = false
  }
}

function openRestoreSubtree(item: TrashSubtreeItem): void {
  trash.clearActionError()
  restoreItem.value = item
  restoreDialogOpen.value = true
}

function closeRestoreDialog(): void {
  restoreDialogOpen.value = false
  restoreItem.value = null
}

async function onSubtreeRestored(_result: TrashSubtreeRestoreResult): Promise<void> {
  const item = restoreItem.value
  closeRestoreDialog()
  if (!item) return
  await refreshAfterSubtreeChange()
}

async function refreshAfterNoteTrashChange(): Promise<void> {
  try {
    if (notesStore.initialized) await notesStore.refreshCatalog()
  } catch {
    // 目录刷失败不阻断回收站操作
  }
}

async function restoreNote(item: TrashNoteItem): Promise<void> {
  const restored = await trash.restoreNote(item)
  if (!restored) return
  try {
    if (notesStore.initialized) {
      await notesStore.refreshCatalog()
      if (notesStore.selectedPointId === item.knowledge_point_id && !notesStore.note) {
        await notesStore.reloadSelectedNote()
      }
    }
  } catch {
    // 目录刷失败不阻断恢复结果
  }
}

async function refreshAfterSubtreeChange(): Promise<void> {
  try {
    if (notesStore.initialized) await notesStore.refreshCatalog()
    if (coursesStore.initialized) await coursesStore.fetchCourses(true)
    if (knowledgePointsStore.initialized) await knowledgePointsStore.refresh()
    if (graphStore.initialized) await graphStore.refresh()
  } catch {
    // 其它页面数据刷新失败不阻断回收站操作
  }
}

function remainingLabel(days: number): string {
  return days <= 0 ? '即将清理' : `剩余 ${days} 天`
}
</script>

<template>
  <div class="page trash-page">
    <PageHeader title="回收站" description="已删除的笔记、知识点与课程会先保存在回收站，可在保留期限内恢复。">
      <template #actions>
        <button
          type="button"
          class="ghost-button"
          :disabled="trash.isLoadingNotes || trash.isLoadingSubtrees || trash.emptyBusy"
          @click="trash.initialize(); materialPanel?.refresh()"
        >
          <AppIcon name="refresh" :size="15" />
          刷新
        </button>
        <button
          type="button"
          class="danger-button"
          :disabled="(!trash.hasAnyTrash && !materialCount) || trash.emptyBusy || trash.actionBusyId !== null"
          @click="openEmptyConfirm"
        >
          <AppIcon name="trash" :size="15" />
          {{ trash.emptyBusy ? '清空中…' : '清空回收站' }}
        </button>
      </template>
    </PageHeader>
    <MaterialPanel ref="materialPanel" deleted @count="materialCount=$event" />

    <div v-if="trash.actionError" class="trash-banner trash-banner--error" role="alert">
      <AppIcon name="alert" :size="15" />
      <span class="trash-banner__text">{{ trash.actionError }}</span>
      <button type="button" class="trash-banner__close" @click="trash.clearActionError()">
        关闭
      </button>
    </div>

    <div v-if="trash.notice" class="trash-banner trash-banner--success" role="status">
      <AppIcon name="check" :size="15" />
      <span class="trash-banner__text">{{ trash.notice }}</span>
      <button type="button" class="trash-banner__close" @click="trash.clearNotice()">
        关闭
      </button>
    </div>

    <div class="trash-tabs" role="tablist" aria-label="回收站分类">
      <button
        v-for="item in tabItems"
        :id="`trash-tab-${item.value}`"
        :key="item.value"
        type="button"
        role="tab"
        class="trash-tab"
        :class="{ 'is-active': trash.activeTab === item.value }"
        :aria-selected="trash.activeTab === item.value"
        :aria-controls="`trash-panel-${item.value}`"
        :tabindex="trash.activeTab === item.value ? 0 : -1"
        @click="selectTab(item.value)"
        @keydown="onTabKeydown"
      >
        <AppIcon :name="item.icon" :size="15" />
        <span>{{ item.label }}</span>
        <span class="trash-tab__count">{{ item.count }}</span>
      </button>
    </div>

    <section
      v-if="trash.activeTab === 'notes'"
      id="trash-panel-notes"
      role="tabpanel"
      aria-labelledby="trash-tab-notes"
      class="trash-panel"
    >
      <div v-if="activeLoading && trash.notes.length === 0" class="trash-state" role="status">
        <span class="spinner" />
        <span>正在读取回收站笔记…</span>
      </div>

      <div v-else-if="trash.notesError && trash.notes.length === 0" class="trash-state trash-state--error" role="alert">
        <AppIcon name="alert" :size="22" />
        <strong>回收站笔记加载失败</strong>
        <span>{{ trash.notesError }}</span>
        <button type="button" class="ghost-button" @click="trash.loadNotes()">重试</button>
      </div>

      <div v-else-if="trash.notes.length === 0" class="trash-state">
        <div class="trash-state__icon">
          <AppIcon name="trash" :size="24" />
        </div>
        <strong>回收站里没有笔记</strong>
        <span>在笔记页删除的笔记会先移到这里，可在保留期限内恢复。</span>
      </div>

      <template v-else>
        <div v-if="trash.notesError" class="trash-inline-error" role="alert">
          <AppIcon name="alert" :size="14" />
          <span>{{ trash.notesError }}</span>
          <button type="button" class="inline-link" @click="trash.loadNotes()">重试</button>
        </div>

        <ul class="trash-note-list">
          <li v-for="item in trash.notes" :key="item.note_id" class="trash-note-card">
            <div class="trash-note-card__main">
              <div class="trash-note-card__title-row">
                <h3 class="trash-note-card__title" :title="item.title">{{ item.title || '（无标题）' }}</h3>
                <span class="trash-note-card__remaining" :class="{ 'is-urgent': item.remaining_days <= 1 }">
                  {{ remainingLabel(item.remaining_days) }}
                </span>
              </div>
              <p class="trash-note-card__path" :title="`${item.course_name} / ${item.knowledge_point_title}`">
                <span>{{ item.course_name }}</span>
                <AppIcon name="chevron-right" :size="11" />
                <span>{{ item.knowledge_point_title }}</span>
              </p>
              <p class="trash-note-card__excerpt" :title="item.excerpt">{{ item.excerpt || '（空笔记）' }}</p>
              <dl class="trash-note-card__meta">
                <div>
                  <dt>删除时间</dt>
                  <dd>{{ formatDate(item.deleted_at) }}</dd>
                </div>
                <div>
                  <dt>到期时间</dt>
                  <dd>{{ formatDate(item.expire_at) }}</dd>
                </div>
                <div>
                  <dt>活跃卡片</dt>
                  <dd>{{ item.active_card_count }} 张</dd>
                </div>
                <div>
                  <dt>历史版本</dt>
                  <dd>{{ item.version_count }} 个</dd>
                </div>
              </dl>
            </div>
            <div class="trash-card-actions">
              <button
                type="button"
                class="primary-button"
                :disabled="trash.actionBusyId !== null"
                @click="restoreNote(item)"
              >
                <AppIcon name="restore" :size="14" />
                恢复
              </button>
              <button
                type="button"
                class="danger-outline-button"
                :disabled="trash.actionBusyId !== null"
                @click="openPurgeNote(item)"
              >
                <AppIcon name="trash" :size="14" />
                彻底删除
              </button>
            </div>
          </li>
        </ul>
      </template>
    </section>

    <section
      v-else
      id="trash-panel-subtrees"
      role="tabpanel"
      aria-labelledby="trash-tab-subtrees"
      class="trash-panel"
    >
      <div v-if="activeLoading && trash.subtrees.length === 0" class="trash-state" role="status">
        <span class="spinner" />
        <span>正在读取知识点与课程回收站…</span>
      </div>

      <div v-else-if="trash.subtreesError && trash.subtrees.length === 0" class="trash-state trash-state--error" role="alert">
        <AppIcon name="alert" :size="22" />
        <strong>知识点与课程回收站加载失败</strong>
        <span>{{ trash.subtreesError }}</span>
        <button type="button" class="ghost-button" @click="trash.loadSubtrees()">重试</button>
      </div>

      <div v-else-if="trash.subtrees.length === 0" class="trash-state">
        <div class="trash-state__icon">
          <AppIcon name="tree" :size="24" />
        </div>
        <strong>回收站里没有知识点或课程</strong>
        <span>删除知识点或课程时，其子树会保存为快照，可在这里恢复。</span>
      </div>

      <template v-else>
        <div v-if="trash.subtreesError" class="trash-inline-error" role="alert">
          <AppIcon name="alert" :size="14" />
          <span>{{ trash.subtreesError }}</span>
          <button type="button" class="inline-link" @click="trash.loadSubtrees()">重试</button>
        </div>

        <ul class="trash-note-list">
          <li v-for="item in trash.subtrees" :key="item.batch_id" class="trash-note-card">
            <div class="trash-note-card__main">
              <div class="trash-note-card__title-row">
                <span class="trash-subtree-type">
                  {{ item.entity_type === 'course' ? '课程' : '知识点' }}
                </span>
                <h3 class="trash-note-card__title" :title="item.root_title">{{ item.root_title }}</h3>
                <span class="trash-note-card__remaining" :class="{ 'is-urgent': item.remaining_days <= 1 }">
                  {{ remainingLabel(item.remaining_days) }}
                </span>
              </div>
              <p class="trash-note-card__path">
                <span>{{ item.course_name ?? '课程已删除' }}</span>
              </p>
              <dl class="trash-note-card__meta">
                <div>
                  <dt>笔记</dt>
                  <dd>{{ item.note_count }} 条</dd>
                </div>
                <div>
                  <dt>卡片</dt>
                  <dd>{{ item.card_count }} 张</dd>
                </div>
                <div>
                  <dt>关联</dt>
                  <dd>{{ item.relation_count }} 条</dd>
                </div>
                <div>
                  <dt>删除时间</dt>
                  <dd>{{ formatDate(item.deleted_at) }}</dd>
                </div>
                <div>
                  <dt>到期时间</dt>
                  <dd>{{ formatDate(item.expire_at) }}</dd>
                </div>
              </dl>
            </div>
            <div class="trash-card-actions">
              <button
                type="button"
                class="primary-button"
                :disabled="trash.actionBusyId !== null"
                @click="openRestoreSubtree(item)"
              >
                <AppIcon name="restore" :size="14" />
                恢复
              </button>
              <button
                type="button"
                class="danger-outline-button"
                :disabled="trash.actionBusyId !== null"
                @click="openPurgeSubtree(item)"
              >
                <AppIcon name="trash" :size="14" />
                彻底删除
              </button>
            </div>
          </li>
        </ul>
      </template>
    </section>

    <ConfirmDialog
      :open="emptyConfirmOpen"
      title="清空回收站"
      :message="emptyConfirmMessage"
      confirm-text="清空回收站"
      :busy="trash.emptyBusy"
      @cancel="cancelEmptyConfirm"
      @confirm="confirmEmpty"
    />

    <ConfirmDialog
      :open="purgeNoteTarget !== null"
      title="彻底删除笔记"
      :message="purgeNoteMessage"
      confirm-text="彻底删除"
      :busy="purgeBusy"
      @cancel="cancelPurgeNote"
      @confirm="confirmPurgeNote"
    />

    <ConfirmDialog
      :open="purgeSubtreeTarget !== null"
      title="彻底删除子树快照"
      :message="purgeSubtreeMessage"
      confirm-text="彻底删除"
      :busy="purgeBusy"
      @cancel="cancelPurgeSubtree"
      @confirm="confirmPurgeSubtree"
    />

    <TrashSubtreeRestoreDialog
      :open="restoreDialogOpen"
      :item="restoreItem"
      @close="closeRestoreDialog"
      @restored="onSubtreeRestored"
    />
  </div>
</template>

<style scoped>
.trash-page {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

.trash-banner {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 9px 12px;
  font-size: 12px;
  border-radius: var(--radius-sm);
}

.trash-banner--error {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.trash-banner--success {
  color: var(--color-success);
  background: var(--color-success-soft);
}

.trash-banner__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.trash-banner__close {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 11.5px;
  text-decoration: underline;
  background: none;
  border: none;
}

.trash-tabs {
  display: flex;
  gap: 24px;
  border-bottom: 1px solid var(--color-border);
}

.trash-tab {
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

.trash-tab:hover {
  color: var(--color-accent);
}

.trash-tab.is-active {
  color: var(--color-accent-strong);
  border-color: var(--color-accent);
}

.trash-tab__count {
  padding: 0 6px;
  color: var(--color-text-muted);
  font-size: 10.5px;
  font-weight: 600;
  line-height: 17px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.trash-panel {
  min-width: 0;
}

.trash-state {
  display: flex;
  flex-direction: column;
  gap: 8px;
  align-items: center;
  justify-content: center;
  min-height: 180px;
  padding: 24px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.6;
  text-align: center;
}

.trash-state strong {
  color: var(--color-text);
  font-size: 13.5px;
}

.trash-state--error {
  color: var(--color-danger);
}

.trash-state__icon {
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  color: var(--color-text-muted);
  background: var(--color-surface-soft);
  border-radius: 12px;
}

.trash-inline-error {
  display: flex;
  gap: 6px;
  align-items: center;
  margin-bottom: 10px;
  padding: 8px 10px;
  color: var(--color-danger);
  font-size: 12px;
  background: var(--color-danger-soft);
  border-radius: var(--radius-sm);
}

.inline-link {
  padding: 0;
  color: inherit;
  font-size: inherit;
  font-weight: 600;
  text-decoration: underline;
  background: none;
  border: none;
}

.trash-note-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.trash-note-card {
  display: flex;
  flex-wrap: wrap;
  gap: 12px 18px;
  align-items: center;
  justify-content: space-between;
  padding: 14px 16px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.trash-note-card__main {
  display: flex;
  flex: 1 1 380px;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.trash-note-card__title-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  min-width: 0;
}

.trash-note-card__title {
  min-width: 0;
  margin: 0;
  overflow: hidden;
  color: var(--color-text);
  font-size: 14px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.trash-note-card__remaining {
  flex: 0 0 auto;
  padding: 1px 7px;
  color: var(--color-text-secondary);
  font-size: 10.5px;
  font-weight: 600;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.trash-note-card__remaining.is-urgent {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: transparent;
}

.trash-subtree-type {
  flex: 0 0 auto;
  padding: 1px 7px;
  color: var(--color-accent-strong);
  font-size: 10.5px;
  font-weight: 600;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.trash-note-card__path {
  display: flex;
  gap: 3px;
  align-items: center;
  min-width: 0;
  margin: 0;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 11.5px;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.trash-note-card__excerpt {
  display: -webkit-box;
  margin: 0;
  overflow: hidden;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.55;
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  line-clamp: 2;
}

.trash-note-card__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 16px;
  margin: 2px 0 0;
}

.trash-note-card__meta div {
  display: flex;
  gap: 5px;
  align-items: baseline;
  font-size: 11px;
}

.trash-note-card__meta dt {
  color: var(--color-text-muted);
}

.trash-note-card__meta dd {
  margin: 0;
  color: var(--color-text-secondary);
}

.trash-card-actions {
  display: flex;
  flex: 0 0 auto;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.danger-outline-button {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  height: 32px;
  padding: 0 10px;
  color: var(--color-danger);
  font-size: 12px;
  font-weight: 500;
  white-space: nowrap;
  background: transparent;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.danger-outline-button:hover:not(:disabled) {
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.danger-outline-button:disabled,
.primary-button:disabled {
  cursor: not-allowed;
  opacity: 0.45;
}

@container page (max-width: 480px) {
  .trash-tabs {
    gap: 0;
    justify-content: space-between;
  }

  .trash-card-actions {
    width: 100%;
  }

  .trash-card-actions button {
    flex: 1;
    justify-content: center;
  }
}
</style>
