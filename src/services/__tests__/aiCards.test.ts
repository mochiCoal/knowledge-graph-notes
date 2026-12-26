import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  AI_CARD_GENERATION_FINISHED_EVENT,
  aiCardsApi,
  listenAiCardGenerationFinished,
  parseAiCardsError,
} from '../aiCards'
import type { AiCardGenerationFinishedEvent } from '@/types/aiCards'

const invokeMock = vi.hoisted(() => vi.fn())
const listenMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: listenMock,
}))

beforeEach(() => {
  invokeMock.mockReset()
  invokeMock.mockResolvedValue({})
  listenMock.mockReset()
  listenMock.mockResolvedValue(vi.fn())
})

describe('parseAiCardsError', () => {
  it('拆分统一错误码并只保留中文提示', () => {
    expect(
      parseAiCardsError(new Error('AI_CARD_PROVIDER_UNAVAILABLE: 当前没有可用的对话模型')),
    ).toEqual({
      code: 'AI_CARD_PROVIDER_UNAVAILABLE',
      message: '当前没有可用的对话模型',
    })
    expect(parseAiCardsError('AI_CARD_TIMEOUT: 模型服务响应超时')).toEqual({
      code: 'AI_CARD_TIMEOUT',
      message: '模型服务响应超时',
    })
    expect(parseAiCardsError('AI_CARD_PROPOSAL_CONFLICT:')).toEqual({
      code: 'AI_CARD_PROPOSAL_CONFLICT',
      message: 'AI 制卡操作失败，请稍后重试',
    })
  })

  it('保留无错误码文本并对空错误兜底', () => {
    expect(parseAiCardsError('保存失败：database is locked')).toEqual({
      code: null,
      message: '保存失败：database is locked',
    })
    expect(parseAiCardsError('')).toEqual({
      code: null,
      message: 'AI 制卡操作失败，请稍后重试',
    })
    expect(parseAiCardsError('   ')).toEqual({
      code: null,
      message: 'AI 制卡操作失败，请稍后重试',
    })
  })
})

describe('aiCardsApi 参数映射', () => {
  it('startGeneration 使用 camelCase 参数并保留 null 占位', async () => {
    await aiCardsApi.startGeneration({
      noteId: 'note-1',
      selectionStart: 2,
      selectionEnd: 8,
      selectedText: '链表特点',
      baseContentHash: 'hash-1',
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-1',
    })
    expect(invokeMock).toHaveBeenLastCalledWith('start_ai_card_generation', {
      noteId: 'note-1',
      selectionStart: 2,
      selectionEnd: 8,
      selectedText: '链表特点',
      baseContentHash: 'hash-1',
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-1',
    })

    await aiCardsApi.startGeneration({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 1,
      selectedText: 'a',
      cardKind: 'cloze',
      requestedCount: 1,
    })
    expect(invokeMock).toHaveBeenLastCalledWith('start_ai_card_generation', {
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 1,
      selectedText: 'a',
      baseContentHash: null,
      cardKind: 'cloze',
      requestedCount: 1,
      providerId: null,
    })
  })

  it('取消、读取、拒绝与撤销命令映射参数', async () => {
    await aiCardsApi.cancelGeneration('job-1')
    expect(invokeMock).toHaveBeenLastCalledWith('cancel_ai_card_generation', { jobId: 'job-1' })

    await aiCardsApi.getProposal('proposal-1')
    expect(invokeMock).toHaveBeenLastCalledWith('get_ai_card_proposal', {
      proposalId: 'proposal-1',
    })

    await aiCardsApi.rejectProposal('proposal-1')
    expect(invokeMock).toHaveBeenLastCalledWith('reject_ai_card_proposal', {
      proposalId: 'proposal-1',
    })

    await aiCardsApi.undoProposal('proposal-1')
    expect(invokeMock).toHaveBeenLastCalledWith('undo_ai_card_proposal', {
      proposalId: 'proposal-1',
    })
  })

  it('applyProposal 映射选区字段并按需省略未提供的字段', async () => {
    await aiCardsApi.applyProposal('proposal-1', [
      {
        candidateIndex: 0,
        kind: 'basic',
        front: '问题',
        back: '答案',
        evidence: '依据',
      },
      {
        candidateIndex: 2,
        kind: 'cloze',
        text: '{{c1::答案}}',
        evidence: '依据二',
      },
    ])
    expect(invokeMock).toHaveBeenLastCalledWith('apply_ai_card_proposal', {
      proposalId: 'proposal-1',
      selections: [
        {
          candidateIndex: 0,
          kind: 'basic',
          front: '问题',
          back: '答案',
          evidence: '依据',
        },
        {
          candidateIndex: 2,
          kind: 'cloze',
          text: '{{c1::答案}}',
          evidence: '依据二',
        },
      ],
    })
  })
})

describe('listenAiCardGenerationFinished', () => {
  it('监听固定事件名并解包 payload', async () => {
    const unlisten = vi.fn()
    let capturedHandler: ((event: { payload: AiCardGenerationFinishedEvent }) => void) | null = null
    listenMock.mockImplementationOnce(async (_eventName: string, handler: typeof capturedHandler) => {
      capturedHandler = handler
      return unlisten
    })
    const received = vi.fn()
    const result = await listenAiCardGenerationFinished(received)
    expect(result).toBe(unlisten)
    expect(listenMock).toHaveBeenCalledWith(
      AI_CARD_GENERATION_FINISHED_EVENT,
      expect.any(Function),
    )
    expect(AI_CARD_GENERATION_FINISHED_EVENT).toBe('ai-cards://generation-finished')

    const payload: AiCardGenerationFinishedEvent = {
      job_id: 'job-1',
      note_id: 'note-1',
      status: 'ready',
      proposal_id: 'proposal-1',
      error_code: null,
      error_message: null,
      created_at: '2026-12-22T00:00:00Z',
    }
    const invokeHandler = capturedHandler as
      | ((event: { payload: AiCardGenerationFinishedEvent }) => void)
      | null
    expect(invokeHandler).not.toBeNull()
    invokeHandler?.({ payload })
    expect(received).toHaveBeenCalledWith(payload)
  })
})
