<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import { notesApi, parseNoteError } from '@/services/notes'
import { useTrashStore } from '@/stores/trash'
import type {
  KnowledgePoint,
  TrashSubtreeItem,
  TrashSubtreeRestoreOptions,
  TrashSubtreeRestorePreview,
  TrashSubtreeRestoreResult,
} from '@/types'

const props = defineProps<{
  open: boolean
  item: TrashSubtreeItem | null
}>()

const emit = defineEmits<{
  close: []
  restored: [result: TrashSubtreeRestoreResult]
}>()

const trash = useTrashStore()

const preview = ref<TrashSubtreeRestorePreview | null>(null)
const points = ref<KnowledgePoint[]>([])
const isLoading = ref(false)
const loadError = ref('')
const localError = ref('')
const restoring = ref(false)
const parentChoice = ref<'original' | 'root' | 'existing'>('root')
const existingParentId = ref('')
const duplicateChoice = ref<'keep' | 'rename'>('keep')

let loadRequest = 0

const isKnowledgePoint = computed(() => props.item?.entity_type === 'knowledge_point')
const courseMissing = computed(
  () => isKnowledgePoint.value && preview.value !== null && !preview.value.course_exists,
)
const duplicateTitles = computed(() => preview.value?.duplicate_titles ?? [])
const hasDuplicate = computed(() => duplicateTitles.value.length > 0)
const parentCandidates = computed(() =>
  points.value.filter(
    (point) =>
      point.course_id === (props.item?.course_id ?? '') && point.id !== props.item?.root_id,
  ),
)
const canSubmit = computed(
  () =>
    !isLoading.value &&
    !restoring.value &&
    preview.value !== null &&
    !loadError.value &&
    !courseMissing.value &&
    !(isKnowledgePoint.value && parentChoice.value === 'existing' && !existingParentId.value),
)

const originalParentHint = computed(() => {
  const current = preview.value
  if (!current) return ''
  if (!current.original_parent_id) return '原父节点为课程根节点'
  if (current.original_parent_exists) return '原父节点仍然存在，默认恢复到原父节点下'
  return '原父节点已不存在，请恢复为根节点或选择同课程现存的父知识点'
})

function resetState(): void {
  loadRequest += 1
  preview.value = null
  points.value = []
  isLoading.value = false
  loadError.value = ''
  localError.value = ''
  restoring.value = false
  parentChoice.value = 'root'
  existingParentId.value = ''
  duplicateChoice.value = 'keep'
}

async function loadPreview(): Promise<void> {
  const item = props.item
  if (!item) return
  const request = ++loadRequest
  isLoading.value = true
  loadError.value = ''
  localError.value = ''
  preview.value = null
  try {
    const [result, pointList] = await Promise.all([
      trash.loadSubtreePreview(item.batch_id),
      item.entity_type === 'knowledge_point'
        ? notesApi.listKnowledgePoints().catch(() => [] as KnowledgePoint[])
        : Promise.resolve([] as KnowledgePoint[]),
    ])
    if (request !== loadRequest) return
    preview.value = result
    points.value = pointList
    if (item.entity_type === 'knowledge_point') {
      if (!result.original_parent_exists) {
        parentChoice.value = 'root'
      } else {
        parentChoice.value = 'original'
      }
      existingParentId.value =
        parentCandidates.value.find((point) => point.id === result.original_parent_id)?.id ??
        parentCandidates.value[0]?.id ??
        ''
    }
  } catch (error) {
    if (request !== loadRequest) return
    loadError.value = parseNoteError(error).message
  } finally {
    if (request === loadRequest) isLoading.value = false
  }
}

function close(): void {
  if (restoring.value) return
  emit('close')
}

function buildOptions(): TrashSubtreeRestoreOptions {
  const options: TrashSubtreeRestoreOptions = {
    onDuplicateTitle: duplicateChoice.value,
  }
  if (isKnowledgePoint.value) {
    if (parentChoice.value === 'original') {
      // 不传 parentId 让后端沿用原父节点
    } else if (parentChoice.value === 'root') {
      options.parentId = null
    } else {
      options.parentId = existingParentId.value
    }
  }
  return options
}

async function confirmRestore(): Promise<void> {
  const item = props.item
  if (!item || !canSubmit.value) return
  restoring.value = true
  localError.value = ''
  try {
    const result = await trash.restoreSubtree(item, buildOptions())
    if (!result) {
      localError.value = trash.actionError || '恢复失败，请重试'
      return
    }
    emit('restored', result)
  } finally {
    restoring.value = false
  }
}

watch(
  () => props.open,
  (open) => {
    if (!open) {
      resetState()
      return
    }
    resetState()
    void loadPreview()
  },
)

watch(
  () => props.item?.batch_id,
  (id, previous) => {
    if (!props.open || !id || id === previous) return
    resetState()
    void loadPreview()
  },
)
</script>

<template>
  <BaseModal
    :open="open"
    :title="item?.entity_type === 'course' ? '恢复课程' : '恢复知识点'"
    :width="640"
    @close="close"
  >
    <div class="subtree-restore">
      <div v-if="item" class="subtree-restore__heading">
        <span class="subtree-restore__type">
          {{ item.entity_type === 'course' ? '课程' : '知识点' }}
        </span>
        <strong :title="item.root_title">{{ item.root_title }}</strong>
        <span v-if="item.course_name" class="subtree-restore__course">{{ item.course_name }}</span>
      </div>

      <div v-if="isLoading" class="subtree-state" role="status">
        <span class="spinner" />
        <span>正在检查恢复冲突…</span>
      </div>

      <div v-else-if="loadError" class="subtree-state subtree-state--error" role="alert">
        <AppIcon name="alert" :size="16" />
        <span>{{ loadError }}</span>
        <button type="button" class="ghost-button" @click="loadPreview">重试</button>
      </div>

      <template v-else-if="preview">
        <div v-if="courseMissing" class="subtree-alert subtree-alert--danger" role="alert">
          <AppIcon name="alert" :size="15" />
          <div>
            <strong>原课程已不存在，无法恢复该知识点</strong>
            <p>请先恢复原课程，或在回收站中彻底删除该快照。</p>
          </div>
        </div>

        <section class="subtree-section" aria-label="恢复内容预览">
          <h3>将恢复的内容</h3>
          <div class="subtree-stats">
            <span>笔记 <strong>{{ item?.note_count ?? preview.note_count }}</strong> 条</span>
            <span>复习卡 <strong>{{ preview.card_count }}</strong> 张</span>
            <span>关联 <strong>{{ preview.relation_total }}</strong> 条</span>
          </div>
          <p class="subtree-section__hint">
            恢复将使用原有 ID，保留笔记历史、卡片状态与评分进度，不会重新同步卡片。
          </p>
        </section>

        <section
          v-if="isKnowledgePoint"
          class="subtree-section"
          aria-label="父节点选择"
        >
          <h3>恢复位置</h3>
          <p
            class="subtree-section__hint"
            :class="{ 'subtree-section__hint--warn': !preview.original_parent_exists }"
          >
            {{ originalParentHint }}
          </p>
          <div class="subtree-options">
            <label class="subtree-radio">
              <input
                v-model="parentChoice"
                type="radio"
                value="original"
                :disabled="!preview.original_parent_exists || courseMissing"
              />
              <span>恢复到原父节点</span>
            </label>
            <label class="subtree-radio">
              <input
                v-model="parentChoice"
                type="radio"
                value="root"
                :disabled="courseMissing"
              />
              <span>恢复为原课程下的根节点</span>
            </label>
            <label class="subtree-radio">
              <input
                v-model="parentChoice"
                type="radio"
                value="existing"
                :disabled="parentCandidates.length === 0 || courseMissing"
              />
              <span>挂到同课程的其他知识点下</span>
            </label>
          </div>
          <label v-if="parentChoice === 'existing'" class="subtree-field">
            <span>选择父知识点</span>
            <select v-model="existingParentId" :disabled="courseMissing">
              <option
                v-for="point in parentCandidates"
                :key="point.id"
                :value="point.id"
              >
                {{ point.title }}
              </option>
            </select>
          </label>
        </section>

        <section v-if="hasDuplicate" class="subtree-section" aria-label="同级重名处理">
          <h3>同级重名冲突</h3>
          <p class="subtree-section__hint subtree-section__hint--warn">
            目标层级已有同名知识点：{{ duplicateTitles.join('、') }}
          </p>
          <div class="subtree-options">
            <label class="subtree-radio">
              <input v-model="duplicateChoice" type="radio" value="keep" />
              <span>保留原标题（可能产生同名知识点）</span>
            </label>
            <label class="subtree-radio">
              <input v-model="duplicateChoice" type="radio" value="rename" />
              <span>自动改名为「原标题（已恢复）」，仍重名时追加编号</span>
            </label>
          </div>
        </section>

        <section class="subtree-section" aria-label="关联与标签处理">
          <h3>关联与标签</h3>
          <ul class="subtree-facts">
            <li>同批内部关联：{{ preview.internal_relation_count }} 条（全部恢复）</li>
            <li>外部端点仍存在的关联：{{ preview.external_valid_count }} 条（全部恢复）</li>
            <li :class="{ 'is-warn': preview.missing_relation_count > 0 }">
              外部端点已不存在的关联：{{ preview.missing_relation_count }} 条（将跳过）
            </li>
            <li v-if="preview.tags_missing_count > 0" class="is-warn">
              已删除标签的关联：{{ preview.tags_missing_count }} 个（将跳过）
            </li>
          </ul>
        </section>

        <div v-if="localError || trash.actionError" class="subtree-alert subtree-alert--danger" role="alert">
          <AppIcon name="alert" :size="15" />
          <span>{{ localError || trash.actionError }}</span>
        </div>
      </template>
    </div>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="restoring" @click="close">
        取消
      </button>
      <button
        type="button"
        class="primary-button"
        :disabled="!canSubmit"
        @click="confirmRestore"
      >
        {{ restoring ? '恢复中…' : '确认恢复' }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.subtree-restore {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.subtree-restore__heading {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  min-width: 0;
}

.subtree-restore__type {
  flex: 0 0 auto;
  padding: 2px 7px;
  color: var(--color-accent-strong);
  font-size: 11px;
  font-weight: 600;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.subtree-restore__heading strong {
  min-width: 0;
  overflow-wrap: anywhere;
  color: var(--color-text);
  font-size: 14px;
}

.subtree-restore__course {
  color: var(--color-text-muted);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.subtree-state {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: center;
  min-height: 120px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.subtree-state--error {
  flex-wrap: wrap;
  color: var(--color-danger);
}

.subtree-alert {
  display: flex;
  gap: 9px;
  align-items: flex-start;
  padding: 10px 12px;
  font-size: 12px;
  line-height: 1.6;
  border-radius: var(--radius-sm);
}

.subtree-alert--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.subtree-alert strong {
  display: block;
  font-size: 12.5px;
}

.subtree-alert p {
  margin: 2px 0 0;
  opacity: 0.85;
}

.subtree-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 11px 12px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.subtree-section h3 {
  margin: 0;
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 600;
}

.subtree-section__hint {
  margin: 0;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.subtree-section__hint--warn {
  color: var(--color-warning, #b45309);
}

.subtree-stats {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 16px;
  color: var(--color-text-secondary);
  font-size: 12px;
}

.subtree-stats strong {
  color: var(--color-text);
}

.subtree-options {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.subtree-radio {
  display: flex;
  gap: 7px;
  align-items: flex-start;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.55;
  cursor: pointer;
}

.subtree-radio input {
  margin-top: 2px;
}

.subtree-radio:has(input:disabled) {
  cursor: not-allowed;
  opacity: 0.5;
}

.subtree-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  color: var(--color-text-muted);
  font-size: 11px;
}

.subtree-field select {
  height: 30px;
  padding: 0 8px;
  color: var(--color-text);
  font-size: 12px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.subtree-facts {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 0;
  padding-left: 18px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
}

.subtree-facts .is-warn {
  color: var(--color-warning, #b45309);
  font-weight: 600;
}
</style>
