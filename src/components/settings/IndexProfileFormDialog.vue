<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import { parseRagError, ragApi } from '@/services/rag'
import type { EmbeddingProfileView } from '@/types/rag'
import { LOCAL_EMBEDDING_MODEL } from '@/utils/ragIndex'

const props = withDefaults(
  defineProps<{
    open: boolean
    profile?: EmbeddingProfileView | null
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
const chunkSize = ref<number | string>(400)
const chunkOverlap = ref<number | string>(50)
const advancedOpen = ref(false)
const errorMessage = ref('')
const submitting = ref(false)
const labelInput = ref<HTMLInputElement | null>(null)

const isEditing = computed(() => props.profile !== null)
const isActiveProfile = computed(() => props.profile?.is_active === true)
const title = computed(() => (isEditing.value ? '编辑索引配置' : '新建索引配置'))
const submitLabel = computed(() => {
  if (submitting.value) return isEditing.value ? '保存中…' : '创建中…'
  return isEditing.value ? '保存修改' : '创建配置'
})

watch(
  [() => props.open, () => props.profile?.id],
  ([open]) => {
    if (!open) return

    label.value = props.profile?.label ?? ''
    chunkSize.value = props.profile?.chunk_size ?? props.defaultChunkSize
    chunkOverlap.value = props.profile?.chunk_overlap ?? props.defaultChunkOverlap
    advancedOpen.value = false
    errorMessage.value = ''
    submitting.value = false
    void nextTick(() => labelInput.value?.focus())
  },
)

function validateParams(): { size: number; overlap: number } | null {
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
    errorMessage.value = '请输入索引配置名称'
    return
  }

  errorMessage.value = ''
  const params = validateParams()
  if (!params) return

  submitting.value = true

  try {
    const saved = props.profile
      ? await ragApi.updateEmbeddingProfile({
          profileId: props.profile.id,
          label: trimmedLabel,
          chunkSize: params.size,
          chunkOverlap: params.overlap,
        })
      : await ragApi.createEmbeddingProfile({
          label: trimmedLabel,
          model: LOCAL_EMBEDDING_MODEL.name,
          chunkSize: params.size,
          chunkOverlap: params.overlap,
        })

    emit('saved', saved)
    emit('close')
  } catch (error) {
    errorMessage.value = parseRagError(error).message
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="500" @close="emit('close')">
    <form id="index-profile-form" class="form-stack index-form" @submit.prevent="submit">
      <label class="field">
        <span class="field__label">配置名称</span>
        <input
          ref="labelInput"
          v-model="label"
          class="input"
          type="text"
          maxlength="60"
          placeholder="例如：本地默认索引"
          :disabled="submitting"
        />
      </label>

      <div class="field">
        <span class="field__label">嵌入模型</span>
        <div class="model-box">
          <strong>{{ LOCAL_EMBEDDING_MODEL.name }}</strong>
          <span>{{ LOCAL_EMBEDDING_MODEL.dim }} 维</span>
        </div>
        <span class="field__hint">第一期仅支持本地 ONNX 嵌入模型，模型文件在应用内离线加载。</span>
      </div>

      <div class="advanced-section">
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
          <p v-if="isActiveProfile" class="active-params-hint">
            当前生效索引请新建配置后切换
          </p>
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
                :disabled="submitting || isActiveProfile"
              />
              <span class="field__hint">100 到 2000 字符</span>
            </label>
            <label class="field">
              <span class="field__label">分块重叠</span>
              <input
                v-model.number="chunkOverlap"
                class="input"
                type="number"
                min="0"
                step="1"
                :disabled="submitting || isActiveProfile"
              />
              <span class="field__hint">需小于分块大小</span>
            </label>
          </div>
          <p class="advanced-note">
            新建时默认使用设置中的分块参数；修改非生效配置的分块参数后，需要重新构建索引。
          </p>
        </div>
      </div>

      <p v-if="errorMessage" class="form-error">{{ errorMessage }}</p>
    </form>

    <template #footer>
      <button type="button" class="ghost-button" @click="emit('close')">取消</button>
      <button
        type="submit"
        form="index-profile-form"
        class="primary-button"
        :disabled="submitting || !label.trim()"
      >
        {{ submitLabel }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.index-form {
  gap: 14px;
}

.model-box {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  padding: 8px 10px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.model-box strong {
  font-family: var(--font-mono);
  font-size: 12.5px;
  font-weight: 600;
}

.model-box span {
  color: var(--color-text-muted);
  font-size: 11.5px;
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
  font-size: 12.5px;
  text-align: left;
  background: var(--color-surface-soft);
  border: 0;
  transition: background-color var(--transition-fast);
}

.advanced-toggle:hover {
  background: var(--color-surface-hover);
}

.advanced-toggle small {
  margin-left: auto;
  color: var(--color-text-muted);
  font-size: 11px;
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
  gap: 10px;
  padding: 12px 11px;
  border-top: 1px solid var(--color-border);
}

.active-params-hint {
  padding: 7px 9px;
  color: var(--color-warning);
  font-size: 11.5px;
  line-height: 1.5;
  background: var(--color-warning-soft);
  border-radius: var(--radius-sm);
}

.chunk-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.advanced-note {
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.6;
}

@media (max-width: 460px) {
  .chunk-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
