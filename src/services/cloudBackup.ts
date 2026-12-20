import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import { sanitizeCloudBackupText } from '@/utils/cloudBackup'
import type {
  CloudBackupCancelResult,
  CloudBackupConfigView,
  CloudBackupConnectionTestResult,
  CloudBackupFinishedEvent,
  CloudBackupProgressEvent,
  CloudBackupRunStartResult,
  CloudBackupSecretKind,
  CloudBackupStatusEvent,
  CloudBackupStatusSnapshot,
  CloudRestoreResult,
  RemoteCloudBackupList,
  SaveCloudBackupConfigInput,
} from '@/types/cloudBackup'
import { invokeCommand } from './tauri'

export const CLOUD_BACKUP_PROGRESS_EVENT = 'cloud-backup://progress'
export const CLOUD_BACKUP_FINISHED_EVENT = 'cloud-backup://finished'
export const CLOUD_BACKUP_STATUS_EVENT = 'cloud-backup://status'

export interface CloudBackupErrorInfo {
  code: string | null
  message: string
}

const CLOUD_BACKUP_ERROR_PATTERN = /^([A-Z][A-Z0-9_]*):\s*([\s\S]*)$/

function rawErrorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message

  try {
    return JSON.stringify(error)
  } catch {
    return String(error)
  }
}

/** 拆分后端统一错误格式 `"CODE: 中文提示"`，并确保文本已脱敏、可直接展示 */
export function parseCloudBackupError(error: unknown): CloudBackupErrorInfo {
  const raw = sanitizeCloudBackupText(rawErrorMessage(error).trim(), 1000)
  const match = raw.match(CLOUD_BACKUP_ERROR_PATTERN)
  if (!match) {
    return { code: null, message: raw || '操作失败，请稍后重试' }
  }

  return {
    code: match[1] ?? null,
    message: sanitizeCloudBackupText(match[2]?.trim() || '操作失败，请稍后重试', 1000),
  }
}

export interface RunCloudBackupOptions {
  force?: boolean
  passphrase?: string | null
}

export const cloudBackupApi = {
  getConfig(): Promise<CloudBackupConfigView | null> {
    return invokeCommand<CloudBackupConfigView | null>('get_cloud_backup_config')
  },

  saveConfig(config: SaveCloudBackupConfigInput): Promise<CloudBackupConfigView> {
    return invokeCommand<CloudBackupConfigView>('save_cloud_backup_config', { config })
  },

  deleteConfig(configId: string): Promise<void> {
    return invokeCommand<void>('delete_cloud_backup_config', { configId })
  },

  setSecret(configId: string, kind: CloudBackupSecretKind, value: string): Promise<void> {
    return invokeCommand<void>('set_cloud_backup_secret', { configId, kind, value })
  },

  clearSecret(configId: string, kind: CloudBackupSecretKind): Promise<void> {
    return invokeCommand<void>('clear_cloud_backup_secret', { configId, kind })
  },

  getStatus(configId?: string | null): Promise<CloudBackupStatusSnapshot> {
    return invokeCommand<CloudBackupStatusSnapshot>('get_cloud_backup_status', {
      configId: configId ?? null,
    })
  },

  testConnection(
    draft: SaveCloudBackupConfigInput,
    password?: string | null,
  ): Promise<CloudBackupConnectionTestResult> {
    return invokeCommand<CloudBackupConnectionTestResult>('test_cloud_backup_connection', {
      draft,
      password: password ?? null,
    })
  },

  runBackupNow(
    configId: string,
    options: RunCloudBackupOptions = {},
  ): Promise<CloudBackupRunStartResult> {
    return invokeCommand<CloudBackupRunStartResult>('run_cloud_backup_now', {
      configId,
      force: options.force ?? false,
      passphrase: options.passphrase ?? null,
    })
  },

  cancel(runId?: string | null): Promise<CloudBackupCancelResult> {
    return invokeCommand<CloudBackupCancelResult>('cancel_cloud_backup', {
      runId: runId ?? null,
    })
  },

  listRemote(configId: string): Promise<RemoteCloudBackupList> {
    return invokeCommand<RemoteCloudBackupList>('list_remote_cloud_backups', { configId })
  },

  restore(
    configId: string,
    snapshotId: string,
    passphrase?: string | null,
  ): Promise<CloudRestoreResult> {
    return invokeCommand<CloudRestoreResult>('restore_from_cloud_backup', {
      configId,
      snapshotId,
      passphrase: passphrase ?? null,
    })
  },

  deleteRemote(configId: string, snapshotId: string): Promise<void> {
    return invokeCommand<void>('delete_remote_cloud_backup', { configId, snapshotId })
  },
}

export function listenCloudBackupProgress(
  handler: (progress: CloudBackupProgressEvent) => void,
): Promise<UnlistenFn> {
  return listen<CloudBackupProgressEvent>(CLOUD_BACKUP_PROGRESS_EVENT, (event) => {
    handler(event.payload)
  })
}

export function listenCloudBackupFinished(
  handler: (event: CloudBackupFinishedEvent) => void,
): Promise<UnlistenFn> {
  return listen<CloudBackupFinishedEvent>(CLOUD_BACKUP_FINISHED_EVENT, (event) => {
    handler(event.payload)
  })
}

export function listenCloudBackupStatus(
  handler: (event: CloudBackupStatusEvent) => void,
): Promise<UnlistenFn> {
  return listen<CloudBackupStatusEvent>(CLOUD_BACKUP_STATUS_EVENT, (event) => {
    handler(event.payload)
  })
}

/** 选择本地同步文件夹；用户取消时返回 null */
export async function pickCloudBackupFolder(): Promise<string | null> {
  const selected = await open({
    title: '选择同步文件夹',
    multiple: false,
    directory: true,
  })

  return typeof selected === 'string' ? selected : null
}
