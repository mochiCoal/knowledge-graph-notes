<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { knowledgePointsApi } from '@/services/knowledgePoints'
import { message, materials, type Material } from '@/services/materials'
import { notesApi } from '@/services/notes'
import { parseReviewError, reviewApi } from '@/services/review'
import { newWriteIntent, writePreview } from '@/services/noteWrite'
import { noteChoices } from '@/utils/noteNavigation'
import type { KnowledgePoint, Note } from '@/types'
import type { CardDiagnostic, PreviewNoteCard } from '@/types/review'
import {
  buildSelectionCardPlan,
  isSelectionCardPreviewConfirmable,
  type ReviewCardTemplateKind,
} from '@/utils/review'
import { renderMarkdown } from '@/utils/markdown'
import {
  materialRangeLabel,
  materialSourceMarkdown,
  validLocator,
} from '@/utils/materialReading'

const props = withDefaults(
  defineProps<{
    open: boolean
    mode: 'excerpt' | 'note' | 'card'
    material: Material
    locator: string
    endLocator?: string | null
    chapter?: string
    quote?: string
    markdown?: string
  }>(),
  { endLocator: null, chapter: '', quote: '', markdown: '' },
)
const emit = defineEmits<{ close: []; saved: [notice: string] }>()

const points = ref<KnowledgePoint[]>([])
const pointsLoading = ref(false)
const pointsError = ref('')
const targetPointId = ref('')
const notesList = ref<[string, string][]>([])
const noteTarget = ref('new')
const newNoteTitle = ref('')
let create = newWriteIntent()
const original = ref<Note | null>(null)
const existingTitle = ref('')
const existingContent = ref('')
const notesLoading = ref(false)
const notesError = ref('')
const saving = ref(false)
const error = ref('')

const excerptChapter = ref('')
const excerptNote = ref('')
const excerptPointId = ref('')

const cardKind = ref<ReviewCardTemplateKind>('basic')
const cardFront = ref('')
const previewCards = ref<PreviewNoteCard[]>([])
const previewDiagnostics = ref<CardDiagnostic[]>([])
const previewLoading = ref(false)
const previewError = ref('')
const previewedKey = ref('')
let previewTimer: number | null = null
let previewToken = 0
let pointsToken = 0
let notesToken = 0
let noteContentToken = 0

const kind = computed(() => props.material.kind)
const rangeText = computed(() =>
  materialRangeLabel(kind.value, props.locator, props.endLocator),
)
const sourceMarkdown = computed(() =>
  materialSourceMarkdown(props.material, props.locator, props.endLocator),
)
const dialogTitle = computed(() => {
  if (props.mode === 'excerpt') return '摘录所选内容'
  if (props.mode === 'card') return '选文制卡'
  return '写入笔记'
})
const sourceLabel = computed(
  () => `来源：${props.material.name}（${rangeText.value || '全文'}）`,
)

const cardPlan = computed(() => {
  if (props.mode !== 'card') return null
  const text = (props.quote || '').trim()
  if (!text) return null
  if (cardKind.value === 'basic' && !cardFront.value.trim()) return null
  return buildSelectionCardPlan({
    kind: cardKind.value,
    content: text,
    selectionStart: 0,
    selectionEnd: text.length,
    front: cardFront.value,
  })
})
const basicFrontMissing = computed(
  () => props.mode === 'card' && cardKind.value === 'basic' && !cardFront.value.trim(),
)
const previewErrorText = computed(
  () =>
    previewDiagnostics.value.find((diagnostic) => diagnostic.severity === 'error')?.message || '',
)
const cardKey = computed(() =>
  cardPlan.value ? `${cardKind.value}|${cardFront.value}|${cardPlan.value.cardParagraph}` : '',
)
const cardPreviewConfirmable = computed(
  () =>
    !previewLoading.value &&
    !previewError.value &&
    !!previewedKey.value &&
    previewedKey.value === cardKey.value &&
    isSelectionCardPreviewConfirmable(
      previewCards.value.length,
      previewDiagnostics.value,
    ),
)
const noteBlock = computed(() => {
  if (props.mode === 'card') {
    if (!cardPlan.value) return ''
    return `${cardPlan.value.cardParagraph}\n\n${sourceMarkdown.value}`
  }
  const body = (props.markdown || '').trim()
  if (!body) return ''
  return `${body}\n\n${sourceMarkdown.value}`
})
const finalNoteContent = computed(() => {
  if (props.mode === 'excerpt') return ''
  if (noteTarget.value === 'new' || !existingContent.value) return noteBlock.value
  const base = existingContent.value
  return base ? `${base}\n\n${noteBlock.value}` : noteBlock.value
})
const previewHtml = computed(() => renderMarkdown(finalNoteContent.value))
const excerptBodyPreview = computed(() => {
  const quote = (props.quote || '').trim()
  const note = excerptNote.value.trim()
  const chapter = excerptChapter.value.trim()
  const parts = [quote ? `> ${quote.replace(/\n/g, '\n> ')}` : '', note ? `摘录笔记：${note}` : '']
    .filter(Boolean)
  return [chapter ? `### ${chapter}` : '', ...parts, sourceMarkdown.value]
    .filter(Boolean)
    .join('\n\n')
})

const canConfirm = computed(() => {
  if (saving.value) return false
  if (props.mode === 'excerpt') {
    return (
      !!props.quote?.trim() && validLocator(kind.value, props.locator)
    )
  }
  if (props.mode === 'card' && !cardPreviewConfirmable.value) return false
  if (!targetPointId.value || !finalNoteContent.value.trim()) return false
  if (notesLoading.value) return false
  if (noteTarget.value === 'new') return !!newNoteTitle.value.trim()
  return original.value?.id === noteTarget.value && original.value.knowledge_point_id === targetPointId.value
})

function clearPreviewTimer() {
  if (previewTimer !== null) {
    window.clearTimeout(previewTimer)
    previewTimer = null
  }
}

async function runCardPreview(key: string) {
  const plan = cardPlan.value
  if (!plan || !key) return
  const token = ++previewToken
  previewLoading.value = true
  previewError.value = ''
  previewCards.value = []
  previewDiagnostics.value = []
  previewedKey.value = ''
  try {
    const result = await reviewApi.previewNoteCards({
      content: plan.cardParagraph,
      noteId: null,
    })
    if (token !== previewToken || !props.open || key !== cardKey.value) return
    previewCards.value = result.cards
    previewDiagnostics.value = result.diagnostics
    previewedKey.value = key
  } catch (e) {
    if (token !== previewToken || key !== cardKey.value) return
    previewError.value = parseReviewError(e).message
  } finally {
    if (token === previewToken) previewLoading.value = false
  }
}

watch(
  () => [props.open, props.mode, cardKey.value] as const,
  ([open, mode, key]) => {
    clearPreviewTimer()
    previewToken++
    previewCards.value = []
    previewDiagnostics.value = []
    previewError.value = ''
    previewLoading.value = false
    previewedKey.value = ''
    if (!open || mode !== 'card' || !key) return
    previewLoading.value = true
    const snapshot = key
    previewTimer = window.setTimeout(() => {
      previewTimer = null
      void runCardPreview(snapshot)
    }, 220)
  },
  { immediate: true },
)

async function loadNotesForPoint(pointId: string) {
  const token = ++notesToken
  noteContentToken++
  original.value = null
  notesList.value = []
  noteTarget.value = 'new'
  existingTitle.value = ''
  existingContent.value = ''
  notesError.value = ''
  if (!props.open || props.mode === 'excerpt' || !pointId) return
  notesLoading.value = true
  try {
    const list = await notesApi.listPointNotes(pointId)
    if (token !== notesToken) return
    notesList.value = list
  } catch (e) {
    if (token === notesToken) notesError.value = message(e)
  } finally {
    if (token === notesToken) notesLoading.value = false
  }
}

watch(targetPointId, (pointId) => {
  void loadNotesForPoint(pointId)
})

watch(noteTarget, async (target) => {
  original.value = null
  const token = ++noteContentToken
  existingTitle.value = ''
  existingContent.value = ''
  notesError.value = ''
  if (target === 'new' || !targetPointId.value || !props.open) return
  notesLoading.value = true
  try {
    const note = await notesApi.getNote(targetPointId.value, target)
    if (token !== noteContentToken) return
    if (!note || note.id !== target || note.knowledge_point_id !== targetPointId.value) {
      notesError.value = '目标笔记不存在或已移入回收站'
      return
    }
    original.value = note
    existingTitle.value = note.title
    existingContent.value = note.content
  } catch (e) {
    if (token === noteContentToken) notesError.value = message(e)
  } finally {
    if (token === noteContentToken) notesLoading.value = false
  }
})

async function init() {
  create = newWriteIntent()
  clearPreviewTimer()
  previewToken++
  pointsToken++
  notesToken++
  noteContentToken++
  error.value = ''
  pointsError.value = ''
  notesError.value = ''
  points.value = []
  notesList.value = []
  targetPointId.value = ''
  noteTarget.value = 'new'
  newNoteTitle.value = ''
  existingTitle.value = ''
  existingContent.value = ''
  excerptChapter.value = props.chapter || ''
  excerptNote.value = ''
  excerptPointId.value = ''
  cardKind.value = 'basic'
  cardFront.value = ''
  if (!props.open || !props.material.id) return
  newNoteTitle.value =
    props.chapter?.trim() ||
    (props.mode === 'card' ? `${props.material.name} 制卡` : `${props.material.name} 摘录`)
  const token = ++pointsToken
  pointsLoading.value = true
  try {
    const list = props.material.course_id
      ? await knowledgePointsApi.listByCourse(props.material.course_id)
      : []
    if (token !== pointsToken) return
    points.value = list
    if (props.mode !== 'excerpt' && list.length) targetPointId.value = list[0].id
  } catch (e) {
    if (token === pointsToken) pointsError.value = message(e)
  } finally {
    if (token === pointsToken) pointsLoading.value = false
  }
}

watch(
  () => [props.open, props.material.id, props.mode] as const,
  () => {
    void init()
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  clearPreviewTimer()
  previewToken++
})

async function confirm() {
  if (saving.value) return
  error.value = ''
  if (props.mode === 'excerpt') {
    if (!props.quote?.trim()) {
      error.value = '请先选择要摘录的文本'
      return
    }
    if (!validLocator(kind.value, props.locator)) {
      error.value = '摘录定位无效，请重新选择内容'
      return
    }
    saving.value = true
    try {
      await materials.addExcerpt({
        material_id: props.material.id,
        knowledge_point_id: excerptPointId.value || null,
        locator: props.locator,
        end_locator: props.endLocator || null,
        chapter: excerptChapter.value.trim(),
        quote: props.quote.trim(),
        note: excerptNote.value.trim(),
      })
      emit('saved', '已保存摘录')
      emit('close')
    } catch (e) {
      error.value = message(e)
    } finally {
      saving.value = false
    }
    return
  }
  if (props.mode === 'card' && !cardPreviewConfirmable.value) {
    error.value =
      previewError.value ||
      previewErrorText.value ||
      (basicFrontMissing.value ? '请填写卡片问题并等待预览通过' : '卡片预览未通过，请调整问题或选区')
    return
  }
  if (!targetPointId.value) {
    error.value = '请选择要写入的知识点'
    return
  }
  const content = finalNoteContent.value
  if (!content.trim()) {
    error.value = '没有可写入的内容'
    return
  }
  let title = existingTitle.value
  let noteId: string | null = noteTarget.value
  if (noteTarget.value === 'new') {
    title = newNoteTitle.value.trim()
    if (!title) {
      error.value = '请输入新笔记标题'
      return
    }
    noteId = null
  } else if (original.value?.id !== noteId || original.value.knowledge_point_id !== targetPointId.value) {
    error.value = '目标笔记尚未加载完成'
    return
  }
  saving.value = true
  try {
    const input = { knowledgePointId: targetPointId.value, title, content }
    const saved = noteId ? await writePreview(input, original.value!, true) : await create(input)
    emit('saved', `已写入笔记「${saved.title || title}」`)
    emit('close')
  } catch (e) {
    if (noteId) original.value = null
    error.value = message(e)
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <BaseModal :open="open" :title="dialogTitle" :width="720" @close="!saving && emit('close')">
    <div class="write-dialog">
      <p v-if="error" class="alert-bar alert-bar--error" role="alert">{{ error }}</p>
      <p class="source-line">{{ sourceLabel }}</p>

      <template v-if="mode === 'excerpt'">
        <label class="field">
          <span>所属章节（可选）</span>
          <input v-model="excerptChapter" maxlength="200" placeholder="章节标题" />
        </label>
        <label class="field">
          <span>关联知识点（可选）</span>
          <FilterSelect class="select" v-model="excerptPointId" :disabled="pointsLoading">
            <option value="">不关联知识点</option>
            <option v-for="point in points" :key="point.id" :value="point.id">
              {{ point.title }}
            </option>
          </FilterSelect>
        </label>
        <label class="field">
          <span>摘录笔记（可选）</span>
          <textarea v-model="excerptNote" rows="2" maxlength="20000" placeholder="补充说明" />
        </label>
        <section class="preview-pane" aria-label="摘录预览">
          <h4>写入前预览</h4>
          <div class="markdown-body" v-html="renderMarkdown(excerptBodyPreview)" />
        </section>
        <p v-if="pointsError" class="hint">{{ pointsError }}</p>
      </template>

      <template v-else>
        <div v-if="mode === 'card'" class="card-controls">
          <label class="field">
            <span>卡片类型</span>
            <FilterSelect class="select" v-model="cardKind">
              <option value="basic">问答卡</option>
              <option value="cloze">挖空卡</option>
            </FilterSelect>
          </label>
          <label v-if="cardKind === 'basic'" class="field">
            <span>问题（卡片正面）</span>
            <input v-model="cardFront" maxlength="200" placeholder="输入问题，例如：什么是导数？" />
          </label>
        </div>

        <div class="target-grid">
          <label class="field">
            <span>写入知识点</span>
            <FilterSelect class="select" v-model="targetPointId" :disabled="saving || pointsLoading || !points.length">
              <option value="">{{ pointsLoading ? '正在加载…' : '选择知识点' }}</option>
              <option v-for="point in points" :key="point.id" :value="point.id">
                {{ point.title }}
              </option>
            </FilterSelect>
          </label>
          <label class="field">
            <span>目标笔记</span>
            <FilterSelect class="select" v-model="noteTarget" :disabled="saving || notesLoading || !targetPointId">
              <option value="new">新建笔记</option>
              <option v-for="row in noteChoices(notesList)" :key="row.noteId" :value="row.noteId">
                追加到：{{ row.title }}
              </option>
            </FilterSelect>
          </label>
          <label v-if="noteTarget === 'new'" class="field">
            <span>新笔记标题</span>
            <input v-model="newNoteTitle" maxlength="120" placeholder="笔记标题" />
          </label>
        </div>
        <p v-if="pointsError || notesError" class="hint">{{ pointsError || notesError }}</p>

        <section v-if="mode === 'card'" class="preview-pane" aria-label="卡片预览">
          <h4>卡片预览</h4>
          <p v-if="previewLoading" role="status">正在解析预览…</p>
          <p v-else-if="previewError" role="alert">{{ previewError }}</p>
          <p v-else-if="basicFrontMissing" class="hint">请填写问题后将自动预览卡片。</p>
          <p v-else-if="!previewCards.length" class="hint">
            {{ previewErrorText || '当前选区无法生成有效复习卡。' }}
          </p>
          <ol v-else class="cards">
            <li v-for="(card, index) in previewCards" :key="index">
              <small>{{ card.kind === 'cloze' ? '挖空' : '问答' }} · 卡 {{ index + 1 }}</small>
              <div class="markdown-body" v-html="renderMarkdown(card.front_md)" />
              <div class="markdown-body card-back" v-html="renderMarkdown(card.back_md)" />
            </li>
          </ol>
          <p v-if="previewCards.length && previewErrorText" role="alert">{{ previewErrorText }}</p>
        </section>

        <section class="preview-pane" aria-label="笔记预览">
          <h4>写入前预览{{ noteTarget !== 'new' ? '（追加到现有笔记末尾）' : '' }}</h4>
          <div v-if="notesLoading" role="status">正在读取目标笔记…</div>
          <div v-else-if="previewHtml" class="markdown-body" v-html="previewHtml" />
          <p v-else class="hint">暂无可预览内容</p>
        </section>
      </template>
    </div>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="saving" @click="emit('close')">
        取消
      </button>
      <button type="button" class="primary-button" :disabled="!canConfirm" @click="confirm">
        {{ saving ? '处理中…' : mode === 'excerpt' ? '确认保存摘录' : '确认写入笔记' }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.write-dialog {
  display: grid;
  gap: 12px;
  max-height: 68vh;
  overflow: auto;
}
.source-line,
.hint {
  margin: 0;
  color: var(--color-text-muted);
  font-size: 12px;
}
.field {
  display: grid;
  gap: 4px;
  font-size: 12px;
  color: var(--color-text-secondary);
}
.field input,
.field textarea {
  padding: 6px 8px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  background: var(--color-surface);
  color: inherit;
  font: inherit;
}
.card-controls,
.target-grid {
  display: grid;
  gap: 8px;
  grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
}
.preview-pane {
  display: grid;
  gap: 6px;
  padding: 10px;
  border: 1px solid var(--color-border);
  border-radius: 8px;
  background: var(--color-surface-soft);
  max-height: 280px;
  overflow: auto;
}
.preview-pane h4 {
  margin: 0;
  font-size: 12px;
  color: var(--color-text-secondary);
}
.cards {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 8px;
}
.cards li {
  padding: 8px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  background: var(--color-surface);
}
.card-back {
  margin-top: 6px;
  color: var(--color-text-secondary);
}
</style>
