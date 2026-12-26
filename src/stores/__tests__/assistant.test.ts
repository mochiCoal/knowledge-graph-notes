import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useAssistantStore } from '@/stores/assistant'
import type {
  ChatAction,
  ChatConversationDetail,
  ChatConversationSummary,
  ChatDeltaEvent,
  ChatMessage,
  ChatRunFinishedEvent,
  ChatRunStartedEvent,
  ChatSource,
  ChatStepEvent,
} from '@/types/assistant'
import type {
  BackendSettings,
  BackendSettingsView,
  IndexStatusView,
  InferenceProvider,
  RetrievalStatusView,
} from '@/types/rag'

const apiMock = vi.hoisted(() => ({
  listConversations: vi.fn(),
  getConversation: vi.fn(),
  renameConversation: vi.fn(),
  deleteConversation: vi.fn(),
  startRun: vi.fn(),
  cancelRun: vi.fn(),
  applyChatAction: vi.fn(),
  rejectChatAction: vi.fn(),
  undoChatAction: vi.fn(),
}))

const ragMock = vi.hoisted(() => ({
  listInferenceProviders: vi.fn(),
  getBackendSettings: vi.fn(),
  updateBackendSettings: vi.fn(),
}))

const listenerMock = vi.hoisted(() => ({
  started: [] as Array<(event: ChatRunStartedEvent) => void>,
  delta: [] as Array<(event: ChatDeltaEvent) => void>,
  step: [] as Array<(event: unknown) => void>,
  finished: [] as Array<(event: ChatRunFinishedEvent) => void>,
}))

vi.mock('@/services/assistant', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/assistant')>()
  return {
    ...actual,
    assistantApi: apiMock,
    listenChatRunStarted: (handler: (event: ChatRunStartedEvent) => void) => {
      listenerMock.started.push(handler)
      return Promise.resolve(vi.fn())
    },
    listenChatDelta: (handler: (event: ChatDeltaEvent) => void) => {
      listenerMock.delta.push(handler)
      return Promise.resolve(vi.fn())
    },
    listenChatStep: (handler: (event: unknown) => void) => {
      listenerMock.step.push(handler)
      return Promise.resolve(vi.fn())
    },
    listenChatRunFinished: (handler: (event: ChatRunFinishedEvent) => void) => {
      listenerMock.finished.push(handler)
      return Promise.resolve(vi.fn())
    },
  }
})

vi.mock('@/services/rag', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/rag')>()
  return {
    ...actual,
    ragApi: ragMock,
  }
})

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T
}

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

function makeSettings(overrides: Partial<BackendSettings> = {}): BackendSettings {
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
      default_provider_id: 'p-ollama',
      routing: 'local_first',
      allow_cloud_fallback: false,
      cloud_enabled: false,
    },
    privacy: {
      local_only_course_ids: [],
      local_only_tag_ids: [],
      cloud_consent_at: '2026-01-01T00:00:00Z',
    },
    index: { batch_size: 16, max_concurrency: 2 },
    usage: { retention_days: 30 },
    ...overrides,
  }
}

function makeSettingsView(
  overrides: {
    defaultProviderId?: string | null
    cloudEnabled?: boolean
    consentAt?: string | null
    index?: Partial<IndexStatusView>
    retrieval?: Partial<RetrievalStatusView>
  } = {},
): BackendSettingsView {
  const base = makeSettings({
    chat: {
      default_provider_id:
        overrides.defaultProviderId === undefined ? 'p-ollama' : overrides.defaultProviderId,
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
  })
  return {
    ...base,
    index_status: {
      profile_id: 'profile-1',
      status: 'ready',
      is_queryable: true,
      active_generation: 1,
      building_generation: null,
      resumable: false,
      chunk_count: 10,
      last_indexed_at: '2026-01-01T00:00:00Z',
      last_error: null,
      updated_at: '2026-01-01T00:00:00Z',
      active_task: null,
      ...overrides.index,
    },
    retrieval_status: {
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
      ...overrides.retrieval,
    },
  }
}

function makeSource(overrides: Partial<ChatSource> = {}): ChatSource {
  return {
    index: 1,
    chunk_id: 'chunk-1',
    note_id: 'note-1',
    knowledge_point_id: 'kp-1',
    course_id: 'course-1',
    heading: '第一章',
    label: '链表笔记 · 第一章',
    snippet: '链表片段',
    stale: false,
    ...overrides,
  }
}

function makeMessage(
  id: string,
  role: 'user' | 'assistant',
  overrides: Partial<ChatMessage> = {},
): ChatMessage {
  return {
    id,
    conversation_id: 'c1',
    role,
    mode: 'qa',
    content: role === 'user' ? '问题' : '回答',
    status: role === 'user' ? 'complete' : 'complete',
    provider_id: 'p-ollama',
    model: 'qwen2.5:7b',
    retrieval_status: 'ok',
    sources: null,
    error_code: null,
    error_message: null,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    actions: [],
    mentions: [],
    ...overrides,
  }
}

function makeSummary(
  id: string,
  overrides: Partial<ChatConversationSummary> = {},
): ChatConversationSummary {
  return {
    id,
    title: `会话 ${id}`,
    provider_id: 'p-ollama',
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-02T00:00:00Z',
    message_count: 1,
    last_message_preview: '预览',
    pending_action_count: 0,
    ...overrides,
  }
}

function makeDetail(
  id: string,
  messages: ChatMessage[],
  title = `会话 ${id}`,
  actions: ChatAction[] = [],
): ChatConversationDetail {
  return {
    conversation: {
      id,
      title,
      provider_id: 'p-ollama',
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-02T00:00:00Z',
    },
    messages,
    actions,
  }
}

function makeAction(id: string, overrides: Partial<ChatAction> = {}): ChatAction {
  return {
    id,
    conversation_id: 'c1',
    message_id: 'a1',
    action_type: 'update_note',
    title: '改写笔记：线性表',
    input: { note_id: 'n1', title: '线性表', content: '新正文' },
    preview: {
      before: { title: '线性表', content: '第一行\n第二行' },
      after: { title: '线性表', content: '第一行\n修改后的第二行' },
    },
    status: 'pending',
    result: null,
    undo: null,
    error_message: null,
    created_at: '2026-12-20T00:00:00Z',
    updated_at: '2026-12-20T00:00:00Z',
    decided_at: null,
    ...overrides,
  }
}

function makeStepEvent(
  overrides: Partial<ChatStepEvent> &
    Pick<ChatStepEvent, 'step_index' | 'kind' | 'name' | 'status'>,
): ChatStepEvent {
  return {
    run_id: 'r1',
    conversation_id: 'c1',
    message_id: 'a1',
    summary: '',
    action_id: null,
    ...overrides,
  }
}

async function flushAsync(): Promise<void> {
  for (let round = 0; round < 4; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function setupDefaultProviders() {
  ragMock.listInferenceProviders.mockResolvedValue([makeProvider()])
  ragMock.getBackendSettings.mockResolvedValue(makeSettingsView())
}

beforeEach(() => {
  setActivePinia(createPinia())
  apiMock.listConversations.mockReset().mockResolvedValue([])
  apiMock.getConversation.mockReset().mockImplementation(async (id: string) => makeDetail(id, []))
  apiMock.renameConversation.mockReset()
  apiMock.deleteConversation.mockReset().mockResolvedValue(undefined)
  apiMock.startRun.mockReset()
  apiMock.cancelRun.mockReset().mockResolvedValue(undefined)
  apiMock.applyChatAction.mockReset()
  apiMock.rejectChatAction.mockReset()
  apiMock.undoChatAction.mockReset()
  ragMock.listInferenceProviders.mockReset().mockResolvedValue([])
  ragMock.getBackendSettings.mockReset().mockResolvedValue(makeSettingsView())
  ragMock.updateBackendSettings.mockReset().mockImplementation(async (patch) => {
    const base = makeSettings()
    return {
      ...base,
      chat: {
        ...base.chat,
        default_provider_id: patch.chat?.default_provider_id ?? null,
      },
    }
  })
  listenerMock.started.length = 0
  listenerMock.delta.length = 0
  listenerMock.step.length = 0
  listenerMock.finished.length = 0
})

describe('事件监听与流式状态归并', () => {
  it('只注册一次监听，按 message_id 合并增量并进入完成状态', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([makeSummary('c1', { title: '链表笔记' })])
    const source = makeSource()
    apiMock.getConversation.mockImplementation(async () =>
      makeDetail(
        'c1',
        [
          makeMessage('u1', 'user', { content: '什么是链表？' }),
          makeMessage('a1', 'assistant', {
            conversation_id: 'c1',
            content: '',
            status: 'streaming',
            provider_id: null,
            model: null,
            retrieval_status: 'ok',
            sources: null,
          }),
        ],
        '链表笔记',
      ),
    )

    const store = useAssistantStore()
    await store.initialize()
    expect(listenerMock.started).toHaveLength(1)
    expect(listenerMock.delta).toHaveLength(1)
    expect(listenerMock.step).toHaveLength(1)
    expect(listenerMock.finished).toHaveLength(1)
    await store.ensureListeners()
    expect(listenerMock.started).toHaveLength(1)
    expect(store.currentConversationId).toBe('c1')

    const started = listenerMock.started[0]!
    const delta = listenerMock.delta[0]!
    const finished = listenerMock.finished[0]!

    started({
      run_id: 'r1',
      conversation_id: 'c1',
      user_message_id: 'u1',
      assistant_message_id: 'a1',
      mode: 'qa',
      provider_id: 'p-ollama',
      provider_label: '本地 Ollama',
      model: 'qwen2.5:7b',
      retrieval_status: 'ok',
      sources: [source],
    })
    expect(store.activeRun).toMatchObject({ runId: 'r1', status: 'streaming' })
    let assistant = store.currentDetail!.messages[1]!
    expect(assistant.sources).toEqual([source])
    expect(assistant.provider_id).toBe('p-ollama')
    expect(assistant.model).toBe('qwen2.5:7b')

    delta({ run_id: 'r1', conversation_id: 'c1', message_id: 'a1', delta: '你' })
    delta({ run_id: 'r1', conversation_id: 'c1', message_id: 'a-other', delta: '错' })
    delta({ run_id: 'other-run', conversation_id: 'c1', message_id: 'a1', delta: '错' })
    delta({ run_id: 'r1', conversation_id: 'other-conversation', message_id: 'a1', delta: '错' })
    delta({ run_id: 'r1', conversation_id: 'c1', message_id: 'a1', delta: '好' })

    expect(store.activeRun?.content).toBe('你好')
    assistant = store.currentDetail!.messages[1]!
    expect(assistant.content).toBe('你好')
    expect(assistant.status).toBe('streaming')

    finished({
      run_id: 'r1',
      conversation_id: 'c1',
      message_id: 'a1',
      status: 'complete',
      error_code: null,
      error_message: null,
      action_ids: [],
      finished_at: '2026-01-02T00:00:00Z',
    })
    expect(store.activeRun).toBeNull()
    assistant = store.currentDetail!.messages[1]!
    expect(assistant.status).toBe('complete')
    expect(assistant.content).toBe('你好')
    expect(assistant.sources).toEqual([source])
    expect(assistant.updated_at).toBe('2026-01-02T00:00:00Z')

    delta({ run_id: 'r1', conversation_id: 'c1', message_id: 'a1', delta: '迟到' })
    expect(store.currentDetail!.messages[1]!.content).toBe('你好')
  })

  it('跨会话事件隔离，重新加载详情时合并运行中的内容', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([
      makeSummary('c1', { updated_at: '2026-01-03T00:00:00Z' }),
      makeSummary('c2', { updated_at: '2026-01-02T00:00:00Z' }),
    ])
    apiMock.getConversation.mockImplementation(async (id: string) => {
      if (id === 'c2') {
        return makeDetail(
          'c2',
          [
            makeMessage('u2', 'user', { conversation_id: 'c2', content: '第二问' }),
            makeMessage('a2', 'assistant', {
              conversation_id: 'c2',
              content: '',
              status: 'streaming',
              sources: null,
            }),
          ],
          '会话二',
        )
      }
      return makeDetail(
        'c1',
        [
          makeMessage('u1', 'user', { content: '第一问' }),
          makeMessage('a1', 'assistant', { content: '第一答', status: 'complete' }),
        ],
        '会话一',
      )
    })

    const store = useAssistantStore()
    await store.initialize()
    expect(store.currentConversationId).toBe('c1')
    const c1Snapshot = clone(store.currentDetail)

    const started = listenerMock.started[0]!
    const delta = listenerMock.delta[0]!
    const finished = listenerMock.finished[0]!
    const source = makeSource({ chunk_id: 'chunk-c2' })

    started({
      run_id: 'r2',
      conversation_id: 'c2',
      user_message_id: 'u2',
      assistant_message_id: 'a2',
      mode: 'qa',
      provider_id: 'p-ollama',
      provider_label: '本地 Ollama',
      model: 'qwen2.5:7b',
      retrieval_status: 'ok',
      sources: [source],
    })
    delta({ run_id: 'r2', conversation_id: 'c2', message_id: 'a2', delta: '部分回答' })

    expect(store.activeRuns.c2?.content).toBe('部分回答')
    expect(store.activeRun).toBeNull()
    expect(store.currentDetail).toEqual(c1Snapshot)

    await store.selectConversation('c2')
    const merged = store.currentDetail!.messages.find((item) => item.id === 'a2')!
    expect(merged.content).toBe('部分回答')
    expect(merged.status).toBe('streaming')
    expect(merged.sources).toEqual([source])

    finished({
      run_id: 'r2',
      conversation_id: 'c2',
      message_id: 'a2',
      status: 'complete',
      error_code: null,
      error_message: null,
      action_ids: [],
      finished_at: '2026-01-04T00:00:00Z',
    })
    expect(store.activeRuns.c2).toBeUndefined()
    const settled = store.currentDetail!.messages.find((item) => item.id === 'a2')!
    expect(settled.status).toBe('complete')
    expect(settled.content).toBe('部分回答')
  })
})

describe('发送、停止与重试', () => {
  it('发送后进入生成态，重复发送被拒绝；停止立即进入停止中，最终状态由 run-finished 决定', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([])
    const detail = makeDetail(
      'c-new',
      [
        makeMessage('u1', 'user', { conversation_id: 'c-new', content: '你好' }),
        makeMessage('a1', 'assistant', {
          conversation_id: 'c-new',
          content: '',
          status: 'streaming',
          sources: null,
        }),
      ],
      '新对话',
    )
    apiMock.getConversation.mockImplementation(async () => clone(detail))
    apiMock.startRun.mockResolvedValue({
      run_id: 'r1',
      conversation_id: 'c-new',
      user_message_id: 'u1',
      assistant_message_id: 'a1',
    })

    const store = useAssistantStore()
    await store.initialize()
    expect(store.currentConversationId).toBeNull()

    const started = listenerMock.started[0]!
    const delta = listenerMock.delta[0]!
    const finished = listenerMock.finished[0]!

    const sent = await store.sendMessage('你好')
    expect(sent).toBe(true)
    expect(apiMock.startRun).toHaveBeenCalledTimes(1)
    expect(apiMock.startRun.mock.calls[0]?.[0]).toMatchObject({
      conversationId: null,
      content: '你好',
      options: { mode: 'qa', providerId: 'p-ollama', useRetrieval: true },
    })
    const firstOptions = (apiMock.startRun.mock.calls[0]?.[0] as { options: Record<string, unknown> })
      .options
    expect(firstOptions).not.toHaveProperty('mentions')
    expect(store.currentConversationId).toBe('c-new')
    expect(store.activeRun).toMatchObject({ runId: 'r1', status: 'streaming' })
    expect(store.currentDetail!.messages.map((item) => item.id)).toEqual(['u1', 'a1'])

    const blocked = await store.sendMessage('再问一句')
    expect(blocked).toBe(false)
    expect(apiMock.startRun).toHaveBeenCalledTimes(1)
    expect(store.actionError).toMatchObject({ code: 'CHAT_RUN_ACTIVE' })
    store.clearActionError()

    started({
      run_id: 'r1',
      conversation_id: 'c-new',
      user_message_id: 'u1',
      assistant_message_id: 'a1',
      mode: 'qa',
      provider_id: 'p-ollama',
      provider_label: '本地 Ollama',
      model: 'qwen2.5:7b',
      retrieval_status: 'empty',
      sources: [],
    })
    delta({ run_id: 'r1', conversation_id: 'c-new', message_id: 'a1', delta: '已有内容' })
    const assistantMessage = () => store.currentDetail!.messages.find((item) => item.id === 'a1')!
    expect(assistantMessage().content).toBe('已有内容')
    expect(assistantMessage().retrieval_status).toBe('empty')

    let resolveCancel: (() => void) | null = null
    apiMock.cancelRun.mockReturnValueOnce(
      new Promise<void>((resolve) => {
        resolveCancel = resolve
      }),
    )
    const cancelPromise = store.cancelCurrentRun()
    expect(store.activeRun?.status).toBe('stopping')
    expect(assistantMessage().status).toBe('streaming')
    expect(apiMock.cancelRun).toHaveBeenCalledWith('r1')

    resolveCancel!()
    await expect(cancelPromise).resolves.toBe(true)
    expect(store.activeRun?.status).toBe('stopping')
    expect(assistantMessage().status).toBe('streaming')

    finished({
      run_id: 'r1',
      conversation_id: 'c-new',
      message_id: 'a1',
      status: 'cancelled',
      error_code: null,
      error_message: null,
      action_ids: [],
      finished_at: '2026-01-05T00:00:00Z',
    })
    expect(store.activeRun).toBeNull()
    expect(assistantMessage().status).toBe('cancelled')
    expect(assistantMessage().content).toBe('已有内容')
  })

  it('云端门控未满足时阻止发送且不调用命令', async () => {
    ragMock.listInferenceProviders.mockResolvedValue([
      makeProvider({
        id: 'p-cloud',
        kind: 'openai_compatible',
        label: '云端模型',
        has_api_key: true,
        is_builtin: false,
      }),
    ])
    ragMock.getBackendSettings.mockResolvedValue(
      makeSettingsView({
        defaultProviderId: 'p-cloud',
        consentAt: null,
        cloudEnabled: true,
      }),
    )
    apiMock.listConversations.mockResolvedValue([])

    const store = useAssistantStore()
    await store.initialize()
    expect(store.selectedProviderId).toBe('p-cloud')
    expect(store.cloudGate).toMatchObject({ code: 'CONSENT_REQUIRED' })
    expect(store.chatBlockReason).toBe(store.cloudGate?.message)

    const sent = await store.sendMessage('你好')
    expect(sent).toBe(false)
    expect(apiMock.startRun).not.toHaveBeenCalled()
    expect(store.actionError).toEqual({
      code: 'CONSENT_REQUIRED',
      message: store.cloudGate?.message,
    })
  })

  it('运行失败保留错误码与中文提示，重试使用相同用户内容发起新运行', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([makeSummary('c1', { title: '失败会话' })])
    const failedDetail = makeDetail(
      'c1',
      [
        makeMessage('u1', 'user', { content: '原问题' }),
        makeMessage('a1', 'assistant', {
          content: '',
          status: 'error',
          error_code: 'CHAT_TIMEOUT',
          error_message: 'CHAT_TIMEOUT: 请求超时',
          sources: [],
        }),
      ],
      '失败会话',
    )
    apiMock.getConversation.mockImplementation(async () => clone(failedDetail))

    const store = useAssistantStore()
    await store.initialize()
    expect(store.currentConversationId).toBe('c1')

    apiMock.startRun.mockRejectedValueOnce('CHAT_TIMEOUT: 请求超时')
    const firstAttempt = await store.sendMessage('新问题')
    expect(firstAttempt).toBe(false)
    expect(store.actionError).toEqual({ code: 'CHAT_TIMEOUT', message: '请求超时' })
    expect(store.sending).toBe(false)
    expect(store.activeRuns.c1).toBeUndefined()

    store.clearActionError()
    const retryDetail = makeDetail(
      'c1',
      [
        ...failedDetail.messages,
        makeMessage('u2', 'user', { id: 'u2', conversation_id: 'c1', content: '原问题' }),
        makeMessage('a2', 'assistant', {
          conversation_id: 'c1',
          content: '',
          status: 'streaming',
          sources: null,
        }),
      ],
      '失败会话',
    )
    apiMock.getConversation.mockImplementation(async () => clone(retryDetail))
    apiMock.startRun.mockResolvedValueOnce({
      run_id: 'r2',
      conversation_id: 'c1',
      user_message_id: 'u2',
      assistant_message_id: 'a2',
    })

    const retried = await store.retryMessage('a1')
    expect(retried).toBe(true)
    expect(apiMock.startRun).toHaveBeenCalledTimes(2)
    expect(apiMock.startRun.mock.calls[1]?.[0]).toMatchObject({
      conversationId: 'c1',
      content: '原问题',
      options: { mode: 'qa' },
    })
    expect(store.currentDetail!.messages.map((item) => item.id)).toEqual(['u1', 'a1', 'u2', 'a2'])
    expect(store.activeRun).toMatchObject({ runId: 'r2', status: 'streaming' })
    const retryOptions = (
      apiMock.startRun.mock.calls[1]?.[0] as { options: Record<string, unknown> }
    ).options
    expect(retryOptions).not.toHaveProperty('mentions')
  })

  it('agent 整理快捷指令缺少提及时本地拒绝发送', async () => {
    setupDefaultProviders()
    const store = useAssistantStore()
    await store.initialize()
    expect(store.setMode('agent')).toBe(true)

    const sent = await store.sendMessage('整理当前笔记')
    expect(sent).toBe(false)
    expect(apiMock.startRun).not.toHaveBeenCalled()
    expect(store.actionError).toEqual({
      code: 'CHAT_MENTION_REQUIRED',
      message: '请先输入 @ 选择要整理的笔记',
    })
  })

  it('sendMessage 携带 mentions 发起运行', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([])
    const mentions = [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }]
    const detail = makeDetail(
      'c-new',
      [
        makeMessage('u1', 'user', {
          conversation_id: 'c-new',
          mode: 'agent',
          content: '@链表笔记 整理当前笔记',
        }),
        makeMessage('a1', 'assistant', {
          conversation_id: 'c-new',
          mode: 'agent',
          content: '',
          status: 'streaming',
          sources: null,
        }),
      ],
      '整理会话',
    )
    apiMock.getConversation.mockImplementation(async () => clone(detail))
    apiMock.startRun.mockResolvedValueOnce({
      run_id: 'r1',
      conversation_id: 'c-new',
      user_message_id: 'u1',
      assistant_message_id: 'a1',
    })

    const store = useAssistantStore()
    await store.initialize()
    expect(store.setMode('agent')).toBe(true)
    await expect(store.sendMessage('@链表笔记 整理当前笔记', mentions)).resolves.toBe(true)
    expect(apiMock.startRun).toHaveBeenCalledTimes(1)
    expect(apiMock.startRun.mock.calls[0]?.[0]).toMatchObject({
      content: '@链表笔记 整理当前笔记',
      options: { mode: 'agent', mentions },
    })
  })

  it('后端返回失效提及错误时保留中文错误码与提示', async () => {
    setupDefaultProviders()
    const store = useAssistantStore()
    await store.initialize()
    expect(store.setMode('agent')).toBe(true)
    apiMock.startRun.mockRejectedValueOnce(
      'CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择',
    )
    const mentions = [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }]

    await expect(store.sendMessage('@链表笔记 整理当前笔记', mentions)).resolves.toBe(false)
    expect(store.actionError).toEqual({
      code: 'CHAT_MENTION_INVALID',
      message: '所选笔记已失效或提及格式不正确，请移除后重新选择',
    })
    expect(store.sending).toBe(false)
  })

  it('retryMessage 将历史提及转换为发送入参并携带', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([makeSummary('c1', { title: '整理失败' })])
    const userMentions = [
      {
        id: 'm1',
        message_id: 'u1',
        note_id: 'note-a',
        note_title: '链表笔记',
        role: 'target' as const,
        start_offset: 0,
        end_offset: 5,
        note_status: 'available' as const,
      },
    ]
    const failedDetail = makeDetail(
      'c1',
      [
        makeMessage('u1', 'user', {
          content: '@链表笔记 整理当前笔记',
          mode: 'agent',
          mentions: userMentions,
        }),
        makeMessage('a1', 'assistant', {
          mode: 'agent',
          content: '',
          status: 'error',
          error_code: 'CHAT_TIMEOUT',
          error_message: 'CHAT_TIMEOUT: 请求超时',
          sources: [],
        }),
      ],
      '整理失败',
    )
    apiMock.getConversation.mockImplementation(async () => clone(failedDetail))

    const store = useAssistantStore()
    await store.initialize()
    expect(store.currentConversationId).toBe('c1')

    const retryDetail = makeDetail(
      'c1',
      [
        ...failedDetail.messages,
        makeMessage('u2', 'user', {
          conversation_id: 'c1',
          content: '@链表笔记 整理当前笔记',
          mode: 'agent',
          mentions: userMentions,
        }),
        makeMessage('a2', 'assistant', {
          conversation_id: 'c1',
          mode: 'agent',
          content: '',
          status: 'streaming',
          sources: null,
        }),
      ],
      '整理失败',
    )
    apiMock.getConversation.mockImplementation(async () => clone(retryDetail))
    apiMock.startRun.mockResolvedValueOnce({
      run_id: 'r2',
      conversation_id: 'c1',
      user_message_id: 'u2',
      assistant_message_id: 'a2',
    })

    await expect(store.retryMessage('a1')).resolves.toBe(true)
    expect(apiMock.startRun.mock.calls[0]?.[0]).toMatchObject({
      conversationId: 'c1',
      content: '@链表笔记 整理当前笔记',
      options: {
        mode: 'agent',
        mentions: [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }],
      },
    })
  })

  it('重试携带已失效笔记时展示后端 CHAT_MENTION_INVALID 提示', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([makeSummary('c1', { title: '整理失败' })])
    const trashedMention = {
      id: 'm1',
      message_id: 'u1',
      note_id: 'note-a',
      note_title: '链表笔记',
      role: 'target' as const,
      start_offset: 0,
      end_offset: 5,
      note_status: 'trashed' as const,
    }
    const failedDetail = makeDetail(
      'c1',
      [
        makeMessage('u1', 'user', {
          content: '@链表笔记 整理当前笔记',
          mode: 'agent',
          mentions: [trashedMention],
        }),
        makeMessage('a1', 'assistant', {
          mode: 'agent',
          content: '',
          status: 'error',
          error_code: 'CHAT_TIMEOUT',
          error_message: 'CHAT_TIMEOUT: 请求超时',
          sources: [],
        }),
      ],
      '整理失败',
    )
    apiMock.getConversation.mockImplementation(async () => clone(failedDetail))
    apiMock.startRun.mockRejectedValueOnce(
      'CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择',
    )

    const store = useAssistantStore()
    await store.initialize()
    await expect(store.retryMessage('a1')).resolves.toBe(false)
    expect(apiMock.startRun).toHaveBeenCalledWith(
      expect.objectContaining({
        content: '@链表笔记 整理当前笔记',
        options: expect.objectContaining({
          mentions: [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }],
        }),
      }),
    )
    expect(store.actionError).toEqual({
      code: 'CHAT_MENTION_INVALID',
      message: '所选笔记已失效或提及格式不正确，请移除后重新选择',
    })
  })
})

describe('提供方选择与会话管理', () => {
  it('过滤可用提供方，变更默认提供方时写回设置并同步整理模式可用性', async () => {
    ragMock.listInferenceProviders.mockResolvedValue([
      makeProvider({
        id: 'p-ollama',
        label: '本地 Ollama',
        capabilities: { tool_calling: 'json' },
      }),
      makeProvider({
        id: 'p-cloud',
        kind: 'openai_compatible',
        label: '云端模型',
        has_api_key: true,
        is_builtin: false,
        capabilities: { tool_calling: 'native' },
      }),
      makeProvider({
        id: 'p-noagent',
        label: '不支持工具调用的模型',
        capabilities: { tool_calling: 'none' },
      }),
      makeProvider({ id: 'p-disabled', enabled: false }),
      makeProvider({ id: 'p-local', kind: 'local_onnx' }),
      makeProvider({ id: 'p-nochat', capabilities: { chat: false } }),
    ])
    ragMock.getBackendSettings.mockResolvedValue(
      makeSettingsView({ defaultProviderId: 'p-ollama' }),
    )
    apiMock.listConversations.mockResolvedValue([])

    const store = useAssistantStore()
    await store.initialize()
    expect(store.eligibleProviders.map((item) => item.id)).toEqual([
      'p-ollama',
      'p-cloud',
      'p-noagent',
    ])
    expect(store.selectedProviderId).toBe('p-ollama')
    expect(store.canUseAgent).toBe(true)
    expect(store.setMode('agent')).toBe(true)
    expect(store.mode).toBe('agent')

    const selectError = await store.selectProvider('p-cloud')
    expect(selectError).toBeNull()
    expect(ragMock.updateBackendSettings).toHaveBeenCalledWith({
      chat: { default_provider_id: 'p-cloud' },
    })
    expect(store.selectedProviderId).toBe('p-cloud')
    expect(store.canUseAgent).toBe(true)
    expect(store.setMode('agent')).toBe(true)
    expect(store.mode).toBe('agent')

    expect(await store.selectProvider('p-noagent')).toBeNull()
    expect(store.selectedProviderId).toBe('p-noagent')
    expect(store.canUseAgent).toBe(false)
    expect(store.agentDisabledReason).toContain('不支持工具调用')
    expect(store.setMode('agent')).toBe(false)
    expect(store.mode).toBe('qa')

    expect(await store.selectProvider('p-disabled')).toBe('所选对话模型不可用')
    expect(ragMock.updateBackendSettings).toHaveBeenCalledTimes(2)

    expect(await store.selectProvider('p-cloud')).toBeNull()
    expect(store.selectedProviderId).toBe('p-cloud')
    expect(store.mode).toBe('qa')

    expect(await store.selectProvider('p-ollama')).toBeNull()
    expect(store.selectedProviderId).toBe('p-ollama')
    expect(store.canUseAgent).toBe(true)
    expect(store.setMode('agent')).toBe(true)
    expect(store.mode).toBe('agent')
  })

  it('重命名校验并排序，删除前拦截运行中的会话', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([
      makeSummary('c1', { title: '旧标题', updated_at: '2026-01-03T00:00:00Z' }),
      makeSummary('c2', { title: '第二个会话', updated_at: '2026-01-02T00:00:00Z' }),
    ])
    apiMock.getConversation.mockImplementation(async (id: string) =>
      makeDetail(
        id,
        [
          makeMessage(`${id}-u1`, 'user', { conversation_id: id, content: '问题' }),
          makeMessage(`${id}-a1`, 'assistant', {
            conversation_id: id,
            content: '回答',
            status: 'complete',
          }),
        ],
        id === 'c1' ? '旧标题' : '第二个会话',
      ),
    )
    apiMock.renameConversation.mockResolvedValue({
      id: 'c1',
      title: '新标题',
      provider_id: 'p-ollama',
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-05T00:00:00Z',
    })

    const store = useAssistantStore()
    await store.initialize()
    expect(store.currentConversationId).toBe('c1')
    expect(store.currentDetail?.conversation.title).toBe('旧标题')

    expect(await store.renameConversation('c1', '   ')).toBe('标题不能为空')
    expect(await store.renameConversation('c1', '题'.repeat(61))).toBe('标题不能超过 60 字')
    expect(apiMock.renameConversation).not.toHaveBeenCalled()

    expect(await store.renameConversation(' c1 ', '  新标题  ')).toBeNull()
    expect(apiMock.renameConversation).toHaveBeenCalledWith('c1', '新标题')
    expect(store.currentDetail?.conversation.title).toBe('新标题')
    expect(store.conversations.map((item) => item.id)).toEqual(['c1', 'c2'])
    expect(store.conversations[0]?.title).toBe('新标题')

    listenerMock.started[0]!({
      run_id: 'r-active',
      conversation_id: 'c1',
      user_message_id: 'c1-u1',
      assistant_message_id: 'c1-a1',
      mode: 'qa',
      provider_id: 'p-ollama',
      provider_label: '本地 Ollama',
      model: 'qwen2.5:7b',
      retrieval_status: 'ok',
      sources: [],
    })
    expect(await store.deleteConversation('c1')).toBe(
      '当前会话正在生成回答，请先停止后再删除',
    )
    expect(apiMock.deleteConversation).not.toHaveBeenCalled()

    listenerMock.finished[0]!({
      run_id: 'r-active',
      conversation_id: 'c1',
      message_id: 'c1-a1',
      status: 'cancelled',
      error_code: null,
      error_message: null,
      action_ids: [],
      finished_at: '2026-01-06T00:00:00Z',
    })
    expect(await store.deleteConversation('c1')).toBeNull()
    expect(apiMock.deleteConversation).toHaveBeenCalledWith('c1')
    expect(store.conversations.map((item) => item.id)).toEqual(['c2'])
    expect(store.currentConversationId).toBe('c2')
    expect(store.currentDetail?.conversation.id).toBe('c2')
  })
})

describe('整理步骤进度与动作状态', () => {
  it('合并步骤事件并按检索/读取/提案统计摘要，run-finished 落地运行中步骤', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([makeSummary('c1', { title: '整理会话' })])
    apiMock.getConversation.mockImplementation(async () =>
      makeDetail(
        'c1',
        [
          makeMessage('u1', 'user', { content: '整理当前笔记' }),
          makeMessage('a1', 'assistant', {
            mode: 'agent',
            content: '',
            status: 'streaming',
            sources: null,
          }),
        ],
        '整理会话',
      ),
    )

    const store = useAssistantStore()
    await store.initialize()
    expect(listenerMock.step).toHaveLength(1)
    const started = listenerMock.started[0]!
    const step = listenerMock.step[0] as (event: ChatStepEvent) => void
    const finished = listenerMock.finished[0]!

    started({
      run_id: 'r1',
      conversation_id: 'c1',
      user_message_id: 'u1',
      assistant_message_id: 'a1',
      mode: 'agent',
      provider_id: 'p-ollama',
      provider_label: '本地 Ollama',
      model: 'qwen2.5:7b',
      retrieval_status: 'ok',
      sources: [],
    })
    expect(store.currentAgentSteps).toEqual([])
    expect(store.currentAgentStepSummary.hasSteps).toBe(false)

    step(
      makeStepEvent({
        step_index: 0,
        kind: 'tool_call',
        name: 'retrieve_notes',
        status: 'running',
        summary: '正在检索笔记',
      }),
    )
    expect(store.currentAgentSteps).toHaveLength(1)
    expect(store.currentAgentSteps[0]?.status).toBe('running')
    expect(store.currentAgentStepSummary.working).toBe(true)

    step(
      makeStepEvent({
        step_index: 0,
        kind: 'tool_call',
        name: 'retrieve_notes',
        status: 'done',
        summary: '检索到 2 篇相关笔记',
      }),
    )
    const stepEvents: ChatStepEvent[] = [
      makeStepEvent({
        step_index: 1,
        kind: 'tool_call',
        name: 'retrieve_notes',
        status: 'done',
        summary: '再次检索',
      }),
      makeStepEvent({
        step_index: 2,
        kind: 'tool_result',
        name: 'get_note',
        status: 'done',
        summary: '读取笔记 n1',
      }),
      makeStepEvent({
        step_index: 3,
        kind: 'tool_result',
        name: 'get_note_by_point',
        status: 'done',
        summary: '读取当前焦点笔记',
      }),
      makeStepEvent({
        step_index: 4,
        kind: 'proposal',
        name: 'propose_update_note',
        status: 'done',
        summary: '生成改写笔记提案',
        action_id: 'act-1',
      }),
      makeStepEvent({
        step_index: 5,
        kind: 'proposal',
        name: 'propose_attach_tag',
        status: 'done',
        summary: '同一动作重复回传',
        action_id: 'act-1',
      }),
      makeStepEvent({
        step_index: 6,
        kind: 'proposal',
        name: 'propose_create_relation',
        status: 'failed',
        summary: '提案校验失败',
      }),
      makeStepEvent({
        step_index: 7,
        kind: 'notice',
        name: 'agent_round',
        status: 'running',
        summary: '继续生成',
      }),
    ]
    for (const event of stepEvents) step(event)
    step(
      makeStepEvent({
        run_id: 'other-run',
        step_index: 99,
        kind: 'notice',
        name: 'stale',
        status: 'done',
        summary: '旧运行事件',
      }),
    )
    step(
      makeStepEvent({
        conversation_id: 'c2',
        message_id: 'a2',
        step_index: 0,
        kind: 'tool_call',
        name: 'retrieve_notes',
        status: 'done',
        summary: '其它会话步骤',
      }),
    )

    expect(store.currentAgentSteps).toHaveLength(8)
    expect(store.currentAgentSteps[0]?.summary).toBe('检索到 2 篇相关笔记')
    expect(store.currentAgentStepSummary).toEqual({
      hasSteps: true,
      working: true,
      retrievalCount: 2,
      readCount: 2,
      proposalCount: 1,
      label: '已检索 2 次 · 读取 2 篇 · 生成 1 项待确认操作',
    })

    finished({
      run_id: 'r1',
      conversation_id: 'c1',
      message_id: 'a1',
      status: 'complete',
      error_code: null,
      error_message: null,
      action_ids: [],
      finished_at: '2026-12-20T10:00:10Z',
    })
    expect(store.activeRun).toBeNull()
    expect(store.currentAgentSteps[store.currentAgentSteps.length - 1]?.status).toBe('done')
    expect(store.currentAgentStepSummary.working).toBe(false)
    await flushAsync()
  })

  it('run-finished.action_ids 缺少本地动作时静默补拉详情并同步消息与待确认数', async () => {
    setupDefaultProviders()
    const pendingAction = makeAction('act-1')
    apiMock.listConversations.mockResolvedValue([
      makeSummary('c1', { title: '整理会话', pending_action_count: 1 }),
    ])
    const firstDetail = makeDetail(
      'c1',
      [
        makeMessage('u1', 'user', { content: '整理当前笔记' }),
        makeMessage('a1', 'assistant', {
          mode: 'agent',
          content: '',
          status: 'streaming',
          sources: null,
        }),
      ],
      '整理会话',
    )
    const secondDetail = makeDetail(
      'c1',
      [
        makeMessage('u1', 'user', { content: '整理当前笔记' }),
        makeMessage('a1', 'assistant', {
          mode: 'agent',
          content: '已生成 1 项待确认操作',
          status: 'complete',
          sources: [],
          actions: [],
        }),
      ],
      '整理会话',
      [pendingAction],
    )
    let detailCalls = 0
    apiMock.getConversation.mockImplementation(async () => {
      detailCalls += 1
      return detailCalls === 1 ? clone(firstDetail) : clone(secondDetail)
    })

    const store = useAssistantStore()
    await store.initialize()
    expect(store.currentDetail?.actions).toEqual([])
    const started = listenerMock.started[0]!
    const finished = listenerMock.finished[0]!

    started({
      run_id: 'r1',
      conversation_id: 'c1',
      user_message_id: 'u1',
      assistant_message_id: 'a1',
      mode: 'agent',
      provider_id: 'p-ollama',
      provider_label: '本地 Ollama',
      model: 'qwen2.5:7b',
      retrieval_status: 'ok',
      sources: [],
    })
    finished({
      run_id: 'r1',
      conversation_id: 'c1',
      message_id: 'a1',
      status: 'complete',
      error_code: null,
      error_message: null,
      action_ids: ['act-1'],
      finished_at: '2026-12-20T10:00:10Z',
    })
    await flushAsync()

    expect(apiMock.getConversation).toHaveBeenCalledTimes(2)
    expect(store.currentDetail?.actions).toEqual([pendingAction])
    const assistant = store.currentDetail?.messages.find((item) => item.id === 'a1')
    expect(assistant?.status).toBe('complete')
    expect(assistant?.actions).toEqual([pendingAction])
    expect(store.currentAgentSteps).toEqual([])
    expect(store.conversations[0]?.pending_action_count).toBe(1)
  })

  it('应用、撤销与拒绝以服务端返回为准，同步消息、卡片与左侧待确认计数', async () => {
    setupDefaultProviders()
    const act1 = makeAction('act-1')
    const act2 = makeAction('act-2', {
      action_type: 'create_relation',
      title: '新建关联：线性表 → 相关知识 → 树',
      preview: {
        source: { id: 'kp-1', title: '线性表' },
        target: { id: 'kp-2', title: '树' },
        relation_type: 'related',
        relation_label: '相关知识',
        description: '',
      },
    })
    apiMock.listConversations.mockResolvedValue([
      makeSummary('c1', { title: '整理会话', pending_action_count: 2 }),
    ])
    apiMock.getConversation.mockResolvedValue(
      makeDetail(
        'c1',
        [
          makeMessage('u1', 'user', { content: '整理当前笔记' }),
          makeMessage('a1', 'assistant', {
            mode: 'agent',
            content: '生成 2 项待确认操作',
            status: 'complete',
            sources: [],
            actions: [clone(act1), clone(act2)],
          }),
        ],
        '整理会话',
        [clone(act1), clone(act2)],
      ),
    )

    const store = useAssistantStore()
    await store.initialize()
    expect(store.conversations[0]?.pending_action_count).toBe(2)

    const appliedAct = {
      ...clone(act1),
      status: 'applied' as const,
      result: { note_id: 'n1' },
      decided_at: '2026-12-20T10:01:00Z',
    }
    let resolveApply: ((value: ChatAction) => void) | undefined
    apiMock.applyChatAction.mockReturnValueOnce(
      new Promise<ChatAction>((resolve) => {
        resolveApply = resolve
      }),
    )
    const applying = store.applyAction('act-1')
    expect(store.actionBusyIds['act-1']).toBe(true)
    expect(await store.applyAction('act-1')).toBe(false)
    expect(apiMock.applyChatAction).toHaveBeenCalledTimes(1)
    resolveApply?.(appliedAct)
    await expect(applying).resolves.toBe(true)
    expect(apiMock.applyChatAction).toHaveBeenLastCalledWith('act-1')
    expect(store.actionBusyIds).toEqual({})
    expect(store.actionErrors).toEqual({})
    expect(store.currentDetail?.actions.find((item) => item.id === 'act-1')?.status).toBe('applied')
    expect(
      store.currentDetail?.messages.find((item) => item.id === 'a1')?.actions.find(
        (item) => item.id === 'act-1',
      )?.status,
    ).toBe('applied')
    expect(store.conversations[0]?.pending_action_count).toBe(1)

    const undoneAct = {
      ...appliedAct,
      status: 'undone' as const,
      updated_at: '2026-12-20T10:02:00Z',
    }
    apiMock.undoChatAction.mockResolvedValueOnce(undoneAct)
    await expect(store.undoAction('act-1')).resolves.toBe(true)
    expect(apiMock.undoChatAction).toHaveBeenLastCalledWith('act-1')
    expect(store.currentDetail?.actions.find((item) => item.id === 'act-1')?.status).toBe('undone')
    expect(
      store.currentDetail?.messages.find((item) => item.id === 'a1')?.actions.find(
        (item) => item.id === 'act-1',
      )?.status,
    ).toBe('undone')
    expect(store.conversations[0]?.pending_action_count).toBe(1)

    const rejectedAct = {
      ...clone(act2),
      status: 'rejected' as const,
      decided_at: '2026-12-20T10:03:00Z',
    }
    apiMock.rejectChatAction.mockResolvedValueOnce(rejectedAct)
    await expect(store.rejectAction('act-2')).resolves.toBe(true)
    expect(apiMock.rejectChatAction).toHaveBeenLastCalledWith('act-2')
    expect(store.currentDetail?.actions.find((item) => item.id === 'act-2')?.status).toBe('rejected')
    expect(store.conversations[0]?.pending_action_count).toBe(0)
  })

  it('动作冲突时保留原状态并写入内联错误，重试成功后清除错误', async () => {
    setupDefaultProviders()
    const act1 = makeAction('act-1')
    apiMock.listConversations.mockResolvedValue([
      makeSummary('c1', { title: '整理会话', pending_action_count: 1 }),
    ])
    apiMock.getConversation.mockResolvedValue(
      makeDetail(
        'c1',
        [
          makeMessage('a1', 'assistant', {
            mode: 'agent',
            content: '待确认',
            status: 'complete',
            sources: [],
            actions: [clone(act1)],
          }),
        ],
        '整理会话',
        [clone(act1)],
      ),
    )

    const store = useAssistantStore()
    await store.initialize()

    apiMock.applyChatAction.mockRejectedValueOnce(
      'ACTION_CONFLICT: 笔记已被修改，请重新整理',
    )
    await expect(store.applyAction('act-1')).resolves.toBe(false)
    expect(store.actionBusyIds).toEqual({})
    expect(store.actionErrors['act-1']).toEqual({
      code: 'ACTION_CONFLICT',
      message: '笔记已被修改，请重新整理',
    })
    expect(store.currentDetail?.actions[0]?.status).toBe('pending')
    expect(
      store.currentDetail?.messages[0]?.actions[0]?.status,
    ).toBe('pending')
    expect(store.conversations[0]?.pending_action_count).toBe(1)

    apiMock.applyChatAction.mockResolvedValueOnce({
      ...clone(act1),
      status: 'applied',
      decided_at: '2026-12-20T10:01:00Z',
    })
    await expect(store.applyAction('act-1')).resolves.toBe(true)
    expect(store.actionErrors).toEqual({})
    expect(store.currentDetail?.actions[0]?.status).toBe('applied')
    expect(store.conversations[0]?.pending_action_count).toBe(0)
  })

  it('刷新后从 get_chat_conversation 恢复 detail.actions 并同步到消息', async () => {
    setupDefaultProviders()
    const pendingAction = makeAction('act-1')
    apiMock.listConversations.mockResolvedValue([
      makeSummary('c1', { title: '整理会话', pending_action_count: 1 }),
    ])
    apiMock.getConversation.mockResolvedValue(
      makeDetail(
        'c1',
        [
          makeMessage('u1', 'user', { content: '整理当前笔记' }),
          makeMessage('a1', 'assistant', {
            mode: 'agent',
            content: '已生成待确认操作',
            status: 'complete',
            sources: [],
            actions: [],
          }),
        ],
        '整理会话',
        [clone(pendingAction)],
      ),
    )

    const store = useAssistantStore()
    await store.initialize()
    expect(store.currentDetail?.actions).toEqual([pendingAction])
    expect(store.currentDetail?.messages[1]?.actions).toEqual([pendingAction])
    expect(store.conversations[0]?.pending_action_count).toBe(1)

    apiMock.applyChatAction.mockResolvedValueOnce({
      ...clone(pendingAction),
      status: 'applied',
      result: { note_id: 'n1' },
    })
    await expect(store.applyAction('act-1')).resolves.toBe(true)
    expect(store.currentDetail?.messages[1]?.actions[0]?.status).toBe('applied')
    expect(store.conversations[0]?.pending_action_count).toBe(0)
  })

  it('query 入口初始化整理模式与焦点上下文', async () => {
    setupDefaultProviders()
    apiMock.listConversations.mockResolvedValue([])

    const store = useAssistantStore()
    await store.initialize()
    expect(store.mode).toBe('qa')

    expect(store.applyRouteQuery('agent', ' kp-1 ')).toBe(true)
    expect(store.mode).toBe('agent')
    expect(store.contextKnowledgePointId).toBe('kp-1')

    expect(store.applyRouteQuery(null, '   ')).toBe(true)
    expect(store.mode).toBe('agent')
    expect(store.contextKnowledgePointId).toBeNull()
  })
})
