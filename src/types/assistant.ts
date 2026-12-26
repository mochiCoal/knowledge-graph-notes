/**
 * 学习助手（对话 / 来源 / 动作 / 事件）领域类型
 *
 * - 命令返回与 `chat://*` 事件负载字段保持后端 serde 默认的 snake_case；
 * - 命令入参使用 camelCase（`conversationId` / `providerId` / `useRetrieval` 等）；
 * - JSON 列（动作的 `input` / `preview` / `result` / `undo`）映射为内联值。
 */

export type ChatMode = 'qa' | 'agent'
export type ChatMessageRole = 'user' | 'assistant'
export type ChatMessageStatus =
  | 'streaming'
  | 'complete'
  | 'cancelled'
  | 'error'
  | 'interrupted'
export type ChatRetrievalStatus = 'ok' | 'empty' | 'unavailable' | 'skipped'
export type ChatRunStatus = 'complete' | 'cancelled' | 'error'
export type ChatStepKind = 'tool_call' | 'tool_result' | 'proposal' | 'notice'
export type ChatStepStatus = 'running' | 'done' | 'failed'
export type ChatActionType =
  | 'create_knowledge_point'
  | 'update_note'
  | 'create_relation'
  | 'attach_tag'
export type ChatActionStatus = 'pending' | 'applied' | 'rejected' | 'failed' | 'undone'
export type MentionRole = 'target' | 'reference'
export type MentionNoteStatus = 'available' | 'trashed' | 'missing'

/** 发送给后端的提及（camelCase） */
export interface ChatMentionInput {
  noteId: string
  title: string
  startOffset: number
  endOffset: number
}

/** 历史消息持久化的提及（snake_case） */
export interface ChatMessageMention {
  id: string
  message_id: string
  note_id: string
  note_title: string
  role: MentionRole
  start_offset: number
  end_offset: number
  note_status: MentionNoteStatus
}

/** 编辑器内选中的笔记（尚未计算偏移） */
export interface ChatMentionDraft {
  noteId: string
  title: string
}

export interface ChatConversation {
  id: string
  title: string
  provider_id: string | null
  created_at: string
  updated_at: string
}

export interface ChatConversationSummary extends ChatConversation {
  message_count: number
  last_message_preview: string | null
  pending_action_count: number
}

export interface ChatSource {
  index: number
  chunk_id: string
  note_id: string | null
  knowledge_point_id: string | null
  course_id: string | null
  heading: string
  label: string
  snippet: string
  stale: boolean
}

export interface ChatAction {
  id: string
  conversation_id: string
  message_id: string
  action_type: ChatActionType
  title: string
  input: unknown
  preview: unknown
  status: ChatActionStatus
  result: unknown
  undo: unknown
  error_message: string | null
  created_at: string
  updated_at: string
  decided_at: string | null
}

export interface ChatMessage {
  id: string
  conversation_id: string
  role: ChatMessageRole
  mode: ChatMode
  content: string
  status: ChatMessageStatus
  provider_id: string | null
  model: string | null
  retrieval_status: ChatRetrievalStatus | null
  sources: ChatSource[] | null
  error_code: string | null
  error_message: string | null
  created_at: string
  updated_at: string
  actions: ChatAction[]
  mentions: ChatMessageMention[]
}

export interface ChatConversationDetail {
  conversation: ChatConversation
  messages: ChatMessage[]
  actions: ChatAction[]
}

/** `start_chat_run` 的 `options.context` 入参 */
export interface ChatRunContext {
  knowledgePointId?: string | null
}

/** `start_chat_run` 的 `options` 入参（camelCase） */
export interface ChatRunOptions {
  mode?: ChatMode
  providerId?: string | null
  useRetrieval?: boolean
  topK?: number | null
  context?: ChatRunContext | null
  mentions?: ChatMentionInput[]
}

export interface StartChatRunInput {
  conversationId?: string | null
  content: string
  options?: ChatRunOptions
}

export interface ChatRunStartResult {
  run_id: string
  conversation_id: string
  user_message_id: string
  assistant_message_id: string
}

/** `chat://run-started` 事件负载 */
export interface ChatRunStartedEvent {
  run_id: string
  conversation_id: string
  user_message_id: string
  assistant_message_id: string
  mode: ChatMode
  provider_id: string
  provider_label: string
  model: string
  retrieval_status: ChatRetrievalStatus
  sources: ChatSource[]
}

/** `chat://delta` 事件负载 */
export interface ChatDeltaEvent {
  run_id: string
  conversation_id: string
  message_id: string
  delta: string
}

/** `chat://step` 事件负载（P2 工具步骤） */
export interface ChatStepEvent {
  run_id: string
  conversation_id: string
  message_id: string
  step_index: number
  kind: ChatStepKind
  name: string
  status: ChatStepStatus
  summary: string
  action_id: string | null
}

/** `chat://run-finished` 事件负载 */
export interface ChatRunFinishedEvent {
  run_id: string
  conversation_id: string
  message_id: string
  status: ChatRunStatus
  error_code: string | null
  error_message: string | null
  action_ids: string[]
  finished_at: string
}
