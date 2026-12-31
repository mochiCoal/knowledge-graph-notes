import type { Entry, Ranges, Version } from '@/services/pdfOutline'
import { chapterIndexAt, type PdfChapter } from './pdfReading'

export const labels = ['', '', '简略', '标准', '详细']
export const rangeText = (ranges: Ranges) =>
  ranges.map(([a, b]) => (a === b ? String(a) : a + '–' + b)).join('、') || '无'
export const partial = (v: Version, total: number) =>
  v.coverage.missing.length > 0 || v.coverage.visited < total

export function activeIndex(rows: PdfChapter[], page: number, last: number) {
  return rows[last]?.page === page ? last : chapterIndexAt(rows, page)
}

export function visibleTree(
  rows: PdfChapter[],
  collapsed: Set<number>,
  search: string,
  active: number,
) {
  const q = search.trim().toLowerCase(),
    parents: number[] = [],
    stack: number[] = [],
    hits = new Set<number>()
  rows.forEach((e, i) => {
    while (stack.length && rows[stack[stack.length - 1]].depth >= e.depth) stack.pop()
    parents.push(stack[stack.length - 1] ?? -1)
    stack.push(i)
    if (q && e.title.toLowerCase().includes(q)) hits.add(i)
  })
  if (q) for (let i = rows.length - 1; i >= 0; i--) if (hits.has(i)) hits.add(parents[i])
  const visible = new Set<number>()
  rows.forEach((_, i) => {
    const p = parents[i]
    if (q ? hits.has(i) : p < 0 || (visible.has(p) && !collapsed.has(p))) visible.add(i)
  })
  let current = active
  while (current >= 0 && !visible.has(current)) current = parents[current] ?? -1
  return { current, indices: [...visible] }
}

export function checkVersion(v: Version, total: number) {
  const rows = v.entries
  if (rows.length < 1 || rows.length > 5000) return '目录须有 1–5000 项'
  const ids = new Set<string>()
  for (const [i, e] of rows.entries()) {
    const at = '第 ' + (i + 1) + ' 项'
    if (!e.title.trim() || [...e.title.trim()].length > 200 || /\p{Cc}/u.test(e.title))
      return at + '请输入 1–200 字的单行标题'
    if (!Number.isInteger(e.page) || e.page < 1 || e.page > total) return at + '的 PDF 页码越界'
    if (i && e.page < rows[i - 1].page) return at + '早于上一项，请调整位置或删除冲突条目'
    if (
      !Number.isInteger(e.depth) ||
      e.depth < 0 ||
      e.depth >= v.levels ||
      e.depth > (i ? rows[i - 1].depth + 1 : 0)
    )
      return at + '的层级跳跃或超过档位'
    if (!e.id || ids.has(e.id) || (e.origin === 'manual' && !e.edited)) return at + '的来源无效'
    ids.add(e.id)
  }
  return ''
}

export function subtreeEnd(rows: Entry[], i: number) {
  let end = i + 1
  while (end < rows.length && rows[end].depth > rows[i].depth) end++
  return end
}
export type Edit = 'sibling' | 'child' | 'promote' | 'demote' | 'remove' | 'branch'
export function editTree(v: Version, i: number, action: Edit, page: number) {
  const rows = v.entries
  if (action === 'sibling' || action === 'child') {
    if (rows.length >= 5000) return
    const depth = rows.length ? rows[i].depth + Number(action === 'child') : 0
    if (depth >= v.levels) return
    const at = rows.length ? subtreeEnd(rows, i) : 0
    rows.splice(at, 0, {
      id: crypto.randomUUID(),
      title: '',
      depth,
      page,
      origin: 'manual',
      edited: true,
      reviewed: true,
    })
    return at
  }
  const end = subtreeEnd(rows, i)
  if (action === 'branch') {
    rows.splice(i, end - i)
    return
  }
  const step = action === 'demote' ? 1 : -1
  const branch = rows.slice(action === 'remove' ? i + 1 : i, end)
  if (branch.some((e) => e.depth + step >= v.levels || e.depth + step < 0)) return
  if (action === 'demote' && (!i || rows[i - 1].depth < rows[i].depth)) return
  for (const e of branch) {
    e.depth += step
    e.edited = true
  }
  if (action === 'remove') rows.splice(i, 1)
}

export function changeSummary(old: Entry[], next: Entry[]) {
  const keys = new Map<string, number>()
  const key = (e: Entry) => JSON.stringify([e.title, e.page, e.depth])
  for (const e of next) keys.set(key(e), (keys.get(key(e)) || 0) + 1)
  let removed = 0,
    manual = 0
  for (const e of old) {
    const k = key(e),
      remaining = keys.get(k) || 0
    if (remaining) keys.set(k, remaining - 1)
    else {
      removed++
      if (e.edited) manual++
    }
  }
  return { removed, manual, added: next.length - old.length + removed }
}
