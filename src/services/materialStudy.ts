import { invokeCommand as call } from './tauri'

export type StudyQuery = {
  mode: 'qa' | 'summary' | 'quiz'
  scope: { course: string } | { files: { id: string; course_id: string }[] }
  question: string
}
export type StudySource = {
  id: string
  course_id: string
  name: string
  kind: string
  ocr: boolean
  locator: string
  excerpt: string
}
export type StudyPreview = {
  sources: StudySource[]
  destination: string | null
  token: string | null
  problem: string | null
}
export type Paragraph = { text: string; sources: number[] }
export interface StructureDraft {
  id: string
  course_id: string
  original_description: string
  description: string | null
  nodes: { title: string; locator: string; parent: number | null; merge: string | null }[]
}

export const materialStudy = {
  apply: (draft: StructureDraft) =>
    call<{ created: number; reused: number }>('apply_material_structure', { draft }),
  preview: (input: StudyQuery) => call<StudyPreview>('preview_material_study', { input }),
  generate: (input: StudyQuery, token: string, authorized: boolean, jobId: string) =>
    call<Paragraph[]>('generate_material_study', { input, token, authorized, jobId }),
  cancel: (jobId: string) => call<void>('cancel_material_job', { jobId }),
  ocrText: (id: string, page: number) =>
    call<string | null>('get_material_ocr', { id, page }),
  recognize: (jobId: string, id: string, page: number, language: string,
    image: { width: number; height: number; pixels: string }) =>
    call<string>('recognize_material_page', { jobId, id, page, language, ...image }),
}
