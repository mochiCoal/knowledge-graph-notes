export interface NoteChoice {
  noteId: string
  title: string
}

export type NoteTargetResolution =
  | { kind: 'exact'; noteId: string }
  | { kind: 'single'; noteId: string; title: string }
  | { kind: 'choose'; choices: NoteChoice[] }
  | { kind: 'empty' }
  | { kind: 'stale' }

export const NOTE_SOURCE_STALE_MESSAGE = '来源笔记已失效或已被删除，已保留当前阅读位置'

const UNTITLED_NOTE = '未命名笔记'

function displayTitle(title: string): string {
  return title.trim() || UNTITLED_NOTE
}

export function noteChoices(rows: readonly (readonly [string, string])[]): NoteChoice[] {
  const groups = new Map<string, string[]>()
  for (const [id, raw] of rows) {
    const title = displayTitle(raw)
    const ids = groups.get(title) ?? []
    ids.push(id)
    groups.set(title, ids)
  }
  return rows.map(([noteId, raw]) => {
    const title = displayTitle(raw)
    const group = groups.get(title)!
    if (group.length === 1) return { noteId, title }
    let size = 6
    while (size < noteId.length && group.some(id => id !== noteId && id.startsWith(noteId.slice(0, size)))) size++
    return { noteId, title: title + ' · ' + noteId.slice(0, size) }
  })
}

/** 解析知识点下的笔记列表：已知笔记编号时精确匹配，仅有知识点时按数量决定。 */
export function resolveNoteTarget(
  notes: readonly (readonly [string, string])[],
  requestedNoteId?: string | null,
): NoteTargetResolution {
  const requested = requestedNoteId?.trim() ?? ''
  if (requested) {
    const found = notes.find(([id]) => id === requested)
    return found ? { kind: 'exact', noteId: found[0] } : { kind: 'stale' }
  }
  if (notes.length === 0) return { kind: 'empty' }
  if (notes.length === 1) {
    const [noteId, title] = notes[0]
    return { kind: 'single', noteId, title: displayTitle(title) }
  }
  return {
    kind: 'choose',
    choices: noteChoices(notes),
  }
}

export function normalizeNoteRouteExtras(
  extras?: Record<string, string | undefined> | null,
): Record<string, string> {
  const result: Record<string, string> = {}
  for (const [key, value] of Object.entries(extras ?? {})) {
    if (key === 'point' || key === 'note') continue
    if (typeof value === 'string' && value.trim()) result[key] = value
  }
  return result
}

export function noteRouteExtras(query: Record<string, unknown>): Record<string, string> {
  const extras: Record<string, string> = {}
  for (const key of ['fromReview', 'from', 'fromNote']) {
    const value = query[key]
    if (typeof value === 'string' && value.trim()) extras[key] = value
  }
  return extras
}

export function buildNoteRoute(
  pointId: string,
  noteId?: string | null,
  extras?: Record<string, string | undefined> | null,
) {
  const query = normalizeNoteRouteExtras(extras)
  query.point = pointId
  if (noteId?.trim()) query.note = noteId.trim()
  return { name: 'notes' as const, query }
}
