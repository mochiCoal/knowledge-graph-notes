import { beforeEach, describe, expect, it, vi } from 'vitest'
import { parseRagError, ragApi } from '../rag'

const invokeMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}))

describe('parseRagError', () => {
  it('拆分错误码并只保留中文提示', () => {
    expect(parseRagError('MODEL_NOT_FOUND: 未找到本地嵌入模型文件')).toEqual({
      code: 'MODEL_NOT_FOUND',
      message: '未找到本地嵌入模型文件',
    })
    expect(parseRagError(new Error('VALIDATION_FAILED: 参数不合法：label 不能为空'))).toEqual({
      code: 'VALIDATION_FAILED',
      message: '参数不合法：label 不能为空',
    })
  })

  it('解析云端授权、凭据与维度相关错误码', () => {
    for (const code of [
      'CONSENT_REQUIRED',
      'CLOUD_NOT_ENABLED',
      'CREDENTIAL_NOT_FOUND',
      'CLOUD_AUTH_FAILED',
      'CLOUD_RATE_LIMITED',
      'CLOUD_TIMEOUT',
      'CLOUD_UNAVAILABLE',
      'EMBEDDING_DIM_MISMATCH',
      'INDEX_INCOMPATIBLE',
      'INDEX_PROFILE_IN_USE',
    ]) {
      expect(parseRagError(`${code}: 后端提示`)).toEqual({
        code,
        message: '后端提示',
      })
    }
  })

  it('没有错误码时原样保留中文错误信息', () => {
    expect(parseRagError('读取索引配置失败')).toEqual({
      code: null,
      message: '读取索引配置失败',
    })
  })

  it('空错误与缺失提示时给出兜底文案', () => {
    expect(parseRagError('')).toEqual({
      code: null,
      message: '操作失败，请稍后重试',
    })
    expect(parseRagError('INDEX_BUILD_FAILED:')).toEqual({
      code: 'INDEX_BUILD_FAILED',
      message: '操作失败，请稍后重试',
    })
  })

  it('保留冒号后的多行提示内容', () => {
    expect(parseRagError('EMBEDDING_FAILED: 第一行\n第二行')).toEqual({
      code: 'EMBEDDING_FAILED',
      message: '第一行\n第二行',
    })
  })
})

describe('ragApi 参数映射', () => {
  beforeEach(() => {
    invokeMock.mockReset()
    invokeMock.mockResolvedValue({})
  })

  it('云端授权、凭据与绑定命令使用约定参数名', async () => {
    await ragApi.grantCloudConsent()
    expect(invokeMock).toHaveBeenLastCalledWith('grant_cloud_consent', undefined)

    await ragApi.revokeCloudConsent()
    expect(invokeMock).toHaveBeenLastCalledWith('revoke_cloud_consent', undefined)

    await ragApi.setProviderApiKey('provider-1', 'test-key')
    expect(invokeMock).toHaveBeenLastCalledWith('set_provider_api_key', {
      providerId: 'provider-1',
      apiKey: 'test-key',
    })

    await ragApi.deleteProviderApiKey('provider-1')
    expect(invokeMock).toHaveBeenLastCalledWith('delete_provider_api_key', {
      providerId: 'provider-1',
    })

    await ragApi.setCloudEmbeddingProfile('profile-cloud')
    expect(invokeMock).toHaveBeenLastCalledWith('set_cloud_embedding_profile', {
      profileId: 'profile-cloud',
    })

    await ragApi.setCloudEmbeddingProfile(null)
    expect(invokeMock).toHaveBeenLastCalledWith('set_cloud_embedding_profile', {
      profileId: null,
    })

    await ragApi.previewCloudScope()
    expect(invokeMock).toHaveBeenLastCalledWith('preview_cloud_scope', { profileId: null })

    await ragApi.previewCloudScope('profile-cloud')
    expect(invokeMock).toHaveBeenLastCalledWith('preview_cloud_scope', {
      profileId: 'profile-cloud',
    })
  })

  it('提供方与嵌入配置的 camelCase 参数映射', async () => {
    await ragApi.upsertInferenceProvider({
      kind: 'openai_compatible',
      label: '云端',
      baseUrl: 'https://api.example.com/v1',
      model: 'text-embedding-3-small',
      apiKeyRef: 'kgn:provider:demo',
      timeoutMs: 15000,
    })
    expect(invokeMock).toHaveBeenLastCalledWith('upsert_inference_provider', {
      id: null,
      kind: 'openai_compatible',
      label: '云端',
      baseUrl: 'https://api.example.com/v1',
      model: 'text-embedding-3-small',
      apiKeyRef: 'kgn:provider:demo',
      timeoutMs: 15000,
      capabilities: null,
    })

    await ragApi.createEmbeddingProfile({
      label: '云端配置',
      providerId: 'provider-1',
      model: 'text-embedding-3-small',
      chunkSize: 400,
      chunkOverlap: 50,
      allowedCourseIds: ['course-1'],
      allowedTagIds: ['tag-1'],
    })
    expect(invokeMock).toHaveBeenLastCalledWith('create_embedding_profile', {
      label: '云端配置',
      providerId: 'provider-1',
      model: 'text-embedding-3-small',
      normalize: null,
      chunkSize: 400,
      chunkOverlap: 50,
      allowedCourseIds: ['course-1'],
      allowedTagIds: ['tag-1'],
    })

    await ragApi.updateEmbeddingProfile({
      profileId: 'profile-cloud',
      label: '新名称',
      allowedCourseIds: [],
      allowedTagIds: ['tag-1'],
    })
    expect(invokeMock).toHaveBeenLastCalledWith('update_embedding_profile', {
      profileId: 'profile-cloud',
      label: '新名称',
      chunkSize: null,
      chunkOverlap: null,
      allowedCourseIds: [],
      allowedTagIds: ['tag-1'],
    })
  })

  it('手动刷新构建与取消任务透传 taskId 与 fullScan', async () => {
    await ragApi.startIndexBuild('profile-cloud', 'incremental', {
      activateOnSuccess: false,
      fullScan: true,
    })
    expect(invokeMock).toHaveBeenLastCalledWith('start_index_build', {
      profileId: 'profile-cloud',
      mode: 'incremental',
      activateOnSuccess: false,
      fullScan: true,
    })

    await ragApi.cancelIndexBuild('task-1')
    expect(invokeMock).toHaveBeenLastCalledWith('cancel_index_build', { taskId: 'task-1' })

    await ragApi.cancelIndexBuild()
    expect(invokeMock).toHaveBeenLastCalledWith('cancel_index_build', { taskId: null })
  })

  it('queryRetrieval 默认值、路由与过滤器映射为 camelCase', async () => {
    await ragApi.queryRetrieval('图论')
    expect(invokeMock).toHaveBeenLastCalledWith('query_retrieval', {
      query: '图论',
      topK: null,
      routing: null,
      filters: null,
    })

    await ragApi.queryRetrieval('图论', {
      topK: 8,
      routing: 'hybrid',
      filters: {
        courseIds: ['course-1'],
        tagIds: ['tag-1'],
        minSimilarity: 0.2,
      },
    })
    expect(invokeMock).toHaveBeenLastCalledWith('query_retrieval', {
      query: '图论',
      topK: 8,
      routing: 'hybrid',
      filters: {
        courseIds: ['course-1'],
        knowledgePointIds: [],
        tagIds: ['tag-1'],
        minSimilarity: 0.2,
      },
    })
  })
})
