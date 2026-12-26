<script setup lang="ts">
import { computed, ref, shallowRef, onMounted, onBeforeUnmount, nextTick, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { materials, bytes, kinds, message, type Material, type MaterialMoveImpact } from '@/services/materials'
import { useCoursesStore } from '@/stores/courses'
import AppIcon from '@/components/common/AppIcon.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import MaterialPreview from './MaterialPreview.vue'
import MaterialImport from './MaterialImport.vue'
import MaterialStudyDialog from './MaterialStudyDialog.vue'
import MaterialLinksDialog from './MaterialLinksDialog.vue'
import MaterialMoreMenu from './MaterialMoreMenu.vue'
import { materialActions } from './materialMenu'
import { formatDate } from '@/utils/format'
import { materialRangeLabel, rebuildMaterialIndex } from '@/utils/materialReading'
const props = defineProps<{ courseId?: string; deleted?: boolean; autoImport?: boolean }>()
const emit = defineEmits<{ count: [n: number]; structured: [] }>()
const study = ref<{ initialId?: string; courseId?: string }>()
const courses = useCoursesStore()
const route = useRoute()
const router = useRouter()
const items = ref<Material[]>([])
const filter = ref(''),
  kind = ref(''),
  search = ref(''),
  oldest = ref(false)
const importer = ref<InstanceType<typeof MaterialImport>>()
const importing = ref(false),
  loading = ref(false),
  busy = ref(false),
  error = ref(''),
  opError = ref('')
const reading = ref<Material>(),
  target = ref<Material>(),
  action = ref(''),
  value = ref(''),
  version = ref(0),
  focusLocator = ref(''),
  highlight = ref(''),
  pendingOpen = ref<string | null>(''),
  notice = ref('')
const linksFor = ref<Material>()
const clearing = ref<Material>()
const impact = ref<MaterialMoveImpact | null>(null)
const impactLoading = ref(false)
const impactError = ref('')
let impactToken = 0
let loadedOnce = false,
  actionAbort: AbortController | undefined
const choices: Record<string, string> = {
  rename: '重命名',
  move: '移动到其他课程',
  trash: '移入回收站',
  restore: '恢复资料',
  purge: '彻底删除',
}
const needsImpact = computed(
  () =>
    !!target.value &&
    (action.value === 'move' || action.value === 'restore') &&
    !!value.value.trim(),
)
const impactLinks = computed(() => impact.value?.links || [])
const scope = computed(() =>
  items.value.filter((m) => !props.courseId || props.courseId === m.course_id),
)
const shown = computed(() => {
  const result = scope.value.filter(
    (m) =>
      (!filter.value || filter.value === m.course_id) &&
      (!kind.value || m.kind === kind.value) &&
      m.name.toLowerCase().includes(search.value.trim().toLowerCase()),
  )
  return oldest.value ? result.reverse() : result
})
let request = 0
async function refresh() {
  const token = ++request
  error.value = ''
  loading.value = true
  try {
    const rows = await materials.list(!!props.deleted)
    if (token === request) {
      items.value = rows
      emit('count', scope.value.length)
    }
  } catch (e) {
    if (token === request) error.value = message(e)
  } finally {
    if (token === request) {
      loading.value = false
      loadedOnce = true
      openPending()
    }
  }
}
function openPending() {
  const id = pendingOpen.value
  if (!id) return
  const found = items.value.find((item) => item.id === id)
  if (!found) {
    if (loadedOnce && !loading.value) {
      pendingOpen.value = null
      error.value = '未找到对应资料，可能已被移入回收站或删除'
    }
    return
  }
  pendingOpen.value = null
  opError.value = ''
  reading.value = found
  version.value++
}
function clearReadingQuery() {
  const query = { ...route.query }
  if (!('material' in query || 'locator' in query || 'highlight' in query)) return
  delete query.material
  delete query.locator
  delete query.highlight
  void router.replace({ path: route.path, query })
}
function syncQuery() {
  if (props.deleted) return
  const query = route.query
  const id = typeof query.material === 'string' ? query.material : ''
  if (!id) return
  focusLocator.value = typeof query.locator === 'string' ? query.locator : ''
  highlight.value = typeof query.highlight === 'string' ? query.highlight : ''
  if (reading.value?.id === id) return
  pendingOpen.value = id
  openPending()
}
async function start(paths?: string[]) {
  if (clearing.value || study.value || reading.value || target.value || props.deleted) return
  importing.value = true
  await nextTick()
  if (paths) importer.value?.add(paths)
}
function read(item: Material) {
  opError.value = ''
  focusLocator.value = ''
  highlight.value = ''
  reading.value = item
  version.value++
  clearReadingQuery()
}
function closeReading() {
  if (reading.value && linksFor.value?.id === reading.value.id) linksFor.value = undefined
  reading.value = undefined
  opError.value = ''
  focusLocator.value = ''
  highlight.value = ''
  pendingOpen.value = null
  clearReadingQuery()
}
async function act(item: Material, op: string) {
  if (!op || busy.value) return
  opError.value = ''
  if (op === 'study') {
    study.value = { initialId: item.id }
    return
  }
  if (op === 'links') {
    linksFor.value = item
    return
  }
  if (choices[op]) {
    target.value = item
    action.value = op
    value.value =
      op === 'rename'
        ? item.name
        : op === 'restore' && courses.courseById(item.course_id || '')
          ? item.course_id!
          : ''
    return
  }
  busy.value = true
  notice.value = ''
  try {
    if (op === 'export') await materials.export(item)
    if (op === 'open') await materials.manage(item.id, 'open')
    if (op === 'repair') {
      await materials.repair(item)
      version.value++
      await refresh()
    }
    if (op === 'rebuild') {
      actionAbort = new AbortController()
      const timer = window.setTimeout(() => actionAbort?.abort(), 120000)
      try {
        const count = await rebuildMaterialIndex(item, actionAbort.signal)
        notice.value = `已重建「${item.name}」的全文索引（${count} 段）`
      } finally {
        window.clearTimeout(timer)
        actionAbort = undefined
      }
    }
    if (op === 'clear') {
      await materials.clearSections(item.id)
      notice.value = `已清除「${item.name}」的全文索引`
    }
  } catch (e) {
    if (reading.value) opError.value = message(e)
    else error.value = message(e)
  } finally {
    busy.value = false
  }
}
const actionMenu = shallowRef<{
  item: Material
  anchor: HTMLButtonElement
  startAtEnd: boolean
}>()
watch([shown, busy], () => { actionMenu.value = undefined })

function toggleMenu(item: Material, event: MouseEvent | KeyboardEvent) {
  const anchor = event.currentTarget as HTMLButtonElement
  if (busy.value || actionMenu.value?.anchor === anchor) {
    actionMenu.value = undefined
    return
  }
  actionMenu.value = { item, anchor, startAtEnd: 'key' in event && event.key === 'ArrowUp' }
}
function runMenuAction(item: Material, op: string) {
  actionMenu.value = undefined
  if (busy.value) return
  if (op === 'clear' && item.kind === 'pdf') clearing.value = item
  else void act(item, op)
}
function courseMenu(item: Material, event: Event) {
  const select = event.target as HTMLSelectElement
  runMenuAction(item, select.value)
  select.value = ''
}
async function apply() {
  if (!target.value || busy.value) return
  if (needsImpact.value && (impactLoading.value || impactError.value || !impact.value)) {
    if (impactError.value) opError.value = impactError.value
    return
  }
  busy.value = true
  try {
    const targetId = target.value.id
    await materials.manage(targetId, action.value, value.value)
    target.value = undefined
    impact.value = null
    if (reading.value?.id === targetId) closeReading()
    await refresh()
  } catch (e) {
    opError.value = message(e)
  } finally {
    busy.value = false
  }
}
watch([() => target.value?.id, action, value, needsImpact], () => {
  const token = ++impactToken
  impact.value = null
  impactError.value = ''
  if (!needsImpact.value || !target.value) {
    impactLoading.value = false
    return
  }
  impactLoading.value = true
  const materialId = target.value.id
  const courseId = value.value.trim()
  void materials
    .moveImpact(materialId, courseId)
    .then((result) => {
      if (token !== impactToken) return
      impact.value = result
    })
    .catch((e) => {
      if (token === impactToken) impactError.value = message(e)
    })
    .finally(() => {
      if (token === impactToken) impactLoading.value = false
    })
})
let disposed = false,
  off: (() => void) | undefined
onMounted(() => {
  syncQuery()
  void courses.fetchCourses()
  void refresh()
  if (props.deleted) return
  if (props.autoImport) void start()
  try {
    void getCurrentWebview()
      .onDragDropEvent((e) => {
        if (e.payload.type === 'drop') void start(e.payload.paths)
      })
      .then((stop) => {
        if (disposed) stop()
        else off = stop
      })
      .catch(() => {})
  } catch {
    /* 浏览器开发模式下仍提供选择文件按钮 */
  }
})
watch(() => props.courseId, refresh)
watch(() => [route.query.material, route.query.locator, route.query.highlight], syncQuery)
onBeforeUnmount(() => {
  disposed = true
  actionAbort?.abort()
  off?.()
})
defineExpose({ refresh, start })
</script>
<template>
  <section class="shelf" :class="{ compact: courseId || deleted }">
    <header>
      <div>
        <h2>
          {{ deleted ? '已删除资料' : courseId ? '课程资料' : '资料库' }}
          <small>{{ scope.length }} 份 · {{ bytes(scope.reduce((n, m) => n + m.size, 0)) }}</small>
        </h2>
        <small v-if="!courseId && !deleted">把教材、课件或讲义拖到这里，预览后再选择课程。</small>
      </div>
      <div v-if="!deleted" class="filters">
        <button v-if="scope.length" class="ghost-button" @click="study = { courseId: courseId || filter }">资料问答</button>
        <button class="primary-button" @click="start()">＋ 导入资料</button>
      </div>
    </header>
    <div v-if="scope.length" class="filters">
      <input v-model="search" placeholder="搜索资料名称" aria-label="搜索资料名称" />
      <template v-if="!courseId && !deleted">
        <FilterSelect
          v-model="filter"
          class="filter-select--course"
          aria-label="筛选课程"
          :title="courses.items.find(c => c.id === filter)?.name"
        >
          <option value="">全部课程</option>
          <option v-for="c in courses.items" :key="c.id" :value="c.id">{{ c.name }}</option>
        </FilterSelect>
        <FilterSelect v-model="kind" aria-label="筛选格式">
          <option value="">全部格式</option>
          <option v-for="k in kinds" :key="k" :value="k">{{ k.toUpperCase() }}</option>
        </FilterSelect>
      </template>
      <select v-else v-model="kind" aria-label="筛选格式">
        <option value="">全部格式</option>
        <option v-for="k in kinds" :key="k" :value="k">{{ k.toUpperCase() }}</option>
      </select>
      <button class="ghost-button" @click="oldest = !oldest">
        {{ oldest ? '最早导入 ↑' : '最近导入 ↓' }}
      </button>
    </div>
    <div v-if="error" class="alert-bar alert-bar--error">
      {{ error }} <button @click="refresh">刷新</button>
    </div>
    <div v-if="notice" class="notice" role="status">{{ notice }}</div>
    <div class="list" v-if="shown.length">
      <div class="record" v-for="m in shown" :key="m.id">
        <span class="badge" :class="m.kind">{{ m.kind.toUpperCase() }}</span>
        <div class="name">
          <strong v-if="deleted">{{ m.name }}</strong>
          <button v-else @click="read(m)">{{ m.name }}</button>
          <small
            >{{ m.course_name }} · {{ bytes(m.size)
            }}{{
              m.missing ? ' · 原件缺失，请重新关联' : m.original_only ? ' · 仅原件' : ''
            }}</small
          >
        </div>
        <small>{{ deleted ? '到期 ' + formatDate(m.expire_at!) : formatDate(m.created_at) }}</small>
        <template v-if="deleted">
          <button class="ghost-button" @click="act(m, 'restore')">恢复</button>
          <button class="danger-button" @click="act(m, 'purge')">彻底删除</button>
        </template>
        <template v-else-if="courseId">
          <button class="ghost-button" @click="read(m)">查看</button>
          <select aria-label="更多操作" :disabled="busy" @change="courseMenu(m, $event)">
            <option value="">更多</option>
            <option v-for="op in materialActions" :key="op.value" :value="op.value">{{ op.label }}</option>
          </select>
        </template>
        <div v-else class="row-actions">
          <button class="ghost-button" @click="read(m)">查看</button>
          <button
            :id="'material-more-' + m.id"
            class="ghost-button more-trigger"
            type="button"
            :disabled="busy"
            :aria-label="m.name + ' 的更多操作'"
            aria-haspopup="menu"
            :aria-expanded="actionMenu?.item.id === m.id"
            @click="toggleMenu(m, $event)"
            @keydown.down.prevent="toggleMenu(m, $event)"
            @keydown.up.prevent="toggleMenu(m, $event)"
          >
            更多
            <AppIcon name="chevron-right" :size="15" />
          </button>
        </div>
      </div>
    </div>
    <p v-else-if="!error">
      {{
        loading
          ? '正在加载…'
          : scope.length
            ? '未找到匹配资料'
            : deleted
              ? '暂无已删除资料'
              : '暂无资料。可导入 PDF、Word、PowerPoint、Markdown 和纯文本文件。'
      }}
    </p>
    <MaterialMoreMenu
      v-if="actionMenu"
      :key="actionMenu.item.id"
      :anchor="actionMenu.anchor"
      :start-at-end="actionMenu.startAtEnd"
      @close="actionMenu = undefined"
      @select="runMenuAction(actionMenu.item, $event)"
    />
    <MaterialStudyDialog v-if="study" :items="scope" v-bind="study" @close="study = undefined"
      @read="(item, locator) => { read(item); focusLocator = locator }" />
    <MaterialImport
      v-if="importing"
      ref="importer"
      :course-id="courseId"
      :existing="items"
      @close="importing = false"
      @refresh="refresh"
      @read="read"
    />
    <BaseModal
      :open="!!reading"
      :title="reading?.name || '阅读资料'"
      :width="reading?.kind === 'pdf' ? 1600 : 1280"
      :reader="reading?.kind === 'pdf'"
      @close="closeReading"
    >
      <template v-if="reading?.kind === 'pdf'" #header-actions>
        <small class="pdf-meta">{{ reading.course_name }} · PDF · {{ bytes(reading.size) }}</small>
        <button class="file-action" @click="act(reading, 'repair')">重新关联</button>
        <button class="file-action" @click="act(reading, 'export')">导出原件</button>
        <button class="file-action" title="外部修改不会写回原件" @click="act(reading, 'open')">外部打开副本</button>
      </template>
      <small v-if="reading && reading.kind !== 'pdf'"
        >{{ reading.course_name }} · {{ reading.kind.toUpperCase() }} ·
        {{ bytes(reading.size) }}</small
      >
      <p v-if="reading?.kind === 'pdf' && opError" class="alert-bar alert-bar--error" role="alert">{{ opError }}</p>
      <div class="reading" v-if="reading" :class="{ 'reading-pdf': reading.kind === 'pdf' }">
        <MaterialPreview
          :key="reading.id + '|' + focusLocator + '|' + version"
          :item="reading"
          :focus-locator="focusLocator"
          :highlight="highlight"
          @manage-links="linksFor = reading"
          @structured="emit('structured')"
        />
      </div>
      <template #footer v-if="reading && reading.kind !== 'pdf'">
        <small v-if="opError">{{ opError }}</small>
        <button class="ghost-button" @click="act(reading, 'links')">关联与标签</button>
        <button class="ghost-button" @click="act(reading, 'repair')">重新关联</button>
        <button class="ghost-button" @click="act(reading, 'export')">导出原件</button>
        <button class="ghost-button" title="外部修改不会写回原件" @click="act(reading, 'open')">
          外部打开副本
        </button>
        <button class="primary-button" @click="closeReading">返回</button>
      </template>
    </BaseModal>
    <BaseModal
      :open="!!target"
      :title="choices[action] || '资料操作'"
      @close="!busy && (target = undefined)"
    >
      <div class="edit" v-if="target">
        <strong>{{ target.name }}</strong>
        <input v-if="action === 'rename'" v-model="value" maxlength="255" aria-label="新名称" />
        <select
          v-else-if="action === 'move' || action === 'restore'"
          v-model="value"
          aria-label="目标课程"
        >
          <option value="">请选择目标课程</option>
          <option
            v-for="c in courses.items"
            :key="c.id"
            :value="c.id"
            :disabled="action === 'move' && c.id === target.course_id"
          >
            {{ c.name }}
          </option>
        </select>
        <p v-else>{{ action === 'purge' ? '删除后无法恢复。' : '可以在保留期内从回收站恢复。' }}</p>
        <div v-if="needsImpact" class="impact" aria-label="跨课程关联影响">
          <p v-if="impactLoading" role="status">正在检查跨课程资料关联…</p>
          <p v-else-if="impactError" role="alert">{{ impactError }}</p>
          <template v-else-if="impact">
            <p v-if="impactLinks.length">
              {{ action === 'restore' ? '恢复到该课程后将解除以下跨课程关联：' : '移动后将解除以下跨课程关联：' }}
            </p>
            <p v-else class="hint">不会解除任何跨课程资料关联。</p>
            <ul v-if="impactLinks.length">
              <li v-for="link in impactLinks" :key="link.knowledge_point_id">
                {{ link.knowledge_point_title }}
                <small>{{ materialRangeLabel(target.kind, link.locator, link.end_locator) || '全文' }}</small>
              </li>
            </ul>
          </template>
        </div>
        <p v-if="opError" role="alert">{{ opError }}</p>
      </div>
      <template #footer>
        <button class="ghost-button" @click="target = undefined" :disabled="busy">取消</button>
        <button
          :class="action === 'purge' ? 'danger-button' : 'primary-button'"
          @click="apply"
          :disabled="
            busy ||
            (!value.trim() && !['trash', 'purge'].includes(action)) ||
            (needsImpact && (impactLoading || !!impactError || !impact))
          "
        >
          确认{{ choices[action] }}
        </button>
      </template>
    </BaseModal>
    <ConfirmDialog v-if="clearing" :open="true" title="清除全文索引"
      :message="'清除「' + clearing.name + '」的索引也会删除已识别的 OCR 文字。原件保留，之后需要重新识别。'"
      confirm-text="清除" @cancel="clearing = undefined"
      @confirm="act(clearing, 'clear'); clearing = undefined" />
    <MaterialLinksDialog
      v-if="linksFor"
      :open="!!linksFor"
      :material="linksFor"
      @close="linksFor = undefined"
    />
  </section>
</template>
<style scoped>
.shelf {
  display: grid;
  gap: 18px;
  min-width: 0;
  align-content: start;
}
.compact {
  padding: 18px;
  border-radius: 12px;
  border: 1px solid var(--color-border);
  gap: 12px;
  background: var(--color-surface);
}
header,
.filters,
.record {
  display: flex;
  gap: 12px;
  align-items: center;
  flex-wrap: wrap;
}
header {
  justify-content: space-between;
}
h2 {
  font-size: var(--font-page);
  margin: 0;
}
.compact h2 {
  font-size: 16px;
}
small,
p {
  font-size: 13px;
  font-weight: 400;
  color: var(--color-text-muted);
}
.filters input {
  flex: 1;
  min-width: 130px;
}
select:where(:not(.filter-select)),
input {
  padding: 8px 10px;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  background: var(--color-surface);
  color: inherit;
  max-width: 100%;
}
.filters select {
  max-width: 30%;
}
.filters:has(.filter-select) > :is(input, .ghost-button) {
  height: 32px;
  padding-block: 0;
  border-radius: var(--radius-md);
  font-size: 13px;
}
.filters .filter-select {
  width: 7em;
  max-width: min(100%, max(7em, 30%));
}
.filters .filter-select--course {
  width: 10em;
}
.list {
  border: 1px solid var(--color-border);
  border-radius: 10px;
  overflow: auto;
}
.compact .list {
  max-height: 310px;
}
.record {
  padding: 14px;
  background: var(--color-surface);
}
.record + .record {
  border-top: 1px solid var(--color-border);
}
.record:hover {
  background: var(--color-surface-soft);
}
.record select {
  width: 72px;
}
.row-actions {
  display: flex;
  gap: 8px;
  margin-left: auto;
}
.more-trigger {
  padding-inline: 12px 9px;
  gap: 5px;
}
.more-trigger .app-icon {
  transform: rotate(90deg);
  transition: transform var(--transition-fast);
}
.more-trigger[aria-expanded='true'] .app-icon {
  transform: rotate(-90deg);
}
.more-trigger:is(:hover:not(:disabled), :focus-visible, [aria-expanded='true']) {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}
.name {
  flex: 1;
  min-width: 120px;
  display: grid;
  gap: 4px;
  overflow-wrap: anywhere;
}
.name button {
  border: none;
  padding: 0;
  color: var(--color-text);
  font-weight: 600;
  text-align: left;
  background: none;
  overflow-wrap: anywhere;
}
.name button:hover {
  color: var(--color-accent);
  text-decoration: underline;
}
.badge {
  display: grid;
  place-items: center;
  width: 48px;
  height: 44px;
  font: 700 12px var(--font-mono);
  background: var(--color-accent-soft);
  color: var(--color-accent);
  border-radius: 8px;
}
.pdf {
  color: #b6473d;
  background: #fbeae7;
}
.pptx {
  color: #ae571d;
  background: #fff0de;
}
.docx {
  color: #355da4;
  background: #e9f1ff;
}
.reading {
  height: calc(100dvh - 238px);
  min-height: 250px;
}
.reading-pdf {
  height: auto;
  flex: 1;
  min-height: 0;
}
.reading-pdf :deep(.preview) {
  border: 0;
  border-radius: 0;
}
.pdf-meta {
  max-width: 26%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  margin-right: 10px;
}
.file-action {
  border: 0;
  background: transparent;
  color: var(--color-text-secondary);
  font-size: 13px;
  padding: 4px;
}
.file-action:hover { color: var(--color-accent); }
.notice {
  padding: 8px 12px;
  border-radius: 8px;
  font-size: 12.5px;
  color: var(--color-accent);
  background: var(--color-accent-soft);
}
.edit {
  display: grid;
  gap: 14px;
  overflow-wrap: anywhere;
}
.impact {
  display: grid;
  gap: 6px;
  padding: 10px;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  background: var(--color-surface-soft);
  font-size: 13px;
}
.impact p,
.impact ul {
  margin: 0;
}
.impact ul {
  padding-left: 18px;
  display: grid;
  gap: 4px;
}
.impact small {
  color: var(--color-text-muted);
}
.impact .hint {
  color: var(--color-text-muted);
}
</style>
