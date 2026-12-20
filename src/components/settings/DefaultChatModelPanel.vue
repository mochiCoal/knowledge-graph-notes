<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { parseRagError, ragApi } from '@/services/rag'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'
import { isChatProviderEligible } from '@/utils/assistant'

const loading = ref(true)
const loadError = ref('')
const error = ref('')
const notice = ref('')
const busy = ref(false)
const providers = ref<InferenceProvider[]>([])
const settings = ref<BackendSettingsView | null>(null)

const eligibleProviders = computed(() => providers.value.filter(isChatProviderEligible))
const configuredId = computed(() => settings.value?.chat.default_provider_id ?? null)
const selectedProvider = computed(
  () => eligibleProviders.value.find((item) => item.id === configuredId.value) ?? null,
)
const configuredAvailable = computed(
  () =>
    !configuredId.value ||
    eligibleProviders.value.some((item) => item.id === configuredId.value),
)

async function load() {
  loading.value = true
  loadError.value = ''
  try {
    const [providerList, view] = await Promise.all([
      ragApi.listInferenceProviders(),
      ragApi.getBackendSettings(),
    ])
    providers.value = providerList
    settings.value = view
  } catch (caught) {
    loadError.value = parseRagError(caught).message
  } finally {
    loading.value = false
  }
}

async function onSelect(event: Event) {
  if (busy.value) return
  const select = event.target as HTMLSelectElement
  const nextId = select.value || null
  error.value = ''
  notice.value = ''
  busy.value = true
  try {
    const updated = await ragApi.updateBackendSettings({
      chat: { default_provider_id: nextId },
    })
    if (settings.value) {
      settings.value = { ...settings.value, chat: updated.chat }
    }
    if (nextId) {
      const label =
        providers.value.find((item) => item.id === nextId)?.label ?? nextId
      notice.value = `已设置默认对话模型：${label}`
    } else {
      notice.value = '已清除默认对话模型'
    }
  } catch (caught) {
    error.value = parseRagError(caught).message
    select.value = configuredId.value ?? ''
  } finally {
    busy.value = false
  }
}

onMounted(() => {
  void load()
})
</script>

<template>
  <section class="chat-model-settings">
    <div class="chat-model-settings__head">
      <div class="chat-model-settings__title">
        <span class="chat-model-settings__icon">
          <AppIcon name="assistant" :size="16" />
        </span>
        <div>
          <h2>智能能力 · 默认对话模型</h2>
          <p>
            选择学习助手默认使用的对话模型；本地 Ollama 不离开本机，OpenAI 兼容服务受云端授权与开关约束。
          </p>
        </div>
      </div>
    </div>

    <div class="chat-model-settings__body">
      <div v-if="error" class="chat-model-alert" role="alert">
        <AppIcon name="alert" :size="16" />
        <span>{{ error }}</span>
        <button type="button" class="chat-model-alert__dismiss" @click="error = ''">关闭</button>
      </div>

      <div v-if="notice" class="chat-model-notice" role="status">
        <AppIcon name="check" :size="15" />
        <span>{{ notice }}</span>
        <button type="button" class="chat-model-alert__dismiss" @click="notice = ''">关闭</button>
      </div>

      <div v-if="loading" class="chat-model-state" role="status">
        <span class="spinner" />
        <span>正在读取对话模型设置…</span>
      </div>

      <div v-else-if="loadError" class="chat-model-state chat-model-state--error" role="alert">
        <AppIcon name="alert" :size="18" />
        <span>{{ loadError }}</span>
        <button type="button" class="ghost-button" @click="load">重新加载</button>
      </div>

      <template v-else-if="settings">
        <div class="chat-model-field">
          <div class="chat-model-field__label">
            <span>默认对话模型</span>
            <small v-if="selectedProvider">
              当前默认：{{ selectedProvider.label }} · {{ selectedProvider.model }}（{{
                selectedProvider.kind === 'ollama' ? '本地' : '云端'
              }}）
            </small>
            <small v-else-if="configuredId && !configuredAvailable" class="is-warning">
              当前默认对话模型已不可用（已停用或缺少对话能力），请重新选择。
            </small>
            <small v-else>
              未设置时：仅有一个可用模型会自动使用；多个可用模型需在对话页手动选择。
            </small>
          </div>

          <div class="chat-model-field__control">
            <select
              class="select chat-model-field__select"
              :value="configuredId ?? ''"
              :disabled="busy"
              aria-label="默认对话模型"
              @change="onSelect"
            >
              <option value="">未设置</option>
              <option
                v-for="provider in eligibleProviders"
                :key="provider.id"
                :value="provider.id"
              >
                {{ provider.label }} · {{ provider.model }}（{{
                  provider.kind === 'ollama' ? '本地' : '云端'
                }}）
              </option>
            </select>
            <span v-if="busy" class="spinner chat-model-field__spinner" aria-hidden="true" />
          </div>
        </div>

        <p v-if="eligibleProviders.length === 0" class="chat-model-empty">
          尚未配置可用的对话模型。请先在下方完成本地 Ollama 或云端服务配置。
        </p>

        <p class="chat-model-note">
          <AppIcon name="alert" :size="13" />
          <span>
            Ollama 为本地模型；OpenAI 兼容模型属于云端能力，发送前会校验云端授权、云端能力启用开关与
            API Key。对话记录仅保存在本地数据库。
          </span>
        </p>
      </template>
    </div>
  </section>
</template>

<style scoped>
.chat-model-settings {
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.chat-model-settings__head {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 22px 0;
}

.chat-model-settings__title {
  display: flex;
  gap: 11px;
  align-items: flex-start;
}

.chat-model-settings__icon {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 30px;
  height: 30px;
  margin-top: 1px;
  color: var(--color-text-secondary);
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 7px;
}

.chat-model-settings__head h2 {
  font-size: 14px;
  font-weight: 600;
}

.chat-model-settings__head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.6;
}

.chat-model-settings__body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 22px 20px;
}

.chat-model-alert,
.chat-model-notice {
  display: flex;
  gap: 9px;
  align-items: center;
  padding: 10px 12px;
  font-size: 12px;
  border-radius: var(--radius-sm);
}

.chat-model-alert {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.chat-model-notice {
  color: var(--color-success);
  background: var(--color-success-soft);
}

.chat-model-alert span,
.chat-model-notice span {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.chat-model-alert__dismiss {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 11.5px;
  cursor: pointer;
  background: transparent;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.chat-model-state {
  display: flex;
  gap: 9px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.chat-model-state--error {
  color: var(--color-danger);
}

.chat-model-state span {
  min-width: 0;
  overflow-wrap: anywhere;
}

.chat-model-state .ghost-button {
  margin-left: auto;
  height: 28px;
  font-size: 12px;
}

.chat-model-field {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  align-items: center;
  justify-content: space-between;
}

.chat-model-field__label {
  display: flex;
  flex: 1 1 260px;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.chat-model-field__label span {
  color: var(--color-text);
  font-size: 13.5px;
}

.chat-model-field__label small {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.chat-model-field__label small.is-warning {
  color: var(--color-warning);
}

.chat-model-field__control {
  display: flex;
  flex: 0 1 320px;
  gap: 8px;
  align-items: center;
  min-width: 0;
}

.chat-model-field__select {
  flex: 1;
  min-width: 0;
  width: 100%;
}

.chat-model-field__spinner {
  flex: 0 0 auto;
  width: 14px;
  height: 14px;
}

.chat-model-empty {
  margin: 0;
  padding: 9px 11px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.6;
  background: var(--color-surface-soft);
  border-radius: var(--radius-sm);
}

.chat-model-note {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  margin: 0;
  padding: 9px 11px;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.6;
  background: var(--color-surface-soft);
  border-radius: var(--radius-sm);
}

.chat-model-note svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

@media (max-width: 600px) {
  .chat-model-field {
    align-items: stretch;
  }

  .chat-model-field__control {
    flex-basis: 100%;
  }
}
</style>
