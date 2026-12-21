<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { useKnowledgePointsStore } from '@/stores/knowledgePoints'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import { notesApi } from '@/services/notes'
import { relationsApi } from '@/services/relations'
import type { Course, RelationDetail } from '@/types'
import { formatDate } from '@/utils/format'

const props = withDefaults(
  defineProps<{
    /** 层级调整进行中 */
    hierarchyBusy?: boolean
    /** 课程迁移进行中 */
    courseBusy?: boolean
  }>(),
  {
    hierarchyBusy: false,
    courseBusy: false,
  },
)

const emit = defineEmits<{
  edit: []
  delete: []
  addChild: []
  openNote: [pointId: string, noteId?: string]
  openRelations: [pointId: string]
  indent: []
  outdent: []
  moveCourse: [courseId: string]
  retry: []
}>()

const store = useKnowledgePointsStore()

const targetCourseId = ref('')
const confirming = ref(false)
const sections = ['概览', '笔记', '关联'] as const
const section = ref<typeof sections[number]>('概览')
const articles = ref<[string, string][]>([])
const relations = ref<RelationDetail[]>([])
const loading = ref(false)
const error = ref('')
let request = 0

const detail = computed(() => store.detail)
const point = computed(() => detail.value?.point ?? null)

const canIndent = computed(() => {
  const current = point.value
  return current ? store.previousSibling(current.id) !== null : false
})

const canOutdent = computed(() => {
  const current = point.value
  return current ? store.parentOf(current.id) !== null : false
})

const indentHint = computed(() =>
  canIndent.value
    ? '成为同级中上一个知识点的子知识点'
    : '同级中前面没有知识点，无法再降为子级',
)

const outdentHint = computed(() =>
  canOutdent.value ? '提升一级，与父知识点同级' : '已经是顶层知识点',
)

/** 可迁移的目标课程（排除当前所属课程） */
const otherCourses = computed<Course[]>(() =>
  store.courses.filter((course) => course.id !== point.value?.course_id),
)

const canMoveCourse = computed(
  () => targetCourseId.value !== '' && !props.courseBusy && point.value !== null,
)

const transferMessage = computed(() => {
  const target = otherCourses.value.find(course => course.id === targetCourseId.value)
  const path = detail.value?.path.map(item => item.title).join(' / ')
  return [
    '来源：' + detail.value?.course_name + ' / ' + path,
    '目标：' + target?.name + ' / ' + point.value?.title,
    '所有子知识点和笔记将一起迁移。',
  ].join('\n')
})

async function loadContent() {
  const current = ++request
  const id = point.value?.id
  articles.value = []
  relations.value = []
  error.value = ''
  if (!id) return
  loading.value = true
  try {
    if (section.value === '关联') {
      const result = await relationsApi.listForPoint(id)
      if (current === request) relations.value = result
    } else {
      const result = await notesApi.listPointNotes(id)
      if (current === request) articles.value = result
    }
  } catch {
    if (current === request) error.value = '暂时无法读取内容'
  } finally {
    if (current === request) loading.value = false
  }
}

watch(
  () => point.value?.id,
  () => {
    targetCourseId.value = ''
    section.value = '概览'
    confirming.value = false
  },
)

watch([point, section], loadContent, { immediate: true })

function submitMoveCourse(): void {
  if (!canMoveCourse.value) return
  confirming.value = false
  emit('moveCourse', targetCourseId.value)
}
</script>

<template>
  <div class="detail-panel">
    <div v-if="store.isLoadingDetail" class="detail-state">
      <span class="spinner" />
      <span>正在加载知识点详情…</span>
    </div>

    <div v-else-if="store.detailError" class="detail-state detail-state--error">
      <AppIcon name="alert" :size="18" />
      <span>{{ store.detailError }}</span>
      <button type="button" class="ghost-button" @click="emit('retry')">重试</button>
    </div>

    <div v-else-if="!detail || !point" class="empty-panel detail-empty">
      <div class="empty-panel__icon">
        <AppIcon name="tree" :size="20" />
      </div>
      <h3>选择一个知识点</h3>
      <p>在左侧知识点树中点击任意节点，这里会显示它的详情与调整入口。</p>
    </div>

    <template v-else>
      <header class="detail-head">
        <div class="detail-head__titles">
          <h3>{{ point.title }}</h3>
          <span class="level-badge">
            {{ detail.depth === 0 ? '顶层知识点' : `第 ${detail.depth} 级` }}
          </span>
        </div>

        <div class="detail-head__actions">
          <button type="button" class="icon-button" title="编辑知识点" aria-label="编辑知识点" @click="emit('edit')">
            <AppIcon name="pencil" :size="15" />
          </button>
        </div>
      </header>

      <nav class="breadcrumb" aria-label="知识点路径">
        <template v-for="(item, index) in detail.path" :key="item.id">
          <span v-if="index > 0" class="breadcrumb__sep" aria-hidden="true">/</span>
          <button
            v-if="item.id !== point.id"
            type="button"
            class="breadcrumb__link"
            @click="store.selectPoint(item.id)"
          >
            {{ item.title }}
          </button>
          <span v-else class="breadcrumb__current">{{ item.title }}</span>
        </template>
      </nav>

      <div class="button-row tabs" role="group" aria-label="详情分区">
        <button
          v-for="item in sections"
          :key="item"
          :aria-pressed="section === item"
          @click="section = item"
        >{{ item }}</button>
      </div>

      <div v-if="section === '概览'" class="detail-stats">
        <div class="detail-stat">
          <strong>{{ detail.child_count }}</strong>
          <span>直接子项</span>
        </div>
        <div class="detail-stat">
          <strong>{{ detail.descendant_count }}</strong>
          <span>全部后代</span>
        </div>
        <div class="detail-stat">
          <strong>{{ detail.note_count }}</strong>
          <span>直接笔记</span>
        </div>
        <div class="detail-stat">
          <strong>{{ detail.relation_count }}</strong>
          <span>语义关联</span>
        </div>
      </div>

      <section v-if="section === '概览'" class="detail-section">
        <h4>知识点描述</h4>
        <p class="detail-description" :class="{ 'is-empty': !point.description }">
          {{ point.description || '暂无描述，点击右上角编辑补充。' }}
        </p>
      </section>

      <p v-if="loading" role="status">读取中…</p>
      <p v-else-if="error" role="alert">
        {{ error }} <button class="ghost-button" @click="loadContent">重试</button>
      </p>
      <section v-else-if="section !== '关联'" class="detail-section">
        <h4>直属笔记 · {{ articles.length }}</h4>
        <button v-for="[id, title] in articles" :key="id" class="item" @click="emit('openNote', point.id, id)">
          <AppIcon name="notes" :size="15" />{{ title }}
        </button>
        <button v-if="!articles.length" class="ghost-button" @click="emit('openNote', point.id)">写笔记</button>
      </section>
      <section v-else class="detail-section">
        <h4>{{ detail.outgoing_relation_count }} 条出边 · {{ detail.incoming_relation_count }} 条入边</h4>
        <p v-for="rel in relations" :key="rel.id" class="detail-description">
          {{ rel.source_title }} {{ rel.directed ? '→' : '↔' }} {{ rel.target_title }} · {{ rel.relation_label }}
        </p>
        <button class="ghost-button" @click="emit('openRelations', point.id)">管理关联</button>
      </section>

      <section v-if="section === '概览'" class="detail-section">
        <h4>子知识点 · {{ detail.child_count }}</h4>
        <button
          v-for="child in store.selectedNode?.children"
          :key="child.id"
          class="item"
          @click="store.selectPoint(child.id)"
        >
          <AppIcon name="tree" :size="15" />{{ child.title }}
        </button>
        <button class="ghost-button" @click="emit('addChild')">
          <AppIcon name="plus" :size="15" />新建子知识点
        </button>
      </section>

      <details :key="point.id">
        <summary>更多操作</summary>
        <section class="detail-section">
          <h4>
            层级调整
            <span class="detail-section__hint">通过调整父知识点改变层级</span>
          </h4>
          <div class="button-row">
            <button
              type="button"
              class="ghost-button button-row__item"
              :title="indentHint"
              :disabled="!canIndent || hierarchyBusy"
              @click="emit('indent')"
            >
              <AppIcon name="indent" :size="15" />
              降为子级
            </button>
            <button
              type="button"
              class="ghost-button button-row__item"
              :title="outdentHint"
              :disabled="!canOutdent || hierarchyBusy"
              @click="emit('outdent')"
            >
              <AppIcon name="outdent" :size="15" />
              提升一级
            </button>
          </div>
          <p class="detail-hint">{{ indentHint }}</p>
          <p class="detail-hint">{{ outdentHint }}</p>
        </section>

        <section v-if="otherCourses.length" class="detail-section">
          <h4>
            所属课程
            <span class="detail-section__hint">迁移时子知识点会一起移动</span>
          </h4>
          <p class="detail-course">
            当前：<strong>{{ detail.course_name }}</strong>
            <span v-if="detail.child_count > 0">（含 {{ detail.child_count }} 个子项）</span>
          </p>
          <div class="move-row">
            <select v-model="targetCourseId" aria-label="迁移目标课程" class="select" :disabled="courseBusy">
              <option value="">选择目标课程</option>
              <option v-for="course in otherCourses" :key="course.id" :value="course.id">
                {{ course.name }}
              </option>
            </select>
            <button
              type="button"
              class="ghost-button"
              :disabled="!canMoveCourse"
              @click="confirming = true"
            >
              {{ courseBusy ? '迁移中…' : '迁移' }}
            </button>
          </div>
        </section>

        <button class="danger-button" @click="emit('delete')">删除知识点</button>
      </details>
      <ConfirmDialog
        :open="confirming"
        title="确认迁移知识点"
        :message="transferMessage"
        confirm-text="确认迁移"
        confirm-tone="primary"
        @cancel="confirming = false"
        @confirm="submitMoveCourse"
      />

      <footer class="detail-meta">
        <span>创建于 {{ formatDate(point.created_at) }}</span>
        <span>更新于 {{ formatDate(point.updated_at) }}</span>
      </footer>
    </template>
  </div>
</template>

<style scoped>
.detail-panel {
  display: flex;
  overflow-wrap: anywhere;
  flex-direction: column;
  gap: 14px;
  padding: 16px 6px;
}

.detail-state {
  display: flex;
  flex-direction: column;
  gap: 10px;
  align-items: center;
  padding: 40px 12px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  text-align: center;
}

.detail-state--error {
  color: var(--color-danger);
}

.detail-empty {
  padding: 32px 10px;
}

.detail-head {
  display: flex;
  gap: 10px;
  align-items: flex-start;
  justify-content: space-between;
}

.detail-head__titles {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.detail-head__titles h3 {
  color: var(--color-text);
  font-size: 15px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.level-badge { color: var(--color-text-muted); font-size: 12px; }

.detail-head__actions {
  display: flex;
  flex: 0 0 auto;
  gap: 2px;
}

.tabs button, .item {
  flex: 1;
  padding: 7px 10px;
  color: var(--color-text-secondary);
  font-size: 13px;
  border: 0;
  background: transparent;
  border-radius: var(--radius-sm);
}
.item {
  display: flex;
  align-items: center;
  gap: 8px;
  overflow-wrap: anywhere;
  text-align: left;
}
.item :deep(svg) { flex-shrink: 0; }
.tabs { border-bottom: 1px solid var(--color-border); }
.item:hover { background: var(--color-surface-soft); }
.tabs button[aria-pressed=true] {
  color: var(--color-accent-strong);
  box-shadow: inset 0 -2px var(--color-accent);
  border-radius: 0;
  font-weight: 600;
}
summary { cursor: pointer; font-size: 13px; }
details > * { margin-bottom: 12px; }

.breadcrumb {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 4px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 12px;
}

.breadcrumb__link {
  padding: 0;
  color: var(--color-text-secondary);
  font-size: 12px;
  background: none;
  border: none;
}

.breadcrumb__link:hover {
  color: var(--color-accent);
  text-decoration: underline;
  text-underline-offset: 3px;
}

.breadcrumb__current {
  color: var(--color-text);
  font-weight: 500;
}

.breadcrumb__sep {
  color: var(--color-border-strong);
}

.detail-stats {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
}

.detail-stat {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding-block: 6px;
}

.detail-stat strong {
  font-size: 16px;
  font-weight: 600;
  line-height: 1.3;
}

.detail-stat span {
  color: var(--color-text-muted);
  font-size: 12px;
  white-space: nowrap;
}

.detail-section {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding-top: 12px;
  border-top: 1px solid var(--color-border);
}

.detail-section h4 {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: baseline;
  color: var(--color-text-secondary);
  font-size: 12px;
  font-weight: 600;
}

.detail-section__hint {
  color: var(--color-text-muted);
  font-size: 12px;
  font-weight: 400;
}

.detail-description {
  color: var(--color-text-secondary);
  font-size: 12.5px;
  line-height: 1.75;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.detail-description.is-empty {
  color: var(--color-text-muted);
}

.button-row {
  display: flex;
  gap: 8px;
}

.button-row__item {
  flex: 1;
  padding: 0 10px;
}

.detail-hint {
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.5;
}

.detail-course {
  color: var(--color-text-muted);
  font-size: 12px;
}

.detail-course strong {
  color: var(--color-text);
  font-weight: 600;
}

.move-row {
  display: flex;
  gap: 8px;
}

.move-row .select {
  flex: 1;
  min-width: 0;
}

.detail-meta {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding-top: 10px;
  color: var(--color-text-muted);
  font-size: 12px;
  border-top: 1px solid var(--color-border);
}
</style>
