import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  CLOUD_BACKUP_FINISHED_EVENT,
  CLOUD_BACKUP_PROGRESS_EVENT,
  CLOUD_BACKUP_STATUS_EVENT,
  cloudBackupApi,
  listenCloudBackupFinished,
  listenCloudBackupProgress,
  listenCloudBackupStatus,
  parseCloudBackupError,
  pickCloudBackupFolder,
} from '../cloudBackup'

const invokeMock = vi.hoisted(() => vi.fn())
const listenMock = vi.hoisted(() => vi.fn())
const openMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: listenMock,
}))

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: openMock,
}))

describe('parseCloudBackupError', () => {
  it('拆分后端错误码与中文提示', () => {
    expect(parseCloudBackupError('CLOUD_TIMEOUT: 云端请求超时')).toEqual({
      code: 'CLOUD_TIMEOUT',
      message: '云端请求超时',
    })
    expect(parseCloudBackupError(new Error('VALIDATION_FAILED: 参数不合法：label 不能为空'))).toEqual({
      code: 'VALIDATION_FAILED',
      message: '参数不合法：label 不能为空',
    })
  })

  it('覆盖云端备份错误码格式并保留多行提示', () => {
    for (const code of [
      'CLOUD_BACKUP_NOT_CONFIGURED',
      'UNSUPPORTED_PROVIDER',
      'CREDENTIAL_NOT_FOUND',
      'CLOUD_AUTH_FAILED',
      'CLOUD_UNREACHABLE',
      'CLOUD_QUOTA_EXCEEDED',
      'PASSPHRASE_REQUIRED',
      'PASSPHRASE_INVALID',
      'SNAPSHOT_CORRUPTED',
      'SNAPSHOT_INCOMPATIBLE',
      'RESTORE_FAILED',
      'CLOUD_BUSY',
    ]) {
      expect(parseCloudBackupError(`${code}: 后端提示`)).toEqual({
        code,
        message: '后端提示',
      })
    }
    expect(parseCloudBackupError('RESTORE_FAILED: 第一行\n第二行')).toEqual({
      code: 'RESTORE_FAILED',
      message: '第一行\n第二行',
    })
  })

  it('无错误码、空提示与空错误给出兜底文案', () => {
    expect(parseCloudBackupError('读取云端备份配置失败')).toEqual({
      code: null,
      message: '读取云端备份配置失败',
    })
    expect(parseCloudBackupError('')).toEqual({
      code: null,
      message: '操作失败，请稍后重试',
    })
    expect(parseCloudBackupError('CLOUD_AUTH_FAILED:')).toEqual({
      code: 'CLOUD_AUTH_FAILED',
      message: '操作失败，请稍后重试',
    })
  })

  it('解析错误时对凭据与带凭据 URL 脱敏', () => {
    const parsed = parseCloudBackupError(
      'CLOUD_AUTH_FAILED: 请求 https://user:pass@dav.example.com/dav?token=abc 失败 Authorization: Basic dXNlcjpwYXNz',
    )
    expect(parsed.code).toBe('CLOUD_AUTH_FAILED')
    expect(parsed.message).not.toContain('user:pass')
    expect(parsed.message).not.toContain('token=abc')
    expect(parsed.message).not.toContain('dXNlcjpwYXNz')
    expect(parsed.message).toContain('https://***@dav.example.com/dav?token=***')
  })

  it('非字符串错误序列化后再解析', () => {
    expect(parseCloudBackupError({ code: 500 })).toEqual({
      code: null,
      message: '{"code":500}',
    })
  })
})

describe('cloudBackupApi 参数映射', () => {
  beforeEach(() => {
    invokeMock.mockReset()
    invokeMock.mockResolvedValue({})
  })

  it('配置与凭据命令使用约定参数名', async () => {
    await cloudBackupApi.getConfig()
    expect(invokeMock).toHaveBeenLastCalledWith('get_cloud_backup_config', undefined)

    const input = {
      id: 'cfg-1',
      provider: 'webdav' as const,
      endpoint: 'https://dav.example.com/dav',
      remotePath: 'notes',
      enabled: false,
    }
    await cloudBackupApi.saveConfig(input)
    expect(invokeMock).toHaveBeenLastCalledWith('save_cloud_backup_config', { config: input })

    await cloudBackupApi.deleteConfig('cfg-1')
    expect(invokeMock).toHaveBeenLastCalledWith('delete_cloud_backup_config', { configId: 'cfg-1' })

    await cloudBackupApi.setSecret('cfg-1', 'password', 'secret-value')
    expect(invokeMock).toHaveBeenLastCalledWith('set_cloud_backup_secret', {
      configId: 'cfg-1',
      kind: 'password',
      value: 'secret-value',
    })

    await cloudBackupApi.clearSecret('cfg-1', 'passphrase')
    expect(invokeMock).toHaveBeenLastCalledWith('clear_cloud_backup_secret', {
      configId: 'cfg-1',
      kind: 'passphrase',
    })
  })

  it('状态、连接测试与立即备份参数默认值', async () => {
    await cloudBackupApi.getStatus()
    expect(invokeMock).toHaveBeenLastCalledWith('get_cloud_backup_status', { configId: null })

    await cloudBackupApi.getStatus('cfg-1')
    expect(invokeMock).toHaveBeenLastCalledWith('get_cloud_backup_status', { configId: 'cfg-1' })

    const draft = { provider: 'webdav' as const, endpoint: 'https://dav.example.com' }
    await cloudBackupApi.testConnection(draft)
    expect(invokeMock).toHaveBeenLastCalledWith('test_cloud_backup_connection', {
      draft,
      password: null,
    })

    await cloudBackupApi.testConnection(draft, 'temp-password')
    expect(invokeMock).toHaveBeenLastCalledWith('test_cloud_backup_connection', {
      draft,
      password: 'temp-password',
    })

    await cloudBackupApi.runBackupNow('cfg-1')
    expect(invokeMock).toHaveBeenLastCalledWith('run_cloud_backup_now', {
      configId: 'cfg-1',
      force: false,
      passphrase: null,
    })

    await cloudBackupApi.runBackupNow('cfg-1', { force: true, passphrase: 'one-shot-pass' })
    expect(invokeMock).toHaveBeenLastCalledWith('run_cloud_backup_now', {
      configId: 'cfg-1',
      force: true,
      passphrase: 'one-shot-pass',
    })
  })

  it('取消、快照列表、恢复与删除远端快照参数映射', async () => {
    await cloudBackupApi.cancel()
    expect(invokeMock).toHaveBeenLastCalledWith('cancel_cloud_backup', { runId: null })

    await cloudBackupApi.cancel('run-1')
    expect(invokeMock).toHaveBeenLastCalledWith('cancel_cloud_backup', { runId: 'run-1' })

    await cloudBackupApi.listRemote('cfg-1')
    expect(invokeMock).toHaveBeenLastCalledWith('list_remote_cloud_backups', {
      configId: 'cfg-1',
    })

    await cloudBackupApi.restore('cfg-1', 'snap-1')
    expect(invokeMock).toHaveBeenLastCalledWith('restore_from_cloud_backup', {
      configId: 'cfg-1',
      snapshotId: 'snap-1',
      passphrase: null,
    })

    await cloudBackupApi.restore('cfg-1', 'snap-1', 'manual-passphrase')
    expect(invokeMock).toHaveBeenLastCalledWith('restore_from_cloud_backup', {
      configId: 'cfg-1',
      snapshotId: 'snap-1',
      passphrase: 'manual-passphrase',
    })

    await cloudBackupApi.deleteRemote('cfg-1', 'snap-1')
    expect(invokeMock).toHaveBeenLastCalledWith('delete_remote_cloud_backup', {
      configId: 'cfg-1',
      snapshotId: 'snap-1',
    })
  })
})

describe('云端备份事件订阅与目录选择', () => {
  beforeEach(() => {
    listenMock.mockReset()
    openMock.mockReset()
  })

  it('progress / finished / status 监听绑定约定事件名并透传 payload', async () => {
    const unlisten = vi.fn()
    listenMock.mockResolvedValue(unlisten)

    const progressHandler = vi.fn()
    const offProgress = await listenCloudBackupProgress(progressHandler)
    expect(listenMock).toHaveBeenLastCalledWith(CLOUD_BACKUP_PROGRESS_EVENT, expect.any(Function))
    expect(CLOUD_BACKUP_PROGRESS_EVENT).toBe('cloud-backup://progress')
    const progressCallback = listenMock.mock.calls[0][1] as (event: { payload: unknown }) => void
    progressCallback({ payload: { configId: 'c', runId: 'r', phase: 'upload' } })
    expect(progressHandler).toHaveBeenCalledWith({ configId: 'c', runId: 'r', phase: 'upload' })
    offProgress()
    expect(unlisten).toHaveBeenCalledTimes(1)

    const finishedHandler = vi.fn()
    const offFinished = await listenCloudBackupFinished(finishedHandler)
    expect(listenMock).toHaveBeenLastCalledWith(CLOUD_BACKUP_FINISHED_EVENT, expect.any(Function))
    expect(CLOUD_BACKUP_FINISHED_EVENT).toBe('cloud-backup://finished')
    const finishedCallback = listenMock.mock.calls[1][1] as (event: { payload: unknown }) => void
    finishedCallback({ payload: { configId: 'c', runId: 'r', status: 'succeeded' } })
    expect(finishedHandler).toHaveBeenCalledWith({ configId: 'c', runId: 'r', status: 'succeeded' })
    offFinished()
    expect(unlisten).toHaveBeenCalledTimes(2)

    const statusHandler = vi.fn()
    const offStatus = await listenCloudBackupStatus(statusHandler)
    expect(listenMock).toHaveBeenLastCalledWith(CLOUD_BACKUP_STATUS_EVENT, expect.any(Function))
    expect(CLOUD_BACKUP_STATUS_EVENT).toBe('cloud-backup://status')
    const statusCallback = listenMock.mock.calls[2][1] as (event: { payload: unknown }) => void
    statusCallback({ payload: { configId: 'c', enabled: true } })
    expect(statusHandler).toHaveBeenCalledWith({ configId: 'c', enabled: true })
    offStatus()
    expect(unlisten).toHaveBeenCalledTimes(3)
  })

  it('选择目录对话框参数正确并处理取消', async () => {
    openMock.mockResolvedValue('D:\\sync')
    await expect(pickCloudBackupFolder()).resolves.toBe('D:\\sync')
    expect(openMock).toHaveBeenLastCalledWith({
      title: '选择同步文件夹',
      multiple: false,
      directory: true,
    })

    openMock.mockResolvedValue(null)
    await expect(pickCloudBackupFolder()).resolves.toBeNull()

    openMock.mockResolvedValue(['D:\\sync'])
    await expect(pickCloudBackupFolder()).resolves.toBeNull()
  })
})
