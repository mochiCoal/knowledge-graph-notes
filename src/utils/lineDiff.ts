export const LINE_DIFF_MAX_LINES = 300
export const LINE_DIFF_MAX_CHARS = 20000
export const LINE_DIFF_FALLBACK_MAX_LINES = 60
export const LINE_DIFF_FALLBACK_MAX_LINE_CHARS = 200

export type LineDiffKind = 'same' | 'added' | 'removed'

export interface LineDiffEntry {
  kind: LineDiffKind
  content: string
  oldLine: number | null
  newLine: number | null
}

export interface LineDiffResult {
  mode: 'lcs' | 'fallback'
  entries: LineDiffEntry[]
  fallbackBefore: string[]
  fallbackAfter: string[]
  truncated: boolean
  beforeLineCount: number
  afterLineCount: number
}

function splitLines(text: string): string[] {
  if (text.length === 0) return []
  const lines = text.replace(/\r\n?/g, '\n').split('\n')
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop()
  return lines
}

function truncateLine(line: string): { text: string; truncated: boolean } {
  const chars = [...line]
  if (chars.length <= LINE_DIFF_FALLBACK_MAX_LINE_CHARS) {
    return { text: line, truncated: false }
  }
  return {
    text: `${chars.slice(0, LINE_DIFF_FALLBACK_MAX_LINE_CHARS).join('')}…`,
    truncated: true,
  }
}

function buildFallbackPreview(lines: string[]): { lines: string[]; truncated: boolean } {
  const kept = lines.slice(0, LINE_DIFF_FALLBACK_MAX_LINES)
  let truncated = lines.length > LINE_DIFF_FALLBACK_MAX_LINES
  const preview = kept.map((line) => {
    const result = truncateLine(line)
    if (result.truncated) truncated = true
    return result.text
  })
  return { lines: preview, truncated }
}

function buildLcsEntries(oldLines: string[], newLines: string[]): LineDiffEntry[] {
  const rows = oldLines.length
  const cols = newLines.length
  const table: Uint32Array[] = Array.from({ length: rows + 1 }, () =>
    new Uint32Array(cols + 1),
  )

  for (let row = rows - 1; row >= 0; row -= 1) {
    const current = table[row]!
    const next = table[row + 1]!
    for (let col = cols - 1; col >= 0; col -= 1) {
      if (oldLines[row] === newLines[col]) {
        current[col] = next[col + 1]! + 1
      } else {
        const removeScore = next[col]!
        const addScore = current[col + 1]!
        current[col] = removeScore >= addScore ? removeScore : addScore
      }
    }
  }

  const entries: LineDiffEntry[] = []
  let row = 0
  let col = 0
  let oldLine = 1
  let newLine = 1

  while (row < rows && col < cols) {
    if (oldLines[row] === newLines[col]) {
      entries.push({
        kind: 'same',
        content: oldLines[row]!,
        oldLine,
        newLine,
      })
      row += 1
      col += 1
      oldLine += 1
      newLine += 1
      continue
    }

    if (table[row + 1]![col]! >= table[row]![col + 1]!) {
      entries.push({
        kind: 'removed',
        content: oldLines[row]!,
        oldLine,
        newLine: null,
      })
      row += 1
      oldLine += 1
    } else {
      entries.push({
        kind: 'added',
        content: newLines[col]!,
        oldLine: null,
        newLine,
      })
      col += 1
      newLine += 1
    }
  }

  while (row < rows) {
    entries.push({
      kind: 'removed',
      content: oldLines[row]!,
      oldLine,
      newLine: null,
    })
    row += 1
    oldLine += 1
  }

  while (col < cols) {
    entries.push({
      kind: 'added',
      content: newLines[col]!,
      oldLine: null,
      newLine,
    })
    col += 1
    newLine += 1
  }

  return entries
}

export function computeLineDiff(before: string, after: string): LineDiffResult {
  const oldLines = splitLines(before)
  const newLines = splitLines(after)
  const beforeLineCount = oldLines.length
  const afterLineCount = newLines.length

  const tooManyLines = beforeLineCount + afterLineCount > LINE_DIFF_MAX_LINES
  const tooManyChars = before.length + after.length > LINE_DIFF_MAX_CHARS

  if (tooManyLines || tooManyChars) {
    const fallbackBefore = buildFallbackPreview(oldLines)
    const fallbackAfter = buildFallbackPreview(newLines)
    return {
      mode: 'fallback',
      entries: [],
      fallbackBefore: fallbackBefore.lines,
      fallbackAfter: fallbackAfter.lines,
      truncated: fallbackBefore.truncated || fallbackAfter.truncated,
      beforeLineCount,
      afterLineCount,
    }
  }

  return {
    mode: 'lcs',
    entries: buildLcsEntries(oldLines, newLines),
    fallbackBefore: [],
    fallbackAfter: [],
    truncated: false,
    beforeLineCount,
    afterLineCount,
  }
}
