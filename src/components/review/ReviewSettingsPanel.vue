<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { parseReviewError, reviewApi } from '@/services/review'
import { useReviewStore } from '@/stores/review'
import type { ReviewSettingsView } from '@/types/review'
import { formatDateTime } from '@/utils/format'
import {
  REVIEW_SETTINGS_DEFAULTS,
  REVIEW_SETTINGS_FIELD_ORDER,
  REVIEW_SETTINGS_FIELD_RULES,
  createReviewSettingsFormValues,
  getReviewModelVersionLabel,
  toUpdateReviewSettingsInput,
  validateReviewSettingsForm,
  type ReviewSettingsField,
  type ReviewSettingsFormValues,
} from '@/utils/review'

const review = useReviewStore()

const form = reactive<ReviewSettingsFormValues>({ ...REVIEW_SETTINGS_DEFAULTS })
const loadedSettings = ref<ReviewSettingsView | null>(null)
const isLoading = ref(false)
const isSaving = ref(false)
const errorMessage = ref<string | null>(null)
const notice = ref<string | null>(null)

let loadToken = 0

const validation = computed(() => validateReviewSettingsForm(form))
const isValid = computed(() => validation.value.valid)
const hasChanges = computed(() => {
  const settings = loadedSettings.value
  if (!settings) return false
  const saved = createReviewSettingsFormValues(settings)
  return REVIEW_SETTINGS_FIELD_ORDER.some((field) => {
    const current = form[field]
    const original = saved[field]
    return !Object.is(current, original)
  })
})
const retentionHint = computed(() => {
  if (!Number.isFinite(form.desiredRetention)) return '请输入 0.70 到 0.97 之间的小数'
  const percent = form.desiredRetention * 100
  return `当前约等于 ${percent.toFixed(0)}% 的期望保留率`
})

const FIELD_HINTS: Record<ReviewSettingsField, string> = {
  desiredRetention: '0.70–0.97，默认 0.90；数值越高，复习安排越频繁',
  dailyNewLimit: '0–100000 张，默认 20；设为 0 可暂停学习新卡',
  dailyReviewLimit: '0–100000 张，默认 200；设为 0 可暂停复习到期卡',
  dayCutoffHour: '0–23 时，默认 4；凌晨低于该小时计入前一天',
  againDelayMinutes: '1–180 分钟，默认 10；评分「忘记」后再次出现的间隔',
  maxIntervalDays: '1–36500 天，默认 36500；单次调度的最大间隔上限',
}

function applyFormFromSettings(settings: ReviewSettingsView): void {
  Object.assign(form, createReviewSettingsFormValues(settings))
}

async function loadSettings(): Promise<void> {
  const token = ++loadToken
  isLoading.value = true
  errorMessage.value = null
  try {
    const result = await reviewApi.getReviewSettings()
    if (token !== loadToken) return
    loadedSettings.value = result
    review.settings = result
    applyFormFromSettings(result)
  } catch (error) {
    if (token !== loadToken) return
    errorMessage.value = parseReviewError(error).message
  } finally {
    if (token === loadToken) {
      isLoading.value = false
    }
  }
}

function onFieldInput(field: ReviewSettingsField, event: Event): void {
  const input = event.target as HTMLInputElement
  const raw = input.value.trim()
  form[field] = raw === '' ? Number.NaN : Number(raw)
  notice.value = null
}

function restoreDefaults(): void {
  if (isSaving.value || isLoading.value) return
  Object.assign(form, { ...REVIEW_SETTINGS_DEFAULTS })
  errorMessage.value = null
  notice.value = '已填入默认值，点击「保存设置」后才会生效。'
}

async function saveSettings(): Promise<void> {
  if (isSaving.value || isLoading.value || !isValid.value) return
  isSaving.value = true
  errorMessage.value = null
  notice.value = null
  try {
    const updated = await reviewApi.updateReviewSettings(toUpdateReviewSettingsInput(form))
    loadedSettings.value = updated
    review.settings = updated
    applyFormFromSettings(updated)
    notice.value = '设置已保存，今日概览与复习队列已刷新。'
    await review.refreshAfterMutation()
  } catch (error) {
    errorMessage.value = parseReviewError(error).message
  } finally {
    isSaving.value = false
  }
}

onMounted(() => {
  void loadSettings()
})

onBeforeUnmount(() => {
  loadToken += 1
})
</script>

<template>
  <section class="settings-panel" aria-label="复习设置">
    <header class="settings-header">
      <div>
        <h2>复习设置</h2>
        <p>调整每日限额、日界线与 FSRS-7 调度参数；保存后立即影响后续队列与间隔计算。</p>
      </div>
      <button
        type="button"
        class="ghost-button settings-reload"
        :disabled="isLoading || isSaving"
        @click="loadSettings"
      >
        <span v-if="isLoading" class="spinner" />
        <AppIcon v-else name="refresh" :size="14" />
        {{ isLoading ? '加载中…' : '重新读取' }}
      </button>
    </header>

    <div v-if="notice" class="settings-notice" role="status">
      <AppIcon name="check" :size="15" />
      <span>{{ notice }}</span>
      <button type="button" class="settings-banner__dismiss" @click="notice = null">关闭</button>
    </div>

    <div v-if="errorMessage" class="settings-alert" role="alert">
      <AppIcon name="alert" :size="15" />
      <span class="settings-alert__text">{{ errorMessage }}</span>
      <button
        v-if="!loadedSettings"
        type="button"
        class="settings-alert__retry"
        :disabled="isLoading"
        @click="loadSettings"
      >
        重试
      </button>
    </div>

    <div v-if="isLoading && !loadedSettings" class="settings-state" role="status">
      <span class="spinner" />
      <span>正在读取复习设置…</span>
    </div>

    <div v-else-if="!loadedSettings" class="settings-state settings-state--block">
      <AppIcon name="settings" :size="22" />
      <p>暂时无法读取复习设置。</p>
      <button type="button" class="ghost-button" :disabled="isLoading" @click="loadSettings">
        重新读取
      </button>
    </div>

    <template v-else>
      <form class="settings-form" novalidate @submit.prevent="saveSettings">
        <div class="settings-grid">
          <div
            v-for="field in REVIEW_SETTINGS_FIELD_ORDER"
            :key="field"
            class="setting-field"
            :class="{ 'has-error': Boolean(validation.errors[field]) }"
          >
            <label :for="`review-setting-${field}`" class="setting-field__label">
              {{ REVIEW_SETTINGS_FIELD_RULES[field].label }}
            </label>
            <input
              :id="`review-setting-${field}`"
              class="setting-field__input"
              type="number"
              :step="REVIEW_SETTINGS_FIELD_RULES[field].integer ? 1 : 0.01"
              :min="REVIEW_SETTINGS_FIELD_RULES[field].min"
              :max="REVIEW_SETTINGS_FIELD_RULES[field].max"
              :value="Number.isFinite(form[field]) ? form[field] : ''"
              :disabled="isSaving || isLoading"
              :aria-invalid="Boolean(validation.errors[field])"
              :aria-describedby="`review-setting-${field}-hint`"
              @input="onFieldInput(field, $event)"
            />
            <p :id="`review-setting-${field}-hint`" class="setting-field__hint">
              {{ field === 'desiredRetention' ? `${FIELD_HINTS[field]}；${retentionHint}` : FIELD_HINTS[field] }}
            </p>
            <p v-if="validation.errors[field]" class="form-error setting-field__error" role="alert">
              {{ validation.errors[field] }}
            </p>
          </div>
        </div>

        <div v-if="validation.warnings.length" class="settings-warning" role="status">
          <AppIcon name="alert" :size="15" />
          <div>
            <p v-for="warning in validation.warnings" :key="warning">{{ warning }}</p>
          </div>
        </div>

        <div class="settings-actions">
          <div class="settings-actions__status">
            <span v-if="hasChanges" class="settings-dirty">有未保存的修改</span>
            <span v-else class="settings-saved-hint">当前表单与已保存设置一致</span>
          </div>
          <div class="settings-actions__buttons">
            <button
              type="button"
              class="ghost-button"
              :disabled="isSaving || isLoading"
              @click="restoreDefaults"
            >
              <AppIcon name="undo" :size="14" />
              恢复默认值
            </button>
            <button
              type="submit"
              class="primary-button"
              :disabled="isSaving || isLoading || !isValid"
            >
              <span v-if="isSaving" class="spinner" />
              <AppIcon v-else name="check" :size="15" />
              {{ isSaving ? '正在保存…' : '保存设置' }}
            </button>
          </div>
        </div>
      </form>

      <section class="model-card" aria-label="只读模型信息">
        <header class="model-card__head">
          <div>
            <h3>调度模型信息（只读）</h3>
            <p>模型版本与参数指纹用于校验历史复习日志的一致性。</p>
          </div>
        </header>
        <dl class="model-meta">
          <div class="model-meta__item">
            <dt>模型版本</dt>
            <dd>{{ getReviewModelVersionLabel(loadedSettings.model_version) }}</dd>
          </div>
          <div class="model-meta__item">
            <dt>参数来源</dt>
            <dd>
              {{ loadedSettings.uses_default_parameters ? '官方默认参数' : '自定义参数' }}
            </dd>
          </div>
          <div class="model-meta__item">
            <dt>设置更新时间</dt>
            <dd>{{ formatDateTime(loadedSettings.updated_at) }}</dd>
          </div>
          <div class="model-meta__item model-meta__item--wide">
            <dt>参数指纹（SHA-256）</dt>
            <dd class="model-hash">{{ loadedSettings.parameters_hash }}</dd>
          </div>
        </dl>
      </section>
    </template>
  </section>
</template>

<style scoped>
.settings-panel {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
  padding: 22px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
}

.settings-header {
  display: flex;
  flex-wrap: wrap;
  gap: 12px 16px;
  align-items: flex-start;
  justify-content: space-between;
}

.settings-header h2 {
  font-size: 17px;
  font-weight: 650;
  letter-spacing: -0.01em;
}

.settings-header p {
  max-width: 620px;
  margin-top: 4px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.settings-reload {
  flex: 0 0 auto;
  height: 32px;
  padding: 0 12px;
  font-size: 12px;
}

.settings-notice,
.settings-alert {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 10px 12px;
  font-size: 12px;
  border-radius: var(--radius-md);
}

.settings-notice {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
}

.settings-alert {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger);
}

.settings-notice > span,
.settings-alert__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.settings-alert__retry,
.settings-banner__dismiss {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 12px;
  background: none;
  border: none;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.settings-banner__dismiss {
  margin-left: auto;
}

.settings-alert__retry {
  font-weight: 600;
}

.settings-state {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: center;
  padding: 44px 16px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.settings-state--block {
  flex-direction: column;
  text-align: center;
}

.settings-form {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.settings-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 14px 16px;
}

.setting-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.setting-field__label {
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 600;
}

.setting-field__input {
  width: 100%;
  height: 36px;
  padding: 0 10px;
  color: var(--color-text);
  font-size: 13px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  transition:
    border-color var(--transition-fast),
    box-shadow var(--transition-fast);
}

.setting-field__input:focus {
  border-color: var(--color-accent);
  outline: none;
  box-shadow: 0 0 0 3px var(--color-accent-soft);
}

.setting-field.has-error .setting-field__input {
  border-color: var(--color-danger);
}

.setting-field__input:disabled {
  cursor: not-allowed;
  background: var(--color-surface-soft);
  opacity: 0.75;
}

.setting-field__hint {
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.setting-field__error {
  margin: 0;
  overflow-wrap: anywhere;
}

.settings-warning {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  padding: 10px 12px;
  color: var(--color-warning);
  font-size: 12px;
  line-height: 1.55;
  background: var(--color-warning-soft);
  border: 1px solid var(--color-warning-soft);
  border-radius: var(--radius-md);
}

.settings-warning svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.settings-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 10px 16px;
  align-items: center;
  justify-content: space-between;
  padding-top: 14px;
  border-top: 1px solid var(--color-border);
}

.settings-actions__status {
  font-size: 11.5px;
}

.settings-dirty {
  color: var(--color-warning);
  font-weight: 500;
}

.settings-saved-hint {
  color: var(--color-text-muted);
}

.settings-actions__buttons {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-left: auto;
}

.model-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.model-card__head h3 {
  font-size: 13.5px;
  font-weight: 600;
}

.model-card__head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.model-meta {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(160px, 100%), 1fr));
  gap: 10px 14px;
  margin: 0;
}

.model-meta__item {
  min-width: 0;
}

.model-meta__item--wide {
  grid-column: 1 / -1;
}

.model-meta dt {
  color: var(--color-text-muted);
  font-size: 11px;
}

.model-meta dd {
  margin: 3px 0 0;
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 500;
}

.model-hash {
  padding: 7px 9px;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 11px;
  font-weight: 400;
  line-height: 1.55;
  overflow-wrap: anywhere;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

@media (max-width: 700px) {
  .settings-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}

@media (max-width: 520px) {
  .settings-panel {
    padding: 16px;
  }

  .settings-actions__buttons {
    width: 100%;
    margin-left: 0;
  }

  .settings-actions__buttons .ghost-button,
  .settings-actions__buttons .primary-button {
    flex: 1 1 auto;
    justify-content: center;
  }
}
</style>
