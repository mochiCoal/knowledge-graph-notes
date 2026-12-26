import { describe, expect, it } from 'vitest'
import {
  BACKUP_STAGE_STEPS,
  CONFIG_DELETE_CONFIRM_MESSAGE,
  CURRENT_SCHEMA_VERSION,
  DEFAULT_CLOUD_BACKUP_LABEL,
  DEFAULT_CLOUD_BACKUP_REMOTE_PATH,
  DEFAULT_INTERVAL_MINUTES,
  DEFAULT_RETENTION_COUNT,
  DEFAULT_RETENTION_DAYS,
  DEFAULT_TIMEOUT_MS,
  DELETE_SNAPSHOT_CONFIRM_MESSAGE,
  ENABLE_BACKUP_CONFIRM_MESSAGE,
  ENABLE_FOLDER_BACKUP_CONFIRM_MESSAGE,
  INCLUDE_RAG_INDEX_CONFIRM_TITLE,
  INCLUDE_RAG_INDEX_WARNING,
  INSECURE_HTTP_CONFIRM_LABEL,
  INSECURE_HTTP_WARNING,
  PAUSE_BACKUP_CONFIRM_MESSAGE,
  RESTORE_CONFIRM_MESSAGE,
  RESTORE_STAGE_STEPS,
  SET_PASSPHRASE_CONFIRM_MESSAGE,
  SNAPSHOTS_EMPTY_TEXT,
  UNCONFIGURED_PRIVACY_NOTE,
  buildCloudBackupErrorDetails,
  formatCloudBackupRestoreSuccessMessage,
  getEnableBackupConfirmMessage,
  buildCloudBackupSaveInput,
  buildDeleteSnapshotConfirmMessage,
  buildOtherDeviceRestoreWarning,
  clampCloudBackupPercent,
  configViewToSaveInput,
  createCloudBackupFormValues,
  deriveCloudBackupPanelState,
  formatCloudBackupBytes,
  formatCloudBackupCountsSummary,
  formatCloudBackupCredentialState,
  formatCloudBackupDuration,
  formatCloudBackupInterval,
  formatCloudBackupPhase,
  formatCloudBackupProvider,
  formatCloudBackupRunStatus,
  formatCloudBackupRunTrigger,
  formatCloudBackupTime,
  formatRetentionPolicy,
  formatSnapshotDeviceLabel,
  getBackupStageIndex,
  getBackupStageText,
  getCloudBackupErrorGuide,
  getCloudBackupPanelPresentation,
  getRestoreStageIndex,
  getRestoreStageText,
  hasCloudBackupFormErrors,
  isAbsoluteFolderPath,
  isInsecureHttpEndpoint,
  isLatestDeviceSnapshot,
  isOtherDeviceSnapshot,
  isSnapshotSchemaIncompatible,
  normalizeRemotePathInput,
  resolveCloudBackupCredentialPlan,
  sanitizeCloudBackupText,
  sortCloudBackupSnapshots,
  sortRemoteCloudBackupDevices,
  urlQueryContainsCredentials,
  validateCloudBackupForm,
  type CloudBackupFormValues,
} from '@/utils/cloudBackup'
import type {
  CloudBackupConfigView,
  CloudBackupSnapshotMeta,
  CloudRestoreResult,
  RemoteCloudBackupDevice,
} from '@/types/cloudBackup'

function baseConfig(overrides: Partial<CloudBackupConfigView> = {}): CloudBackupConfigView {
  return {
    id: 'cfg-1',
    provider: 'webdav',
    label: '我的云端备份',
    endpoint: 'https://dav.example.com/dav',
    remote_path: 'knowledge-graph-notes',
    username: 'alice',
    encryption_mode: 'aes-256-gcm',
    enabled: true,
    interval_minutes: 60,
    retention_count: 10,
    retention_days: 7,
    include_rag_index: false,
    timeout_ms: 60_000,
    allow_insecure_http: false,
    has_password: true,
    has_passphrase: true,
    device_id: 'device-1',
    device_label: '本机',
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    ...overrides,
  }
}

function validForm(overrides: Partial<CloudBackupFormValues> = {}): CloudBackupFormValues {
  return {
    ...createCloudBackupFormValues(null),
    endpoint: 'https://dav.example.com/dav',
    newPassword: 'app-password',
    newPassphrase: 'correct-horse-battery',
    confirmPassphrase: 'correct-horse-battery',
    rememberPassphrase: true,
    ...overrides,
  }
}

function snapshot(overrides: Partial<CloudBackupSnapshotMeta> = {}): CloudBackupSnapshotMeta {
  return {
    format: 1,
    id: 'snap-1',
    file: 'snap-1.kgnbak',
    size_bytes: 2048,
    sha256: 'abc',
    content_fingerprint: 'fp',
    created_at: '2026-06-01T10:00:00Z',
    app_version: '0.1.0',
    schema_version: 4,
    device_id: 'device-1',
    device_label: '本机',
    counts: {
      course_count: 1,
      knowledge_point_count: 2,
      note_count: 3,
      tag_count: 4,
      relation_count: 5,
    },
    encryption: { alg: 'aes-256-gcm', compression: 'zstd' },
    ...overrides,
  }
}

describe('云端备份面板状态推导', () => {
  it('覆盖未配置、已暂停、已启用、备份中、恢复中、失败与凭据缺失', () => {
    const base = {
      configured: true,
      enabled: false,
      credentialState: 'ok',
      activeTaskKind: null,
      restoring: false,
      lastError: null,
    }
    expect(deriveCloudBackupPanelState({ ...base, configured: false })).toBe('unconfigured')
    expect(deriveCloudBackupPanelState(base)).toBe('disabled')
    expect(deriveCloudBackupPanelState({ ...base, enabled: true })).toBe('enabled')
    expect(deriveCloudBackupPanelState({ ...base, activeTaskKind: 'backup' })).toBe('running')
    expect(deriveCloudBackupPanelState({ ...base, activeTaskKind: 'restore' })).toBe('restoring')
    expect(deriveCloudBackupPanelState({ ...base, restoring: true })).toBe('restoring')
    expect(deriveCloudBackupPanelState({ ...base, lastError: '  NETWORK_UNAVAILABLE  ' })).toBe(
      'failed',
    )
    expect(deriveCloudBackupPanelState({ ...base, credentialState: 'password_missing' })).toBe(
      'credentialMissing',
    )
    expect(deriveCloudBackupPanelState({ ...base, credentialState: 'passphrase_missing' })).toBe(
      'credentialMissing',
    )
  })

  it('空白 lastError 不算失败，恢复中优先于备份中与凭据缺失', () => {
    const base = {
      configured: true,
      enabled: true,
      credentialState: 'passphrase_missing',
      activeTaskKind: 'backup',
      lastError: '   ',
    }
    expect(deriveCloudBackupPanelState(base)).toBe('running')
    expect(deriveCloudBackupPanelState({ ...base, activeTaskKind: 'restore' })).toBe('restoring')
    expect(deriveCloudBackupPanelState({ ...base, activeTaskKind: null })).toBe('credentialMissing')
  })

  it('每种状态都有标签、色调与说明', () => {
    const states = [
      'unconfigured',
      'disabled',
      'enabled',
      'running',
      'restoring',
      'failed',
      'credentialMissing',
    ] as const
    for (const state of states) {
      const presentation = getCloudBackupPanelPresentation(state)
      expect(presentation.label.length).toBeGreaterThan(0)
      expect(presentation.description.length).toBeGreaterThan(0)
      expect(['neutral', 'accent', 'success', 'warning', 'danger']).toContain(presentation.tone)
    }
    expect(getCloudBackupPanelPresentation('enabled').tone).toBe('success')
    expect(getCloudBackupPanelPresentation('failed').tone).toBe('danger')
    expect(getCloudBackupPanelPresentation('credentialMissing').tone).toBe('warning')
  })
})

describe('云端备份错误码映射', () => {
  it('覆盖全部约定错误码且含标题、建议、操作与按钮文案', () => {
    const expected: Record<string, string> = {
      CLOUD_BACKUP_NOT_CONFIGURED: 'openSettings',
      CLOUD_BACKUP_DISABLED: 'openSettings',
      UNSUPPORTED_PROVIDER: 'openSettings',
      CREDENTIAL_NOT_FOUND: 'checkCredentials',
      CREDENTIAL_STORE_FAILED: 'retry',
      CLOUD_AUTH_FAILED: 'checkCredentials',
      CLOUD_UNREACHABLE: 'retry',
      CLOUD_TIMEOUT: 'retry',
      CLOUD_RATE_LIMITED: 'retry',
      CLOUD_QUOTA_EXCEEDED: 'cleanupSnapshots',
      CLOUD_PATH_INVALID: 'openSettings',
      CLOUD_CONFLICT: 'openSettings',
      CLOUD_LOCKED: 'retry',
      CLOUD_BUSY: 'none',
      PASSPHRASE_REQUIRED: 'enterPassphrase',
      PASSPHRASE_INVALID: 'enterPassphrase',
      SNAPSHOT_NOT_FOUND: 'refreshSnapshots',
      SNAPSHOT_CORRUPTED: 'chooseSnapshot',
      SNAPSHOT_INCOMPATIBLE: 'upgrade',
      RESTORE_FAILED: 'retry',
      VALIDATION_FAILED: 'openSettings',
      NETWORK_UNAVAILABLE: 'retry',
      ENCRYPTION_FAILED: 'retry',
    }
    for (const [code, action] of Object.entries(expected)) {
      const guide = getCloudBackupErrorGuide(code)
      expect(guide.title).not.toBe('操作失败，请稍后重试')
      expect(guide.guidance.length).toBeGreaterThan(0)
      expect(guide.action).toBe(action)
      if (action !== 'none') expect(guide.actionLabel.length).toBeGreaterThan(0)
    }
    expect(getCloudBackupErrorGuide('RUN_INTERRUPTED').action).toBe('retry')
  })

  it('错误码大小写与空白归一化，未知或缺失时使用兜底', () => {
    expect(getCloudBackupErrorGuide('  cloud_timeout ').title).toBe('云端请求超时')
    expect(getCloudBackupErrorGuide('NOT_A_REAL_CODE')).toEqual({
      title: '操作失败，请稍后重试',
      guidance: '请稍后重试；如问题持续，请检查云端备份配置与网络。',
      action: 'retry',
      actionLabel: '重试',
    })
    expect(getCloudBackupErrorGuide(null)).toEqual(getCloudBackupErrorGuide(''))
  })
})

describe('云端备份文本脱敏', () => {
  it('移除 URL 内嵌凭据、Authorization、Bearer 与敏感查询参数', () => {
    expect(
      sanitizeCloudBackupText(
        '请求 https://alice:secret@dav.example.com/dav?token=abc123&foo=bar 失败',
      ),
    ).toBe('请求 https://***@dav.example.com/dav?token=***&foo=bar 失败')

    expect(sanitizeCloudBackupText('Authorization: Basic dXNlcjpwYXNz')).toBe('Authorization: ***')
    expect(sanitizeCloudBackupText('Bearer eyJhbGciOi.payload.sig')).toBe('Bearer ***')
  })

  it('移除密码与口令键值对，包括引号包裹的值', () => {
    expect(sanitizeCloudBackupText('password=hunter2 error')).toBe('password=*** error')
    expect(sanitizeCloudBackupText('passphrase: "exact horse battery"')).toBe(
      'passphrase: ***',
    )
    const details = buildCloudBackupErrorDetails('CLOUD_AUTH_FAILED', 'user=alice&pwd=abc')
    expect(details).toBe('CLOUD_AUTH_FAILED: user=alice&pwd=***')
    expect(details).not.toContain('abc')
  })

  it('超长文本按字符截断并追加省略号', () => {
    const long = '错'.repeat(20)
    const sanitized = sanitizeCloudBackupText(long, 10)
    expect(Array.from(sanitized)).toHaveLength(11)
    expect(sanitized.endsWith('…')).toBe(true)
  })

  it('错误详情无错误码时仅保留脱敏后的消息', () => {
    expect(buildCloudBackupErrorDetails(null, '  无法连接  ')).toBe('无法连接')
  })
})

describe('云端备份表单默认值与校验', () => {
  it('未配置时使用默认值且凭据与记住口令默认关闭', () => {
    const values = createCloudBackupFormValues(null)
    expect(values).toMatchObject({
      provider: 'webdav',
      label: DEFAULT_CLOUD_BACKUP_LABEL,
      endpoint: '',
      remotePath: DEFAULT_CLOUD_BACKUP_REMOTE_PATH,
      username: '',
      intervalMinutes: DEFAULT_INTERVAL_MINUTES,
      retentionCount: DEFAULT_RETENTION_COUNT,
      retentionDays: DEFAULT_RETENTION_DAYS,
      timeoutMs: DEFAULT_TIMEOUT_MS,
      allowInsecureHttp: false,
      includeRagIndex: false,
      hasPassword: false,
      hasPassphrase: false,
      newPassword: '',
      clearPassword: false,
      newPassphrase: '',
      confirmPassphrase: '',
      rememberPassphrase: false,
      clearPassphrase: false,
      enable: false,
    })
  })

  it('已有配置时回填非敏感字段且不回显密码口令', () => {
    const config = baseConfig({ provider: 'folder', endpoint: 'D:\\sync', enabled: true })
    const values = createCloudBackupFormValues(config)
    expect(values.provider).toBe('folder')
    expect(values.endpoint).toBe('D:\\sync')
    expect(values.hasPassword).toBe(true)
    expect(values.hasPassphrase).toBe(true)
    expect(values.rememberPassphrase).toBe(true)
    expect(values.enable).toBe(true)
    expect(values.newPassword).toBe('')
    expect(values.newPassphrase).toBe('')
  })

  it('合法 WebDAV 与 Folder 表单通过校验', () => {
    expect(validateCloudBackupForm(validForm({ enable: true }))).toEqual({})
    expect(
      validateCloudBackupForm(
        validForm({
          provider: 'folder',
          endpoint: 'D:\\sync\\kgn',
          newPassword: '',
          username: '\u0001ignored',
        }),
      ),
    ).toEqual({})
    expect(
      validateCloudBackupForm(
        validForm({ provider: 'folder', endpoint: '/home/user/sync', newPassword: '' }),
      ),
    ).toEqual({})
  })

  it('provider 非法时提示不支持', () => {
    const errors = validateCloudBackupForm(
      validForm({ provider: 's3' as unknown as CloudBackupFormValues['provider'] }),
    )
    expect(errors.provider).toBe('当前版本不支持该云服务，请选择 WebDAV 或同步文件夹')
  })

  it('校验配置名称长度在 1 到 60 字符之间', () => {
    expect(validateCloudBackupForm(validForm({ label: '   ' })).label).toBe(
      '配置名称长度需为 1 到 60 个字符',
    )
    expect(validateCloudBackupForm(validForm({ label: '名'.repeat(61) })).label).toBe(
      '配置名称长度需为 1 到 60 个字符',
    )
    expect(validateCloudBackupForm(validForm({ label: '名'.repeat(60) })).label).toBeUndefined()
  })

  it('校验 WebDAV 地址格式、内嵌凭据、端口与凭据查询参数', () => {
    expect(validateCloudBackupForm(validForm({ endpoint: '' })).endpoint).toBe(
      'WebDAV 地址不能为空',
    )
    expect(validateCloudBackupForm(validForm({ endpoint: 'https://a b.com' })).endpoint).toBe(
      'WebDAV 地址不能包含空白或控制字符',
    )
    expect(validateCloudBackupForm(validForm({ endpoint: 'ftp://example.com' })).endpoint).toBe(
      'WebDAV 地址必须是 http(s) 绝对地址',
    )
    expect(validateCloudBackupForm(validForm({ endpoint: 'https://' })).endpoint).toBe(
      'WebDAV 地址缺少主机名',
    )
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://user:pass@dav.example.com' }))
        .endpoint,
    ).toBe('WebDAV 地址不能内嵌用户名或密码，请使用单独的账号与密码字段')
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://dav.example.com:70000' })).endpoint,
    ).toBe('WebDAV 地址端口无效')
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://dav.example.com:0' })).endpoint,
    ).toBe('WebDAV 地址端口无效')
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://dav.example.com?api_key=x' }))
        .endpoint,
    ).toBe('WebDAV 地址的查询参数不能携带凭据')
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://dav.example.com?Pass-Word=x' }))
        .endpoint,
    ).toBe('WebDAV 地址的查询参数不能携带凭据')
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://dav.example.com?key=x' })).endpoint,
    ).toBe('WebDAV 地址的查询参数不能携带凭据')
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://dav.example.com?foo=bar' })).endpoint,
    ).toBeUndefined()
    expect(
      validateCloudBackupForm(validForm({ endpoint: 'https://[::1]:8443/dav' })).endpoint,
    ).toBeUndefined()
  })

  it('非本机 HTTP 需要确认允许不安全连接，本机 HTTP 直接允许', () => {
    const remoteHttp = validForm({ endpoint: 'http://192.168.1.5/dav' })
    const errors = validateCloudBackupForm(remoteHttp)
    expect(errors.endpoint).toBeUndefined()
    expect(errors.allowInsecureHttp).toBe('请先确认允许不安全连接后再保存')

    expect(validateCloudBackupForm({ ...remoteHttp, allowInsecureHttp: true })).toEqual({})
    expect(validateCloudBackupForm(validForm({ endpoint: 'http://localhost:8080/dav' }))).toEqual({})
    expect(validateCloudBackupForm(validForm({ endpoint: 'http://127.0.0.1/dav' }))).toEqual({})
    expect(validateCloudBackupForm(validForm({ endpoint: 'http://[::1]/dav' }))).toEqual({})
    expect(isInsecureHttpEndpoint('http://dav.example.com/dav')).toBe(true)
    expect(isInsecureHttpEndpoint('http://localhost/dav')).toBe(false)
    expect(isInsecureHttpEndpoint('https://dav.example.com/dav')).toBe(false)
    expect(isInsecureHttpEndpoint('http://user@dav.example.com/dav')).toBe(false)
  })

  it('校验同步文件夹绝对路径与控制字符', () => {
    expect(validateCloudBackupForm(validForm({ provider: 'folder', endpoint: '' })).endpoint).toBe(
      '同步文件夹路径不能为空',
    )
    expect(
      validateCloudBackupForm(validForm({ provider: 'folder', endpoint: 'D:\\sync\u0007' }))
        .endpoint,
    ).toBe('同步文件夹路径不能包含控制字符')
    expect(
      validateCloudBackupForm(validForm({ provider: 'folder', endpoint: 'relative/sync' })).endpoint,
    ).toBe('同步文件夹必须使用绝对路径')
    expect(isAbsoluteFolderPath('C:\\sync')).toBe(true)
    expect(isAbsoluteFolderPath('D:/sync')).toBe(true)
    expect(isAbsoluteFolderPath('\\\\server\\share')).toBe(true)
    expect(isAbsoluteFolderPath('/home/user')).toBe(true)
    expect(isAbsoluteFolderPath('sync')).toBe(false)
  })

  it('校验远端路径片段与绝对路径前缀', () => {
    expect(validateCloudBackupForm(validForm({ remotePath: '  ' })).remotePath).toBe(
      '远端路径不能为空',
    )
    expect(validateCloudBackupForm(validForm({ remotePath: 'a\\b' })).remotePath).toBe(
      '远端路径不能包含反斜杠',
    )
    expect(validateCloudBackupForm(validForm({ remotePath: '/a/b' })).remotePath).toBe(
      '远端路径不能是绝对路径',
    )
    expect(validateCloudBackupForm(validForm({ remotePath: 'a/../b' })).remotePath).toBe(
      '远端路径不能包含 .. 或 . 片段',
    )
    expect(validateCloudBackupForm(validForm({ remotePath: './a' })).remotePath).toBe(
      '远端路径不能包含 .. 或 . 片段',
    )
    expect(validateCloudBackupForm(validForm({ remotePath: 'C:/backup' })).remotePath).toBe(
      '远端路径不能包含绝对路径前缀',
    )
    expect(validateCloudBackupForm(validForm({ remotePath: 'a//b/' })).remotePath).toBeUndefined()
    expect(normalizeRemotePathInput('  a//b/ ')).toBe('a/b')
  })

  it('WebDAV 用户名不能包含控制字符，Folder 忽略用户名', () => {
    expect(validateCloudBackupForm(validForm({ username: 'bad\u0000name' })).username).toBe(
      'WebDAV 用户名不能包含控制字符',
    )
    expect(
      validateCloudBackupForm(validForm({ provider: 'folder', endpoint: '/sync', username: '\u0000' }))
        .username,
    ).toBeUndefined()
  })

  it('校验间隔、保留份数、保护天数与超时的整数边界', () => {
    expect(validateCloudBackupForm(validForm({ intervalMinutes: 4 })).intervalMinutes).toBe(
      '自动备份间隔（分钟）必须是 5 到 10080 之间的整数',
    )
    expect(validateCloudBackupForm(validForm({ intervalMinutes: 10081 })).intervalMinutes).toBe(
      '自动备份间隔（分钟）必须是 5 到 10080 之间的整数',
    )
    expect(validateCloudBackupForm(validForm({ intervalMinutes: 1.5 })).intervalMinutes).toBeDefined()
    expect(validateCloudBackupForm(validForm({ intervalMinutes: ' 60 ' })).intervalMinutes).toBeUndefined()
    expect(validateCloudBackupForm(validForm({ intervalMinutes: 5 })).intervalMinutes).toBeUndefined()
    expect(validateCloudBackupForm(validForm({ intervalMinutes: 10080 })).intervalMinutes).toBeUndefined()

    expect(validateCloudBackupForm(validForm({ retentionCount: 0 })).retentionCount).toBe(
      '保留份数必须是 1 到 100 之间的整数',
    )
    expect(validateCloudBackupForm(validForm({ retentionCount: 101 })).retentionCount).toBeDefined()
    expect(validateCloudBackupForm(validForm({ retentionCount: 100 })).retentionCount).toBeUndefined()

    expect(validateCloudBackupForm(validForm({ retentionDays: -1 })).retentionDays).toBe(
      '保护天数必须是 0 到 3650 之间的整数',
    )
    expect(validateCloudBackupForm(validForm({ retentionDays: 3651 })).retentionDays).toBeDefined()
    expect(validateCloudBackupForm(validForm({ retentionDays: 0 })).retentionDays).toBeUndefined()
    expect(validateCloudBackupForm(validForm({ retentionDays: 'abc' })).retentionDays).toBeDefined()

    expect(validateCloudBackupForm(validForm({ timeoutMs: 999 })).timeoutMs).toBe(
      '请求超时（毫秒）必须是 1000 到 600000 之间的整数',
    )
    expect(validateCloudBackupForm(validForm({ timeoutMs: 600001 })).timeoutMs).toBeDefined()
    expect(validateCloudBackupForm(validForm({ timeoutMs: 1000 })).timeoutMs).toBeUndefined()
    expect(validateCloudBackupForm(validForm({ timeoutMs: 600000 })).timeoutMs).toBeUndefined()
  })

  it('校验 WebDAV 密码空白、测试连接密码要求与清除密码', () => {
    expect(validateCloudBackupForm(validForm({ newPassword: '   ' })).password).toBe(
      'WebDAV 密码不能为空',
    )
    const testForm = validForm({ newPassword: '', hasPassword: false })
    expect(validateCloudBackupForm(testForm, { mode: 'testConnection' }).password).toBe(
      '请输入 WebDAV 密码后再测试连接',
    )
    expect(
      validateCloudBackupForm(
        { ...testForm, hasPassword: true },
        { mode: 'testConnection' },
      ).password,
    ).toBeUndefined()
    expect(
      validateCloudBackupForm(
        { ...testForm, hasPassword: true, clearPassword: true },
        { mode: 'testConnection' },
      ).password,
    ).toBe('请输入 WebDAV 密码后再测试连接')
    expect(
      validateCloudBackupForm(
        validForm({ provider: 'folder', endpoint: '/sync', newPassword: '' }),
        { mode: 'testConnection' },
      ),
    ).toEqual({})
  })

  it('校验口令长度、二次确认、记住开关与保存前提示', () => {
    expect(validateCloudBackupForm(validForm({ newPassphrase: '   ', confirmPassphrase: '   ' })).passphrase).toBe(
      '加密口令不能为空',
    )
    expect(
      validateCloudBackupForm(
        validForm({ newPassphrase: 'short', confirmPassphrase: 'short' }),
      ).passphrase,
    ).toBe('加密口令至少需要 12 位')
    expect(
      validateCloudBackupForm(
        validForm({ newPassphrase: 'correct-horse-battery', confirmPassphrase: 'mismatch' }),
      ).confirmPassphrase,
    ).toBe('两次输入的口令不一致')
    expect(validateCloudBackupForm(validForm({ rememberPassphrase: false })).passphrase).toBe(
      '保存加密口令前请先勾选「记住口令」',
    )
    expect(
      validateCloudBackupForm(
        validForm({
          newPassphrase: '',
          confirmPassphrase: '',
          hasPassphrase: false,
          rememberPassphrase: true,
        }),
      ).passphrase,
    ).toBe('请设置至少 12 位的加密口令')
    expect(
      validateCloudBackupForm(
        validForm({ newPassphrase: '', confirmPassphrase: 'extra', rememberPassphrase: true }),
      ).confirmPassphrase,
    ).toBe('两次输入的口令不一致')
  })

  it('启用自动备份要求 WebDAV 密码与已记住的口令', () => {
    expect(validateCloudBackupForm(validForm({ newPassword: '', enable: true })).password).toBe(
      '启用自动备份前请先设置 WebDAV 密码',
    )
    expect(
      validateCloudBackupForm(
        validForm({ newPassword: '', hasPassword: true, clearPassword: true, enable: true }),
      ).password,
    ).toBe('启用自动备份前请先设置 WebDAV 密码')
    expect(
      validateCloudBackupForm(
        validForm({
          newPassword: '',
          newPassphrase: '',
          confirmPassphrase: '',
          hasPassphrase: false,
          enable: true,
        }),
      ).rememberPassphrase,
    ).toBe('自动备份需要先记住加密口令；未记住时只能手动输入口令备份')
    expect(
      validateCloudBackupForm(
        validForm({
          newPassphrase: '',
          confirmPassphrase: '',
          hasPassphrase: true,
          rememberPassphrase: true,
          enable: true,
        }),
      ),
    ).toEqual({})
    expect(
      validateCloudBackupForm(
        validForm({ provider: 'folder', endpoint: '/sync', newPassword: '', enable: true }),
      ),
    ).toEqual({})
  })

  it('测试连接模式忽略名称与口令校验', () => {
    const errors = validateCloudBackupForm(
      validForm({
        label: '',
        newPassphrase: 'short',
        confirmPassphrase: 'mismatch',
        rememberPassphrase: false,
        enable: true,
      }),
      { mode: 'testConnection' },
    )
    expect(errors).toEqual({})
  })

  it('hasCloudBackupFormErrors 判断是否存在错误', () => {
    expect(hasCloudBackupFormErrors({})).toBe(false)
    expect(hasCloudBackupFormErrors({ label: 'x' })).toBe(true)
  })
})

describe('云端备份提交映射与凭据计划', () => {
  it('保存入参只包含 camelCase 非敏感字段', () => {
    const input = buildCloudBackupSaveInput(
      validForm({
        label: '  备份  ',
        endpoint: ' https://dav.example.com/dav ',
        remotePath: ' a//b ',
        username: ' alice ',
        intervalMinutes: '30',
        retentionCount: '5',
        retentionDays: '0',
        timeoutMs: '15000',
        includeRagIndex: true,
      }),
      null,
      true,
    )
    expect(input).toEqual({
      id: null,
      provider: 'webdav',
      label: '备份',
      endpoint: 'https://dav.example.com/dav',
      remotePath: 'a/b',
      username: 'alice',
      intervalMinutes: 30,
      retentionCount: 5,
      retentionDays: 0,
      includeRagIndex: true,
      timeoutMs: 15000,
      enabled: true,
      allowInsecureHttp: false,
    })
    const serialized = JSON.stringify(input)
    expect(serialized).not.toContain('app-password')
    expect(serialized).not.toContain('correct-horse-battery')
    expect(serialized).not.toContain('newPassword')
    expect(serialized).not.toContain('newPassphrase')
  })

  it('Folder 不提交用户名与不安全 HTTP 标记，HTTP 远程地址按确认值透传', () => {
    expect(
      buildCloudBackupSaveInput(
        validForm({
          provider: 'folder',
          endpoint: ' D:\\sync ',
          username: 'ignored',
          allowInsecureHttp: true,
        }),
        'cfg-1',
        false,
      ),
    ).toMatchObject({
      id: 'cfg-1',
      provider: 'folder',
      endpoint: 'D:\\sync',
      username: null,
      enabled: false,
      allowInsecureHttp: false,
    })
    expect(
      buildCloudBackupSaveInput(
        validForm({ endpoint: 'http://192.168.1.5/dav', allowInsecureHttp: true }),
        null,
        false,
      ).allowInsecureHttp,
    ).toBe(true)
    expect(
      buildCloudBackupSaveInput(
        validForm({ endpoint: 'https://dav.example.com/dav', allowInsecureHttp: true }),
        null,
        false,
      ).allowInsecureHttp,
    ).toBe(false)
  })

  it('configViewToSaveInput 转换已保存配置', () => {
    const config = baseConfig({ provider: 'folder', endpoint: '/sync', username: 'ignored' })
    expect(configViewToSaveInput(config, false)).toEqual({
      id: 'cfg-1',
      provider: 'folder',
      label: '我的云端备份',
      endpoint: '/sync',
      remotePath: 'knowledge-graph-notes',
      username: null,
      intervalMinutes: 60,
      retentionCount: 10,
      retentionDays: 7,
      includeRagIndex: false,
      timeoutMs: 60_000,
      enabled: false,
      allowInsecureHttp: false,
    })
  })

  it('凭据计划处理更换、清除、切换到文件夹与忘记口令', () => {
    const config = baseConfig()
    expect(resolveCloudBackupCredentialPlan(validForm(), config)).toEqual({
      setPassword: 'app-password',
      clearPassword: false,
      setPassphrase: 'correct-horse-battery',
      clearPassphrase: false,
    })
    expect(
      resolveCloudBackupCredentialPlan(
        validForm({ newPassword: '', newPassphrase: '', confirmPassphrase: '', rememberPassphrase: false }),
        config,
      ),
    ).toEqual({
      setPassword: null,
      clearPassword: false,
      setPassphrase: null,
      clearPassphrase: true,
    })
    expect(
      resolveCloudBackupCredentialPlan(validForm(), {
        ...config,
        has_password: false,
        has_passphrase: false,
      }),
    ).toEqual({
      setPassword: 'app-password',
      clearPassword: false,
      setPassphrase: 'correct-horse-battery',
      clearPassphrase: false,
    })
  })
})

describe('云端备份格式化与阶段文案', () => {
  it('字节、时间与耗时格式化对空值与非法值兜底', () => {
    expect(formatCloudBackupBytes(null)).toBe('—')
    expect(formatCloudBackupBytes(-1)).toBe('—')
    expect(formatCloudBackupBytes(Number.NaN)).toBe('—')
    expect(formatCloudBackupBytes(0)).toBe('0 B')
    expect(formatCloudBackupBytes(1536)).toBe('1.50 KB')

    expect(formatCloudBackupTime(null)).toBe('—')
    expect(formatCloudBackupTime('')).toBe('—')
    expect(formatCloudBackupTime('not-a-date')).toBe('—')
    expect(formatCloudBackupTime('2026-06-01T10:00:00')).not.toBe('—')

    expect(formatCloudBackupDuration(null)).toBe('—')
    expect(formatCloudBackupDuration(-1)).toBe('—')
    expect(formatCloudBackupDuration(500)).toBe('500 毫秒')
    expect(formatCloudBackupDuration(1000)).toBe('1 秒')
    expect(formatCloudBackupDuration(1500)).toBe('1.5 秒')
    expect(formatCloudBackupDuration(10_000)).toBe('10 秒')
    expect(formatCloudBackupDuration(65_000)).toBe('1 分 5 秒')
    expect(formatCloudBackupDuration(3_600_000)).toBe('1 小时')
    expect(formatCloudBackupDuration(3_900_000)).toBe('1 小时 5 分')
  })

  it('间隔、保留策略与计数摘要格式化', () => {
    expect(formatCloudBackupInterval(-1)).toBe('—')
    expect(formatCloudBackupInterval(30)).toBe('30 分钟')
    expect(formatCloudBackupInterval(60)).toBe('1 小时')
    expect(formatCloudBackupInterval(90)).toBe('1 小时 30 分钟')
    expect(formatCloudBackupInterval(1440)).toBe('1 天')
    expect(formatRetentionPolicy({ retention_count: 10, retention_days: 7 })).toBe(
      '保留最近 10 份，7 天内不清理',
    )
    expect(formatRetentionPolicy({ retention_count: 3, retention_days: 0 })).toBe(
      '保留最近 3 份，不设保护天数',
    )
    expect(
      formatCloudBackupCountsSummary({
        course_count: 2,
        knowledge_point_count: 1200,
        note_count: 3,
        tag_count: 0,
        relation_count: 0,
      }),
    ).toBe('课程 2 · 知识点 1,200 · 笔记 3')
  })

  it('提供方、凭据状态、运行状态与触发方式文案', () => {
    expect(formatCloudBackupProvider('webdav')).toBe('WebDAV')
    expect(formatCloudBackupProvider('folder')).toBe('本地同步文件夹')
    expect(formatCloudBackupProvider('s3')).toContain('S3')
    expect(formatCloudBackupProvider('')).toBe('未知服务')

    expect(formatCloudBackupCredentialState('ok')).toBe('凭据已就绪')
    expect(formatCloudBackupCredentialState('password_missing')).toBe('需要重新输入 WebDAV 密码')
    expect(formatCloudBackupCredentialState('passphrase_missing')).toBe('需要重新输入加密口令')
    expect(formatCloudBackupCredentialState('other')).toBe('凭据状态未知')

    expect(formatCloudBackupRunStatus('running')).toBe('进行中')
    expect(formatCloudBackupRunStatus('succeeded')).toBe('成功')
    expect(formatCloudBackupRunStatus('failed')).toBe('失败')
    expect(formatCloudBackupRunStatus('skipped')).toBe('已跳过')
    expect(formatCloudBackupRunStatus('cancelled')).toBe('已取消')
    expect(formatCloudBackupRunStatus('interrupted')).toBe('已中断')
    expect(formatCloudBackupRunStatus('weird')).toBe('weird')

    expect(formatCloudBackupRunTrigger('manual')).toBe('手动备份')
    expect(formatCloudBackupRunTrigger('schedule')).toBe('自动调度')
    expect(formatCloudBackupRunTrigger('startup')).toBe('启动恢复')
    expect(formatCloudBackupRunTrigger('retry')).toBe('自动重试')
  })

  it('备份与恢复阶段文案及阶段定位', () => {
    for (const phase of ['preparing', 'snapshot', 'encrypt', 'upload', 'manifest', 'prune', 'download', 'verify', 'decrypt', 'restore', 'rebuild']) {
      expect(formatCloudBackupPhase(phase).length).toBeGreaterThan(0)
    }
    expect(formatCloudBackupPhase('')).toBe('处理中')
    expect(formatCloudBackupPhase('unknown')).toBe('unknown')

    expect(getBackupStageText()).toBe('生成快照 → 加密 → 上传 → 更新清单 → 清理旧快照')
    expect(getRestoreStageText()).toBe('下载 → 校验 → 解密 → 恢复 → 重建索引')
    expect(BACKUP_STAGE_STEPS).toHaveLength(5)
    expect(RESTORE_STAGE_STEPS).toHaveLength(5)
    expect(getBackupStageIndex('snapshot')).toBe(0)
    expect(getBackupStageIndex('prune')).toBe(4)
    expect(getBackupStageIndex('download')).toBe(-1)
    expect(getRestoreStageIndex('download')).toBe(0)
    expect(getRestoreStageIndex('restoring')).toBe(3)
    expect(getRestoreStageIndex('rebuild')).toBe(4)
    expect(getRestoreStageIndex('unknown')).toBe(-1)
  })

  it('上传百分比在 0 到 100 间取整', () => {
    expect(clampCloudBackupPercent(0, 100)).toBe(0)
    expect(clampCloudBackupPercent(50, 100)).toBe(50)
    expect(clampCloudBackupPercent(150, 100)).toBe(100)
    expect(clampCloudBackupPercent(10, 0)).toBe(0)
    expect(clampCloudBackupPercent(Number.NaN, 100)).toBe(0)
  })
})

describe('云端备份快照与设备工具', () => {
  it('判断 schema 兼容性与是否来自其他设备', () => {
    expect(CURRENT_SCHEMA_VERSION).toBe(11)
    expect(isSnapshotSchemaIncompatible({ schema_version: 4 })).toBe(false)
    expect(isSnapshotSchemaIncompatible({ schema_version: 5 })).toBe(false)
    expect(isSnapshotSchemaIncompatible({ schema_version: 6 })).toBe(false)
    expect(isSnapshotSchemaIncompatible({ schema_version: 9 })).toBe(false)
    expect(isSnapshotSchemaIncompatible({ schema_version: 10 })).toBe(false)
    expect(isSnapshotSchemaIncompatible({ schema_version: 11 })).toBe(false)
    expect(isSnapshotSchemaIncompatible({ schema_version: 12 })).toBe(true)
    expect(isSnapshotSchemaIncompatible({ schema_version: 6 }, 7)).toBe(false)

    expect(isOtherDeviceSnapshot({ device_id: 'd1' }, 'd1')).toBe(false)
    expect(isOtherDeviceSnapshot({ device_id: 'd2' }, 'd1')).toBe(true)
    expect(isOtherDeviceSnapshot({ device_id: 'd2' }, null)).toBe(true)
    expect(isOtherDeviceSnapshot({ device_id: 'd2' }, '  ')).toBe(true)
  })

  it('快照按时间倒序并按 id 稳定排序，不修改原数组', () => {
    const older = snapshot({ id: 'a', created_at: '2026-01-01T00:00:00Z' })
    const newer = snapshot({ id: 'b', created_at: '2026-02-01T00:00:00Z' })
    const sameA = snapshot({ id: 'c', created_at: '2026-02-01T00:00:00Z' })
    const input = [older, newer, sameA]
    const sorted = sortCloudBackupSnapshots(input)
    expect(sorted.map((item) => item.id)).toEqual(['c', 'b', 'a'])
    expect(input.map((item) => item.id)).toEqual(['a', 'b', 'c'])
  })

  it('设备排序本机优先并按最近备份时间倒序', () => {
    const devices: RemoteCloudBackupDevice[] = [
      {
        device_id: 'other-old',
        device_label: '旧设备',
        snapshot_count: 1,
        latest_backup_at: '2026-01-01T00:00:00Z',
        is_current_device: false,
        manifest_corrupt: false,
        warning: null,
        snapshots: [snapshot({ id: 's1', device_id: 'other-old', created_at: '2026-01-01T00:00:00Z' })],
      },
      {
        device_id: 'current',
        device_label: '本机',
        snapshot_count: 2,
        latest_backup_at: '2026-03-01T00:00:00Z',
        is_current_device: true,
        manifest_corrupt: false,
        warning: null,
        snapshots: [
          snapshot({ id: 's2', device_id: 'current', created_at: '2026-03-01T00:00:00Z' }),
          snapshot({ id: 's3', device_id: 'current', created_at: '2026-04-01T00:00:00Z' }),
        ],
      },
      {
        device_id: 'other-new',
        device_label: '新设备',
        snapshot_count: 1,
        latest_backup_at: '2026-05-01T00:00:00Z',
        is_current_device: false,
        manifest_corrupt: false,
        warning: null,
        snapshots: [],
      },
    ]
    const sorted = sortRemoteCloudBackupDevices(devices)
    expect(sorted.map((device) => device.device_id)).toEqual(['current', 'other-new', 'other-old'])
    expect(sorted[0].snapshots.map((item) => item.id)).toEqual(['s3', 's2'])
    expect(isLatestDeviceSnapshot({ id: 's3' }, sorted[0])).toBe(true)
    expect(isLatestDeviceSnapshot({ id: 's2' }, sorted[0])).toBe(false)
    expect(isLatestDeviceSnapshot({ id: 'none' }, { snapshots: [] })).toBe(false)
  })

  it('设备标签、其他设备警告、最新快照删除确认与恢复成功文案', () => {
    expect(formatSnapshotDeviceLabel({ device_label: '  笔记本 ', device_id: 'd1' })).toBe('笔记本')
    expect(formatSnapshotDeviceLabel({ device_label: '', device_id: 'd1' })).toBe('d1')
    expect(formatSnapshotDeviceLabel({ device_label: ' ', device_id: ' ' })).toBe('未知设备')

    expect(buildOtherDeviceRestoreWarning('公司电脑')).toBe(
      '该快照来自设备 公司电脑，恢复会覆盖本机数据',
    )
    expect(buildOtherDeviceRestoreWarning('  ')).toBe('该快照来自设备 其他设备，恢复会覆盖本机数据')

    expect(buildDeleteSnapshotConfirmMessage(false)).toBe(DELETE_SNAPSHOT_CONFIRM_MESSAGE)
    expect(buildDeleteSnapshotConfirmMessage(true)).toContain('这是该设备最新的一份快照')

    const result = {
      source_snapshot_id: 'snap-1',
      source_device_id: 'device-2',
      source_device_label: '公司电脑',
      source_file: 'snap-1.kgnbak',
      is_other_device: true,
      safety_backup_path: 'C:\\Users\\alice\\AppData\\backup\\safety.db',
      restored_at: '2026-06-01T10:00:00',
    } as unknown as CloudRestoreResult
    const message = formatCloudBackupRestoreSuccessMessage(result)
    expect(message).toContain('公司电脑')
    expect(message).toContain('C:\\Users\\alice\\AppData\\backup\\safety.db')
    expect(message).toContain('云端备份已暂停')
    expect(message).toContain('设备 ID 已重新生成')
  })
})

describe('说明书 §16.3 固定文案', () => {
  it('隐私、风险与确认文案保持一致', () => {
    expect(UNCONFIGURED_PRIVACY_NOTE).toContain('加密快照')
    expect(ENABLE_BACKUP_CONFIRM_MESSAGE).toContain('加密后的数据库快照')
    expect(ENABLE_BACKUP_CONFIRM_MESSAGE).toContain('本机系统凭据库')
    expect(ENABLE_FOLDER_BACKUP_CONFIRM_MESSAGE).toBe(
      '云端备份会把加密后的数据库快照保存到你配置的本地同步文件夹。默认不包含检索索引；加密口令只保存在本机系统凭据库。你可以随时暂停自动备份。',
    )
    expect(getEnableBackupConfirmMessage('folder')).toBe(ENABLE_FOLDER_BACKUP_CONFIRM_MESSAGE)
    expect(getEnableBackupConfirmMessage('webdav')).toBe(ENABLE_BACKUP_CONFIRM_MESSAGE)
    expect(getEnableBackupConfirmMessage(null)).toBe(ENABLE_BACKUP_CONFIRM_MESSAGE)
    expect(SET_PASSPHRASE_CONFIRM_MESSAGE).toContain('忘记口令将无法恢复')
    expect(RESTORE_CONFIRM_MESSAGE).toContain('覆盖本机数据库')
    expect(RESTORE_CONFIRM_MESSAGE).toContain('本地安全副本')
    expect(DELETE_SNAPSHOT_CONFIRM_MESSAGE).toBe('删除后该远端快照不可恢复。建议至少保留最近一份。')
    expect(PAUSE_BACKUP_CONFIRM_MESSAGE).toBe('暂停后不再自动上传；已有快照仍保留，并继续按保留策略管理。')
    expect(SNAPSHOTS_EMPTY_TEXT).toBe('还没有云端快照，先执行一次立即备份')
    expect(INCLUDE_RAG_INDEX_WARNING).toContain('明显增大快照体积')
    expect(INCLUDE_RAG_INDEX_CONFIRM_TITLE).toBe('快照包含检索索引')
    expect(INSECURE_HTTP_WARNING).toContain('不安全的 HTTP')
    expect(INSECURE_HTTP_CONFIRM_LABEL).toContain('我确认允许')
    expect(CONFIG_DELETE_CONFIRM_MESSAGE).toContain('已上传到远端的快照不会被删除')
  })

  it('URL 查询参数凭据检测支持编码与键名归一化', () => {
    expect(urlQueryContainsCredentials('token=abc')).toBe(true)
    expect(urlQueryContainsCredentials('pass%2Dword=abc')).toBe(true)
    expect(urlQueryContainsCredentials('api-key=abc')).toBe(true)
    expect(urlQueryContainsCredentials('key=abc')).toBe(true)
    expect(urlQueryContainsCredentials('foo=bar&baz=1')).toBe(false)
  })
})
