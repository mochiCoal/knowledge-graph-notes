import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useAiCardsStore } from '@/stores/aiCards'
import { useMasteryStore } from '@/stores/mastery'
import type {
  AiCardGenerationFinishedEvent,
  AiCardProposalView,
  ApplyAiCardProposalResult,
} from '@/types/aiCards'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'
import type { Note } from '@/types'
import { AI_CARD_CONFLICT_MESSAGE, AI_CARD_UNDO_CONFLICT_MESSAGE } from '@/utils/aiCards'

const apiMock = vi.hoisted(() => ({
  startGeneration: vi.fn(),
  cancelGeneration: vi.fn(),
  getProposal: vi.fn(),
  applyProposal: vi.fn(),
  rejectProposal: vi.fn(),
  undoProposal: vi.fn(),
}))

const ragMock = vi.hoisted(() => ({
  listInferenceProviders: vi.fn(),
  getBackendSettings: vi.fn(),
}))

const listenerMock = vi.hoisted(() => ({
  handlers: [] as Array<(event: AiCardGenerationFinishedEvent) => void>,
}))

const notesStoreMock = vi.hoisted(() => ({
  note: null as Note | null,
  applyRestoredNote: vi.fn(),
  flushSave: vi.fn(),
}))

vi.mock('@/services/aiCards', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/aiCards')>()
  return {
    ...actual,
    aiCardsApi: apiMock,
    listenAiCardGenerationFinished: (handler: (event: AiCardGenerationFinishedEvent) => void) => {
      listenerMock.handlers.push(handler)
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

vi.mock('@/stores/notes', () => ({ useNotesStore: () => notesStoreMock }))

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

function makeSettings(overrides: {
  defaultProviderId?: string | null
  cloudEnabled?: boolean
  consentAt?: string | null
} = {}): BackendSettingsView {
  return {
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
  } as unknown as BackendSettingsView
}

function makeNote(content = '更新后的笔记'): Note {
  return {
    id: 'note-1',
    knowledge_point_id: 'kp-1',
    title: '笔记标题',
    content,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-22T00:00:00Z',
  }
}

function makeProposal(overrides: Partial<AiCardProposalView> = {}): AiCardProposalView {
  return {
    id: 'proposal-1',
    note_id: 'note-1',
    selection_start: 0,
    selection_end: 4,
    selected_text: '链表特点',
    card_kind: 'basic',
    requested_count: 3,
    base_content_hash: 'hash-1',
    status: 'pending',
    candidates: [],
    diagnostics: [],
    error_message: null,
    created_at: '2026-12-22T00:00:00Z',
    decided_at: null,
    ...overrides,
  }
}

function makeFinishedEvent(
  overrides: Partial<AiCardGenerationFinishedEvent> = {},
): AiCardGenerationFinishedEvent {
  return {
    job_id: 'job-1',
    note_id: 'note-1',
    status: 'ready',
    proposal_id: 'proposal-1',
    error_code: null,
    error_message: null,
    created_at: '2026-12-22T00:00:00Z',
    ...overrides,
  }
}

function makeApplyResult(overrides: Partial<ApplyAiCardProposalResult> = {}): ApplyAiCardProposalResult {
  return {
    note: makeNote(),
    proposal_id: 'proposal-1',
    inserted_count: 3,
    actual_new_count: 2,
    restored_count: 1,
    undo_available: true,
    sync: {
      notes_scanned: 1,
      cards_created: 2,
      cards_updated: 1,
      cards_orphaned: 0,
      cards_restored: 1,
      orphans_purged: 0,
    },
    ...overrides,
  }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

async function flush(): Promise<void> {
  for (let round = 0; round < 5; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function emitFinished(event: AiCardGenerationFinishedEvent): void {
  expect(listenerMock.handlers.length).toBeGreaterThan(0)
  listenerMock.handlers[0]!(event)
}

async function readyStore() {
  ragMock.listInferenceProviders.mockResolvedValue([makeProvider()])
  ragMock.getBackendSettings.mockResolvedValue(makeSettings())
  const store = useAiCardsStore()
  await store.loadChatConfig()
  return store
}

async function startReadyProposal(store: ReturnType<typeof useAiCardsStore>) {
  apiMock.startGeneration.mockResolvedValueOnce({ job_id: 'job-1', note_id: 'note-1' })
  const started = await store.startGeneration({
    noteId: 'note-1',
    selectionStart: 0,
    selectionEnd: 4,
    selectedText: '链表特点',
    baseContentHash: 'hash-1',
    cardKind: 'basic',
    requestedCount: 3,
    providerId: 'p-ollama',
  })
  expect(started).toBe(true)
  apiMock.getProposal.mockResolvedValueOnce(makeProposal())
  emitFinished(makeFinishedEvent())
  await flush()
  expect(store.phase).toBe('ready')
}

describe('useAiCardsStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    listenerMock.handlers.length = 0
    for (const fn of Object.values(apiMock)) fn.mockReset()
    ragMock.listInferenceProviders.mockReset()
    ragMock.getBackendSettings.mockReset()
    notesStoreMock.applyRestoredNote.mockReset()
    notesStoreMock.flushSave.mockReset()
    notesStoreMock.note = makeNote()
    apiMock.cancelGeneration.mockResolvedValue(undefined)
    apiMock.rejectProposal.mockResolvedValue(undefined)
  })

  it('加载配置并按默认提供方校正；无可用提供方与云端闸门阻止开始', async () => {
    const store = await readyStore()
    expect(store.selectedProviderId).toBe('p-ollama')
    expect(store.providerBlock).toBeNull()
    expect(store.canStart).toBe(true)

    ragMock.listInferenceProviders.mockResolvedValueOnce([
      makeProvider({ id: 'p-cloud', kind: 'openai_compatible', has_api_key: false }),
    ])
    ragMock.getBackendSettings.mockResolvedValueOnce(makeSettings({ defaultProviderId: 'p-cloud' }))
    await store.loadChatConfig()
    expect(store.selectedProviderId).toBe('p-cloud')
    expect(store.providerBlock?.code).toBe('CREDENTIAL_NOT_FOUND')
    expect(store.canStart).toBe(false)

    const started = await store.startGeneration({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 1,
      selectedText: 'a',
      cardKind: 'basic',
      requestedCount: 1,
    })
    expect(started).toBe(false)
    expect(apiMock.startGeneration).not.toHaveBeenCalled()

    ragMock.listInferenceProviders.mockResolvedValueOnce([])
    ragMock.getBackendSettings.mockResolvedValueOnce(makeSettings({ defaultProviderId: null }))
    await store.loadChatConfig()
    expect(store.providerBlock?.code).toBe('CHAT_PROVIDER_REQUIRED')
    expect(store.canStart).toBe(false)

    ragMock.listInferenceProviders.mockRejectedValueOnce(new Error('network down'))
    await store.loadChatConfig()
    expect(store.configError).toContain('network down')
  })

  it('处理事件先于 start 返回的竞态并忽略重复事件', async () => {
    const store = await readyStore()
    const startDeferred = deferred<{ job_id: string; note_id: string }>()
    apiMock.startGeneration.mockReturnValueOnce(startDeferred.promise)
    apiMock.getProposal.mockResolvedValueOnce(makeProposal())

    const startPromise = store.startGeneration({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 4,
      selectedText: '链表特点',
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-ollama',
    })
    await flush()
    expect(store.phase).toBe('generating')
    emitFinished(makeFinishedEvent())
    emitFinished(makeFinishedEvent())
    startDeferred.resolve({ job_id: 'job-1', note_id: 'note-1' })
    expect(await startPromise).toBe(true)
    await flush()

    expect(store.phase).toBe('ready')
    expect(store.proposal?.id).toBe('proposal-1')
    expect(apiMock.getProposal).toHaveBeenCalledTimes(1)

    emitFinished(makeFinishedEvent())
    await flush()
    expect(apiMock.getProposal).toHaveBeenCalledTimes(1)
  })

  it('启动错误映射为提供方不可用，失败事件保留超时信息', async () => {
    const store = await readyStore()
    apiMock.startGeneration.mockRejectedValueOnce(
      new Error('CHAT_PROVIDER_REQUIRED: 未配置模型'),
    )
    const ok = await store.startGeneration({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 4,
      selectedText: '链表特点',
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-ollama',
    })
    expect(ok).toBe(false)
    expect(store.phase).toBe('failed')
    expect(store.error).toEqual({
      code: 'AI_CARD_PROVIDER_UNAVAILABLE',
      message: '未配置模型',
    })

    apiMock.startGeneration.mockResolvedValueOnce({ job_id: 'job-1', note_id: 'note-1' })
    await store.startGeneration({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 4,
      selectedText: '链表特点',
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-ollama',
    })
    emitFinished(
      makeFinishedEvent({
        status: 'failed',
        proposal_id: null,
        error_code: 'AI_CARD_TIMEOUT',
        error_message: 'AI_CARD_TIMEOUT: 模型服务响应超时',
      }),
    )
    await flush()
    expect(store.phase).toBe('failed')
    expect(store.error).toEqual({ code: 'AI_CARD_TIMEOUT', message: '模型服务响应超时' })
    expect(apiMock.getProposal).not.toHaveBeenCalled()
  })

  it('取消生成只发一次取消请求并等待取消事件', async () => {
    const store = await readyStore()
    apiMock.startGeneration.mockResolvedValueOnce({ job_id: 'job-1', note_id: 'note-1' })
    await store.startGeneration({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 4,
      selectedText: '链表特点',
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-ollama',
    })
    await store.cancelGeneration()
    await store.cancelGeneration()
    expect(apiMock.cancelGeneration).toHaveBeenCalledTimes(1)
    expect(apiMock.cancelGeneration).toHaveBeenCalledWith('job-1')
    expect(store.cancelling).toBe(true)
    expect(store.phase).toBe('generating')

    emitFinished(
      makeFinishedEvent({ status: 'cancelled', proposal_id: null }),
    )
    await flush()
    expect(store.phase).toBe('cancelled')
    expect(store.cancelling).toBe(false)
  })

  it('关闭会话取消任务并回收迟到的 ready 提案', async () => {
    const store = await readyStore()
    apiMock.startGeneration.mockResolvedValueOnce({ job_id: 'job-1', note_id: 'note-1' })
    await store.startGeneration({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 4,
      selectedText: '链表特点',
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-ollama',
    })
    await store.closeSession()
    expect(store.phase).toBe('idle')
    expect(store.activeJobId).toBeNull()
    expect(apiMock.cancelGeneration).toHaveBeenCalledWith('job-1')

    emitFinished(makeFinishedEvent())
    await flush()
    expect(apiMock.rejectProposal).toHaveBeenCalledWith('proposal-1')
    expect(store.phase).toBe('idle')
    expect(store.proposal).toBeNull()
  })

  it('应用提案成功后更新笔记、写入撤销横幅并防止重复点击', async () => {
    const store = await readyStore()
    await startReadyProposal(store)

    const applyDeferred = deferred<ApplyAiCardProposalResult>()
    apiMock.applyProposal.mockReturnValueOnce(applyDeferred.promise)
    const selections = [
      {
        candidateIndex: 0,
        kind: 'basic' as const,
        front: '链表特点？',
        back: '插入删除 O(1)',
        evidence: '插入删除 O(1)',
      },
    ]
    const first = store.applyProposal('proposal-1', selections)
    const second = await store.applyProposal('proposal-1', selections)
    expect(second).toBeNull()
    expect(apiMock.applyProposal).toHaveBeenCalledTimes(1)

    const result = makeApplyResult()
    applyDeferred.resolve(result)
    expect(await first).toEqual(result)
    expect(notesStoreMock.applyRestoredNote).toHaveBeenCalledWith(result.note)
    expect(store.phase).toBe('applied')
    expect(store.proposal?.status).toBe('applied')
    expect(store.undoBanner).toMatchObject({
      proposalId: 'proposal-1',
      noteId: 'note-1',
      insertedCount: 3,
      actualNewCount: 2,
      restoredCount: 1,
      undoAvailable: true,
      status: 'applied',
    })
    expect(useMasteryStore().revision).toBe(1)
  })

  it('应用冲突后进入 conflict 状态并展示固定提示', async () => {
    const store = await readyStore()
    await startReadyProposal(store)
    apiMock.applyProposal.mockRejectedValueOnce(
      new Error('AI_CARD_PROPOSAL_CONFLICT: 原文已发生变化'),
    )
    const result = await store.applyProposal('proposal-1', [
      { candidateIndex: 0, kind: 'basic', front: 'a', back: 'b', evidence: 'c' },
    ])
    expect(result).toBeNull()
    expect(store.phase).toBe('conflict')
    expect(store.error).toEqual({
      code: 'AI_CARD_PROPOSAL_CONFLICT',
      message: AI_CARD_CONFLICT_MESSAGE,
    })
  })

  it('撤销前保存草稿，成功后更新笔记并标记已撤销', async () => {
    const store = await readyStore()
    await startReadyProposal(store)
    apiMock.applyProposal.mockResolvedValueOnce(makeApplyResult())
    await store.applyProposal('proposal-1', [
      { candidateIndex: 0, kind: 'basic', front: 'a', back: 'b', evidence: 'c' },
    ])
    expect(store.undoBanner?.status).toBe('applied')

    notesStoreMock.flushSave.mockResolvedValueOnce(true)
    const undoneNote = makeNote('原文')
    apiMock.undoProposal.mockResolvedValueOnce({
      note: undoneNote,
      sync: {
        notes_scanned: 1,
        cards_created: 0,
        cards_updated: 0,
        cards_orphaned: 2,
        cards_restored: 0,
        orphans_purged: 0,
      },
    })
    expect(await store.undoLastApply()).toBe(true)
    expect(notesStoreMock.flushSave).toHaveBeenCalledTimes(1)
    expect(notesStoreMock.applyRestoredNote).toHaveBeenLastCalledWith(undoneNote)
    expect(store.undoBanner?.status).toBe('undone')
    expect(useMasteryStore().revision).toBe(2)
  })

  it('后端撤销冲突时展示固定提示且不更新笔记', async () => {
    const store = await readyStore()
    await startReadyProposal(store)
    apiMock.applyProposal.mockResolvedValueOnce(makeApplyResult())
    await store.applyProposal('proposal-1', [
      { candidateIndex: 0, kind: 'basic', front: 'a', back: 'b', evidence: 'c' },
    ])
    notesStoreMock.applyRestoredNote.mockClear()
    notesStoreMock.flushSave.mockResolvedValueOnce(true)
    apiMock.undoProposal.mockRejectedValueOnce(new Error('AI_CARD_UNDO_CONFLICT: 内容变化'))
    expect(await store.undoLastApply()).toBe(false)
    expect(notesStoreMock.applyRestoredNote).not.toHaveBeenCalled()
    expect(store.undoBanner?.status).toBe('error')
    expect(store.undoBanner?.error).toBe(AI_CARD_UNDO_CONFLICT_MESSAGE)
    expect(useMasteryStore().revision).toBe(1)
  })

  it('撤销前保存失败时不调用后端撤销', async () => {
    const store = await readyStore()
    await startReadyProposal(store)
    apiMock.applyProposal.mockResolvedValueOnce(makeApplyResult())
    await store.applyProposal('proposal-1', [
      { candidateIndex: 0, kind: 'basic', front: 'a', back: 'b', evidence: 'c' },
    ])
    notesStoreMock.flushSave.mockResolvedValueOnce(false)
    expect(await store.undoLastApply()).toBe(false)
    expect(apiMock.undoProposal).not.toHaveBeenCalled()
    expect(store.undoBanner?.status).toBe('error')
    expect(store.undoBanner?.error).toBe('当前笔记保存失败，请先重试保存后再撤销')
  })
})
