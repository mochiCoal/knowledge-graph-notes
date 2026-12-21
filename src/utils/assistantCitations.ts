import type { ChatSource } from '@/types/assistant'

export const ASSISTANT_CITATION_SCHEME = 'kgn-citation://'

export function citationHref(index: number): string {
  return `${ASSISTANT_CITATION_SCHEME}${index}`
}

export function parseCitationIndex(href: string): number | null {
  if (!href.startsWith(ASSISTANT_CITATION_SCHEME)) return null
  const raw = href.slice(ASSISTANT_CITATION_SCHEME.length)
  if (!/^\d+$/.test(raw)) return null
  const value = Number(raw)
  return Number.isSafeInteger(value) && value > 0 ? value : null
}

function replaceInlineCitations(line: string, validIndices: ReadonlySet<number>): string {
  let result = ''
  let cursor = 0

  while (cursor < line.length) {
    const char = line[cursor]

    if (char === '\\' && cursor + 1 < line.length) {
      result += line.slice(cursor, cursor + 2)
      cursor += 2
      continue
    }

    if (char === '`') {
      let tickCount = 0
      while (line[cursor + tickCount] === '`') tickCount += 1
      const marker = '`'.repeat(tickCount)
      const closeIndex = line.indexOf(marker, cursor + tickCount)
      if (closeIndex === -1) {
        result += marker
        cursor += tickCount
      } else {
        result += line.slice(cursor, closeIndex + tickCount)
        cursor = closeIndex + tickCount
      }
      continue
    }

    if (char === '[') {
      const rest = line.slice(cursor)
      const match = /^\[(\d+)\]/.exec(rest)
      if (match) {
        const after = rest[match[0].length]
        if (after !== '(' && after !== '[') {
          const index = Number(match[1])
          if (Number.isSafeInteger(index) && validIndices.has(index)) {
            const digits = match[1] ?? ''
            result += '[\\[' + digits + '\\]](' + citationHref(index) + ')'
          } else {
            result += match[0]
          }
          cursor += match[0].length
          continue
        }
      }
    }

    result += char
    cursor += 1
  }

  return result
}

/**
 * 将正文中的合法 `[n]` 引用转换为 Markdown 链接，供安全渲染后成为可点击锚点。
 * 代码块、行内代码、转义括号以及不存在的来源编号保持纯文本。
 */
export function linkAssistantCitations(source: string, sources: readonly ChatSource[]): string {
  const validIndices = new Set(
    sources
      .map((item) => item.index)
      .filter((index) => Number.isSafeInteger(index) && index > 0),
  )
  if (validIndices.size === 0) return source

  const parts = source.split(/(\r\n|\n|\r)/)
  let fenceMarker: string | null = null
  let result = ''

  for (let position = 0; position < parts.length; position += 2) {
    const line = parts[position] ?? ''
    const newline = parts[position + 1] ?? ''
    const fenceMatch = /^\s{0,3}(`{3,}|~{3,})/.exec(line)

    if (fenceMarker) {
      result += line + newline
      if (fenceMatch && line.trimStart().startsWith(fenceMarker)) {
        fenceMarker = null
      }
      continue
    }

    if (fenceMatch) {
      fenceMarker = fenceMatch[1]
      result += line + newline
      continue
    }

    result += replaceInlineCitations(line, validIndices) + newline
  }

  return result
}

export function findSourceByIndex(
  sources: readonly ChatSource[],
  index: number,
): ChatSource | null {
  return sources.find((item) => item.index === index) ?? null
}

export function resolveSourceNavigation(source: ChatSource): string | null {
  const knowledgePointId = source.knowledge_point_id?.trim() ?? ''
  const noteId = source.note_id?.trim() ?? ''
  const courseId = source.course_id?.trim() ?? ''

  if (knowledgePointId && noteId) {
    return `/notes?point=${encodeURIComponent(knowledgePointId)}&note=${encodeURIComponent(noteId)}`
  }
  if (knowledgePointId) {
    return `/knowledge-points?point=${encodeURIComponent(knowledgePointId)}`
  }
  if (noteId) {
    return '/notes'
  }
  if (courseId) {
    return `/courses/${encodeURIComponent(courseId)}`
  }
  return null
}
