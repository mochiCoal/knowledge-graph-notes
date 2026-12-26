import type { Note } from '@/types'
import type { CardDiagnostic } from '@/types/review'

export type AiCardKind = 'basic' | 'cloze'

export const AI_CARD_KINDS: readonly AiCardKind[] = ['basic', 'cloze']

export interface ReviewSyncSummary {
  notes_scanned: number
  cards_created: number
  cards_updated: number
  cards_orphaned: number
  cards_restored: number
  orphans_purged: number
}

export interface AiCardCandidateView {
  index: number
  kind: AiCardKind
  front: string | null
  back: string | null
  text: string | null
  evidence: string
  evidence_verified: boolean
  duplicate_of_card_id: string | null
  duplicate_of_front_md: string | null
  duplicate_of_index: number | null
  front_md: string
  back_md: string
  diagnostics: CardDiagnostic[]
  selectable_default: boolean
}

export interface AiCardCandidateDraft {
  index: number
  kind: AiCardKind
  front: string
  back: string
  text: string
  evidence: string
  evidenceVerified: boolean
  duplicateOfCardId: string | null
  duplicateOfIndex: number | null
  duplicateOfFrontMd: string | null
  frontMd: string
  backMd: string
  diagnostics: CardDiagnostic[]
  selectableDefault: boolean
  checked: boolean
}

export interface AiCardProposalView {
  id: string
  note_id: string
  selection_start: number
  selection_end: number
  selected_text: string
  card_kind: AiCardKind
  requested_count: number
  base_content_hash: string
  status: string
  candidates: AiCardCandidateView[]
  diagnostics: CardDiagnostic[]
  error_message: string | null
  created_at: string
  decided_at: string | null
}

export interface StartAiCardGenerationInput {
  noteId: string
  selectionStart: number
  selectionEnd: number
  selectedText: string
  baseContentHash?: string | null
  cardKind: AiCardKind
  requestedCount: number
  providerId?: string | null
}

export interface StartAiCardGenerationResult {
  job_id: string
  note_id: string
}

export type AiCardGenerationStatus = 'ready' | 'cancelled' | 'failed'

export interface AiCardGenerationFinishedEvent {
  job_id: string
  note_id: string
  status: AiCardGenerationStatus
  proposal_id: string | null
  error_code: string | null
  error_message: string | null
  created_at: string
}

export interface AiCardSelectionInput {
  candidateIndex: number
  kind: AiCardKind
  front?: string
  back?: string
  text?: string
  evidence?: string
}

export interface ApplyAiCardProposalResult {
  note: Note
  proposal_id: string
  inserted_count: number
  actual_new_count: number
  restored_count: number
  sync: ReviewSyncSummary
  undo_available: boolean
}

export interface UndoAiCardProposalResult {
  note: Note
  sync: ReviewSyncSummary
}

export interface AiCardDialogSession {
  noteId: string
  noteTitle: string
  selectionStart: number
  selectionEnd: number
  selectedText: string
  baseContentHash: string
}
