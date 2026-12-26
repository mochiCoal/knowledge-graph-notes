import type {
  ChatMentionDraft,
  ChatMentionInput,
  ChatMessageMention,
  ChatMode,
  MentionNoteStatus,
  MentionRole,
} from '@/types/assistant'

export const MAX_CHAT_MENTIONS = 5
export const MENTION_TITLE_MAX_CHARS = 200
export const CHAT_MENTION_INVALID_CODE = 'CHAT_MENTION_INVALID'
export const CHAT_MENTION_INVALID_MESSAGE =
  '所选笔记已失效或提及格式不正确，请移除后重新选择'
export const CHAT_MENTION_REQUIRED_CODE = 'CHAT_MENTION_REQUIRED'
export const CHAT_MENTION_REQUIRED_MESSAGE = '请先输入 @ 选择要整理的笔记'

const AGENT_ORGANIZE_PROMPT = '整理当前笔记'
const CONTROL_CHAR_PATTERN = /\p{Cc}/u

export interface MentionValidationError {
  code: typeof CHAT_MENTION_INVALID_CODE | typeof CHAT_MENTION_REQUIRED_CODE
  message: string
}

export interface MentionTextPart {
  type: 'text'
  text: string
}

export interface MentionTokenPart {
  type: 'mention'
  mention: ChatMentionDraft
}

export type MentionPart = MentionTextPart | MentionTokenPart

export interface SerializedMentionDraft {
  content: string
  mentions: ChatMentionInput[]
}

export function normalizeMentionTitle(title: string): string | null {
  const normalized = title.trim()
  const length = [...normalized].length
  if (length === 0 || length > MENTION_TITLE_MAX_CHARS) return null
  if (CONTROL_CHAR_PATTERN.test(normalized)) return null
  return normalized
}

export function computeMentionOffsets(
  parts: readonly MentionPart[],
): SerializedMentionDraft {
  const chars: string[] = []
  const rawMentions: Array<{ noteId: string; title: string; start: number; end: number }> = []

  for (const part of parts) {
    if (part.type === 'text') {
      chars.push(...part.text)
      continue
    }
    const title = normalizeMentionTitle(part.mention.title)
    const noteId = part.mention.noteId.trim()
    if (!title || !noteId) {
      chars.push('@', ...part.mention.title)
      continue
    }
    const start = chars.length
    chars.push('@', ...title)
    rawMentions.push({ noteId, title, start, end: chars.length })
  }

  const fullContent = chars.join('')
  const content = fullContent.trim()
  if (!content) return { content: '', mentions: [] }

  const leadingUtf16 = fullContent.length - fullContent.trimStart().length
  const trimStartChars = [...fullContent.slice(0, leadingUtf16)].length
  const contentLength = [...content].length

  const mentions = rawMentions
    .map((item) => ({
      noteId: item.noteId,
      title: item.title,
      startOffset: item.start - trimStartChars,
      endOffset: item.end - trimStartChars,
    }))
    .filter((item) => item.startOffset >= 0 && item.endOffset <= contentLength)

  return { content, mentions }
}

export function toMentionInputs(parts: readonly MentionPart[]): ChatMentionInput[] {
  return computeMentionOffsets(parts).mentions
}

export function validateMentionsForSend(
  content: string,
  mentions: readonly ChatMentionInput[] = [],
  options: { mode?: ChatMode } = {},
): MentionValidationError | null {
  const trimmed = content.trim()
  if (options.mode === 'agent' && mentions.length === 0 && trimmed === AGENT_ORGANIZE_PROMPT) {
    return {
      code: CHAT_MENTION_REQUIRED_CODE,
      message: CHAT_MENTION_REQUIRED_MESSAGE,
    }
  }
  if (mentions.length === 0) return null

  const invalid = (): MentionValidationError => ({
    code: CHAT_MENTION_INVALID_CODE,
    message: CHAT_MENTION_INVALID_MESSAGE,
  })
  if (mentions.length > MAX_CHAT_MENTIONS) return invalid()

  const chars = [...trimmed]
  const seenNoteIds = new Set<string>()
  let previousStart: number | null = null
  let previousEnd = 0

  for (const mention of mentions) {
    const noteId = mention.noteId.trim()
    if (!noteId || seenNoteIds.has(noteId)) return invalid()
    seenNoteIds.add(noteId)

    const title = normalizeMentionTitle(mention.title)
    if (!title) return invalid()

    const { startOffset, endOffset } = mention
    if (
      !Number.isInteger(startOffset) ||
      !Number.isInteger(endOffset) ||
      startOffset < 0 ||
      endOffset <= startOffset ||
      endOffset > chars.length
    ) {
      return invalid()
    }
    if (previousStart !== null && (startOffset <= previousStart || startOffset < previousEnd)) {
      return invalid()
    }
    const span = chars.slice(startOffset, endOffset).join('')
    if (span !== `@${title}`) return invalid()

    previousStart = startOffset
    previousEnd = endOffset
  }

  return null
}

export interface MentionDisplaySpan {
  note_id: string
  note_title: string
  role: MentionRole
  start_offset: number
  end_offset: number
  note_status: MentionNoteStatus
}

export type MentionDisplaySegment =
  | {
      kind: 'text'
      text: string
      startOffset: number
      endOffset: number
    }
  | {
      kind: 'mention'
      text: string
      mention: MentionDisplaySpan
      startOffset: number
      endOffset: number
    }

const VALID_ROLES: readonly MentionRole[] = ['target', 'reference']
const VALID_NOTE_STATUSES: readonly MentionNoteStatus[] = ['available', 'trashed', 'missing']

export function splitContentByMentions(
  content: string,
  mentions: readonly MentionDisplaySpan[] | null | undefined = [],
): MentionDisplaySegment[] {
  const trimmed = content.trim()
  const chars = [...trimmed]
  if (chars.length === 0) return []

  const fallback = (): MentionDisplaySegment[] => [
    { kind: 'text', text: trimmed, startOffset: 0, endOffset: chars.length },
  ]
  const list = mentions ?? []
  if (list.length === 0) return fallback()
  if (list.length > MAX_CHAT_MENTIONS) return fallback()

  const seenNoteIds = new Set<string>()
  let previousStart: number | null = null
  let previousEnd = 0

  for (const mention of list) {
    if (!mention.note_id.trim() || seenNoteIds.has(mention.note_id.trim())) return fallback()
    seenNoteIds.add(mention.note_id.trim())
    if (!VALID_ROLES.includes(mention.role)) return fallback()
    if (!VALID_NOTE_STATUSES.includes(mention.note_status)) return fallback()

    const title = normalizeMentionTitle(mention.note_title)
    if (!title) return fallback()

    const { start_offset: start, end_offset: end } = mention
    if (
      !Number.isInteger(start) ||
      !Number.isInteger(end) ||
      start < 0 ||
      end <= start ||
      end > chars.length
    ) {
      return fallback()
    }
    if (previousStart !== null && (start <= previousStart || start < previousEnd)) {
      return fallback()
    }
    if (chars.slice(start, end).join('') !== `@${title}`) return fallback()

    previousStart = start
    previousEnd = end
  }

  const segments: MentionDisplaySegment[] = []
  let cursor = 0
  for (const mention of list) {
    if (mention.start_offset > cursor) {
      segments.push({
        kind: 'text',
        text: chars.slice(cursor, mention.start_offset).join(''),
        startOffset: cursor,
        endOffset: mention.start_offset,
      })
    }
    segments.push({
      kind: 'mention',
      text: chars.slice(mention.start_offset, mention.end_offset).join(''),
      mention,
      startOffset: mention.start_offset,
      endOffset: mention.end_offset,
    })
    cursor = mention.end_offset
  }
  if (cursor < chars.length) {
    segments.push({
      kind: 'text',
      text: chars.slice(cursor).join(''),
      startOffset: cursor,
      endOffset: chars.length,
    })
  }
  return segments
}

export function roleForMentions(index: number, mode: ChatMode): MentionRole {
  return mode === 'agent' && index === 0 ? 'target' : 'reference'
}

export type MentionBadgeKind = 'target' | 'reference' | 'scope' | 'invalid'

export function getMentionBadgeKind(
  mention: Pick<MentionDisplaySpan, 'role' | 'note_status'>,
  mode: ChatMode = 'agent',
): MentionBadgeKind {
  if (mention.note_status !== 'available') return 'invalid'
  if (mention.role === 'target') return 'target'
  if (mode === 'qa') return 'scope'
  return 'reference'
}

export function getMentionBadgeLabel(
  mention: Pick<MentionDisplaySpan, 'role' | 'note_status'>,
  mode: ChatMode = 'agent',
): string {
  switch (getMentionBadgeKind(mention, mode)) {
    case 'target':
      return '目标'
    case 'reference':
      return '参考'
    case 'scope':
      return '限定'
    case 'invalid':
      return '失效'
  }
}

export function fromMessageMentionsForRetry(
  mentions: readonly ChatMessageMention[] | null | undefined,
): ChatMentionInput[] {
  const list = mentions ?? []
  return [...list]
    .sort((left, right) => left.start_offset - right.start_offset)
    .map((mention) => ({
      noteId: mention.note_id,
      title: mention.note_title,
      startOffset: mention.start_offset,
      endOffset: mention.end_offset,
    }))
}

export interface InsertMentionResult {
  content: string
  mention: ChatMentionInput
  selectionOffset: number
}

export function insertMentionIntoContent(
  content: string,
  selectionStart: number,
  selectionEnd: number,
  mention: ChatMentionDraft,
): InsertMentionResult | null {
  const chars = [...content]
  if (
    !Number.isInteger(selectionStart) ||
    !Number.isInteger(selectionEnd) ||
    selectionStart < 0 ||
    selectionEnd < selectionStart ||
    selectionEnd > chars.length
  ) {
    return null
  }
  const title = normalizeMentionTitle(mention.title)
  const noteId = mention.noteId.trim()
  if (!title || !noteId) return null

  const before = chars.slice(0, selectionStart).join('')
  const nextChar = chars[selectionEnd]
  const nextIsWhitespace = nextChar !== undefined && /\s/u.test(nextChar)
  const after = chars.slice(selectionEnd).join('')
  const withSpace = nextIsWhitespace ? after : ` ${after}`
  const serialized = computeMentionOffsets([
    { type: 'text', text: before },
    { type: 'mention', mention: { noteId, title } },
    { type: 'text', text: withSpace },
  ])
  const inserted = serialized.mentions[0]
  if (!inserted) return null

  const token = `@${title}`
  const contentRaw = `${before}${token}${nextIsWhitespace ? '' : ' '}${after}`
  const nextOffset =
    selectionStart + [...token].length + (nextIsWhitespace ? (nextChar === ' ' ? 1 : 0) : 1)

  return {
    content: contentRaw,
    mention: inserted,
    selectionOffset: Math.min(nextOffset, [...contentRaw].length),
  }
}
