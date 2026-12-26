import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { invokeCommand } from './tauri'
import type {
  ChatAction,
  ChatConversation,
  ChatConversationDetail,
  ChatConversationSummary,
  ChatDeltaEvent,
  ChatRunFinishedEvent,
  ChatRunOptions,
  ChatRunStartResult,
  ChatRunStartedEvent,
  ChatStepEvent,
  StartChatRunInput,
} from '@/types/assistant'

export const CHAT_RUN_STARTED_EVENT = 'chat://run-started'
export const CHAT_DELTA_EVENT = 'chat://delta'
export const CHAT_STEP_EVENT = 'chat://step'
export const CHAT_RUN_FINISHED_EVENT = 'chat://run-finished'

export interface AssistantErrorInfo {
  code: string | null
  message: string
}

const ASSISTANT_ERROR_PATTERN = /^([A-Z][A-Z0-9_]*):\s*([\s\S]*)$/

function rawErrorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message

  try {
    return JSON.stringify(error)
  } catch {
    return String(error)
  }
}

/** 拆分后端统一错误格式 `"CODE: 中文提示"`，界面只展示中文提示部分 */
export function parseAssistantError(error: unknown): AssistantErrorInfo {
  const raw = rawErrorMessage(error).trim()
  const match = raw.match(ASSISTANT_ERROR_PATTERN)
  if (!match) {
    return { code: null, message: raw || '操作失败，请稍后重试' }
  }

  return {
    code: match[1] ?? null,
    message: match[2]?.trim() || '操作失败，请稍后重试',
  }
}

function mapRunOptions(options: ChatRunOptions = {}) {
  const context = options.context ?? null
  const mentions =
    options.mentions && options.mentions.length > 0
      ? options.mentions.map((mention) => ({
          noteId: mention.noteId,
          title: mention.title,
          startOffset: mention.startOffset,
          endOffset: mention.endOffset,
        }))
      : null
  return {
    mode: options.mode ?? 'qa',
    providerId: options.providerId ?? null,
    useRetrieval: options.useRetrieval ?? true,
    topK: options.topK ?? null,
    context: context
      ? {
          knowledgePointId: context.knowledgePointId ?? null,
        }
      : null,
    ...(mentions ? { mentions } : {}),
  }
}

export function listenChatRunStarted(
  handler: (event: ChatRunStartedEvent) => void,
): Promise<UnlistenFn> {
  return listen<ChatRunStartedEvent>(CHAT_RUN_STARTED_EVENT, (event) => {
    handler(event.payload)
  })
}

export function listenChatDelta(
  handler: (event: ChatDeltaEvent) => void,
): Promise<UnlistenFn> {
  return listen<ChatDeltaEvent>(CHAT_DELTA_EVENT, (event) => {
    handler(event.payload)
  })
}

export function listenChatStep(handler: (event: ChatStepEvent) => void): Promise<UnlistenFn> {
  return listen<ChatStepEvent>(CHAT_STEP_EVENT, (event) => {
    handler(event.payload)
  })
}

export function listenChatRunFinished(
  handler: (event: ChatRunFinishedEvent) => void,
): Promise<UnlistenFn> {
  return listen<ChatRunFinishedEvent>(CHAT_RUN_FINISHED_EVENT, (event) => {
    handler(event.payload)
  })
}

export const assistantApi = {
  listConversations(): Promise<ChatConversationSummary[]> {
    return invokeCommand<ChatConversationSummary[]>('list_chat_conversations')
  },

  getConversation(conversationId: string): Promise<ChatConversationDetail> {
    return invokeCommand<ChatConversationDetail>('get_chat_conversation', { conversationId })
  },

  renameConversation(conversationId: string, title: string): Promise<ChatConversation> {
    return invokeCommand<ChatConversation>('rename_chat_conversation', {
      conversationId,
      title,
    })
  },

  deleteConversation(conversationId: string): Promise<void> {
    return invokeCommand<void>('delete_chat_conversation', { conversationId })
  },

  startRun(input: StartChatRunInput): Promise<ChatRunStartResult> {
    return invokeCommand<ChatRunStartResult>('start_chat_run', {
      conversationId: input.conversationId ?? null,
      content: input.content,
      options: mapRunOptions(input.options),
    })
  },

  cancelRun(runId: string): Promise<void> {
    return invokeCommand<void>('cancel_chat_run', { runId })
  },

  applyChatAction(actionId: string): Promise<ChatAction> {
    return invokeCommand<ChatAction>('apply_chat_action', { actionId })
  },

  rejectChatAction(actionId: string): Promise<ChatAction> {
    return invokeCommand<ChatAction>('reject_chat_action', { actionId })
  },

  undoChatAction(actionId: string): Promise<ChatAction> {
    return invokeCommand<ChatAction>('undo_chat_action', { actionId })
  },
}
