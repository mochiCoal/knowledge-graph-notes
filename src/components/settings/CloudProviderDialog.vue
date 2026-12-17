<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import { parseRagError, ragApi } from '@/services/rag'
import type { InferenceProvider } from '@/types/rag'
import { getRagErrorGuidance } from '@/utils/ragRouting'

const props = withDefaults(
  defineProps<{
    open: boolean
    provider?: InferenceProvider | null
  }>(),
  {
    provider: null,
  },
)

const emit = defineEmits<{
  close: []
  saved: [provider: InferenceProvider]
}>()

const label = ref('')
const baseUrl = ref('')
const model = ref('')
const timeoutMs = ref<number | string>(30000)
const apiKey = ref('')
const errorMessage = ref('')
const errorGuidance = ref('')
const submitting = ref(false)
const labelInput = ref<HTMLInputElement | null>(null)
const persistedProvider = ref<InferenceProvider | null>(null)

const isEditing = computed(() => props.provider !== null)
const title = computed(() => (isEditing.value ? '编辑云端服务提供方' : '新建云端服务提供方'))
const keyStatus = computed(() =>
  (persistedProvider.value ?? props.provider)?.has_api_key ? '已设置' : '未设置',
)
const submitLabel = computed(() => {
  if (submitting.value) return '保存中…'
  return isEditing.value ? '保存修改' : '创建提供方'
})

watch(
  [() => props.open, () => props.provider?.id],
  ([open]) => {
    if (!open) {
      apiKey.value = ''
      return
    }
    label.value = props.provider?.label ?? ''
    baseUrl.value = props.provider?.base_url ?? ''
    model.value = props.provider?.model ?? ''
    timeoutMs.value = props.provider?.timeout_ms ?? 30000
    apiKey.value = ''
    errorMessage.value = ''
    errorGuidance.value = ''
    submitting.value = false
    persistedProvider.value = null
    void nextTick(() => labelInput.value?.focus())
  },
)

function generateKeyRef(): string {
  const source = persistedProvider.value ?? props.provider
  if (source?.api_key_ref) return source.api_key_ref
  if (source) return `kgn:provider:${source.id}`
  const randomPart =
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(36).slice(2, 10)}`
  return `kgn:provider:${randomPart}`
}

function close(): void {
  apiKey.value = ''
  emit('close')
}

async function submit(): Promise<void> {
  if (submitting.value) return

  const trimmedLabel = label.value.trim()
  if (!trimmedLabel) {
    errorMessage.value = '请输入提供方名称'
    return
  }
  const trimmedBaseUrl = baseUrl.value.trim()
  if (!trimmedBaseUrl) {
    errorMessage.value = '请输入 Base URL，例如 https://api.example.com/v1'
    return
  }
  const trimmedModel = model.value.trim()
  if (!trimmedModel) {
    errorMessage.value = '请输入默认嵌入模型名称'
    return
  }
  const timeout = Number(timeoutMs.value)
  if (timeoutMs.value === '' || !Number.isInteger(timeout) || timeout <= 0) {
    errorMessage.value = '超时时间必须是正整数（毫秒）'
    return
  }

  errorMessage.value = ''
  errorGuidance.value = ''
  submitting.value = true
  const source = persistedProvider.value ?? props.provider
  const keyInput = apiKey.value.trim()

  try {
    let saved = await ragApi.upsertInferenceProvider({
      id: source?.id ?? null,
      kind: 'openai_compatible',
      label: trimmedLabel,
      baseUrl: trimmedBaseUrl,
      model: trimmedModel,
      apiKeyRef: generateKeyRef(),
      timeoutMs: timeout,
      capabilities: source?.capabilities ?? undefined,
    })
    persistedProvider.value = saved
    if (keyInput) {
      saved = await ragApi.setProviderApiKey(saved.id, keyInput)
      persistedProvider.value = saved
    }
    apiKey.value = ''
    emit('saved', saved)
    emit('close')
  } catch (error) {
    const parsed = parseRagError(error)
    errorMessage.value = parsed.message
    errorGuidance.value = getRagErrorGuidance(parsed.code)
  } finally {
    apiKey.value = ''
    submitting.value = false
  }
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="540" @close="close">
    <form id="cloud-provider-form" class="form-stack provider-form" @submit.prevent="submit">
      <label class="field">
        <span class="field__label">提供方名称</span>
        <input
          ref="labelInput"
          v-model="label"
          class="input"
          type="text"
          maxlength="60"
          placeholder="例如：云端 OpenAI 兼容服务"
          :disabled="submitting"
        />
      </label>

      <label class="field">
        <span class="field__label">Base URL</span>
        <input
          v-model="baseUrl"
          class="input"
          type="text"
          inputmode="url"
          placeholder="例如：https://api.example.com/v1"
          autocomplete="off"
          :disabled="submitting"
        />
        <span class="field__hint">需包含版本路径，例如 https://api.openai.com/v1。</span>
      </label>

      <div class="two-column">
        <label class="field">
          <span class="field__label">默认嵌入模型</span>
          <input
            v-model="model"
            class="input"
            type="text"
            placeholder="例如：text-embedding-3-small"
            autocomplete="off"
            :disabled="submitting"
          />
        </label>
        <label class="field">
          <span class="field__label">超时（毫秒）</span>
          <input
            v-model.number="timeoutMs"
            class="input"
            type="number"
            min="1"
            step="1"
            :disabled="submitting"
          />
        </label>
      </div>

      <label class="field">
        <span class="field__label">API Key</span>
        <input
          v-model="apiKey"
          class="input"
          type="password"
          autocomplete="off"
          placeholder="输入 API Key；保存后立即清空，不显示明文"
          :disabled="submitting"
        />
        <span class="field__hint">
          当前状态：{{ keyStatus }}。密钥仅写入系统凭据库，数据库只保存引用；已有密钥不会回显。
          <template v-if="isEditing">留空表示保持现有密钥不变。</template>
        </span>
      </label>

      <p v-if="errorMessage" class="form-error" role="alert">
        <AppIcon name="alert" :size="15" />
        <span>{{ errorMessage }}</span>
      </p>
      <p v-if="errorGuidance" class="form-guidance">{{ errorGuidance }}</p>
    </form>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="submitting" @click="close">
        取消
      </button>
      <button
        type="submit"
        form="cloud-provider-form"
        class="primary-button"
        :disabled="submitting || !label.trim() || !baseUrl.trim() || !model.trim()"
      >
        {{ submitLabel }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.provider-form {
  gap: 14px;
}

.two-column {
  display: grid;
  grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr);
  gap: 12px;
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

@media (max-width: 480px) {
  .two-column {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
