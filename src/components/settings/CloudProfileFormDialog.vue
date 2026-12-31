<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { parseRagError, ragApi } from '@/services/rag'
import type { Course, Tag } from '@/types'
import type { EmbeddingProfileView, InferenceProvider as RagInferenceProvider } from '@/types/rag'
import {
  getRagErrorGuidance,
  getRequestGateMessage,
  parseScopeValue,
} from '@/utils/ragRouting'

const props = withDefaults(
  defineProps<{
    open: boolean
    profile?: EmbeddingProfileView | null
    providers: RagInferenceProvider[]
    preferredProviderId?: string
    courses: Course[]
    tags: Tag[]
    cloudConsent: boolean
    cloudEnabled: boolean
    defaultChunkSize?: number
    defaultChunkOverlap?: number
  }>(),
  {
    profile: null,
    defaultChunkSize: 400,
    defaultChunkOverlap: 50,
  },
)

const emit = defineEmits<{
  close: []
  saved: [profile: EmbeddingProfileView]
}>()

const label = ref('')
const providerId = ref('')
const model = ref('')
const scopeMode = ref<'all' | 'custom'>('all')
const selectedCourseIds = ref<string[]>([])
const selectedTagIds = ref<string[]>([])
const chunkSize = ref<number | string>(400)
const chunkOverlap = ref<number | string>(50)
const advancedOpen = ref(false)
const errorMessage = ref('')
const errorGuidance = ref('')
const submitting = ref(false)
const labelInput = ref<HTMLInputElement | null>(null)

const cloudProviders = computed(() =>
  props.providers.filter((provider) => provider.kind === 'openai_compatible'),
)
const isEditing = computed(() => props.profile !== null)
const isBound = computed(() => props.profile?.is_cloud_bound === true)
const title = computed(() => (isEditing.value ? '编辑云端配置范围' : '新建云端配置'))
const selectedProvider = computed(
  () => cloudProviders.value.find((provider) => provider.id === providerId.value) ?? null,
)
const prereqMessage = computed(() => {
  if (isEditing.value) return ''
  if (cloudProviders.value.length === 0) {
    return '请先在「管理云端服务」中添加模型服务并设置 API Key。'
  }
  if (!providerId.value) return '请选择云端服务提供方'
  return getRequestGateMessage({
    cloudConsent: props.cloudConsent,
    cloudEnabled: props.cloudEnabled,
    credentialMissing: !selectedProvider.value?.has_api_key,
  })
})
const submitLabel = computed(() => {
  if (submitting.value) {
    return isEditing.value ? '保存中…' : '正在探测云端模型维度…'
  }
  return isEditing.value ? '保存修改' : '创建并探测维度'
})

watch(
  [() => props.open, () => props.profile?.id],
  ([open]) => {
    if (!open) return

    const profile = props.profile
    label.value = profile?.label ?? ''
    if (profile) {
      providerId.value = profile.provider_id
      model.value = profile.model
      const parsedScope = parseScopeValue(
        profile.scope,
        profile.allowed_course_ids,
        profile.allowed_tag_ids,
      )
      if (parsedScope.all) {
        scopeMode.value = 'all'
        selectedCourseIds.value = []
        selectedTagIds.value = []
      } else {
        scopeMode.value = 'custom'
        selectedCourseIds.value = [...parsedScope.courseIds]
        selectedTagIds.value = [...parsedScope.tagIds]
      }
      chunkSize.value = profile.chunk_size
      chunkOverlap.value = profile.chunk_overlap
    } else {
      const firstProvider = cloudProviders.value.find((item) => item.id === props.preferredProviderId)
        ?? cloudProviders.value[0]
      providerId.value = firstProvider?.id ?? ''
      model.value = firstProvider?.model ?? ''
      scopeMode.value = 'all'
      selectedCourseIds.value = []
      selectedTagIds.value = []
      chunkSize.value = props.defaultChunkSize
      chunkOverlap.value = props.defaultChunkOverlap
    }
    advancedOpen.value = false
    errorMessage.value = ''
    errorGuidance.value = ''
    submitting.value = false
    void nextTick(() => labelInput.value?.focus())
  },
)

function selectProvider(id: string): void {
  providerId.value = id
  if (isEditing.value) return
  const provider = selectedProvider.value
  if (provider) model.value = provider.model
}

function toggleId(list: string[], id: string, checked: boolean): string[] {
  return checked ? Array.from(new Set([...list, id])) : list.filter((item) => item !== id)
}

function validateCreateParams(): { size: number; overlap: number } | null {
  const size = Number(chunkSize.value)
  const overlap = Number(chunkOverlap.value)
  if (chunkSize.value === '' || !Number.isInteger(size) || size < 100 || size > 2000) {
    errorMessage.value = '分块大小必须是 100 到 2000 之间的整数'
    return null
  }
  if (chunkOverlap.value === '' || !Number.isInteger(overlap) || overlap < 0) {
    errorMessage.value = '分块重叠必须是大于等于 0 的整数'
    return null
  }
  if (overlap >= size) {
    errorMessage.value = '分块重叠必须小于分块大小'
    return null
  }
  return { size, overlap }
}

async function submit(): Promise<void> {
  if (submitting.value) return

  const trimmedLabel = label.value.trim()
  if (!trimmedLabel) {
    errorMessage.value = '请输入云端配置名称'
    return
  }
  if (!isEditing.value) {
    if (prereqMessage.value) {
      errorMessage.value = prereqMessage.value
      return
    }
    if (!model.value.trim()) {
      errorMessage.value = '请输入嵌入模型名称'
      return
    }
  }
  if (scopeMode.value === 'custom' && selectedCourseIds.value.length === 0 && selectedTagIds.value.length === 0) {
    errorMessage.value = '指定范围时请至少选择一门课程或一个标签'
    return
  }

  errorMessage.value = ''
  errorGuidance.value = ''
  let chunkParams: { size: number; overlap: number } | null = null
  if (!isEditing.value) {
    chunkParams = validateCreateParams()
    if (!chunkParams) return
  }

  submitting.value = true
  const allowedCourseIds = scopeMode.value === 'custom' ? [...selectedCourseIds.value] : []
  const allowedTagIds = scopeMode.value === 'custom' ? [...selectedTagIds.value] : []

  try {
    const saved = props.profile
      ? await ragApi.updateEmbeddingProfile({
          profileId: props.profile.id,
          label: trimmedLabel,
          allowedCourseIds,
          allowedTagIds,
        })
      : await ragApi.createEmbeddingProfile({
          label: trimmedLabel,
          providerId: providerId.value,
          model: model.value.trim(),
          chunkSize: chunkParams?.size ?? null,
          chunkOverlap: chunkParams?.overlap ?? null,
          allowedCourseIds,
          allowedTagIds,
        })
    emit('saved', saved)
    emit('close')
  } catch (error) {
    const parsed = parseRagError(error)
    errorMessage.value = parsed.message
    errorGuidance.value = getRagErrorGuidance(parsed.code)
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="620" @close="emit('close')">
    <form id="cloud-profile-form" class="form-stack cloud-form" @submit.prevent="submit">
      <label class="field">
        <span class="field__label">配置名称</span>
        <input
          ref="labelInput"
          v-model="label"
          class="input"
          type="text"
          maxlength="60"
          placeholder="例如：云端索引（课程 A）"
          :disabled="submitting"
        />
      </label>

      <div v-if="isEditing" class="readonly-box">
        <div>
          <span>提供方</span>
          <strong>{{ selectedProvider?.label ?? profile?.provider_id }}</strong>
        </div>
        <div>
          <span>模型 / 维度</span>
          <strong>{{ profile?.model }} · {{ profile?.dim }} 维</strong>
        </div>
      </div>

      <template v-else>
        <div class="two-column">
          <label class="field">
            <span class="field__label">云端提供方</span>
            <FilterSelect
              :model-value="providerId"
              class="select"
              :disabled="submitting || cloudProviders.length === 0"
              @update:model-value="selectProvider"
            >
              <option v-if="cloudProviders.length === 0" value="">暂无云端提供方</option>
              <option v-for="provider in cloudProviders" :key="provider.id" :value="provider.id">
                {{ provider.label }}{{ provider.has_api_key ? '' : '（未设置 API Key）' }}
              </option>
            </FilterSelect>
          </label>
          <label class="field">
            <span class="field__label">嵌入模型</span>
            <input
              v-model="model"
              class="input"
              type="text"
              placeholder="默认使用提供方模型"
              autocomplete="off"
              :disabled="submitting"
            />
          </label>
        </div>

        <p v-if="prereqMessage" class="guide-box guide-box--warning" role="status">
          <AppIcon name="alert" :size="15" />
          <span>{{ prereqMessage }}</span>
        </p>
      </template>

      <div class="scope-section">
        <span class="field__label">允许出网范围</span>
        <div class="scope-mode-grid" role="radiogroup" aria-label="允许出网范围">
          <button
            type="button"
            class="scope-mode-option"
            :class="{ 'is-selected': scopeMode === 'all' }"
            role="radio"
            :aria-checked="scopeMode === 'all'"
            :disabled="submitting"
            @click="scopeMode = 'all'"
          >
            <strong>全部允许出网内容</strong>
            <small>除「仅本地」课程 / 标签外，全部课程、知识点与笔记</small>
          </button>
          <button
            type="button"
            class="scope-mode-option"
            :class="{ 'is-selected': scopeMode === 'custom' }"
            role="radio"
            :aria-checked="scopeMode === 'custom'"
            :disabled="submitting"
            @click="scopeMode = 'custom'"
          >
            <strong>指定课程与标签</strong>
            <small>仅上传所选课程或带所选标签的笔记</small>
          </button>
        </div>

        <div v-if="scopeMode === 'custom'" class="scope-pickers">
          <div class="picker-block">
            <div class="picker-head">
              <strong>课程</strong>
              <span>已选 {{ selectedCourseIds.length }} 门</span>
            </div>
            <div v-if="courses.length === 0" class="picker-empty">暂无课程</div>
            <div v-else class="check-grid">
              <label v-for="course in courses" :key="course.id" class="check-item">
                <input
                  type="checkbox"
                  :checked="selectedCourseIds.includes(course.id)"
                  :disabled="submitting"
                  @change="
                    selectedCourseIds = toggleId(
                      selectedCourseIds,
                      course.id,
                      ($event.target as HTMLInputElement).checked,
                    )
                  "
                />
                <span>{{ course.name }}</span>
              </label>
            </div>
          </div>

          <div class="picker-block">
            <div class="picker-head">
              <strong>标签</strong>
              <span>已选 {{ selectedTagIds.length }} 个</span>
            </div>
            <div v-if="tags.length === 0" class="picker-empty">暂无标签</div>
            <div v-else class="check-grid">
              <label v-for="tag in tags" :key="tag.id" class="check-item">
                <input
                  type="checkbox"
                  :checked="selectedTagIds.includes(tag.id)"
                  :disabled="submitting"
                  @change="
                    selectedTagIds = toggleId(
                      selectedTagIds,
                      tag.id,
                      ($event.target as HTMLInputElement).checked,
                    )
                  "
                />
                <span>{{ tag.name }}</span>
              </label>
            </div>
          </div>
        </div>
      </div>

      <p v-if="isEditing" class="guide-box">
        <AppIcon name="alert" :size="15" />
        <span>
          保存范围或标签变更后，后续云端查询会立即按新范围过滤，现有云端块中排除的内容会从本地库清理，云端索引将标记为待刷新；不会自动上传，请按需手动刷新。
          <template v-if="isBound">当前配置为绑定中的云端索引，编辑仅支持名称与允许范围。</template>
        </span>
      </p>

      <div v-if="!isEditing" class="advanced-section">
        <button
          type="button"
          class="advanced-toggle"
          :aria-expanded="advancedOpen"
          @click="advancedOpen = !advancedOpen"
        >
          <span class="advanced-chevron" :class="{ 'is-open': advancedOpen }">
            <AppIcon name="chevron-right" :size="14" />
          </span>
          <span>高级设置</span>
          <small>分块大小与重叠</small>
        </button>
        <div v-if="advancedOpen" class="advanced-body">
          <div class="chunk-grid">
            <label class="field">
              <span class="field__label">分块大小</span>
              <input
                v-model.number="chunkSize"
                class="input"
                type="number"
                min="100"
                max="2000"
                step="1"
                :disabled="submitting"
              />
            </label>
            <label class="field">
              <span class="field__label">分块重叠</span>
              <input
                v-model.number="chunkOverlap"
                class="input"
                type="number"
                min="0"
                step="1"
                :disabled="submitting"
              />
            </label>
          </div>
          <p class="advanced-note">创建时会调用云端嵌入接口探测维度；探测失败不会写入配置。</p>
        </div>
      </div>

      <p v-if="errorMessage" class="form-error" role="alert">
        <AppIcon name="alert" :size="15" />
        <span>{{ errorMessage }}</span>
      </p>
      <p v-if="errorGuidance" class="form-guidance">{{ errorGuidance }}</p>
    </form>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="submitting" @click="emit('close')">
        取消
      </button>
      <button
        type="submit"
        form="cloud-profile-form"
        class="primary-button"
        :disabled="submitting || !label.trim() || (!isEditing && Boolean(prereqMessage))"
      >
        {{ submitLabel }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.cloud-form {
  gap: 14px;
}

.two-column {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}

.readonly-box {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
  padding: 9px 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.readonly-box > div {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.readonly-box span {
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.readonly-box strong {
  font-size: 12px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.scope-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.scope-mode-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.scope-mode-option {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 9px 11px;
  text-align: left;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.scope-mode-option.is-selected {
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.scope-mode-option strong {
  font-size: 12px;
  font-weight: 600;
}

.scope-mode-option small {
  color: var(--color-text-muted);
  font-size: 10.5px;
  line-height: 1.5;
}

.scope-pickers {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.picker-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding: 9px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.picker-head {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
  font-size: 11.5px;
}

.picker-head span {
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.picker-empty {
  color: var(--color-text-muted);
  font-size: 11px;
}

.check-grid {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 150px;
  overflow-y: auto;
}

.check-item {
  display: flex;
  gap: 7px;
  align-items: flex-start;
  padding: 3px 2px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.5;
  cursor: pointer;
  overflow-wrap: anywhere;
}

.check-item input {
  flex: 0 0 auto;
  margin-top: 2px;
}

.guide-box {
  display: flex;
  gap: 7px;
  align-items: flex-start;
  padding: 8px 10px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.6;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  overflow-wrap: anywhere;
}

.guide-box--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border-color: transparent;
}

.advanced-section {
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.advanced-toggle {
  display: flex;
  gap: 7px;
  align-items: center;
  width: 100%;
  padding: 9px 11px;
  color: var(--color-text-secondary);
  font-size: 12px;
  text-align: left;
  background: var(--color-surface-soft);
  border: 0;
}

.advanced-toggle small {
  margin-left: auto;
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.advanced-chevron {
  display: grid;
  place-items: center;
  transition: transform var(--transition-fast);
}

.advanced-chevron.is-open {
  transform: rotate(90deg);
}

.advanced-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 11px;
  border-top: 1px solid var(--color-border);
}

.chunk-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.advanced-note {
  color: var(--color-text-muted);
  font-size: 10.5px;
  line-height: 1.55;
}

.form-error {
  display: flex;
  gap: 7px;
  align-items: flex-start;
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.form-guidance {
  padding: 7px 9px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

@media (max-width: 560px) {
  .two-column,
  .scope-mode-grid,
  .scope-pickers,
  .readonly-box {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
