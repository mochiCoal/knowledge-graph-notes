<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import AssistantComposer from '@/components/assistant/AssistantComposer.vue'
import AssistantConversationList from '@/components/assistant/AssistantConversationList.vue'
import AssistantMessageList from '@/components/assistant/AssistantMessageList.vue'
import AssistantTopBar from '@/components/assistant/AssistantTopBar.vue'
import { useAssistantStore } from '@/stores/assistant'
import type { ChatConversationSummary, ChatMode, ChatSource } from '@/types/assistant'
import { getAssistantIndexNotice, parseAssistantRouteQuery } from '@/utils/assistant'
import { resolveSourceNavigation } from '@/utils/assistantCitations'

const route = useRoute()
const router = useRouter()
const assistant = useAssistantStore()

const draft = ref('')
const mobilePane = ref<'list' | 'chat'>('chat')
const composerRef = ref<InstanceType<typeof AssistantComposer> | null>(null)

const renameOpen = ref(false)
const renameTarget = ref<ChatConversationSummary | null>(null)
const renameTitle = ref('')
const renameError = ref('')
const renameBusy = ref(false)
const renameInputRef = ref<HTMLInputElement | null>(null)

const deleteTarget = ref<ChatConversationSummary | null>(null)
const deleteError = ref('')
const deleteBusy = ref(false)

const messages = computed(() => assistant.currentDetail?.messages ?? [])
const conversationTitle = computed(() =>
  assistant.currentConversationId ? assistant.currentConversationTitle : '新对话',
)
const isBusy = computed(() => assistant.activeRun !== null)
const isStopping = computed(() => assistant.activeRun?.status === 'stopping')
const agentHint = computed(() =>
  assistant.selectedProvider && !assistant.canUseAgent ? assistant.agentDisabledReason : '',
)
const retrievalNotice = computed(() => getAssistantIndexNotice(assistant.backendSettings))
const providerGuideVisible = computed(
  () =>
    !assistant.providersLoading &&
    !assistant.providersError &&
    assistant.eligibleProviders.length === 0,
)
const cloudGateVisible = computed(
  () => Boolean(assistant.selectedProvider && assistant.cloudGate),
)
const hasNotices = computed(
  () =>
    providerGuideVisible.value ||
    Boolean(assistant.providersError) ||
    cloudGateVisible.value ||
    Boolean(assistant.actionError),
)

const deleteMessage = computed(() => {
  const target = deleteTarget.value
  if (!target) return ''
  const base = `确定删除对话「${target.title}」吗？会话中的消息记录会一并删除，且无法恢复。`
  return deleteError.value ? `删除失败：${deleteError.value}\n${base}` : base
})

let consumingQuery = false

async function consumeRouteQuery() {
  if (consumingQuery) return
  const parsed = parseAssistantRouteQuery(route.query as Record<string, unknown>)
  if (!parsed.hasAny) return
  consumingQuery = true
  try {
    assistant.applyRouteQuery(parsed.mode, parsed.knowledgePointId)
    if (parsed.draft !== null) {
      draft.value = parsed.draft
      mobilePane.value = 'chat'
      void nextTick(() => composerRef.value?.focus())
    }
    await router.replace({ path: '/assistant' })
  } finally {
    consumingQuery = false
  }
}

function goSettings() {
  void router.push('/settings')
}

function retryList() {
  void assistant.loadConversations()
}

function reloadConfig() {
  void assistant.loadChatConfig()
}

function reloadDetail() {
  if (assistant.currentConversationId) {
    void assistant.loadDetail(assistant.currentConversationId)
  }
}

function openNewConversation() {
  draft.value = ''
  assistant.createConversation()
  mobilePane.value = 'chat'
  void nextTick(() => composerRef.value?.focus())
}

function selectConversation(conversationId: string) {
  mobilePane.value = 'chat'
  void assistant.selectConversation(conversationId)
}

function handleProviderChange(providerId: string) {
  void assistant.selectProvider(providerId)
}

function handleModeChange(nextMode: ChatMode) {
  assistant.setMode(nextMode)
}

function fillSamplePrompt(text: string) {
  draft.value = text
  mobilePane.value = 'chat'
  void nextTick(() => composerRef.value?.focus())
}

async function handleSend() {
  const content = draft.value
  if (!content.trim()) return
  const started = await assistant.sendMessage(content)
  if (started) {
    draft.value = ''
    void nextTick(() => composerRef.value?.focus())
  }
}

function handleStop() {
  void assistant.cancelCurrentRun()
}

function handleRetry(messageId: string) {
  void assistant.retryMessage(messageId)
}

function handleSourceNavigate(source: ChatSource) {
  const target = resolveSourceNavigation(source)
  if (target) void router.push(target)
}

function handleApplyAction(actionId: string) {
  void assistant.applyAction(actionId)
}

function handleRejectAction(actionId: string) {
  void assistant.rejectAction(actionId)
}

function handleUndoAction(actionId: string) {
  void assistant.undoAction(actionId)
}

function openRename(conversation: ChatConversationSummary) {
  renameTarget.value = conversation
  renameTitle.value = conversation.title
  renameError.value = ''
  renameOpen.value = true
  void nextTick(() => renameInputRef.value?.focus())
}

function closeRename() {
  if (renameBusy.value) return
  renameOpen.value = false
  renameTarget.value = null
  renameError.value = ''
}

async function submitRename() {
  const target = renameTarget.value
  if (!target || renameBusy.value) return
  renameBusy.value = true
  renameError.value = ''
  const error = await assistant.renameConversation(target.id, renameTitle.value)
  renameBusy.value = false
  if (error) {
    renameError.value = error
    return
  }
  renameOpen.value = false
  renameTarget.value = null
}

function openDelete(conversation: ChatConversationSummary) {
  deleteError.value = ''
  deleteTarget.value = conversation
}

function closeDelete() {
  if (deleteBusy.value) return
  deleteTarget.value = null
  deleteError.value = ''
}

async function confirmDelete() {
  const target = deleteTarget.value
  if (!target || deleteBusy.value) return
  deleteBusy.value = true
  deleteError.value = ''
  const error = await assistant.deleteConversation(target.id)
  deleteBusy.value = false
  if (error) {
    deleteError.value = error
    return
  }
  deleteTarget.value = null
}

onMounted(async () => {
  await assistant.initialize()
  await consumeRouteQuery()
  if (!assistant.currentConversationId) {
    void nextTick(() => composerRef.value?.focus())
  }
})

watch(
  () => [route.query.mode, route.query.kp, route.query.draft],
  () => {
    if (!assistant.initialized) return
    void consumeRouteQuery()
  },
)
</script>

<template>
  <div class="assistant-page" :class="{ 'is-mobile-list': mobilePane === 'list' }">
    <div class="assistant-page__sidebar">
      <AssistantConversationList
        :conversations="assistant.conversations"
        :current-id="assistant.currentConversationId"
        :loading="assistant.listLoading"
        :error="assistant.listError"
        :deleting-id="assistant.deletingConversationId"
        @create="openNewConversation"
        @select="selectConversation"
        @rename="openRename"
        @delete="openDelete"
        @retry="retryList"
      />
    </div>

    <section class="assistant-page__main" aria-label="学习助手对话区">
      <AssistantTopBar
        :title="conversationTitle"
        :mode="assistant.mode"
        :can-use-agent="assistant.canUseAgent"
        :agent-disabled-reason="assistant.agentDisabledReason"
        :agent-hint="agentHint"
        :providers="assistant.eligibleProviders"
        :selected-provider-id="assistant.selectedProviderId"
        :providers-loading="assistant.providersLoading"
        :saving-provider="assistant.savingProviderId"
        :context-knowledge-point-id="assistant.contextKnowledgePointId"
        @toggle-conversations="mobilePane = 'list'"
        @mode-change="handleModeChange"
        @provider-change="handleProviderChange"
      />

      <div v-if="hasNotices" class="assistant-page__notices">
        <div v-if="providerGuideVisible" class="assistant-guide" role="status">
          <span class="assistant-guide__icon">
            <AppIcon name="assistant" :size="20" />
          </span>
          <div class="assistant-guide__body">
            <strong>尚未配置对话模型</strong>
            <p>请先在设置中配置本地 Ollama 或 OpenAI 兼容服务，再开始与学习助手对话。</p>
          </div>
          <button class="primary-button assistant-guide__btn" type="button" @click="goSettings">
            前往设置
          </button>
        </div>

        <div v-if="assistant.providersError" class="assistant-banner assistant-banner--error" role="alert">
          <AppIcon name="alert" :size="15" />
          <span class="assistant-banner__text">
            读取对话模型配置失败：{{ assistant.providersError }}
          </span>
          <button class="ghost-button assistant-banner__btn" type="button" @click="reloadConfig">
            重试
          </button>
        </div>

        <div v-if="cloudGateVisible && assistant.cloudGate" class="assistant-banner assistant-banner--warning" role="status">
          <AppIcon name="alert" :size="15" />
          <span class="assistant-banner__text">{{ assistant.cloudGate.message }}</span>
          <button class="ghost-button assistant-banner__btn" type="button" @click="goSettings">
            前往设置
          </button>
        </div>

        <div v-if="assistant.actionError" class="assistant-banner assistant-banner--error" role="alert">
          <AppIcon name="alert" :size="15" />
          <span class="assistant-banner__text">{{ assistant.actionError.message }}</span>
          <code v-if="assistant.actionError.code" class="assistant-banner__code">
            {{ assistant.actionError.code }}
          </code>
          <button class="assistant-banner__dismiss" type="button" @click="assistant.clearActionError()">
            关闭
          </button>
        </div>
      </div>

      <AssistantMessageList
        :messages="messages"
        :conversation-id="assistant.currentConversationId"
        :loading="assistant.detailLoading"
        :error="assistant.detailError"
        :active-run="assistant.activeRun"
        :action-busy-ids="assistant.actionBusyIds"
        :action-errors="assistant.actionErrors"
        :steps="assistant.currentAgentSteps"
        :step-summary="assistant.currentAgentStepSummary"
        @retry="handleRetry"
        @navigate-source="handleSourceNavigate"
        @sample-prompt="fillSamplePrompt"
        @reload="reloadDetail"
        @apply-action="handleApplyAction"
        @reject-action="handleRejectAction"
        @undo-action="handleUndoAction"
      />

      <div class="assistant-page__composer">
        <p v-if="retrievalNotice" class="assistant-retrieval-hint" role="note">
          <AppIcon name="alert" :size="13" />
          <span>{{ retrievalNotice }}</span>
        </p>

        <AssistantComposer
          ref="composerRef"
          v-model="draft"
          :mode="assistant.mode"
          :busy="isBusy"
          :stopping="isStopping"
          :sending="assistant.sending"
          :disabled="Boolean(assistant.chatBlockReason)"
          :disabled-reason="assistant.chatBlockReason"
          @send="handleSend"
          @stop="handleStop"
        />
      </div>
    </section>

    <BaseModal :open="renameOpen" title="重命名对话" :width="420" @close="closeRename">
      <form class="rename-form" @submit.prevent="submitRename">
        <label class="rename-form__label" for="assistant-rename-input">
          <span>对话标题</span>
          <input
            id="assistant-rename-input"
            ref="renameInputRef"
            v-model="renameTitle"
            class="input"
            type="text"
            placeholder="输入新的对话标题"
            :disabled="renameBusy"
          />
        </label>
        <p v-if="renameError" class="rename-form__error" role="alert">{{ renameError }}</p>
      </form>

      <template #footer>
        <button type="button" class="ghost-button" :disabled="renameBusy" @click="closeRename">
          取消
        </button>
        <button
          type="button"
          class="primary-button"
          :disabled="renameBusy"
          @click="submitRename"
        >
          {{ renameBusy ? '保存中…' : '保存' }}
        </button>
      </template>
    </BaseModal>

    <ConfirmDialog
      :open="deleteTarget !== null"
      title="删除对话"
      :message="deleteMessage"
      confirm-text="删除"
      confirm-tone="danger"
      :busy="deleteBusy"
      @cancel="closeDelete"
      @confirm="confirmDelete"
    />
  </div>
</template>

<style scoped>
.assistant-page {
  display: grid;
  grid-template-columns: 264px minmax(0, 1fr);
  width: 100%;
  height: calc(100dvh - 176px);
  min-height: 460px;
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-sm);
}

.assistant-page__sidebar {
  display: grid;
  min-width: 0;
  min-height: 0;
}

.assistant-page__main {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--color-bg);
}

.assistant-page__notices {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  gap: 8px;
  padding: 10px 16px 0;
  max-height: 42%;
  overflow-y: auto;
}

.assistant-guide {
  display: flex;
  flex-wrap: wrap;
  gap: 10px 12px;
  align-items: center;
  padding: 12px 14px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.assistant-guide__icon {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 36px;
  height: 36px;
  color: var(--color-accent);
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 10px;
}

.assistant-guide__body {
  flex: 1 1 220px;
  min-width: 0;
}

.assistant-guide__body strong {
  display: block;
  color: var(--color-text);
  font-size: 13px;
  font-weight: 600;
}

.assistant-guide__body p {
  margin: 3px 0 0;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.assistant-guide__btn {
  flex: 0 0 auto;
  height: 30px;
  padding: 0 12px;
  font-size: 12px;
}

.assistant-banner {
  display: flex;
  gap: 8px;
  align-items: center;
  padding: 8px 10px;
  font-size: 12px;
  line-height: 1.5;
  border-radius: var(--radius-sm);
}

.assistant-banner--error {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.assistant-banner--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
}

.assistant-banner > svg {
  flex: 0 0 auto;
}

.assistant-banner__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.assistant-banner__code {
  flex: 0 0 auto;
  padding: 1px 5px;
  color: inherit;
  font-family: var(--font-mono);
  font-size: 10px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 4px;
}

.assistant-banner__btn {
  flex: 0 0 auto;
  height: 26px;
  padding: 0 9px;
  font-size: 11.5px;
}

.assistant-banner__dismiss {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 11.5px;
  cursor: pointer;
  background: transparent;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.assistant-page__composer {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  min-width: 0;
}

.assistant-retrieval-hint {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  margin: 0;
  padding: 8px 16px;
  color: var(--color-warning);
  font-size: 11.5px;
  line-height: 1.5;
  background: var(--color-warning-soft);
  border-top: 1px solid var(--color-border);
}

.assistant-retrieval-hint svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.rename-form {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.rename-form__label {
  display: flex;
  flex-direction: column;
  gap: 6px;
  color: var(--color-text-secondary);
  font-size: 12px;
}

.rename-form__error {
  margin: 0;
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

@media (max-width: 960px) {
  .assistant-page {
    grid-template-columns: minmax(0, 1fr);
  }

  .assistant-page__sidebar {
    display: none;
  }

  .assistant-page.is-mobile-list .assistant-page__sidebar {
    display: grid;
  }

  .assistant-page.is-mobile-list .assistant-page__main {
    display: none;
  }
}

@media (max-width: 800px) {
  .assistant-page {
    height: calc(100dvh - 168px);
    min-height: 420px;
  }
}

@media (max-width: 520px) {
  .assistant-page {
    height: calc(100dvh - 156px);
    min-height: 380px;
  }

  .assistant-page__notices {
    padding: 8px 12px 0;
  }

  .assistant-retrieval-hint {
    padding: 7px 12px;
  }
}
</style>
