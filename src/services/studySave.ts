import { invokeCommand as call } from './tauri'
import type { Paragraph, StudySource } from './materialStudy'

export interface SavePoint {
  id: string
  course_id: string
  parent_id: string | null
  path: string
  title: string
}
export interface SaveContext {
  parts: Paragraph[]
  sources: StudySource[]
  scope_label: string
  courses: { id: string; name: string }[]
  points: SavePoint[]
  linked: Record<string, string[]>
}
export type SaveNote = { id: string; title: string; first: string; updated_at: string }
export type SaveTarget =
  | { kind: 'create_point'; name: string; parent_id: string | null; description: string; title: string }
  | { kind: 'create_note'; point_id: string; title: string }
  | { kind: 'append_note'; point_id: string; note_id: string; heading: string }
export interface StudySaveDraft {
  result_id: string
  course_id: string
  target: SaveTarget
  parts: (Paragraph & { index: number })[]
  reference_only: string[]
}
export interface WritePreview {
  preview_id?: string
  path: string
  title: string
  before: string
  content: string
  links: {
    id: string
    name: string
    action: 'keep' | 'add' | 'only' | 'cross' | 'limit'
    locator: string | null
    end_locator: string | null
  }[]
}
export interface SaveReceipt {
  course_id: string
  point_id: string
  note_id: string
  created_point: boolean
  appended: boolean
  linked: number
  retained: number
  index_pending: boolean
}
export const studySave = {
  context: (resultId: string) => call<SaveContext>('study_save_context', { resultId }),
  notes: (pointId: string) => call<SaveNote[]>('study_save_notes', { pointId }),
  preview: (draft: StudySaveDraft) => call<WritePreview>('preview_study_knowledge_save', { draft }),
  apply: (previewId: string) => call<SaveReceipt>('apply_study_knowledge_save', { previewId, confirm: true }),
  receipt: (previewId: string) => call<SaveReceipt | null>('study_save_receipt', { previewId }),
  release: (previewId: string) => call<void>('release_study_save', { previewId }).catch(() => {}),
}
