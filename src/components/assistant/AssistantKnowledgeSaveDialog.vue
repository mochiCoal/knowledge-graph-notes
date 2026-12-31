<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { studySave, type SaveContext, type SaveNote, type SaveReceipt, type StudySaveDraft, type WritePreview } from '@/services/studySave'
import type { StudySource } from '@/services/materialStudy'
import { message } from '@/services/materials'
import { useNotesStore } from '@/stores/notes'
import { locatorLabel } from '@/utils/materialReading'
import { renderStudyMarkdown } from '@/utils/markdown'
import { diffNoteLines } from '@/utils/noteDiff'
import type { StudyTurn } from './useMaterialStudy'

const props = defineProps<{ turn: StudyTurn; readIssue: string }>()
const emit = defineEmits<{ close: []; open: [source: StudySource]; saved: [receipt: SaveReceipt, key: string] }>()
const notes = useNotesStore()
const data = shallowRef<SaveContext>()
const loading = ref(false)
const issue = ref('')
const course = ref('')
const creating = ref(true)
const parent = ref('')
const point = ref('')
const search = ref('')
const choices = ref<SaveNote[]>([])
const note = ref('')
const readingNotes = ref(false)
const noteError = ref('')
const name = ref('')
const description = ref('')
const title = ref('')
const heading = ref('')
const edited = { name: false, description: false, title: false, heading: false }
const parts = ref<{ index: number; text: string; selected: boolean; sources: number[]; editing: boolean }[]>([])
const only = ref<string[]>([])
const plan = shallowRef<WritePreview>()
const busy = ref(false)
const submitting = ref(false)
const discard = ref(false)
const panel = ref<HTMLElement>()
let noteRequest = 0
let previewRequest = 0
let closed = false
const selected = computed(() => parts.value.filter(p => p.selected))
const unit = computed(() => props.turn.task === 'quiz' ? '题' : '段')
const points = computed(() => (data.value?.points ?? []).filter(p => p.course_id === course.value)
  .sort((a, b) => a.path.localeCompare(b.path, 'zh-CN')))
const sibling = computed(() => points.value.find(p => (p.parent_id ?? '') === parent.value && p.title === name.value.trim()))
const recommendations = computed(() => {
  const context = data.value
  if (!context) return []
  const related = new Set(selected.value.flatMap(p => p.sources.flatMap(n => context.linked[context.sources[n - 1].id] ?? [])))
  const words = [name.value, props.turn.topic, ...selected.value.map(p => p.text)].join(' ').toLowerCase()
  return points.value.map(p => ({ ...p, reason: related.has(p.id) ? '已关联资料' :
    words.includes(p.title.toLowerCase()) ? '名称匹配' : '' }))
    .filter(p => p.reason).sort((a, b) => Number(related.has(b.id)) - Number(related.has(a.id))).slice(0, 4)
})
const options = computed(() => {
  const q = search.value.trim().toLowerCase()
  const selectedId = creating.value ? parent.value : point.value
  return points.value.filter(p => !q || p.path.toLowerCase().includes(q) || p.id === selectedId)
})
const append = computed(() => !creating.value && note.value !== 'new')
const confirmLabel = computed(() => creating.value ? '确认新建' : append.value ? '确认追加' : '确认新建笔记')
const diff = computed(() => plan.value && append.value ? diffNoteLines(plan.value.before, plan.value.content) : null)
const linkLabels = { add: '新增关联', keep: '保留原关联', only: '仅正文引用', cross: '跨课程 · 仅正文引用', limit: '已达关联上限' }
function associationRange(item: WritePreview['links'][number]) {
  const source = data.value?.sources.find(s => s.id === item.id)
  if (!source || !item.locator) return '整份资料'
  const start = locatorLabel(source.kind, item.locator)
  return item.end_locator && item.end_locator !== item.locator
    ? start + ' – ' + locatorLabel(source.kind, item.end_locator) : start
}
function automatic(text: string, size: number) {
  return [...text.replace(/[#*`_>~]+/g, '').replace(/\s+/g, ' ').trim()].slice(0, size).join('')
}
watch(selected, rows => {
  const text = rows.map(p => p.text).join('\n')
  const first = text.match(/^#{1,6}\s+(.+)$/m)?.[1] || props.turn.topic || text.split(/[。！？\n]/)[0]
  const suggestion = automatic(first, 80)
  if (!edited.name) name.value = suggestion
  if (!edited.description) description.value = automatic(text.split(/[。！？\n]/).find(l => l.trim() && !l.startsWith('#')) || '', 250)
  if (!edited.heading) heading.value = /^#{1,6}\s/.test(text.trimStart()) ? '' : suggestion
}, { deep: true })
watch(name, value => { if (!edited.title) title.value = value })
watch(creating, () => { search.value = '' })
watch(course, () => {
  parent.value = point.value = search.value = ''
  only.value = []
})
watch(point, async id => {
  const request = ++noteRequest
  choices.value = []
  note.value = noteError.value = ''
  readingNotes.value = !!id
  if (!id) return
  try {
    const response = await studySave.notes(id)
    if (request !== noteRequest) return
    choices.value = response
    note.value = response.length === 0 ? 'new' : response.length === 1 ? response[0].id : ''
  } catch (e) {
    if (request === noteRequest) noteError.value = message(e)
  } finally {
    if (request === noteRequest) readingNotes.value = false
  }
})
function supplement(id: string) {
  creating.value = false
  search.value = ''
  point.value = id
}
async function load() {
  loading.value = true
  issue.value = ''
  try {
    const ctx = await studySave.context(props.turn.id)
    if (closed) return
    data.value = ctx
    course.value = ctx.courses.length === 1 ? ctx.courses[0].id : ''
    parts.value = ctx.parts.map((p, index) => ({
      ...p, index, selected: !!p.text.trim(), editing: false, sources: [...p.sources],
    }))
  } catch (e) {
    issue.value = message(e)
  } finally {
    loading.value = false
  }
}
void load()

const draft = computed<StudySaveDraft>(() => ({
  result_id: props.turn.id,
  course_id: course.value,
  target: creating.value
    ? { kind: 'create_point', parent_id: parent.value || null, name: name.value, description: description.value, title: title.value }
    : append.value
      ? { kind: 'append_note', point_id: point.value, note_id: note.value, heading: heading.value }
      : { kind: 'create_note', point_id: point.value, title: title.value },
  parts: selected.value.map(({ index, text, sources }) => ({ index, text, sources: [...sources] })),
  reference_only: [...only.value],
}))
const key = computed(() => JSON.stringify([draft.value.target, draft.value.parts, course.value]))
const duplicateTitle = computed(() => !creating.value && !append.value &&
  choices.value.some(n => n.title === title.value.trim()))
const linkCount = computed(() => plan.value?.links.filter(l => l.action === 'add').length ?? 0)
const invalid = computed(() => {
  if (!course.value) return '请选择目标课程'
  if (creating.value) {
    if (!name.value.trim() || [...name.value.trim()].length > 80) return '知识点名称必填，最多 80 字'
    if ([...description.value.trim()].length > 1000) return '描述最多 1000 字'
    if (sibling.value) return '此位置已有同名知识点'
  } else {
    if (!point.value) return '请选择目标知识点'
    if (readingNotes.value) return '正在加载笔记…'
    if (!note.value) return '请选择要追加的笔记或新建独立笔记'
  }
  if (!append.value && (!title.value.trim() || [...title.value.trim()].length > 200)) return '笔记标题必填，最多 200 字'
  if (append.value && [...heading.value.trim()].length > 200) return '小节标题最多 200 字'
  if (!selected.value.length) return '请选择要保存的内容'
  if (selected.value.some(p => !p.text.trim())) return '选中内容不能为空'
  if (props.turn.savedSelections?.includes(key.value)) return '这些内容已保存到该位置，请更换选段或目标'
  return ''
})
function clearPreview() {
  previewRequest++
  if (plan.value?.preview_id && !submitting.value) void studySave.release(plan.value.preview_id)
  plan.value = undefined
  busy.value = false
}
watch(draft, () => {
  if (submitting.value) return
  clearPreview()
  issue.value = ''
}, { flush: 'sync' })
function guardDraft() {
  if (!creating.value && notes.selectedPointId === point.value &&
    (notes.isLoadingNote || ['dirty', 'saving', 'error'].includes(notes.saveStatus))) {
    throw Error('目标知识点有正在加载或尚未保存的草稿，请先处理后重新预览')
  }
}
async function preview() {
  if (invalid.value || busy.value || submitting.value) return
  clearPreview()
  const token = previewRequest
  busy.value = true
  issue.value = ''
  try {
    guardDraft()
    const result = await studySave.preview(draft.value)
    if (token !== previewRequest || closed) {
      if (result.preview_id) void studySave.release(result.preview_id)
      return
    }
    plan.value = result
    await nextTick()
    panel.value?.scrollIntoView?.({ block: 'start' })
  } catch (e) {
    if (token === previewRequest) issue.value = message(e)
  } finally {
    if (token === previewRequest) busy.value = false
  }
}
async function confirmSave() {
  const id = plan.value?.preview_id
  if (!id || submitting.value || invalid.value) return
  submitting.value = true
  issue.value = ''
  try {
    guardDraft()
    const receipt = await studySave.apply(id).catch(async error => {
      // 传输中断时只核对原回执，不生成或提交另一份预览。
      const saved = await studySave.receipt(id)
      if (!saved) throw error
      return saved
    })
    if (!closed) emit('saved', receipt, key.value)
  } catch (e) {
    issue.value = message(e)
  } finally {
    submitting.value = false
  }
}
function close() {
  if (submitting.value) return
  if (Object.values(edited).some(Boolean) || parts.value.some(p => p.text !== data.value?.parts[p.index].text)) {
    discard.value = true
  } else emit('close')
}
onBeforeUnmount(() => {
  closed = true
  noteRequest++
  clearPreview()
})
</script>

<template>
  <BaseModal :open="true" title="保存到知识点" :width="760" @close="close">
    <section ref="panel" class="save-dialog">
      <p v-if="loading" role="status">正在核对本轮来源…</p>
      <template v-if="data">
        <div class="row summary">
          <span>{{ turn.label }} {{ data.scope_label }}</span>
          <span>已选 {{ selected.length }} / {{ parts.length }} {{ unit }}</span>
        </div>
        <template v-if="!plan">
          <div class="modes" role="group" aria-label="保存方式">
            <button :aria-pressed="creating" @click="creating = true">新建知识点</button>
            <button :aria-pressed="!creating" @click="creating = false">补充已有知识点</button>
          </div>
          <div class="fields">
            <label>目标课程
              <FilterSelect v-model="course" class="select" aria-label="目标课程">
                <option value="" disabled>选择来源课程</option>
                <option v-for="c in data.courses" :key="c.id" :value="c.id">{{ c.name }}</option>
              </FilterSelect>
            </label>
            <label>搜索{{ creating ? '父' : '' }}知识点
              <input v-model="search" class="input" type="search" :disabled="!course" placeholder="输入名称或路径" />
            </label>
            <label v-if="creating" class="wide">父知识点
              <FilterSelect v-model="parent" class="select" :disabled="!course" aria-label="父知识点">
                <option value="">课程根目录</option>
                <option v-for="p in options" :key="p.id" :value="p.id">{{ p.path }}</option>
              </FilterSelect>
            </label>
            <template v-if="creating">
              <label>知识点名称
                <input v-model="name" class="input" aria-label="知识点名称" @input="edited.name = true" />
              </label>
              <label>笔记标题
                <input v-model="title" class="input" aria-label="笔记标题" @input="edited.title = true" />
              </label>
              <label class="wide">知识点描述（可选）
                <textarea v-model="description" class="input" rows="2" @input="edited.description = true" />
              </label>
            </template>
            <template v-else>
              <label class="wide">目标知识点
                <FilterSelect v-model="point" class="select" aria-label="目标知识点" :disabled="!course">
                  <option value="" disabled>{{ options.length ? '请选择知识点' : '没有匹配的知识点' }}</option>
                  <option v-for="p in options" :key="p.id" :value="p.id">{{ p.path }}</option>
                </FilterSelect>
              </label>
              <label>写入位置
                <FilterSelect v-model="note" class="select" aria-label="写入位置" :disabled="!point || readingNotes || !!noteError">
                  <option value="" disabled>请选择笔记</option>
                  <option value="new">新建独立笔记</option>
                  <option v-for="n in choices" :key="n.id" :value="n.id">
                    追加到《{{ n.title }}》 · {{ n.updated_at.slice(0, 16).replace('T', ' ') }} · {{ n.first }}
                  </option>
                </FilterSelect>
              </label>
              <label v-if="append">小节标题（可选）
                <input v-model="heading" class="input" aria-label="小节标题" @input="edited.heading = true" />
              </label>
              <label v-else>笔记标题
                <input v-model="title" class="input" aria-label="笔记标题" @input="edited.title = true" />
              </label>
              <p v-if="noteError" class="wide warn" role="alert">{{ noteError }}
                <button class="link" @click="point = ''">重新选择</button>
              </p>
              <p v-if="duplicateTitle" class="wide warn">已有同名笔记，确认后仍会新建一篇独立笔记。</p>
            </template>
          </div>
          <div v-if="creating && sibling" class="row warn">
            此位置已有同名知识点
            <button class="link" @click="supplement(sibling.id)">改为补充</button>
          </div>
          <div v-else-if="recommendations.length" class="row suggestions">
            <small>可补充</small>
            <button v-for="p in recommendations" :key="p.id" class="link" @click="supplement(p.id)">
              {{ p.path }} · {{ p.reason }}
            </button>
          </div>
          <div class="row">
            <strong>选择内容</strong>
            <button class="link" @click="parts.forEach(p => p.selected = true)">全选</button>
            <button class="link" @click="parts.forEach(p => p.selected = false)">取消全选</button>
          </div>
          <article v-for="part in parts" :key="part.index" :class="{ chosen: part.selected }">
            <div class="row">
              <label class="row">
                <input v-model="part.selected" type="checkbox" :aria-label="'选择第 ' + (part.index + 1) + unit" />
                第 {{ part.index + 1 }} {{ unit }}
              </label>
              <small v-if="part.text !== data.parts[part.index].text">已编辑，引用来自原回答</small>
              <button class="link push" @click="part.editing = !part.editing">{{ part.editing ? '完成编辑' : '编辑' }}</button>
            </div>
            <textarea v-if="part.editing" v-model="part.text" class="input" rows="5" :aria-label="'编辑第 ' + (part.index + 1) + unit" />
            <div v-else class="markdown-body" v-html="renderStudyMarkdown(part.text)" />
            <div v-for="n in data.parts[part.index].sources" :key="n" class="row">
              <input v-model="part.sources" type="checkbox" :value="n" :aria-label="'保留引用 ' + n" />
              <button class="link" @click="emit('open', data.sources[n - 1])">
                [{{ n }}] {{ data.sources[n - 1].name }} · {{ locatorLabel(data.sources[n - 1].kind, data.sources[n - 1].locator) }}
                {{ data.sources[n - 1].ocr ? ' · OCR' : '' }}
              </button>
            </div>
            <small v-if="!part.sources.length" class="warn">未标明可核对来源</small>
          </article>
          <p v-if="readIssue" role="alert" class="warn">{{ readIssue }}</p>
        </template>
        <template v-else>
          <header>
            <small>{{ creating ? '新建知识点和笔记' : append ? '追加到笔记末尾' : '新建独立笔记' }}</small>
            <h3>{{ plan.path }}</h3>
            <p v-if="creating && description.trim()">{{ description.trim() }}</p>
          </header>
          <strong>《{{ plan.title }}》 · 写入预览</strong>
          <details v-if="diff"><summary>原文保留 · {{ diff.equal }} 行</summary><pre>{{ plan.before }}</pre></details>
          <div class="addition">
            <small v-if="diff">新增 {{ diff.added }} 行</small>
            <div class="markdown-body" v-html="renderStudyMarkdown(plan.content.slice(plan.before.length))" />
          </div>
          <details><summary>查看最终 Markdown 原文</summary><pre>{{ plan.content }}</pre></details>
          <p v-if="plan.links.length && selected.some(p => !p.sources.length)" class="warn">部分选段未标明可核对来源，请核对新增文字。</p>
          <strong>引用 {{ plan.links.length }} 份资料 · 新增 {{ linkCount }} 个关联</strong>
          <p v-if="!plan.links.length" class="warn">未标明可核对来源，不建立资料关联。</p>
          <div v-for="item in plan.links" :key="item.id" class="row">
            <span>{{ item.name }}</span>
            <small :class="{ warn: item.action === 'limit' }">{{ linkLabels[item.action] }}</small>
            <small v-if="item.action === 'keep' || item.action === 'add'">{{ associationRange(item) }}</small>
            <button v-if="item.action === 'limit'" class="link" @click="only.push(item.id); preview()">仅保留正文引用并重新预览</button>
          </div>
        </template>
      </template>
      <p v-if="issue" role="alert" class="alert-bar alert-bar--error">{{ issue }}</p>
    </section>
    <template #footer>
      <div v-if="discard" class="row footer">
        <span>放弃本次编辑？</span>
        <button class="ghost-button" @click="discard = false">继续编辑</button>
        <button class="primary-button" @click="emit('close')">放弃草稿</button>
      </div>
      <div v-else class="row footer">
        <small v-if="data && !plan" class="warn">{{ invalid }}</small>
        <button class="ghost-button push" :disabled="submitting" @click="close">取消</button>
        <button v-if="plan" class="ghost-button" :disabled="submitting" @click="clearPreview(); issue = ''">返回编辑</button>
        <button v-if="!data" class="primary-button" :disabled="loading" @click="load">重试</button>
        <button v-else-if="!plan" class="primary-button" :disabled="!!invalid || busy" @click="preview">{{ busy ? '正在核对…' : '预览写入' }}</button>
        <button v-else class="primary-button" :disabled="!plan.preview_id || submitting" @click="confirmSave">{{ submitting ? '正在保存…' : confirmLabel }}</button>
      </div>
    </template>
  </BaseModal>
</template>

<style scoped>
.save-dialog, .fields, .fields label, article { display: grid; min-width: 0; gap: 12px; }
.save-dialog, .footer { font-size: 14px; overflow-wrap: anywhere; }
.save-dialog { grid-template-columns: minmax(0, 1fr); }
.row { display: flex; align-items: center; flex-wrap: wrap; gap: 6px 10px; }
.footer { width: 100%; }
.push { margin-left: auto; }
.summary { justify-content: space-between; }
.summary, small, summary { color: var(--color-text-secondary); font-size: 13px; }
.modes { display: grid; grid-template-columns: repeat(2, 1fr); gap: 6px; }
.modes button, article { border: 1px solid var(--color-border); border-radius: var(--radius-md); padding: 10px; background: transparent; }
.modes button[aria-pressed=true] { font-weight: 600; color: var(--color-accent-strong); background: var(--color-accent-soft); border-color: var(--color-accent); }
.fields { grid-template-columns: repeat(auto-fit, minmax(min(265px, 100%), 1fr)); }
.fields label { gap: 5px; font-size: 13px; }
.wide { grid-column: 1 / -1; }
.input { min-width: 0; width: 100%; }
textarea.input { height: auto; resize: vertical; line-height: 1.6; }
.link { border: none; background: transparent; color: var(--color-accent); padding: 2px 0; font-size: 13px; text-align: left; overflow-wrap: anywhere; }
.link:hover { text-decoration: underline; }
.warn { color: var(--color-warning); }
article { gap: 7px; padding: 12px 14px; grid-template-columns: minmax(0, 1fr); }
.chosen { border-left: 3px solid var(--color-accent); }
.addition { padding: 12px; background: var(--color-accent-soft); border-radius: var(--radius-md); }
.markdown-body { min-width: 0; overflow-x: auto; }
summary { cursor: pointer; }
pre { white-space: pre-wrap; font-size: 13px; overflow-wrap: anywhere; }
</style>
