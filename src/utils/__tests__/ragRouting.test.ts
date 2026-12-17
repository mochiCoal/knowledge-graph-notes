import { describe, expect, it } from 'vitest'
import type {
  CloudScopePreview,
  EmbeddingProfileView,
  IndexBuildTask,
  IndexTaskProgress,
  RetrievalRouting,
} from '@/types/rag'
import {
  CLOUD_INCOMPATIBLE_HINT,
  CLOUD_LOCAL_SUMMARY_COPY,
  CLOUD_NO_AUTO_UPLOAD_COPY,
  CLOUD_STALE_HINT,
  CONSENT_CHECKBOX_LABEL,
  CONSENT_FIXED_COPY,
  MANUAL_REFRESH_CONFIRM_PREFIX,
  RETRIEVAL_ROUTING_OPTIONS,
  REVOKE_CONSENT_MESSAGE,
  ROUTING_SCOPE_NOTE,
  SHAPE_A_CLOUD_DISABLED_HINT,
  buildConsentSummary,
  buildManualRefreshConfirmMessage,
  describeDegradedReason,
  formatCloudPreviewLines,
  formatDegradedReasons,
  getBranchPresentation,
  getCloudBindingAvailability,
  getCloudDeleteAvailability,
  getCloudGateMessage,
  getCloudProfileStatusHint,
  getManualRefreshAvailability,
  getProfileScopeSummary,
  getRagErrorGuidance,
  getRoutingDescription,
  getRoutingDisabledReason,
  getRoutingLabel,
  isCloudProfile,
  isCloudEnableGuidingError,
  isConsentGuidingError,
  isRoutingSelectable,
  listProgressEntries,
  maskBaseUrl,
  mergeProgressEvent,
  parseScopeValue,
  removeProgressEntry,
  resolveCloudManualRefreshPlan,
  summarizeEffectiveRouting,
  syncProgressWithTasks,
  type ProgressMap,
} from '../ragRouting'

function cloudProfile(overrides: Partial<EmbeddingProfileView> = {}): EmbeddingProfileView {
  return {
    id: 'cloud-1',
    provider_id: 'provider-1',
    label: '云端索引',
    model: 'text-embedding-3-small',
    dim: 1536,
    normalize: true,
    chunk_size: 400,
    chunk_overlap: 50,
    scope: 'all',
    created_at: '2026-12-15T08:00:00Z',
    updated_at: '2026-12-15T08:00:00Z',
    status: 'ready',
    active_generation: 1,
    building_generation: null,
    chunk_count: 120,
    last_indexed_at: '2026-12-15T08:10:00Z',
    last_error: null,
    status_updated_at: '2026-12-15T08:10:00Z',
    is_active: false,
    is_queryable: true,
    resumable: false,
    role: 'cloud',
    is_cloud_bound: false,
    allowed_course_ids: [],
    allowed_tag_ids: [],
    ...overrides,
  }
}

function preview(overrides: Partial<CloudScopePreview> = {}): CloudScopePreview {
  return {
    profile_id: 'cloud-1',
    scope: 'all',
    allowed_course_count: 2,
    allowed_point_count: 10,
    allowed_note_count: 25,
    excluded_course_count: 1,
    excluded_point_count: 3,
    excluded_note_count: 4,
    estimated_chunk_count: 1200,
    estimated_char_count: 48000,
    estimated_batch_count: 3,
    local_only_course_ids: ['course-local'],
    local_only_tag_ids: [],
    ...overrides,
  }
}

function progress(overrides: Partial<IndexTaskProgress> = {}): IndexTaskProgress {
  return {
    task_id: 'task-1',
    profile_id: 'profile-1',
    mode: 'incremental',
    phase: 'embedding',
    processed_chunks: 10,
    total_chunks: 100,
    embedded_chunks: 10,
    percent: 10,
    eta_seconds: 20,
    message: '处理中',
    ...overrides,
  }
}

function task(overrides: Partial<IndexBuildTask> = {}): IndexBuildTask {
  return {
    id: 'task-1',
    profile_id: 'profile-1',
    generation: 2,
    mode: 'full',
    status: 'running',
    processed_chunks: 5,
    total_chunks: 50,
    embedded_chunks: 5,
    last_error: null,
    started_at: '2026-12-15T08:00:00Z',
    updated_at: '2026-12-15T08:00:05Z',
    finished_at: null,
    ...overrides,
  }
}

describe('固定文案与路由选项', () => {
  it('保留规范要求的固定文案', () => {
    expect(CONSENT_FIXED_COPY).toBe(
      '云端索引会把全部笔记正文发送到所选服务商以生成向量，仅在你确认后开始。可随时取消；标记为"仅本地"的课程不会上传。',
    )
    expect(CONSENT_CHECKBOX_LABEL).toBe('我已阅读并确认上述外发内容与服务商')
    expect(REVOKE_CONSENT_MESSAGE).toBe(
      '撤销后将停止所有云端请求，云端索引不会被删除，可稍后重新授权或手动删除配置',
    )
    expect(CLOUD_NO_AUTO_UPLOAD_COPY).toBe(
      '云端索引不会随笔记保存自动上传；仅在下方手动刷新 / 重建时更新',
    )
    expect(CLOUD_LOCAL_SUMMARY_COPY).toBe('始终覆盖全部笔记并自动增量更新')
    expect(CLOUD_STALE_HINT).toBe('内容或范围已更新，请手动刷新云端索引')
    expect(CLOUD_INCOMPATIBLE_HINT).toBe(
      '云端嵌入模型或维度已变更，旧索引不可用，请重建后重新绑定',
    )
    expect(SHAPE_A_CLOUD_DISABLED_HINT).toBe(
      '单活云端后端不在本期；如需云端检索请使用「云端与融合」分组',
    )
    expect(ROUTING_SCOPE_NOTE).toBe('只影响之后的检索请求，不会重建索引，也不会改变本地常驻索引')
  })

  it('提供三种路由选项的中文标签与说明', () => {
    expect(RETRIEVAL_ROUTING_OPTIONS.map((option) => option.value)).toEqual([
      'local_first',
      'cloud_first',
      'hybrid',
    ])
    expect(getRoutingLabel('local_first')).toBe('本地优先')
    expect(getRoutingDescription('local_first')).toBe('本地 Top-K 为主，云端结果补充')
    expect(getRoutingLabel('cloud_first')).toBe('云端优先')
    expect(getRoutingDescription('cloud_first')).toBe('云端 Top-K 为主，本地结果兜底')
    expect(getRoutingLabel('hybrid')).toBe('混合')
    expect(getRoutingDescription('hybrid')).toBe('两路 Top-K 按 RRF 融合重排')
    expect(getRoutingLabel('unknown')).toBe('unknown')
    expect(getRoutingDescription('unknown')).toBe('')
  })

  it('云端优先 / 混合在未授权或未启用时禁用并说明原因', () => {
    for (const routing of ['cloud_first', 'hybrid'] as RetrievalRouting[]) {
      expect(getRoutingDisabledReason(routing, { cloudConsent: false, cloudEnabled: false })).toContain(
        '授权',
      )
      expect(getRoutingDisabledReason(routing, { cloudConsent: true, cloudEnabled: false })).toContain(
        '总开关',
      )
      expect(getRoutingDisabledReason(routing, { cloudConsent: true, cloudEnabled: true })).toBe('')
    }
    expect(getRoutingDisabledReason('local_first', { cloudConsent: false, cloudEnabled: false })).toBe('')
    expect(isRoutingSelectable('local_first', { cloudConsent: false, cloudEnabled: false })).toBe(true)
    expect(isRoutingSelectable('hybrid', { cloudConsent: false, cloudEnabled: false })).toBe(false)
  })
})

describe('降级与实际生效路由', () => {
  it('将降级原因转换为中文并去重', () => {
    expect(describeDegradedReason('not_bound')).toContain('尚未绑定云端索引')
    expect(describeDegradedReason('consent_required')).toContain('尚未完成云端授权')
    expect(describeDegradedReason('cloud_disabled')).toContain('云端能力未启用')
    expect(describeDegradedReason('index_not_ready')).toContain('尚未就绪')
    expect(describeDegradedReason('index_incompatible')).toContain('不兼容')
    expect(describeDegradedReason('CLOUD_NOT_ENABLED')).toContain('云端分支不可用')
    expect(describeDegradedReason('CREDENTIAL_NOT_FOUND: secret')).toContain('缺少 API Key')
    expect(describeDegradedReason('  ')).toBe('')
    expect(formatDegradedReasons(['not_bound', 'not_bound', 'cloud_disabled'])).toBe(
      '尚未绑定云端索引，当前使用本地索引；云端能力未启用，当前使用本地索引',
    )
    expect(formatDegradedReasons([])).toBe('')
  })

  it('总结配置路由与实际生效路由', () => {
    expect(
      summarizeEffectiveRouting({
        routing: 'hybrid',
        effective_routing: 'local_first',
        degraded_reason: 'cloud_disabled',
      }),
    ).toMatchObject({
      configuredLabel: '混合',
      effectiveLabel: '本地优先',
      degraded: true,
    })
    const degraded = summarizeEffectiveRouting({
      routing: 'cloud_first',
      effective_routing: 'local_first',
      degraded_reason: 'not_bound',
    })
    expect(degraded.notice).toContain('尚未绑定云端索引')
    const ok = summarizeEffectiveRouting({
      routing: 'hybrid',
      effective_routing: 'hybrid',
      degraded_reason: null,
    })
    expect(ok.degraded).toBe(false)
    expect(ok.notice).toBe('')
  })

  it('分支状态展示包含跳过 / 失败原因', () => {
    expect(getBranchPresentation({ status: 'ok', reason: null, error_code: null })).toMatchObject({
      label: '正常',
      tone: 'success',
    })
    expect(
      getBranchPresentation({ status: 'skipped', reason: 'not_bound', error_code: null }),
    ).toMatchObject({ label: '已跳过', detail: '未绑定云端索引' })
    expect(
      getBranchPresentation({
        status: 'failed',
        reason: 'credential_missing',
        error_code: 'CREDENTIAL_NOT_FOUND',
      }),
    ).toMatchObject({ label: '失败', detail: '缺少 API Key' })
    expect(
      getBranchPresentation({ status: 'skipped', reason: null, error_code: null }),
    ).toMatchObject({ detail: '分支条件未满足' })
  })
})

describe('范围摘要与云端状态提示', () => {
  it('解析 all / JSON / fallback 范围', () => {
    expect(parseScopeValue('all')).toEqual({ all: true, courseIds: [], tagIds: [] })
    expect(parseScopeValue(JSON.stringify({ course_ids: ['c1'], tag_ids: ['t1'] }))).toEqual({
      all: false,
      courseIds: ['c1'],
      tagIds: ['t1'],
    })
    expect(parseScopeValue('bad-json', ['c2'], ['t2'])).toEqual({
      all: false,
      courseIds: ['c2'],
      tagIds: ['t2'],
    })
    expect(parseScopeValue('')).toEqual({ all: true, courseIds: [], tagIds: [] })
    expect(getProfileScopeSummary(cloudProfile())).toBe('全部允许出网内容')
    expect(
      getProfileScopeSummary(
        cloudProfile({
          scope: JSON.stringify({ course_ids: ['c1', 'c2'], tag_ids: ['t1'] }),
          allowed_course_ids: ['c1', 'c2'],
          allowed_tag_ids: ['t1'],
        }),
      ),
    ).toBe('课程 2 个 / 标签 1 个')
  })

  it('识别云端配置并显示专属状态提示', () => {
    expect(isCloudProfile(cloudProfile({ role: 'cloud' }))).toBe(true)
    expect(isCloudProfile(cloudProfile({ role: 'local' }))).toBe(false)
    expect(getCloudProfileStatusHint(cloudProfile({ status: 'stale' }))).toBe(CLOUD_STALE_HINT)
    expect(getCloudProfileStatusHint(cloudProfile({ status: 'incompatible' }))).toBe(
      CLOUD_INCOMPATIBLE_HINT,
    )
    expect(getCloudProfileStatusHint(cloudProfile({ status: 'absent' }))).toContain('首次构建')
    expect(
      getCloudProfileStatusHint(cloudProfile({ status: 'building', is_cloud_bound: true })),
    ).toContain('正在刷新')
    expect(getCloudProfileStatusHint(cloudProfile({ status: 'ready' }))).toBe('')
  })
})

describe('云端门控与操作可用性', () => {
  it('按授权、总开关、凭据、绑定的顺序给出提示', () => {
    expect(
      getCloudGateMessage({
        cloudConsent: false,
        cloudEnabled: false,
        cloudBound: false,
        credentialMissing: true,
      }),
    ).toContain('尚未授权')
    expect(
      getCloudGateMessage({
        cloudConsent: true,
        cloudEnabled: false,
        cloudBound: false,
        credentialMissing: true,
      }),
    ).toContain('未启用')
    expect(
      getCloudGateMessage({
        cloudConsent: true,
        cloudEnabled: true,
        cloudBound: false,
        credentialMissing: true,
      }),
    ).toContain('API Key')
    expect(
      getCloudGateMessage({
        cloudConsent: true,
        cloudEnabled: true,
        cloudBound: false,
        credentialMissing: false,
      }),
    ).toContain('尚未绑定')
    expect(
      getCloudGateMessage({
        cloudConsent: true,
        cloudEnabled: true,
        cloudBound: true,
        credentialMissing: false,
      }),
    ).toBe('')
  })

  it('绑定仅允许 ready / stale 的未绑定云端配置', () => {
    expect(getCloudBindingAvailability(cloudProfile({ role: 'local' }), false).allowed).toBe(false)
    expect(getCloudBindingAvailability(cloudProfile({ is_cloud_bound: true }), false).allowed).toBe(
      false,
    )
    expect(getCloudBindingAvailability(cloudProfile({ status: 'incompatible' }), false).allowed).toBe(
      false,
    )
    expect(getCloudBindingAvailability(cloudProfile({ status: 'absent' }), false).allowed).toBe(false)
    expect(getCloudBindingAvailability(cloudProfile({ status: 'ready' }), false).allowed).toBe(true)
    expect(getCloudBindingAvailability(cloudProfile({ status: 'stale' }), false).allowed).toBe(true)
    expect(getCloudBindingAvailability(cloudProfile({ status: 'building' }), true).allowed).toBe(false)
  })

  it('已绑定或构建中不可删除', () => {
    expect(getCloudDeleteAvailability(cloudProfile({ is_cloud_bound: true }), false).allowed).toBe(
      false,
    )
    expect(getCloudDeleteAvailability(cloudProfile({ status: 'building' }), true).allowed).toBe(false)
    expect(getCloudDeleteAvailability(cloudProfile({ status: 'ready' }), false).allowed).toBe(true)
  })

  it('手动刷新需要已绑定、门控通过且无运行任务', () => {
    const bound = cloudProfile({ is_cloud_bound: true })
    const readyGate = {
      cloudConsent: true,
      cloudEnabled: true,
      cloudBound: true,
      credentialMissing: false,
    }
    expect(getManualRefreshAvailability(cloudProfile(), readyGate, false).allowed).toBe(false)
    expect(
      getManualRefreshAvailability(bound, { ...readyGate, cloudConsent: false }, false).allowed,
    ).toBe(false)
    expect(
      getManualRefreshAvailability(bound, { ...readyGate, credentialMissing: true }, false).allowed,
    ).toBe(false)
    expect(getManualRefreshAvailability(bound, readyGate, true).allowed).toBe(false)
    expect(getManualRefreshAvailability(bound, readyGate, false).allowed).toBe(true)
  })

  it('手动刷新计划：ready/stale 增量全量扫描，中断可续建，不兼容全量重建', () => {
    expect(resolveCloudManualRefreshPlan(cloudProfile({ status: 'ready' }))).toEqual({
      mode: 'incremental',
      fullScan: true,
    })
    expect(resolveCloudManualRefreshPlan(cloudProfile({ status: 'stale' }))).toEqual({
      mode: 'incremental',
      fullScan: true,
    })
    expect(
      resolveCloudManualRefreshPlan(cloudProfile({ status: 'partial', resumable: true })),
    ).toEqual({
      mode: 'resume',
      fullScan: false,
    })
    expect(
      resolveCloudManualRefreshPlan(cloudProfile({ status: 'incompatible', resumable: false })),
    ).toEqual({
      mode: 'full',
      fullScan: false,
    })
    expect(resolveCloudManualRefreshPlan(cloudProfile({ status: 'absent' }))).toEqual({
      mode: 'full',
      fullScan: false,
    })
  })
})

describe('外发预览与确认文案', () => {
  it('格式化允许范围、预计上传与仅本地排除', () => {
    const lines = formatCloudPreviewLines(preview())
    expect(lines.scopeLine).toBe('允许范围：课程 2 / 知识点 10 / 笔记 25')
    expect(lines.volumeLine).toBe('预计上传：1,200 个文本块 / 48,000 字符 / 3 个请求批次')
    expect(lines.excludedLine).toBe('仅本地排除：课程 1 / 知识点 3 / 笔记 4')
  })

  it('脱敏服务地址并生成授权摘要', () => {
    expect(maskBaseUrl('https://user:pass@api.example.com/v1?key=secret#hash')).toBe(
      'https://api.example.com/v1',
    )
    expect(maskBaseUrl('')).toBe('未配置服务地址')

    const summary = buildConsentSummary({
      providerLabel: '云端服务',
      baseUrl: 'https://user:pass@api.example.com/v1?key=secret',
      model: 'text-embedding-3-small',
      scopeSummary: '全部允许出网内容',
      preview: preview(),
    })
    expect(summary.fixedCopy).toBe(CONSENT_FIXED_COPY)
    expect(summary.providerLine).toBe('服务商：云端服务（https://api.example.com/v1）')
    expect(summary.providerLine).not.toContain('secret')
    expect(summary.providerLine).not.toContain('pass')
    expect(summary.uploadLine).toContain('1,200 个文本块')
    expect(summary.excludedLine).toContain('仅本地排除')
    expect(summary.scopeLine).toContain('全部允许出网内容')

    const empty = buildConsentSummary({
      providerLabel: '',
      baseUrl: '',
      model: '',
      scopeSummary: '全部允许出网内容',
      preview: null,
    })
    expect(empty.providerLine).toContain('未选择服务商')
    expect(empty.modelLine).toContain('未指定模型')
  })

  it('手动刷新确认包含外发提醒与统计', () => {
    const message = buildManualRefreshConfirmMessage('云端索引', preview())
    expect(message).toContain(MANUAL_REFRESH_CONFIRM_PREFIX)
    expect(message).toContain('将把允许范围内容发送到云端服务商')
    expect(message).toContain('1,200 个文本块')
    expect(buildManualRefreshConfirmMessage('云端索引', null)).toContain(
      '将把允许范围内容发送到云端服务商',
    )
  })
})

describe('双任务进度归并', () => {
  it('按 task_id 分别保存并替换同配置旧任务', () => {
    let map: ProgressMap = {}
    map = mergeProgressEvent(map, progress({ task_id: 't-local', profile_id: 'p-local' }))
    map = mergeProgressEvent(map, progress({ task_id: 't-cloud', profile_id: 'p-cloud' }))
    expect(listProgressEntries(map).map((entry) => entry.task_id)).toEqual(['t-cloud', 't-local'])

    map = mergeProgressEvent(
      map,
      progress({ task_id: 't-cloud', profile_id: 'p-cloud', processed_chunks: 30, percent: 30 }),
    )
    expect(map['t-cloud'].processed_chunks).toBe(30)
    expect(map['t-local'].processed_chunks).toBe(10)

    map = mergeProgressEvent(map, progress({ task_id: 't-cloud-2', profile_id: 'p-cloud' }))
    expect(Object.keys(map).sort()).toEqual(['t-cloud-2', 't-local'])
  })

  it('任务结束后仅移除对应条目', () => {
    const map: ProgressMap = {
      't-local': progress({ task_id: 't-local', profile_id: 'p-local' }),
      't-cloud': progress({ task_id: 't-cloud', profile_id: 'p-cloud' }),
    }
    expect(
      removeProgressEntry(map, { taskId: 't-cloud', profileId: 'p-cloud' }),
    ).toEqual({ 't-local': map['t-local'] })
    expect(removeProgressEntry(map, { profileId: 'p-local' })).toEqual({
      't-cloud': map['t-cloud'],
    })
  })

  it('从运行中任务同步进度并保留事件阶段', () => {
    const existing: ProgressMap = {
      't-local': progress({
        task_id: 't-local',
        profile_id: 'p-local',
        phase: 'writing',
        percent: 88,
      }),
    }
    const synced = syncProgressWithTasks(existing, [
      task({ id: 't-local', profile_id: 'p-local', status: 'running' }),
      task({ id: 't-cloud', profile_id: 'p-cloud', status: 'running', mode: 'incremental' }),
      task({ id: 't-done', profile_id: 'p-done', status: 'succeeded' }),
    ])
    expect(Object.keys(synced).sort()).toEqual(['t-cloud', 't-local'])
    expect(synced['t-local'].phase).toBe('writing')
    expect(synced['t-local'].percent).toBe(88)
    expect(synced['t-cloud'].mode).toBe('incremental')
    expect(synced['t-done']).toBeUndefined()
  })
})

describe('错误码引导', () => {
  it('为新错误码提供界面引导文案', () => {
    expect(getRagErrorGuidance('CONSENT_REQUIRED')).toContain('授权')
    expect(getRagErrorGuidance('CLOUD_NOT_ENABLED')).toContain('云端能力总开关')
    expect(getRagErrorGuidance('CREDENTIAL_NOT_FOUND')).toContain('API Key')
    expect(getRagErrorGuidance('CLOUD_AUTH_FAILED')).toContain('API Key')
    expect(getRagErrorGuidance('EMBEDDING_DIM_MISMATCH')).toContain('维度')
    expect(getRagErrorGuidance('INDEX_INCOMPATIBLE')).toContain('全量重建')
    expect(getRagErrorGuidance('INDEX_PROFILE_IN_USE')).toContain('解绑')
    expect(getRagErrorGuidance(null)).toBe('')
    expect(getRagErrorGuidance('UNKNOWN')).toBe('')
    expect(isConsentGuidingError('CONSENT_REQUIRED')).toBe(true)
    expect(isConsentGuidingError('CLOUD_NOT_ENABLED')).toBe(false)
    expect(isCloudEnableGuidingError('CLOUD_NOT_ENABLED')).toBe(true)
  })
})
