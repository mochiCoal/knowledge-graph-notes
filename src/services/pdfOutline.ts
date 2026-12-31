import { invokeCommand as call } from './tauri'
import type { LayoutHint } from '@/utils/pdfLayout'
import type { PdfChapter } from '@/utils/pdfReading'

export type OutlineDoc = { id: string; digest: string; total: number }
export type Ranges = [number, number][]
export interface Coverage {
  visited: number
  missing: Ranges
  ocr: Ranges
  gaps: Ranges
}
export interface Entry extends PdfChapter {
  id: string
  origin: 'text' | 'ocr' | 'manual'
  edited: boolean
  reviewed: boolean
}
export interface Version {
  levels: number
  coverage: Coverage
  entries: Entry[]
}
export interface Saved {
  revision: number
  current: Version | null
  can_restore: boolean
  warning: string | null
}
export interface Draft {
  version: Version
  evidence: Record<
    string,
    { title: string; page: number; reasons: string[]; context: string; printed: string | null }
  >
  omitted: number
}
export interface Progress {
  count: number
  coverage: Coverage
  problem?: string
  destination: string
  window: number
  tokens: number
  reserved: number
  cost: { micros: number; currency: string } | null
  batches: { start: number; end: number; from: number; to: number; tokens: number }[]
  done: number
  sent: number
  perStep: boolean
  result: Draft | null
  unmatched: number
}
export interface Batch {
  token: string | null
  messages: { role: string; content: string }[]
}
export interface Settings {
  levels: number
  partial: boolean
  provider: string
  per_step: boolean
}
export interface Write {
  doc: OutlineDoc
  expected: number
  operation: string
  version: Version | null
  task: string | null
  partial: boolean
}
export const outlineApi = {
  get: (doc: OutlineDoc) => call<Saved>('get_pdf_outline', { doc }),
  preview: (
    id: string,
    input: Settings & { doc: OutlineDoc },
    layout: LayoutHint[],
    native: PdfChapter[],
  ) => call<Progress>('preview_pdf_outline', { id, input, hints: { layout, native } }),
  inspect: (id: string, index: number) => call<Batch>('get_pdf_outline_batch', { id, index }),
  status: (id: string) => call<Progress>('get_pdf_outline_status', { id }),
  run: (id: string, approval: { index: number; token: string; limit: number }) =>
    call<Progress>('run_pdf_outline_step', { id, approval }),
  split: (id: string, index: number) => call<Progress>('split_pdf_outline_batch', { id, index }),
  cancel: (id: string) => call<void>('cancel_pdf_outline', { id }),
  write: (input: Write) =>
    call<Saved>(input.version ? 'save_pdf_outline' : 'restore_pdf_outline', { input }),
}
