import type { CloudBackupConfigView, CloudBackupCounts, CloudBackupCredentialState, CloudBackupSnapshotMeta, RemoteCloudBackupDevice, SaveCloudBackupConfigInput } from '@/types/cloudBackup'
import type { CloudRestoreResult } from '@/types/cloudBackup'
import { formatDate, formatFileSize, formatNumber } from './format'

/** 与后端 `MIGRATIONS.len()` 保持一致的数据库 schema 版本 */
export const CURRENT_SCHEMA_VERSION = 11

export const DEFAULT_CLOUD_BACKUP_LABEL = '我的云端备份'
export const DEFAULT_CLOUD_BACKUP_REMOTE_PATH = 'knowledge-graph-notes'
export const DEFAULT_INTERVAL_MINUTES = 60
export const DEFAULT_RETENTION_COUNT = 10
export const DEFAULT_RETENTION_DAYS = 7
export const DEFAULT_TIMEOUT_MS = 60_000
export const PASSPHRASE_MIN_LENGTH = 12

export const INTERVAL_MIN = 5
export const INTERVAL_MAX = 10_080
export const RETENTION_COUNT_MIN = 1
export const RETENTION_COUNT_MAX = 100
export const RETENTION_DAYS_MIN = 0
export const RETENTION_DAYS_MAX = 3_650
export const TIMEOUT_MIN = 1_000
export const TIMEOUT_MAX = 600_000

export const ENABLE_BACKUP_CONFIRM_MESSAGE =
  '云端备份会把加密后的数据库快照上传到你配置的远端存储。默认不包含检索索引；WebDAV 密码与加密口令只保存在本机系统凭据库。你可以随时暂停自动备份。'

export const ENABLE_FOLDER_BACKUP_CONFIRM_MESSAGE =
  '云端备份会把加密后的数据库快照保存到你配置的本地同步文件夹。默认不包含检索索引；加密口令只保存在本机系统凭据库。你可以随时暂停自动备份。'

export function getEnableBackupConfirmMessage(
  provider?: CloudBackupConfigView['provider'] | null,
): string {
  return provider === 'folder' ? ENABLE_FOLDER_BACKUP_CONFIRM_MESSAGE : ENABLE_BACKUP_CONFIRM_MESSAGE
}

export const SET_PASSPHRASE_CONFIRM_MESSAGE =
  '该口令用于加密云端快照。忘记口令将无法恢复云端备份。口令不会上传到云端，也不会写入数据库。'

export const RESTORE_CONFIRM_MESSAGE =
  '将使用所选云端快照覆盖本机数据库。恢复前会自动创建本地安全副本；恢复后检索索引会重建，云端备份会保持暂停，需重新确认配置后启用。'

export const DELETE_SNAPSHOT_CONFIRM_MESSAGE =
  '删除后该远端快照不可恢复。建议至少保留最近一份。'

export const PAUSE_BACKUP_CONFIRM_MESSAGE =
  '暂停后不再自动上传；已有快照仍保留，并继续按保留策略管理。'

export const SNAPSHOTS_EMPTY_TEXT = '还没有云端快照，先执行一次立即备份'

export const UNCONFIGURED_PRIVACY_NOTE =
  '云端备份采用加密快照方式，默认不包含检索索引；WebDAV 密码与加密口令只保存在本机系统凭据库，不会上传到云端或写入数据库。'

export const INCLUDE_RAG_INDEX_WARNING =
  '包含检索索引会明显增大快照体积，索引内容可能包含笔记切分文本；恢复后检索索引仍会重建，需要重新构建以匹配本机环境。'

export const INCLUDE_RAG_INDEX_CONFIRM_TITLE = '快照包含检索索引'

export const INSECURE_HTTP_WARNING =
  '正在使用不安全的 HTTP 连接 WebDAV：密码与快照传输未加密，可能被窃听。建议改用 HTTPS，并仅在可信局域网内临时使用。'

export const INSECURE_HTTP_CONFIRM_LABEL =
  '我确认允许通过不安全的 HTTP 连接该 WebDAV 服务（仅建议在可信局域网使用）'

export const BACKUP_STAGE_STEPS = [
  { key: 'snapshot', label: '生成快照' },
  { key: 'encrypt', label: '加密' },
  { key: 'upload', label: '上传' },
  { key: 'manifest', label: '更新清单' },
  { key: 'prune', label: '清理旧快照' },
] as const

export const RESTORE_STAGE_STEPS = [
  { key: 'download', label: '下载' },
  { key: 'verify', label: '校验' },
  { key: 'decrypt', label: '解密' },
  { key: 'restore', label: '恢复' },
  { key: 'rebuild', label: '重建索引' },
] as const

export const CONFIG_DELETE_CONFIRM_MESSAGE =
  '删除后将清除本机配置、运行历史与系统凭据库中的密码 / 口令；已上传到远端的快照不会被删除，可在其他设备上继续使用。'

export type CloudBackupPanelState =
  | 'unconfigured'
  | 'disabled'
  | 'enabled'
  | 'running'
  | 'restoring'
  | 'failed'
  | 'credentialMissing'

export interface CloudBackupPanelStateInput {
  configured: boolean
  enabled: boolean
  credentialState: CloudBackupCredentialState | string
  activeTaskKind: string | null
  restoring?: boolean
  lastError: string | null
}

export type CloudBackupTone = 'neutral' | 'accent' | 'success' | 'warning' | 'danger'

export interface CloudBackupStatusPresentation {
  label: string
  tone: CloudBackupTone
  description: string
}

export function deriveCloudBackupPanelState(input: CloudBackupPanelStateInput): CloudBackupPanelState {
  if (input.restoring || input.activeTaskKind === 'restore') return 'restoring'
  if (input.activeTaskKind === 'backup') return 'running'
  if (!input.configured) return 'unconfigured'
  if (input.credentialState !== 'ok') return 'credentialMissing'
  if (input.lastError?.trim()) return 'failed'
  return input.enabled ? 'enabled' : 'disabled'
}

export function getCloudBackupPanelPresentation(
  state: CloudBackupPanelState,
): CloudBackupStatusPresentation {
  switch (state) {
    case 'unconfigured':
      return {
        label: '未配置',
        tone: 'neutral',
        description: '尚未配置云端备份',
      }
    case 'disabled':
      return {
        label: '已暂停',
        tone: 'neutral',
        description: '自动备份已暂停，可随时启用或手动备份',
      }
    case 'enabled':
      return {
        label: '自动备份已启用',
        tone: 'success',
        description: '将按计划自动上传加密后的数据库快照',
      }
    case 'running':
      return {
        label: '备份中',
        tone: 'accent',
        description: '正在生成并上传加密快照',
      }
    case 'restoring':
      return {
        label: '恢复中',
        tone: 'accent',
        description: '正在下载并恢复云端快照，请勿关闭应用',
      }
    case 'failed':
      return {
        label: '备份失败',
        tone: 'danger',
        description: '最近一次备份未成功，请查看错误与建议操作',
      }
    case 'credentialMissing':
      return {
        label: '凭据缺失',
        tone: 'warning',
        description: '需要重新输入密码或口令后才能继续备份',
      }
  }
}

export type CloudBackupErrorAction =
  | 'retry'
  | 'checkCredentials'
  | 'openSettings'
  | 'refreshSnapshots'
  | 'cleanupSnapshots'
  | 'enterPassphrase'
  | 'chooseSnapshot'
  | 'upgrade'
  | 'none'

export interface CloudBackupErrorGuide {
  title: string
  guidance: string
  action: CloudBackupErrorAction
  actionLabel: string
}

const ERROR_GUIDES: Record<string, CloudBackupErrorGuide> = {
  CLOUD_BACKUP_NOT_CONFIGURED: {
    title: '尚未配置云端备份',
    guidance: '打开设置完成云端备份配置。',
    action: 'openSettings',
    actionLabel: '打开设置',
  },
  CLOUD_BACKUP_DISABLED: {
    title: '云端备份已暂停',
    guidance: '启用自动备份或手动备份。',
    action: 'openSettings',
    actionLabel: '检查配置',
  },
  UNSUPPORTED_PROVIDER: {
    title: '当前版本不支持该云服务',
    guidance: '选择 WebDAV 或同步文件夹。',
    action: 'openSettings',
    actionLabel: '检查配置',
  },
  CREDENTIAL_NOT_FOUND: {
    title: '未找到云端凭据',
    guidance: '重新填写密码或口令。',
    action: 'checkCredentials',
    actionLabel: '检查凭据',
  },
  CREDENTIAL_STORE_FAILED: {
    title: '系统凭据库不可用',
    guidance: '检查系统凭据服务或稍后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
  CLOUD_AUTH_FAILED: {
    title: '云端认证失败',
    guidance: '检查用户名、应用专用密码或权限。',
    action: 'checkCredentials',
    actionLabel: '检查凭据',
  },
  CLOUD_UNREACHABLE: {
    title: '无法连接云端服务',
    guidance: '检查地址、网络与证书。',
    action: 'retry',
    actionLabel: '重试',
  },
  CLOUD_TIMEOUT: {
    title: '云端请求超时',
    guidance: '稍后重试或检查网络。',
    action: 'retry',
    actionLabel: '重试',
  },
  CLOUD_RATE_LIMITED: {
    title: '请求过于频繁',
    guidance: '稍后重试，降低备份频率。',
    action: 'retry',
    actionLabel: '重试',
  },
  CLOUD_QUOTA_EXCEEDED: {
    title: '云端空间不足',
    guidance: '清理旧快照或扩容。',
    action: 'cleanupSnapshots',
    actionLabel: '清理旧快照',
  },
  CLOUD_PATH_INVALID: {
    title: '远端路径无效或不可写',
    guidance: '检查目录与权限。',
    action: 'openSettings',
    actionLabel: '检查配置',
  },
  CLOUD_CONFLICT: {
    title: '远端目录冲突',
    guidance: '更换远程目录或清理冲突文件。',
    action: 'openSettings',
    actionLabel: '检查配置',
  },
  CLOUD_LOCKED: {
    title: '远端文件被锁定',
    guidance: '稍后重试，检查同步客户端。',
    action: 'retry',
    actionLabel: '重试',
  },
  CLOUD_BUSY: {
    title: '已有备份或恢复任务运行',
    guidance: '等待完成后再试。',
    action: 'none',
    actionLabel: '',
  },
  PASSPHRASE_REQUIRED: {
    title: '需要输入加密口令',
    guidance: '输入口令或启用「记住口令」。',
    action: 'enterPassphrase',
    actionLabel: '输入口令',
  },
  PASSPHRASE_INVALID: {
    title: '口令错误或快照已损坏',
    guidance: '重新输入；仍失败则检查快照。',
    action: 'enterPassphrase',
    actionLabel: '重新输入口令',
  },
  SNAPSHOT_NOT_FOUND: {
    title: '找不到该云端快照',
    guidance: '刷新列表。',
    action: 'refreshSnapshots',
    actionLabel: '刷新列表',
  },
  SNAPSHOT_CORRUPTED: {
    title: '快照校验失败',
    guidance: '选择其他快照，检查上传完整性。',
    action: 'chooseSnapshot',
    actionLabel: '选择其他快照',
  },
  SNAPSHOT_INCOMPATIBLE: {
    title: '快照来自更高版本应用',
    guidance: '升级应用后再恢复。',
    action: 'upgrade',
    actionLabel: '升级应用',
  },
  RESTORE_FAILED: {
    title: '恢复失败，已尝试回滚',
    guidance: '查看安全副本与错误详情；当前数据库未被覆盖。',
    action: 'retry',
    actionLabel: '重试',
  },
  VALIDATION_FAILED: {
    title: '参数不合法',
    guidance: '检查地址、路径、份数与间隔。',
    action: 'openSettings',
    actionLabel: '检查配置',
  },
  NETWORK_UNAVAILABLE: {
    title: '当前网络不可用',
    guidance: '恢复网络后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
  ENCRYPTION_FAILED: {
    title: '快照加密失败',
    guidance: '检查磁盘空间与口令后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
  RUN_INTERRUPTED: {
    title: '上次备份任务因应用退出中断',
    guidance: '确认配置与网络后重试。',
    action: 'retry',
    actionLabel: '重试',
  },
}

const DEFAULT_ERROR_GUIDE: CloudBackupErrorGuide = {
  title: '操作失败，请稍后重试',
  guidance: '请稍后重试；如问题持续，请检查云端备份配置与网络。',
  action: 'retry',
  actionLabel: '重试',
}

export function getCloudBackupErrorGuide(code: string | null | undefined): CloudBackupErrorGuide {
  if (!code) return DEFAULT_ERROR_GUIDE
  return ERROR_GUIDES[code.trim().toUpperCase()] ?? DEFAULT_ERROR_GUIDE
}

const URL_CREDENTIALS_PATTERN = /\b([a-z][a-z0-9+.-]*:\/\/)([^\s/@]+)@/gi
const AUTH_HEADER_PATTERN = /\b(authorization\s*[:=]\s*)(?:(?:basic|bearer|digest)\s+)?[^\s,;]+/gi
const BEARER_PATTERN = /\b(bearer)\s+[a-z0-9._~+/=-]+/gi
const SENSITIVE_QUERY_PATTERN =
  /([?&](?:password|passwd|pwd|passphrase|pass|secret|token|access_token|api_key|apikey|key|auth|authorization|credential|session)=)[^&#\s]*/gi
const SENSITIVE_PAIR_PATTERN =
  /\b(password|passwd|pwd|passphrase|token|secret|api[_-]?key)([ \t]*[:=][ \t]*)("[^"]*"|'[^']*'|[^\s,;&]+)/gi

/** 去除错误文本中的凭据、Authorization、带凭据 URL 与过长内容，供界面显示与复制 */
export function sanitizeCloudBackupText(text: string, maxLength = 600): string {
  let sanitized = text
    .replace(URL_CREDENTIALS_PATTERN, '$1***@')
    .replace(AUTH_HEADER_PATTERN, '$1***')
    .replace(BEARER_PATTERN, '$1 ***')
    .replace(SENSITIVE_QUERY_PATTERN, '$1***')
    .replace(SENSITIVE_PAIR_PATTERN, '$1$2***')

  const chars = Array.from(sanitized)
  if (chars.length > maxLength) {
    sanitized = `${chars.slice(0, maxLength).join('')}…`
  }
  return sanitized
}

export function buildCloudBackupErrorDetails(code: string | null, message: string): string {
  const sanitized = sanitizeCloudBackupText(message, 1000).trim()
  return code ? sanitizeCloudBackupText(`${code}: ${sanitized}`, 1100) : sanitized
}

export interface CloudBackupFormValues {
  provider: 'webdav' | 'folder'
  label: string
  endpoint: string
  remotePath: string
  username: string
  intervalMinutes: number | string
  retentionCount: number | string
  retentionDays: number | string
  timeoutMs: number | string
  allowInsecureHttp: boolean
  includeRagIndex: boolean
  hasPassword: boolean
  hasPassphrase: boolean
  newPassword: string
  clearPassword: boolean
  newPassphrase: string
  confirmPassphrase: string
  rememberPassphrase: boolean
  clearPassphrase: boolean
  enable: boolean
}

export type CloudBackupFormField =
  | 'provider'
  | 'label'
  | 'endpoint'
  | 'remotePath'
  | 'username'
  | 'password'
  | 'passphrase'
  | 'confirmPassphrase'
  | 'intervalMinutes'
  | 'retentionCount'
  | 'retentionDays'
  | 'timeoutMs'
  | 'allowInsecureHttp'
  | 'rememberPassphrase'

export type CloudBackupFormErrors = Partial<Record<CloudBackupFormField, string>>

export interface ValidateCloudBackupFormOptions {
  mode?: 'save' | 'testConnection'
}

const SENSITIVE_QUERY_FRAGMENTS = [
  'pass',
  'pwd',
  'secret',
  'token',
  'auth',
  'credential',
  'api_key',
  'apikey',
  'accesskey',
  'secretkey',
  'session',
]

function decodePercentLoose(input: string): string {
  try {
    return decodeURIComponent(input)
  } catch {
    return input
  }
}

function splitEndpoint(endpoint: string): { scheme: string; rest: string; authority: string; tail: string } | null {
  const index = endpoint.indexOf('://')
  if (index <= 0) return null
  const scheme = endpoint.slice(0, index).toLowerCase()
  const rest = endpoint.slice(index + 3)
  const authorityEndMatch = rest.search(/[/?#]/)
  const authorityEnd = authorityEndMatch === -1 ? rest.length : authorityEndMatch
  return {
    scheme,
    rest,
    authority: rest.slice(0, authorityEnd),
    tail: rest.slice(authorityEnd),
  }
}

export function urlQueryContainsCredentials(query: string): boolean {
  return query.split('&').some((pair) => {
    const key = pair.split('=')[0] ?? pair
    const decoded = decodePercentLoose(key).toLowerCase().replace(/-/g, '_')
    return (
      decoded === 'key' ||
      SENSITIVE_QUERY_FRAGMENTS.some((fragment) => decoded.includes(fragment))
    )
  })
}

function extractWebdavHost(authority: string): { host: string | null; error: string | null } {
  if (!authority) return { host: null, error: 'WebDAV 地址缺少主机名' }
  if (authority.startsWith('[')) {
    const close = authority.indexOf(']')
    if (close === -1) return { host: null, error: 'WebDAV 地址无效' }
    const host = authority.slice(1, close)
    if (!host) return { host: null, error: 'WebDAV 地址缺少主机名' }
    const after = authority.slice(close + 1)
    if (after) {
      if (!after.startsWith(':')) return { host: null, error: 'WebDAV 地址无效' }
      const port = after.slice(1)
      if (!validPort(port)) return { host: null, error: 'WebDAV 地址端口无效' }
    }
    return { host, error: null }
  }
  const lastColon = authority.lastIndexOf(':')
  if (lastColon !== -1) {
    const host = authority.slice(0, lastColon)
    const port = authority.slice(lastColon + 1)
    if (host.includes(':')) return { host: null, error: 'WebDAV 地址无效' }
    if (!host) return { host: null, error: 'WebDAV 地址缺少主机名' }
    if (!validPort(port)) return { host: null, error: 'WebDAV 地址端口无效' }
    return { host, error: null }
  }
  return { host: authority, error: null }
}

function validPort(port: string): boolean {
  if (!port || !/^\d+$/.test(port)) return false
  const value = Number(port)
  return Number.isInteger(value) && value >= 1 && value <= 65535
}

function isLocalHost(host: string): boolean {
  return host.toLowerCase() === 'localhost' || host === '127.0.0.1' || host === '::1'
}

/** 判断 WebDAV 地址是否为非本机的明文 HTTP 连接 */
export function isInsecureHttpEndpoint(endpoint: string): boolean {
  const trimmed = endpoint.trim()
  const parts = splitEndpoint(trimmed)
  if (!parts || parts.scheme !== 'http') return false
  if (!parts.authority || parts.authority.includes('@')) return false
  const { host } = extractWebdavHost(parts.authority)
  if (!host) return false
  return !isLocalHost(host)
}

export function isAbsoluteFolderPath(path: string): boolean {
  return /^[a-zA-Z]:[\\/]/.test(path) || path.startsWith('\\\\') || path.startsWith('/')
}

function validateWebdavEndpointValue(raw: string, allowInsecureHttp: boolean): string | null {
  const endpoint = raw.trim()
  if (!endpoint) return 'WebDAV 地址不能为空'
  if (/[\s\u0000-\u001f\u007f]/.test(endpoint)) {
    return 'WebDAV 地址不能包含空白或控制字符'
  }
  const parts = splitEndpoint(endpoint)
  if (!parts || (parts.scheme !== 'http' && parts.scheme !== 'https')) {
    return 'WebDAV 地址必须是 http(s) 绝对地址'
  }
  if (!parts.authority) return 'WebDAV 地址缺少主机名'
  if (parts.authority.includes('@')) {
    return 'WebDAV 地址不能内嵌用户名或密码，请使用单独的账号与密码字段'
  }
  const hostInfo = extractWebdavHost(parts.authority)
  if (hostInfo.error) return hostInfo.error
  const queryPart = parts.tail.split('#')[0] ?? parts.tail
  const queryIndex = queryPart.indexOf('?')
  if (queryIndex !== -1 && urlQueryContainsCredentials(queryPart.slice(queryIndex + 1))) {
    return 'WebDAV 地址的查询参数不能携带凭据'
  }
  if (parts.scheme === 'http' && hostInfo.host && !isLocalHost(hostInfo.host) && !allowInsecureHttp) {
    return '非本机的 HTTP WebDAV 地址需要先确认允许不安全连接'
  }
  return null
}

function validateFolderEndpointValue(raw: string): string | null {
  const endpoint = raw.trim()
  if (!endpoint) return '同步文件夹路径不能为空'
  if (/[\u0000-\u001f\u007f]/.test(endpoint)) return '同步文件夹路径不能包含控制字符'
  if (!isAbsoluteFolderPath(endpoint)) return '同步文件夹必须使用绝对路径'
  return null
}

function validateRemotePathValue(raw: string): string | null {
  const trimmed = raw.trim()
  if (!trimmed) return '远端路径不能为空'
  if (/[\u0000-\u001f\u007f]/.test(trimmed)) return '远端路径不能包含控制字符'
  if (trimmed.includes('\\')) return '远端路径不能包含反斜杠'
  if (trimmed.startsWith('/')) return '远端路径不能是绝对路径'
  const segments = trimmed.split('/').filter((segment) => segment.length > 0)
  if (segments.some((segment) => segment === '.' || segment === '..')) {
    return '远端路径不能包含 .. 或 . 片段'
  }
  if (segments.length === 0) return '远端路径不能为空'
  if (/^[a-zA-Z]:/.test(segments[0] ?? '')) return '远端路径不能包含绝对路径前缀'
  return null
}

export function normalizeRemotePathInput(raw: string): string {
  return raw
    .trim()
    .split('/')
    .filter((segment) => segment.length > 0)
    .join('/')
}

function parseInteger(value: number | string): number | null {
  if (typeof value === 'number') {
    return Number.isInteger(value) ? value : null
  }
  const trimmed = value.trim()
  if (!/^-?\d+$/.test(trimmed)) return null
  const parsed = Number(trimmed)
  return Number.isSafeInteger(parsed) ? parsed : null
}

function validateIntegerField(
  value: number | string,
  label: string,
  min: number,
  max: number,
): string | null {
  const parsed = parseInteger(value)
  if (parsed === null || parsed < min || parsed > max) {
    return `${label}必须是 ${min} 到 ${max} 之间的整数`
  }
  return null
}

export function createCloudBackupFormValues(
  config: CloudBackupConfigView | null,
): CloudBackupFormValues {
  return {
    provider: config?.provider ?? 'webdav',
    label: config?.label ?? DEFAULT_CLOUD_BACKUP_LABEL,
    endpoint: config?.endpoint ?? '',
    remotePath: config?.remote_path ?? DEFAULT_CLOUD_BACKUP_REMOTE_PATH,
    username: config?.username ?? '',
    intervalMinutes: config?.interval_minutes ?? DEFAULT_INTERVAL_MINUTES,
    retentionCount: config?.retention_count ?? DEFAULT_RETENTION_COUNT,
    retentionDays: config?.retention_days ?? DEFAULT_RETENTION_DAYS,
    timeoutMs: config?.timeout_ms ?? DEFAULT_TIMEOUT_MS,
    allowInsecureHttp: config?.allow_insecure_http ?? false,
    includeRagIndex: config?.include_rag_index ?? false,
    hasPassword: config?.has_password ?? false,
    hasPassphrase: config?.has_passphrase ?? false,
    newPassword: '',
    clearPassword: false,
    newPassphrase: '',
    confirmPassphrase: '',
    rememberPassphrase: config?.has_passphrase ?? false,
    clearPassphrase: false,
    enable: config?.enabled ?? false,
  }
}

export function validateCloudBackupForm(
  values: CloudBackupFormValues,
  options: ValidateCloudBackupFormOptions = {},
): CloudBackupFormErrors {
  const mode = options.mode ?? 'save'
  const errors: CloudBackupFormErrors = {}

  if (values.provider !== 'webdav' && values.provider !== 'folder') {
    errors.provider = '当前版本不支持该云服务，请选择 WebDAV 或同步文件夹'
  }

  if (mode === 'save') {
    const label = values.label.trim()
    const labelLength = Array.from(label).length
    if (labelLength < 1 || labelLength > 60) {
      errors.label = '配置名称长度需为 1 到 60 个字符'
    }
  }

  const endpointError =
    values.provider === 'webdav'
      ? validateWebdavEndpointValue(values.endpoint, values.allowInsecureHttp)
      : values.provider === 'folder'
        ? validateFolderEndpointValue(values.endpoint)
        : null

  if (endpointError) {
    if (
      values.provider === 'webdav' &&
      endpointError === '非本机的 HTTP WebDAV 地址需要先确认允许不安全连接'
    ) {
      errors.allowInsecureHttp = '请先确认允许不安全连接后再保存'
    } else {
      errors.endpoint = endpointError
    }
  }

  const remotePathError = validateRemotePathValue(values.remotePath)
  if (remotePathError) errors.remotePath = remotePathError

  if (values.provider === 'webdav' && /[\u0000-\u001f\u007f]/.test(values.username)) {
    errors.username = 'WebDAV 用户名不能包含控制字符'
  }

  const intervalError = validateIntegerField(
    values.intervalMinutes,
    '自动备份间隔（分钟）',
    INTERVAL_MIN,
    INTERVAL_MAX,
  )
  if (intervalError) errors.intervalMinutes = intervalError

  const retentionCountError = validateIntegerField(
    values.retentionCount,
    '保留份数',
    RETENTION_COUNT_MIN,
    RETENTION_COUNT_MAX,
  )
  if (retentionCountError) errors.retentionCount = retentionCountError

  const retentionDaysError = validateIntegerField(
    values.retentionDays,
    '保护天数',
    RETENTION_DAYS_MIN,
    RETENTION_DAYS_MAX,
  )
  if (retentionDaysError) errors.retentionDays = retentionDaysError

  const timeoutError = validateIntegerField(
    values.timeoutMs,
    '请求超时（毫秒）',
    TIMEOUT_MIN,
    TIMEOUT_MAX,
  )
  if (timeoutError) errors.timeoutMs = timeoutError

  const newPassword = values.newPassword
  const hasNewPassword = newPassword.trim().length > 0
  if (values.provider === 'webdav' && newPassword.length > 0 && !hasNewPassword) {
    errors.password = 'WebDAV 密码不能为空'
  }
  if (
    mode === 'testConnection' &&
    values.provider === 'webdav' &&
    !hasNewPassword &&
    !(values.hasPassword && !values.clearPassword)
  ) {
    errors.password = '请输入 WebDAV 密码后再测试连接'
  }

  if (mode === 'save') {
    const passphraseProvided = values.newPassphrase.length > 0
    const hasNewPassphrase = values.newPassphrase.trim().length > 0

    if (passphraseProvided && !hasNewPassphrase) {
      errors.passphrase = '加密口令不能为空'
    } else if (hasNewPassphrase) {
      if (!values.rememberPassphrase) {
        errors.passphrase = '保存加密口令前请先勾选「记住口令」'
      } else {
        if (Array.from(values.newPassphrase).length < PASSPHRASE_MIN_LENGTH) {
          errors.passphrase = `加密口令至少需要 ${PASSPHRASE_MIN_LENGTH} 位`
        }
        if (values.confirmPassphrase !== values.newPassphrase) {
          errors.confirmPassphrase = '两次输入的口令不一致'
        }
      }
    } else if (values.confirmPassphrase.length > 0) {
      errors.confirmPassphrase = '两次输入的口令不一致'
    }

    if (
      values.rememberPassphrase &&
      !hasNewPassphrase &&
      !values.clearPassphrase &&
      !values.hasPassphrase
    ) {
      if (!errors.passphrase) {
        errors.passphrase = `请设置至少 ${PASSPHRASE_MIN_LENGTH} 位的加密口令`
      }
    }

    const finalHasPassword = newPassword.trim().length > 0 && !values.clearPassword
      ? true
      : Boolean(values.hasPassword) && !values.clearPassword
    const finalHasPassphrase = values.rememberPassphrase && !values.clearPassphrase &&
      (hasNewPassphrase || Boolean(values.hasPassphrase))

    if (values.enable) {
      if (values.provider === 'webdav' && !finalHasPassword) {
        errors.password = '启用自动备份前请先设置 WebDAV 密码'
      }
      if (!values.rememberPassphrase || !finalHasPassphrase) {
        errors.rememberPassphrase =
          '自动备份需要先记住加密口令；未记住时只能手动输入口令备份'
      }
    }
  }

  return errors
}

export function hasCloudBackupFormErrors(errors: CloudBackupFormErrors): boolean {
  return Object.keys(errors).length > 0
}

function integerOrNull(value: number | string): number | null {
  const parsed = parseInteger(value)
  return parsed
}

export function buildCloudBackupSaveInput(
  values: CloudBackupFormValues,
  id: string | null,
  enabled: boolean,
): SaveCloudBackupConfigInput {
  const provider = values.provider
  const endpoint = values.endpoint.trim()
  const allowInsecureHttp =
    provider === 'webdav' && isInsecureHttpEndpoint(endpoint) ? values.allowInsecureHttp : false

  return {
    id: id ?? null,
    provider,
    label: values.label.trim(),
    endpoint,
    remotePath: normalizeRemotePathInput(values.remotePath),
    username: provider === 'webdav' ? values.username.trim() || null : null,
    intervalMinutes: integerOrNull(values.intervalMinutes),
    retentionCount: integerOrNull(values.retentionCount),
    retentionDays: integerOrNull(values.retentionDays),
    includeRagIndex: values.includeRagIndex,
    timeoutMs: integerOrNull(values.timeoutMs),
    enabled,
    allowInsecureHttp,
  }
}

export function configViewToSaveInput(
  config: CloudBackupConfigView,
  enabled = config.enabled,
): SaveCloudBackupConfigInput {
  return {
    id: config.id,
    provider: config.provider,
    label: config.label,
    endpoint: config.endpoint,
    remotePath: config.remote_path,
    username: config.provider === 'webdav' ? config.username : null,
    intervalMinutes: config.interval_minutes,
    retentionCount: config.retention_count,
    retentionDays: config.retention_days,
    includeRagIndex: config.include_rag_index,
    timeoutMs: config.timeout_ms,
    enabled,
    allowInsecureHttp: config.allow_insecure_http,
  }
}

export interface CloudBackupCredentialPlan {
  setPassword: string | null
  clearPassword: boolean
  setPassphrase: string | null
  clearPassphrase: boolean
}

export function resolveCloudBackupCredentialPlan(
  values: CloudBackupFormValues,
  existing: CloudBackupConfigView | null,
): CloudBackupCredentialPlan {
  const plan: CloudBackupCredentialPlan = {
    setPassword: null,
    clearPassword: false,
    setPassphrase: null,
    clearPassphrase: false,
  }

  if (values.provider === 'webdav') {
    if (values.newPassword.trim().length > 0 && !values.clearPassword) {
      plan.setPassword = values.newPassword
    } else if (existing?.has_password && values.clearPassword) {
      plan.clearPassword = true
    }
  } else if (existing?.has_password) {
    plan.clearPassword = true
  }

  if (values.newPassphrase.trim().length > 0 && values.clearPassphrase) {
    plan.setPassphrase = null
  } else if (values.rememberPassphrase && values.newPassphrase.trim().length > 0) {
    plan.setPassphrase = values.newPassphrase
  } else if (existing?.has_passphrase && (!values.rememberPassphrase || values.clearPassphrase)) {
    plan.clearPassphrase = true
  }

  return plan
}

export function formatCloudBackupBytes(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value) || value < 0) return '—'
  return formatFileSize(value)
}

export function formatCloudBackupTime(value: string | null | undefined): string {
  if (!value) return '—'
  const formatted = formatDate(value)
  return formatted || '—'
}

export function formatCloudBackupDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms) || ms < 0) return '—'
  if (ms < 1000) return `${Math.round(ms)} 毫秒`

  const exactSeconds = ms / 1000
  if (exactSeconds < 10) {
    const text = exactSeconds.toFixed(1).replace(/\.0$/, '')
    return `${text} 秒`
  }

  const totalSeconds = Math.round(exactSeconds)
  if (totalSeconds < 60) return `${totalSeconds} 秒`

  const totalMinutes = Math.floor(totalSeconds / 60)
  const seconds = totalSeconds % 60
  if (totalMinutes < 60) {
    return seconds === 0 ? `${totalMinutes} 分钟` : `${totalMinutes} 分 ${seconds} 秒`
  }

  const hours = Math.floor(totalMinutes / 60)
  const minutes = totalMinutes % 60
  return minutes === 0 ? `${hours} 小时` : `${hours} 小时 ${minutes} 分`
}

export function formatCloudBackupInterval(minutes: number): string {
  if (!Number.isFinite(minutes) || minutes < 0) return '—'
  if (minutes < 60) return `${minutes} 分钟`
  if (minutes % 1440 === 0) return `${minutes / 1440} 天`
  if (minutes % 60 === 0) return `${minutes / 60} 小时`
  return `${Math.floor(minutes / 60)} 小时 ${minutes % 60} 分钟`
}

export function formatRetentionPolicy(
  config: Pick<CloudBackupConfigView, 'retention_count' | 'retention_days'>,
): string {
  const keep = `保留最近 ${config.retention_count} 份`
  const protect =
    config.retention_days > 0
      ? `${config.retention_days} 天内不清理`
      : '不设保护天数'
  return `${keep}，${protect}`
}

export function formatCloudBackupCountsSummary(counts: CloudBackupCounts): string {
  return (
    `课程 ${formatNumber(counts.course_count)} · 知识点 ${formatNumber(counts.knowledge_point_count)}` +
    ` · 笔记 ${formatNumber(counts.note_count)}`
  )
}

export function formatCloudBackupProvider(provider: string): string {
  switch (provider) {
    case 'webdav':
      return 'WebDAV'
    case 'folder':
      return '本地同步文件夹'
    case 's3':
      return 'S3 兼容对象存储（后续版本开放）'
    default:
      return provider || '未知服务'
  }
}

export function formatCloudBackupCredentialState(state: string): string {
  switch (state) {
    case 'ok':
      return '凭据已就绪'
    case 'password_missing':
      return '需要重新输入 WebDAV 密码'
    case 'passphrase_missing':
      return '需要重新输入加密口令'
    default:
      return '凭据状态未知'
  }
}

export function formatCloudBackupRunStatus(status: string): string {
  switch (status) {
    case 'running':
      return '进行中'
    case 'succeeded':
      return '成功'
    case 'failed':
      return '失败'
    case 'skipped':
      return '已跳过'
    case 'cancelled':
      return '已取消'
    case 'interrupted':
      return '已中断'
    default:
      return status || '未知'
  }
}

export function formatCloudBackupRunTrigger(trigger: string): string {
  switch (trigger) {
    case 'manual':
      return '手动备份'
    case 'schedule':
      return '自动调度'
    case 'startup':
      return '启动恢复'
    case 'retry':
      return '自动重试'
    default:
      return trigger || '未知触发'
  }
}

export function formatCloudBackupPhase(phase: string): string {
  switch (phase) {
    case 'preparing':
      return '准备中'
    case 'snapshot':
      return '生成快照'
    case 'encrypt':
      return '加密'
    case 'upload':
      return '上传'
    case 'manifest':
      return '更新清单'
    case 'prune':
      return '清理旧快照'
    case 'download':
      return '下载'
    case 'downloading':
      return '下载中'
    case 'verify':
      return '校验'
    case 'decrypt':
      return '解密'
    case 'restore':
      return '恢复'
    case 'restoring':
      return '恢复中'
    case 'rebuild':
      return '重建索引'
    default:
      return phase || '处理中'
  }
}

export function getBackupStageText(): string {
  return BACKUP_STAGE_STEPS.map((step) => step.label).join(' → ')
}

export function getRestoreStageText(): string {
  return RESTORE_STAGE_STEPS.map((step) => step.label).join(' → ')
}

export function getBackupStageIndex(phase: string): number {
  return BACKUP_STAGE_STEPS.findIndex((step) => step.key === phase)
}

export function getRestoreStageIndex(phase: string): number {
  if (phase === 'restoring') return 3
  return RESTORE_STAGE_STEPS.findIndex((step) => step.key === phase)
}

export function clampCloudBackupPercent(processedBytes: number, totalBytes: number): number {
  if (
    !Number.isFinite(processedBytes) ||
    !Number.isFinite(totalBytes) ||
    totalBytes <= 0 ||
    processedBytes <= 0
  ) {
    return 0
  }
  return Math.min(100, Math.max(0, Math.floor((processedBytes / totalBytes) * 100)))
}

export function isSnapshotSchemaIncompatible(
  meta: Pick<CloudBackupSnapshotMeta, 'schema_version'>,
  currentSchemaVersion = CURRENT_SCHEMA_VERSION,
): boolean {
  return meta.schema_version > currentSchemaVersion
}

export function isOtherDeviceSnapshot(
  meta: Pick<CloudBackupSnapshotMeta, 'device_id'>,
  currentDeviceId: string | null | undefined,
): boolean {
  const current = currentDeviceId?.trim()
  if (!current) return true
  return meta.device_id.trim() !== current
}

function timestampValue(value: string | null | undefined): number {
  if (!value) return Number.NEGATIVE_INFINITY
  const timestamp = Date.parse(value)
  return Number.isNaN(timestamp) ? Number.NEGATIVE_INFINITY : timestamp
}

export function sortCloudBackupSnapshots(
  snapshots: CloudBackupSnapshotMeta[],
): CloudBackupSnapshotMeta[] {
  return [...snapshots].sort((left, right) => {
    const timeDiff = timestampValue(right.created_at) - timestampValue(left.created_at)
    if (timeDiff !== 0) return timeDiff
    return right.id.localeCompare(left.id)
  })
}

export function sortRemoteCloudBackupDevices(
  devices: RemoteCloudBackupDevice[],
): RemoteCloudBackupDevice[] {
  return devices
    .map((device) => ({
      ...device,
      snapshots: sortCloudBackupSnapshots(device.snapshots),
    }))
    .sort((left, right) => {
      if (left.is_current_device !== right.is_current_device) {
        return left.is_current_device ? -1 : 1
      }
      const leftLatest = timestampValue(left.latest_backup_at)
      const rightLatest = timestampValue(right.latest_backup_at)
      if (leftLatest !== rightLatest) return rightLatest - leftLatest
      return left.device_id.localeCompare(right.device_id)
    })
}

export function isLatestDeviceSnapshot(
  snapshot: Pick<CloudBackupSnapshotMeta, 'id'>,
  device: Pick<RemoteCloudBackupDevice, 'snapshots'>,
): boolean {
  const sorted = sortCloudBackupSnapshots(device.snapshots)
  return sorted.length > 0 && sorted[0].id === snapshot.id
}

export function formatSnapshotDeviceLabel(
  meta: Pick<CloudBackupSnapshotMeta, 'device_label' | 'device_id'>,
): string {
  const label = meta.device_label.trim()
  return label || meta.device_id.trim() || '未知设备'
}

export function buildOtherDeviceRestoreWarning(deviceLabel: string): string {
  const label = deviceLabel.trim() || '其他设备'
  return `该快照来自设备 ${label}，恢复会覆盖本机数据`
}

export function buildDeleteSnapshotConfirmMessage(isLatest: boolean): string {
  if (!isLatest) return DELETE_SNAPSHOT_CONFIRM_MESSAGE
  return `${DELETE_SNAPSHOT_CONFIRM_MESSAGE} 这是该设备最新的一份快照，建议至少保留最近一份。`
}

export function formatCloudBackupRestoreSuccessMessage(result: CloudRestoreResult): string {
  const sourceDevice = result.source_device_label.trim() || result.source_device_id
  return (
    `已从云端快照恢复（来源设备：${sourceDevice}，恢复时间：${formatCloudBackupTime(result.restored_at)}）。` +
    `恢复前的数据已保存为安全副本：${result.safety_backup_path}。` +
    '云端备份已暂停，设备 ID 已重新生成，需重新确认配置后启用；应用即将重新加载以读取恢复后的数据…'
  )
}
