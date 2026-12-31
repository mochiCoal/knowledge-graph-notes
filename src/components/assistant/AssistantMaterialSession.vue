<script setup lang="ts">
import { defineAsyncComponent, nextTick, onBeforeUnmount, reactive, ref, watch } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import AppIcon from '@/components/common/AppIcon.vue'
import AssistantComposer from './AssistantComposer.vue'
import AssistantMessageList from './AssistantMessageList.vue'
import { studyTasks, useMaterialStudy, type MaterialScope, type StudyTurn } from './useMaterialStudy'
import AssistantKnowledgeSaveDialog from './AssistantKnowledgeSaveDialog.vue'
import StudySaveAction from './StudySaveAction.vue'
import type { SaveReceipt } from '@/services/studySave'
import { useNotesStore } from '@/stores/notes'
import { useKnowledgePointsStore } from '@/stores/knowledgePoints'
import { useGraphStore } from '@/stores/graph'
import { materials, type Material } from '@/services/materials'
import type { StudySource } from '@/services/materialStudy'
import { renderStudyMarkdown } from '@/utils/markdown'
import AssistantStudyPlan from './AssistantStudyPlan.vue'
import AssistantMaterialSources from './AssistantMaterialSources.vue'

const MaterialPreview = defineAsyncComponent(() => import('@/components/materials/MaterialPreview.vue'))
const MaterialLinksDialog = defineAsyncComponent(() => import('@/components/materials/MaterialLinksDialog.vue'))
const props = defineProps<{
  scope: MaterialScope
  providerId: string | null
  providerBusy: boolean
  blocked: boolean
}>()
const emit = defineEmits<{ change: []; exit: []; view: [receipt: SaveReceipt, type: 'note' | 'point'] }>()
const study = reactive(useMaterialStudy())
const savingTurn = ref<StudyTurn>()
function view(turn: StudyTurn, type: 'note' | 'point') {
  if (turn.receipt) emit('view', turn.receipt, type)
}
async function refresh(turn: StudyTurn) {
  if (!turn.receipt) return
  const notes = useNotesStore()
  const points = useKnowledgePointsStore()
  const graph = useGraphStore()
  const { point_id, note_id, course_id } = turn.receipt
  try {
    if (notes.initialized) {
      await notes.refreshCatalog()
      if (notes.selectedPointId === point_id && (!notes.note || notes.note.id === note_id)
        && !['dirty', 'saving', 'error'].includes(notes.saveStatus)) {
        await notes.reloadSelectedNote(note_id)
      }
    }
    if (points.initialized) await points.refresh()
    if (graph.initialized && graph.activeCourseId === course_id) await graph.refresh()
    turn.refreshFailed = !!(notes.errorMessage || points.errorMessage || graph.errorMessage)
  } catch {
    turn.refreshFailed = true
  }
}
function saved(receipt: SaveReceipt, key: string) {
  const turn = savingTurn.value
  if (!turn) return
  turn.receipt = receipt
  turn.savedSelections = [...(turn.savedSelections ?? []), key]
  savingTurn.value = undefined
  void refresh(turn)
}
const composer = ref<InstanceType<typeof AssistantComposer>>()
const latest = ref<HTMLElement>()
const reading = ref<{ item: Material; locator: string }>()
const links = ref(false)
const readIssue = ref('')
const readTurn = ref(-1)
watch(savingTurn, () => { readIssue.value = '' })
let readSerial = 0
onBeforeUnmount(() => { readSerial++ })
watch(() => props.scope, scope => {
  study.select(scope)
  void nextTick(() => composer.value?.focus())
}, { immediate: true, flush: 'sync' })
watch(() => [props.providerId, props.providerBusy, props.blocked], study.reset, { flush: 'sync' })
watch(() => [study.preview, study.plan], () => {
  if (readTurn.value === -1) {
    readSerial++
    readIssue.value = ''
  }
})
function invalidatePreview() {
  if (!study.preview && !study.plan && !study.status) return
  study.reset()
  study.issue = '资料索引或标签已更新，请重新检索并核对来源'
}
watch(() => [study.preview, study.plan, study.status, study.turns.length, study.issue], () => {
  void nextTick(() => latest.value?.scrollIntoView?.({ block: 'nearest' }))
})
async function open(source: StudySource, turn = -1) {
  if (!source) return
  const token = ++readSerial
  readTurn.value = turn
  readIssue.value = ''
  try {
    const link = await materials.resolveReference('material://' + source.id + '#' + source.locator)
    if (token !== readSerial) return
    if (link.status !== 'ok' || link.material_id !== source.id || link.course_id !== source.course_id
      || link.locator !== source.locator) {
      readIssue.value = link.status === 'ok' ? '来源已移动，请重新检索' : link.reason
      return
    }
    const item = (await materials.list(false)).find(m => m.id === source.id && m.course_id === source.course_id)
    if (token !== readSerial) return
    if (item) reading.value = { item, locator: source.locator }
    else readIssue.value = '来源已移动或删除，请重新检索'
  } catch {
    if (token === readSerial) readIssue.value = '无法打开原文，请重新检索'
  }
}
</script>

<template>
  <AssistantMessageList :messages="[]" :conversation-id="null">
    <template #materials>
      <article v-for="(turn, i) in study.turns" :key="turn.id" class="turn">
        <div class="question"><small>{{ turn.label }}</small>{{ turn.question }}</div>
        <AssistantStudyPlan v-if="turn.full" :plan="turn.full" @open="open($event, i)">
          <template #save>
            <StudySaveAction :receipt="turn.receipt" :refresh-failed="turn.refreshFailed"
              @save="savingTurn = turn" @refresh="refresh(turn)" @view="view(turn, $event)" />
          </template>
        </AssistantStudyPlan>
        <template v-if="turn.preview">
        <div v-for="(part, j) in turn.answer" :key="j" class="answer">
          <div class="markdown-body" v-html="renderStudyMarkdown(part.text)" />
          <small v-if="!part.sources.length" class="warning">未标明可核对来源</small>
          <button v-for="n in part.sources" :key="n" class="citation" :title="turn.preview.sources[n - 1]?.name"
            @click="open(turn.preview!.sources[n - 1], i)">[{{ n }}]</button>
        </div>
        <AssistantMaterialSources :preview="turn.preview" :files="turn.files" @open="open($event, i)" />
        <StudySaveAction v-if="turn.answer.length" :receipt="turn.receipt" :refresh-failed="turn.refreshFailed"
          @save="savingTurn = turn" @refresh="refresh(turn)" @view="view(turn, $event)" />
        </template>
        <small>引用由模型标注，系统只核对编号是否有效，请对照原文判断。</small>
        <p v-if="readTurn === i && readIssue" role="alert" class="warning">{{ readIssue }}</p>
      </article>
      <div v-if="!study.turns.length && !study.preview && !study.plan && !study.status" class="welcome">
        <AppIcon name="library" :size="30" />
        <h2>基于所选资料学习</h2>
        <p>输入问题，或切换到总结、出题。先在本地检索，核对片段后再发送。</p>
        <small>总结和出题默认阅读全文，长资料按模型容量分批汇总。快速模式只抽样。扫描页请先做 OCR。</small>
      </div>
      <div ref="latest" class="pending">
        <p v-if="study.issue" class="alert-bar alert-bar--error" role="alert">{{ study.issue }}</p>
        <button v-if="study.canSplit" class="link" :disabled="!!study.status" @click="study.split">拆小本批并重新预览</button>
        <p v-if="study.revised" role="status">{{ study.revised }}</p>
        <p v-if="readTurn === -1 && readIssue && (study.preview || study.plan)" class="warning" role="alert">{{ readIssue }}</p>
        <div v-if="study.status" role="status">{{ study.status }}</div>
        <AssistantStudyPlan v-if="study.plan" :plan="study.plan" :running="!!study.status"
          v-model:consent="study.authorized" v-model:persist="study.persist" v-model:limit="study.limit"
          :pausing="study.pausing" :blocked="blocked || providerBusy"
          @pause="study.pausing = true" @cancel="study.cancel" @open="open"
          @generate="!blocked && !providerBusy && study.generate()" />
        <template v-else-if="study.preview">
          <strong v-if="study.mode !== 'qa'">快速抽样 · 仅依据以下片段</strong>
          <div class="question">{{ studyTasks[study.mode] }} · {{ study.question.trim() || study.label }}</div>
          <AssistantMaterialSources :preview="study.preview" :files="scope.files" expanded @open="open" />
          <p v-if="study.preview.problem" role="status">{{ study.preview.problem }}</p>
          <template v-else-if="study.preview.token && study.preview.sources.length">
            <small>将向 {{ study.preview.destination }} 发送本次任务、问题、文件名、标题、位置、OCR 标记和片段。</small>
            <div class="consent">
              <label><input v-model="study.authorized" type="checkbox" /> 已核对来源，同意本次发送</label>
              <button class="primary-button" :disabled="!study.authorized || blocked || providerBusy"
                @click="!blocked && !providerBusy && study.generate()">发送并生成</button>
            </div>
          </template>
        </template>
      </div>
    </template>
  </AssistantMessageList>
  <AssistantComposer ref="composer" v-model="study.question" mode="qa" :material-task="study.mode"
    :busy="!!study.status" @send="study.inspect()" @stop="study.cancel">
    <template #context>
      <div class="controls">
        <button class="scope" :title="study.label" @click="emit('change')">
          <AppIcon name="folder" :size="14" /><span>{{ study.label }}</span><AppIcon name="chevron-right" :size="12" />
        </button>
        <div class="tasks" role="group" aria-label="学习任务">
          <button v-for="(label, value) in studyTasks" :key="value" :aria-pressed="study.mode === value"
            @click="study.mode = value">{{ label }}</button>
        </div>
        <div v-if="study.mode !== 'qa'" class="tasks" role="group" aria-label="阅读范围">
          <button :aria-pressed="study.full" @click="study.strategy = 'full'">全文</button>
          <button :aria-pressed="!study.full" @click="study.strategy = 'quick'">快速</button>
        </div>
        <button class="link leave" @click="emit('exit')">退出资料范围</button>
      </div>
      <div v-if="study.full" class="controls options">
        <label v-if="study.mode === 'quiz'">题量 <input v-model.number="study.count" type="number" min="1" max="20" :disabled="!!study.status" /></label>
        <label><input v-model="study.perStep" type="checkbox" :disabled="!!study.status" /> 逐批确认</label>
        <label><input v-model="study.partial" type="checkbox" :disabled="!!study.status" /> 仅处理已有文字</label>
        <label>每批输入上限 <input v-model.number="study.batchLimit" type="number" min="1" placeholder="自动" :disabled="!!study.status" /> token</label>
        <small v-if="!study.status && !study.canInspect">请填写有效的整数上限，题量为 1–20。</small>
      </div>
      <small>默认退出后清除结果，不发送聊天历史。{{ study.full ? '修改要求或范围将重置计划。' : '' }}</small>
    </template>
    <template #tools>
      <button class="link" :disabled="!study.canInspect" @click="study.inspect(true)">{{ study.full ? (study.plan ? '补建缺口并预览' : '重建索引并预览') : '补建缺失索引并检索' }}</button>
    </template>
  </AssistantComposer>
  <AssistantKnowledgeSaveDialog v-if="savingTurn" :turn="savingTurn" :read-issue="readIssue"
    @open="open($event, study.turns.findIndex(t => t.id === savingTurn?.id))"
    @saved="saved" @close="savingTurn = undefined" />
  <BaseModal v-if="reading" :open="true" :title="reading.item.name" :width="1600" :reader="true"
    @close="reading = undefined; links = false">
    <div class="reading">
      <MaterialPreview :item="reading.item" :focus-locator="reading.locator"
        @manage-links="links = true" @index-changed="invalidatePreview" />
    </div>
    <MaterialLinksDialog v-if="links" :open="true" :material="reading.item" @close="links = false" @changed="invalidatePreview" />
  </BaseModal>
</template>

<style scoped>
.controls, .tasks, .scope, .consent { display: flex; align-items: center; gap: 6px; }
.controls, .consent { flex-wrap: wrap; gap: 10px; }
.controls button, .link { border: 0; background: transparent; font-size: 13px; color: var(--color-text-secondary); cursor: pointer; }
.controls .scope, .tasks button { padding: 6px 10px; border-radius: var(--radius-md); }
.controls .scope, .tasks button[aria-pressed=true] { color: var(--color-accent-strong); background: var(--color-accent-soft); }
.scope { max-width: min(100%, 300px); }
.scope span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.scope svg { flex-shrink: 0; }
.options { font-size: 12px; color: var(--color-text-secondary); }
.options input[type=number] { width: 78px; padding: 3px; color: inherit; background: transparent; border: 1px solid var(--color-border); border-radius: var(--radius-sm); }
.turn, .pending { grid-template-columns: minmax(0, 1fr); }
.link { text-align: left; padding: 0; color: var(--color-accent); }
.link:hover { text-decoration: underline; }
.warning { color: var(--color-warning); }
.citation { padding: 2px 6px; border-radius: var(--radius-sm); margin-right: 4px; font-size: 12px; color: var(--color-accent-strong); background: var(--color-accent-soft); border: 0; }
.citation:hover { text-decoration: underline; }
.answer { min-width: 0; }
.answer :deep(pre) { overflow-x: auto; }
.link:disabled { opacity: .6; cursor: default; }
.leave { margin-left: auto; }
.welcome { margin: auto 3cqi; color: var(--color-text-secondary); display: grid; gap: 10px; }
.welcome h2 { color: var(--color-text); font-size: var(--font-page); }
.welcome svg { color: var(--color-accent); }
.turn, .pending { display: grid; gap: 12px; font-size: 14px; line-height: 1.7; overflow-wrap: anywhere; }
.question { max-width: 82%; justify-self: end; background: var(--color-accent-soft); padding: 10px 13px; border-radius: var(--radius-lg); white-space: pre-wrap; }
small { display: block; color: var(--color-text-muted); font-size: 12px; line-height: 1.5; }
.consent { justify-content: space-between; font-size: 13px; }
.reading { flex: 1; min-height: 0; }
@container chat (max-width: 520px) {
  .controls { gap: 6px; }
  .scope { max-width: 100%; }
  .tasks button { padding: 6px; }
  .consent .primary-button { width: 100%; }
}
</style>
