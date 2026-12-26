import type {
  AiCardCandidateDraft,
  AiCardCandidateView,
  AiCardSelectionInput,
} from '@/types/aiCards'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'
import { getCloudChatGate } from '@/utils/assistant'

export const AI_CARD_NO_SELECTION_MESSAGE = '请先在正文中选中要制卡的文字'
export const AI_CARD_SELECTION_CHANGED_MESSAGE = '笔记已更新，请重新选择文字'
export const AI_CARD_CONFLICT_MESSAGE = '原文已发生变化，请重新生成或取消'
export const AI_CARD_UNDO_CONFLICT_MESSAGE = '笔记内容已变化，无法自动撤销本次制卡'
export const AI_CARD_CANCELLED_MESSAGE = '已取消 AI 制卡'
export const AI_CARD_UNDONE_MESSAGE = '已撤销本次 AI 制卡，笔记已恢复原文'
export const AI_CARD_DEFAULT_COUNT = 3
export const AI_CARD_COUNT_OPTIONS = [1, 2, 3, 4, 5] as const

export const AI_CARD_PROVIDER_NO_PROVIDER_MESSAGE =
  '当前没有可用的对话模型，请先在设置中配置支持对话与流式输出的提供方'
export const AI_CARD_PROVIDER_SELECT_MESSAGE = '请选择用于生成卡片的模型提供方'
export const AI_CARD_PROVIDER_UNAVAILABLE_MESSAGE =
  '当前模型提供方不可用，请前往设置检查对话与流式输出能力'
export const AI_CARD_CONFIG_LOADING_MESSAGE = '正在读取模型配置…'
export const AI_CARD_CONFIG_ERROR_MESSAGE = '读取对话模型配置失败，请稍后重试'

export interface AiCardProviderBlock {
  code: string
  message: string
}

function readProviderCapabilities(provider: InferenceProvider): Record<string, unknown> {
  const raw = provider.capabilities
  if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
    return raw as Record<string, unknown>
  }
  return {}
}

/** AI 制卡需要可对话且支持流式输出的可用提供方 */
export function isAiCardProviderEligible(provider: InferenceProvider): boolean {
  if (!provider.enabled) return false
  if (provider.kind !== 'ollama' && provider.kind !== 'openai_compatible') return false
  const capabilities = readProviderCapabilities(provider)
  return capabilities.chat !== false && capabilities.streaming !== false
}

export function reconcileAiCardProviderId(
  eligibleProviders: readonly InferenceProvider[],
  configuredDefaultId: string | null | undefined,
  currentId: string | null | undefined,
): string | null {
  const current = currentId?.trim() ?? ''
  if (current && eligibleProviders.some((provider) => provider.id === current)) {
    return current
  }
  const configured = configuredDefaultId?.trim() ?? ''
  if (configured && eligibleProviders.some((provider) => provider.id === configured)) {
    return configured
  }
  if (eligibleProviders.length === 1) {
    return eligibleProviders[0]?.id ?? null
  }
  return null
}

export function getAiCardProviderBlock(
  provider: InferenceProvider | null,
  settings: BackendSettingsView | null,
): AiCardProviderBlock | null {
  if (!provider) return null
  if (!isAiCardProviderEligible(provider)) {
    return { code: 'CHAT_PROVIDER_UNAVAILABLE', message: AI_CARD_PROVIDER_UNAVAILABLE_MESSAGE }
  }
  const gate = getCloudChatGate(provider, settings)
  if (gate) return { code: gate.code, message: gate.message }
  return null
}

export function toAiCardCandidateDraft(view: AiCardCandidateView): AiCardCandidateDraft {
  const evidenceVerified = view.evidence_verified === true
  const defaultSelectable = view.selectable_default === true && evidenceVerified
  return {
    index: view.index,
    kind: view.kind,
    front: view.front ?? '',
    back: view.back ?? '',
    text: view.text ?? '',
    evidence: view.evidence ?? '',
    evidenceVerified,
    duplicateOfCardId: view.duplicate_of_card_id ?? null,
    duplicateOfIndex: view.duplicate_of_index ?? null,
    duplicateOfFrontMd: view.duplicate_of_front_md ?? null,
    frontMd: view.front_md ?? '',
    backMd: view.back_md ?? '',
    diagnostics: Array.isArray(view.diagnostics) ? [...view.diagnostics] : [],
    selectableDefault: defaultSelectable,
    checked: defaultSelectable,
  }
}

export function getAiCardDuplicateLabel(
  candidate: Pick<AiCardCandidateDraft, 'duplicateOfCardId' | 'duplicateOfIndex'>,
): string | null {
  if (candidate.duplicateOfIndex !== null && candidate.duplicateOfIndex !== undefined) {
    return `与第 ${candidate.duplicateOfIndex + 1} 张重复`
  }
  if (candidate.duplicateOfCardId) return '与现有卡片重复'
  return null
}

// ---------------------------------------------------------------------------
// 与后端 review/ai_cards.rs 保持一致的候选清洗、校验与预览构建
// ---------------------------------------------------------------------------

function normalizeLineBreaks(text: string): string {
  return text.replace(/\r\n/g, '\n').replace(/\r/g, '\n')
}

function escapeCardTagTokens(text: string): string {
  return text.replace(/(^|\s)#card/g, '$1\\#card')
}

function collapseSelectionLines(raw: string): string {
  return normalizeLineBreaks(raw)
    .trim()
    .replace(/[ \t]*\n+[ \t]*/g, ' ')
}

function sanitizeBasicFront(raw: string): string {
  const singleLine = normalizeLineBreaks(raw).replace(/\n/g, ' ').trim().replace(/::/g, '：：')
  return escapeCardTagTokens(singleLine)
}

function sanitizeBasicAnswer(raw: string): string {
  return escapeCardTagTokens(collapseSelectionLines(raw))
}

function hasBlankLine(text: string): boolean {
  const lines = text.split('\n')
  if (lines.length <= 2) return false
  return lines.slice(1, -1).some((line) => line.trim() === '')
}

function hasCodeFenceLine(text: string): boolean {
  return text.split('\n').some((line) => {
    const trimmed = line.trimStart()
    return trimmed.startsWith('```') || trimmed.startsWith('~~~')
  })
}

function startsWithTopLevelCardMarker(text: string): boolean {
  return /(^|\s)#card/.test(text)
}

interface ClozeParseResult {
  answer: string
  hint: string | null
  markerStart: number
  markerEnd: number
}

function parseSingleClozeMarker(text: string): ClozeParseResult | null {
  const openCount = text.split('{{').length - 1
  const closeCount = text.split('}}').length - 1
  if (openCount !== 1 || closeCount !== 1) return null

  const markerStart = text.indexOf('{{')
  const markerEnd = text.indexOf('}}', markerStart + 2)
  if (markerStart < 0 || markerEnd < 0) return null
  const inner = text.slice(markerStart + 2, markerEnd)
  if (!inner.startsWith('c1::')) return null

  const remainder = inner.slice('c1::'.length)
  const hintSeparator = remainder.indexOf('::')
  const answerRaw = hintSeparator >= 0 ? remainder.slice(0, hintSeparator) : remainder
  const hintRaw = hintSeparator >= 0 ? remainder.slice(hintSeparator + 2) : ''
  const answer = answerRaw.trim()
  if (!answer) return null
  const hint = hintRaw.trim() || null
  return { answer, hint, markerStart, markerEnd }
}

export interface AiCardCandidateFieldResult {
  errors: string[]
  frontMd: string
  backMd: string
  paragraph: string
}

export function evaluateAiCardCandidateFields(
  draft: Pick<AiCardCandidateDraft, 'kind' | 'front' | 'back' | 'text' | 'frontMd' | 'backMd'>,
): AiCardCandidateFieldResult {
  if (draft.kind === 'basic') {
    const front = sanitizeBasicFront(draft.front)
    const back = sanitizeBasicAnswer(draft.back)
    const errors: string[] = []
    if (!front) errors.push('问答卡正面不能为空')
    if (!back) errors.push('问答卡背面不能为空')
    return {
      errors,
      frontMd: front,
      backMd: back,
      paragraph: front && back ? `${front} :: ${back} #card` : '',
    }
  }

  const normalized = normalizeLineBreaks(draft.text).trim()
  const errors: string[] = []
  let frontMd = draft.frontMd
  let backMd = draft.backMd

  if (!normalized) {
    errors.push('挖空卡文本不能为空')
  } else {
    if (hasBlankLine(normalized)) errors.push('挖空卡文本不能包含空行')
    if (hasCodeFenceLine(normalized)) errors.push('挖空卡文本不能包含代码围栏')
    if (startsWithTopLevelCardMarker(normalized)) {
      errors.push('挖空卡文本不能包含顶层 #card 标记')
    }

    const parsed = parseSingleClozeMarker(normalized)
    if (!parsed) {
      errors.push('挖空卡必须且只能包含一个 {{c1::...}} 标记')
    } else {
      const prefix = normalized.slice(0, parsed.markerStart)
      const suffix = normalized.slice(parsed.markerEnd + 2)
      const masked = parsed.hint ? `[提示：${parsed.hint}]` : '[…]'
      frontMd = `${prefix}${masked}${suffix}`.trim()
      backMd = `${prefix}**${parsed.answer}**${suffix}`.trim()
    }
  }

  return {
    errors,
    frontMd,
    backMd,
    paragraph: errors.length === 0 ? `${normalized} #card/cloze` : '',
  }
}

export interface AiCardDraftEvaluation {
  selectedCount: number
  hasBlockingErrors: boolean
  errorsByIndex: Record<number, string[]>
  batchErrors: string[]
  previews: Record<number, { frontMd: string; backMd: string }>
  selections: AiCardSelectionInput[]
}

export function evaluateAiCardDrafts(
  drafts: readonly AiCardCandidateDraft[],
): AiCardDraftEvaluation {
  const errorsByIndex: Record<number, string[]> = {}
  const previews: Record<number, { frontMd: string; backMd: string }> = {}
  const paragraphsByIndex = new Map<number, string>()

  for (const draft of drafts) {
    const result = evaluateAiCardCandidateFields(draft)
    const errors = [...result.errors]
    if (!draft.evidenceVerified) {
      errors.push('原文依据未在选中文字中找到，无法选择该卡片')
    }
    errorsByIndex[draft.index] = errors
    previews[draft.index] = { frontMd: result.frontMd, backMd: result.backMd }
    if (result.paragraph) paragraphsByIndex.set(draft.index, result.paragraph)
  }

  const selected = drafts
    .filter((draft) => draft.checked && draft.evidenceVerified)
    .sort((left, right) => left.index - right.index)

  const seenParagraphs = new Map<string, number>()
  for (const draft of selected) {
    const paragraph = paragraphsByIndex.get(draft.index)
    if (!paragraph) continue
    const firstIndex = seenParagraphs.get(paragraph)
    if (firstIndex !== undefined) {
      errorsByIndex[draft.index] = [
        ...(errorsByIndex[draft.index] ?? []),
        `与第 ${firstIndex + 1} 张候选卡片完全相同`,
      ]
    } else {
      seenParagraphs.set(paragraph, draft.index)
    }
  }

  const hasBlockingErrors = drafts.some(
    (draft) => draft.checked && (errorsByIndex[draft.index]?.length ?? 0) > 0,
  )

  const selections: AiCardSelectionInput[] = selected.map((draft) => {
    if (draft.kind === 'basic') {
      return {
        candidateIndex: draft.index,
        kind: 'basic',
        front: draft.front,
        back: draft.back,
        evidence: draft.evidence,
      }
    }
    return {
      candidateIndex: draft.index,
      kind: 'cloze',
      text: draft.text,
      evidence: draft.evidence,
    }
  })

  return {
    selectedCount: selected.length,
    hasBlockingErrors,
    errorsByIndex,
    batchErrors: [],
    previews,
    selections,
  }
}

export function formatAiCardApplyBanner(counts: {
  insertedCount: number
  actualNewCount: number
  restoredCount: number
}): string {
  const inserted = Math.max(0, Math.floor(Number(counts.insertedCount) || 0))
  const actual = Math.max(0, Math.floor(Number(counts.actualNewCount) || 0))
  const restored = Math.max(0, Math.floor(Number(counts.restoredCount) || 0))
  if (actual > 0) {
    return `已插入 ${inserted} 张卡片，实际新增 ${actual} 张复习卡（恢复 ${restored} 张）`
  }
  const restoreSuffix = restored > 0 ? `（恢复 ${restored} 张）` : ''
  return `已插入 ${inserted} 张卡片，未新增复习卡（可能与现有卡片合并或重复）${restoreSuffix}`
}
