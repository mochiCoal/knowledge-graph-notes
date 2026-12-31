import { describe, expect, it } from 'vitest'
import type { ChatMessage } from '@/types/assistant'
import type {
  BackendSettingsView,
  IndexStatusView,
  IndexStatus,
  InferenceProvider,
  RetrievalStatusView,
} from '@/types/rag'
import {
  AGENT_ORGANIZE_TARGET_HINT,
  AI_ORGANIZE_DRAFT,
  ASSISTANT_SCOPED_RETRIEVAL_EMPTY_TEXT,
  MAX_ASSISTANT_MESSAGE_CHARS,
  buildAssistantOrganizeRoute,
  countAssistantCharacters,
  formatAssistantRelativeTime,
  getAssistantIndexNotice,
  getAssistantMessageRetrievalHint,
  getAssistantMessageStatus,
  getAssistantScopedMentionCount,
  getCloudChatGate,
  getProviderToolCallingMode,
  isChatProviderEligible,
  parseAssistantRouteQuery,
  providerSupportsAgent,
  validateAssistantDraft,
} from '@/utils/assistant'

function makeProvider(overrides: Partial<InferenceProvider> = {}): InferenceProvider {
  return {
    id: 'p-ollama',
    kind: 'ollama',
    label: '本地 Ollama',
    base_url: 'http://127.0.0.1:11434',
    model: 'qwen2.5:7b',
    api_key_ref: null,
    has_api_key: false,
    capabilities: {},
    timeout_ms: 60000,
    enabled: true,
    is_builtin: true,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    ...overrides,
  }
}

function makeIndexStatus(overrides: Partial<IndexStatusView> = {}): IndexStatusView {
  return {
    profile_id: 'profile-1',
    status: 'ready' as IndexStatus,
    is_queryable: true,
    active_generation: 1,
    building_generation: null,
    resumable: false,
    chunk_count: 12,
    last_indexed_at: '2026-01-01T00:00:00Z',
    last_error: null,
    updated_at: '2026-01-01T00:00:00Z',
    active_task: null,
    ...overrides,
  }
}

function makeRetrievalStatus(
  overrides: Partial<RetrievalStatusView> = {},
): RetrievalStatusView {
  return {
    routing: 'local_first',
    cloud_profile_id: null,
    local_profile_id: 'profile-1',
    cloud_bound: false,
    cloud_queryable: false,
    cloud_status: null,
    cloud_consent: false,
    cloud_consent_at: null,
    cloud_enabled: false,
    effective_routing: 'local_first',
    degraded_reason: null,
    ...overrides,
  }
}

function makeSettingsView(
  overrides: {
    index?: Partial<IndexStatusView>
    retrieval?: Partial<RetrievalStatusView>
    cloudEnabled?: boolean
    consentAt?: string | null
    defaultProviderId?: string | null
  } = {},
): BackendSettingsView {
  return {
    embedding: {
      mode: 'local',
      active_profile_id: 'profile-1',
      auto_update: true,
      chunk_size: 400,
      chunk_overlap: 60,
    },
    retrieval: { routing: 'local_first', cloud_profile_id: null },
    chat: {
      default_provider_id: overrides.defaultProviderId ?? null,
      routing: 'local_first',
      allow_cloud_fallback: false,
      cloud_enabled: overrides.cloudEnabled ?? false,
    },
    privacy: {
      local_only_course_ids: [],
      local_only_tag_ids: [],
      cloud_consent_at:
        overrides.consentAt === undefined ? '2026-01-01T00:00:00Z' : overrides.consentAt,
    },
    index: { batch_size: 16, max_concurrency: 2 },
    usage: { retention_days: 30 },
    index_status: makeIndexStatus(overrides.index),
    retrieval_status: makeRetrievalStatus(overrides.retrieval),
  }
}

function makeMessage(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: 'm1',
    conversation_id: 'c1',
    role: 'assistant',
    mode: 'qa',
    content: '回答',
    status: 'complete',
    provider_id: 'p-ollama',
    model: 'qwen2.5:7b',
    retrieval_status: 'ok',
    sources: [],
    error_code: null,
    error_message: null,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    actions: [],
    mentions: [],
    ...overrides,
  }
}

describe('provider eligibility 与工具调用能力', () => {
  it('仅启用、支持对话的 ollama / openai_compatible 可选', () => {
    expect(isChatProviderEligible(makeProvider())).toBe(true)
    expect(
      isChatProviderEligible(makeProvider({ kind: 'openai_compatible', enabled: true })),
    ).toBe(true)
    expect(isChatProviderEligible(makeProvider({ kind: 'local_onnx' }))).toBe(false)
    expect(isChatProviderEligible(makeProvider({ enabled: false }))).toBe(false)
    expect(isChatProviderEligible(makeProvider({ capabilities: { chat: false } }))).toBe(false)
    expect(isChatProviderEligible(makeProvider({ capabilities: { chat: 'yes' } }))).toBe(true)
  })

  it('按 D3 规则解析 tool_calling 能力，缺省视为 native', () => {
    const cases: Array<[unknown, 'native' | 'json' | 'none']> = [
      [undefined, 'native'],
      [null, 'native'],
      [{}, 'native'],
      [{ tool_calling: '' }, 'native'],
      [{ tool_calling: 'native' }, 'native'],
      [{ tool_calling: 123 }, 'native'],
      [{ tool_calling: 'json' }, 'json'],
      [{ tool_calling: 'none' }, 'none'],
      [{ tool_calling: 'other' }, 'none'],
    ]
    for (const [capabilities, expected] of cases) {
      const provider = makeProvider({ capabilities })
      expect(getProviderToolCallingMode(provider)).toBe(expected)
    }
    expect(providerSupportsAgent(makeProvider({ capabilities: {} }))).toBe(true)
    expect(providerSupportsAgent(makeProvider({ capabilities: { tool_calling: 'native' } }))).toBe(
      true,
    )
    expect(providerSupportsAgent(makeProvider({ capabilities: { tool_calling: 'json' } }))).toBe(
      true,
    )
    expect(providerSupportsAgent(makeProvider({ capabilities: { tool_calling: 'none' } }))).toBe(
      false,
    )
    expect(providerSupportsAgent(makeProvider({ capabilities: { tool_calling: 'other' } }))).toBe(
      false,
    )
  })
})

describe('getCloudChatGate', () => {
  const cloudProvider = makeProvider({
    id: 'p-cloud',
    kind: 'openai_compatible',
    label: 'OpenAI 兼容',
    has_api_key: true,
    is_builtin: false,
  })

  it('Ollama 不受云端门控限制', () => {
    expect(getCloudChatGate(makeProvider(), null)).toBeNull()
  })

  it('按 API Key → 云端授权 → 云端启用顺序返回原因', () => {
    expect(
      getCloudChatGate({ ...cloudProvider, has_api_key: false }, makeSettingsView()),
    ).toMatchObject({
      code: 'CREDENTIAL_NOT_FOUND',
    })
    expect(
      getCloudChatGate(cloudProvider, makeSettingsView({ consentAt: null })),
    ).toMatchObject({
      code: 'CONSENT_REQUIRED',
    })
    expect(
      getCloudChatGate(cloudProvider, makeSettingsView({ consentAt: '   ' })),
    ).toMatchObject({
      code: 'CONSENT_REQUIRED',
    })
    expect(
      getCloudChatGate(cloudProvider, makeSettingsView({ cloudEnabled: false })),
    ).toMatchObject({
      code: 'CLOUD_NOT_ENABLED',
    })
    expect(getCloudChatGate(cloudProvider, makeSettingsView({ cloudEnabled: true }))).toBeNull()
  })
})

describe('索引与检索提示', () => {
  it('本地/云端均不可查询时提示索引未就绪', () => {
    expect(
      getAssistantIndexNotice(
        makeSettingsView({
          index: { status: 'absent', is_queryable: false },
          retrieval: { cloud_queryable: false },
        }),
      ),
    ).toBe('索引尚未就绪，回答将不引用笔记')
    expect(
      getAssistantIndexNotice(
        makeSettingsView({
          index: { status: 'ready', is_queryable: true },
          retrieval: { cloud_queryable: false },
        }),
      ),
    ).toBeNull()
    expect(
      getAssistantIndexNotice(
        makeSettingsView({ index: { status: 'stale', is_queryable: true } }),
      ),
    ).toContain('索引可能不是最新')
    expect(getAssistantIndexNotice(null)).toBeNull()
  })

  it('根据消息 retrieval_status 返回轻提示', () => {
    expect(getAssistantMessageRetrievalHint(makeMessage({ retrieval_status: 'empty' }))).toBe(
      '未检索到相关笔记内容',
    )
    expect(
      getAssistantMessageRetrievalHint(makeMessage({ retrieval_status: 'unavailable' })),
    ).toContain('索引尚未就绪')
    expect(getAssistantMessageRetrievalHint(makeMessage({ retrieval_status: 'skipped' }))).toBeNull()
    expect(getAssistantMessageRetrievalHint(makeMessage({ retrieval_status: 'ok' }))).toBeNull()
    expect(
      getAssistantMessageRetrievalHint(makeMessage({ role: 'user', retrieval_status: 'empty' })),
    ).toBeNull()
    expect(
      getAssistantMessageRetrievalHint(makeMessage({ retrieval_status: 'empty', mode: 'qa' }), {
        scopedMentionCount: 1,
      }),
    ).toBe(ASSISTANT_SCOPED_RETRIEVAL_EMPTY_TEXT)
    expect(
      getAssistantMessageRetrievalHint(makeMessage({ retrieval_status: 'empty', mode: 'agent' }), {
        scopedMentionCount: 1,
      }),
    ).toBe('未检索到相关笔记内容')
  })

  it('从相邻前一条用户消息统计范围检索提及数量', () => {
    const userWithMentions = makeMessage({
      id: 'u1',
      role: 'user',
      mentions: [
        {
          id: 'mention-1',
          message_id: 'u1',
          note_id: 'note-a',
          note_title: '链表笔记',
          role: 'reference',
          start_offset: 0,
          end_offset: 5,
          note_status: 'available',
        },
      ],
    })
    const assistant = makeMessage({ id: 'a1', role: 'assistant' })
    const legacyUser = makeMessage({ id: 'u0', role: 'user', mentions: [] })
    const messages = [legacyUser, userWithMentions, assistant]
    expect(getAssistantScopedMentionCount(messages, 0)).toBe(0)
    expect(getAssistantScopedMentionCount(messages, 1)).toBe(0)
    expect(getAssistantScopedMentionCount(messages, 2)).toBe(1)
    expect(
      getAssistantScopedMentionCount([userWithMentions, makeMessage({ id: 'a2' })], 1),
    ).toBe(1)
  })
})

describe('消息状态呈现', () => {
  it('生成中 / 停止中 / 已停止 / 中断', () => {
    expect(getAssistantMessageStatus(makeMessage({ status: 'streaming' }))).toMatchObject({
      kind: 'generating',
      label: '正在生成…',
      canRetry: false,
    })
    expect(
      getAssistantMessageStatus(makeMessage({ status: 'streaming' }), { stopping: true }),
    ).toMatchObject({
      kind: 'stopping',
      label: '正在停止…',
    })
    expect(getAssistantMessageStatus(makeMessage({ status: 'cancelled' }))).toMatchObject({
      kind: 'cancelled',
      label: '已停止生成',
    })
    expect(getAssistantMessageStatus(makeMessage({ status: 'interrupted' }))).toMatchObject({
      kind: 'interrupted',
      label: '生成已中断',
      canRetry: false,
    })
    expect(getAssistantMessageStatus(makeMessage({ status: 'complete' }))).toMatchObject({
      kind: null,
    })
    expect(getAssistantMessageStatus(makeMessage({ role: 'user', status: 'streaming' }))).toMatchObject(
      {
        kind: null,
      },
    )
  })

  it('错误状态拆分中文提示与错误码，并允许重试', () => {
    expect(
      getAssistantMessageStatus(
        makeMessage({
          status: 'error',
          error_code: 'CHAT_TIMEOUT',
          error_message: 'CHAT_TIMEOUT: 请求超时，请稍后重试',
        }),
      ),
    ).toMatchObject({
      kind: 'error',
      label: '生成失败',
      errorCode: 'CHAT_TIMEOUT',
      errorMessage: '请求超时，请稍后重试',
      canRetry: true,
    })
    expect(
      getAssistantMessageStatus(
        makeMessage({
          status: 'error',
          error_code: null,
          error_message: 'CHAT_UNAVAILABLE: 服务不可用',
        }),
      ),
    ).toMatchObject({
      errorCode: 'CHAT_UNAVAILABLE',
      errorMessage: '服务不可用',
      canRetry: true,
    })
    expect(
      getAssistantMessageStatus(
        makeMessage({ status: 'error', error_code: null, error_message: '  ' }),
      ),
    ).toMatchObject({
      errorCode: null,
      errorMessage: '回答生成失败，请稍后重试',
    })
  })
})

describe('输入校验与时间格式', () => {
  it('按 Unicode 字符计数并校验 1–4000 字', () => {
    expect(countAssistantCharacters('你好😀')).toBe(3)
    expect(validateAssistantDraft('   ')).toBe('请输入问题或整理要求')
    expect(validateAssistantDraft('问题')).toBeNull()
    expect(validateAssistantDraft('字'.repeat(4000))).toBeNull()
    expect(validateAssistantDraft('字'.repeat(4001))).toBe('消息不能超过 4000 字')
  })

  it('格式化会话相对时间', () => {
    const now = new Date(2026, 11, 20, 12, 0, 0).getTime()
    const iso = (offsetMs: number) => new Date(now - offsetMs).toISOString()
    expect(formatAssistantRelativeTime(iso(30_000), now)).toBe('刚刚')
    expect(formatAssistantRelativeTime(iso(5 * 60_000), now)).toBe('5 分钟前')
    expect(formatAssistantRelativeTime(iso(2 * 3_600_000), now)).toBe('2 小时前')
    expect(formatAssistantRelativeTime(iso(30 * 3_600_000), now)).toBe('昨天')
    expect(formatAssistantRelativeTime(iso(3 * 86_400_000), now)).toBe('3 天前')
    const old = new Date(2026, 10, 10, 12, 0, 0).toISOString()
    expect(formatAssistantRelativeTime(old, now)).toBe('2026-11-10')
    expect(formatAssistantRelativeTime('invalid', now)).toBe('')
  })
})

describe('助手路由 query 解析与整理入口', () => {
  it('单份资料必须同时核对课程，冲突和歧义参数不扩大范围', () => {
    const query = { source: 'materials', material: 'a', course: 'c' }
    expect(parseAssistantRouteQuery(query)).toMatchObject({
      materials: { material: 'a', course: 'c' }, hasAny: true, draft: null,
    })
    for (const extra of [{ material: '' }, { material: ['a'] }, { note: 'n' },
      { mode: 'agent' }, { course: null }, { draft: '正文' }]) {
      expect(parseAssistantRouteQuery({ ...query, ...extra })).toMatchObject({
        materials: { invalid: true }, noteId: null, draft: null,
      })
    }
  })

  it('解析 mode / kp / note / draft 并支持数组 query 与裁剪', () => {
    expect(
      parseAssistantRouteQuery({
        mode: 'agent',
        kp: ' kp-1 ',
        note: ' note-a ',
        draft: ' 整理当前笔记 ',
      }),
    ).toEqual({
      mode: 'agent',
      knowledgePointId: 'kp-1',
      noteId: 'note-a',
      draft: '整理当前笔记',
      hasAny: true,
    })

    expect(
      parseAssistantRouteQuery({
        mode: ['qa', 'agent'],
        kp: ['kp-2'],
        note: ['note-b'],
        draft: ['草稿'],
      }),
    ).toEqual({
      mode: 'qa',
      knowledgePointId: 'kp-2',
      noteId: 'note-b',
      draft: '草稿',
      hasAny: true,
    })

    expect(parseAssistantRouteQuery({})).toEqual({
      mode: null,
      knowledgePointId: null,
      noteId: null,
      draft: null,
      hasAny: false,
    })
  })

  it('非法 mode 置空，空白 kp/note/draft 置空，超长草稿按字符截断', () => {
    expect(
      parseAssistantRouteQuery({
        mode: 'other',
        kp: '   ',
        note: '   ',
        draft: '   ',
      }),
    ).toEqual({
      mode: null,
      knowledgePointId: null,
      noteId: null,
      draft: null,
      hasAny: true,
    })

    const truncated = parseAssistantRouteQuery({ draft: '字'.repeat(MAX_ASSISTANT_MESSAGE_CHARS + 5) })
    expect(truncated.draft).toHaveLength(MAX_ASSISTANT_MESSAGE_CHARS)
    expect(truncated.hasAny).toBe(true)

    const noteOnly = parseAssistantRouteQuery({ note: ' note-a ' })
    expect(noteOnly.noteId).toBe('note-a')
    expect(noteOnly.hasAny).toBe(true)
  })

  it('构造 AI 整理入口路由，可按需携带笔记 ID，缺少知识点时返回 null', () => {
    expect(AGENT_ORGANIZE_TARGET_HINT).toBe('请先输入 @ 选择要整理的笔记')
    expect(buildAssistantOrganizeRoute(' kp-1 ')).toEqual({
      path: '/assistant',
      query: {
        mode: 'agent',
        kp: 'kp-1',
        draft: AI_ORGANIZE_DRAFT,
      },
    })
    expect(buildAssistantOrganizeRoute(' kp-1 ', ' note-a ')).toEqual({
      path: '/assistant',
      query: {
        mode: 'agent',
        kp: 'kp-1',
        draft: AI_ORGANIZE_DRAFT,
        note: 'note-a',
      },
    })
    expect(buildAssistantOrganizeRoute('kp-1', '   ')).toEqual({
      path: '/assistant',
      query: {
        mode: 'agent',
        kp: 'kp-1',
        draft: AI_ORGANIZE_DRAFT,
      },
    })
    expect(buildAssistantOrganizeRoute(null, 'note-a')).toBeNull()
    expect(buildAssistantOrganizeRoute('   ', 'note-a')).toBeNull()
  })
})
