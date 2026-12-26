import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type { UnlistenFn } from '@tauri-apps/api/event'
import {
  aiCardsApi,
  listenAiCardGenerationFinished,
  parseAiCardsError,
} from '@/services/aiCards'
import { ragApi } from '@/services/rag'
import { useMasteryStore } from '@/stores/mastery'
import { useNotesStore } from '@/stores/notes'
import type {
  AiCardGenerationFinishedEvent,
  AiCardProposalView,
  AiCardSelectionInput,
  ApplyAiCardProposalResult,
  StartAiCardGenerationInput,
} from '@/types/aiCards'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'
import {
  AI_CARD_CANCELLED_MESSAGE,
  AI_CARD_CONFIG_ERROR_MESSAGE,
  AI_CARD_CONFIG_LOADING_MESSAGE,
  AI_CARD_CONFLICT_MESSAGE,
  AI_CARD_PROVIDER_NO_PROVIDER_MESSAGE,
  AI_CARD_PROVIDER_SELECT_MESSAGE,
  AI_CARD_UNDO_CONFLICT_MESSAGE,
  getAiCardProviderBlock,
  isAiCardProviderEligible,
  reconcileAiCardProviderId,
} from '@/utils/aiCards'

export type AiCardGenerationPhase =
  | 'idle'
  | 'generating'
  | 'loading_proposal'
  | 'ready'
  | 'failed'
  | 'conflict'
  | 'cancelled'
  | 'applied'

export interface AiCardErrorState {
  code: string | null
  message: string
}

export interface AiCardUndoBanner {
  proposalId: string
  noteId: string
  insertedCount: number
  actualNewCount: number
  restoredCount: number
  undoAvailable: boolean
  appliedContent: string
  status: 'applied' | 'undone' | 'error'
  error: string
}

const AI_CARD_ERROR_FALLBACKS: Record<string, string> = {
  AI_CARD_PROVIDER_UNAVAILABLE: '当前没有可用的对话模型，请先在设置中配置',
  AI_CARD_JOB_ACTIVE: '当前笔记已有正在进行的 AI 制卡任务',
  AI_CARD_TIMEOUT: '模型服务响应超时，请稍后重试',
  AI_CARD_CANCELLED: AI_CARD_CANCELLED_MESSAGE,
  AI_CARD_FORMAT_INVALID: '模型返回的卡片格式无效',
  AI_CARD_SELECTION_INVALID: '笔记已更新，请重新选择文字',
  CREDENTIAL_NOT_FOUND: '对话模型缺少 API Key：请前往设置填写',
  CONSENT_REQUIRED: '云端对话尚未授权：请前往设置阅读外发说明并授权云端能力',
  CLOUD_NOT_ENABLED: '云端能力未启用：请前往设置打开云端能力总开关',
  CHAT_PROVIDER_UNAVAILABLE: '对话模型不可用，请检查模型配置',
}

function fallbackErrorInfo(code: string | null, message = ''): AiCardErrorState {
  if (message.trim()) return { code, message: message.trim() }
  if (code && AI_CARD_ERROR_FALLBACKS[code]) {
    return { code, message: AI_CARD_ERROR_FALLBACKS[code] }
  }
  return { code, message: 'AI 制卡失败，请稍后重试' }
}

function normalizeFinishedError(event: AiCardGenerationFinishedEvent): AiCardErrorState {
  const eventCode = event.error_code?.trim() || null
  const rawMessage = event.error_message?.trim() || ''
  if (!rawMessage) return fallbackErrorInfo(eventCode)
  const parsed = parseAiCardsError(rawMessage)
  return fallbackErrorInfo(eventCode ?? parsed.code, parsed.message)
}

export const useAiCardsStore = defineStore('aiCards', () => {
  const configLoading = ref(false)
  const configLoaded = ref(false)
  const configError = ref('')
  const providers = ref<InferenceProvider[]>([])
  const backendSettings = ref<BackendSettingsView | null>(null)
  const selectedProviderId = ref<string | null>(null)

  const phase = ref<AiCardGenerationPhase>('idle')
  const starting = ref(false)
  const cancelling = ref(false)
  const applyBusy = ref(false)
  const undoBusy = ref(false)
  const activeJobId = ref<string | null>(null)
  const activeNoteId = ref<string | null>(null)
  const proposal = ref<AiCardProposalView | null>(null)
  const error = ref<AiCardErrorState | null>(null)
  const applyError = ref('')
  const undoBanner = ref<AiCardUndoBanner | null>(null)

  let listenersPromise: Promise<void> | null = null
  const unlisteners: UnlistenFn[] = []
  const handledJobIds = new Set<string>()
  const handledJobOrder: string[] = []
  const abandonedJobIds = new Set<string>()
  const pendingFinishedEvents = new Map<string, AiCardGenerationFinishedEvent>()
  let pendingStartCount = 0
  let sessionToken = 0

  const eligibleProviders = computed(() =>
    providers.value.filter((provider) => isAiCardProviderEligible(provider)),
  )

  const selectedProvider = computed(
    () =>
      eligibleProviders.value.find((provider) => provider.id === selectedProviderId.value) ?? null,
  )

  const providerBlock = computed(() => {
    if (configLoading.value && !configLoaded.value) {
      return { code: 'CONFIG_LOADING', message: AI_CARD_CONFIG_LOADING_MESSAGE }
    }
    if (!configLoaded.value && configError.value) {
      return { code: 'CONFIG_ERROR', message: configError.value || AI_CARD_CONFIG_ERROR_MESSAGE }
    }
    if (eligibleProviders.value.length === 0) {
      return { code: 'CHAT_PROVIDER_REQUIRED', message: AI_CARD_PROVIDER_NO_PROVIDER_MESSAGE }
    }
    if (!selectedProviderId.value) {
      return { code: 'CHAT_PROVIDER_REQUIRED', message: AI_CARD_PROVIDER_SELECT_MESSAGE }
    }
    const provider = selectedProvider.value
    if (!provider) {
      return { code: 'CHAT_PROVIDER_REQUIRED', message: AI_CARD_PROVIDER_NO_PROVIDER_MESSAGE }
    }
    return getAiCardProviderBlock(provider, backendSettings.value)
  })

  const providerBlockReason = computed(() => providerBlock.value?.message ?? '')

  const isGenerating = computed(
    () =>
      starting.value ||
      phase.value === 'generating' ||
      phase.value === 'loading_proposal',
  )

  const canCancelGeneration = computed(
    () =>
      phase.value === 'generating' &&
      activeJobId.value !== null &&
      !starting.value &&
      !cancelling.value,
  )

  const canStart = computed(
    () =>
      !configLoading.value &&
      !providerBlock.value &&
      !starting.value &&
      !applyBusy.value &&
      (phase.value === 'idle' ||
        phase.value === 'failed' ||
        phase.value === 'cancelled' ||
        phase.value === 'conflict'),
  )

  function markJobHandled(jobId: string): void {
    if (handledJobIds.has(jobId)) return
    handledJobIds.add(jobId)
    handledJobOrder.push(jobId)
    while (handledJobOrder.length > 50) {
      const oldest = handledJobOrder.shift()
      if (oldest) handledJobIds.delete(oldest)
    }
  }

  function reconcileSelectedProvider(): void {
    const configured = backendSettings.value?.chat?.default_provider_id ?? null
    selectedProviderId.value = reconcileAiCardProviderId(
      eligibleProviders.value,
      configured,
      selectedProviderId.value,
    )
  }

  async function loadChatConfig(): Promise<void> {
    configLoading.value = true
    configError.value = ''
    try {
      const [providerList, settings] = await Promise.all([
        ragApi.listInferenceProviders(),
        ragApi.getBackendSettings(),
      ])
      providers.value = Array.isArray(providerList) ? providerList : []
      backendSettings.value = settings ?? null
      configLoaded.value = true
    } catch (raw) {
      configError.value = parseAiCardsError(raw).message || AI_CARD_CONFIG_ERROR_MESSAGE
    } finally {
      configLoading.value = false
    }
    reconcileSelectedProvider()
  }

  function setSelectedProvider(providerId: string | null): void {
    if (
      providerId &&
      eligibleProviders.value.some((provider) => provider.id === providerId)
    ) {
      selectedProviderId.value = providerId
    } else {
      selectedProviderId.value = null
    }
    applyError.value = ''
  }

  function resetSession(): void {
    sessionToken += 1
    starting.value = false
    cancelling.value = false
    applyBusy.value = false
    phase.value = 'idle'
    activeJobId.value = null
    activeNoteId.value = null
    proposal.value = null
    error.value = null
    applyError.value = ''
    selectedProviderId.value = null
    pendingFinishedEvents.clear()
  }

  function ensureListeners(): Promise<void> {
    if (!listenersPromise) {
      listenersPromise = listenAiCardGenerationFinished(handleGenerationFinished)
        .then((unlisten) => {
          unlisteners.push(unlisten)
        })
        .catch((raw) => {
          listenersPromise = null
          throw raw
        })
    }
    return listenersPromise
  }

  function handleGenerationFinished(event: AiCardGenerationFinishedEvent): void {
    if (!event || typeof event.job_id !== 'string' || !event.job_id) return
    if (handledJobIds.has(event.job_id)) return
    if (abandonedJobIds.has(event.job_id)) {
      abandonedJobIds.delete(event.job_id)
      markJobHandled(event.job_id)
      void rejectAbandonedProposal(event)
      return
    }
    if (activeJobId.value !== event.job_id) {
      if (pendingStartCount > 0) {
        pendingFinishedEvents.set(event.job_id, event)
        if (pendingFinishedEvents.size > 20) {
          const oldest = pendingFinishedEvents.keys().next().value
          if (oldest !== undefined) pendingFinishedEvents.delete(oldest)
        }
      }
      return
    }
    void consumeFinishedEvent(event)
  }

  async function rejectAbandonedProposal(event: AiCardGenerationFinishedEvent): Promise<void> {
    if (event.status !== 'ready' || !event.proposal_id) return
    try {
      await aiCardsApi.rejectProposal(event.proposal_id)
    } catch {
      // 关闭弹窗后的清理失败不影响界面，遗留提案会按 24h 规则过期
    }
  }

  async function consumeFinishedEvent(event: AiCardGenerationFinishedEvent): Promise<void> {
    markJobHandled(event.job_id)
    activeJobId.value = null
    cancelling.value = false
    const token = sessionToken

    if (event.status === 'ready') {
      const proposalId = event.proposal_id?.trim()
      if (!proposalId) {
        phase.value = 'failed'
        error.value = {
          code: event.error_code ?? null,
          message: '制卡任务未返回提案，请稍后重试',
        }
        return
      }
      phase.value = 'loading_proposal'
      try {
        const view = await aiCardsApi.getProposal(proposalId)
        if (token !== sessionToken) {
          if (view?.status === 'pending') {
            void aiCardsApi.rejectProposal(view.id).catch(() => {})
          }
          return
        }
        if (!view || view.status !== 'pending') {
          phase.value = 'failed'
          error.value = {
            code: 'AI_CARD_PROPOSAL_STATE',
            message: '制卡提案已失效，请重新生成卡片',
          }
          proposal.value = null
          return
        }
        proposal.value = view
        phase.value = 'ready'
        error.value = null
        applyError.value = ''
      } catch (raw) {
        if (token !== sessionToken) return
        phase.value = 'failed'
        error.value = parseAiCardsError(raw)
        proposal.value = null
      }
      return
    }

    if (event.status === 'cancelled') {
      phase.value = 'cancelled'
      error.value = null
      proposal.value = null
      return
    }

    phase.value = 'failed'
    error.value = normalizeFinishedError(event)
    proposal.value = null
  }

  function normalizeStartError(raw: unknown): AiCardErrorState {
    const parsed = parseAiCardsError(raw)
    if (parsed.code === 'CHAT_PROVIDER_REQUIRED') {
      return { code: 'AI_CARD_PROVIDER_UNAVAILABLE', message: parsed.message }
    }
    return fallbackErrorInfo(parsed.code, parsed.message)
  }

  async function startGeneration(input: StartAiCardGenerationInput): Promise<boolean> {
    if (
      starting.value ||
      phase.value === 'generating' ||
      phase.value === 'loading_proposal' ||
      applyBusy.value ||
      providerBlock.value !== null
    ) {
      return false
    }
    const staleProposalId = proposal.value?.status === 'pending' ? proposal.value.id : null
    const token = sessionToken
    starting.value = true
    cancelling.value = false
    error.value = null
    applyError.value = ''
    proposal.value = null
    activeJobId.value = null
    activeNoteId.value = input.noteId
    phase.value = 'generating'
    pendingFinishedEvents.clear()
    if (staleProposalId) {
      void aiCardsApi.rejectProposal(staleProposalId).catch(() => {})
    }

    try {
      await ensureListeners()
    } catch (raw) {
      if (token === sessionToken) {
        starting.value = false
        phase.value = 'failed'
        error.value = parseAiCardsError(raw)
      }
      return false
    }

    if (token !== sessionToken) {
      starting.value = false
      return false
    }

    pendingStartCount += 1
    try {
      const result = await aiCardsApi.startGeneration(input)
      if (token !== sessionToken) {
        abandonedJobIds.add(result.job_id)
        void aiCardsApi.cancelGeneration(result.job_id).catch(() => {})
        return false
      }
      activeJobId.value = result.job_id
      activeNoteId.value = result.note_id
      starting.value = false
      const early = pendingFinishedEvents.get(result.job_id)
      pendingFinishedEvents.clear()
      if (early) {
        void consumeFinishedEvent(early)
      }
      return true
    } catch (raw) {
      if (token === sessionToken) {
        starting.value = false
        cancelling.value = false
        phase.value = 'failed'
        error.value = normalizeStartError(raw)
        proposal.value = null
      }
      return false
    } finally {
      pendingStartCount = Math.max(0, pendingStartCount - 1)
    }
  }

  async function cancelGeneration(): Promise<void> {
    const jobId = activeJobId.value
    if (!jobId || cancelling.value) return
    if (phase.value !== 'generating' && phase.value !== 'loading_proposal') return
    cancelling.value = true
    applyError.value = ''
    try {
      await aiCardsApi.cancelGeneration(jobId)
    } catch (raw) {
      if (activeJobId.value === jobId) {
        cancelling.value = false
        applyError.value = parseAiCardsError(raw).message
      }
    }
  }

  async function closeSession(): Promise<void> {
    const jobId = activeJobId.value
    const pendingProposal =
      proposal.value?.status === 'pending' ? proposal.value : null
    sessionToken += 1
    starting.value = false
    cancelling.value = false
    applyBusy.value = false
    phase.value = 'idle'
    activeJobId.value = null
    activeNoteId.value = null
    proposal.value = null
    error.value = null
    applyError.value = ''
    pendingFinishedEvents.clear()

    if (jobId) {
      abandonedJobIds.add(jobId)
      try {
        await aiCardsApi.cancelGeneration(jobId)
      } catch {
        // 关闭弹窗时取消失败不阻塞界面，后台事件仍会通过 abandonedJobIds 回收
      }
    } else if (pendingProposal) {
      try {
        await aiCardsApi.rejectProposal(pendingProposal.id)
      } catch {
        // 拒绝失败不阻塞关闭，提案会按 24h 规则过期
      }
    }
  }

  async function applyProposal(
    proposalId: string,
    selections: AiCardSelectionInput[],
  ): Promise<ApplyAiCardProposalResult | null> {
    if (applyBusy.value) return null
    const current = proposal.value
    if (!current || current.id !== proposalId) return null
    if (current.status !== 'pending') {
      applyError.value = '制卡提案状态不允许该操作'
      return null
    }

    const token = sessionToken
    applyBusy.value = true
    applyError.value = ''
    try {
      const result = await aiCardsApi.applyProposal(proposalId, selections)
      const sessionCurrent = token === sessionToken
      const notes = useNotesStore()
      if (notes.note?.id === result.note.id) {
        notes.applyRestoredNote(result.note)
      }
      useMasteryStore().invalidate()
      if (sessionCurrent) {
        proposal.value = proposal.value
          ? { ...proposal.value, status: 'applied' }
          : proposal.value
        undoBanner.value = {
          proposalId: result.proposal_id,
          noteId: result.note.id,
          insertedCount: result.inserted_count,
          actualNewCount: result.actual_new_count,
          restoredCount: result.restored_count,
          undoAvailable: result.undo_available,
          appliedContent: result.note.content,
          status: 'applied',
          error: '',
        }
        phase.value = 'applied'
        error.value = null
      }
      return result
    } catch (raw) {
      if (token !== sessionToken) return null
      const info = parseAiCardsError(raw)
      if (info.code === 'AI_CARD_PROPOSAL_CONFLICT') {
        phase.value = 'conflict'
        error.value = { code: info.code, message: AI_CARD_CONFLICT_MESSAGE }
      } else if (
        info.code === 'AI_CARD_PROPOSAL_STATE' ||
        info.code === 'AI_CARD_PROPOSAL_NOT_FOUND'
      ) {
        phase.value = 'failed'
        error.value = info
        proposal.value = null
      } else {
        applyError.value = info.message
      }
      return null
    } finally {
      applyBusy.value = false
    }
  }

  async function undoLastApply(): Promise<boolean> {
    const banner = undoBanner.value
    if (
      !banner ||
      banner.status !== 'applied' ||
      !banner.undoAvailable ||
      undoBusy.value
    ) {
      return false
    }
    undoBusy.value = true
    const notes = useNotesStore()
    try {
      const saved = await notes.flushSave()
      if (!saved) {
        if (undoBanner.value?.proposalId === banner.proposalId) {
          undoBanner.value = {
            ...banner,
            status: 'error',
            error: '当前笔记保存失败，请先重试保存后再撤销',
          }
        }
        return false
      }
      const result = await aiCardsApi.undoProposal(banner.proposalId)
      if (notes.note?.id === result.note.id) {
        notes.applyRestoredNote(result.note)
      }
      useMasteryStore().invalidate()
      if (undoBanner.value?.proposalId === banner.proposalId) {
        undoBanner.value = { ...banner, status: 'undone', error: '' }
      }
      return true
    } catch (raw) {
      const info = parseAiCardsError(raw)
      const message =
        info.code === 'AI_CARD_UNDO_CONFLICT'
          ? AI_CARD_UNDO_CONFLICT_MESSAGE
          : info.message
      if (undoBanner.value?.proposalId === banner.proposalId) {
        undoBanner.value = { ...banner, status: 'error', error: message }
      }
      return false
    } finally {
      undoBusy.value = false
    }
  }

  function dismissUndoBanner(): void {
    if (undoBusy.value) return
    undoBanner.value = null
  }

  function setSelectedFailure(info: AiCardErrorState): void {
    starting.value = false
    cancelling.value = false
    phase.value = 'failed'
    error.value = info
    proposal.value = null
    applyError.value = ''
  }

  function setApplyError(message: string): void {
    applyError.value = message
  }

  function clearApplyError(): void {
    applyError.value = ''
  }

  return {
    // 配置
    configLoading,
    configLoaded,
    configError,
    providers,
    backendSettings,
    eligibleProviders,
    selectedProvider,
    selectedProviderId,
    providerBlock,
    providerBlockReason,
    loadChatConfig,
    setSelectedProvider,
    // 生成状态
    phase,
    starting,
    cancelling,
    applyBusy,
    undoBusy,
    activeJobId,
    activeNoteId,
    proposal,
    error,
    applyError,
    isGenerating,
    canCancelGeneration,
    canStart,
    ensureListeners,
    startGeneration,
    cancelGeneration,
    closeSession,
    resetSession,
    // 应用与撤销
    undoBanner,
    applyProposal,
    undoLastApply,
    dismissUndoBanner,
    setSelectedFailure,
    setApplyError,
    clearApplyError,
  }
})
