import type { ChatMentionInput, ChatMode } from '@/types/assistant'
import {
  computeMentionOffsets,
  normalizeMentionTitle,
  splitContentByMentions,
  type MentionDisplaySpan,
  type MentionPart,
} from './assistantMentions'

export interface EditorSequenceNode {
  type: 'text' | 'break' | 'token'
  text?: string
  noteId?: string
  title?: string
  fallbackText?: string
}

export interface MentionQueryInfo {
  query: string
  startOffset: number
  endOffset: number
}

export interface RemovedAdjacentMention {
  content: string
  mentions: ChatMentionInput[]
  caretOffset: number
}

export type MentionInsertResult = 'inserted' | 'duplicate' | 'limit' | 'invalid' | 'disabled'
export type EditorTokenRole = 'target' | 'reference' | 'scope'

export function editorTokenRole(index: number, mode: ChatMode): EditorTokenRole {
  if (mode === 'agent') return index === 0 ? 'target' : 'reference'
  return 'scope'
}

export function editorTokenBadgeLabel(role: EditorTokenRole): string {
  return role === 'scope' ? '限定' : ''
}

export function editorTokenRoleLabel(role: EditorTokenRole): string {
  if (role === 'target') return '整理目标'
  if (role === 'scope') return '限定检索'
  return '参考笔记'
}

export function editorPartsFromSerialized(
  content: string,
  mentions: readonly ChatMentionInput[] = [],
): MentionPart[] {
  const trimmed = content.trim()
  if (!trimmed) return []
  const spans: MentionDisplaySpan[] = mentions.map((mention) => ({
    note_id: mention.noteId,
    note_title: mention.title,
    role: 'reference',
    start_offset: mention.startOffset,
    end_offset: mention.endOffset,
    note_status: 'available',
  }))
  return splitContentByMentions(trimmed, spans).map((segment) => {
    if (segment.kind === 'text') {
      return { type: 'text', text: segment.text } satisfies MentionPart
    }
    return {
      type: 'mention',
      mention: {
        noteId: segment.mention.note_id,
        title: normalizeMentionTitle(segment.mention.note_title) ?? segment.mention.note_title,
      },
    } satisfies MentionPart
  })
}

export function serializeEditorSequence(
  sequence: readonly EditorSequenceNode[],
): {
  content: string
  mentions: ChatMentionInput[]
} {
  const parts: MentionPart[] = []
  const seenNoteIds = new Set<string>()
  let textBuffer = ''

  const flushText = () => {
    if (!textBuffer) return
    parts.push({ type: 'text', text: textBuffer })
    textBuffer = ''
  }

  for (const node of sequence) {
    if (node.type === 'text') {
      textBuffer += node.text ?? ''
      continue
    }
    if (node.type === 'break') {
      textBuffer += '\n'
      continue
    }
    const noteId = (node.noteId ?? '').trim()
    const title = normalizeMentionTitle(node.title ?? '')
    if (!noteId || !title || seenNoteIds.has(noteId)) {
      textBuffer += node.fallbackText ?? (title ? `@${title}` : node.title ? `@${node.title}` : '')
      continue
    }
    flushText()
    seenNoteIds.add(noteId)
    parts.push({ type: 'mention', mention: { noteId, title } })
  }
  flushText()
  return computeMentionOffsets(parts)
}

export function sequenceToPlainText(sequence: readonly EditorSequenceNode[]): string {
  let text = ''
  for (const node of sequence) {
    if (node.type === 'text') {
      text += node.text ?? ''
    } else if (node.type === 'break') {
      text += '\n'
    } else {
      const title = normalizeMentionTitle(node.title ?? '')
      text += title
        ? `@${title}`
        : (node.fallbackText ?? (node.title ? `@${node.title}` : ''))
    }
  }
  return text
}

export function buildQuickPromptSerialization(
  content: string,
  mentions: readonly ChatMentionInput[],
  prompt: string,
): { content: string; mentions: ChatMentionInput[] } {
  const tokenParts = editorPartsFromSerialized(content, mentions).filter(
    (part): part is Extract<MentionPart, { type: 'mention' }> => part.type === 'mention',
  )
  if (tokenParts.length === 0) {
    return computeMentionOffsets([{ type: 'text', text: prompt }])
  }
  const parts: MentionPart[] = []
  tokenParts.forEach((part, index) => {
    if (index > 0) parts.push({ type: 'text', text: ' ' })
    parts.push(part)
  })
  parts.push({ type: 'text', text: ` ${prompt}` })
  return computeMentionOffsets(parts)
}

export function findMentionQuery(content: string, caretOffset: number): MentionQueryInfo | null {
  const chars = [...content]
  const caret = Math.max(0, Math.min(chars.length, caretOffset))
  if (caret === 0) return null
  let segmentStart = caret
  while (segmentStart > 0 && !/\s/u.test(chars[segmentStart - 1]!)) {
    segmentStart -= 1
  }
  for (let index = caret - 1; index >= segmentStart; index -= 1) {
    if (chars[index] === '@') {
      return {
        query: chars.slice(index + 1, caret).join(''),
        startOffset: index,
        endOffset: caret,
      }
    }
  }
  return null
}

export function findMentionQueryForParts(
  parts: readonly MentionPart[],
  caretOffset: number,
): MentionQueryInfo | null {
  let cursor = 0
  for (const part of parts) {
    if (part.type === 'mention') {
      const length = [...`@${part.mention.title}`].length
      if (caretOffset > cursor && caretOffset < cursor + length) return null
      if (caretOffset === cursor + length) return null
      cursor += length
      continue
    }
    const chars = [...part.text]
    const length = chars.length
    if (caretOffset >= cursor && caretOffset <= cursor + length) {
      const localCaret = caretOffset - cursor
      if (localCaret === 0) return null
      let segmentStart = localCaret
      while (segmentStart > 0 && !/\s/u.test(chars[segmentStart - 1]!)) {
        segmentStart -= 1
      }
      for (let index = localCaret - 1; index >= segmentStart; index -= 1) {
        if (chars[index] === '@') {
          return {
            query: chars.slice(index + 1, localCaret).join(''),
            startOffset: cursor + index,
            endOffset: cursor + localCaret,
          }
        }
      }
      return null
    }
    cursor += length
  }
  return null
}

export function removeAdjacentMention(
  content: string,
  mentions: readonly ChatMentionInput[],
  caretOffset: number,
  direction: 'backward' | 'forward',
): RemovedAdjacentMention | null {
  const target = mentions.find((mention) =>
    direction === 'backward'
      ? mention.endOffset === caretOffset
      : mention.startOffset === caretOffset,
  )
  if (!target) return null

  const parts = editorPartsFromSerialized(content, mentions)
  let cursor = 0
  let charsBefore = 0
  let removed = false
  let rawAfterRemoval = ''
  const nextParts: MentionPart[] = []

  for (const part of parts) {
    if (part.type === 'text') {
      const length = [...part.text].length
      if (!removed) charsBefore += length
      rawAfterRemoval += part.text
      nextParts.push(part)
      cursor += length
      continue
    }
    const tokenLength = [...`@${part.mention.title}`].length
    if (!removed && cursor === target.startOffset && part.mention.noteId === target.noteId) {
      removed = true
    } else {
      if (!removed) charsBefore += tokenLength
      rawAfterRemoval += `@${part.mention.title}`
      nextParts.push(part)
    }
    cursor += tokenLength
  }
  if (!removed) return null

  const serialized = computeMentionOffsets(nextParts)
  const leadingUtf16 = rawAfterRemoval.length - rawAfterRemoval.trimStart().length
  const trimStartChars = [...rawAfterRemoval.slice(0, leadingUtf16)].length
  return {
    content: serialized.content,
    mentions: serialized.mentions,
    caretOffset: Math.max(
      0,
      Math.min(charsBefore - trimStartChars, [...serialized.content].length),
    ),
  }
}

export function sanitizePastedPlainText(text: string): string {
  return text.replace(/\r\n?/g, '\n')
}

export function plainTextFromClipboard(plainText: string, htmlText = ''): string {
  if (plainText) return sanitizePastedPlainText(plainText)
  if (!htmlText) return ''
  let text = htmlText
    .replace(/<script[\s\S]*?<\/script>/gi, '')
    .replace(/<style[\s\S]*?<\/style>/gi, '')
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<\/(?:p|div|li|tr|h[1-6])>/gi, '\n')
    .replace(/<[^>]+>/g, '')
  text = text
    .replace(/&nbsp;/gi, ' ')
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/&amp;/gi, '&')
  return sanitizePastedPlainText(text)
}
