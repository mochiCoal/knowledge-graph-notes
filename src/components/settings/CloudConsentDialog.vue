<script setup lang="ts">
import { computed, watch, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import type { CloudScopePreview } from '@/types/rag'
import {
  CONSENT_CHECKBOX_LABEL,
  buildConsentSummary,
  formatCloudPreviewLines,
} from '@/utils/ragRouting'

const props = withDefaults(
  defineProps<{
    open: boolean
    providerLabel: string
    baseUrl: string
    model: string
    scopeSummary: string
    preview: CloudScopePreview | null
    loadingPreview?: boolean
    previewError?: string
    busy?: boolean
    errorMessage?: string
    errorGuidance?: string
  }>(),
  {
    loadingPreview: false,
    previewError: '',
    busy: false,
    errorMessage: '',
    errorGuidance: '',
  },
)

const emit = defineEmits<{
  cancel: []
  confirm: []
}>()

const confirmed = ref(false)

watch(
  () => props.open,
  (open) => {
    if (open) confirmed.value = false
  },
)

const summary = computed(() =>
  buildConsentSummary({
    providerLabel: props.providerLabel,
    baseUrl: props.baseUrl,
    model: props.model,
    scopeSummary: props.scopeSummary,
    preview: props.preview,
  }),
)
const previewLines = computed(() =>
  props.preview ? formatCloudPreviewLines(props.preview) : null,
)
const canConfirm = computed(() => confirmed.value && !props.busy && !props.loadingPreview)
</script>

<template>
  <BaseModal :open="open" title="云端索引授权确认" :width="600" @close="emit('cancel')">
    <div class="consent-body">
      <div class="consent-fixed" role="note">{{ summary.fixedCopy }}</div>

      <dl class="consent-facts">
        <div>
          <dt>服务商</dt>
          <dd>{{ summary.providerLine.replace(/^服务商：/, '') }}</dd>
        </div>
        <div>
          <dt>嵌入模型</dt>
          <dd>{{ summary.modelLine.replace(/^嵌入模型：/, '') }}</dd>
        </div>
        <div>
          <dt>允许范围</dt>
          <dd>{{ scopeSummary }}</dd>
        </div>
      </dl>

      <div class="consent-preview">
        <h3>外发预览</h3>
        <div v-if="loadingPreview" class="preview-loading" role="status">
          <span class="spinner" />
          <span>正在统计预计外发内容…</span>
        </div>
        <template v-else-if="previewLines">
          <p>{{ previewLines.scopeLine }}</p>
          <p>{{ summary.uploadLine }}</p>
          <p>{{ summary.excludedLine }}</p>
        </template>
        <template v-else>
          <p>尚未创建云端配置，暂无法统计预计上传量；创建云端配置后可在设置页「外发预览」查看完整统计。</p>
          <p class="preview-note">
            授权后云端嵌入仍会发送所选范围内的笔记正文，请仅在确认服务商可信后继续。
          </p>
        </template>
        <p v-if="previewError" class="preview-error" role="alert">{{ previewError }}</p>
      </div>

      <p class="consent-scope-note">{{ summary.scopeLine }}</p>
      <p class="consent-scope-note">{{ summary.excludedLine }}</p>

      <label class="consent-check">
        <input v-model="confirmed" type="checkbox" :disabled="busy" />
        <span>{{ CONSENT_CHECKBOX_LABEL }}</span>
      </label>

      <p v-if="errorMessage" class="consent-error" role="alert">
        <AppIcon name="alert" :size="15" />
        <span>{{ errorMessage }}</span>
      </p>
      <p v-if="errorGuidance" class="consent-guidance">{{ errorGuidance }}</p>
    </div>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="busy" @click="emit('cancel')">
        取消
      </button>
      <button
        type="button"
        class="primary-button"
        :disabled="!canConfirm"
        @click="emit('confirm')"
      >
        {{ busy ? '正在写入授权…' : '确认授权' }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.consent-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.consent-fixed {
  padding: 11px 12px;
  color: var(--color-text);
  font-size: 13px;
  line-height: 1.7;
  background: var(--color-warning-soft);
  border-radius: var(--radius-sm);
  overflow-wrap: anywhere;
}

.consent-facts {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 8px;
  margin: 0;
}

.consent-facts > div {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding: 8px 10px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.consent-facts dt {
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.consent-facts dd {
  margin: 0;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.consent-preview {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 10px 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.consent-preview h3 {
  font-size: 12px;
  font-weight: 600;
  color: var(--color-text-secondary);
}

.consent-preview p {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.preview-note {
  color: var(--color-text-muted) !important;
}

.preview-error {
  color: var(--color-danger) !important;
}

.preview-loading {
  display: flex;
  gap: 8px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.consent-scope-note {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.consent-check {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  line-height: 1.55;
  cursor: pointer;
}

.consent-check input {
  flex: 0 0 auto;
  margin-top: 2px;
}

.consent-error {
  display: flex;
  gap: 7px;
  align-items: flex-start;
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.consent-guidance {
  padding: 7px 9px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}
</style>
