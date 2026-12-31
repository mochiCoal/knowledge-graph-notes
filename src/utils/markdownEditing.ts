/**
 * 笔记编辑器的纯文本编辑命令
 *
 * 所有函数接收原文与 UTF-16 选区（与 textarea 的 selectionStart / selectionEnd 一致），
 * 返回新的文本与选区；返回 null 表示不处理、交给浏览器默认行为。
 * 不依赖 DOM，不修改入参。
 *
 * 行为规约见 task_9.md 第 3.1 / 3.2 节。
 */

export type StructureKind = 'quote' | 'bullet' | 'task' | 'ordered' | 'indent' | 'outdent' | 'codeBlock' | 'table'

export function editStructure(source: string, start: number, end: number, kind: StructureKind): TextEditResult | null {
  if (!isValidRange(source, start, end)) return null
  const lines = splitLines(source)
  const first = lineIndexAtOffset(lines, start)
  const last = lineIndexAtOffset(lines, start === end ? start : end - 1)
  const slice = lines.slice(first, last + 1)
  if (computeFenceMask(lines).slice(first, last + 1).some(Boolean)) return null
  if (kind === 'outdent') return indentSelection(source, start, end, true)
  if (kind === 'codeBlock' || kind === 'table') {
    const line = lines[last]
    const eol = line.text.endsWith('\r') || (line.end === source.length && source.includes('\r\n')) ? '\r\n' : '\n'
    const after = line.start + stripTrailingCR(line.text).length
    if (kind === 'codeBlock' && start !== end) {
      const body = source.slice(lines[first].start, after)
      const longest = (body.match(/`+/g) ?? []).reduce((n, run) => Math.max(n, run.length), 2)
      const fence = '`'.repeat(longest + 1)
      const before = source.slice(0, lines[first].start) + fence + eol
      return { content: before + body + eol + fence + source.slice(after),
        selectionStart: before.length, selectionEnd: before.length + body.length }
    }
    const empty = start === end && !stripTrailingCR(line.text)
    const at = empty ? line.start : after
    const table = kind === 'table'
    const before = source.slice(0, at)
    const rest = source.slice(at)
    const leading = empty ? (table && first && lines[first - 1].text.trim() ? eol : '') : eol.repeat(table && line.text.trim() ? 2 : 1)
    const trailing = table && lines[last + 1]?.text.trim() ? eol : ''
    const block = (table ? ['| 列一 | 列二 |','| --- | --- |','|     |     |'] : ['```','','```']).join(eol)
    const caret = at + leading.length + (table ? 2 : 3 + eol.length)
    return { content: before + leading + block + trailing + rest,
      selectionStart: caret, selectionEnd: caret + (table ? 2 : 0) }
  }

  const rows = slice.map(line => {
    const text = stripTrailingCR(line.text)
    const indent = /^[ \t]*/.exec(text)![0]
    const body = text.slice(indent.length)
    return { line, indent, body, list: matchListPrefix(body), quote: /^>[ \t]?/.exec(body)?.[0] }
  })
  const active = rows.filter(row => row.body || start === end)
  if (!active.length) return null
  const remove = active.every(row => kind === 'quote' ? !!row.quote : row.list?.kind === kind)
  const counters = new Map<number, number>()
  const edits: LineEdit[] = []
  for (const {line, indent, body, list, quote} of rows) {
    if (!body && start !== end) { counters.clear(); continue }
    const offset = line.start + indent.length
    if (kind === 'indent') {
      edits.push({ start: line.start, removed: 0, inserted: INDENT_UNIT })
    } else if (kind === 'quote') {
      if (remove || !quote) edits.push({ start: offset, removed: quote?.length ?? 0, inserted: remove ? '' : '> ' })
    } else {
      const depth = indent.length
      for (const level of counters.keys()) if (level > depth) counters.delete(level)
      const number = (counters.get(depth) ?? 0) + 1
      counters.set(depth, number)
      if (!remove && kind === 'task' && list?.kind === 'task') continue
      const inserted = remove ? '' : kind === 'ordered' ? number + '. ' : kind === 'task' ? '- [ ] ' : '- '
      edits.push({ start: offset, removed: list?.prefixLength ?? 0, inserted })
    }
  }
  if (!edits.length) return null
  return { content: applyEdits(source, edits), selectionStart: mapPosition(start, edits), selectionEnd: mapPosition(end, edits) }
}

export interface TextEditResult {
  content: string
  selectionStart: number
  selectionEnd: number
}

/** 最小差异区间：用 inserted 替换原文中 [start, end) 的子串即可得到目标文本 */
export interface MinimalTextDiff {
  start: number
  end: number
  inserted: string
}

function isHighSurrogate(code: number): boolean {
  return code >= 0xd800 && code <= 0xdbff
}

/**
 * 计算 before → after 的最小替换区间（最长公共前后缀）。
 * 边界会避开 UTF-16 代理项对中间，防止拆开 emoji 等增补平面字符。
 */
export function computeMinimalDiff(before: string, after: string): MinimalTextDiff {
  const maxPrefix = Math.min(before.length, after.length)
  let prefix = 0
  while (prefix < maxPrefix && before.charCodeAt(prefix) === after.charCodeAt(prefix)) {
    prefix += 1
  }
  if (
    prefix > 0 &&
    prefix < before.length &&
    prefix < after.length &&
    isHighSurrogate(before.charCodeAt(prefix - 1))
  ) {
    prefix -= 1
  }

  let suffix = 0
  while (
    suffix < before.length - prefix &&
    suffix < after.length - prefix &&
    before.charCodeAt(before.length - 1 - suffix) ===
      after.charCodeAt(after.length - 1 - suffix)
  ) {
    suffix += 1
  }
  const boundary = before.length - suffix
  if (
    suffix > 0 &&
    boundary > 0 &&
    boundary < before.length &&
    isHighSurrogate(before.charCodeAt(boundary - 1))
  ) {
    // 边界落在高、低代理项之间：右移一位把完整代理项对纳入替换区间
    suffix -= 1
  }

  return {
    start: prefix,
    end: before.length - suffix,
    inserted: after.slice(prefix, after.length - suffix),
  }
}

/** 缩进单位：2 个空格 */
const INDENT_UNIT = '  '

interface LineInfo {
  start: number
  end: number
  text: string
}

interface LineEdit {
  start: number
  removed: number
  inserted: string
}

function isValidRange(source: string, start: number, end: number): boolean {
  return (
    Number.isInteger(start) &&
    Number.isInteger(end) &&
    start >= 0 &&
    end >= start &&
    end <= source.length
  )
}

function splitLines(source: string): LineInfo[] {
  const lines: LineInfo[] = []
  let start = 0
  for (let index = 0; index <= source.length; index += 1) {
    if (index === source.length || source[index] === '\n') {
      lines.push({ start, end: index, text: source.slice(start, index) })
      start = index + 1
    }
  }
  return lines
}

function stripTrailingCR(text: string): string {
  return text.endsWith('\r') ? text.slice(0, -1) : text
}

/** 定位偏移所在的行：换行符位置归属于它结束的那一行，文末归属于最后一行 */
function lineIndexAtOffset(lines: LineInfo[], offset: number): number {
  let low = 0
  let high = lines.length - 1
  while (low < high) {
    const mid = (low + high) >> 1
    if (offset <= lines[mid].end) {
      high = mid
    } else {
      low = mid + 1
    }
  }
  return low
}

/**
 * 计算每一行是否位于围栏代码块内（包含开、闭围栏所在行）。
 * 支持 ``` 与 ~~~ 围栏、0–3 个前导空格与未闭合围栏（延伸到文末）。
 */
function computeFenceMask(lines: LineInfo[]): boolean[] {
  const mask = new Array<boolean>(lines.length).fill(false)
  let fenceChar: string | null = null
  let fenceLength = 0
  let closingPattern: RegExp | null = null

  for (let index = 0; index < lines.length; index += 1) {
    const text = stripTrailingCR(lines[index].text)
    if (fenceChar === null) {
      const match = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(text)
      if (!match) continue
      const fence = match[1]
      const rest = match[2]
      // 反引号围栏的 info string 不能再包含反引号（否则是行内代码）
      if (fence[0] === '`' && rest.includes('`')) continue
      fenceChar = fence[0]
      fenceLength = fence.length
      closingPattern = new RegExp(`^ {0,3}${fenceChar}{${fenceLength},}[ \\t]*$`)
      mask[index] = true
      continue
    }

    mask[index] = true
    if (closingPattern && closingPattern.test(text)) {
      fenceChar = null
      fenceLength = 0
      closingPattern = null
    }
  }

  return mask
}

/** 偏移是否位于围栏代码块内（含围栏行） */
export function isInsideFencedCode(source: string, offset: number): boolean {
  if (!Number.isFinite(offset)) return false
  const clamped = Math.min(Math.max(Math.trunc(offset), 0), source.length)
  const lines = splitLines(source)
  const mask = computeFenceMask(lines)
  return mask[lineIndexAtOffset(lines, clamped)] === true
}

function selectionTouchesFence(source: string, start: number, end: number): boolean {
  if (isInsideFencedCode(source, start)) return true
  if (end > start && isInsideFencedCode(source, end - 1)) return true
  return false
}

function applyEdits(source: string, edits: LineEdit[]): string {
  const chunks: string[] = []
  let from = 0
  for (const edit of edits) {
    chunks.push(source.slice(from, edit.start), edit.inserted)
    from = edit.start + edit.removed
  }
  chunks.push(source.slice(from))
  return chunks.join('')
}

/** 把旧文本中的偏移映射到应用 edits（按 start 升序）之后的位置 */
function mapPosition(position: number, edits: LineEdit[]): number {
  let shift = 0
  for (const edit of edits) {
    if (position < edit.start) break
    if (position < edit.start + edit.removed) {
      // 落在被删除 / 替换的前缀内部：对齐到该行修改后的行首
      return edit.start + shift
    }
    shift += edit.inserted.length - edit.removed
  }
  return position + shift
}

function countRunBackward(source: string, position: number, char: string): number {
  let count = 0
  while (position - 1 - count >= 0 && source[position - 1 - count] === char) count += 1
  return count
}

function countRunForward(source: string, position: number, char: string): number {
  let count = 0
  while (position + count < source.length && source[position + count] === char) count += 1
  return count
}

function leadingRunOf(text: string, char: string): number {
  let count = 0
  while (count < text.length && text[count] === char) count += 1
  return count
}

function trailingRunOf(text: string, char: string): number {
  let count = 0
  while (count < text.length && text[text.length - 1 - count] === char) count += 1
  return count
}

/**
 * 切换行内标记（加粗 `**`、斜体 `*`、行内代码 `` ` ``）。
 *
 * - 非空选区：正好包含 `标记…标记` 或紧邻两侧标记 → 移除；否则用标记包裹选区；
 * - 空选区：正好位于一对标记之间 → 移除；否则插入 `标记标记` 并把光标放在中间；
 * - 斜体与加粗共用星号时按星号连串的奇偶避免把 `**加粗**` 误判为斜体。
 */
export function toggleInlineMark(
  source: string,
  start: number,
  end: number,
  mark: string,
): TextEditResult | null {
  if (!mark || !isValidRange(source, start, end)) return null
  if (selectionTouchesFence(source, start, end)) return null
  if (mark === '`' && source.slice(start, end).includes('\n')) return null

  const length = mark.length

  if (start === end) {
    if (
      start >= length &&
      start + length <= source.length &&
      source.slice(start - length, start) === mark &&
      source.slice(start, start + length) === mark
    ) {
      return {
        content: source.slice(0, start - length) + source.slice(start + length),
        selectionStart: start - length,
        selectionEnd: start - length,
      }
    }
    return {
      content: source.slice(0, start) + mark + mark + source.slice(start),
      selectionStart: start + length,
      selectionEnd: start + length,
    }
  }

  const selected = source.slice(start, end)

  // 1. 选区正好包含一对标记，例如选中了 `**文字**`
  if (
    end - start >= 2 * length &&
    source.slice(start, start + length) === mark &&
    source.slice(end - length, end) === mark
  ) {
    const canUnwrap =
      mark !== '*' ||
      (leadingRunOf(selected, '*') % 2 === 1 && trailingRunOf(selected, '*') % 2 === 1)
    if (canUnwrap) {
      return {
        content:
          source.slice(0, start) + source.slice(start + length, end - length) + source.slice(end),
        selectionStart: start,
        selectionEnd: end - 2 * length,
      }
    }
  }

  // 2. 选区紧邻两侧的标记，例如在 `**文字**` 中选中 `文字`
  const hasLeft = start >= length && source.slice(start - length, start) === mark
  const hasRight = end + length <= source.length && source.slice(end, end + length) === mark
  if (hasLeft && hasRight) {
    let canUnwrap = true
    if (mark === '*') {
      // 两侧都是偶数颗星（如 `**`）说明是加粗标记，斜体应包裹而不是拆掉一颗星
      const beforeRun = countRunBackward(source, start, '*')
      const afterRun = countRunForward(source, end, '*')
      canUnwrap = beforeRun % 2 === 1 && afterRun % 2 === 1
    }
    if (canUnwrap) {
      return {
        content:
          source.slice(0, start - length) +
          source.slice(start, end) +
          source.slice(end + length),
        selectionStart: start - length,
        selectionEnd: end - length,
      }
    }
  }

  // 3. 用标记包裹选区
  return {
    content: source.slice(0, start) + mark + selected + mark + source.slice(end),
    selectionStart: start + length,
    selectionEnd: end + length,
  }
}

export function toggleBold(source: string, start: number, end: number): TextEditResult | null {
  return toggleInlineMark(source, start, end, '**')
}

export function toggleItalic(source: string, start: number, end: number): TextEditResult | null {
  return toggleInlineMark(source, start, end, '*')
}

export function toggleInlineCode(
  source: string,
  start: number,
  end: number,
): TextEditResult | null {
  return toggleInlineMark(source, start, end, '`')
}

/** 插入链接：有选区生成 `[选区]()` 并把光标置于 `()` 内；无选区生成 `[]()` 并把光标置于 `[]` 内 */
export function insertLink(source: string, start: number, end: number): TextEditResult | null {
  if (!isValidRange(source, start, end)) return null
  if (selectionTouchesFence(source, start, end)) return null

  if (start === end) {
    return {
      content: source.slice(0, start) + '[]()' + source.slice(end),
      selectionStart: start + 1,
      selectionEnd: start + 1,
    }
  }

  const selected = source.slice(start, end)
  return {
    content: source.slice(0, start) + '[' + selected + ']()' + source.slice(end),
    selectionStart: start + selected.length + 3,
    selectionEnd: start + selected.length + 3,
  }
}

export function insertFormula(source: string, start: number, end: number, display: boolean): TextEditResult | null {
  if (!isValidRange(source, start, end) || selectionTouchesFence(source, start, end)) return null
  const selected = source.slice(start, end)
  if (!display && /[\r\n]/.test(selected)) return null
  const body = selected.trim() || 'E=mc^2'
  const eol = source.includes('\r\n') ? '\r\n' : '\n'
  const before = source.slice(0, start)
  const after = source.slice(end)
  const opening = display ? (before && !before.endsWith('\n') ? eol : '') + '$$' + eol : '$'
  const closing = display ? eol + '$$' + (after && !/^\r?\n/.test(after) ? eol : '') : '$'
  const position = start + opening.length
  return {
    content: before + opening + body + closing + after,
    selectionStart: position,
    selectionEnd: position + body.length,
  }
}

function headingPrefix(level: number): string {
  return `${'#'.repeat(level)} `
}

/**
 * 切换标题级别（1–6）。
 *
 * 对当前行或选区覆盖的每一行：
 * - 行首已有 `#{旧级别} `：同级 → 移除前缀；不同级 → 替换为新级别；
 * - 没有标题前缀 → 在行首添加 `#{级别} `；
 * - 选区中的空行跳过；无选区（光标）时当前行为空也会加前缀。
 */
export function toggleHeading(
  source: string,
  start: number,
  end: number,
  level: number,
): TextEditResult | null {
  if (!isValidRange(source, start, end)) return null
  if (!Number.isInteger(level) || level < 1 || level > 6) return null

  const lines = splitLines(source)
  const fenceMask = computeFenceMask(lines)
  const first = lineIndexAtOffset(lines, start)
  const last = start === end ? first : lineIndexAtOffset(lines, end - 1)
  const singleCursor = start === end
  const prefix = headingPrefix(level)
  const edits: LineEdit[] = []

  for (let index = first; index <= last; index += 1) {
    if (fenceMask[index]) continue
    const line = lines[index]
    const isBlank = line.text.trim() === ''
    if (isBlank && !singleCursor) continue

    const text = stripTrailingCR(line.text)
    const match = /^(#{1,6})(?:[ \t]+|$)/.exec(text)
    const oldLevel = match ? match[1].length : 0
    const oldPrefixLength = match ? match[0].length : 0

    if (oldLevel === level) {
      edits.push({ start: line.start, removed: oldPrefixLength, inserted: '' })
    } else if (oldLevel > 0) {
      edits.push({ start: line.start, removed: oldPrefixLength, inserted: prefix })
    } else {
      edits.push({ start: line.start, removed: 0, inserted: prefix })
    }
  }

  if (edits.length === 0) return null

  return {
    content: applyEdits(source, edits),
    selectionStart: mapPosition(start, edits),
    selectionEnd: mapPosition(end, edits),
  }
}

interface ListPrefix {
  prefixLength: number
  nextPrefix: string
  kind: 'bullet' | 'task' | 'ordered'
}

function matchListPrefix(text: string): ListPrefix | null {
  const task = /^([ \t]*)([-*+])[ \t]+(\[[ xX]\])(?:[ \t]+|$)/.exec(text)
  if (task) {
    // 任务列表续行固定输出未勾选标记，保留缩进
    return { prefixLength: task[0].length, nextPrefix: `${task[1]}- [ ] `, kind: 'task' }
  }

  const ordered = /^([ \t]*)(\d+)([.)])([ \t]+)/.exec(text)
  if (ordered) {
    const nextNumber = Number.parseInt(ordered[2], 10) + 1
    return {
      prefixLength: ordered[0].length,
      nextPrefix: `${ordered[1]}${nextNumber}${ordered[3]}${ordered[4]}`,
      kind: 'ordered',
    }
  }

  const bullet = /^([ \t]*)([-*+])([ \t]+)/.exec(text)
  if (bullet) {
    return { prefixLength: bullet[0].length, nextPrefix: bullet[0], kind: 'bullet' }
  }

  return null
}

/**
 * 列表项中按 Enter 续行（空选区）：
 * - 当前列表项内容非空 → 在光标处换行并插入下一项前缀（有序数字 +1，任务列表输出未勾选）；
 * - 当前列表项内容为空 → 移除该行前缀退出列表，光标停在行首；
 * - 非列表行、非空选区、围栏代码块内 → 返回 null。
 */
export function continueListOnEnter(
  source: string,
  start: number,
  end: number,
): TextEditResult | null {
  if (!isValidRange(source, start, end) || start !== end) return null
  if (isInsideFencedCode(source, start)) return null

  const lines = splitLines(source)
  const index = lineIndexAtOffset(lines, start)
  const line = lines[index]
  const text = stripTrailingCR(line.text)
  const prefix = matchListPrefix(text)
  if (!prefix) return null

  const rest = text.slice(prefix.prefixLength)
  if (rest.trim() === '') {
    return {
      content: source.slice(0, line.start) + source.slice(line.start + prefix.prefixLength),
      selectionStart: line.start,
      selectionEnd: line.start,
    }
  }

  const inserted = `\n${prefix.nextPrefix}`
  return {
    content: source.slice(0, start) + inserted + source.slice(start),
    selectionStart: start + inserted.length,
    selectionEnd: start + inserted.length,
  }
}

/**
 * Tab / Shift+Tab 缩进与反缩进。
 *
 * 缩进（outdent = false）：
 * - 无跨行选区：在光标处插入 2 个空格；有选区则用 2 个空格替换选区文字，光标落在空格之后；
 * - 跨行选区：选区覆盖的每个非空行行首加 2 个空格，选区继续覆盖这些行。
 * 反缩进（outdent = true）：
 * - 对当前行或选区覆盖的每一行，行首移除最多 2 个空格，或移除 1 个制表符；无缩进的行不处理。
 * - 没有任何可修改的行时返回 null。
 */
export function indentSelection(
  source: string,
  start: number,
  end: number,
  outdent: boolean,
): TextEditResult | null {
  if (!isValidRange(source, start, end)) return null
  const lines = splitLines(source)

  if (!outdent) {
    if (start === end || !source.slice(start, end).includes('\n')) {
      return {
        content: source.slice(0, start) + INDENT_UNIT + source.slice(end),
        selectionStart: start + INDENT_UNIT.length,
        selectionEnd: start + INDENT_UNIT.length,
      }
    }

    const first = lineIndexAtOffset(lines, start)
    const last = lineIndexAtOffset(lines, end - 1)
    const edits: LineEdit[] = []
    for (let index = first; index <= last; index += 1) {
      if (lines[index].text.trim() === '') continue
      edits.push({ start: lines[index].start, removed: 0, inserted: INDENT_UNIT })
    }
    if (edits.length === 0) return null

    return {
      content: applyEdits(source, edits),
      selectionStart: mapPosition(start, edits),
      selectionEnd: mapPosition(end, edits),
    }
  }

  const first = lineIndexAtOffset(lines, start)
  const last = start === end ? first : lineIndexAtOffset(lines, end - 1)
  const edits: LineEdit[] = []
  for (let index = first; index <= last; index += 1) {
    const line = lines[index]
    if (line.text.startsWith('\t')) {
      edits.push({ start: line.start, removed: 1, inserted: '' })
      continue
    }
    const spaces = /^ +/.exec(line.text)
    if (spaces) {
      edits.push({ start: line.start, removed: Math.min(2, spaces[0].length), inserted: '' })
    }
  }
  if (edits.length === 0) return null

  const mappedStart = mapPosition(start, edits)
  const mappedEnd = mapPosition(end, edits)
  return {
    content: applyEdits(source, edits),
    selectionStart: Math.min(mappedStart, mappedEnd),
    selectionEnd: Math.max(mappedStart, mappedEnd),
  }
}
