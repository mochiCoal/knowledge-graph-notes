/** 笔记历史版本比较：行级 LCS diff（输出 equal / add / remove 行） */

export type NoteDiffKind = 'equal' | 'add' | 'remove'

export interface NoteDiffEntry {
  kind: NoteDiffKind
  content: string
  /** 左侧旧行号（1 起，add 行为 null） */
  oldLine: number | null
  /** 右侧新行号（1 起，remove 行为 null） */
  newLine: number | null
}

export interface NoteDiffResult {
  entries: NoteDiffEntry[]
  hasChanges: boolean
  added: number
  removed: number
  equal: number
}

export interface NoteDiffSide {
  title: string
  content: string
}

export function normalizeNoteText(text: string): string {
  return text.replace(/\r\n?/g, '\n')
}

export function splitNoteLines(text: string): string[] {
  const normalized = normalizeNoteText(text)
  if (normalized === '') return []
  const lines = normalized.split('\n')
  // 末尾换行不额外产生一个空行；正文中间的空行保留参与比较
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop()
  return lines
}

export function diffNoteLines(before: string, after: string): NoteDiffResult {
  const left = splitNoteLines(before)
  const right = splitNoteLines(after)

  let prefix = 0
  while (prefix < left.length && prefix < right.length && left[prefix] === right[prefix]) {
    prefix += 1
  }

  let suffix = 0
  while (
    suffix < left.length - prefix &&
    suffix < right.length - prefix &&
    left[left.length - 1 - suffix] === right[right.length - 1 - suffix]
  ) {
    suffix += 1
  }

  const leftMiddle = left.slice(prefix, left.length - suffix)
  const rightMiddle = right.slice(prefix, right.length - suffix)
  const entries: NoteDiffEntry[] = []

  for (let index = 0; index < prefix; index += 1) {
    entries.push({
      kind: 'equal',
      content: left[index]!,
      oldLine: index + 1,
      newLine: index + 1,
    })
  }

  const rows = leftMiddle.length
  const cols = rightMiddle.length
  if (rows === 0 && cols === 0) {
    // 前后完全一致
  } else if (rows === 0) {
    rightMiddle.forEach((content, index) => {
      entries.push({
        kind: 'add',
        content,
        oldLine: null,
        newLine: prefix + index + 1,
      })
    })
  } else if (cols === 0) {
    leftMiddle.forEach((content, index) => {
      entries.push({
        kind: 'remove',
        content,
        oldLine: prefix + index + 1,
        newLine: null,
      })
    })
  } else {
    const table: Uint32Array[] = Array.from({ length: rows + 1 }, () =>
      new Uint32Array(cols + 1),
    )
    for (let row = rows - 1; row >= 0; row -= 1) {
      const current = table[row]!
      const next = table[row + 1]!
      for (let col = cols - 1; col >= 0; col -= 1) {
        if (leftMiddle[row] === rightMiddle[col]) {
          current[col] = next[col + 1]! + 1
        } else {
          current[col] = next[col]! >= current[col + 1]! ? next[col]! : current[col + 1]!
        }
      }
    }

    let row = 0
    let col = 0
    while (row < rows && col < cols) {
      if (leftMiddle[row] === rightMiddle[col]) {
        entries.push({
          kind: 'equal',
          content: leftMiddle[row]!,
          oldLine: prefix + row + 1,
          newLine: prefix + col + 1,
        })
        row += 1
        col += 1
        continue
      }
      if (table[row + 1]![col]! >= table[row]![col + 1]!) {
        entries.push({
          kind: 'remove',
          content: leftMiddle[row]!,
          oldLine: prefix + row + 1,
          newLine: null,
        })
        row += 1
      } else {
        entries.push({
          kind: 'add',
          content: rightMiddle[col]!,
          oldLine: null,
          newLine: prefix + col + 1,
        })
        col += 1
      }
    }
    while (row < rows) {
      entries.push({
        kind: 'remove',
        content: leftMiddle[row]!,
        oldLine: prefix + row + 1,
        newLine: null,
      })
      row += 1
    }
    while (col < cols) {
      entries.push({
        kind: 'add',
        content: rightMiddle[col]!,
        oldLine: null,
        newLine: prefix + col + 1,
      })
      col += 1
    }
  }

  for (let index = 0; index < suffix; index += 1) {
    const oldIndex = left.length - suffix + index
    const newIndex = right.length - suffix + index
    entries.push({
      kind: 'equal',
      content: left[oldIndex]!,
      oldLine: oldIndex + 1,
      newLine: newIndex + 1,
    })
  }

  let added = 0
  let removed = 0
  let equal = 0
  for (const entry of entries) {
    if (entry.kind === 'add') added += 1
    else if (entry.kind === 'remove') removed += 1
    else equal += 1
  }

  return {
    entries,
    hasChanges: added > 0 || removed > 0,
    added,
    removed,
    equal,
  }
}

/** 比较两篇笔记版本（标题与正文合并为可读差异块） */
export function diffNoteVersions(before: NoteDiffSide, after: NoteDiffSide): NoteDiffResult {
  const beforeText = `${normalizeNoteText(before.title)}\n${normalizeNoteText(before.content)}`
  const afterText = `${normalizeNoteText(after.title)}\n${normalizeNoteText(after.content)}`
  return diffNoteLines(beforeText, afterText)
}
