import type { NoteSummary } from '@/types'
import type { ChatMentionDraft, ChatMode } from '@/types/assistant'
import {
  computeMentionOffsets,
  MAX_CHAT_MENTIONS,
  normalizeMentionTitle,
  type MentionPart,
  type SerializedMentionDraft,
} from './assistantMentions'
import {
  editorPartsFromSerialized,
  type MentionInsertResult,
  type MentionQueryInfo,
} from './assistantMentionEditor'

export const MENTION_PICKER_DEBOUNCE_MS = 150
export const MENTION_PICKER_MAX_ITEMS = 12
export const MENTION_PICKER_LISTBOX_ID = 'assistant-mention-picker'
export const MENTION_PICKER_LOADING_TEXT = '正在搜索笔记…'
export const MENTION_PICKER_EMPTY_TEXT = '未找到匹配的笔记'
export const MENTION_PICKER_ERROR_TEXT = '加载笔记失败'
export const MENTION_PICKER_RETRY_TEXT = '重试'
export const MENTION_PICKER_DUPLICATE_TEXT = '该笔记已在当前消息中'
export const MENTION_PICKER_LIMIT_TEXT = `最多添加 ${MAX_CHAT_MENTIONS} 篇笔记`

export const MENTION_PICKER_MODE_HINTS: Record<ChatMode, string> = {
  agent: '第一个 @ 笔记为整理目标，其余作为参考',
  qa: '将在所选笔记范围内检索回答',
}

export interface MentionPickerItem {
  noteId: string
  title: string
  path: string
  updatedAt: string
}

export interface MentionQueryReplacement {
  status: MentionInsertResult
  serialized: SerializedMentionDraft
  caretOffset: number | null
}

function pickerPath(summary: NoteSummary): string {
  return [summary.course_name, summary.knowledge_point_title]
    .map((part) => (part ?? '').trim())
    .filter(Boolean)
    .join(' / ')
}

function updatedTimestamp(value: string): number {
  const timestamp = new Date(value).getTime()
  return Number.isNaN(timestamp) ? 0 : timestamp
}

export function buildMentionPickerItems(
  summaries: readonly NoteSummary[],
  query: string,
): MentionPickerItem[] {
  const trimmedQuery = query.trim()
  const ordered = trimmedQuery
    ? [...summaries]
    : [...summaries].sort(
        (left, right) => updatedTimestamp(right.updated_at) - updatedTimestamp(left.updated_at),
      )
  const items: MentionPickerItem[] = []
  const seen = new Set<string>()
  for (const summary of ordered) {
    const noteId = (summary.id ?? '').trim()
    if (!noteId || seen.has(noteId)) continue
    const title = normalizeMentionTitle(summary.title ?? '')
    if (!title) continue
    seen.add(noteId)
    items.push({
      noteId,
      title,
      path: pickerPath(summary),
      updatedAt: summary.updated_at ?? '',
    })
    if (items.length >= MENTION_PICKER_MAX_ITEMS) break
  }
  return items
}

export function replaceMentionQueryWithToken(
  current: SerializedMentionDraft,
  query: MentionQueryInfo,
  note: ChatMentionDraft,
): MentionQueryReplacement {
  const unchanged = (
    status: Exclude<MentionInsertResult, 'inserted'>,
  ): MentionQueryReplacement => ({
    status,
    serialized: {
      content: current.content,
      mentions: current.mentions.map((mention) => ({ ...mention })),
    },
    caretOffset: null,
  })

  const noteId = note.noteId.trim()
  const title = normalizeMentionTitle(note.title)
  if (!noteId || !title) return unchanged('invalid')
  if (current.mentions.some((mention) => mention.noteId === noteId)) {
    return unchanged('duplicate')
  }
  if (current.mentions.length >= MAX_CHAT_MENTIONS) return unchanged('limit')

  const contentChars = [...current.content.trim()]
  const start = query.startOffset
  const end = query.endOffset
  if (
    !Number.isInteger(start) ||
    !Number.isInteger(end) ||
    start < 0 ||
    end <= start ||
    end > contentChars.length
  ) {
    return unchanged('invalid')
  }
  if (/\s/u.test(query.query)) return unchanged('invalid')
  const expectedSpan = `@${query.query}`
  if (contentChars.slice(start, end).join('') !== expectedSpan) {
    return unchanged('invalid')
  }

  const parts = editorPartsFromSerialized(current.content, current.mentions)
  const nextParts: MentionPart[] = []
  let cursor = 0
  let replaced = false

  for (const part of parts) {
    if (replaced) {
      nextParts.push(part)
      continue
    }
    if (part.type === 'mention') {
      cursor += [...`@${part.mention.title}`].length
      nextParts.push(part)
      continue
    }
    const partChars = [...part.text]
    const partEnd = cursor + partChars.length
    if (start < cursor || end > partEnd) {
      cursor = partEnd
      nextParts.push(part)
      continue
    }
    const before = partChars.slice(0, start - cursor).join('')
    const after = partChars.slice(end - cursor).join('')
    if (before) nextParts.push({ type: 'text', text: before })
    nextParts.push({ type: 'mention', mention: { noteId, title } })
    const nextChar = end < contentChars.length ? contentChars[end] : undefined
    const needsSpace = nextChar === undefined || !/\s/u.test(nextChar)
    const afterText = `${needsSpace ? ' ' : ''}${after}`
    if (afterText) nextParts.push({ type: 'text', text: afterText })
    replaced = true
    cursor = partEnd
  }

  if (!replaced) return unchanged('invalid')

  const serialized = computeMentionOffsets(nextParts)
  const tokenLength = [...`@${title}`].length
  return {
    status: 'inserted',
    serialized,
    caretOffset: start + tokenLength + 1,
  }
}
