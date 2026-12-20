import type { DatabaseInfo } from '@/types'

/** 云端备份提供方（当前版本仅支持 WebDAV 与本地同步文件夹） */
export type CloudBackupProvider = 'webdav' | 'folder'

/** 配置凭据状态 */
export type CloudBackupCredentialState = 'ok' | 'password_missing' | 'passphrase_missing'

/** 云端备份配置视图（snake_case，与后端命令响应一致） */
export interface CloudBackupConfigView {
  id: string
  provider: CloudBackupProvider
  label: string
  endpoint: string
  remote_path: string
  username: string | null
  encryption_mode: string
  enabled: boolean
  interval_minutes: number
  retention_count: number
  retention_days: number
  include_rag_index: boolean
  timeout_ms: number
  allow_insecure_http: boolean
  has_password: boolean
  has_passphrase: boolean
  device_id: string | null
  device_label: string | null
  created_at: string
  updated_at: string
}

/** `save_cloud_backup_config` 入参（camelCase，不含任何凭据字段） */
export interface SaveCloudBackupConfigInput {
  id?: string | null
  provider: CloudBackupProvider
  label?: string | null
  endpoint: string
  remotePath?: string | null
  username?: string | null
  deviceLabel?: string | null
  intervalMinutes?: number | null
  retentionCount?: number | null
  retentionDays?: number | null
  includeRagIndex?: boolean | null
  timeoutMs?: number | null
  enabled?: boolean | null
  allowInsecureHttp?: boolean | null
}

/** 调度 / 最近一次运行状态行 */
export interface CloudBackupStatus {
  config_id: string
  last_attempt_at: string | null
  last_success_at: string | null
  last_fingerprint: string | null
  last_error: string | null
  next_run_at: string | null
  retry_count: number
  updated_at: string
}

/** 运行历史记录 */
export interface CloudBackupRun {
  id: string
  config_id: string
  trigger: string
  status: string
  snapshot_id: string | null
  remote_key: string | null
  size_bytes: number | null
  duration_ms: number | null
  error: string | null
  started_at: string
  finished_at: string | null
}

/** 快照中的数据量计数 */
export interface CloudBackupCounts {
  course_count: number
  knowledge_point_count: number
  note_count: number
  tag_count: number
  relation_count: number
}

/** 快照元数据中的加密与压缩描述 */
export interface CloudBackupEncryptionInfo {
  alg: string
  compression: string
}

/** 单个远端快照的元数据（`.meta.json`） */
export interface CloudBackupSnapshotMeta {
  format: number
  id: string
  file: string
  size_bytes: number
  sha256: string
  content_fingerprint: string
  created_at: string
  app_version: string
  schema_version: number
  device_id: string
  device_label: string
  counts: CloudBackupCounts
  encryption: CloudBackupEncryptionInfo
  rag_index_included?: boolean | null
  size_warning?: string | null
}

/** 远端按设备分组的快照分组 */
export interface RemoteCloudBackupDevice {
  device_id: string
  device_label: string
  snapshot_count: number
  latest_backup_at: string | null
  is_current_device: boolean
  manifest_corrupt: boolean
  warning: string | null
  snapshots: CloudBackupSnapshotMeta[]
}

/** `list_remote_cloud_backups` 返回 */
export interface RemoteCloudBackupList {
  current_device_id: string | null
  devices: RemoteCloudBackupDevice[]
}

/** 云端恢复结果 */
export interface CloudRestoreResult {
  source_snapshot_id: string
  source_device_id: string
  source_device_label: string
  source_file: string
  is_other_device: boolean
  safety_backup_path: string
  restored_at: string
  database: DatabaseInfo
}

/** 当前活动任务摘要 */
export interface CloudBackupActiveTask {
  run_id: string
  kind: string
  phase: string
  started_at: string
  cancellable: boolean
}

/** `get_cloud_backup_status` 快照 */
export interface CloudBackupStatusSnapshot {
  configured: boolean
  config: CloudBackupConfigView | null
  status: CloudBackupStatus | null
  credential_state: CloudBackupCredentialState
  next_run_at: string | null
  last_error: string | null
  active_task: CloudBackupActiveTask | null
  recent_runs: CloudBackupRun[]
}

/** 连接测试结果（camelCase 响应） */
export interface CloudBackupConnectionTestResult {
  ok: boolean
  latencyMs: number
  message: string
}

/** 启动立即备份结果（camelCase 响应） */
export interface CloudBackupRunStartResult {
  runId: string
}

/** 取消任务结果（camelCase 响应） */
export interface CloudBackupCancelResult {
  runId: string
  cancelling: boolean
  status: string
}

/** `cloud-backup://progress` 事件负载 */
export interface CloudBackupProgressEvent {
  configId: string
  runId: string
  phase: string
  processedBytes: number
  totalBytes: number
  message: string
}

/** 备份完成状态 */
export type CloudBackupFinishedStatus = 'succeeded' | 'failed' | 'skipped' | 'cancelled'

/** `cloud-backup://finished` 事件负载 */
export interface CloudBackupFinishedEvent {
  configId: string
  runId: string
  status: CloudBackupFinishedStatus
  snapshot: CloudBackupSnapshotMeta | null
  error: string | null
}

/** `cloud-backup://status` 事件负载 */
export interface CloudBackupStatusEvent {
  configId: string
  enabled: boolean
  credentialState: CloudBackupCredentialState
  nextRunAt: string | null
  message: string
}

/** 凭据类型 */
export type CloudBackupSecretKind = 'password' | 'passphrase'
