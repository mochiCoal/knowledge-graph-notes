import { reactive } from 'vue'
import { useRouter, type RouteLocationRaw } from 'vue-router'
import { notesApi } from '@/services/notes'
import {
  NOTE_SOURCE_STALE_MESSAGE,
  buildNoteRoute,
  normalizeNoteRouteExtras,
  resolveNoteTarget,
  type NoteChoice,
} from '@/utils/noteNavigation'

export interface PendingNoteChoice {
  pointId: string
  choices: NoteChoice[]
  extras: Record<string, string>
}

export interface NoteNavigationState {
  busy: boolean
  notice: string | null
  pending: PendingNoteChoice | null
}

export function createNoteNavigationState(): NoteNavigationState {
  return { busy: false, notice: null, pending: null }
}

export interface NoteNavigationDeps {
  listPointNotes: (pointId: string) => Promise<[string, string][]>
  navigate: (to: RouteLocationRaw) => unknown
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function createNoteNavigator(
  deps: NoteNavigationDeps,
  state: NoteNavigationState = createNoteNavigationState(),
) {
  let request = 0

  async function open(
    pointId: string,
    noteId?: string | null,
    extras?: Record<string, string | undefined> | null,
  ): Promise<boolean> {
    const point = pointId.trim()
    if (!point) {
      state.notice = '缺少知识点信息，无法定位笔记'
      return false
    }
    const normalizedExtras = normalizeNoteRouteExtras(extras)
    const current = ++request
    state.busy = true
    state.notice = null
    state.pending = null
    try {
      const notes = await deps.listPointNotes(point)
      if (current !== request) return false
      const target = resolveNoteTarget(notes, noteId)
      if (target.kind === 'stale') {
        state.notice = NOTE_SOURCE_STALE_MESSAGE
        return false
      }
      if (target.kind === 'choose') {
        state.pending = { pointId: point, choices: target.choices, extras: normalizedExtras }
        return false
      }
      if (target.kind === 'empty') {
        await deps.navigate(buildNoteRoute(point, null, normalizedExtras))
        return true
      }
      await deps.navigate(buildNoteRoute(point, target.noteId, normalizedExtras))
      return true
    } catch (error) {
      if (current === request) {
        state.notice = `无法打开笔记：${errorText(error)}`
      }
      return false
    } finally {
      if (current === request) state.busy = false
    }
  }

  function presentChoices(
    pointId: string,
    choices: readonly NoteChoice[],
    extras?: Record<string, string | undefined> | null,
  ): void {
    const point = pointId.trim()
    if (!point || choices.length === 0) return
    state.notice = null
    state.pending = {
      pointId: point,
      choices: [...choices],
      extras: normalizeNoteRouteExtras(extras),
    }
  }

  async function chooseNote(noteId: string): Promise<boolean> {
    const pending = state.pending
    if (!pending || !pending.choices.some((choice) => choice.noteId === noteId)) return false
    state.pending = null
    try {
      await deps.navigate(buildNoteRoute(pending.pointId, noteId, pending.extras))
      return true
    } catch (error) {
      state.notice = `无法打开笔记：${errorText(error)}`
      return false
    }
  }

  function cancelChoices(): void {
    state.pending = null
  }

  function notifyStale(message: string = NOTE_SOURCE_STALE_MESSAGE): void {
    state.notice = message
  }

  function notifyError(message: string): void {
    state.notice = message
  }

  function dismissNotice(): void {
    state.notice = null
  }

  return {
    state,
    open,
    presentChoices,
    chooseNote,
    cancelChoices,
    notifyStale,
    notifyError,
    dismissNotice,
  }
}

const sharedState = reactive<NoteNavigationState>(createNoteNavigationState())
const navigators = new WeakMap<object, ReturnType<typeof createNoteNavigator>>()

export function useNoteNavigation() {
  const router = useRouter()
  const key = router as object
  let navigator = navigators.get(key)
  if (!navigator) {
    navigator = createNoteNavigator(
      {
        listPointNotes: (pointId) => notesApi.listPointNotes(pointId),
        navigate: (to) => router.push(to),
      },
      sharedState,
    )
    navigators.set(key, navigator)
  }
  return navigator
}
