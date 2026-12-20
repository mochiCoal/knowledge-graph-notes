<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import CloudBackupConfigDialog from '@/components/settings/CloudBackupConfigDialog.vue'
import CloudBackupRestoreDialog from '@/components/settings/CloudBackupRestoreDialog.vue'
import CloudBackupSnapshotDialog from '@/components/settings/CloudBackupSnapshotDialog.vue'
import {
  cloudBackupApi,
  listenCloudBackupFinished,
  listenCloudBackupProgress,
  listenCloudBackupStatus,
  parseCloudBackupError,
  type CloudBackupErrorInfo,
} from '@/services/cloudBackup'
import { useNotesStore } from '@/stores/notes'
import type {
  CloudBackupConfigView,
  CloudBackupFinishedEvent,
  CloudBackupProgressEvent,
  CloudBackupSnapshotMeta,
  CloudBackupStatusEvent,
  CloudBackupStatusSnapshot,
  RemoteCloudBackupDevice,
} from '@/types/cloudBackup'
import {
  CONFIG_DELETE_CONFIRM_MESSAGE,
  PASSPHRASE_MIN_LENGTH,
  PAUSE_BACKUP_CONFIRM_MESSAGE,
  UNCONFIGURED_PRIVACY_NOTE,
  buildCloudBackupErrorDetails,
  clampCloudBackupPercent,
  configViewToSaveInput,
  deriveCloudBackupPanelState,
  formatCloudBackupBytes,
  formatCloudBackupCredentialState,
  formatCloudBackupDuration,
  formatCloudBackupInterval,
  formatCloudBackupPhase,
  formatCloudBackupProvider,
  formatCloudBackupRunStatus,
  formatCloudBackupRunTrigger,
  formatCloudBackupTime,
  formatRetentionPolicy,
  getCloudBackupErrorGuide,
  getEnableBackupConfirmMessage,
  getCloudBackupPanelPresentation,
  sanitizeCloudBackupText,
} from '@/utils/cloudBackup'

interface SnapshotRestoreSelection {
  snapshot: CloudBackupSnapshotMeta
  device: RemoteCloudBackupDevice
  isOtherDevice: boolean
}

type ConfirmAction = 'enable' | 'pause' | 'delete'
type ActionBusy = 'backup' | 'cancel' | 'enable' | 'pause' | 'delete' | null

const notesStore = useNotesStore()

const config = ref<CloudBackupConfigView | null>(null)
const status = ref<CloudBackupStatusSnapshot | null>(null)
const loading = ref(true)
const refreshing = ref(false)
const loadError = ref<CloudBackupErrorInfo | null>(null)
const actionError = ref<CloudBackupErrorInfo | null>(null)
const notice = ref('')

const progress = ref<CloudBackupProgressEvent | null>(null)
const snapshotCount = ref<number | null>(null)
const snapshotLoading = ref(false)
const actionBusy = ref<ActionBusy>(null)

const configOpen = ref(false)
const snapshotOpen = ref(false)
const restoreOpen = ref(false)
const restoreTarget = ref<SnapshotRestoreSelection | null>(null)
const restoring = ref(false)
const restoreProgress = ref<CloudBackupProgressEvent | null>(null)

const confirmAction = ref<ConfirmAction | null>(null)
const passphrasePromptOpen = ref(false)
const forceManualPassphrase = ref(false)
const manualPassphrase = ref('')
const manualPassphraseError = ref('')
const manualPassphraseInput = ref<HTMLInputElement | null>(null)

const copiedError = ref(false)
let copiedTimer: number | null = null
let disposed = false
let unlisteners: UnlistenFn[] = []
let loadToken = 0
let snapshotToken = 0

const credentialState = computed(() => status.value?.credential_state ?? 'ok')
const credentialStateText = computed(() => formatCloudBackupCredentialState(credentialState.value))
const activeTask = computed(() => status.value?.active_task ?? null)

const panelState = computed(() =>
  deriveCloudBackupPanelState({
    configured: config.value !== null,
    enabled: config.value?.enabled ?? false,
    credentialState: credentialState.value,
    activeTaskKind: activeTask.value?.kind ?? null,
    restoring: restoring.value,
    lastError: status.value?.last_error ?? null,
  }),
)
const presentation = computed(() => getCloudBackupPanelPresentation(panelState.value))
const isBusy = computed(
  () =>
    loading.value ||
    actionBusy.value !== null ||
    panelState.value === 'running' ||
    panelState.value === 'restoring',
)

const lastErrorInfo = computed(() =>
  status.value?.last_error?.trim() ? parseCloudBackupError(status.value.last_error) : null,
)
const lastErrorGuide = computed(() =>
  lastErrorInfo.value ? getCloudBackupErrorGuide(lastErrorInfo.value.code) : null,
)
const lastErrorActionVisible = computed(() => {
  const action = lastErrorGuide.value?.action
  return (
    action === 'openSettings' ||
    action === 'checkCredentials' ||
    action === 'retry' ||
    action === 'refreshSnapshots' ||
    action === 'cleanupSnapshots' ||
    action === 'chooseSnapshot' ||
    action === 'enterPassphrase'
  )
})

const loadErrorGuide = computed(() =>
  loadError.value ? getCloudBackupErrorGuide(loadError.value.code) : null,
)
const actionErrorGuide = computed(() =>
  actionError.value ? getCloudBackupErrorGuide(actionError.value.code) : null,
)
const showActionError = computed(() => {
  const info = actionError.value
  if (!info) return false
  if (panelState.value === 'failed' && lastErrorInfo.value) {
    if (lastErrorInfo.value.code === info.code && lastErrorInfo.value.message === info.message) {
      return false
    }
  }
  return true
})

const endpointDisplay = computed(() =>
  config.value ? sanitizeCloudBackupText(config.value.endpoint, 400) : '',
)
const privacyNote = computed(() =>
  config.value?.provider === 'webdav'
    ? UNCONFIGURED_PRIVACY_NOTE
    : '云端备份采用加密快照方式，默认不包含检索索引；加密口令只保存在本机系统凭据库，不会上传到云端或写入数据库。',
)
const remotePathDisplay = computed(() =>
  config.value?.remote_path ? sanitizeCloudBackupText(config.value.remote_path, 200) : '',
)
const nextRunText = computed(() => {
  if (!config.value?.enabled) return '自动备份已暂停'
  if (panelState.value === 'running') return '备份进行中'
  const nextRun = status.value?.next_run_at ?? status.value?.status?.next_run_at ?? null
  if (nextRun) return formatCloudBackupTime(nextRun)
  return '等待计划调度'
})
const snapshotCountText = computed(() => {
  if (snapshotLoading.value) return '读取中…'
  if (snapshotCount.value === null) return '—'
  return `${snapshotCount.value} 份`
})
const canManualBackup = computed(
  () => Boolean(config.value) && !isBusy.value && credentialState.value !== 'password_missing',
)
const cancelDisabled = computed(
  () => actionBusy.value !== null || !activeTask.value?.cancellable || !activeTask.value?.run_id,
)

const backupPercent = computed(() =>
  progress.value
    ? clampCloudBackupPercent(progress.value.processedBytes, progress.value.totalBytes)
    : 0,
)
const backupPhaseText = computed(() => {
  if (progress.value?.phase) return formatCloudBackupPhase(progress.value.phase)
  if (activeTask.value?.phase) return formatCloudBackupPhase(activeTask.value.phase)
  return '准备中'
})
const backupMessageText = computed(() =>
  progress.value?.message ? sanitizeCloudBackupText(progress.value.message, 300) : '',
)
const backupBytesText = computed(() => {
  const event = progress.value
  if (!event) return ''
  if (event.totalBytes > 0) {
    return `${formatCloudBackupBytes(event.processedBytes)} / ${formatCloudBackupBytes(event.totalBytes)}`
  }
  return event.processedBytes > 0 ? formatCloudBackupBytes(event.processedBytes) : ''
})
const restoreProgressMessage = computed(() =>
  restoreProgress.value?.message ? sanitizeCloudBackupText(restoreProgress.value.message, 300) : '',
)
const recentRuns = computed(() => (status.value?.recent_runs ?? []).slice(0, 5))

const confirmOpen = computed(() => confirmAction.value !== null)
const confirmTitle = computed(() => {
  if (confirmAction.value === 'enable') return '启用自动备份'
  if (confirmAction.value === 'pause') return '暂停自动备份'
  if (confirmAction.value === 'delete') return '删除云端备份配置'
  return ''
})
const confirmMessage = computed(() => {
  if (confirmAction.value === 'enable') return getEnableBackupConfirmMessage(config.value?.provider)
  if (confirmAction.value === 'pause') return PAUSE_BACKUP_CONFIRM_MESSAGE
  if (confirmAction.value === 'delete') return CONFIG_DELETE_CONFIRM_MESSAGE
  return ''
})
const confirmText = computed(() => {
  if (confirmAction.value === 'enable') return '启用自动备份'
  if (confirmAction.value === 'pause') return '暂停自动备份'
  if (confirmAction.value === 'delete') return '删除配置'
  return '确定'
})
const confirmTone = computed<'primary' | 'danger'>(() =>
  confirmAction.value === 'delete' ? 'danger' : 'primary',
)
const confirmBusy = computed(
  () => confirmAction.value !== null && actionBusy.value === confirmAction.value,
)
const manualPromptText = computed(() => {
  if (
    forceManualPassphrase.value &&
    config.value?.has_passphrase &&
    credentialState.value === 'ok'
  ) {
    return '上次备份提示加密口令无效或缺失。请输入本次立即备份使用的临时口令，口令不会保存、写入数据库或日志。'
  }
  return '当前未记住有效的加密口令。请输入本次立即备份使用的临时口令，口令不会保存、写入数据库或日志。'
})

onMounted(() => {
  void loadAll()
  void subscribeEvents()
})

onBeforeUnmount(() => {
  disposed = true
  for (const unlisten of unlisteners) safeUnlisten(unlisten)
  unlisteners = []
  clearManualPassphrase()
  if (copiedTimer !== null) {
    window.clearTimeout(copiedTimer)
    copiedTimer = null
  }
})

function safeUnlisten(unlisten: UnlistenFn): void {
  try {
    unlisten()
  } catch {
    // 忽略卸载时的监听取消异常
  }
}

async function subscribeEvents(): Promise<void> {
  const results = await Promise.allSettled([
    listenCloudBackupProgress(handleProgressEvent),
    listenCloudBackupFinished(handleFinishedEvent),
    listenCloudBackupStatus(handleStatusEvent),
  ])
  const active: UnlistenFn[] = []
  for (const result of results) {
    if (result.status === 'fulfilled') active.push(result.value)
  }
  if (disposed) {
    for (const unlisten of active) safeUnlisten(unlisten)
    return
  }
  unlisteners.push(...active)
}

async function loadAll(options: { silent?: boolean } = {}): Promise<void> {
  const token = ++loadToken
  const silent = options.silent ?? false
  if (silent) {
    refreshing.value = true
  } else {
    loading.value = true
  }
  loadError.value = null

  try {
    const [cfg, statusSnapshot] = await Promise.all([
      cloudBackupApi.getConfig(),
      cloudBackupApi.getStatus(),
    ])
    if (token !== loadToken) return

    const resolvedConfig = cfg ?? statusSnapshot.config ?? null
    config.value = resolvedConfig
    status.value = statusSnapshot
    if (resolvedConfig) {
      void loadSnapshotCount(resolvedConfig.id)
    } else {
      snapshotToken += 1
      snapshotCount.value = null
      snapshotLoading.value = false
    }
  } catch (error) {
    if (token !== loadToken) return
    loadError.value = parseCloudBackupError(error)
  } finally {
    if (token === loadToken) {
      loading.value = false
      refreshing.value = false
    }
  }
}

async function loadSnapshotCount(configId: string): Promise<void> {
  const token = ++snapshotToken
  snapshotLoading.value = true
  try {
    const remote = await cloudBackupApi.listRemote(configId)
    if (token !== snapshotToken) return
    snapshotCount.value = remote.devices.reduce(
      (sum, device) => sum + device.snapshots.length,
      0,
    )
  } catch {
    if (token === snapshotToken) snapshotCount.value = null
  } finally {
    if (token === snapshotToken) snapshotLoading.value = false
  }
}

function refreshAll(): void {
  if (loading.value || refreshing.value) return
  void loadAll({ silent: true })
}

function refreshAllSilent(): void {
  void loadAll({ silent: true })
}

function handleProgressEvent(event: CloudBackupProgressEvent): void {
  const current = config.value
  if (!current || event.configId !== current.id) return

  const restorePhase =
    event.phase === 'download' ||
    event.phase === 'downloading' ||
    event.phase === 'verify' ||
    event.phase === 'decrypt' ||
    event.phase === 'restore' ||
    event.phase === 'restoring' ||
    event.phase === 'rebuild' ||
    event.phase === 'rebuilding'

  if (restoring.value || restoreOpen.value || restorePhase) {
    restoreProgress.value = event
    return
  }
  progress.value = event
}

function handleFinishedEvent(event: CloudBackupFinishedEvent): void {
  const current = config.value
  if (!current || event.configId !== current.id) return

  progress.value = null
  if (event.status === 'succeeded') {
    const snapshotTime = event.snapshot ? formatCloudBackupTime(event.snapshot.created_at) : ''
    notice.value = snapshotTime ? `云端备份成功（快照时间 ${snapshotTime}）` : '云端备份已完成'
    actionError.value = null
  } else if (event.status === 'skipped') {
    notice.value = '数据未变化，已跳过本次备份'
    actionError.value = null
  } else if (event.status === 'cancelled') {
    notice.value = '已取消本次备份'
    actionError.value = null
  } else {
    notice.value = ''
    actionError.value = parseCloudBackupError(event.error ?? '云端备份失败，请稍后重试')
  }
  void loadAll({ silent: true })
}

function handleStatusEvent(event: CloudBackupStatusEvent): void {
  const current = config.value
  if (!current || event.configId !== current.id) return

  if (event.message) notice.value = sanitizeCloudBackupText(event.message, 300)
  if (status.value) {
    status.value = { ...status.value, credential_state: event.credentialState }
  }
  if (config.value && config.value.id === event.configId) {
    config.value = { ...config.value, enabled: event.enabled }
  }
  void loadAll({ silent: true })
}

function openConfig(): void {
  if (isBusy.value) return
  actionError.value = null
  configOpen.value = true
}

function handleConfigClose(): void {
  configOpen.value = false
}

function handleConfigSaved(saved: CloudBackupConfigView): void {
  configOpen.value = false
  config.value = saved
  actionError.value = null
  notice.value = '云端备份配置已保存'
  void loadAll({ silent: true })
}

function handleConfigRefresh(): void {
  refreshAllSilent()
}

function openSnapshots(): void {
  if (!config.value || isBusy.value) return
  snapshotOpen.value = true
}

function handleSnapshotClose(): void {
  snapshotOpen.value = false
}

function handleSnapshotCount(total: number): void {
  snapshotCount.value = total
  snapshotLoading.value = false
}

function handleSnapshotRestore(selection: SnapshotRestoreSelection): void {
  if (!config.value || isBusy.value) return
  snapshotOpen.value = false
  restoreTarget.value = selection
  restoreProgress.value = null
  restoreOpen.value = true
}

function handleRestoreStart(): void {
  restoring.value = true
  restoreProgress.value = null
  actionError.value = null
  notice.value = ''
}

function handleRestoreFailed(info: CloudBackupErrorInfo): void {
  restoring.value = false
  restoreProgress.value = null
  actionError.value = info
  void loadAll({ silent: true })
}

function handleRestored(): void {
  restoring.value = true
  restoreProgress.value = null
  actionError.value = null
}

function handleRestoreClose(): void {
  restoreOpen.value = false
  restoreTarget.value = null
  restoring.value = false
  restoreProgress.value = null
  void loadAll({ silent: true })
}

function handleRestoreCheckCredentials(): void {
  restoreOpen.value = false
  restoreTarget.value = null
  restoring.value = false
  restoreProgress.value = null
  configOpen.value = true
}

function handleRestoreChooseOther(): void {
  restoreOpen.value = false
  restoreTarget.value = null
  restoring.value = false
  restoreProgress.value = null
  snapshotOpen.value = true
}

async function flushNotesBeforeRestore(): Promise<boolean> {
  try {
    return await notesStore.flushSave()
  } catch {
    return false
  }
}

function requestManualBackup(): void {
  if (!config.value || isBusy.value) return
  actionError.value = null
  notice.value = ''
  if (credentialState.value === 'password_missing') {
    actionError.value = {
      code: 'CREDENTIAL_NOT_FOUND',
      message: 'WebDAV 密码缺失，请先在配置中重新设置密码后再备份。',
    }
    return
  }
  if (!config.value.has_passphrase || credentialState.value === 'passphrase_missing') {
    openManualPassphrasePrompt(false)
    return
  }
  void launchManualBackup(null)
}

function openManualPassphrasePrompt(force: boolean): void {
  if (!config.value || isBusy.value) return
  forceManualPassphrase.value = force
  manualPassphrase.value = ''
  manualPassphraseError.value = ''
  passphrasePromptOpen.value = true
  void nextTick(() => manualPassphraseInput.value?.focus())
}

function requestClosePassphrasePrompt(): void {
  if (actionBusy.value) return
  passphrasePromptOpen.value = false
  forceManualPassphrase.value = false
  clearManualPassphrase()
}

function clearManualPassphrase(): void {
  manualPassphrase.value = ''
  manualPassphraseError.value = ''
}

async function launchManualBackup(passphrase: string | null): Promise<boolean> {
  const current = config.value
  if (!current || actionBusy.value !== null) return false
  actionBusy.value = 'backup'
  actionError.value = null
  notice.value = ''
  try {
    await cloudBackupApi.runBackupNow(
      current.id,
      passphrase !== null ? { passphrase } : {},
    )
    passphrasePromptOpen.value = false
    forceManualPassphrase.value = false
    notice.value = '已开始云端备份'
    progress.value = null
    await loadAll({ silent: true })
    return true
  } catch (error) {
    actionError.value = parseCloudBackupError(error)
    return false
  } finally {
    clearManualPassphrase()
    actionBusy.value = null
  }
}

async function confirmManualPassphrase(): Promise<void> {
  if (!config.value || actionBusy.value !== null) return
  const provided = manualPassphrase.value.trim()
  if (!provided) {
    manualPassphraseError.value = '请输入加密口令'
    void nextTick(() => manualPassphraseInput.value?.focus())
    return
  }
  if (provided.length < PASSPHRASE_MIN_LENGTH) {
    manualPassphraseError.value = `加密口令至少需要 ${PASSPHRASE_MIN_LENGTH} 位`
    void nextTick(() => manualPassphraseInput.value?.focus())
    return
  }
  manualPassphrase.value = ''
  manualPassphraseError.value = ''
  const ok = await launchManualBackup(provided)
  if (!ok) {
    passphrasePromptOpen.value = false
    forceManualPassphrase.value = false
  }
}

async function cancelBackup(): Promise<void> {
  const runId = activeTask.value?.run_id
  if (!runId || actionBusy.value !== null) return
  actionBusy.value = 'cancel'
  actionError.value = null
  try {
    const result = await cloudBackupApi.cancel(runId)
    notice.value = result.cancelling ? '正在取消备份…' : '已请求取消备份'
    await loadAll({ silent: true })
  } catch (error) {
    actionError.value = parseCloudBackupError(error)
  } finally {
    actionBusy.value = null
  }
}

function requestEnable(): void {
  if (!config.value || isBusy.value || credentialState.value !== 'ok') return
  actionError.value = null
  confirmAction.value = 'enable'
}

function requestPause(): void {
  if (!config.value || isBusy.value) return
  actionError.value = null
  confirmAction.value = 'pause'
}

function requestDelete(): void {
  if (!config.value || isBusy.value) return
  actionError.value = null
  confirmAction.value = 'delete'
}

function cancelConfirm(): void {
  if (confirmBusy.value) return
  confirmAction.value = null
}

async function acceptConfirm(): Promise<void> {
  const action = confirmAction.value
  const current = config.value
  if (!action || !current || actionBusy.value !== null) return
  actionError.value = null

  if (action === 'delete') {
    actionBusy.value = 'delete'
    try {
      await cloudBackupApi.deleteConfig(current.id)
      confirmAction.value = null
      config.value = null
      status.value = null
      snapshotToken += 1
      snapshotCount.value = null
      snapshotLoading.value = false
      progress.value = null
      restoreProgress.value = null
      actionError.value = null
      notice.value = '已删除云端备份配置'
      void loadAll({ silent: true })
    } catch (error) {
      confirmAction.value = null
      actionError.value = parseCloudBackupError(error)
    } finally {
      actionBusy.value = null
    }
    return
  }

  const enabling = action === 'enable'
  if (enabling && credentialState.value !== 'ok') {
    confirmAction.value = null
    actionError.value = {
      code: 'CREDENTIAL_NOT_FOUND',
      message: '凭据尚未就绪，请先重新设置凭据后再启用自动备份。',
    }
    return
  }
  actionBusy.value = enabling ? 'enable' : 'pause'
  try {
    const saved = await cloudBackupApi.saveConfig(configViewToSaveInput(current, enabling))
    config.value = saved
    confirmAction.value = null
    notice.value = enabling ? '已启用自动备份' : '已暂停自动备份'
    await loadAll({ silent: true })
  } catch (error) {
    confirmAction.value = null
    actionError.value = parseCloudBackupError(error)
  } finally {
    actionBusy.value = null
  }
}

async function copyLastErrorDetails(): Promise<void> {
  const info = lastErrorInfo.value
  if (!info) return
  if (typeof navigator === 'undefined' || !navigator.clipboard) return
  const text = buildCloudBackupErrorDetails(info.code, info.message)
  try {
    await navigator.clipboard.writeText(text)
    copiedError.value = true
    if (copiedTimer !== null) window.clearTimeout(copiedTimer)
    copiedTimer = window.setTimeout(() => {
      copiedError.value = false
      copiedTimer = null
    }, 1800)
  } catch {
    copiedError.value = false
  }
}

function handleLastErrorAction(): void {
  const action = lastErrorGuide.value?.action
  if (!action) return
  if (action === 'openSettings' || action === 'checkCredentials') {
    openConfig()
  } else if (action === 'retry') {
    requestManualBackup()
  } else if (
    action === 'refreshSnapshots' ||
    action === 'cleanupSnapshots' ||
    action === 'chooseSnapshot'
  ) {
    openSnapshots()
  } else if (action === 'enterPassphrase') {
    openManualPassphrasePrompt(true)
  }
}

function runErrorText(error: string | null): string {
  if (!error) return ''
  return parseCloudBackupError(error).message
}
</script>

<template>
  <div class="cloud-backup-panel">
    <section class="cloud-card">
      <div class="cloud-card__head">
        <div class="cloud-card__title">
          <span class="cloud-card__icon">
            <AppIcon name="upload" :size="16" />
          </span>
          <div>
            <h2>云端备份</h2>
            <p>将加密的数据库快照上传至 WebDAV 或本地同步文件夹；所有远端请求由本机 Rust 端发起。</p>
          </div>
        </div>
        <div class="cloud-head__actions">
          <span
            v-if="!loading"
            class="status-badge"
            :class="`status-badge--${presentation.tone}`"
            role="status"
          >
            <span
              v-if="panelState === 'running' || panelState === 'restoring'"
              class="spinner status-badge__spinner"
            />
            {{ presentation.label }}
          </span>
          <button
            type="button"
            class="ghost-button cloud-small-button"
            :disabled="loading || refreshing"
            @click="refreshAll"
          >
            <AppIcon name="refresh" :size="14" />
            {{ refreshing ? '刷新中…' : '刷新' }}
          </button>
        </div>
      </div>

      <div v-if="loading" class="cloud-state" role="status">
        <span class="spinner" />
        <span>正在读取云端备份状态…</span>
      </div>

      <div
        v-else-if="!config && loadError && loadErrorGuide"
        class="cloud-state cloud-state--error"
        role="alert"
      >
        <AppIcon name="alert" :size="18" />
        <div class="cloud-state__copy">
          <strong>{{ loadErrorGuide.title }}</strong>
          <span>{{ loadError.message }}</span>
          <small>{{ loadErrorGuide.guidance }}</small>
        </div>
        <button type="button" class="ghost-button cloud-small-button" @click="refreshAll">
          重试
        </button>
      </div>

      <div v-else-if="!config" class="cloud-empty">
        <span class="cloud-empty__icon">
          <AppIcon name="upload" :size="20" />
        </span>
        <div class="cloud-empty__copy">
          <h3>尚未配置云端备份</h3>
          <p>{{ UNCONFIGURED_PRIVACY_NOTE }}</p>
        </div>
        <button type="button" class="primary-button" @click="openConfig">
          <AppIcon name="plus" :size="15" />
          配置云端备份
        </button>
      </div>

      <div v-else class="cloud-body">
        <div v-if="loadError && loadErrorGuide" class="inline-notice inline-notice--danger" role="alert">
          <AppIcon name="alert" :size="16" />
          <div class="inline-notice__content">
            <strong>{{ loadErrorGuide.title }}</strong>
            <span>{{ loadError.message }}</span>
            <small>{{ loadErrorGuide.guidance }}</small>
          </div>
          <button type="button" class="inline-notice__action" @click="refreshAll">
            重试
          </button>
        </div>

        <p v-if="notice" class="inline-notice inline-notice--success" role="status">
          <AppIcon name="check" :size="15" />
          <span>{{ notice }}</span>
          <button type="button" class="inline-notice__action" @click="notice = ''">关闭</button>
        </p>

        <div
          v-if="showActionError && actionError && actionErrorGuide"
          class="inline-notice inline-notice--danger"
          role="alert"
        >
          <AppIcon name="alert" :size="16" />
          <div class="inline-notice__content">
            <strong>{{ actionErrorGuide.title }}</strong>
            <span>{{ actionError.message }}</span>
            <small>{{ actionErrorGuide.guidance }}</small>
          </div>
          <button type="button" class="inline-notice__action" @click="actionError = null">
            关闭
          </button>
        </div>

        <div class="panel-overview">
          <div class="panel-overview__title">
            <strong>{{ config.label || '未命名配置' }}</strong>
            <span>{{ presentation.description }}</span>
          </div>
          <span class="provider-chip">{{ formatCloudBackupProvider(config.provider) }}</span>
        </div>

        <div
          v-if="panelState === 'credentialMissing'"
          class="inline-notice inline-notice--warning"
          role="alert"
        >
          <AppIcon name="alert" :size="16" />
          <div class="inline-notice__content">
            <strong>凭据缺失</strong>
            <span>{{ credentialStateText }}。凭据已从本机系统凭据库丢失或被清除，远端操作与自动备份已暂停。</span>
            <small>请在配置中重新填写对应凭据；口令缺失时也可临时输入口令立即备份。</small>
          </div>
          <button type="button" class="inline-notice__action" @click="openConfig">
            重新设置凭据
          </button>
        </div>

        <section
          v-if="panelState === 'running'"
          class="progress-card"
          role="status"
        >
          <div class="progress-card__top">
            <div class="progress-card__title">
              <span class="spinner" />
              <strong>正在备份</strong>
              <span class="progress-phase">{{ backupPhaseText }}</span>
            </div>
            <button
              type="button"
              class="ghost-button cloud-small-button"
              :disabled="cancelDisabled"
              @click="cancelBackup"
            >
              {{ actionBusy === 'cancel' ? '正在取消…' : '取消备份' }}
            </button>
          </div>
          <div
            class="progress-track"
            role="progressbar"
            :aria-valuenow="backupPercent"
            aria-valuemin="0"
            aria-valuemax="100"
          >
            <div class="progress-fill" :style="{ width: `${backupPercent}%` }" />
          </div>
          <div class="progress-meta">
            <span>{{ backupMessageText || presentation.description }}</span>
            <span v-if="backupPercent > 0">{{ backupPercent }}%</span>
            <span v-if="backupBytesText">{{ backupBytesText }}</span>
          </div>
        </section>

        <section
          v-if="panelState === 'restoring'"
          class="progress-card progress-card--restore"
          role="status"
        >
          <div class="progress-card__top">
            <div class="progress-card__title">
              <span class="spinner" />
              <strong>正在恢复云端快照</strong>
              <span v-if="restoreProgress" class="progress-phase">
                {{ formatCloudBackupPhase(restoreProgress.phase) }}
              </span>
            </div>
          </div>
          <p class="progress-note">
            {{ restoreProgressMessage || '恢复进行中，暂时禁止编辑与其他云端备份操作。' }}
          </p>
        </section>

        <section
          v-if="panelState === 'failed' && lastErrorInfo && lastErrorGuide"
          class="error-card"
          role="alert"
        >
          <div class="error-card__head">
            <AppIcon name="alert" :size="17" />
            <strong>{{ lastErrorGuide.title }}</strong>
          </div>
          <p class="error-card__message">{{ lastErrorInfo.message }}</p>
          <p class="error-card__guidance">{{ lastErrorGuide.guidance }}</p>
          <div class="error-card__actions">
            <button type="button" class="ghost-button cloud-small-button" @click="copyLastErrorDetails">
              {{ copiedError ? '已复制错误详情' : '复制错误详情' }}
            </button>
            <button
              v-if="lastErrorActionVisible"
              type="button"
              class="ghost-button cloud-small-button"
              :disabled="isBusy"
              @click="handleLastErrorAction"
            >
              {{ lastErrorGuide.actionLabel }}
            </button>
          </div>
        </section>

        <dl class="summary-grid">
          <div class="summary-cell">
            <dt>配置名称</dt>
            <dd>{{ config.label || '—' }}</dd>
          </div>
          <div class="summary-cell">
            <dt>服务类型</dt>
            <dd>{{ formatCloudBackupProvider(config.provider) }}</dd>
          </div>
          <div class="summary-cell summary-cell--wide">
            <dt>{{ config.provider === 'webdav' ? 'WebDAV 地址' : '同步文件夹' }}</dt>
            <dd class="mono">{{ endpointDisplay || '—' }}</dd>
          </div>
          <div v-if="remotePathDisplay" class="summary-cell summary-cell--wide">
            <dt>远端路径</dt>
            <dd class="mono">{{ remotePathDisplay }}</dd>
          </div>
          <div class="summary-cell">
            <dt>自动备份计划</dt>
            <dd>
              {{
                config.enabled
                  ? `每 ${formatCloudBackupInterval(config.interval_minutes)}`
                  : `已暂停（计划每 ${formatCloudBackupInterval(config.interval_minutes)}）`
              }}
            </dd>
          </div>
          <div class="summary-cell">
            <dt>下次计划</dt>
            <dd>{{ nextRunText }}</dd>
          </div>
          <div class="summary-cell">
            <dt>最近成功</dt>
            <dd>{{ formatCloudBackupTime(status?.status?.last_success_at) }}</dd>
          </div>
          <div class="summary-cell">
            <dt>最近尝试</dt>
            <dd>{{ formatCloudBackupTime(status?.status?.last_attempt_at) }}</dd>
          </div>
          <div class="summary-cell">
            <dt>凭据状态</dt>
            <dd :class="credentialState === 'ok' ? 'text-success' : 'text-warning'">
              {{ credentialStateText }}
            </dd>
          </div>
          <div class="summary-cell">
            <dt>快照数</dt>
            <dd>{{ snapshotCountText }}</dd>
          </div>
          <div class="summary-cell">
            <dt>保留策略</dt>
            <dd>{{ formatRetentionPolicy(config) }}</dd>
          </div>
          <div class="summary-cell">
            <dt>检索索引</dt>
            <dd>{{ config.include_rag_index ? '包含检索索引' : '不包含检索索引' }}</dd>
          </div>
          <div class="summary-cell">
            <dt>连接超时</dt>
            <dd>{{ formatCloudBackupDuration(config.timeout_ms) }}</dd>
          </div>
        </dl>

        <div class="cloud-actions">
          <button
            type="button"
            class="primary-button"
            :disabled="!canManualBackup"
            :title="
              credentialState === 'password_missing'
                ? '请先重新设置 WebDAV 密码'
                : isBusy && panelState !== 'running' && panelState !== 'restoring'
                  ? '当前有其他操作进行中'
                  : panelState === 'running' || panelState === 'restoring'
                    ? '当前有备份或恢复任务进行中'
                    : undefined
            "
            @click="requestManualBackup"
          >
            <AppIcon name="upload" :size="15" />
            {{ actionBusy === 'backup' ? '正在启动备份…' : '立即备份' }}
          </button>
          <button
            type="button"
            class="ghost-button"
            :disabled="isBusy"
            @click="openSnapshots"
          >
            <AppIcon name="database" :size="15" />
            快照列表
          </button>
          <button
            v-if="config.enabled"
            type="button"
            class="ghost-button"
            :disabled="isBusy"
            @click="requestPause"
          >
            <AppIcon name="clock" :size="15" />
            暂停自动备份
          </button>
          <button
            v-else
            type="button"
            class="ghost-button"
            :disabled="isBusy || credentialState !== 'ok'"
            :title="
              credentialState !== 'ok'
                ? '请先重新设置凭据后再启用自动备份'
                : isBusy
                  ? '当前有其他操作进行中'
                  : undefined
            "
            @click="requestEnable"
          >
            <AppIcon name="check" :size="15" />
            启用自动备份
          </button>
          <button
            type="button"
            class="ghost-button"
            :disabled="isBusy"
            @click="openConfig"
          >
            <AppIcon name="pencil" :size="14" />
            {{ credentialState === 'ok' ? '编辑配置' : '重新设置凭据' }}
          </button>
          <button
            type="button"
            class="ghost-button danger-ghost"
            :disabled="isBusy"
            @click="requestDelete"
          >
            <AppIcon name="trash" :size="14" />
            删除配置
          </button>
        </div>

        <p v-if="credentialState === 'password_missing'" class="action-hint">
          WebDAV 密码缺失，需先在配置中重新填写密码后才能立即备份或启用自动备份。
        </p>
        <p v-else-if="credentialState === 'passphrase_missing'" class="action-hint">
          尚未记住加密口令：可输入临时口令立即备份，但启用自动备份前需在配置中记住口令。
        </p>

        <p class="privacy-note">
          <AppIcon name="alert" :size="14" />
          <span>{{ privacyNote }}</span>
        </p>

        <section v-if="recentRuns.length > 0" class="runs-section">
          <h3>最近运行</h3>
          <ul class="run-list">
            <li v-for="run in recentRuns" :key="run.id" class="run-item">
              <div class="run-item__top">
                <span class="run-status" :class="`run-status--${run.status}`">
                  {{ formatCloudBackupRunStatus(run.status) }}
                </span>
                <span class="run-trigger">{{ formatCloudBackupRunTrigger(run.trigger) }}</span>
                <span class="run-time">{{ formatCloudBackupTime(run.started_at) }}</span>
              </div>
              <div class="run-item__meta">
                <span>耗时 {{ formatCloudBackupDuration(run.duration_ms) }}</span>
                <span v-if="run.size_bytes !== null">
                  大小 {{ formatCloudBackupBytes(run.size_bytes) }}
                </span>
                <span v-if="run.snapshot_id" class="run-snapshot">{{ run.snapshot_id }}</span>
              </div>
              <p v-if="run.error" class="run-error">{{ runErrorText(run.error) }}</p>
            </li>
          </ul>
        </section>
      </div>
    </section>

    <CloudBackupConfigDialog
      :open="configOpen"
      :config="config"
      :credential-state="credentialState"
      @close="handleConfigClose"
      @saved="handleConfigSaved"
      @refresh="handleConfigRefresh"
    />

    <CloudBackupSnapshotDialog
      :open="snapshotOpen"
      :config="config"
      :busy="isBusy"
      @close="handleSnapshotClose"
      @restore="handleSnapshotRestore"
      @count="handleSnapshotCount"
    />

    <CloudBackupRestoreDialog
      :open="restoreOpen"
      :config="config"
      :snapshot="restoreTarget?.snapshot ?? null"
      :is-other-device="restoreTarget?.isOtherDevice ?? false"
      :credential-state="credentialState"
      :progress="restoreProgress"
      :flush-save="flushNotesBeforeRestore"
      @close="handleRestoreClose"
      @restore-start="handleRestoreStart"
      @restore-failed="handleRestoreFailed"
      @restored="handleRestored"
      @check-credentials="handleRestoreCheckCredentials"
      @choose-other="handleRestoreChooseOther"
    />

    <BaseModal
      :open="passphrasePromptOpen"
      title="输入临时加密口令"
      :width="460"
      @close="requestClosePassphrasePrompt"
    >
      <form class="passphrase-form" @submit.prevent="confirmManualPassphrase">
        <p class="passphrase-form__text">{{ manualPromptText }}</p>
        <div class="field">
          <label class="field__label" for="cloud-backup-manual-passphrase">加密口令</label>
          <input
            id="cloud-backup-manual-passphrase"
            ref="manualPassphraseInput"
            v-model="manualPassphrase"
            class="input"
            type="password"
            autocomplete="off"
            placeholder="输入本次备份使用的加密口令"
            :disabled="actionBusy === 'backup'"
            @input="manualPassphraseError = ''"
          />
          <span class="field__hint">
            口令至少 {{ PASSPHRASE_MIN_LENGTH }} 位，仅用于本次立即备份请求，不会保存、写入数据库或日志。
          </span>
          <p v-if="manualPassphraseError" class="form-error" role="alert">
            {{ manualPassphraseError }}
          </p>
        </div>
      </form>
      <template #footer>
        <button
          type="button"
          class="ghost-button"
          :disabled="actionBusy === 'backup'"
          @click="requestClosePassphrasePrompt"
        >
          取消
        </button>
        <button
          type="button"
          class="primary-button"
          :disabled="actionBusy === 'backup'"
          @click="confirmManualPassphrase"
        >
          {{ actionBusy === 'backup' ? '正在启动…' : '开始备份' }}
        </button>
      </template>
    </BaseModal>

    <ConfirmDialog
      :open="confirmOpen"
      :title="confirmTitle"
      :message="confirmMessage"
      :confirm-text="confirmText"
      :confirm-tone="confirmTone"
      :busy="confirmBusy"
      @cancel="cancelConfirm"
      @confirm="acceptConfirm"
    />
  </div>
</template>

<style scoped>
.cloud-backup-panel {
  display: flex;
  flex-direction: column;
  gap: 20px;
  min-width: 0;
}

.cloud-card {
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.cloud-card__head {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: flex-start;
  justify-content: space-between;
  padding: 18px 22px 0;
}

.cloud-card__title {
  display: flex;
  flex: 1;
  gap: 11px;
  align-items: flex-start;
  min-width: 0;
}

.cloud-card__icon {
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

.cloud-card__title h2 {
  font-size: 14px;
  font-weight: 600;
}

.cloud-card__title p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.6;
}

.cloud-head__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.cloud-small-button {
  height: 28px;
  padding: 0 10px;
  font-size: 12px;
}

.status-badge {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  padding: 3px 9px;
  font-size: 11px;
  font-weight: 500;
  line-height: 1.6;
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.status-badge__spinner {
  width: 11px;
  height: 11px;
  border-width: 1.5px;
}

.status-badge--neutral {
  color: var(--color-text-muted);
  background: var(--color-surface-soft);
}

.status-badge--accent {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.status-badge--success {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.status-badge--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border-color: var(--color-warning);
}

.status-badge--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.cloud-state {
  display: flex;
  gap: 9px;
  align-items: center;
  padding: 18px 22px 22px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.cloud-state--error {
  align-items: flex-start;
  color: var(--color-danger);
}

.cloud-state--error svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.cloud-state__copy {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.cloud-state__copy small {
  color: var(--color-text-secondary);
  font-size: 11.5px;
}

.cloud-empty {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  align-items: center;
  padding: 18px 22px 22px;
}

.cloud-empty__icon {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 38px;
  height: 38px;
  color: var(--color-text-secondary);
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 9px;
}

.cloud-empty__copy {
  flex: 1;
  min-width: 200px;
}

.cloud-empty__copy h3 {
  font-size: 13.5px;
  font-weight: 600;
}

.cloud-empty__copy p {
  margin-top: 3px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.65;
}

.cloud-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px 22px 18px;
}

.panel-overview {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
}

.panel-overview__title {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.panel-overview__title strong {
  font-size: 14px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.panel-overview__title span {
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.55;
}

.provider-chip {
  flex: 0 0 auto;
  padding: 2px 9px;
  color: var(--color-accent-strong);
  font-size: 11px;
  font-weight: 500;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.inline-notice {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  padding: 9px 11px;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.6;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.inline-notice svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.inline-notice > span {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.inline-notice--success {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.inline-notice--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.inline-notice--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border-color: var(--color-warning);
}

.inline-notice__content {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.inline-notice__content span,
.inline-notice__content small {
  overflow-wrap: anywhere;
}

.inline-notice__content small {
  font-size: 11.5px;
  line-height: 1.5;
}

.inline-notice__action {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 11.5px;
  font-weight: 500;
  background: transparent;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.inline-notice__action:disabled {
  cursor: not-allowed;
  opacity: 0.5;
}

.progress-card {
  display: flex;
  flex-direction: column;
  gap: 7px;
  padding: 11px 12px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: var(--radius-md);
}

.progress-card--restore {
  border-color: var(--color-border-strong);
}

.progress-card__top {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
}

.progress-card__title {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  align-items: center;
  font-size: 12.5px;
}

.progress-card__title .spinner {
  width: 14px;
  height: 14px;
  border-width: 1.5px;
}

.progress-phase {
  padding: 1px 7px;
  color: var(--color-accent-strong);
  font-size: 11px;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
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

.progress-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.progress-note {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.error-card {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 11px 12px;
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.65;
  background: var(--color-danger-soft);
  border: 1px solid var(--color-danger);
  border-radius: var(--radius-md);
}

.error-card__head {
  display: flex;
  gap: 7px;
  align-items: center;
}

.error-card__head strong {
  font-size: 13px;
}

.error-card__message,
.error-card__guidance {
  overflow-wrap: anywhere;
}

.error-card__guidance {
  color: var(--color-text-secondary);
  font-size: 11.5px;
}

.error-card__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  margin-top: 3px;
}

.summary-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.summary-cell {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
  padding: 9px 12px;
  border-top: 1px solid var(--color-border);
  border-left: 1px solid var(--color-border);
}

.summary-cell:nth-child(-n + 2) {
  border-top: 0;
}

.summary-cell:nth-child(2n + 1) {
  border-left: 0;
}

.summary-cell--wide {
  grid-column: 1 / -1;
  border-left: 0;
}

.summary-cell--wide + .summary-cell--wide {
  border-top: 1px solid var(--color-border);
}

.summary-cell dt {
  color: var(--color-text-muted);
  font-size: 11px;
}

.summary-cell dd {
  min-width: 0;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.summary-cell dd.mono {
  font-family: var(--font-mono);
  font-size: 11.5px;
}

.text-success {
  color: var(--color-success) !important;
}

.text-warning {
  color: var(--color-warning) !important;
}

.cloud-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.cloud-actions .primary-button,
.cloud-actions .ghost-button {
  height: 32px;
  padding: 0 12px;
  font-size: 12.5px;
}

.danger-ghost {
  color: var(--color-danger);
  border-color: var(--color-border);
}

.danger-ghost:hover:not(:disabled) {
  color: var(--color-danger-strong);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.action-hint {
  color: var(--color-warning);
  font-size: 11.5px;
  line-height: 1.55;
}

.privacy-note {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  padding: 9px 11px;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.6;
  background: var(--color-surface-soft);
  border-radius: var(--radius-sm);
}

.privacy-note svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.privacy-note span {
  overflow-wrap: anywhere;
}

.runs-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.runs-section h3 {
  color: var(--color-text-secondary);
  font-size: 12.5px;
  font-weight: 600;
}

.run-list {
  display: flex;
  flex-direction: column;
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.run-item {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 9px 11px;
  border-top: 1px solid var(--color-border);
}

.run-item:first-child {
  border-top: 0;
}

.run-item__top {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 9px;
  align-items: center;
  font-size: 11.5px;
}

.run-status {
  padding: 1px 7px;
  color: var(--color-text-muted);
  font-size: 10.5px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.run-status--succeeded {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.run-status--failed,
.run-status--interrupted {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.run-status--running {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.run-trigger {
  color: var(--color-text-secondary);
}

.run-time {
  margin-left: auto;
  color: var(--color-text-muted);
  font-variant-numeric: tabular-nums;
}

.run-item__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 10px;
  color: var(--color-text-muted);
  font-size: 11px;
}

.run-snapshot {
  font-family: var(--font-mono);
  overflow-wrap: anywhere;
}

.run-error {
  color: var(--color-danger);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.passphrase-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.passphrase-form__text {
  color: var(--color-text-secondary);
  font-size: 12.5px;
  line-height: 1.65;
}

.form-error {
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.5;
}

@media (max-width: 620px) {
  .cloud-card__head {
    padding: 14px 14px 0;
  }

  .cloud-body {
    padding: 12px 14px 14px;
  }

  .cloud-state,
  .cloud-empty {
    padding: 14px;
  }

  .summary-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .summary-cell,
  .summary-cell:nth-child(2n + 1),
  .summary-cell:nth-child(-n + 2) {
    border-top: 1px solid var(--color-border);
    border-left: 0;
  }

  .summary-cell:first-child {
    border-top: 0;
  }

  .cloud-actions .primary-button,
  .cloud-actions .ghost-button {
    flex: 1 1 auto;
  }
}
</style>
