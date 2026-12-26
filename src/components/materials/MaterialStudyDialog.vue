<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { message, materials, type Material } from '@/services/materials'
import { materialStudy, type Paragraph, type StudyPreview, type StudyQuery, type StudySource } from '@/services/materialStudy'
import { locatorLabel, rebuildMaterialIndex } from '@/utils/materialReading'

const props = defineProps<{ items: Material[]; initialId?: string; courseId?: string }>()
const emit = defineEmits<{ close: []; read: [item: Material, locator: string] }>()
const course = ref(props.courseId || '')
const courses = computed(() => new Map(props.items.map(m => [m.course_id!, m.course_name])))
const selected = ref(props.initialId ? [props.initialId] : [])
const tasks = [
  { value: 'qa', label: '问答' },
  { value: 'summary', label: '总结' },
  { value: 'quiz', label: '出题' },
] as const
const mode = ref<StudyQuery['mode']>('qa')
const question = ref('')
const preview = ref<StudyPreview>()
const answer = ref<Paragraph[]>([])
const authorized = ref(false)
const issue = ref('')
const status = ref('')
const job = ref('')
const files = computed(() => props.items.filter(m =>
  course.value ? m.course_id === course.value : selected.value.includes(m.id)))
const canInspect = computed(() => files.value.length > 0 && (mode.value !== 'qa' || !!question.value.trim()))
const input = computed<StudyQuery>(() => ({
  mode: mode.value,
  question: question.value.trim(),
  scope: course.value ? { course: course.value } :
    { files: files.value.map(m => ({ id: m.id, course_id: m.course_id! })) },
}))
let serial = 0
let indexing: AbortController | undefined
function stop() {
  serial++
  indexing?.abort()
  if (job.value) void materialStudy.cancel(job.value).catch(() => {})
  job.value = ''
  status.value = ''
  authorized.value = false
}
function reset() {
  stop()
  preview.value = undefined
  answer.value = []
  issue.value = ''
}
watch(input, reset, { flush: 'sync' })
onBeforeUnmount(stop)

function onScopeEscape(event: KeyboardEvent) {
  // 选项面板打开时，保留原生 Esc 收起行为，避免同时关闭问答弹窗。
  if (event.target instanceof HTMLOptionElement) event.stopPropagation()
}

async function inspect(build = false) {
  if (status.value || !files.value.length) return
  reset()
  const token = serial
  const errors: string[] = []
  try {
    status.value = '正在检索所选资料…'
    if (build) {
      for (const file of files.value) {
        if (token !== serial) return
        const ctrl = indexing = new AbortController()
        const timer = window.setTimeout(() => ctrl.abort(), 120000)
        try {
          status.value = '正在检查索引 · ' + file.name
          const state = await materials.readingState(file.id)
          if (token !== serial) return
          if (!state.indexed) await rebuildMaterialIndex(file, ctrl.signal)
        } catch (e) {
          errors.push(file.name + ' · ' + message(e))
        } finally {
          window.clearTimeout(timer)
          ctrl.abort()
        }
      }
    }
    if (token !== serial) return
    const result = await materialStudy.preview(input.value)
    if (token === serial) {
      preview.value = result
      issue.value = errors.join('，')
    }
  } catch (e) {
    if (token === serial) issue.value = message(e)
  } finally {
    if (token === serial) status.value = ''
  }
}

async function generate() {
  if (!authorized.value || !preview.value?.token || status.value) return
  const token = ++serial
  issue.value = ''
  answer.value = []
  status.value = '正在生成…'
  try {
    job.value = crypto.randomUUID()
    const result = await materialStudy.generate(input.value, preview.value.token, authorized.value, job.value)
    if (token === serial) answer.value = result
  } catch (e) {
    if (token === serial) issue.value = message(e)
  } finally {
    if (token === serial) {
      job.value = ''
      status.value = ''
      authorized.value = false
    }
  }
}

async function open(source: StudySource) {
  const token = serial
  try {
    const item = (await materials.list()).find(m => m.id === source.id && m.course_id === source.course_id)
    if (token !== serial) return
    if (!item) throw Error('来源已移动或删除，请重新检索')
    emit('read', item, source.locator)
  } catch (e) {
    if (token === serial) issue.value = message(e)
  }
}
</script>

<template>
  <BaseModal :open="true" title="资料问答" :width="800" @close="emit('close')">
    <div class="study">
      <fieldset :disabled="!!status">
        <div class="line">
          <FilterSelect v-model="course" class="filter-select--course" aria-label="检索范围"
            :title="courses.get(course) ?? undefined" @keydown.esc="onScopeEscape">
            <option value="">勾选单份或多份资料</option>
            <option v-for="[id, name] in courses" :key="id" :value="id">整门课程 · {{ name }}</option>
          </FilterSelect>
          <small aria-live="polite">已选 {{ files.length }} 份</small>
          <div class="tasks" role="group" aria-label="学习任务">
            <button v-for="task in tasks" :key="task.value" type="button"
              :aria-pressed="mode === task.value" @click="mode = task.value">{{ task.label }}</button>
          </div>
        </div>
        <div class="files">
          <label v-for="item in (course ? files : items)" :key="item.id">
            <input v-if="!course" type="checkbox" :value="item.id" v-model="selected" />
            <span>{{ item.name }}</span>
            <small v-if="!course && item.course_name" :title="item.course_name">{{ item.course_name }}</small>
          </label>
        </div>
        <textarea v-model="question" rows="3" maxlength="600" aria-label="问题或要求"
          :placeholder="mode === 'qa' ? '输入问题，尽量包含资料中的关键词' : '可选，填写重点或要求'" />
        <small>仅检索所选范围的已索引文字，最多取 10 段，每段 360 字。<template v-if="mode !== 'qa'">按位置抽样。</template>扫描页请先做 OCR。</small>
        <div class="line actions">
          <button class="ghost-button" :disabled="!canInspect" @click="inspect(true)">补建缺失索引并检索</button>
          <button class="primary-button" :disabled="!canInspect" @click="inspect()">本地检索并预览</button>
        </div>
      </fieldset>
      <div v-if="status" class="line" role="status">{{ status }}
        <button class="ghost-button" @click="stop">取消</button>
      </div>
      <p v-if="issue" class="alert-bar alert-bar--error" role="alert">{{ issue }}</p>
      <template v-if="preview">
        <p v-if="!preview.sources.length">所选范围内没有匹配文字。可尝试补建索引或调整关键词，本次不会发送请求。</p>
        <template v-else>
          <div v-if="answer.length" class="result">
            <strong>生成结果 · 点击编号回到原文</strong>
            <p v-for="(part, i) in answer" :key="i">{{ part.text }}
              <button class="cite" v-for="(n, j) in part.sources" :key="j"
                @click="open(preview.sources[n-1])">[{{ n }}]</button>
            </p>
          </div>
          <strong>本次来源 · {{ preview.sources.length }} 段</strong>
          <div class="sources">
            <div v-for="(s, i) in preview.sources" :key="i">
              <button class="cite" @click="open(s)">[{{ i+1 }}] {{ s.name }} · {{ locatorLabel(s.kind, s.locator) }} {{ s.ocr ? '· OCR 识别' : '' }}</button>
              <p>{{ s.excerpt }}</p>
            </div>
          </div>
          <p v-if="preview.problem" role="status">{{ preview.problem }}</p>
          <template v-else-if="preview.token">
            <small>将向 {{ preview.destination }} 发送本次任务、问题或要求，以及上列文件名、位置、OCR 标记和片段。不会发送原件、笔记和对话历史。</small>
            <label class="consent"><input type="checkbox" v-model="authorized" :disabled="!!status" /> 我已核对来源，同意本次发送</label>
          </template>
        </template>
      </template>
    </div>
    <template v-if="preview?.token" #footer>
      <button class="ghost-button" @click="emit('close')">关闭</button>
      <button class="primary-button" :disabled="!authorized || !!status" @click="generate">发送并生成</button>
    </template>
  </BaseModal>
</template>

<style scoped>
.study, fieldset { display: grid; gap: 12px; min-width: 0; }
.study { overflow-wrap: anywhere; }
fieldset { border: 0; padding: 0; margin: 0; }
.line { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; }
.filter-select--course { width: min(224px, 100%); }
.tasks {
  display: inline-flex;
  margin-left: auto;
  padding: 2px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  background: var(--color-surface-soft);
}
.tasks button {
  padding: 0 14px;
  height: 26px;
  font-size: 13px;
  color: var(--color-text-secondary);
  background: transparent;
  border: 0;
  border-radius: var(--radius-md);
}
.tasks button:hover { color: var(--color-accent-strong); }
.tasks button[aria-pressed="true"] {
  color: var(--color-accent-strong);
  background: var(--color-surface);
  font-weight: 600;
  box-shadow: var(--shadow-sm);
}
.actions { justify-content: flex-end; margin-top: 4px; }
.files, .sources {
  max-height: 22vh;
  overflow: auto;
  overscroll-behavior: contain;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}
.files label, .consent {
  display: flex;
  gap: 10px;
  align-items: center;
  font-size: 13px;
}
.files label { padding: 10px 12px; }
.files label + label { border-top: 1px solid var(--color-border); }
.files label:has(input), .consent, input { cursor: pointer; }
.files label:has(input):hover { background: var(--color-surface-soft); }
.files label:has(input:checked) { background: var(--color-accent-soft); }
.files small {
  max-width: 38%;
  margin-left: auto;
  white-space: nowrap;
  text-overflow: ellipsis;
  overflow: hidden;
}
input[type="checkbox"] {
  margin: 0;
  flex: none;
  width: 15px;
  height: 15px;
}
textarea {
  width: 100%;
  resize: vertical;
  min-height: 72px;
  padding: 10px 12px;
  background: var(--color-surface);
  border: 1px solid var(--color-border-strong);
  border-radius: var(--radius-lg);
}
small { color: var(--color-text-muted); font-size: 12px; }
textarea::placeholder { color: var(--color-text-muted); font-size: 13px; }
textarea:focus {
  outline: none;
  border-color: var(--color-accent);
  box-shadow: 0 0 0 3px var(--color-accent-soft);
}
.sources { padding: 12px; }
.cite { color: var(--color-accent); background: none; border: 0; cursor: pointer; text-align: left; }
.cite:hover { text-decoration: underline; }
.result { background: var(--color-accent-soft); padding: 12px; border-radius: 8px; }
p { white-space: pre-wrap; line-height: 1.6; margin: 4px 0 10px; }

@media (max-width: 560px) {
  .tasks { margin-left: 0; }
  .filter-select--course { width: 100%; }
  .actions button { flex: 1 1 auto; }
}
</style>
