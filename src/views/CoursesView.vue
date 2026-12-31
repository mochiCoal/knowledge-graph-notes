<script setup lang="ts">
import { materialDeleteSummary } from '@/services/materials'

import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import RowMenu from '@/components/common/RowMenu.vue'
import PageHeader from '@/components/common/PageHeader.vue'
import CourseFormDialog from '@/components/courses/CourseFormDialog.vue'
import { exportCoursePackage, importCoursePackage } from '@/services/courseTransfer'
import { reviewApi } from '@/services/review'
import { useCoursesStore } from '@/stores/courses'
import type { Course } from '@/types'
import { formatDateTime } from '@/utils/format'
import { buildCourseDeleteConfirmDescription } from '@/utils/review'

const courses = useCoursesStore()
const menu = ref<InstanceType<typeof RowMenu> | null>(null)

function courseMenu(event: MouseEvent, course: Course) {
  menu.value?.open(event, [
    { label: '编辑课程', icon: 'pencil', run: () => openEdit(course) },
    { label: '导出课程包', icon: 'download', run: () => exportCourse(course), disabled: exportingId.value === course.id },
    { label: '删除课程', icon: 'trash', run: () => requestDelete(course), danger: true },
  ])
}

const formOpen = ref(useRoute().query.create === '1')
const editingCourse = ref<Course | null>(null)
const pendingDelete = ref<Course | null>(null)
const materialSummary = ref('')
const deleteReviewCardCount = ref(0)
let deletePrequeryToken = 0
const deleting = ref(false)
const actionError = ref<string | null>(null)
const actionNotice = ref<string | null>(null)
const exportingId = ref<string | null>(null)
const importing = ref(false)

const deleteMessage = computed(() => {
  const target = pendingDelete.value
  if (!target) return ''

  const base =
    `确定删除「${target.name}」吗？该课程下的 ` +
    `${target.knowledge_point_count} 个知识点、${target.note_count} 条笔记，` +
    '以及相关的标签关联和知识点关联会一并移入回收站，可在保留期限内恢复。'
  return buildCourseDeleteConfirmDescription(base + materialSummary.value, deleteReviewCardCount.value)
})

onMounted(() => {
  void courses.fetchCourses(true)
})

function openCreate(): void {
  editingCourse.value = null
  formOpen.value = true
}

function openEdit(course: Course): void {
  editingCourse.value = course
  formOpen.value = true
}

function closeForm(): void {
  formOpen.value = false
}

function onCourseSaved(): void {
  actionError.value = null
  formOpen.value = false
}

/** 关闭错误提示；若提示来自列表刷新失败，同时清理 store 中的错误 */
function clearError(): void {
  actionError.value = null
  courses.dismissError()
}

async function requestDelete(course: Course): Promise<void> {
  const token = ++deletePrequeryToken
  actionError.value = null
  materialSummary.value = ''
  void materialDeleteSummary(course.id).then(summary => {
    if(token === deletePrequeryToken) materialSummary.value = summary
  }).catch(() => {})
  deleteReviewCardCount.value = 0
  pendingDelete.value = course

  try {
    const result = await reviewApi.listReviewCards({ courseId: course.id, limit: 1 })
    if (token !== deletePrequeryToken || pendingDelete.value?.id !== course.id) return
    deleteReviewCardCount.value = result.total
  } catch {
    // 预查失败不阻塞删除，沿用原文案
  }
}

function cancelDelete(): void {
  if (deleting.value) return
  deletePrequeryToken += 1
  pendingDelete.value = null
  deleteReviewCardCount.value = 0
}

async function confirmDelete(): Promise<void> {
  const target = pendingDelete.value
  if (!target || deleting.value) return

  deleting.value = true
  actionError.value = null

  try {
    await courses.deleteCourse(target.id)
    deletePrequeryToken += 1
    actionNotice.value = `已将「${target.name}」移入回收站，可在保留期限内恢复`
    pendingDelete.value = null
    deleteReviewCardCount.value = 0
  } catch (error) {
    actionError.value = error instanceof Error ? error.message : String(error)
    deletePrequeryToken += 1
    pendingDelete.value = null
    deleteReviewCardCount.value = 0
  } finally {
    deleting.value = false
  }
}

/** 导出单门课程，包含知识点、笔记及图片、标签与课程内关联。 */
async function exportCourse(course: Course): Promise<void> {
  if (exportingId.value) return

  exportingId.value = course.id
  actionError.value = null
  actionNotice.value = null

  try {
    const result = await exportCoursePackage(course)
    if (!result) return

    actionNotice.value =
      `已导出「${result.course_name}」：${result.knowledge_point_count} 个知识点、` +
      `${result.note_count} 条笔记、${result.relation_count} 条关联，` +
      `文件保存到 ${result.path}。课程包不含 PDF 的 AI 目录，跨机保留请使用完整备份。`
  } catch (error) {
    actionError.value = error instanceof Error ? error.message : String(error)
  } finally {
    exportingId.value = null
  }
}

/** 选择课程包导入；同名课程由后端自动重命名 */
async function importCourse(): Promise<void> {
  if (importing.value) return

  importing.value = true
  actionError.value = null
  actionNotice.value = null

  try {
    const result = await importCoursePackage()
    if (!result) return

    actionNotice.value =
      (result.renamed
        ? `已导入课程「${result.course_name}」（已存在同名课程，名称已自动调整）。`
        : `已导入课程「${result.course_name}」。`) +
      `包含 ${result.knowledge_point_count} 个知识点、${result.note_count} 条笔记、` +
      `${result.relation_count} 条关联、${result.tag_count} 个标签。`

    await courses.fetchCourses(true)
  } catch (error) {
    actionError.value = error instanceof Error ? error.message : String(error)
  } finally {
    importing.value = false
  }
}
</script>

<template>
  <div class="page">
    <PageHeader title="课程">
      <template #actions>
        <RouterLink class="ghost-button" to="/materials?import=1">导入资料</RouterLink>
        <button type="button" class="ghost-button" :disabled="importing" @click="importCourse">
          <AppIcon name="upload" :size="15" />
          {{ importing ? '正在导入…' : '导入课程包' }}
        </button>
        <button v-if="courses.items.length || courses.errorMessage" type="button" class="primary-button" @click="openCreate">
          <AppIcon name="plus" :size="16" />
          新建课程
        </button>
      </template>
    </PageHeader>

    <div v-if="actionNotice" class="alert-bar alert-bar--success" role="status">
      <AppIcon name="check" :size="16" />
      <span>{{ actionNotice }}</span>
      <button type="button" class="alert-bar__dismiss" @click="actionNotice = null">关闭</button>
    </div>

    <div
      v-if="actionError || (courses.errorMessage && courses.items.length)"
      class="alert-bar"
      role="alert"
    >
      <AppIcon name="alert" :size="16" />
      <span>{{ actionError || courses.errorMessage }}</span>
      <button type="button" class="alert-bar__dismiss" @click="clearError">关闭</button>
    </div>

    <div v-if="courses.isLoading && !courses.items.length" class="list-state">
      <span class="spinner" />
      <span>正在加载课程…</span>
    </div>

    <div
      v-else-if="courses.errorMessage && !courses.items.length"
      class="empty-panel list-state--error"
    >
      <div class="empty-panel__icon">
        <AppIcon name="alert" :size="20" />
      </div>
      <h3>课程加载失败</h3>
      <p>{{ courses.errorMessage }}</p>
      <button type="button" class="primary-button" @click="courses.fetchCourses(true)">
        重新加载
      </button>
    </div>

    <div v-else-if="!courses.items.length" class="empty-panel course-empty">
      <div class="empty-panel__icon">
        <AppIcon name="courses" :size="22" />
      </div>
      <h3>还没有课程</h3>
      <p>可以新建一门课程，也可以导入已有的课程包。</p>
      <button type="button" class="primary-button" @click="openCreate">
        <AppIcon name="plus" :size="16" />
        新建课程
      </button>
    </div>

    <template v-else>
      <section class="course-list" aria-label="课程列表">
        <div class="course-row course-row--labels">
          <span>课程名称 · {{ courses.items.length }} 门</span>
          <span>知识点</span>
          <span>笔记</span>
          <span>最近更新</span>
        </div>
        <article v-for="course in courses.items" :key="course.id" class="course-row" @contextmenu.prevent="courseMenu($event, course)">
          <RouterLink :to="`/courses/${course.id}`" class="course-row__name" :title="course.description || course.name">
            <strong>{{ course.name }}</strong>
            <span v-if="course.description">{{ course.description }}</span>
          </RouterLink>
          <span>{{ course.knowledge_point_count }}<span class="mobile-label"> 个知识点</span></span>
          <span>{{ course.note_count }}<span class="mobile-label"> 篇笔记</span></span>
          <time>{{ formatDateTime(course.updated_at) }}</time>
          <button
            type="button"
            class="icon-button course-row__actions"
            title="更多操作"
            :aria-label="`${course.name} 的更多操作`"
            aria-haspopup="menu"
            aria-expanded="false"
            @click="courseMenu($event, course)"
          >
            <span v-if="exportingId === course.id" class="spinner" />
            <AppIcon v-else name="more" :size="18" />
          </button>
        </article>
      </section>
    </template>

    <RowMenu ref="menu" />
    <CourseFormDialog
      :open="formOpen"
      :course="editingCourse"
      @close="closeForm"
      @saved="onCourseSaved"
    />

    <ConfirmDialog
      :open="pendingDelete !== null"
      title="删除课程"
      :message="deleteMessage"
      confirm-text="删除课程"
      :busy="deleting"
      @cancel="cancelDelete"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.course-row {
  position: relative;
  display: grid;
  grid-template-columns: minmax(0, 1fr) 10% 10% 16% 32px;
  align-items: center;
  gap: 12px;
  padding: 14px 10px;
  min-height: 68px;
  border-bottom: 1px solid var(--color-border);
  color: var(--color-text-secondary);
  font-variant-numeric: tabular-nums;
}
.course-row--labels {
  min-height: 0;
  padding-block: 10px;
  background: var(--color-surface-soft);
  font-size: 13px;
}
.course-row__name { display: grid; gap: 4px; min-width: 0; }
.course-row__name::after { content: ""; position: absolute; inset: 0; }
.course-row__name strong { color: var(--color-text); font-weight: 600; font-size: 15px; overflow-wrap: anywhere; }
.course-row__name span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.course-row__name span, time { font-size: 13px; color: var(--color-text-muted); }
.course-row__name:hover strong { color: var(--color-accent-strong); }
article:hover, article:focus-within { background: var(--color-surface-soft); }
.course-row__actions { position: relative; }
.mobile-label { display: none; }
@container page (max-width: 710px) {
  .course-row {
    grid-template-columns: auto auto 1fr;
    gap: 6px 14px;
    font-size: 12px;
    padding-inline: 0;
  }
  .course-row__name { grid-column: 1 / -1; padding-right: 40px; }
  .mobile-label { display: inline; }
  .course-row--labels span:not(:first-child) { display: none; }
  .course-row--labels { background: transparent; }
  .course-row__actions { position: absolute; top: 8px; right: 0; opacity: 1; }
}
.list-state {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
  padding: 56px 0;
  color: var(--color-text-muted);
  font-size: 13px;
}

.list-state--error {
  padding: 48px 18px;
}

.course-empty {
  gap: 8px;
  padding: 56px 18px;
  background: var(--color-surface);
}

.course-empty .primary-button,
.list-state--error .primary-button {
  margin-top: 6px;
}

.alert-bar {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 10px 14px;
  color: var(--color-danger);
  font-size: 12.5px;
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger);
  border-radius: var(--radius-sm);
}

.alert-bar__dismiss {
  margin-left: auto;
  padding: 0;
  color: inherit;
  font-size: 12px;
  background: none;
  border: none;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.alert-bar--success {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

</style>
