<script setup lang="ts">
import { computed, ref, onBeforeUnmount, onMounted } from 'vue'
import { open } from '@tauri-apps/plugin-dialog'
import AppIcon from '@/components/common/AppIcon.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import MaterialPreview from './MaterialPreview.vue'
import {
  materials,
  bytes,
  kinds,
  legacyKinds,
  message,
  type Material,
  type OfficeConverterStatus,
} from '@/services/materials'
import { preview } from '@/utils/materialPreview'
import { recommendCourse } from '@/utils/materialStructure'
import { useCoursesStore } from '@/stores/courses'
const props = defineProps<{ courseId?: string; existing: Material[] }>()
const emit = defineEmits<{ close: []; refresh: []; read: [item: Material] }>()
const courses = useCoursesStore()
interface Row {
  path: string
  label: string
  item?: Material
  destination: string
  error: string
  issue: string
  keep: boolean
  originalOnly: boolean
  done: string
  loading: boolean
  suggestion?: ReturnType<typeof recommendCourse>
}
const rows = ref<Row[]>([])
const selected = ref<Row>()
const target = ref(props.courseId || '')
const course = ref(''),
  description = ref(''),
  search = ref('')
const busy = ref(false),
  notice = ref(''),
  pending = ref(0)
const made = ref(''),
  reviewSkip = ref(false),
  converter = ref<OfficeConverterStatus | null>(null)
const cancel = new AbortController()
let queue = Promise.resolve()
const options = computed(() =>
  courses.items.filter(
    (c) => c.id === target.value || c.name.toLowerCase().includes(search.value.toLowerCase()),
  ),
)
const destination = (r: Row) => r.done || r.destination || target.value
function conflict(r: Row) {
  if (!r.item || r.done) return
  const matches = (m: Material) =>
    m.digest === r.item!.digest || m.name.toLowerCase() === r.label.trim().toLowerCase()
  const old = props.existing.find((m) => m.course_id === destination(r) && matches(m))
  if (old) return { name: old.name, item: old }
  const prior = rows.value
    .slice(0, rows.value.indexOf(r))
    .find(
      (p) =>
        p.item &&
        destination(p) === destination(r) &&
        (p.item.digest === r.item!.digest ||
          p.label.trim().toLowerCase() === r.label.trim().toLowerCase()),
    )
  if (prior) return { name: prior.label, item: undefined }
}
const ready = computed(() =>
  rows.value.filter(
    (r) =>
      r.item &&
      !r.done &&
      !r.loading &&
      r.label.trim() &&
      (!r.issue || r.originalOnly) &&
      (!conflict(r) || r.keep),
  ),
)
const needsNew = computed(() => ready.value.some((r) => destination(r) === 'new'))
const duplicates = computed(
  () =>
    !made.value &&
    needsNew.value &&
    courses.items.find((c) => c.name.toLowerCase() === course.value.trim().toLowerCase()),
)
const total = computed(() => rows.value.reduce((sum, r) => sum + (r.item?.size || 0), 0))
function useSuggestion(row: Row) {
  const suggestion = row.suggestion
  if (!suggestion) return
  row.destination = suggestion.existing?.id || 'new'
  row.keep = false
  reviewSkip.value = false
  if (!suggestion.existing && !made.value) {
    course.value = suggestion.name
    description.value = suggestion.description
  }
}
function discard(row: Row) {
  if (row.item && !row.done) void materials.cancel(row.item.id).catch(() => {})
}
function remove(r: Row) {
  reviewSkip.value = false
  discard(r)
  rows.value = rows.value.filter((x) => x !== r)
  if (selected.value === r) selected.value = rows.value[0]
}
function retry(row: Row) {
  remove(row)
  add([row.path])
}
async function processRow(r: Row) {
  if (cancel.signal.aborted || !rows.value.includes(r)) return
  try {
    const sourceExt = r.path.split('.').pop()?.toLowerCase() || ''
    const item = await materials.prepare(r.path)
    if (cancel.signal.aborted || !rows.value.includes(r)) {
      await materials.cancel(item.id)
      return
    }
    if (total.value + item.size > 300 * 1024 * 1024) {
      await materials.cancel(item.id)
      throw Error('每批最多 300 MB')
    }
    r.item = item
    if (legacyKinds.includes(sourceExt) && r.label.toLowerCase().endsWith('.' + sourceExt)) {
      r.label = item.name
    }
    if (!course.value && !made.value)
      course.value = item.original.replace(/\.[^.]*$/, '').slice(0, 60)
    const ctrl = new AbortController()
    const stop = () => ctrl.abort()
    cancel.signal.addEventListener('abort', stop, { once: true })
    const timer = setTimeout(stop, 30000)
    try {
      const model = await preview(item, true, ctrl.signal)
      model.page?.(1)
    } catch (e) {
      r.issue = ctrl.signal.aborted ? '预览超时' : message(e)
    } finally {
      clearTimeout(timer)
      cancel.signal.removeEventListener('abort', stop)
      ctrl.abort()
    }
  } catch (e) {
    r.error = message(e)
  } finally {
    r.loading = false
  }
}
function add(paths: string[]) {
  if (busy.value) return
  notice.value = ''
  reviewSkip.value = false
  for (const path of paths) {
    if (rows.value.length >= 30) {
      notice.value = '每批最多 30 份，其余文件请分批导入'
      break
    }
    rows.value.push({
      path,
      label: path.split(/[\\/]/).pop() || path,
      destination: '',
      keep: false,
      error: '',
      issue: '',
      done: '',
      originalOnly: false,
      loading: true,
    })
    const row = rows.value[rows.value.length - 1]
    selected.value ??= row
    pending.value++
    queue = queue.then(() => processRow(row)).finally(() => pending.value--)
  }
}
defineExpose({ add })
async function pick() {
  try {
    const files = await open({
      multiple: true,
      title: '选择学习资料',
      filters: [{ name: '课程资料', extensions: [...kinds, ...legacyKinds] }],
    })
    if (files) add(files)
  } catch (e) {
    notice.value = message(e)
  }
}
async function submit() {
  if (busy.value || pending.value || !ready.value.length || duplicates.value) return
  const batch = [...ready.value]
  const skipped = rows.value.filter((r) => !r.done && !batch.includes(r))
  if (skipped.length && !reviewSkip.value) {
    notice.value =
      '本次将跳过 ' + skipped.map((r) => r.label).join('、') + '。再次确认仅导入就绪文件。'
    reviewSkip.value = true
    return
  }
  busy.value = true
  notice.value = ''
  let count = 0
  try {
    for (const row of batch) {
      try {
        const to = destination(row)
        const id = await materials.commit({
          id: row.item!.id,
          target: to === 'new' ? made.value || null : to,
          course: course.value,
          description: description.value,
          name: row.label.trim(),
          keep: row.keep,
          original_only: row.originalOnly,
        })
        if (to === 'new') made.value = id
        row.item!.name = row.label.trim()
        row.item!.course_id = id
        row.item!.course_name = courses.courseById(id)?.name || course.value.trim()
        row.done = id
        row.error = ''
        count++
      } catch (e) {
        row.error = message(e)
      }
    }
    await courses.fetchCourses(true)
    if (target.value === 'new' && made.value) target.value = made.value
    emit('refresh')
    notice.value =
      '已归档 ' +
      count +
      ' 份，跳过 ' +
      skipped.length +
      ' 份，失败 ' +
      (batch.length - count) +
      ' 份。'
  } finally {
    busy.value = false
    reviewSkip.value = false
  }
}
onMounted(async () => {
  void materials
    .converterStatus()
    .then((status) => (converter.value = status))
    .catch(() => {})
  await courses.fetchCourses(true)
  if (!target.value) target.value = courses.items[0]?.id || 'new'
})
onBeforeUnmount(() => {
  cancel.abort()
  rows.value.forEach(discard)
})
</script>
<template>
  <BaseModal
    :open="true"
    title="导入学习资料"
    :width="rows.length ? 1030 : 560"
    @close="!busy && emit('close')"
  >
    <fieldset :class="{ empty: !rows.length }" :disabled="busy" @input="reviewSkip = false">
      <button class="drop" @click="pick">
        <AppIcon name="upload" :size="rows.length ? 18 : 30" />
        <span>{{ rows.length ? '继续添加文件' : '选择文件或拖入此处' }}</span>
        <small>PDF / DOCX / PPTX / MD / TXT　·　单份 ≤ 100 MB</small>
      </button>
      <small v-if="converter?.available" class="converter">
        已检测到本地转换组件：{{ converter.name }} {{ converter.version }}。旧版 DOC / PPT 会自动转换为
        DOCX / PPTX 后导入。
      </small>
      <small v-else class="converter">
        旧版 DOC / PPT 需安装 LibreOffice，也可另存为 DOCX / PPTX 后导入。
      </small>
      <div class="grid" v-if="rows.length">
        <div class="files">
          <div
            v-for="(r, i) in rows"
            :key="r.item?.id || i"
            class="entry"
            :class="{ chosen: selected === r }"
          >
            <button class="title" @click="selected = r">
              {{ r.label }} <small v-if="r.item">{{ bytes(r.item.size) }}</small>
            </button>
            <button
              type="button"
              v-if="!r.done"
              class="remove"
              aria-label="移除"
              @click="remove(r)"
            >
              ×
            </button>
            <small v-if="r.error || r.issue" class="warn">{{ r.error || r.issue }}</small>
            <div v-if="r.done" class="line">
              <strong>已归档</strong>
              <RouterLink :to="'/courses/' + r.done" @click="emit('close')"
                >查看课程资料</RouterLink
              >
              <button @click="emit('read', r.item!)">打开资料</button>
            </div>
            <small v-else-if="r.loading">正在校验和预览…</small>
            <template v-else-if="r.item">
              <FilterSelect v-model="r.destination" aria-label="单份归属" @update:model-value="r.keep = false">
                <option value="">跟随默认课程</option>
                <option value="new">{{ made ? course : '本批新建课程' }}</option>
                <option v-for="c in courses.items" :key="c.id" :value="c.id">{{ c.name }}</option>
              </FilterSelect>
              <button v-if="r.suggestion && (r.suggestion.existing || !made)" type="button" class="ghost-button"
                @click="useSuggestion(r)">
                {{ r.suggestion.existing ? '推荐归入 ' + r.suggestion.existing.name : '建议新建 ' + r.suggestion.name + '（填入本批名称和简介）' }}
              </button>
              <label v-if="r.issue"
                ><input type="checkbox" v-model="r.originalOnly" /> 仅保存原件</label
              >
              <div v-if="conflict(r)" class="warn">
                与「{{ conflict(r)?.name }}」同名或内容相同
                <button v-if="conflict(r)?.item" @click="emit('read', conflict(r)!.item!)">
                  查看已有资料
                </button>
                <label><input type="checkbox" v-model="r.keep" /> 保留副本（默认跳过）</label>
              </div>
              <input
                v-if="selected === r"
                v-model="r.label"
                aria-label="归档名称"
                maxlength="255"
              />
            </template>
            <button v-else @click="retry(r)">重试</button>
          </div>
        </div>
        <MaterialPreview
          v-if="selected?.item && !selected.loading"
          :key="selected.item.id + selected.done"
          :item="selected.item"
          :temporary="!selected.done"
          @error="selected.issue = $event"
          @ready="selected.issue = ''"
          @sample="selected.suggestion = recommendCourse(selected.label, $event, courses.items)"
        />
        <div v-else class="placeholder">{{ selected?.error || '正在准备预览…' }}</div>
      </div>
      <div class="line">
        <strong>默认归属</strong>
        <input v-model="search" placeholder="搜索已有课程" aria-label="搜索已有课程" />
        <FilterSelect
          v-model="target"
          aria-label="选择归档方式"
          @update:model-value="rows.forEach((r) => (r.keep = false))"
        >
          <option v-if="!made" value="new">＋ 新建课程</option>
          <option v-for="c in options" :key="c.id" :value="c.id">{{ c.name }}</option>
        </FilterSelect>
      </div>
      <div class="line" v-if="!made && (target === 'new' || needsNew)">
        <input v-model="course" maxlength="60" placeholder="新课程名称" />
        <input v-model="description" maxlength="500" placeholder="课程简介（可选）" />
        <small v-if="duplicates" class="warn">已存在同名课程，请选择已有课程或改名</small>
      </div>
      <small>MD 文件会保留为资料。如需编辑，请在笔记库选择「导入 Markdown」。</small>
      <p v-if="notice || courses.errorMessage" role="status">
        {{ notice || courses.errorMessage }}
      </p>
    </fieldset>
    <template #footer>
      <small class="summary"
        >{{ rows.length }} 份 · {{ bytes(total) }}
        {{ pending ? ' · 正在处理 ' + pending + ' 份' : '' }}</small
      >
      <button class="ghost-button" :disabled="busy" @click="emit('close')">
        {{ rows.some((r) => r.done) ? '完成' : '取消' }}
      </button>
      <button
        class="primary-button"
        :disabled="
          busy ||
          !!pending ||
          !target ||
          !ready.length ||
          !!duplicates ||
          (needsNew && !course.trim())
        "
        @click="submit"
      >
        {{ busy ? '正在归档…' : '确认导入 ' + ready.length + ' 份资料' }}
      </button>
    </template>
  </BaseModal>
</template>
<style scoped>
fieldset {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 12px;
  padding: 0;
  border: 0;
  margin: 0;
  min-width: 0;
  font-size: 14px;
}
.drop {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-wrap: wrap;
  gap: 8px;
  border: 1px dashed var(--color-accent-border);
  background: var(--color-accent-soft);
  padding: 15px;
  border-radius: 10px;
  color: var(--color-accent);
  font-weight: 600;
}
.drop small {
  font-weight: 400;
  font-size: 12px;
}
.empty {
  gap: 16px;
}
.empty .drop {
  flex-direction: column;
  flex-wrap: nowrap;
  min-height: clamp(128px, 21vh, 180px);
  font-size: 16px;
}
.empty .line input,
.empty .line .filter-select {
  flex: 1 1 160px;
  max-width: 100%;
}
.summary {
  margin-right: auto;
  align-self: center;
}
.grid {
  display: grid;
  grid-template-columns: 34% minmax(0, 1fr);
  height: clamp(230px, 43vh, 520px);
  grid-template-rows: 100%;
  gap: 12px;
}
.files {
  overflow: auto;
}
.entry {
  display: grid;
  gap: 6px;
  position: relative;
  padding: 12px;
  border: 1px solid var(--color-border);
  border-radius: 9px;
  margin-bottom: 6px;
}
.chosen {
  background: var(--color-accent-soft);
  border-color: var(--color-accent);
}
.entry button {
  background: none;
  border: none;
  text-align: left;
  color: var(--color-accent);
  padding: 0;
}
.entry .title {
  font-weight: 600;
  overflow-wrap: anywhere;
  padding-right: 18px;
}
.remove {
  position: absolute;
  top: 10px;
  right: 10px;
  font-size: 18px;
}
.line {
  display: flex;
  gap: 10px;
  align-items: center;
  flex-wrap: wrap;
}
input:not([type='checkbox']) {
  padding: 6px 8px;
  background: var(--color-surface);
  color: inherit;
  border: 1px solid var(--color-border-strong);
  border-radius: 6px;
  min-width: 0;
  max-width: 100%;
}
.filter-select {
  max-width: 100%;
}
.line .filter-select {
  max-width: 42%;
}
small,
.placeholder {
  color: var(--color-text-muted);
}
.warn {
  font-size: 12px;
  color: var(--color-danger);
  overflow-wrap: anywhere;
}
.converter {
  font-size: 12px;
  color: var(--color-text-muted);
}
label {
  display: block;
}
</style>
