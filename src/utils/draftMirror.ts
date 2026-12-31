export interface DraftMirror {
  version: 1
  pointId: string
  noteId: string | null
  title: string
  content: string
  ts: number
}

export interface NewDraftMirror extends Omit<DraftMirror, 'version' | 'noteId'> {
  version: 2
  kind: 'new'
  createId: string
}

export const NEW_DRAFT_PREFIX = 'kgn:notes:new-draft:'

export function writeNewDraft(value: NewDraftMirror): boolean {
  try {
    const storage = getStorage()
    if (!storage) return false
    storage.setItem(NEW_DRAFT_PREFIX + value.createId, JSON.stringify(value))
    return true
  } catch { return false }
}

export function removeNewDraft(id: string) {
  try { getStorage()?.removeItem(NEW_DRAFT_PREFIX + id) } catch { /* 本机存储不可用 */ }
}

export function readNewDrafts(): NewDraftMirror[] {
  const result: NewDraftMirror[] = []
  try {
    const storage = getStorage()
    if (!storage) return []
    for (let index = 0; index < storage.length; index++) {
      const key = storage.key(index)
      if (!key?.startsWith(NEW_DRAFT_PREFIX)) continue
      try {
        const item = JSON.parse(storage.getItem(key) || 'null')
        if (item?.kind === 'new' && item.version === 2 && typeof item.createId === 'string' &&
            key === NEW_DRAFT_PREFIX + item.createId && typeof item.pointId === 'string' &&
            typeof item.title === 'string' && typeof item.content === 'string' && Number.isFinite(item.ts)) {
          result.push(item)
        }
      } catch { /* 单条损坏不能遮蔽其他草稿 */ }
    }
  } catch { /* 存储禁用 */ }
  return result.sort((a, b) => b.ts - a.ts)
}

export const DRAFT_MIRROR_KEY = 'kgn:notes:draft-mirror'

type MinimalStorage = Storage

function getStorage(): MinimalStorage | null {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      return window.localStorage
    }
  } catch {
    return null
  }
  return null
}

export function clearDraftMirror(): void {
  try {
    getStorage()?.removeItem(DRAFT_MIRROR_KEY)
  } catch {
    // localStorage 不可用 / 配额异常时静默忽略，绝不影响编辑与保存
  }
}

function isValidMirror(value: unknown): value is DraftMirror {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false
  const item = value as Record<string, unknown>
  return (
    item.version === 1 &&
    typeof item.pointId === 'string' &&
    (item.noteId === null || typeof item.noteId === 'string') &&
    typeof item.title === 'string' &&
    typeof item.content === 'string' &&
    typeof item.ts === 'number' &&
    Number.isFinite(item.ts)
  )
}

export function readDraftMirror(): DraftMirror | null {
  try {
    const raw = getStorage()?.getItem(DRAFT_MIRROR_KEY)
    if (!raw) return null
    let parsed: unknown
    try {
      parsed = JSON.parse(raw)
    } catch {
      clearDraftMirror()
      return null
    }
    if (!isValidMirror(parsed)) {
      clearDraftMirror()
      return null
    }
    return {
      version: 1,
      pointId: parsed.pointId,
      noteId: parsed.noteId,
      title: parsed.title,
      content: parsed.content,
      ts: parsed.ts,
    }
  } catch {
    return null
  }
}

export function writeDraftMirror(value: DraftMirror): boolean {
  try {
    const storage = getStorage()
    if (!storage) return false
    storage.setItem(
      DRAFT_MIRROR_KEY,
      JSON.stringify({
        version: 1,
        pointId: value.pointId,
        noteId: value.noteId,
        title: value.title,
        content: value.content,
        ts: value.ts,
      }),
    )
    return true
  } catch {
    return false
  }
}
