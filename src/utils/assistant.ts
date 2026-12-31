import type { ChatMessage, ChatMode } from '@/types/assistant'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'
import { CHAT_MENTION_REQUIRED_MESSAGE } from './assistantMentions'

export const MAX_ASSISTANT_MESSAGE_CHARS = 4000

export const ASSISTANT_SAMPLE_QUESTIONS = [
  '帮我梳理链表的核心概念',
  '比较数组和链表的区别',
  '总结当前课程的重点知识',
] as const

export const AGENT_QUICK_PROMPTS = ['整理当前笔记', '建议知识点关联', '补充标签'] as const

export const AI_ORGANIZE_DRAFT = '整理当前笔记'
export const AGENT_ORGANIZE_TARGET_HINT = CHAT_MENTION_REQUIRED_MESSAGE

export interface AssistantMaterialTarget {
  course?: string
  material?: string
  invalid?: boolean
}

export function buildAssistantMaterialsRoute(course: string | null, material?: string) {
  return { path: '/assistant', query: {
    source: 'materials', course: course || '', ...(material !== undefined ? { material } : {}),
  } }
}

export interface ParsedAssistantRouteQuery {
  materials?: AssistantMaterialTarget
  mode: ChatMode | null
  knowledgePointId: string | null
  noteId: string | null
  draft: string | null
  hasAny: boolean
}

function normalizeRouteQueryValue(value: unknown): string | null {
  if (typeof value === 'string') return value
  if (Array.isArray(value) && typeof value[0] === 'string') return value[0]
  return null
}

function truncateCharacters(text: string, max: number): string {
  const chars = [...text]
  if (chars.length <= max) return text
  return chars.slice(0, max).join('')
}

export function parseAssistantRouteQuery(
  query: Record<string, unknown>,
): ParsedAssistantRouteQuery {
  if ('source' in query || 'material' in query || 'course' in query) {
    const course = typeof query.course === 'string' ? query.course.trim() : ''
    const material = typeof query.material === 'string' ? query.material.trim() : ''
    const invalid = query.source !== 'materials' || ['kp', 'note', 'draft', 'mode'].some(k => k in query)
      || ('course' in query && !course) || ('material' in query && (!material || !course))
    return {
      materials: invalid ? { invalid: true } : { course, material },
      mode: 'qa', knowledgePointId: null, noteId: null, draft: null, hasAny: true,
    }
  }
  const modeRaw = normalizeRouteQueryValue(query.mode)
  const pointRaw = normalizeRouteQueryValue(query.kp)
  const noteRaw = normalizeRouteQueryValue(query.note)
  const draftRaw = normalizeRouteQueryValue(query.draft)
  const mode = modeRaw === 'agent' || modeRaw === 'qa' ? modeRaw : null
  const knowledgePointId = pointRaw?.trim() || null
  const noteId = noteRaw?.trim() || null
  const draftTrimmed = draftRaw?.trim() ?? ''
  const draft = draftTrimmed ? truncateCharacters(draftTrimmed, MAX_ASSISTANT_MESSAGE_CHARS) : null
  return {
    mode,
    knowledgePointId,
    noteId,
    draft,
    hasAny: modeRaw !== null || pointRaw !== null || noteRaw !== null || draftRaw !== null,
  }
}

export interface AssistantOrganizeRoute {
  path: '/assistant'
  query: {
    mode: 'agent'
    kp: string
    draft: string
    note?: string
  }
}

export function buildAssistantOrganizeRoute(
  knowledgePointId: string | null | undefined,
  noteId?: string | null,
): AssistantOrganizeRoute | null {
  const kp = knowledgePointId?.trim() ?? ''
  if (!kp) return null
  const note = noteId?.trim() ?? ''
  return {
    path: '/assistant',
    query: {
      mode: 'agent',
      kp,
      draft: AI_ORGANIZE_DRAFT,
      ...(note ? { note } : {}),
    },
  }
}

export type ToolCallingMode = 'native' | 'json' | 'none'

function readCapabilities(provider: InferenceProvider): Record<string, unknown> {
  const raw = provider.capabilities
  if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
    return raw as Record<string, unknown>
  }
  return {}
}

export function isChatProviderEligible(provider: InferenceProvider): boolean {
  if (!provider.enabled) return false
  if (provider.kind !== 'ollama' && provider.kind !== 'openai_compatible') return false
  return readCapabilities(provider).chat !== false
}

export function getProviderToolCallingMode(provider: InferenceProvider): ToolCallingMode {
  const value = readCapabilities(provider).tool_calling
  if (value === undefined || value === null) return 'native'
  if (typeof value !== 'string') return 'native'
  if (value === '' || value === 'native') return 'native'
  if (value === 'json') return 'json'
  return 'none'
}

export function providerSupportsAgent(provider: InferenceProvider): boolean {
  const mode = getProviderToolCallingMode(provider)
  return mode === 'native' || mode === 'json'
}

export interface CloudChatGate {
  code: 'CREDENTIAL_NOT_FOUND' | 'CONSENT_REQUIRED' | 'CLOUD_NOT_ENABLED'
  message: string
}

export function getCloudChatGate(
  provider: InferenceProvider | null,
  settings: Pick<BackendSettingsView, 'chat' | 'privacy'> | null,
): CloudChatGate | null {
  if (!provider || provider.kind !== 'openai_compatible') return null
  if (!provider.has_api_key) {
    return {
      code: 'CREDENTIAL_NOT_FOUND',
      message: '对话模型缺少 API Key：请前往设置填写',
    }
  }
  if (!settings) return null
  if (!settings.privacy.cloud_consent_at?.trim()) {
    return {
      code: 'CONSENT_REQUIRED',
      message: '云端对话尚未授权：请前往设置阅读外发说明并授权云端能力',
    }
  }
  if (!settings.chat.cloud_enabled) {
    return {
      code: 'CLOUD_NOT_ENABLED',
      message: '云端能力未启用：请前往设置打开云端能力总开关',
    }
  }
  return null
}

export function getAssistantIndexNotice(settings: BackendSettingsView | null): string | null {
  if (!settings) return null
  const localQueryable = settings.index_status?.is_queryable === true
  const cloudQueryable = settings.retrieval_status?.cloud_queryable === true
  if (!localQueryable && !cloudQueryable) {
    return '索引尚未就绪，回答将不引用笔记'
  }
  if (settings.index_status?.status === 'stale') {
    return '索引可能不是最新，建议在设置中更新索引'
  }
  return null
}

export const ASSISTANT_RETRIEVAL_EMPTY_TEXT = '未检索到相关笔记内容'
export const ASSISTANT_SCOPED_RETRIEVAL_EMPTY_TEXT = '所选笔记范围内未检索到相关内容'

export function getAssistantScopedMentionCount(
  messages: readonly ChatMessage[],
  index: number,
): number {
  if (index <= 0) return 0
  for (let cursor = index - 1; cursor >= 0; cursor -= 1) {
    const candidate = messages[cursor]
    if (candidate?.role === 'user') return candidate.mentions?.length ?? 0
  }
  return 0
}

export function getAssistantMessageRetrievalHint(
  message: ChatMessage,
  options: { scopedMentionCount?: number } = {},
): string | null {
  if (message.role !== 'assistant') return null
  if (message.retrieval_status === 'empty') {
    if (message.mode === 'qa' && (options.scopedMentionCount ?? 0) > 0) {
      return ASSISTANT_SCOPED_RETRIEVAL_EMPTY_TEXT
    }
    return ASSISTANT_RETRIEVAL_EMPTY_TEXT
  }
  if (message.retrieval_status === 'unavailable') return '索引尚未就绪，本次回答未引用笔记'
  return null
}

export type AssistantMessageStatusKind =
  | 'generating'
  | 'stopping'
  | 'cancelled'
  | 'interrupted'
  | 'error'
  | null

export interface AssistantMessageStatusView {
  kind: AssistantMessageStatusKind
  label: string
  errorCode: string | null
  errorMessage: string | null
  canRetry: boolean
}

function parseStoredError(message: ChatMessage): { code: string | null; text: string } {
  const fallback = '回答生成失败，请稍后重试'
  const rawCode = message.error_code?.trim() || null
  let text = message.error_message?.trim() ?? ''

  if (rawCode && text.startsWith(`${rawCode}:`)) {
    text = text.slice(rawCode.length + 1).trim()
  } else {
    const match = /^([A-Z][A-Z0-9_]*):\s*([\s\S]*)$/.exec(text)
    if (match) {
      return {
        code: rawCode ?? match[1],
        text: match[2].trim() || fallback,
      }
    }
  }

  return { code: rawCode, text: text || fallback }
}

export function getAssistantMessageStatus(
  message: ChatMessage,
  options: { stopping?: boolean } = {},
): AssistantMessageStatusView {
  if (message.role !== 'assistant') {
    return { kind: null, label: '', errorCode: null, errorMessage: null, canRetry: false }
  }
  switch (message.status) {
    case 'streaming':
      return options.stopping
        ? {
            kind: 'stopping',
            label: '正在停止…',
            errorCode: null,
            errorMessage: null,
            canRetry: false,
          }
        : {
            kind: 'generating',
            label: '正在生成…',
            errorCode: null,
            errorMessage: null,
            canRetry: false,
          }
    case 'cancelled':
      return {
        kind: 'cancelled',
        label: '已停止生成',
        errorCode: null,
        errorMessage: null,
        canRetry: false,
      }
    case 'interrupted':
      return {
        kind: 'interrupted',
        label: '生成已中断',
        errorCode: null,
        errorMessage: null,
        canRetry: false,
      }
    case 'error': {
      const error = parseStoredError(message)
      return {
        kind: 'error',
        label: '生成失败',
        errorCode: error.code,
        errorMessage: error.text,
        canRetry: true,
      }
    }
    default:
      return { kind: null, label: '', errorCode: null, errorMessage: null, canRetry: false }
  }
}

export function countAssistantCharacters(text: string): number {
  return [...text].length
}

export function validateAssistantDraft(text: string): string | null {
  if (!text.trim()) return '请输入问题或整理要求'
  if (countAssistantCharacters(text) > MAX_ASSISTANT_MESSAGE_CHARS) {
    return `消息不能超过 ${MAX_ASSISTANT_MESSAGE_CHARS} 字`
  }
  return null
}

export function formatAssistantRelativeTime(value: string, nowMs: number = Date.now()): string {
  const date = new Date(value)
  const timestamp = date.getTime()
  if (Number.isNaN(timestamp)) return ''

  const diff = nowMs - timestamp
  if (diff < 60_000) return '刚刚'
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)} 分钟前`
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)} 小时前`
  if (diff < 172_800_000) return '昨天'
  if (diff < 2_592_000_000) return `${Math.floor(diff / 86_400_000)} 天前`

  const pad = (part: number) => String(part).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
}
