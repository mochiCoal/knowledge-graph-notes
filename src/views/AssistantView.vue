<script setup lang="ts">
import { computed, nextTick, onMounted, ref, shallowRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import AssistantComposer from '@/components/assistant/AssistantComposer.vue'
import AssistantConversationList from '@/components/assistant/AssistantConversationList.vue'
import AssistantMessageList from '@/components/assistant/AssistantMessageList.vue'
import AssistantTopBar from '@/components/assistant/AssistantTopBar.vue'
import AssistantMaterialPicker from '@/components/assistant/AssistantMaterialPicker.vue'
import AssistantMaterialSession from '@/components/assistant/AssistantMaterialSession.vue'
import { buildNoteRoute } from '@/utils/noteNavigation'
import type { MaterialScope } from '@/components/assistant/useMaterialStudy'
import { useNoteNavigation } from '@/composables/useNoteNavigation'
import { knowledgePointsApi } from '@/services/knowledgePoints'
import { notesApi } from '@/services/notes'
import { useAssistantStore } from '@/stores/assistant'
import type {
  ChatConversationSummary,
  ChatMentionInput,
  ChatMessageMention,
  ChatMode,
  ChatSource,
  MentionNoteStatus,
} from '@/types/assistant'
import {
  AI_ORGANIZE_DRAFT,
  getAssistantIndexNotice,
  parseAssistantRouteQuery,
  type AssistantMaterialTarget,
} from '@/utils/assistant'
import { computeMentionOffsets, normalizeMentionTitle } from '@/utils/assistantMentions'
import { resolveSourceNavigation } from '@/utils/assistantCitations'

const TARGET_NOTE_UNAVAILABLE_TEXT = '目标笔记已删除或不可用，请重新选择'

const route = useRoute()
const router = useRouter()
const assistant = useAssistantStore()
const noteNav = useNoteNavigation()

const topic = ref('')
watch(
  () => assistant.contextKnowledgePointId,
  async (id) => {
    topic.value = ''
    if (!id) return
    try {
      const { point } = await knowledgePointsApi.detail(id)
      if (assistant.contextKnowledgePointId === id) topic.value = point.title
    } catch {
      // 名称仅用于展示，获取失败时仍可使用原有的知识点上下文。
    }
  },
  { immediate: true },
)

const draft = ref('')
const draftMentions = ref<ChatMentionInput[]>([])
const routeNoteNotice = ref('')
const mobilePane = ref<'list' | 'chat'>('chat')
const composerRef = ref<InstanceType<typeof AssistantComposer> | null>(null)
const materialScope = shallowRef<MaterialScope>()
const picker = ref<AssistantMaterialTarget>()
const pendingMaterials = ref(!!parseAssistantRouteQuery(route.query).materials)
const materialMode = computed(() => !!materialScope.value || pendingMaterials.value)

function chooseMaterials(target: AssistantMaterialTarget) {
  if (assistant.activeRun || assistant.sending) {
    routeNoteNotice.value = '请先等待当前回答完成或停止生成，再选择资料'
    pendingMaterials.value = false
    return
  }
  mobilePane.value = 'chat'
  picker.value = target
}

function closePicker() {
  picker.value = undefined
  pendingMaterials.value = false
}

function exitMaterials() {
  closePicker()
  materialScope.value = undefined
  void nextTick(() => composerRef.value?.focus())
}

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
    Boolean(assistant.actionError) ||
    Boolean(routeNoteNotice.value),
)

interface TargetNoteContext {
  title: string
  status: MentionNoteStatus
  recent: boolean
}

const targetNoteContext = computed<TargetNoteContext | null>(() => {
  if (assistant.mode !== 'agent') return null
  if (draftMentions.value.length > 0) {
    const first = [...draftMentions.value].sort(
      (left, right) => left.startOffset - right.startOffset,
    )[0]
    const title = first ? normalizeMentionTitle(first.title) ?? first.title.trim() : ''
    if (!first || !title) return null
    return { title, status: 'available', recent: false }
  }
  if (draft.value.trim()) return null
  let latest: ChatMessageMention | null = null
  for (const message of messages.value) {
    if (message.role !== 'user') continue
    const target = (message.mentions ?? []).find((mention) => mention.role === 'target')
    if (target) latest = target
  }
  if (!latest) return null
  return { title: latest.note_title, status: latest.note_status, recent: true }
})

const deleteMessage = computed(() => {
  const target = deleteTarget.value
  if (!target) return ''
  const base = `确定删除对话「${target.title}」吗？会话中的消息记录会一并删除，且无法恢复。`
  return deleteError.value ? `删除失败：${deleteError.value}\n${base}` : base
})

let consumingQuery = false

async function loadRouteTargetNote(
  noteId: string,
  knowledgePointId: string | null,
): Promise<{ title: string } | null> {
  if (knowledgePointId) {
    try {
      const note = await notesApi.getNote(knowledgePointId, noteId)
      return note && note.id === noteId ? { title: note.title } : null
    } catch {
      return null
    }
  }
  try {
    const summaries = await notesApi.listNotes()
    const summary = summaries.find((item) => item.id === noteId)
    return summary ? { title: summary.title } : null
  } catch {
    return null
  }
}

async function consumeRouteQuery() {
  if (consumingQuery) return
  const parsed = parseAssistantRouteQuery(route.query as Record<string, unknown>)
  if (!parsed.hasAny) return
  consumingQuery = true
  try {
    if (parsed.materials) {
      pendingMaterials.value = true
      chooseMaterials(parsed.materials)
      await router.replace({ path: '/assistant' })
      return
    }
    if (materialMode.value || picker.value) exitMaterials()
    if (parsed.noteId) assistant.createConversation()
    assistant.applyRouteQuery(parsed.mode, parsed.knowledgePointId)
    routeNoteNotice.value = ''
    if (parsed.noteId) {
      const note = await loadRouteTargetNote(parsed.noteId, parsed.knowledgePointId)
      const title = note ? normalizeMentionTitle(note.title) : null
      if (title) {
        const body = parsed.draft ?? AI_ORGANIZE_DRAFT
        const serialized = computeMentionOffsets([
          { type: 'mention', mention: { noteId: parsed.noteId, title } },
          { type: 'text', text: ` ${body}` },
        ])
        draft.value = serialized.content
        draftMentions.value = serialized.mentions
        mobilePane.value = 'chat'
        void nextTick(() => composerRef.value?.focusAtEnd())
      } else {
        routeNoteNotice.value = TARGET_NOTE_UNAVAILABLE_TEXT
        draft.value = parsed.draft ?? ''
        draftMentions.value = []
        mobilePane.value = 'chat'
        if (draft.value) void nextTick(() => composerRef.value?.focus())
      }
    } else if (parsed.draft !== null) {
      draft.value = parsed.draft
      draftMentions.value = []
      mobilePane.value = 'chat'
      void nextTick(() => composerRef.value?.focus())
    }
    await router.replace({ path: '/assistant' })
  } finally {
    consumingQuery = false
  }
}

function goSettings(section: 'assistant' | 'intelligence') {
  void router.push({ path: '/settings', query: { section } })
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
  exitMaterials()
  draft.value = ''
  draftMentions.value = []
  routeNoteNotice.value = ''
  assistant.createConversation()
  mobilePane.value = 'chat'
  void nextTick(() => composerRef.value?.focus())
}

function selectConversation(conversationId: string) {
  exitMaterials()
  mobilePane.value = 'chat'
  void assistant.selectConversation(conversationId)
}

function handleProviderChange(providerId: string) {
  void assistant.selectProvider(providerId)
}

function handleModeChange(nextMode: ChatMode) {
  if (materialMode.value) {
    if (nextMode === 'qa') return
    exitMaterials()
  }
  assistant.setMode(nextMode)
}

function fillSamplePrompt(text: string) {
  draft.value = text
  draftMentions.value = []
  routeNoteNotice.value = ''
  mobilePane.value = 'chat'
  void nextTick(() => composerRef.value?.focus())
}

async function handleSend() {
  if (materialMode.value || picker.value) return
  const content = draft.value
  if (!content.trim()) return
  const mentions = draftMentions.value
  const started = await assistant.sendMessage(content, mentions)
  if (started) {
    draft.value = ''
    draftMentions.value = []
    routeNoteNotice.value = ''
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
  const pointId = source.knowledge_point_id?.trim() ?? ''
  if (pointId) {
    void noteNav.open(pointId, source.note_id?.trim() || undefined)
    return
  }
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
  () => route.query,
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
        :current-id="materialMode ? null : assistant.currentConversationId"
        :loading="assistant.listLoading"
        :error="assistant.listError"
        :deleting-id="assistant.deletingConversationId"
        @back="mobilePane = 'chat'"
        @create="openNewConversation"
        @select="selectConversation"
        @rename="openRename"
        @delete="openDelete"
        @retry="retryList"
      />
    </div>

    <section class="assistant-page__main" aria-label="学习助手对话区">
      <AssistantTopBar
        :title="materialMode ? '基于资料提问' : conversationTitle"
        :mode="materialMode ? 'qa' : assistant.mode"
        :can-use-agent="assistant.canUseAgent"
        :agent-disabled-reason="assistant.agentDisabledReason"
        :agent-hint="materialMode ? '' : agentHint"
        :providers="assistant.eligibleProviders"
        :selected-provider-id="assistant.selectedProviderId"
        :providers-loading="assistant.providersLoading"
        :saving-provider="assistant.savingProviderId"
        :topic="topic"
        :context-knowledge-point-id="materialMode ? null : assistant.contextKnowledgePointId"
        :target-note-title="materialMode ? undefined : targetNoteContext?.title"
        :target-note-status="targetNoteContext?.status"
        :target-note-recent="targetNoteContext?.recent"
        @toggle-conversations="mobilePane = 'list'"
        @mode-change="handleModeChange"
        @provider-change="handleProviderChange"
      />

      <div v-if="hasNotices" class="assistant-page__notices">
        <div v-if="providerGuideVisible" class="assistant-guide" role="status">
          <div class="assistant-guide__body">
            <strong>尚未配置对话模型</strong>
            <p>可选本地 Ollama 或兼容 OpenAI 的服务。</p>
          </div>
          <button class="primary-button assistant-guide__btn" type="button" @click="goSettings('assistant')">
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
          <button class="ghost-button assistant-banner__btn" type="button" @click="goSettings('intelligence')">
            前往设置
          </button>
        </div>

        <div v-if="routeNoteNotice && !materialMode" class="assistant-banner assistant-banner--warning" role="alert">
          <AppIcon name="alert" :size="15" />
          <span class="assistant-banner__text">{{ routeNoteNotice }}</span>
          <button class="assistant-banner__dismiss" type="button" @click="routeNoteNotice = ''">
            关闭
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

      <AssistantMaterialSession
        v-if="materialScope"
        :scope="materialScope"
        :provider-id="assistant.selectedProviderId"
        :provider-busy="assistant.savingProviderId || assistant.providersLoading"
        :blocked="Boolean(assistant.chatBlockReason)"
        @change="chooseMaterials({})"
        @exit="exitMaterials"
        @view="(saved, type) => router.push(type === 'note' ? buildNoteRoute(saved.point_id, saved.note_id)
          : { name: 'knowledge-points', params: { courseId: saved.course_id }, query: { point: saved.point_id } })"
      />
      <AssistantMessageList
        v-else-if="!pendingMaterials"
        :messages="messages"
        :topic="topic"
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

      <div v-if="!materialMode" class="assistant-page__composer">
        <p v-if="retrievalNotice" class="assistant-retrieval-hint" role="note">
          <AppIcon name="alert" :size="13" />
          <span>{{ retrievalNotice }}</span>
        </p>

        <AssistantComposer
          ref="composerRef"
          v-model="draft"
          :mentions="draftMentions"
          :mode="assistant.mode"
          :busy="isBusy"
          :stopping="isStopping"
          :sending="assistant.sending"
          :disabled="Boolean(assistant.chatBlockReason)"
          :disabled-reason="assistant.chatBlockReason"
          @send="handleSend"
          @select-materials="chooseMaterials({})"
          @update:mentions="draftMentions = $event"
          @stop="handleStop"
        />
      </div>
    </section>

    <AssistantMaterialPicker v-if="picker" :key="JSON.stringify(picker)" :target="picker" :current="materialScope"
      @close="closePicker" @select="materialScope = $event; closePicker()" @library="router.push('/materials')" />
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
  container: assistant / inline-size;
  display: flex;
  width: 100%;
  height: 100%;
  overflow: hidden;
  background: var(--color-surface);
}

.assistant-page__sidebar {
  display: grid;
  flex: 0 0 clamp(232px, 18cqi, 340px);
  min-width: 0;
  min-height: 0;
}

.assistant-page__main {
  container: chat / inline-size;
  display: flex;
  flex: 1;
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

/* 会话列和聊天区共用同一断点，切换全局导航时也会重新计算。 */
@container assistant (max-width: 820px) {
  .assistant-page__sidebar {
    display: none;
    flex-basis: 100%;
  }

  .assistant-page.is-mobile-list .assistant-page__sidebar {
    display: grid;
  }

  .assistant-page.is-mobile-list .assistant-page__main {
    display: none;
  }
}

@container chat (max-width: 520px) {
  .assistant-page__notices {
    padding: 8px 12px 0;
  }

  .assistant-banner {
    flex-wrap: wrap;
  }

  .assistant-banner__code {
    max-width: 100%;
    overflow-wrap: anywhere;
  }

  .assistant-retrieval-hint {
    padding: 7px 12px;
  }
}
</style>
