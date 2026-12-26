import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import {
  assistantApi,
  listenChatDelta,
  listenChatRunFinished,
  listenChatRunStarted,
  listenChatStep,
  parseAssistantError,
  type AssistantErrorInfo,
} from '@/services/assistant'
import { ragApi } from '@/services/rag'
import type {
  ChatAction,
  ChatConversationDetail,
  ChatConversationSummary,
  ChatDeltaEvent,
  ChatMentionInput,
  ChatMode,
  ChatRetrievalStatus,
  ChatRunFinishedEvent,
  ChatRunOptions,
  ChatRunStartedEvent,
  ChatStepEvent,
  ChatSource,
} from '@/types/assistant'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'
import {
  countAssistantCharacters,
  getCloudChatGate,
  isChatProviderEligible,
  providerSupportsAgent,
  validateAssistantDraft,
} from '@/utils/assistant'
import {
  fromMessageMentionsForRetry,
  validateMentionsForSend,
} from '@/utils/assistantMentions'
import {
  agentStepKey,
  finalizeAgentSteps,
  mergeAgentStepEvent,
  summarizeAgentSteps,
  type AgentStepEntry,
  type AgentStepSummary,
} from '@/utils/assistantSteps'

export interface ActiveChatRun {
  runId: string
  conversationId: string
  userMessageId: string
  assistantMessageId: string
  mode: ChatMode
  providerId: string | null
  providerLabel: string
  model: string
  status: 'streaming' | 'stopping'
  retrievalStatus: ChatRetrievalStatus
  sources: ChatSource[]
  content: string
  startedAt: number
}

interface LoadOptions {
  silent?: boolean
}

const MAX_CONVERSATION_TITLE_CHARS = 60

export const useAssistantStore = defineStore('assistant', () => {
  const initialized = ref(false)
  const initializing = ref(false)

  const conversations = ref<ChatConversationSummary[]>([])
  const listLoading = ref(false)
  const listError = ref('')

  const currentConversationId = ref<string | null>(null)
  const currentDetail = ref<ChatConversationDetail | null>(null)
  const detailLoading = ref(false)
  const detailError = ref('')

  const providers = ref<InferenceProvider[]>([])
  const backendSettings = ref<BackendSettingsView | null>(null)
  const selectedProviderId = ref<string | null>(null)
  const providersLoading = ref(false)
  const providersError = ref('')
  const savingProviderId = ref(false)

  const mode = ref<ChatMode>('qa')
  const contextKnowledgePointId = ref<string | null>(null)

  const activeRuns = ref<Record<string, ActiveChatRun>>({})
  const sending = ref(false)
  const deletingConversationId = ref<string | null>(null)
  const actionError = ref<AssistantErrorInfo | null>(null)
  const actionBusyIds = ref<Record<string, boolean>>({})
  const actionErrors = ref<Record<string, AssistantErrorInfo>>({})
  const stepsByMessage = ref<Record<string, AgentStepEntry[]>>({})

  let listenersPromise: Promise<void> | null = null
  const unlisteners: Array<() => void> = []
  let listRequestToken = 0
  let detailRequestToken = 0
  let configRequestToken = 0

  const eligibleProviders = computed(() => providers.value.filter(isChatProviderEligible))
  const selectedProvider = computed(
    () => eligibleProviders.value.find((item) => item.id === selectedProviderId.value) ?? null,
  )
  const canUseAgent = computed(
    () => selectedProvider.value !== null && providerSupportsAgent(selectedProvider.value),
  )
  const agentDisabledReason = computed(() => {
    if (!selectedProvider.value) {
      return eligibleProviders.value.length === 0 ? '尚未配置对话模型' : '请先选择对话模型'
    }
    if (!canUseAgent.value) return '当前对话模型不支持工具调用，无法使用整理模式'
    return ''
  })
  const cloudGate = computed(() =>
    getCloudChatGate(selectedProvider.value, backendSettings.value),
  )
  const chatBlockReason = computed(() => {
    if (providersLoading.value) return '正在读取对话模型配置…'
    if (providersError.value) return '读取对话模型配置失败'
    if (eligibleProviders.value.length === 0) return '尚未配置对话模型'
    if (!selectedProvider.value) {
      const configuredId = backendSettings.value?.chat.default_provider_id
      return configuredId ? '默认对话模型不可用，请在右上角重新选择' : '请先选择对话模型'
    }
    if (selectedProvider.value.kind === 'openai_compatible' && !backendSettings.value) {
      return '正在读取云端能力配置…'
    }
    return cloudGate.value?.message ?? ''
  })
  const activeRun = computed(() => {
    const conversationId = currentConversationId.value
    return conversationId ? (activeRuns.value[conversationId] ?? null) : null
  })
  const currentConversationTitle = computed(() => {
    if (!currentConversationId.value) return '新对话'
    return currentDetail.value?.conversation.title ?? '新对话'
  })
  const currentAgentSteps = computed<AgentStepEntry[]>(() => {
    const detail = currentDetail.value
    const conversationId = currentConversationId.value
    if (!detail || !conversationId || detail.conversation.id !== conversationId) return []
    const active = activeRun.value
    let messageId: string | null = active?.assistantMessageId ?? null
    if (!messageId) {
      let lastAssistant: (typeof detail.messages)[number] | null = null
      for (let index = detail.messages.length - 1; index >= 0; index -= 1) {
        const candidate = detail.messages[index]
        if (candidate?.role === 'assistant') {
          lastAssistant = candidate
          break
        }
      }
      if (!lastAssistant || lastAssistant.mode !== 'agent') return []
      messageId = lastAssistant.id
    }
    return stepsByMessage.value[agentStepKey(conversationId, messageId)] ?? []
  })
  const currentAgentStepSummary = computed<AgentStepSummary>(() =>
    summarizeAgentSteps(currentAgentSteps.value, activeRun.value !== null),
  )

  function setActiveRun(run: ActiveChatRun) {
    activeRuns.value = { ...activeRuns.value, [run.conversationId]: run }
  }

  function removeActiveRun(conversationId: string, runId?: string) {
    const existing = activeRuns.value[conversationId]
    if (!existing || (runId !== undefined && existing.runId !== runId)) return
    const next = { ...activeRuns.value }
    delete next[conversationId]
    activeRuns.value = next
  }

  function applyActiveRunToDetail(detail: ChatConversationDetail, run: ActiveChatRun | undefined) {
    if (!run) return
    const message = detail.messages.find((item) => item.id === run.assistantMessageId)
    if (!message) return
    message.mode = run.mode
    message.provider_id = run.providerId
    message.model = run.model
    message.retrieval_status = run.retrievalStatus
    message.sources = run.sources.length > 0 ? [...run.sources] : (message.sources ?? [])
    if (message.status === 'streaming' || message.status === 'interrupted') {
      message.status = 'streaming'
      if (run.content) message.content = run.content
    }
  }

  function handleRunStarted(event: ChatRunStartedEvent) {
    const existing = activeRuns.value[event.conversation_id]
    const sameRun = existing?.runId === event.run_id
    const nextRun: ActiveChatRun = {
      runId: event.run_id,
      conversationId: event.conversation_id,
      userMessageId: event.user_message_id,
      assistantMessageId: event.assistant_message_id,
      mode: event.mode,
      providerId: event.provider_id,
      providerLabel: event.provider_label,
      model: event.model,
      status: sameRun ? existing!.status : 'streaming',
      retrievalStatus: event.retrieval_status,
      sources: event.sources ?? [],
      content: sameRun ? existing!.content : '',
      startedAt: sameRun ? existing!.startedAt : Date.now(),
    }
    setActiveRun(nextRun)

    const detail = currentDetail.value
    if (detail?.conversation.id !== event.conversation_id) return
    const message = detail.messages.find((item) => item.id === event.assistant_message_id)
    if (!message) return
    message.mode = event.mode
    message.provider_id = event.provider_id
    message.model = event.model
    message.retrieval_status = event.retrieval_status
    message.sources = event.sources ?? []
    if (sameRun && existing!.content) message.content = existing!.content
    message.status = 'streaming'
  }

  function handleDelta(event: ChatDeltaEvent) {
    const run = activeRuns.value[event.conversation_id]
    if (!run || run.runId !== event.run_id || run.assistantMessageId !== event.message_id) return
    const nextContent = run.content + event.delta
    setActiveRun({ ...run, content: nextContent })

    const detail = currentDetail.value
    if (detail?.conversation.id !== event.conversation_id) return
    const message = detail.messages.find((item) => item.id === event.message_id)
    if (!message) return
    message.content += event.delta
    message.status = 'streaming'
  }

  function handleRunFinished(event: ChatRunFinishedEvent) {
    const run = activeRuns.value[event.conversation_id]
    if (run && run.runId !== event.run_id) return
    const matchingRun = run && run.runId === event.run_id ? run : null
    if (matchingRun) removeActiveRun(event.conversation_id, event.run_id)

    const stepKey = agentStepKey(event.conversation_id, event.message_id)
    const currentSteps = stepsByMessage.value[stepKey]
    if (currentSteps) {
      const finalized = finalizeAgentSteps(
        currentSteps,
        event.status === 'complete' ? 'done' : 'failed',
      )
      if (finalized !== currentSteps) {
        stepsByMessage.value = { ...stepsByMessage.value, [stepKey]: finalized }
      }
    }

    const detail = currentDetail.value
    let needsDetailReload = false
    if (detail?.conversation.id === event.conversation_id) {
      const message = detail.messages.find((item) => item.id === event.message_id)
      if (message) {
        if (matchingRun?.content) message.content = matchingRun.content
        message.status = event.status
        message.error_code = event.error_code
        message.error_message = event.error_message
        message.updated_at = event.finished_at
        if (matchingRun) {
          message.retrieval_status = matchingRun.retrievalStatus
          if (matchingRun.sources.length > 0 && (message.sources?.length ?? 0) === 0) {
            message.sources = [...matchingRun.sources]
          }
        }
        if (event.action_ids.length > 0) {
          const knownIds = new Set(
            (detail.actions ?? [])
              .filter((action) => action.message_id === event.message_id)
              .map((action) => action.id),
          )
          if (event.action_ids.some((actionId) => !knownIds.has(actionId))) {
            needsDetailReload = true
          }
        }
      } else {
        needsDetailReload = true
      }
    }
    if (needsDetailReload && !detailLoading.value) {
      void loadDetail(event.conversation_id, { silent: true })
    }
    void loadConversations(true)
  }

  function handleStep(event: ChatStepEvent) {
    const run = activeRuns.value[event.conversation_id]
    if (run && run.runId !== event.run_id) return
    const key = agentStepKey(event.conversation_id, event.message_id)
    const existing = stepsByMessage.value[key] ?? []
    stepsByMessage.value = {
      ...stepsByMessage.value,
      [key]: mergeAgentStepEvent(existing, event),
    }
  }

  function ensureListeners(): Promise<void> {
    if (!listenersPromise) {
      listenersPromise = Promise.all([
        listenChatRunStarted(handleRunStarted),
        listenChatDelta(handleDelta),
        listenChatStep(handleStep),
        listenChatRunFinished(handleRunFinished),
      ])
        .then((handles) => {
          unlisteners.push(...handles)
        })
        .catch((error) => {
          listenersPromise = null
          throw error
        })
    }
    return listenersPromise
  }

  async function loadConversations(silent = false) {
    const token = ++listRequestToken
    if (!silent) {
      listLoading.value = true
      listError.value = ''
    }
    try {
      const list = await assistantApi.listConversations()
      if (token !== listRequestToken) return
      conversations.value = list
    } catch (error) {
      if (token === listRequestToken && !silent) {
        listError.value = parseAssistantError(error).message
      }
    } finally {
      if (token === listRequestToken) listLoading.value = false
    }
  }

  function normalizeDetailActions(detail: ChatConversationDetail): ChatConversationDetail {
    const allActions: ChatAction[] = []
    const seen = new Set<string>()
    const pushUnique = (action: ChatAction) => {
      if (!action || typeof action.id !== 'string' || seen.has(action.id)) return
      seen.add(action.id)
      allActions.push(action)
    }
    for (const action of detail.actions ?? []) pushUnique(action)
    for (const message of detail.messages) {
      for (const action of message.actions ?? []) pushUnique(action)
    }
    return {
      ...detail,
      actions: allActions,
      messages: detail.messages.map((message) => ({
        ...message,
        actions: allActions.filter((action) => action.message_id === message.id),
      })),
    }
  }

  async function loadDetail(conversationId: string, options: LoadOptions = {}) {
    if (currentConversationId.value !== conversationId) return
    const token = ++detailRequestToken
    if (!options.silent) {
      detailLoading.value = true
      detailError.value = ''
    }
    try {
      const rawDetail = await assistantApi.getConversation(conversationId)
      if (token !== detailRequestToken || currentConversationId.value !== conversationId) return
      const detail = normalizeDetailActions(rawDetail)
      applyActiveRunToDetail(detail, activeRuns.value[conversationId])
      currentDetail.value = detail
    } catch (error) {
      if (
        token === detailRequestToken &&
        currentConversationId.value === conversationId &&
        !options.silent
      ) {
        detailError.value = parseAssistantError(error).message
      }
    } finally {
      if (token === detailRequestToken && currentConversationId.value === conversationId) {
        detailLoading.value = false
      }
    }
  }

  function syncConversationPendingCount(conversationId: string, actions: ChatAction[]) {
    const pendingCount = actions.filter(
      (action) => action.conversation_id === conversationId && action.status === 'pending',
    ).length
    conversations.value = conversations.value.map((item) =>
      item.id === conversationId ? { ...item, pending_action_count: pendingCount } : item,
    )
  }

  function replaceActionInDetail(updated: ChatAction) {
    const detail = currentDetail.value
    if (!detail || detail.conversation.id !== updated.conversation_id) return
    const actions = detail.actions.some((action) => action.id === updated.id)
      ? detail.actions.map((action) => (action.id === updated.id ? updated : action))
      : [...detail.actions, updated]
    const messages = detail.messages.map((message) => {
      if (message.id !== updated.message_id) return message
      const existing = message.actions ?? []
      const nextActions = existing.some((action) => action.id === updated.id)
        ? existing.map((action) => (action.id === updated.id ? updated : action))
        : [...existing, updated]
      return { ...message, actions: nextActions }
    })
    currentDetail.value = { ...detail, actions, messages }
    syncConversationPendingCount(updated.conversation_id, actions)
  }

  function setActionBusy(actionId: string, busy: boolean) {
    const next = { ...actionBusyIds.value }
    if (busy) next[actionId] = true
    else delete next[actionId]
    actionBusyIds.value = next
  }

  function clearActionInlineError(actionId: string) {
    if (!(actionId in actionErrors.value)) return
    const next = { ...actionErrors.value }
    delete next[actionId]
    actionErrors.value = next
  }

  async function runActionCommand(
    actionId: string,
    operation: 'apply' | 'reject' | 'undo',
  ): Promise<boolean> {
    const id = actionId.trim()
    if (!id || actionBusyIds.value[id]) return false
    setActionBusy(id, true)
    clearActionInlineError(id)
    try {
      const updated =
        operation === 'apply'
          ? await assistantApi.applyChatAction(id)
          : operation === 'reject'
            ? await assistantApi.rejectChatAction(id)
            : await assistantApi.undoChatAction(id)
      replaceActionInDetail(updated)
      return true
    } catch (error) {
      actionErrors.value = { ...actionErrors.value, [id]: parseAssistantError(error) }
      return false
    } finally {
      setActionBusy(id, false)
    }
  }

  function applyAction(actionId: string): Promise<boolean> {
    return runActionCommand(actionId, 'apply')
  }

  function rejectAction(actionId: string): Promise<boolean> {
    return runActionCommand(actionId, 'reject')
  }

  function undoAction(actionId: string): Promise<boolean> {
    return runActionCommand(actionId, 'undo')
  }

  function reconcileSelectedProvider() {
    const eligible = eligibleProviders.value
    const configuredId = backendSettings.value?.chat.default_provider_id ?? null
    if (configuredId) {
      selectedProviderId.value = eligible.some((item) => item.id === configuredId)
        ? configuredId
        : null
    } else {
      selectedProviderId.value = eligible.length === 1 ? (eligible[0]?.id ?? null) : null
    }
    if (mode.value === 'agent') {
      const selected = eligible.find((item) => item.id === selectedProviderId.value)
      if (!selected || !providerSupportsAgent(selected)) mode.value = 'qa'
    }
  }

  async function loadChatConfig(options: LoadOptions = {}) {
    const token = ++configRequestToken
    if (!options.silent) providersLoading.value = true
    providersError.value = ''
    try {
      const [providerList, settings] = await Promise.all([
        ragApi.listInferenceProviders(),
        ragApi.getBackendSettings(),
      ])
      if (token !== configRequestToken) return
      providers.value = providerList
      backendSettings.value = settings
      reconcileSelectedProvider()
    } catch (error) {
      if (token === configRequestToken) {
        providersError.value = parseAssistantError(error).message
      }
    } finally {
      if (token === configRequestToken) providersLoading.value = false
    }
  }

  async function initialize() {
    if (initializing.value) return
    initializing.value = true
    try {
      try {
        await ensureListeners()
      } catch (error) {
        actionError.value = parseAssistantError(error)
      }
      await Promise.all([loadConversations(), loadChatConfig()])

      if (currentConversationId.value) {
        const exists = conversations.value.some(
          (item) => item.id === currentConversationId.value,
        )
        if (exists) {
          await loadDetail(currentConversationId.value, { silent: currentDetail.value !== null })
        } else {
          detailRequestToken += 1
          currentConversationId.value = null
          currentDetail.value = null
        }
      }
      if (!currentConversationId.value && conversations.value.length > 0) {
        const first = conversations.value[0]
        if (first) {
          currentConversationId.value = first.id
          currentDetail.value = null
          await loadDetail(first.id)
        }
      }
      initialized.value = true
    } finally {
      initializing.value = false
    }
  }

  async function selectConversation(conversationId: string) {
    const id = conversationId.trim()
    if (!id) return
    if (currentConversationId.value === id && currentDetail.value?.conversation.id === id) return
    detailRequestToken += 1
    currentConversationId.value = id
    currentDetail.value = null
    detailError.value = ''
    detailLoading.value = true
    await loadDetail(id)
  }

  function createConversation() {
    detailRequestToken += 1
    currentConversationId.value = null
    currentDetail.value = null
    detailError.value = ''
    detailLoading.value = false
    actionError.value = null
    contextKnowledgePointId.value = null
    mode.value = 'qa'
  }

  async function renameConversation(conversationId: string, rawTitle: string): Promise<string | null> {
    const id = conversationId.trim()
    const title = rawTitle.trim()
    if (!id) return '会话不存在'
    if (!title) return '标题不能为空'
    if (countAssistantCharacters(title) > MAX_CONVERSATION_TITLE_CHARS) {
      return `标题不能超过 ${MAX_CONVERSATION_TITLE_CHARS} 字`
    }
    try {
      const updated = await assistantApi.renameConversation(id, title)
      conversations.value = conversations.value
        .map((item) =>
          item.id === id
            ? { ...item, title: updated.title, updated_at: updated.updated_at }
            : item,
        )
        .sort((left, right) => right.updated_at.localeCompare(left.updated_at))
      const detail = currentDetail.value
      if (detail?.conversation.id === id) {
        currentDetail.value = {
          ...detail,
          conversation: {
            ...detail.conversation,
            title: updated.title,
            updated_at: updated.updated_at,
          },
        }
      }
      return null
    } catch (error) {
      return parseAssistantError(error).message
    }
  }

  async function deleteConversation(conversationId: string): Promise<string | null> {
    const id = conversationId.trim()
    if (!id) return '会话不存在'
    if (activeRuns.value[id]) return '当前会话正在生成回答，请先停止后再删除'
    deletingConversationId.value = id
    try {
      await assistantApi.deleteConversation(id)
      conversations.value = conversations.value.filter((item) => item.id !== id)
      if (currentConversationId.value === id) {
        detailRequestToken += 1
        currentConversationId.value = null
        currentDetail.value = null
        detailError.value = ''
        detailLoading.value = false
        const next = conversations.value[0]
        if (next) {
          currentConversationId.value = next.id
          detailLoading.value = true
          await loadDetail(next.id)
        }
      }
      return null
    } catch (error) {
      const info = parseAssistantError(error)
      if (info.code === 'CHAT_RUN_ACTIVE') return '当前会话正在生成回答，请先停止后再删除'
      return info.message
    } finally {
      if (deletingConversationId.value === id) deletingConversationId.value = null
    }
  }

  async function selectProvider(providerId: string): Promise<string | null> {
    const provider = eligibleProviders.value.find((item) => item.id === providerId)
    if (!provider) return '所选对话模型不可用'
    if (savingProviderId.value) return '正在保存对话模型设置'
    savingProviderId.value = true
    actionError.value = null
    try {
      const updated = await ragApi.updateBackendSettings({
        chat: { default_provider_id: providerId },
      })
      if (backendSettings.value) {
        backendSettings.value = { ...backendSettings.value, chat: updated.chat }
      }
      selectedProviderId.value = providerId
      if (mode.value === 'agent' && !providerSupportsAgent(provider)) mode.value = 'qa'
      return null
    } catch (error) {
      const info = parseAssistantError(error)
      actionError.value = info
      return info.message
    } finally {
      savingProviderId.value = false
    }
  }

  function setMode(nextMode: ChatMode): boolean {
    if (nextMode === 'agent' && !canUseAgent.value) return false
    mode.value = nextMode
    return true
  }

  function applyRouteQuery(queryMode: string | null, knowledgePointId: string | null): boolean {
    const kp = knowledgePointId?.trim() ?? ''
    contextKnowledgePointId.value = kp || null
    if (queryMode === 'agent') return setMode('agent')
    if (queryMode === 'qa') {
      mode.value = 'qa'
      return true
    }
    return true
  }

  function clearActionError() {
    actionError.value = null
  }

  async function sendMessage(
    rawContent: string,
    mentions: readonly ChatMentionInput[] = [],
  ): Promise<boolean> {
    const validationError = validateAssistantDraft(rawContent)
    if (validationError) {
      actionError.value = { code: 'VALIDATION_FAILED', message: validationError }
      return false
    }
    const mentionError = validateMentionsForSend(rawContent, mentions, { mode: mode.value })
    if (mentionError) {
      actionError.value = mentionError
      return false
    }
    if (sending.value) return false
    const requestedConversationId = currentConversationId.value
    if (requestedConversationId && activeRuns.value[requestedConversationId]) {
      actionError.value = {
        code: 'CHAT_RUN_ACTIVE',
        message: '当前会话已有运行中的回答，请先停止或等待完成',
      }
      return false
    }
    if (chatBlockReason.value) {
      const gate = cloudGate.value
      let code = 'CHAT_PROVIDER_REQUIRED'
      if (providersError.value) code = 'CHAT_PROVIDER_UNAVAILABLE'
      else if (gate) code = gate.code
      else if (selectedProvider.value) code = 'CHAT_PROVIDER_UNAVAILABLE'
      actionError.value = { code, message: chatBlockReason.value }
      return false
    }

    const provider = selectedProvider.value
    if (!provider) return false
    actionError.value = null
    sending.value = true
    try {
      const options: ChatRunOptions = {
        mode: mode.value,
        providerId: provider.id,
        useRetrieval: true,
        context: contextKnowledgePointId.value
          ? { knowledgePointId: contextKnowledgePointId.value }
          : undefined,
        ...(mentions.length > 0 ? { mentions: [...mentions] } : {}),
      }
      const result = await assistantApi.startRun({
        conversationId: requestedConversationId,
        content: rawContent,
        options,
      })
      const conversationId = result.conversation_id
      const existing = activeRuns.value[conversationId]
      const sameRun = existing?.runId === result.run_id
      const nextRun: ActiveChatRun = {
        runId: result.run_id,
        conversationId,
        userMessageId: result.user_message_id,
        assistantMessageId: result.assistant_message_id,
        mode: sameRun ? existing!.mode : (options.mode ?? 'qa'),
        providerId: sameRun ? existing!.providerId : provider.id,
        providerLabel: sameRun ? existing!.providerLabel : provider.label,
        model: sameRun ? existing!.model : provider.model,
        status: sameRun ? existing!.status : 'streaming',
        retrievalStatus: sameRun ? existing!.retrievalStatus : 'ok',
        sources: sameRun ? existing!.sources : [],
        content: sameRun ? existing!.content : '',
        startedAt: sameRun ? existing!.startedAt : Date.now(),
      }
      setActiveRun(nextRun)

      const shouldFocus =
        requestedConversationId === null || currentConversationId.value === requestedConversationId
      if (shouldFocus) {
        if (
          currentConversationId.value !== conversationId ||
          currentDetail.value?.conversation.id !== conversationId
        ) {
          currentConversationId.value = conversationId
          currentDetail.value = null
        }
        await loadDetail(conversationId)
      }
      void loadConversations(true)
      return true
    } catch (error) {
      actionError.value = parseAssistantError(error)
      return false
    } finally {
      sending.value = false
    }
  }

  async function retryMessage(messageId: string): Promise<boolean> {
    const detail = currentDetail.value
    if (!detail) return false
    const index = detail.messages.findIndex((item) => item.id === messageId)
    if (index < 0) return false
    const assistant = detail.messages[index]
    if (!assistant || assistant.role !== 'assistant' || assistant.status !== 'error') return false

    let userContent: string | null = null
    let userMentions: ChatMentionInput[] = []
    for (let cursor = index - 1; cursor >= 0; cursor -= 1) {
      const candidate = detail.messages[cursor]
      if (candidate?.role === 'user') {
        userContent = candidate.content
        userMentions = fromMessageMentionsForRetry(candidate.mentions)
        break
      }
    }
    if (!userContent?.trim()) return false

    const targetMode: ChatMode = assistant.mode === 'agent' ? 'agent' : 'qa'
    if (targetMode === 'agent' && !canUseAgent.value) {
      actionError.value = {
        code: 'TOOL_CALLING_UNSUPPORTED',
        message: '当前对话模型不支持整理模式，请切换模型后重试',
      }
      return false
    }
    if (!setMode(targetMode)) return false
    return sendMessage(userContent, userMentions)
  }

  async function cancelCurrentRun(): Promise<boolean> {
    const conversationId = currentConversationId.value
    if (!conversationId) return false
    const run = activeRuns.value[conversationId]
    if (!run) return false
    if (run.status === 'stopping') return true

    setActiveRun({ ...run, status: 'stopping' })
    try {
      await assistantApi.cancelRun(run.runId)
      return true
    } catch (error) {
      const info = parseAssistantError(error)
      if (info.code === 'CHAT_RUN_NOT_FOUND') {
        removeActiveRun(conversationId, run.runId)
        if (currentConversationId.value === conversationId) {
          await loadDetail(conversationId, { silent: true })
        }
        return false
      }
      const latest = activeRuns.value[conversationId]
      if (latest?.runId === run.runId) {
        setActiveRun({ ...latest, status: 'streaming' })
      }
      actionError.value = info
      return false
    }
  }

  return {
    initialized,
    initializing,
    conversations,
    listLoading,
    listError,
    currentConversationId,
    currentDetail,
    detailLoading,
    detailError,
    providers,
    backendSettings,
    selectedProviderId,
    providersLoading,
    providersError,
    savingProviderId,
    eligibleProviders,
    selectedProvider,
    canUseAgent,
    agentDisabledReason,
    cloudGate,
    chatBlockReason,
    activeRuns,
    activeRun,
    sending,
    deletingConversationId,
    actionError,
    actionBusyIds,
    actionErrors,
    currentConversationTitle,
    currentAgentSteps,
    currentAgentStepSummary,
    mode,
    contextKnowledgePointId,
    ensureListeners,
    initialize,
    loadConversations,
    loadDetail,
    loadChatConfig,
    selectConversation,
    createConversation,
    renameConversation,
    deleteConversation,
    selectProvider,
    setMode,
    applyRouteQuery,
    clearActionError,
    sendMessage,
    retryMessage,
    cancelCurrentRun,
    applyAction,
    rejectAction,
    undoAction,
  }
})
