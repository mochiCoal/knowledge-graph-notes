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
  title: string
  selection: 'match' | 'sample' | 'full'
}
export interface Capacity {
  window: number
  configured: number | null
  observed: number | null
  local: boolean
  options: { pricing?: { currency: string; input_micros: number; output_micros: number } | null }
}
export type StudyPreview = {
  capacity?: Capacity | null
  estimated_input?: number
  reserved_output?: number
  cost?: number | null
  total_files: number
  searchable_files: number
  covered_files: number
  omitted_files: { id: string; reason: 'no_text' | 'no_match' | 'sample' | 'budget' | 'duplicate' }[]
  context_limited: boolean
  focus_missed: boolean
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

export interface FullInput {
  query: StudyQuery
  partial: boolean
  per_step: boolean
  question_count: number
  batch_limit: number | null
}
export interface StudyStatus {
  id: string
  done: number
  total: number
  reads: number
  chars: number
  sent: number
  reported: number
  input: number
  output: number
  unknown: boolean
  busy: boolean
  remaining: number
  estimate_input: number
  estimate_output: number
  cost: number | null
  token: string | null
  complete: boolean
}
export interface FullPlan {
  input: FullInput
  status: StudyStatus
  capacity: Capacity
  destination: string
  problem: string | null
  coverage: { id: string; name: string; kind: string; total: number | null; visited: number
    chars: number; gaps: number[]; problems: string[] }[]
  nodes: { cost: number | null; file: number | null; chars: number; children: number[]; count: number }[]
}
export interface StudyPage {
  points: Paragraph[]
  inputs: { stage: number; text: string; verified: boolean }[]
  sources: StudySource[]
  count: number
  page: number
}
export interface Checkpoint {
  id: string
  question?: string
  done?: number
  sent?: number
  unknown?: boolean
  broken?: boolean
}
export function estimatedPrice(cap: Capacity, cost?: number | null) {
  const price = cap.options.pricing
  return price && cost != null ? '预估 ' + (cost / 1e6).toFixed(6) + ' ' + price.currency : '费用未知'
}

export const materialStudy = {
  plan: (input: FullInput, jobId: string) => call<FullPlan>('preview_full_study', { input, jobId }),
  page: (id: string, index: number, page = 0) => call<StudyPage>('get_material_study_batch', { id, index, page }),
  step: (id: string, approval: { index: number; token: string; confirm: boolean; limit: number; persist: boolean }) =>
    call<StudyStatus>('run_material_study_step', { id, approval }),
  split: (id: string, token: string) => call<FullPlan>('split_material_study_batch', { id, token }),
  status: (id: string) => call<StudyStatus>('get_material_study_status', { id }),
  drop: (id: string, keep: boolean) => call<void>('drop_material_study', { id, keep }),
  checkpoints: () => call<Checkpoint[]>('list_material_study_checkpoints'),
  resume: (id: string) => call<FullPlan>('resume_material_study', { id }),
  remove: (id: string) => call<void>('delete_material_study_checkpoint', { id }),
  apply: (draft: StructureDraft) =>
    call<{ created: number; reused: number }>('apply_material_structure', { draft }),
  preview: (input: StudyQuery) => call<StudyPreview>('preview_material_study', { input }),
  generate: (input: StudyQuery, token: string, authorized: boolean, jobId: string) =>
    call<{ result_id: string; answer: Paragraph[] }>('generate_material_study', { input, token, authorized, jobId }),
  releaseResult: (resultId: string) => call<void>('release_study_save', { resultId }),
  cancel: (jobId: string) => call<void>('cancel_material_job', { jobId }),
  ocrText: (id: string, page: number) =>
    call<string | null>('get_material_ocr', { id, page }),
  recognize: (jobId: string, id: string, page: number, language: string,
    image: { width: number; height: number; pixels: string }) =>
    call<string>('recognize_material_page', { jobId, id, page, language, ...image }),
}
