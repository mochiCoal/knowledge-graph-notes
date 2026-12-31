<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import { cloudBackupApi, parseCloudBackupError, type CloudBackupErrorInfo } from '@/services/cloudBackup'
import type {
  CloudBackupConfigView,
  CloudBackupCredentialState,
  CloudBackupProgressEvent,
  CloudBackupSnapshotMeta,
  CloudRestoreResult,
} from '@/types/cloudBackup'
import {
  RESTORE_CONFIRM_MESSAGE,
  RESTORE_STAGE_STEPS,
  buildCloudBackupErrorDetails,
  buildOtherDeviceRestoreWarning,
  clampCloudBackupPercent,
  formatCloudBackupBytes,
  formatCloudBackupCountsSummary,
  formatCloudBackupPhase,
  formatCloudBackupRestoreSuccessMessage,
  formatCloudBackupTime,
  formatSnapshotDeviceLabel,
  getCloudBackupErrorGuide,
  isSnapshotSchemaIncompatible,
  sanitizeCloudBackupText,
} from '@/utils/cloudBackup'

const props = withDefaults(
  defineProps<{
    open: boolean
    config?: CloudBackupConfigView | null
    snapshot?: CloudBackupSnapshotMeta | null
    isOtherDevice?: boolean
    credentialState?: CloudBackupCredentialState | string | null
    progress?: CloudBackupProgressEvent | null
    flushSave?: () => Promise<boolean>
  }>(),
  {
    config: null,
    snapshot: null,
    isOtherDevice: false,
    credentialState: null,
    progress: null,
  },
)

const emit = defineEmits<{
  close: []
  restoreStart: []
  restoreFailed: [info: CloudBackupErrorInfo]
  restored: [result: CloudRestoreResult]
  checkCredentials: []
  chooseOther: []
}>()

type RestoreStage = 'confirm' | 'restoring' | 'success' | 'failed'

const stage = ref<RestoreStage>('confirm')
const passphrase = ref('')
const passphraseError = ref('')
const forcePassphraseInput = ref(false)
const errorInfo = ref<CloudBackupErrorInfo | null>(null)
const result = ref<CloudRestoreResult | null>(null)
const copied = ref(false)
const passphraseInput = ref<HTMLInputElement | null>(null)

let reloadTimer: number | null = null
let copiedTimer: number | null = null

const needsStoredPassphrase = computed(
  () =>
    Boolean(props.config && props.snapshot) &&
    (!props.config?.has_passphrase || props.credentialState === 'passphrase_missing'),
)
const passphraseRequired = computed(
  () => needsStoredPassphrase.value || forcePassphraseInput.value,
)
const schemaIncompatible = computed(() =>
  props.snapshot ? isSnapshotSchemaIncompatible(props.snapshot) : false,
)
const schemaGuidance = getCloudBackupErrorGuide('SNAPSHOT_INCOMPATIBLE').guidance
const otherDeviceWarning = computed(() => {
  if (!props.isOtherDevice || !props.snapshot) return ''
  return buildOtherDeviceRestoreWarning(formatSnapshotDeviceLabel(props.snapshot))
})
const title = computed(() => {
  if (stage.value === 'success') return '恢复完成'
  if (stage.value === 'failed') return '恢复失败'
  return '从云端快照恢复'
})
const locked = computed(() => stage.value === 'restoring' || stage.value === 'success')
const errorGuide = computed(() => getCloudBackupErrorGuide(errorInfo.value?.code ?? null))
const retryLabel = computed(() =>
  errorGuide.value.action === 'enterPassphrase'
    ? errorGuide.value.actionLabel || '重新输入口令'
    : '重试',
)
const retryNeedsPassphrase = computed(
  () => passphraseRequired.value || errorGuide.value.action === 'enterPassphrase',
)
const successMessage = computed(() =>
  result.value
    ? sanitizeCloudBackupText(formatCloudBackupRestoreSuccessMessage(result.value), 1400)
    : '',
)
const currentStageIndex = computed(() => {
  if (stage.value === 'success') return RESTORE_STAGE_STEPS.length
  const phase = props.progress?.phase
  if (phase === 'verify') return 1
  if (phase === 'decrypt') return 2
  if (phase === 'restore' || phase === 'restoring') return 3
  if (phase === 'rebuild' || phase === 'rebuilding') return 4
  return 0
})
const progressPercent = computed(() =>
  props.progress
    ? clampCloudBackupPercent(props.progress.processedBytes, props.progress.totalBytes)
    : 0,
)
const progressBytesText = computed(() => {
  const event = props.progress
  if (!event) return ''
  if (event.totalBytes > 0) {
    return `${formatCloudBackupBytes(event.processedBytes)} / ${formatCloudBackupBytes(event.totalBytes)}`
  }
  return event.processedBytes > 0 ? formatCloudBackupBytes(event.processedBytes) : ''
})
const progressMessageText = computed(() =>
  props.progress?.message ? sanitizeCloudBackupText(props.progress.message, 300) : '',
)
const phaseText = computed(() => formatCloudBackupPhase(props.progress?.phase ?? 'download'))

watch(
  () => props.open,
  (open) => {
    if (!open) {
      clearSensitive()
      clearCopiedTimer()
      return
    }
    resetState()
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  clearSensitive()
  clearCopiedTimer()
  if (reloadTimer !== null) {
    window.clearTimeout(reloadTimer)
    reloadTimer = null
  }
})

function resetState(): void {
  stage.value = 'confirm'
  passphrase.value = ''
  passphraseError.value = ''
  forcePassphraseInput.value = false
  errorInfo.value = null
  result.value = null
  copied.value = false
}

function clearSensitive(): void {
  passphrase.value = ''
  passphraseError.value = ''
}

function clearCopiedTimer(): void {
  if (copiedTimer !== null) {
    window.clearTimeout(copiedTimer)
    copiedTimer = null
  }
  copied.value = false
}

function stepState(index: number): 'done' | 'active' | 'pending' {
  if (stage.value === 'success') return 'done'
  if (stage.value !== 'restoring') return 'pending'
  if (index < currentStageIndex.value) return 'done'
  if (index === currentStageIndex.value) return 'active'
  return 'pending'
}

function requestClose(): void {
  if (locked.value) return
  clearSensitive()
  emit('close')
}

async function handleConfirm(): Promise<void> {
  if (stage.value === 'restoring' || schemaIncompatible.value) return
  const config = props.config
  const snapshot = props.snapshot
  if (!config || !snapshot) return

  const providedPassphrase = passphrase.value.trim()
  if (passphraseRequired.value && !providedPassphrase) {
    passphraseError.value = '请输入加密口令'
    void nextTick(() => passphraseInput.value?.focus())
    return
  }

  passphraseError.value = ''
  errorInfo.value = null
  stage.value = 'restoring'
  emit('restoreStart')

  let notesSaved = true
  try {
    if (props.flushSave) notesSaved = await props.flushSave()
  } catch {
    notesSaved = false
  }
  if (!notesSaved) {
    const info: CloudBackupErrorInfo = {
      code: null,
      message: '笔记保存失败，已取消恢复。请先处理笔记保存错误后再重试。',
    }
    errorInfo.value = info
    stage.value = 'failed'
    clearSensitive()
    emit('restoreFailed', info)
    return
  }

  try {
    const restored = await cloudBackupApi.restore(
      config.id,
      snapshot.id,
      passphraseRequired.value ? providedPassphrase : null,
    )
    result.value = restored
    stage.value = 'success'
    emit('restored', restored)
    reloadTimer = window.setTimeout(() => {
      reloadTimer = null
      window.location.reload()
    }, 1800)
  } catch (error) {
    const info = parseCloudBackupError(error)
    errorInfo.value = info
    stage.value = 'failed'
    emit('restoreFailed', info)
  } finally {
    clearSensitive()
  }
}

function handleRetry(): void {
  if (stage.value === 'restoring' || stage.value === 'success') return
  if (retryNeedsPassphrase.value) {
    forcePassphraseInput.value = true
    passphrase.value = ''
    passphraseError.value = ''
    stage.value = 'confirm'
    void nextTick(() => passphraseInput.value?.focus())
    return
  }
  void handleConfirm()
}

function handleCheckCredentials(): void {
  if (locked.value) return
  clearSensitive()
  emit('checkCredentials')
}

function handleChooseOther(): void {
  if (locked.value) return
  clearSensitive()
  emit('chooseOther')
}

async function copyErrorDetails(): Promise<void> {
  if (!errorInfo.value) return
  const text = buildCloudBackupErrorDetails(errorInfo.value.code, errorInfo.value.message)
  if (typeof navigator === 'undefined' || !navigator.clipboard) return
  try {
    await navigator.clipboard.writeText(text)
    copied.value = true
    if (copiedTimer !== null) window.clearTimeout(copiedTimer)
    copiedTimer = window.setTimeout(() => {
      copied.value = false
      copiedTimer = null
    }, 1800)
  } catch {
    copied.value = false
  }
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="560" @close="requestClose">
    <div class="restore-dialog">
      <template v-if="stage === 'confirm'">
        <div v-if="snapshot" class="restore-summary">
          <div class="summary-row">
            <span>来源设备</span>
            <strong>{{ formatSnapshotDeviceLabel(snapshot) }}</strong>
          </div>
          <div class="summary-row">
            <span>快照时间</span>
            <strong>{{ formatCloudBackupTime(snapshot.created_at) }}</strong>
          </div>
          <div class="summary-row">
            <span>快照大小</span>
            <strong>{{ formatCloudBackupBytes(snapshot.size_bytes) }}</strong>
          </div>
          <div class="summary-row">
            <span>数据量</span>
            <strong>{{ formatCloudBackupCountsSummary(snapshot.counts) }}</strong>
          </div>
          <div class="summary-row">
            <span>版本</span>
            <strong>应用 v{{ snapshot.app_version }} · schema {{ snapshot.schema_version }}</strong>
          </div>
        </div>

        <p class="confirm-text">{{ RESTORE_CONFIRM_MESSAGE }}</p>
        <p class="confirm-text">
          恢复前会先保存本机完整安全副本。新版快照会还原笔记图片，旧版快照可能只有图片链接。
          恢复会替换当前课程资料，未启用原件备份的快照不含课程资料。
        </p>

        <div v-if="schemaIncompatible" class="warning-box warning-box--danger" role="alert">
          <AppIcon name="alert" :size="16" />
          <div>
            <strong>快照来自更高版本应用</strong>
            <p>{{ schemaGuidance }}</p>
          </div>
        </div>

        <div v-if="otherDeviceWarning" class="warning-box" role="alert">
          <AppIcon name="alert" :size="16" />
          <div>
            <strong>其他设备快照</strong>
            <p>{{ otherDeviceWarning }}</p>
          </div>
        </div>

        <div v-if="passphraseRequired" class="field">
          <label class="field__label" for="cloud-backup-restore-passphrase">加密口令</label>
          <input
            id="cloud-backup-restore-passphrase"
            ref="passphraseInput"
            v-model="passphrase"
            class="input"
            type="password"
            autocomplete="off"
            placeholder="输入该快照的加密口令"
            @input="
              passphraseError = '';
              errorInfo = null
            "
          />
          <span class="field__hint">
            当前未记住口令或不匹配；口令仅用于本次恢复请求，不会保存、写入数据库或日志。
          </span>
          <p v-if="passphraseError" class="form-error" role="alert">{{ passphraseError }}</p>
        </div>

        <div v-if="errorInfo" class="small-error" role="alert">
          <AppIcon name="alert" :size="15" />
          <div>
            <strong>{{ errorGuide.title }}</strong>
            <p>{{ errorInfo.message }}</p>
            <small>{{ errorGuide.guidance }}</small>
          </div>
        </div>
      </template>

      <template v-else-if="stage === 'restoring'">
        <div class="restore-progress-head" role="status">
          <span class="spinner" />
          <div>
            <strong>正在恢复云端快照</strong>
            <p>请勿关闭应用或重复操作；恢复完成后会自动重新加载。</p>
          </div>
        </div>

        <ol class="stage-list" aria-label="恢复阶段">
          <li
            v-for="(step, index) in RESTORE_STAGE_STEPS"
            :key="step.key"
            class="stage-item"
            :class="`is-${stepState(index)}`"
          >
            <span class="stage-marker">
              <AppIcon v-if="stepState(index) === 'done'" name="check" :size="13" />
              <span v-else-if="stepState(index) === 'active'" class="spinner stage-spinner" />
              <span v-else>{{ index + 1 }}</span>
            </span>
            <span class="stage-label">{{ step.label }}</span>
          </li>
        </ol>

        <div class="progress-box">
          <div class="progress-head">
            <span>{{ phaseText }}</span>
            <span v-if="progressPercent > 0">{{ progressPercent }}%</span>
          </div>
          <div
            class="progress-track"
            role="progressbar"
            :aria-valuenow="progressPercent"
            aria-valuemin="0"
            aria-valuemax="100"
          >
            <div class="progress-fill" :style="{ width: `${progressPercent}%` }" />
          </div>
          <div class="progress-meta">
            <span>{{ progressMessageText || '正在处理…' }}</span>
            <span v-if="progressBytesText">{{ progressBytesText }}</span>
          </div>
        </div>

        <p class="restore-note">
          恢复期间已禁止重复恢复与编辑操作；数据将先从云端下载并校验完整性，再解密恢复并重建索引。
        </p>
      </template>

      <template v-else-if="stage === 'success' && result">
        <div class="success-head" role="status">
          <span class="success-icon">
            <AppIcon name="check" :size="20" />
          </span>
          <div>
            <strong>恢复完成</strong>
            <p>应用即将重新加载以读取恢复后的数据。</p>
          </div>
        </div>

        <p class="confirm-text">{{ successMessage }}</p>

        <div class="safety-path">
          <span>恢复前安全副本</span>
          <code>{{ result.safety_backup_path }}</code>
        </div>

        <p class="restore-note">正在重新加载…（约 2 秒）</p>
      </template>

      <template v-else-if="stage === 'failed' && errorInfo">
        <div class="failure-box" role="alert">
          <div class="failure-title">
            <AppIcon name="alert" :size="17" />
            <strong>{{ errorGuide.title }}</strong>
          </div>
          <p>{{ errorInfo.message }}</p>
          <p class="failure-guidance">{{ errorGuide.guidance }}</p>
          <button type="button" class="link-button" @click="copyErrorDetails">
            {{ copied ? '已复制错误详情' : '复制错误详情' }}
          </button>
        </div>

        <p class="restore-note">
          可重试、检查凭据或选择其他快照；本次恢复未覆盖当前本机数据库，错误详情已脱敏。
        </p>
      </template>
    </div>

    <template #footer>
      <template v-if="stage === 'confirm'">
        <button type="button" class="ghost-button" @click="requestClose">取消</button>
        <button
          type="button"
          class="primary-button"
          :disabled="!config || !snapshot || schemaIncompatible"
          @click="handleConfirm"
        >
          恢复并覆盖
        </button>
      </template>
      <template v-else-if="stage === 'restoring'">
        <button type="button" class="ghost-button" disabled>
          <span class="spinner footer-spinner" />
          恢复中…
        </button>
      </template>
      <template v-else-if="stage === 'success'">
        <button type="button" class="primary-button" disabled>正在重新加载…</button>
      </template>
      <template v-else-if="stage === 'failed'">
        <button type="button" class="ghost-button" @click="handleCheckCredentials">
          检查凭据
        </button>
        <button type="button" class="ghost-button" @click="handleChooseOther">
          选择其他快照
        </button>
        <button type="button" class="primary-button" @click="handleRetry">
          {{ retryLabel }}
        </button>
      </template>
    </template>
  </BaseModal>
</template>

<style scoped>
.restore-dialog {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.restore-summary {
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.summary-row {
  display: grid;
  grid-template-columns: minmax(76px, 0.6fr) minmax(0, 2.4fr);
  gap: 12px;
  padding: 8px 11px;
  border-top: 1px solid var(--color-border);
}

.summary-row:first-child {
  border-top: 0;
}

.summary-row span {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.summary-row strong {
  color: var(--color-text-secondary);
  font-size: 12px;
  font-weight: 500;
  overflow-wrap: anywhere;
}

.confirm-text {
  color: var(--color-text-secondary);
  font-size: 13px;
  line-height: 1.7;
  overflow-wrap: anywhere;
}

.warning-box,
.small-error {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  padding: 10px 11px;
  color: var(--color-warning);
  font-size: 12px;
  line-height: 1.6;
  background: var(--color-warning-soft);
  border: 1px solid var(--color-warning);
  border-radius: var(--radius-md);
}

.warning-box svg,
.small-error svg {
  flex: 0 0 auto;
  margin-top: 2px;
}

.warning-box strong,
.small-error strong {
  font-size: 12.5px;
}

.warning-box p,
.small-error p {
  margin-top: 2px;
  overflow-wrap: anywhere;
}

.warning-box--danger,
.small-error {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.small-error small {
  display: block;
  margin-top: 3px;
  font-size: 11.5px;
  line-height: 1.5;
}

.restore-progress-head,
.success-head {
  display: flex;
  gap: 10px;
  align-items: flex-start;
}

.restore-progress-head .spinner {
  margin-top: 2px;
}

.restore-progress-head strong,
.success-head strong {
  font-size: 13.5px;
  font-weight: 600;
}

.restore-progress-head p,
.success-head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.55;
}

.success-icon {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 34px;
  height: 34px;
  color: var(--color-success);
  background: var(--color-success-soft);
  border: 1px solid var(--color-success);
  border-radius: 50%;
}

.stage-list {
  display: flex;
  flex-direction: column;
  gap: 0;
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.stage-item {
  display: flex;
  gap: 9px;
  align-items: center;
  padding: 8px 11px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  border-top: 1px solid var(--color-border);
}

.stage-item:first-child {
  border-top: 0;
}

.stage-marker {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 20px;
  height: 20px;
  font-size: 10.5px;
  font-variant-numeric: tabular-nums;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 50%;
}

.stage-item.is-active {
  color: var(--color-text);
  font-weight: 500;
  background: var(--color-accent-soft);
}

.stage-item.is-active .stage-marker {
  color: var(--color-accent-strong);
  background: var(--color-surface);
  border-color: var(--color-accent-border);
}

.stage-item.is-done {
  color: var(--color-text-secondary);
}

.stage-item.is-done .stage-marker {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.stage-spinner {
  width: 11px;
  height: 11px;
  border-width: 1.5px;
}

.progress-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.progress-head,
.progress-meta {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: space-between;
  font-size: 11.5px;
  color: var(--color-text-secondary);
}

.progress-meta {
  color: var(--color-text-muted);
  font-size: 11px;
  overflow-wrap: anywhere;
}

.progress-track {
  height: 6px;
  overflow: hidden;
  background: var(--color-border);
  border-radius: 999px;
}

.progress-fill {
  height: 100%;
  background: var(--color-accent);
  border-radius: inherit;
  transition: width 180ms ease;
}

.restore-note {
  padding: 9px 11px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.6;
  background: var(--color-surface-soft);
  border-radius: var(--radius-sm);
}

.safety-path {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 9px 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.safety-path span {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.safety-path code {
  color: var(--color-text-secondary);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.failure-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 11px 12px;
  color: var(--color-danger);
  font-size: 12.5px;
  line-height: 1.65;
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger);
  border-radius: var(--radius-md);
}

.failure-title {
  display: flex;
  gap: 7px;
  align-items: center;
}

.failure-title strong {
  font-size: 13px;
}

.failure-box p {
  overflow-wrap: anywhere;
}

.failure-guidance {
  color: var(--color-text-secondary);
  font-size: 11.5px;
}

.link-button {
  align-self: flex-start;
  padding: 0;
  color: inherit;
  font-size: 11.5px;
  background: transparent;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.form-error {
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.5;
}

.footer-spinner {
  width: 13px;
  height: 13px;
  border-width: 1.5px;
}

@media (max-width: 520px) {
  .summary-row {
    grid-template-columns: minmax(0, 1fr);
    gap: 2px;
  }
}
</style>
