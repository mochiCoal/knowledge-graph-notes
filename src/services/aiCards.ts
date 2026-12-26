import type {
  ApplyAiCardProposalResult,
  AiCardCandidateView,
  AiCardGenerationFinishedEvent,
  AiCardProposalView,
  AiCardSelectionInput,
  StartAiCardGenerationInput,
  StartAiCardGenerationResult,
  UndoAiCardProposalResult,
} from '@/types/aiCards'
import { invokeCommand } from './tauri'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export const AI_CARD_GENERATION_FINISHED_EVENT = 'ai-cards://generation-finished'

export interface AiCardsErrorInfo {
  code: string | null
  message: string
}

const AI_CARDS_ERROR_PATTERN = /^([A-Z][A-Z0-9_]*):\s*([\s\S]*)$/
const DEFAULT_AI_CARDS_ERROR_MESSAGE = 'AI 制卡操作失败，请稍后重试'

function rawErrorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message

  try {
    return JSON.stringify(error)
  } catch {
    return String(error)
  }
}

/** 拆分后端统一错误格式 `"CODE: 中文提示"`，界面只展示中文提示部分 */
export function parseAiCardsError(error: unknown): AiCardsErrorInfo {
  const raw = rawErrorMessage(error).trim()
  const match = raw.match(AI_CARDS_ERROR_PATTERN)
  if (!match) {
    return { code: null, message: raw || DEFAULT_AI_CARDS_ERROR_MESSAGE }
  }

  return {
    code: match[1] ?? null,
    message: match[2]?.trim() || DEFAULT_AI_CARDS_ERROR_MESSAGE,
  }
}

export function listenAiCardGenerationFinished(
  handler: (event: AiCardGenerationFinishedEvent) => void,
): Promise<UnlistenFn> {
  return listen<AiCardGenerationFinishedEvent>(AI_CARD_GENERATION_FINISHED_EVENT, (event) => {
    handler(event.payload)
  })
}

function mapSelectionInput(selection: AiCardSelectionInput) {
  const mapped: Record<string, unknown> = {
    candidateIndex: selection.candidateIndex,
    kind: selection.kind,
  }
  if (selection.front !== undefined) mapped.front = selection.front
  if (selection.back !== undefined) mapped.back = selection.back
  if (selection.text !== undefined) mapped.text = selection.text
  if (selection.evidence !== undefined) mapped.evidence = selection.evidence
  return mapped
}

export const aiCardsApi = {
  startGeneration(input: StartAiCardGenerationInput): Promise<StartAiCardGenerationResult> {
    return invokeCommand<StartAiCardGenerationResult>('start_ai_card_generation', {
      noteId: input.noteId,
      selectionStart: input.selectionStart,
      selectionEnd: input.selectionEnd,
      selectedText: input.selectedText,
      baseContentHash: input.baseContentHash ?? null,
      cardKind: input.cardKind,
      requestedCount: input.requestedCount,
      providerId: input.providerId ?? null,
    })
  },

  cancelGeneration(jobId: string): Promise<void> {
    return invokeCommand<void>('cancel_ai_card_generation', { jobId })
  },

  getProposal(proposalId: string): Promise<AiCardProposalView> {
    return invokeCommand<AiCardProposalView>('get_ai_card_proposal', { proposalId })
  },

  applyProposal(
    proposalId: string,
    selections: AiCardSelectionInput[],
  ): Promise<ApplyAiCardProposalResult> {
    return invokeCommand<ApplyAiCardProposalResult>('apply_ai_card_proposal', {
      proposalId,
      selections: selections.map(mapSelectionInput),
    })
  },

  rejectProposal(proposalId: string): Promise<void> {
    return invokeCommand<void>('reject_ai_card_proposal', { proposalId })
  },

  undoProposal(proposalId: string): Promise<UndoAiCardProposalResult> {
    return invokeCommand<UndoAiCardProposalResult>('undo_ai_card_proposal', { proposalId })
  },
}

export type { AiCardCandidateView }
