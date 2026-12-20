<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import { cloudBackupApi, parseCloudBackupError, type CloudBackupErrorInfo } from '@/services/cloudBackup'
import type {
  CloudBackupConfigView,
  CloudBackupSnapshotMeta,
  RemoteCloudBackupDevice,
  RemoteCloudBackupList,
} from '@/types/cloudBackup'
import {
  SNAPSHOTS_EMPTY_TEXT,
  buildDeleteSnapshotConfirmMessage,
  buildOtherDeviceRestoreWarning,
  formatCloudBackupBytes,
  formatCloudBackupCountsSummary,
  formatCloudBackupTime,
  formatSnapshotDeviceLabel,
  getCloudBackupErrorGuide,
  isLatestDeviceSnapshot,
  isOtherDeviceSnapshot,
  isSnapshotSchemaIncompatible,
  sanitizeCloudBackupText,
  sortRemoteCloudBackupDevices,
} from '@/utils/cloudBackup'

interface SnapshotRestoreSelection {
  snapshot: CloudBackupSnapshotMeta
  device: RemoteCloudBackupDevice
  isOtherDevice: boolean
}

const props = withDefaults(
  defineProps<{
    open: boolean
    config?: CloudBackupConfigView | null
    busy?: boolean
  }>(),
  {
    config: null,
    busy: false,
  },
)

const emit = defineEmits<{
  close: []
  restore: [selection: SnapshotRestoreSelection]
  count: [total: number]
}>()

const list = ref<RemoteCloudBackupList | null>(null)
const loading = ref(false)
const errorInfo = ref<CloudBackupErrorInfo | null>(null)
const notice = ref('')
const deleteTarget = ref<{
  snapshot: CloudBackupSnapshotMeta
  device: RemoteCloudBackupDevice
  isLatest: boolean
} | null>(null)
const deleting = ref(false)

const title = computed(() =>
  props.config?.label ? `云端快照 · ${props.config.label}` : '云端快照',
)
const devices = computed(() =>
  list.value ? sortRemoteCloudBackupDevices(list.value.devices) : [],
)
const totalSnapshots = computed(() =>
  devices.value.reduce((sum, device) => sum + device.snapshots.length, 0),
)
const deleteOpen = computed(() => deleteTarget.value !== null)
const deleteMessage = computed(() =>
  buildDeleteSnapshotConfirmMessage(deleteTarget.value?.isLatest ?? false),
)
const errorGuide = computed(() =>
  errorInfo.value ? getCloudBackupErrorGuide(errorInfo.value.code) : null,
)
const errorActionVisible = computed(() => {
  const action = errorGuide.value?.action
  return action === 'retry' || action === 'refreshSnapshots' || action === 'cleanupSnapshots'
})

watch(
  () => props.open,
  (open) => {
    if (!open) {
      deleteTarget.value = null
      deleting.value = false
      return
    }
    errorInfo.value = null
    notice.value = ''
    deleteTarget.value = null
    deleting.value = false
    void loadList()
  },
)

async function loadList(): Promise<void> {
  const config = props.config
  if (!config || loading.value) return
  loading.value = true
  errorInfo.value = null
  try {
    const result = await cloudBackupApi.listRemote(config.id)
    list.value = result
    const total = result.devices.reduce((sum, device) => sum + device.snapshots.length, 0)
    emit('count', total)
  } catch (error) {
    errorInfo.value = parseCloudBackupError(error)
  } finally {
    loading.value = false
  }
}

function refresh(): void {
  if (props.busy || loading.value) return
  notice.value = ''
  void loadList()
}

function requestClose(): void {
  if (deleting.value) return
  emit('close')
}

function requestRestore(snapshot: CloudBackupSnapshotMeta, device: RemoteCloudBackupDevice): void {
  if (props.busy || deleting.value || isSnapshotSchemaIncompatible(snapshot)) return
  emit('restore', {
    snapshot,
    device,
    isOtherDevice:
      !device.is_current_device ||
      isOtherDeviceSnapshot(snapshot, list.value?.current_device_id ?? null),
  })
}

function requestDelete(snapshot: CloudBackupSnapshotMeta, device: RemoteCloudBackupDevice): void {
  if (props.busy || deleting.value) return
  deleteTarget.value = {
    snapshot,
    device,
    isLatest: isLatestDeviceSnapshot(snapshot, device),
  }
}

function cancelDelete(): void {
  if (deleting.value) return
  deleteTarget.value = null
}

async function confirmDelete(): Promise<void> {
  const target = deleteTarget.value
  const config = props.config
  if (!target || !config || deleting.value) return
  deleting.value = true
  errorInfo.value = null
  notice.value = ''
  try {
    await cloudBackupApi.deleteRemote(config.id, target.snapshot.id)
    deleteTarget.value = null
    notice.value = '已删除云端快照'
    await loadList()
  } catch (error) {
    deleteTarget.value = null
    errorInfo.value = parseCloudBackupError(error)
  } finally {
    deleting.value = false
  }
}

function deviceWarning(device: RemoteCloudBackupDevice): string {
  const warning = device.warning ? sanitizeCloudBackupText(device.warning, 300) : ''
  if (warning) return warning
  return device.manifest_corrupt ? '设备清单损坏，已尝试从快照元数据恢复' : ''
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="780" @close="requestClose">
    <div class="snapshot-dialog">
      <div class="snapshot-toolbar">
        <div class="snapshot-summary">
          <span v-if="list">
            共 {{ totalSnapshots }} 个快照 · {{ devices.length }} 台设备
          </span>
          <span v-else>远端快照列表</span>
          <span v-if="loading" class="snapshot-loading" role="status">
            <span class="spinner" />
            正在读取…
          </span>
        </div>
        <button
          type="button"
          class="ghost-button"
          :disabled="loading || busy || deleting"
          @click="refresh"
        >
          <AppIcon name="refresh" :size="15" />
          {{ loading ? '刷新中…' : '刷新' }}
        </button>
      </div>

      <p v-if="notice" class="inline-notice inline-notice--success" role="status">
        <AppIcon name="check" :size="15" />
        <span>{{ notice }}</span>
      </p>

      <div v-if="errorInfo && errorGuide" class="inline-notice inline-notice--danger" role="alert">
        <AppIcon name="alert" :size="16" />
        <div class="inline-notice__content">
          <strong>{{ errorGuide.title }}</strong>
          <span>{{ errorInfo.message }}</span>
          <small>{{ errorGuide.guidance }}</small>
        </div>
        <button
          v-if="errorActionVisible"
          type="button"
          class="inline-notice__action"
          :disabled="loading || busy"
          @click="refresh"
        >
          {{ errorGuide.actionLabel }}
        </button>
      </div>

      <div v-if="loading && !list" class="snapshot-state" role="status">
        <span class="spinner" />
        <span>正在读取云端快照…</span>
      </div>

      <div v-else-if="list && devices.length === 0" class="empty-panel">
        <span class="empty-panel__icon">
          <AppIcon name="upload" :size="20" />
        </span>
        <h3>暂无云端快照</h3>
        <p>{{ SNAPSHOTS_EMPTY_TEXT }}</p>
      </div>

      <div v-else-if="list" class="device-list">
        <section v-for="device in devices" :key="device.device_id" class="device-group">
          <header class="device-head">
            <div class="device-title">
              <span class="device-badge" :class="{ 'is-current': device.is_current_device }">
                {{ device.is_current_device ? '本机' : '其他设备' }}
              </span>
              <strong>{{ formatSnapshotDeviceLabel(device) }}</strong>
              <span class="device-meta">{{ device.snapshots.length }} 份快照</span>
            </div>
            <span v-if="device.latest_backup_at" class="device-meta">
              最近备份 {{ formatCloudBackupTime(device.latest_backup_at) }}
            </span>
          </header>

          <p v-if="deviceWarning(device)" class="device-warning" role="alert">
            <AppIcon name="alert" :size="14" />
            <span>{{ deviceWarning(device) }}</span>
          </p>
          <p v-if="!device.is_current_device" class="device-warning">
            <AppIcon name="alert" :size="14" />
            <span>{{ buildOtherDeviceRestoreWarning(formatSnapshotDeviceLabel(device)) }}</span>
          </p>

          <p v-if="device.snapshots.length === 0" class="device-empty">
            该设备暂无可用快照
          </p>
          <ul v-else class="snapshot-list">
            <li
              v-for="snapshot in device.snapshots"
              :key="snapshot.id"
              class="snapshot-item"
            >
              <div class="snapshot-main">
                <div class="snapshot-title">
                  <strong>{{ formatCloudBackupTime(snapshot.created_at) }}</strong>
                  <span
                    v-if="isLatestDeviceSnapshot(snapshot, device)"
                    class="tag-badge tag-badge--latest"
                  >
                    最新
                  </span>
                  <span
                    v-if="isSnapshotSchemaIncompatible(snapshot)"
                    class="tag-badge tag-badge--danger"
                  >
                    版本不兼容
                  </span>
                  <span v-if="!device.is_current_device" class="tag-badge tag-badge--warning">
                    其他设备
                  </span>
                </div>
                <div class="snapshot-meta">
                  <span>大小 {{ formatCloudBackupBytes(snapshot.size_bytes) }}</span>
                  <span>应用 v{{ snapshot.app_version }} · schema {{ snapshot.schema_version }}</span>
                  <span>{{ formatCloudBackupCountsSummary(snapshot.counts) }}</span>
                </div>
                <div class="snapshot-sub">
                  <span class="snapshot-id" :title="snapshot.file">{{ snapshot.id }}</span>
                  <span v-if="snapshot.rag_index_included" class="snapshot-note">含检索索引</span>
                  <span v-if="snapshot.size_warning" class="snapshot-note snapshot-note--warning">
                    {{ sanitizeCloudBackupText(snapshot.size_warning, 200) }}
                  </span>
                </div>
                <p v-if="isSnapshotSchemaIncompatible(snapshot)" class="incompatible-hint">
                  {{ getCloudBackupErrorGuide('SNAPSHOT_INCOMPATIBLE').guidance }}
                </p>
              </div>

              <div class="snapshot-actions">
                <button
                  type="button"
                  class="primary-button snapshot-action"
                  :disabled="busy || deleting || isSnapshotSchemaIncompatible(snapshot)"
                  :title="
                    isSnapshotSchemaIncompatible(snapshot)
                      ? '快照来自更高版本应用，请升级应用后再恢复'
                      : busy
                        ? '当前有备份或恢复任务进行中'
                        : undefined
                  "
                  @click="requestRestore(snapshot, device)"
                >
                  恢复
                </button>
                <button
                  type="button"
                  class="ghost-button snapshot-action"
                  :disabled="busy || deleting"
                  @click="requestDelete(snapshot, device)"
                >
                  <AppIcon name="trash" :size="14" />
                  删除
                </button>
              </div>
            </li>
          </ul>
        </section>
      </div>
    </div>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="deleting" @click="requestClose">
        关闭
      </button>
    </template>
  </BaseModal>

  <ConfirmDialog
    :open="deleteOpen"
    title="删除云端快照"
    :message="deleteMessage"
    confirm-text="删除快照"
    confirm-tone="danger"
    :busy="deleting"
    @cancel="cancelDelete"
    @confirm="confirmDelete"
  />
</template>

<style scoped>
.snapshot-dialog {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.snapshot-toolbar {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: center;
  justify-content: space-between;
}

.snapshot-summary {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  color: var(--color-text-secondary);
  font-size: 12.5px;
}

.snapshot-loading {
  display: inline-flex;
  gap: 6px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.snapshot-loading .spinner {
  width: 13px;
  height: 13px;
}

.snapshot-toolbar .ghost-button {
  height: 30px;
  padding: 0 11px;
  font-size: 12px;
}

.snapshot-state {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 22px 4px;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.device-list {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.device-group {
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.device-head {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
  padding: 10px 12px;
  background: var(--color-surface-soft);
  border-bottom: 1px solid var(--color-border);
}

.device-title {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  align-items: center;
  min-width: 0;
}

.device-title strong {
  font-size: 13px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.device-badge,
.tag-badge {
  display: inline-flex;
  align-items: center;
  padding: 1px 7px;
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1.6;
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.device-badge {
  color: var(--color-text-muted);
  background: var(--color-surface);
}

.device-badge.is-current {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.device-meta {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.device-warning {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  padding: 8px 12px;
  color: var(--color-warning);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-warning-soft);
  border-bottom: 1px solid var(--color-border);
  overflow-wrap: anywhere;
}

.device-warning svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.device-empty {
  padding: 14px 12px;
  color: var(--color-text-muted);
  font-size: 12px;
}

.snapshot-list {
  display: flex;
  flex-direction: column;
}

.snapshot-item {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  justify-content: space-between;
  padding: 11px 12px;
  border-top: 1px solid var(--color-border);
}

.snapshot-item:first-child {
  border-top: 0;
}

.snapshot-main {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.snapshot-title {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}

.snapshot-title strong {
  color: var(--color-text);
  font-size: 12.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.tag-badge--latest {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.tag-badge--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
  border-color: var(--color-warning);
}

.tag-badge--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.snapshot-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 12px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
}

.snapshot-sub {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 10px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11px;
}

.snapshot-id {
  max-width: 100%;
  overflow: hidden;
  font-family: var(--font-mono);
  font-size: 10.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.snapshot-note--warning {
  color: var(--color-warning);
}

.incompatible-hint {
  color: var(--color-danger);
  font-size: 11.5px;
  line-height: 1.5;
}

.snapshot-actions {
  display: flex;
  flex: 0 0 auto;
  gap: 6px;
  align-items: center;
}

.snapshot-action {
  height: 30px;
  padding: 0 10px;
  font-size: 12px;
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

@media (max-width: 620px) {
  .snapshot-item {
    flex-direction: column;
  }

  .snapshot-actions {
    width: 100%;
  }

  .snapshot-action {
    flex: 1;
  }
}
</style>
