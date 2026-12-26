import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  CHAT_DELTA_EVENT,
  CHAT_RUN_FINISHED_EVENT,
  CHAT_RUN_STARTED_EVENT,
  CHAT_STEP_EVENT,
  assistantApi,
  listenChatDelta,
  listenChatRunFinished,
  listenChatRunStarted,
  listenChatStep,
  parseAssistantError,
} from '../assistant'
import type {
  ChatDeltaEvent,
  ChatRunFinishedEvent,
  ChatRunStartedEvent,
  ChatStepEvent,
} from '@/types/assistant'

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

describe('parseAssistantError', () => {
  it('拆分 CHAT_* 与校验错误码，仅保留中文提示', () => {
    expect(parseAssistantError('CHAT_RUN_ACTIVE: 当前会话已有运行中的回答')).toEqual({
      code: 'CHAT_RUN_ACTIVE',
      message: '当前会话已有运行中的回答',
    })
    expect(parseAssistantError(new Error('VALIDATION_FAILED: 参数不合法：标题不能为空'))).toEqual({
      code: 'VALIDATION_FAILED',
      message: '参数不合法：标题不能为空',
    })
    for (const code of [
      'CHAT_PROVIDER_REQUIRED',
      'CHAT_PROVIDER_UNAVAILABLE',
      'CHAT_RUN_NOT_FOUND',
      'CHAT_TIMEOUT',
      'CHAT_AUTH_FAILED',
      'CHAT_RATE_LIMITED',
      'CHAT_UNAVAILABLE',
      'CHAT_RESPONSE_INVALID',
      'CONSENT_REQUIRED',
      'CLOUD_NOT_ENABLED',
      'CREDENTIAL_NOT_FOUND',
      'TOOL_CALLING_UNSUPPORTED',
      'AGENT_STEP_LIMIT',
      'CHAT_MENTION_INVALID',
      'CHAT_MENTION_REQUIRED',
      'ACTION_NOT_FOUND',
      'ACTION_ALREADY_DECIDED',
      'ACTION_CONFLICT',
    ]) {
      expect(parseAssistantError(`${code}: 后端提示`)).toEqual({
        code,
        message: '后端提示',
      })
    }
  })

  it('无错误码原样保留，空错误与缺失提示兜底', () => {
    expect(parseAssistantError('读取会话列表失败：database is locked')).toEqual({
      code: null,
      message: '读取会话列表失败：database is locked',
    })
    expect(parseAssistantError('')).toEqual({
      code: null,
      message: '操作失败，请稍后重试',
    })
    expect(parseAssistantError('   ')).toEqual({
      code: null,
      message: '操作失败，请稍后重试',
    })
    expect(parseAssistantError('CHAT_RUN_NOT_FOUND:')).toEqual({
      code: 'CHAT_RUN_NOT_FOUND',
      message: '操作失败，请稍后重试',
    })
  })

  it('保留多行提示与非字符串错误', () => {
    expect(parseAssistantError('CHAT_UNAVAILABLE: 第一行\n第二行')).toEqual({
      code: 'CHAT_UNAVAILABLE',
      message: '第一行\n第二行',
    })
    expect(parseAssistantError({ code: 500 })).toEqual({
      code: null,
      message: '{"code":500}',
    })
  })
})

describe('assistantApi 参数映射', () => {
  it('会话列表、详情、重命名、删除与取消命令映射参数', async () => {
    await assistantApi.listConversations()
    expect(invokeMock).toHaveBeenLastCalledWith('list_chat_conversations', undefined)

    await assistantApi.getConversation('conv-1')
    expect(invokeMock).toHaveBeenLastCalledWith('get_chat_conversation', {
      conversationId: 'conv-1',
    })

    await assistantApi.renameConversation('conv-1', '新标题')
    expect(invokeMock).toHaveBeenLastCalledWith('rename_chat_conversation', {
      conversationId: 'conv-1',
      title: '新标题',
    })

    await assistantApi.deleteConversation('conv-1')
    expect(invokeMock).toHaveBeenLastCalledWith('delete_chat_conversation', {
      conversationId: 'conv-1',
    })

    await assistantApi.cancelRun('run-1')
    expect(invokeMock).toHaveBeenLastCalledWith('cancel_chat_run', { runId: 'run-1' })
  })

  it('动作应用、拒绝与撤销命令映射 actionId', async () => {
    await assistantApi.applyChatAction('act-1')
    expect(invokeMock).toHaveBeenLastCalledWith('apply_chat_action', { actionId: 'act-1' })

    await assistantApi.rejectChatAction('act-2')
    expect(invokeMock).toHaveBeenLastCalledWith('reject_chat_action', { actionId: 'act-2' })

    await assistantApi.undoChatAction('act-3')
    expect(invokeMock).toHaveBeenLastCalledWith('undo_chat_action', { actionId: 'act-3' })
  })

  it('startRun 默认选项按 camelCase 映射', async () => {
    await assistantApi.startRun({ content: '什么是链表？' })
    const defaultCall = invokeMock.mock.calls[invokeMock.mock.calls.length - 1]?.[1] as {
      options: Record<string, unknown>
    }
    expect(defaultCall.options).not.toHaveProperty('mentions')
    expect(invokeMock).toHaveBeenLastCalledWith('start_chat_run', {
      conversationId: null,
      content: '什么是链表？',
      options: {
        mode: 'qa',
        providerId: null,
        useRetrieval: true,
        topK: null,
        context: null,
      },
    })
  })

  it('startRun 透传 mentions（camelCase），空数组时省略字段', async () => {
    const mentions = [
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
      { noteId: 'note-b', title: '🚀 链表 笔记', startOffset: 6, endOffset: 14 },
    ]
    await assistantApi.startRun({
      content: '@链表笔记 @🚀 链表 笔记 整理当前笔记',
      options: { mode: 'agent', mentions },
    })
    expect(invokeMock).toHaveBeenLastCalledWith('start_chat_run', {
      conversationId: null,
      content: '@链表笔记 @🚀 链表 笔记 整理当前笔记',
      options: {
        mode: 'agent',
        providerId: null,
        useRetrieval: true,
        topK: null,
        context: null,
        mentions,
      },
    })

    await assistantApi.startRun({
      content: '普通问题',
      options: { mentions: [] },
    })
    const emptyCall = invokeMock.mock.calls[invokeMock.mock.calls.length - 1]?.[1] as {
      options: Record<string, unknown>
    }
    expect(emptyCall.options).not.toHaveProperty('mentions')
  })

  it('解析中文提及错误码', () => {
    expect(
      parseAssistantError(
        'CHAT_MENTION_INVALID: 所选笔记已失效或提及格式不正确，请移除后重新选择',
      ),
    ).toEqual({
      code: 'CHAT_MENTION_INVALID',
      message: '所选笔记已失效或提及格式不正确，请移除后重新选择',
    })
    expect(
      parseAssistantError('CHAT_MENTION_REQUIRED: 请先输入 @ 选择要整理的笔记'),
    ).toEqual({
      code: 'CHAT_MENTION_REQUIRED',
      message: '请先输入 @ 选择要整理的笔记',
    })
  })

  it('startRun 透传显式会话、提供方、检索与焦点上下文', async () => {
    await assistantApi.startRun({
      conversationId: 'conv-1',
      content: '整理当前笔记',
      options: {
        mode: 'agent',
        providerId: 'provider-1',
        useRetrieval: false,
        topK: 4,
        context: { knowledgePointId: 'kp-1' },
      },
    })
    expect(invokeMock).toHaveBeenLastCalledWith('start_chat_run', {
      conversationId: 'conv-1',
      content: '整理当前笔记',
      options: {
        mode: 'agent',
        providerId: 'provider-1',
        useRetrieval: false,
        topK: 4,
        context: { knowledgePointId: 'kp-1' },
      },
    })

    await assistantApi.startRun({
      content: '补充标签',
      options: { context: {} },
    })
    expect(invokeMock).toHaveBeenLastCalledWith('start_chat_run', {
      conversationId: null,
      content: '补充标签',
      options: {
        mode: 'qa',
        providerId: null,
        useRetrieval: true,
        topK: null,
        context: { knowledgePointId: null },
      },
    })
  })
})

describe('chat 事件订阅辅助', () => {
  it('订阅事件名与负载解包正确，并返回可清理的 unlisten', async () => {
    const started: ChatRunStartedEvent = {
      run_id: 'run-1',
      conversation_id: 'conv-1',
      user_message_id: 'user-1',
      assistant_message_id: 'assistant-1',
      mode: 'qa',
      provider_id: 'p-ollama',
      provider_label: '本地 Ollama',
      model: 'qwen2.5:7b',
      retrieval_status: 'ok',
      sources: [],
    }
    const delta: ChatDeltaEvent = {
      run_id: 'run-1',
      conversation_id: 'conv-1',
      message_id: 'assistant-1',
      delta: '增量',
    }
    const step: ChatStepEvent = {
      run_id: 'run-1',
      conversation_id: 'conv-1',
      message_id: 'assistant-1',
      step_index: 1,
      kind: 'proposal',
      name: 'propose_update_note',
      status: 'done',
      summary: '生成待确认操作',
      action_id: 'action-1',
    }
    const finished: ChatRunFinishedEvent = {
      run_id: 'run-1',
      conversation_id: 'conv-1',
      message_id: 'assistant-1',
      status: 'complete',
      error_code: null,
      error_message: null,
      action_ids: ['action-1'],
      finished_at: '2026-12-20T10:00:05Z',
    }

    const cases = [
      {
        eventName: CHAT_RUN_STARTED_EVENT,
        subscribe: listenChatRunStarted,
        payload: started,
      },
      { eventName: CHAT_DELTA_EVENT, subscribe: listenChatDelta, payload: delta },
      { eventName: CHAT_STEP_EVENT, subscribe: listenChatStep, payload: step },
      {
        eventName: CHAT_RUN_FINISHED_EVENT,
        subscribe: listenChatRunFinished,
        payload: finished,
      },
    ]

    expect(cases.map((item) => item.eventName)).toEqual([
      'chat://run-started',
      'chat://delta',
      'chat://step',
      'chat://run-finished',
    ])

    for (const item of cases) {
      const unlisten = vi.fn()
      listenMock.mockResolvedValueOnce(unlisten)
      const handler = vi.fn()
      const returned = await item.subscribe(handler)

      expect(listenMock).toHaveBeenLastCalledWith(item.eventName, expect.any(Function))
      const calls = listenMock.mock.calls
      const callback = calls[calls.length - 1]?.[1] as (event: {
        payload: typeof item.payload
      }) => void
      callback({ payload: item.payload })
      expect(handler).toHaveBeenCalledTimes(1)
      expect(handler).toHaveBeenCalledWith(item.payload)

      expect(returned).toBe(unlisten)
      returned()
      expect(unlisten).toHaveBeenCalledTimes(1)
    }
  })
})
