<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import RowMenu from '@/components/common/RowMenu.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import CloudConsentDialog from '@/components/settings/CloudConsentDialog.vue'
import CloudProfileFormDialog from '@/components/settings/CloudProfileFormDialog.vue'
import CloudProviderDialog from '@/components/settings/CloudProviderDialog.vue'
import IndexProfileFormDialog from '@/components/settings/IndexProfileFormDialog.vue'
import { coursesApi } from '@/services/courses'
import { listenIndexFinished, listenIndexProgress, parseRagError, ragApi } from '@/services/rag'
import { tagsApi } from '@/services/tags'
import type { Course, Tag } from '@/types'
import type {
  BackendSettingsView,
  CloudScopePreview,
  EmbeddingProfileView,
  IndexBuildMode,
  IndexBuildTask,
  IndexFinishedEvent,
  IndexTaskProgress,
  InferenceProvider,
  RetrievalRouting,
} from '@/types/rag'
import { formatDate, formatNumber } from '@/utils/format'
import {
  buildSwitchConfirmMessage,
  clampPercent,
  formatBuildMode,
  formatBuildPhase,
  formatEta,
  formatLastIndexedAt,
  formatProgressCounts,
  formatProgressPercent,
  getDeleteAvailability,
  getEditAvailability,
  getIndexStatusPresentation,
  getProfileStatusHint,
  getRebuildAvailability,
  getResumeAvailability,
  resolveSwitchPlan,
} from '@/utils/ragIndex'
import {
  CLOUD_FULLTEXT_NOTICE,
  CLOUD_NO_AUTO_UPLOAD_COPY,
  RETRIEVAL_ROUTING_OPTIONS,
  REVOKE_CONSENT_MESSAGE,
  ROUTING_SCOPE_NOTE,
  SCOPE_ALL_SUMMARY,
  buildManualRefreshConfirmMessage,
  formatCloudPreviewLines,
  getCloudBindingAvailability,
  getCloudBuildAvailability,
  getCloudDeleteAvailability,
  getCloudGateMessage,
  getCloudProfileStatusHint,
  getCloudResumeAvailability,
  getManualRefreshAvailability,
  getProfileScopeSummary,
  getRagErrorGuidance,
  getRequestGateMessage,
  getRoutingDisabledReason,
  getRoutingLabel,
  getRoutingDescription,
  isCloudProfile,
  isRoutingSelectable,
  listProgressEntries,
  maskBaseUrl,
  mergeProgressEvent,
  removeProgressEntry,
  resolveCloudManualRefreshPlan,
  summarizeEffectiveRouting,
  syncProgressWithTasks,
  type ProgressMap,
} from '@/utils/ragRouting'

type ConfirmState =
  | {
      kind: 'switch'
      profileId: string
      label: string
      mode: IndexBuildMode
      message: string
    }
  | { kind: 'cancel'; taskId: string | null; label: string; message: string }
  | { kind: 'deleteLocal'; profileId: string; label: string; message: string }
  | { kind: 'deleteCloud'; profileId: string; label: string; message: string }
  | { kind: 'unbindCloud'; message: string }
  | { kind: 'revokeConsent'; message: string }
  | {
      kind: 'manualRefresh'
      profileId: string
      label: string
      mode: IndexBuildMode
      fullScan: boolean
      message: string
    }
  | { kind: 'deleteProvider'; providerId: string; label: string; message: string }
  | { kind: 'clearProviderKey'; providerId: string; label: string; message: string }

interface ConsentContext {
  providerLabel: string
  baseUrl: string
  model: string
  scopeSummary: string
}

const loading = ref(true)
const loadError = ref('')
const errorMessage = ref('')
const errorCode = ref<string | null>(null)
const noticeMessage = ref('')
const settings = ref<BackendSettingsView | null>(null)
const profiles = ref<EmbeddingProfileView[]>([])
const providers = ref<InferenceProvider[]>([])
const courses = ref<Course[]>([])
const tags = ref<Tag[]>([])
const cloudPreview = ref<CloudScopePreview | null>(null)
const previewError = ref('')
const progressMap = ref<ProgressMap>({})
const busyActionKey = ref<string | null>(null)
const confirmState = ref<ConfirmState | null>(null)
const formOpen = ref(false)
const editingProfile = ref<EmbeddingProfileView | null>(null)

const managerTitles = {
  local: '管理本地索引',
  cloud: '管理云端服务',
  privacy: '隐私与数据范围',
}
const manager = ref<keyof typeof managerTitles | null>(null)
const rowMenu = ref<InstanceType<typeof RowMenu> | null>(null)

function openCloudManager() {
  manager.value = 'cloud'
}

defineExpose({ openCloudManager })

const providerFormOpen = ref(false)
const editingProvider = ref<InferenceProvider | null>(null)
const cloudProfileFormOpen = ref(false)
const editingCloudProfile = ref<EmbeddingProfileView | null>(null)
const consentDialogOpen = ref(false)
const consentPreviewLoading = ref(false)
const consentPreviewError = ref('')
const consentPreview = ref<CloudScopePreview | null>(null)
const consentBusy = ref(false)
const consentError = ref('')
const consentErrorGuidance = ref('')
const consentContext = ref<ConsentContext | null>(null)

let unlistenProgress: UnlistenFn | null = null
let unlistenFinished: UnlistenFn | null = null
let disposed = false

const isBusy = computed(() => busyActionKey.value !== null)
const localProfiles = computed(() => profiles.value.filter((profile) => !isCloudProfile(profile)))
const cloudProfiles = computed(() => profiles.value.filter((profile) => isCloudProfile(profile)))
const activeProfile = computed(
  () => localProfiles.value.find((profile) => profile.is_active) ?? null,
)
const activePresentation = computed(() =>
  getIndexStatusPresentation(activeProfile.value?.status ?? 'absent'),
)
const activeHint = computed(() =>
  activeProfile.value ? getProfileStatusHint(activeProfile.value) : '',
)
const boundCloudProfile = computed(
  () =>
    cloudProfiles.value.find((profile) => profile.is_cloud_bound) ??
    cloudProfiles.value.find(
      (profile) => profile.id === settings.value?.retrieval_status.cloud_profile_id,
    ) ??
    null,
)
const retrievalStatus = computed(() => settings.value?.retrieval_status ?? null)
const cloudConsent = computed(
  () =>
    Boolean(settings.value?.privacy.cloud_consent_at?.trim()) ||
    retrievalStatus.value?.cloud_consent === true,
)
const cloudEnabled = computed(() => settings.value?.chat.cloud_enabled === true)
const cloudProviders = computed(() =>
  providers.value.filter((provider) => provider.kind === 'openai_compatible'),
)
const boundProvider = computed(() =>
  boundCloudProfile.value
    ? (providers.value.find((provider) => provider.id === boundCloudProfile.value?.provider_id) ??
      null)
    : null,
)
const boundCredentialMissing = computed(
  () => boundProvider.value?.kind === 'openai_compatible' && !boundProvider.value.has_api_key,
)
const cloudGate = computed(() =>
  getCloudGateMessage({
    cloudConsent: cloudConsent.value,
    cloudEnabled: cloudEnabled.value,
    cloudBound: Boolean(boundCloudProfile.value),
    credentialMissing: boundCredentialMissing.value,
  }),
)
const routingState = computed(() => ({
  cloudConsent: cloudConsent.value,
  cloudEnabled: cloudEnabled.value,
}))
const routingSummary = computed(() =>
  retrievalStatus.value ? summarizeEffectiveRouting(retrievalStatus.value) : null,
)
const previewTargetProfile = computed(
  () => boundCloudProfile.value ?? cloudProfiles.value[0] ?? null,
)
const previewLines = computed(() =>
  cloudPreview.value ? formatCloudPreviewLines(cloudPreview.value) : null,
)

const cloudReady = computed(() => cloudConsent.value && cloudEnabled.value)
const setupProvider = computed(() =>
  cloudProviders.value.find((provider) => provider.has_api_key) ?? cloudProviders.value[0],
)
const cloudPresentation = computed(() =>
  getIndexStatusPresentation(boundCloudProfile.value?.status ?? 'absent'),
)
const routingHint = computed(() => {
  if (!settings.value) return ''
  if (!cloudReady.value) return '在本机检索。开启云端服务后可选择其他方式。'
  if (!boundCloudProfile.value) return '当前仅在本机检索。绑定云端索引后即可使用云端结果。'
  return getRoutingDescription(settings.value.retrieval.routing)
})

function onCloudSwitch() {
  if (cloudEnabled.value) return toggleCloudEnabled(false)
  if (!cloudConsent.value && !setupProvider.value?.has_api_key) return openCloudManager()
  return enableCloud()
}

function showLocalActions(event: MouseEvent, profile: EmbeddingProfileView) {
  rowMenu.value?.open(event, [
    { label: '编辑配置', icon: 'pencil', disabled: !!editTitle(profile), run: () => openEdit(profile) },
    { label: '删除配置', icon: 'trash', danger: true, disabled: !!deleteTitle(profile), run: () => requestDeleteLocal(profile) },
  ])
}

function showCloudActions(event: MouseEvent, profile: EmbeddingProfileView) {
  rowMenu.value?.open(event, [
    { label: '编辑范围与标签', icon: 'pencil', disabled: isProfileRunning(profile.id), run: () => openEditCloudProfile(profile) },
    ...(profile.is_cloud_bound ? [{
      label: '解绑索引', icon: 'link' as const, disabled: isProfileRunning(profile.id), run: requestUnbindCloud,
    }] : []),
    { label: '删除配置', icon: 'trash', danger: true, disabled: !cloudDeleteAvailability(profile).allowed, run: () => requestDeleteCloud(profile) },
  ])
}

function showProviderActions(event: MouseEvent, provider: InferenceProvider) {
  rowMenu.value?.open(event, [
    { label: '清除 API Key', icon: 'x', disabled: !provider.has_api_key, danger: true, run: () => requestClearProviderKey(provider) },
    { label: '删除服务', icon: 'trash', danger: true, run: () => requestDeleteProvider(provider) },
  ])
}


const progressEntries = computed(() => listProgressEntries(progressMap.value))
const localProgressEntries = computed(() => {
  const cloudIds = new Set(cloudProfiles.value.map((profile) => profile.id))
  return progressEntries.value.filter((entry) => !cloudIds.has(entry.profile_id))
})
const hasLocalRunningTask = computed(
  () =>
    localProgressEntries.value.length > 0 ||
    localProfiles.value.some((profile) => profile.status === 'building'),
)
const defaultChunkSize = computed(() => settings.value?.embedding.chunk_size ?? 400)
const defaultChunkOverlap = computed(() => settings.value?.embedding.chunk_overlap ?? 50)
const errorGuidance = computed(() => getRagErrorGuidance(errorCode.value))
const errorGuideActionText = computed(() => {
  if (errorCode.value === 'CONSENT_REQUIRED') return '去授权'
  if (errorCode.value === 'CLOUD_NOT_ENABLED') return '去启用'
  return ''
})

const confirmOpen = computed(() => confirmState.value !== null)
const confirmTitle = computed(() => {
  const state = confirmState.value
  if (!state) return ''
  switch (state.kind) {
    case 'switch':
      return '切换索引配置'
    case 'cancel':
      return '取消构建'
    case 'deleteLocal':
      return '删除索引配置'
    case 'deleteCloud':
      return '删除云端配置'
    case 'unbindCloud':
      return '解绑云端索引'
    case 'revokeConsent':
      return '撤销云端授权'
    case 'manualRefresh':
      return state.mode === 'incremental' ? '刷新云端索引' : formatBuildMode(state.mode) + '云端索引'
    case 'deleteProvider':
      return '删除云端服务提供方'
    case 'clearProviderKey':
      return '清除 API Key'
  }
})
const confirmMessage = computed(() => confirmState.value?.message ?? '')
const confirmButtonText = computed(() => {
  const state = confirmState.value
  if (!state) return '确认'
  switch (state.kind) {
    case 'switch':
      return '开始构建并切换'
    case 'cancel':
      return '取消构建'
    case 'deleteLocal':
    case 'deleteCloud':
      return '删除配置'
    case 'unbindCloud':
      return '解绑'
    case 'revokeConsent':
      return '撤销授权'
    case 'manualRefresh':
      return state.mode === 'incremental' ? '开始刷新' : formatBuildMode(state.mode)
    case 'deleteProvider':
      return '删除提供方'
    case 'clearProviderKey':
      return '清除 Key'
  }
})
const confirmTone = computed<'danger' | 'primary'>(() => {
  const kind = confirmState.value?.kind
  if (
    kind === 'switch' ||
    kind === 'unbindCloud' ||
    kind === 'manualRefresh' ||
    kind === 'deleteProvider'
  ) {
    return kind === 'deleteProvider' ? 'danger' : 'primary'
  }
  return 'danger'
})

const localOnlyCourses = computed(() =>
  (settings.value?.privacy.local_only_course_ids ?? []).map((id) => ({
    id,
    name: courseNameById(id),
  })),
)
const localOnlyTags = computed(() =>
  (settings.value?.privacy.local_only_tag_ids ?? []).map((id) => ({
    id,
    name: tagNameById(id),
  })),
)

function parseErrorWithCode(error: unknown): { code: string | null; message: string } {
  return parseRagError(error)
}

function formatBackendError(message: string): string {
  return parseRagError(message).message
}

function providerLabelFor(profile: EmbeddingProfileView): string {
  const provider = providers.value.find((item) => item.id === profile.provider_id)
  return provider?.label ?? profile.provider_id
}

function providerForKey(profile: EmbeddingProfileView): InferenceProvider | null {
  return providers.value.find((item) => item.id === profile.provider_id) ?? null
}

function courseNameById(id: string): string {
  return courses.value.find((course) => course.id === id)?.name ?? id
}

function tagNameById(id: string): string {
  return tags.value.find((tag) => tag.id === id)?.name ?? id
}

function isProfileRunning(profileId: string): boolean {
  if (progressEntries.value.some((entry) => entry.profile_id === profileId)) return true
  return profiles.value.find((profile) => profile.id === profileId)?.status === 'building'
}

function profileLabelById(profileId: string): string {
  return profiles.value.find((profile) => profile.id === profileId)?.label ?? profileId
}

function isLocalOnlyCourse(courseId: string): boolean {
  return settings.value?.privacy.local_only_course_ids.includes(courseId) ?? false
}

function isLocalOnlyTag(tagId: string): boolean {
  return settings.value?.privacy.local_only_tag_ids.includes(tagId) ?? false
}

function toggleId(list: string[], id: string, checked: boolean): string[] {
  return checked ? Array.from(new Set([...list, id])) : list.filter((item) => item !== id)
}

async function loadPreviewFor(profileId: string): Promise<void> {
  try {
    cloudPreview.value = await ragApi.previewCloudScope(profileId)
    previewError.value = ''
  } catch (error) {
    cloudPreview.value = null
    previewError.value = parseRagError(error).message
  }
}

async function loadIndexData(options: { silent?: boolean } = {}): Promise<void> {
  const silent = options.silent === true
  if (!silent) {
    loading.value = true
    loadError.value = ''
  }

  try {
    const [settingsView, profileList, providerList, courseList, tagList] = await Promise.all([
      ragApi.getBackendSettings(),
      ragApi.listEmbeddingProfiles(),
      ragApi.listInferenceProviders(),
      coursesApi.list(),
      tagsApi.list(),
    ])

    settings.value = settingsView
    profiles.value = profileList
    providers.value = providerList
    courses.value = courseList
    tags.value = tagList

    const activeTasks: IndexBuildTask[] = []
    if (settingsView.index_status.active_task?.status === 'running') {
      activeTasks.push(settingsView.index_status.active_task)
    }
    const buildingProfiles = profileList.filter((profile) => profile.status === 'building')
    if (buildingProfiles.length > 0) {
      const extraStatuses = await Promise.all(
        buildingProfiles.map((profile) => ragApi.getIndexStatus(profile.id).catch(() => null)),
      )
      for (const status of extraStatuses) {
        if (status?.active_task?.status === 'running') activeTasks.push(status.active_task)
      }
    }
    const uniqueTasks = Array.from(new Map(activeTasks.map((task) => [task.id, task])).values())
    progressMap.value = syncProgressWithTasks(progressMap.value, uniqueTasks)

    const previewTargetId =
      settingsView.retrieval_status.cloud_profile_id ??
      profileList.find((profile) => isCloudProfile(profile))?.id ??
      null
    if (previewTargetId) {
      await loadPreviewFor(previewTargetId)
    } else {
      cloudPreview.value = null
      previewError.value = ''
    }
  } catch (error) {
    const message = parseRagError(error).message
    if (silent) {
      errorMessage.value = message
    } else {
      loadError.value = message
    }
  } finally {
    if (!silent) loading.value = false
  }
}

async function runAction(key: string, action: () => Promise<void>): Promise<boolean> {
  if (busyActionKey.value !== null) return false

  busyActionKey.value = key
  errorMessage.value = ''
  errorCode.value = null
  noticeMessage.value = ''

  try {
    await action()
    return true
  } catch (error) {
    const parsed = parseErrorWithCode(error)
    errorMessage.value = parsed.message
    errorCode.value = parsed.code
    if (parsed.code === 'CONSENT_REQUIRED' && !cloudConsent.value) {
      if (!consentDialogOpen.value) void openConsentDialog()
    }
    return false
  } finally {
    busyActionKey.value = null
  }
}

async function handleErrorGuide(): Promise<void> {
  if (errorCode.value === 'CONSENT_REQUIRED') {
    await openConsentDialog()
    return
  }
  if (errorCode.value === 'CLOUD_NOT_ENABLED') {
    await enableCloud()
  }
}

function handleProgressEvent(event: IndexTaskProgress): void {
  progressMap.value = mergeProgressEvent(progressMap.value, event)
}

async function handleFinishedEvent(event: IndexFinishedEvent): Promise<void> {
  progressMap.value = removeProgressEntry(progressMap.value, {
    taskId: event.task_id,
    profileId: event.profile_id,
  })
  errorMessage.value = ''
  errorCode.value = null
  noticeMessage.value = ''

  if (event.outcome === 'success') {
    noticeMessage.value = event.message || '索引构建完成'
  } else if (event.outcome === 'cancelled') {
    noticeMessage.value = event.message || '索引构建已取消，已写入的进度会保留'
  } else {
    const parsed = formatBackendError(event.message) || '索引构建失败'
    errorMessage.value = parsed
    errorCode.value = event.error_code ?? parseRagError(event.message).code
  }

  await loadIndexData({ silent: true })
}

async function subscribeEvents(): Promise<void> {
  try {
    const [offProgress, offFinished] = await Promise.all([
      listenIndexProgress((event) => {
        if (!disposed) handleProgressEvent(event)
      }),
      listenIndexFinished((event) => {
        if (!disposed) void handleFinishedEvent(event)
      }),
    ])

    if (disposed) {
      offProgress()
      offFinished()
      return
    }

    unlistenProgress = offProgress
    unlistenFinished = offFinished
  } catch (error) {
    if (!disposed) {
      errorMessage.value = `索引事件监听失败：${parseRagError(error).message}`
    }
  }
}

function openCreate(): void {
  if (isBusy.value) return
  editingProfile.value = null
  formOpen.value = true
}

function closeForm(): void {
  formOpen.value = false
  editingProfile.value = null
}

async function handleProfileSaved(saved: EmbeddingProfileView): Promise<void> {
  const wasEditing = editingProfile.value !== null
  closeForm()
  errorMessage.value = ''
  errorCode.value = null
  noticeMessage.value = wasEditing
    ? `已保存索引配置「${saved.label}」`
    : `已创建索引配置「${saved.label}」`

  await loadIndexData({ silent: true })
}

function openEdit(profile: EmbeddingProfileView): void {
  if (isBusy.value) return
  const availability = getEditAvailability(profile, hasLocalRunningTask.value)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }
  editingProfile.value = profile
  formOpen.value = true
}

function switchPlan(profile: EmbeddingProfileView) {
  return resolveSwitchPlan(profile, hasLocalRunningTask.value)
}

function isSwitchDisabled(profile: EmbeddingProfileView): boolean {
  return isBusy.value || switchPlan(profile).kind === 'blocked'
}

function switchTitle(profile: EmbeddingProfileView): string | undefined {
  if (isBusy.value) return undefined
  const plan = switchPlan(profile)
  return plan.kind === 'blocked' ? plan.reason : undefined
}

function switchButtonLabel(profile: EmbeddingProfileView): string {
  if (profile.is_active) return '当前生效'
  if (busyActionKey.value === `switch:${profile.id}`) return '切换中…'
  return '设为当前'
}

function rebuildTitle(profile: EmbeddingProfileView): string | undefined {
  const availability = getRebuildAvailability(profile, hasLocalRunningTask.value)
  return availability.allowed ? undefined : availability.reason
}

function resumeTitle(profile: EmbeddingProfileView): string | undefined {
  const availability = getResumeAvailability(profile, hasLocalRunningTask.value)
  return availability.allowed ? undefined : availability.reason
}

function editTitle(profile: EmbeddingProfileView): string | undefined {
  const availability = getEditAvailability(profile, hasLocalRunningTask.value)
  return availability.allowed ? undefined : availability.reason
}

function deleteTitle(profile: EmbeddingProfileView): string | undefined {
  const availability = getDeleteAvailability(profile, hasLocalRunningTask.value)
  return availability.allowed ? undefined : availability.reason
}

async function handleSwitch(profile: EmbeddingProfileView): Promise<void> {
  if (isBusy.value) return

  const plan = switchPlan(profile)
  if (plan.kind === 'blocked') {
    errorMessage.value = plan.reason
    return
  }

  if (plan.kind === 'direct') {
    await runAction(`switch:${profile.id}`, async () => {
      await ragApi.setActiveEmbeddingProfile(profile.id)
      noticeMessage.value = `已切换当前索引配置「${profile.label}」`
      await loadIndexData({ silent: true })
    })
    return
  }

  errorMessage.value = ''
  errorCode.value = null
  noticeMessage.value = ''
  confirmState.value = {
    kind: 'switch',
    profileId: profile.id,
    label: profile.label,
    mode: plan.mode,
    message: buildSwitchConfirmMessage(profile),
  }
}

async function handleRebuild(profile: EmbeddingProfileView): Promise<void> {
  if (isBusy.value) return

  const availability = getRebuildAvailability(profile, hasLocalRunningTask.value)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }

  await runAction(`rebuild:${profile.id}`, async () => {
    await ragApi.startIndexBuild(profile.id, 'full', {
      activateOnSuccess: profile.is_active,
    })
    noticeMessage.value = profile.is_active
      ? `已开始重建「${profile.label}」，当前仍在用旧索引，完成后自动切换`
      : `已开始全量构建「${profile.label}」`
    await loadIndexData({ silent: true })
  })
}

async function handleResume(profile: EmbeddingProfileView): Promise<void> {
  if (isBusy.value) return

  const availability = getResumeAvailability(profile, hasLocalRunningTask.value)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }

  await runAction(`resume:${profile.id}`, async () => {
    await ragApi.startIndexBuild(profile.id, 'resume', {
      activateOnSuccess: profile.is_active,
    })
    noticeMessage.value = `已开始继续构建「${profile.label}」`
    await loadIndexData({ silent: true })
  })
}

function requestCancelTask(entry: IndexTaskProgress): void {
  if (isBusy.value) return
  const label = profileLabelById(entry.profile_id)
  confirmState.value = {
    kind: 'cancel',
    taskId: entry.task_id,
    label,
    message: `确定要取消「${label}」的索引构建吗？已写入的进度会保留，可稍后继续构建。`,
  }
}

function requestCancelCloud(profile: EmbeddingProfileView): void {
  if (isBusy.value) return
  const entry = progressEntries.value.find((item) => item.profile_id === profile.id)
  if (entry) {
    requestCancelTask(entry)
    return
  }
  errorMessage.value = '未找到正在运行的云端构建任务'
}

function requestDeleteLocal(profile: EmbeddingProfileView): void {
  if (isBusy.value) return

  const availability = getDeleteAvailability(profile, hasLocalRunningTask.value)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }

  confirmState.value = {
    kind: 'deleteLocal',
    profileId: profile.id,
    label: profile.label,
    message:
      `确定删除索引配置「${profile.label}」吗？` +
      '该配置的索引块、状态与构建记录会一并删除，且无法恢复。',
  }
}

function openCreateProvider(): void {
  if (isBusy.value) return
  editingProvider.value = null
  providerFormOpen.value = true
}

function openEditProvider(provider: InferenceProvider): void {
  if (isBusy.value) return
  editingProvider.value = provider
  providerFormOpen.value = true
}

function closeProviderForm(): void {
  providerFormOpen.value = false
  editingProvider.value = null
}

async function handleProviderSaved(saved: InferenceProvider): Promise<void> {
  const wasEditing = editingProvider.value !== null
  closeProviderForm()
  errorMessage.value = ''
  errorCode.value = null
  noticeMessage.value = wasEditing
    ? `已保存云端服务提供方「${saved.label}」`
    : `已创建云端服务提供方「${saved.label}」`
  await loadIndexData({ silent: true })
}

function requestDeleteProvider(provider: InferenceProvider): void {
  if (isBusy.value) return
  confirmState.value = {
    kind: 'deleteProvider',
    providerId: provider.id,
    label: provider.label,
    message:
      `确定删除云端服务提供方「${provider.label}」吗？` +
      '其系统凭据库中的 API Key 会一并清除；仍被云端配置引用时无法删除。',
  }
}

function requestClearProviderKey(provider: InferenceProvider): void {
  if (isBusy.value) return
  confirmState.value = {
    kind: 'clearProviderKey',
    providerId: provider.id,
    label: provider.label,
    message: `确定清除「${provider.label}」的 API Key 吗？清除后依赖该提供方的云端构建与检索会失败，直到重新设置 Key。`,
  }
}

function openCreateCloudProfile(): void {
  if (isBusy.value) return
  editingCloudProfile.value = null
  cloudProfileFormOpen.value = true
}

function openEditCloudProfile(profile: EmbeddingProfileView): void {
  if (isBusy.value) return
  if (isProfileRunning(profile.id)) {
    errorMessage.value = '云端索引构建进行中，请等待完成后再编辑'
    return
  }
  editingCloudProfile.value = profile
  cloudProfileFormOpen.value = true
}

function closeCloudProfileForm(): void {
  cloudProfileFormOpen.value = false
  editingCloudProfile.value = null
}

async function handleCloudProfileSaved(saved: EmbeddingProfileView): Promise<void> {
  const wasEditing = editingCloudProfile.value !== null
  closeCloudProfileForm()
  errorMessage.value = ''
  errorCode.value = null
  noticeMessage.value = wasEditing
    ? `已保存云端配置「${saved.label}」；范围变更会清理排除块并标记待刷新，不会自动上传`
    : `已创建云端配置「${saved.label}」，请手动构建后绑定`
  await loadIndexData({ silent: true })
}

function bindAvailability(profile: EmbeddingProfileView) {
  return getCloudBindingAvailability(profile, isProfileRunning(profile.id))
}

function bindTitle(profile: EmbeddingProfileView): string | undefined {
  if (isBusy.value) return undefined
  const availability = bindAvailability(profile)
  return availability.allowed ? undefined : availability.reason
}

function bindButtonLabel(profile: EmbeddingProfileView): string {
  if (profile.is_cloud_bound) return '当前云端索引'
  return boundCloudProfile.value ? '切换绑定' : '绑定'
}

async function handleBindCloud(profile: EmbeddingProfileView): Promise<void> {
  if (isBusy.value) return
  const availability = bindAvailability(profile)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }
  const wasBound = Boolean(boundCloudProfile.value)
  await runAction(`bind-cloud:${profile.id}`, async () => {
    await ragApi.setCloudEmbeddingProfile(profile.id)
    noticeMessage.value = wasBound
      ? `已切换绑定云端索引「${profile.label}」`
      : `已绑定云端索引「${profile.label}」`
    await loadIndexData({ silent: true })
  })
}

function requestUnbindCloud(): void {
  if (isBusy.value) return
  const profile = boundCloudProfile.value
  if (!profile) return
  if (isProfileRunning(profile.id)) {
    errorMessage.value = '云端索引构建进行中，请等待完成或先取消再解绑'
    return
  }
  confirmState.value = {
    kind: 'unbindCloud',
    message: `确定解绑云端索引「${profile.label}」吗？解绑后云端路由将不可用并降级为本地检索，云端索引配置会保留。`,
  }
}

function cloudStartGateReason(profile: EmbeddingProfileView): string {
  const provider = providerForKey(profile)
  const credentialMissing = provider?.kind === 'openai_compatible' && !provider.has_api_key
  return getRequestGateMessage({
    cloudConsent: cloudConsent.value,
    cloudEnabled: cloudEnabled.value,
    credentialMissing,
  })
}

function cloudFullBuildAvailability(profile: EmbeddingProfileView) {
  const base = getCloudBuildAvailability(profile, isProfileRunning(profile.id))
  if (!base.allowed) return base
  const gate = cloudStartGateReason(profile)
  if (gate) return { allowed: false, reason: gate }
  return base
}

function cloudResumeAvailability(profile: EmbeddingProfileView) {
  const base = getCloudResumeAvailability(profile, isProfileRunning(profile.id))
  if (!base.allowed) return base
  const gate = cloudStartGateReason(profile)
  if (gate) return { allowed: false, reason: gate }
  return base
}

function manualRefreshAvailability(profile: EmbeddingProfileView) {
  const provider = providerForKey(profile)
  const credentialMissing = provider?.kind === 'openai_compatible' && !provider.has_api_key
  return getManualRefreshAvailability(
    profile,
    {
      cloudConsent: cloudConsent.value,
      cloudEnabled: cloudEnabled.value,
      cloudBound: Boolean(boundCloudProfile.value),
      credentialMissing,
    },
    isProfileRunning(profile.id),
  )
}

function cloudDeleteAvailability(profile: EmbeddingProfileView) {
  return getCloudDeleteAvailability(profile, isProfileRunning(profile.id))
}


async function requestCloudBuild(profile: EmbeddingProfileView, action: 'refresh' | 'full' | 'resume') {
  if (isBusy.value) return
  const availability = action === 'refresh'
    ? manualRefreshAvailability(profile)
    : action === 'full' ? cloudFullBuildAvailability(profile) : cloudResumeAvailability(profile)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }
  const plan = action === 'refresh'
    ? resolveCloudManualRefreshPlan(profile)
    : { mode: action, fullScan: false }
  await runAction('preview-refresh', async () => {
    const preview = await ragApi.previewCloudScope(profile.id)
    confirmState.value = {
      kind: 'manualRefresh',
      profileId: profile.id,
      label: profile.label,
      mode: plan.mode,
      fullScan: plan.fullScan,
      message: buildManualRefreshConfirmMessage(profile.label, preview, plan.mode, providerLabelFor(profile)),
    }
  })
}

function requestDeleteCloud(profile: EmbeddingProfileView): void {
  if (isBusy.value) return
  const availability = cloudDeleteAvailability(profile)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }
  confirmState.value = {
    kind: 'deleteCloud',
    profileId: profile.id,
    label: profile.label,
    message:
      `确定删除云端配置「${profile.label}」吗？` +
      '该配置的索引块、状态、构建记录与范围设置会一并删除，且无法恢复。',
  }
}

async function handleRoutingChange(routing: RetrievalRouting): Promise<void> {
  if (isBusy.value || !settings.value) return
  if (settings.value.retrieval.routing === routing) return
  const reason = getRoutingDisabledReason(routing, routingState.value)
  if (reason) {
    errorMessage.value = `${getRoutingLabel(routing)}暂不可用：${reason}`
    return
  }
  await runAction('routing', async () => {
    await ragApi.updateBackendSettings({ retrieval: { routing } })
    noticeMessage.value = `检索方式已切换为「${getRoutingLabel(routing)}」；${ROUTING_SCOPE_NOTE}`
    await loadIndexData({ silent: true })
  })
}

async function openConsentDialog(): Promise<void> {
  if (consentDialogOpen.value) return
  const bound = boundCloudProfile.value
  const candidate = bound ?? cloudProfiles.value[0] ?? null
  const provider = candidate
    ? providers.value.find((item) => item.id === candidate.provider_id) ?? null
    : (setupProvider.value ?? null)
  consentContext.value = {
    providerLabel: provider?.label ?? '未配置云端服务提供方',
    baseUrl: provider?.base_url ?? '',
    model: candidate?.model ?? provider?.model ?? '未指定模型',
    scopeSummary: candidate ? getProfileScopeSummary(candidate) : SCOPE_ALL_SUMMARY,
  }
  consentPreview.value = null
  consentPreviewError.value = ''
  consentError.value = ''
  consentErrorGuidance.value = ''
  consentBusy.value = false
  consentDialogOpen.value = true

  if (candidate) {
    consentPreviewLoading.value = true
    try {
      consentPreview.value = await ragApi.previewCloudScope(candidate.id)
    } catch (error) {
      consentPreview.value = null
      consentPreviewError.value = parseRagError(error).message
    } finally {
      consentPreviewLoading.value = false
    }
  } else {
    consentPreviewLoading.value = false
  }
}

function cancelConsentDialog(): void {
  if (consentBusy.value) return
  consentDialogOpen.value = false
  consentPreview.value = null
}

async function confirmConsent(): Promise<void> {
  if (consentBusy.value) return
  consentBusy.value = true
  consentError.value = ''
  consentErrorGuidance.value = ''
  let granted = false
  try {
    await ragApi.grantCloudConsent()
    granted = true
    await ragApi.updateBackendSettings({ chat: { cloud_enabled: true } })
    consentDialogOpen.value = false
    consentPreview.value = null
    errorMessage.value = ''
    errorCode.value = null
    noticeMessage.value = '已完成云端授权，并已打开云端能力总开关'
    await loadIndexData({ silent: true })
  } catch (error) {
    const parsed = parseRagError(error)
    consentError.value = parsed.message
    consentErrorGuidance.value = getRagErrorGuidance(parsed.code)
    if (granted) {
      noticeMessage.value = '云端授权已写入，但启用云端能力未成功；请检查后重新打开云端能力总开关'
      await loadIndexData({ silent: true })
    }
  } finally {
    consentBusy.value = false
  }
}

async function enableCloud(): Promise<void> {
  if (!cloudConsent.value) return openConsentDialog()
  await toggleCloudEnabled(true)
}

async function toggleCloudEnabled(next: boolean): Promise<void> {
  if (isBusy.value) return
  const ok = await runAction('cloud-toggle', async () => {
    await ragApi.updateBackendSettings({ chat: { cloud_enabled: next } })
    noticeMessage.value = next
      ? '云端能力已启用'
      : '云端能力已关闭，云端优先 / 混合路由将降级为本地检索'
    await loadIndexData({ silent: true })
  })
  if (!ok) await loadIndexData({ silent: true })
}

function requestRevokeConsent(): void {
  if (isBusy.value) return
  confirmState.value = {
    kind: 'revokeConsent',
    message: `确定撤销云端授权吗？${REVOKE_CONSENT_MESSAGE}。`,
  }
}

async function onLocalOnlyCourseChange(courseId: string, event: Event): Promise<void> {
  if (isBusy.value || !settings.value) return
  const checked = (event.target as HTMLInputElement).checked
  const current = settings.value.privacy
  const nextCourses = toggleId(current.local_only_course_ids, courseId, checked)
  const nextTags = [...current.local_only_tag_ids]
  const ok = await runAction(`privacy-course:${courseId}`, async () => {
    await ragApi.updateBackendSettings({
      privacy: { local_only_course_ids: nextCourses, local_only_tag_ids: nextTags },
    })
    noticeMessage.value =
      '已保存仅本地课程：后续云端查询会排除这些内容，现有云端块中的排除内容已从本地库清理并标记待刷新；不会自动上传'
    await loadIndexData({ silent: true })
  })
  if (!ok) await loadIndexData({ silent: true })
}

async function onLocalOnlyTagChange(tagId: string, event: Event): Promise<void> {
  if (isBusy.value || !settings.value) return
  const checked = (event.target as HTMLInputElement).checked
  const current = settings.value.privacy
  const nextCourses = [...current.local_only_course_ids]
  const nextTags = toggleId(current.local_only_tag_ids, tagId, checked)
  const ok = await runAction(`privacy-tag:${tagId}`, async () => {
    await ragApi.updateBackendSettings({
      privacy: { local_only_course_ids: nextCourses, local_only_tag_ids: nextTags },
    })
    noticeMessage.value =
      '已保存仅本地标签：后续云端查询会排除这些内容，现有云端块中的排除内容已从本地库清理并标记为待刷新；不会自动上传'
    await loadIndexData({ silent: true })
  })
  if (!ok) await loadIndexData({ silent: true })
}

function cancelConfirm(): void {
  if (isBusy.value) return
  confirmState.value = null
}

async function confirmAction(): Promise<void> {
  const state = confirmState.value
  if (!state || isBusy.value) return

  if (state.kind === 'switch') {
    const ok = await runAction(`switch:${state.profileId}`, async () => {
      await ragApi.startIndexBuild(state.profileId, state.mode, { activateOnSuccess: true })
      confirmState.value = null
      noticeMessage.value = `已开始${formatBuildMode(state.mode)}「${state.label}」，完成后自动切换`
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  if (state.kind === 'cancel') {
    const ok = await runAction(`cancel:${state.taskId ?? 'current'}`, async () => {
      await ragApi.cancelIndexBuild(state.taskId)
      confirmState.value = null
      noticeMessage.value = `已请求取消「${state.label}」的构建，等待任务结束…`
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  if (state.kind === 'deleteLocal') {
    const ok = await runAction(`delete:${state.profileId}`, async () => {
      await ragApi.deleteEmbeddingProfile(state.profileId)
      confirmState.value = null
      noticeMessage.value = `已删除索引配置「${state.label}」`
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  if (state.kind === 'deleteCloud') {
    const ok = await runAction(`delete-cloud:${state.profileId}`, async () => {
      await ragApi.deleteEmbeddingProfile(state.profileId)
      confirmState.value = null
      noticeMessage.value = `已删除云端配置「${state.label}」`
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  if (state.kind === 'unbindCloud') {
    const ok = await runAction('unbind-cloud', async () => {
      await ragApi.setCloudEmbeddingProfile(null)
      confirmState.value = null
      noticeMessage.value = '已解绑云端索引；云端路由将降级为本地检索'
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  if (state.kind === 'revokeConsent') {
    const ok = await runAction('revoke-consent', async () => {
      await ragApi.revokeCloudConsent()
      confirmState.value = null
      noticeMessage.value = '已撤销云端授权并关闭云端能力；云端索引配置会保留，可稍后重新授权'
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  if (state.kind === 'manualRefresh') {
    const ok = await runAction(`manual-refresh:${state.profileId}`, async () => {
      await ragApi.startIndexBuild(state.profileId, state.mode, {
        activateOnSuccess: false,
        fullScan: state.fullScan,
      })
      confirmState.value = null
      noticeMessage.value =
        state.mode === 'incremental'
          ? `已开始手动刷新云端索引「${state.label}」，将上传允许范围内容`
          : `已开始${formatBuildMode(state.mode)}云端索引「${state.label}」`
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  if (state.kind === 'deleteProvider') {
    const ok = await runAction(`delete-provider:${state.providerId}`, async () => {
      await ragApi.deleteInferenceProvider(state.providerId)
      confirmState.value = null
      noticeMessage.value = `已删除云端服务提供方「${state.label}」及其凭据`
      await loadIndexData({ silent: true })
    })
    if (!ok) confirmState.value = null
    return
  }

  const ok = await runAction(`clear-key:${state.providerId}`, async () => {
    await ragApi.deleteProviderApiKey(state.providerId)
    confirmState.value = null
    noticeMessage.value = `已清除「${state.label}」的 API Key`
    await loadIndexData({ silent: true })
  })
  if (!ok) confirmState.value = null
}

onMounted(() => {
  void subscribeEvents()
  void loadIndexData()
})

onBeforeUnmount(() => {
  disposed = true
  unlistenProgress?.()
  unlistenFinished?.()
  unlistenProgress = null
  unlistenFinished = null
})
</script>

<template>
  <section class="index-settings">
    <div class="index-body">
      <div v-if="errorMessage" class="alert-bar" role="alert">
        <AppIcon name="alert" :size="16" />
        <div class="alert-bar__content">
          <span>{{ errorMessage }}</span>
          <small v-if="errorGuidance">{{ errorGuidance }}</small>
        </div>
        <button
          v-if="errorGuideActionText"
          type="button"
          class="alert-bar__action"
          :disabled="isBusy"
          @click="handleErrorGuide"
        >
          {{ errorGuideActionText }}
        </button>
        <button
          type="button"
          class="alert-bar__dismiss"
          @click="
            errorMessage = '';
            errorCode = null
          "
        >
          关闭
        </button>
      </div>

      <div v-if="noticeMessage" class="notice-bar" role="status">
        <AppIcon name="check" :size="15" />
        <span>{{ noticeMessage }}</span>
        <button type="button" class="alert-bar__dismiss" @click="noticeMessage = ''">关闭</button>
      </div>

      <div v-if="loading" class="settings-state" role="status">
        <span class="spinner" />
        <span>正在读取索引设置…</span>
      </div>

      <div v-else-if="loadError" class="settings-state settings-state--error" role="alert">
        <AppIcon name="alert" :size="18" />
        <span>{{ loadError }}</span>
        <button type="button" class="ghost-button" @click="loadIndexData()">重新加载</button>
      </div>

      <template v-else-if="settings">
        <section v-if="progressEntries.length > 0" class="progress-section" aria-live="polite">
          <h3>索引构建进度</h3>
          <div class="progress-list">
            <article
              v-for="entry in progressEntries"
              :key="entry.task_id || entry.profile_id"
              class="progress-panel"
            >
              <div class="progress-panel__head">
                <div>
                  <strong>
                    {{ profileLabelById(entry.profile_id) }}
                    <span class="progress-channel">
                      {{ cloudProfiles.some((p) => p.id === entry.profile_id) ? '云端' : '本地' }}
                    </span>
                    <span class="progress-mode">{{ formatBuildMode(entry.mode) }}</span>
                  </strong>
                  <p>{{ formatBuildPhase(entry.phase) }} · {{ entry.message || '正在处理索引内容…' }}</p>
                </div>
                <span class="progress-panel__percent">
                  {{ formatProgressPercent(entry.percent) }}
                </span>
              </div>

              <div
                class="progress-track"
                role="progressbar"
                aria-label="索引构建进度"
                :aria-valuenow="clampPercent(entry.percent)"
                aria-valuemin="0"
                aria-valuemax="100"
              >
                <div class="progress-fill" :style="{ width: `${clampPercent(entry.percent)}%` }" />
              </div>

              <div class="progress-meta">
                <span>
                  进度 {{ formatProgressCounts(entry.processed_chunks, entry.total_chunks) }}
                </span>
                <span>已嵌入 {{ formatNumber(entry.embedded_chunks) }} 块</span>
                <span>预计剩余：{{ formatEta(entry.eta_seconds) }}</span>
              </div>

              <div class="progress-panel__actions">
                <button
                  type="button"
                  class="ghost-button"
                  :disabled="isBusy"
                  @click="requestCancelTask(entry)"
                >
                  {{ busyActionKey?.startsWith('cancel:') ? '正在请求取消…' : '取消构建' }}
                </button>
              </div>
            </article>
          </div>
        </section>

        <section class="setting-block" aria-label="检索方式">
          <div class="setting-row">
            <h2>检索方式</h2>
            <div class="routing-grid" role="group" aria-label="检索方式">
              <button
                v-for="option in RETRIEVAL_ROUTING_OPTIONS"
                :key="option.value"
                type="button"
                :aria-pressed="settings.retrieval.routing === option.value"
                :disabled="isBusy || !isRoutingSelectable(option.value, routingState)"
                :title="getRoutingDisabledReason(option.value, routingState) || option.description"
                @click="handleRoutingChange(option.value)"
              >
                {{ option.label }}
              </button>
            </div>
          </div>
          <p v-if="routingSummary?.degraded" class="state-hint state-hint--warning" role="status">
            <template v-if="retrievalStatus?.degraded_reason">当前生效的是{{ routingSummary.effectiveLabel }}。</template>
            {{ routingSummary.notice }}
          </p>
          <p v-else class="detail">{{ routingHint }}</p>
        </section>

        <section class="setting-block" aria-label="本地索引">
          <div class="setting-row">
            <div class="title-line">
              <h2>本地索引</h2>
              <span v-if="activeProfile" class="status-badge" :class="'status-badge--' + activePresentation.tone">
                {{ activePresentation.label }}
              </span>
            </div>
            <button type="button" class="manage-link" @click="manager = 'local'">
              管理配置 <AppIcon name="chevron-right" :size="14" />
            </button>
          </div>
          <div v-if="activeProfile" class="setting-row">
            <div class="summary">
              <strong>{{ activeProfile.label }}</strong> · {{ activeProfile.model }}
              <p class="detail">
                {{ formatNumber(activeProfile.chunk_count) }} 个文本块 · 最近更新 {{ formatLastIndexedAt(activeProfile.last_indexed_at) }}
              </p>
            </div>
            <button
              v-if="activeProfile.resumable && !resumeTitle(activeProfile)"
              type="button" class="ghost-button" :disabled="isBusy" @click="handleResume(activeProfile)"
            >继续构建</button>
            <button
              v-else-if="!hasLocalRunningTask"
              type="button" class="ghost-button"
              :disabled="isBusy || !!rebuildTitle(activeProfile)"
              :title="rebuildTitle(activeProfile)"
              @click="handleRebuild(activeProfile)"
            >
              <AppIcon name="refresh" :size="14" />
              {{ activeProfile.status === 'absent' ? '构建索引' : '重建索引' }}
            </button>
          </div>
          <div v-else class="setting-row">
            <p class="detail">选择一份本地配置并构建索引，即可在本机检索笔记。</p>
            <button v-if="!localProfiles.length" type="button" class="ghost-button" :disabled="isBusy" @click="openCreate">
              新建本地配置
            </button>
            <button v-else type="button" class="ghost-button" @click="manager = 'local'">选择配置</button>
          </div>
          <p v-if="activeHint" class="state-hint" :class="'state-hint--' + activePresentation.tone">{{ activeHint }}</p>
          <p v-if="activeProfile?.last_error" class="state-hint state-hint--danger">
            {{ formatBackendError(activeProfile.last_error) }}
          </p>
        </section>

        <section class="setting-block" aria-label="云端检索">
          <div class="setting-row">
            <div class="title-line">
              <h2>云端检索</h2>
              <span v-if="cloudReady && boundCloudProfile" class="status-badge" :class="'status-badge--' + cloudPresentation.tone">
                {{ cloudPresentation.label }}
              </span>
            </div>
            <div class="cloud-controls">
              <button type="button" class="manage-link" @click="openCloudManager">管理云端服务</button>
              <button
                type="button" role="switch" class="cloud-switch"
                aria-label="云端服务总开关" aria-describedby="cloud-switch-note"
                :aria-checked="cloudEnabled" :disabled="isBusy" @click="onCloudSwitch"
              />
            </div>
          </div>
          <p id="cloud-switch-note" class="detail">
            此开关同时控制云端检索和 AI 助手的云端对话。
          </p>
          <template v-if="cloudReady && boundCloudProfile">
            <div class="setting-row">
              <div class="summary">
                <strong>{{ boundCloudProfile.label }}</strong> · {{ providerLabelFor(boundCloudProfile) }} · {{ boundCloudProfile.model }}
                <p class="detail">
                  {{ getProfileScopeSummary(boundCloudProfile) }} · 最近刷新 {{ formatLastIndexedAt(boundCloudProfile.last_indexed_at) }}
                </p>
              </div>
              <button
                type="button" class="ghost-button"
                :disabled="isBusy || !manualRefreshAvailability(boundCloudProfile).allowed"
                :title="manualRefreshAvailability(boundCloudProfile).reason"
                @click="requestCloudBuild(boundCloudProfile, 'refresh')"
              >
                <AppIcon name="refresh" :size="14" />手动刷新
              </button>
            </div>
            <p v-if="cloudGate || getCloudProfileStatusHint(boundCloudProfile)" class="state-hint state-hint--warning">
              {{ cloudGate || getCloudProfileStatusHint(boundCloudProfile) }}
            </p>
            <p v-if="boundCloudProfile.last_error" class="state-hint state-hint--danger">
              {{ formatBackendError(boundCloudProfile.last_error) }}
            </p>
            <p class="detail">{{ CLOUD_NO_AUTO_UPLOAD_COPY }}</p>
          </template>
          <div v-else-if="cloudEnabled" class="setting-row">
            <p class="detail">{{ cloudGate }}</p>
            <button type="button" class="ghost-button" @click="openCloudManager">继续配置</button>
          </div>
        </section>

        <button type="button" class="setting-block privacy-link" @click="manager = 'privacy'">
          <span>
            <strong>隐私与数据范围</strong>
            <span class="detail">
              {{ cloudConsent ? '云端已授权' : '云端未授权' }} ·
              <template v-if="localOnlyCourses.length || localOnlyTags.length">
                仅本地保存 {{ localOnlyCourses.length }} 门课程、{{ localOnlyTags.length }} 个标签
              </template>
              <template v-else>设置永不上传的课程和标签</template>
            </span>
          </span>
          <AppIcon name="chevron-right" :size="16" />
        </button>

        <BaseModal
          :open="!!manager"
          :title="manager ? managerTitles[manager] : ''"
          :width="680"
          @close="manager = null"
        >
          <div class="manager-body">
            <div v-if="errorMessage" class="alert-bar" role="alert">
              <span>{{ errorMessage }} {{ errorGuidance }}</span>
              <button v-if="errorGuideActionText" type="button" class="alert-bar__action" :disabled="isBusy" @click="handleErrorGuide">
                {{ errorGuideActionText }}
              </button>
              <button type="button" class="alert-bar__dismiss" @click="errorMessage = ''">关闭</button>
            </div>
            <div v-else-if="noticeMessage" class="notice-bar" role="status">
              <span>{{ noticeMessage }}</span>
              <button type="button" class="alert-bar__dismiss" @click="noticeMessage = ''">关闭</button>
            </div>

            <template v-if="manager === 'local'">
              <div class="subsection-head">
                <p>切换模型时可能需要重建索引，完成前仍可使用旧索引。</p>
                <button type="button" class="ghost-button" :disabled="isBusy" @click="openCreate">
                  <AppIcon name="plus" :size="14" />新建本地配置
                </button>
              </div>
              <div v-if="localProfiles.length === 0" class="empty-panel index-empty">
                <p>还没有本地索引配置</p>
                <span>创建第一个本地索引配置后，它会显示在这里。</span>
              </div>

              <div v-else class="profile-list">
                <article
                  v-for="profile in localProfiles"
                  :key="profile.id"
                  class="profile-item"
                  :class="{ 'is-active': profile.is_active }"
                >
                  <div class="profile-item__top">
                    <div class="profile-item__title">
                      <strong>{{ profile.label }}</strong>
                      <span
                        class="status-badge"
                        :class="`status-badge--${getIndexStatusPresentation(profile.status).tone}`"
                      >
                        {{ getIndexStatusPresentation(profile.status).label }}
                      </span>
                      <span v-if="profile.is_active" class="current-tag">当前生效</span>
                    </div>
                    <div class="profile-item__meta">
                      {{ profile.model }} · {{ profile.dim }} 维 · 分块 {{ profile.chunk_size }} /
                      {{ profile.chunk_overlap }}
                    </div>
                  </div>

                  <div class="profile-item__stats">
                    <span>文本块 <strong>{{ formatNumber(profile.chunk_count) }}</strong></span>
                    <span>最近索引 <strong>{{ formatLastIndexedAt(profile.last_indexed_at) }}</strong></span>
                  </div>

                  <p
                    v-if="getProfileStatusHint(profile)"
                    class="state-hint"
                    :class="`state-hint--${getIndexStatusPresentation(profile.status).tone}`"
                  >
                    {{ getProfileStatusHint(profile) }}
                  </p>
                  <p v-if="profile.last_error" class="state-hint state-hint--danger">
                    {{ formatBackendError(profile.last_error) }}
                  </p>

                  <div class="profile-item__actions">
                    <button
                      v-if="!profile.is_active"
                      type="button"
                      class="ghost-button"
                      :disabled="isSwitchDisabled(profile)"
                      :title="switchTitle(profile)"
                      @click="handleSwitch(profile)"
                    >
                      {{ switchButtonLabel(profile) }}
                    </button>
                    <button
                      type="button"
                      class="ghost-button"
                      :disabled="
                        isBusy || !getRebuildAvailability(profile, hasLocalRunningTask).allowed
                      "
                      :title="rebuildTitle(profile)"
                      @click="handleRebuild(profile)"
                    >
                      {{ busyActionKey === `rebuild:${profile.id}` ? '启动中…' : '重建' }}
                    </button>
                    <button
                      v-if="profile.resumable"
                      type="button"
                      class="ghost-button"
                      :disabled="
                        isBusy || !getResumeAvailability(profile, hasLocalRunningTask).allowed
                      "
                      :title="resumeTitle(profile)"
                      @click="handleResume(profile)"
                    >
                      {{ busyActionKey === `resume:${profile.id}` ? '启动中…' : '继续构建' }}
                    </button>
                    <button
                      type="button" class="icon-button more-button"
                      aria-haspopup="menu" aria-expanded="false"
                      :aria-label="profile.label + '的更多操作'"
                      :disabled="isBusy"
                      @click="showLocalActions($event, profile)"
                    >
                      <AppIcon name="more" :size="16" />
                    </button>
                  </div>
                </article>
              </div>
            </template>

            <template v-else-if="manager === 'cloud'">
              <div class="subsection-head">
                <div>
                  <h3>模型服务</h3>
                  <p>支持 OpenAI 兼容服务，API Key 仅存入系统凭据库。</p>
                </div>
                <button type="button" class="ghost-button" :disabled="isBusy" @click="openCreateProvider">
                  <AppIcon name="plus" :size="14" />添加服务
                </button>
              </div>
              <p v-if="!cloudProviders.length" class="detail">先添加模型服务并设置 API Key，再确认云端授权。</p>
              <div v-else class="profile-list">
                <article
                  v-for="provider in cloudProviders"
                  :key="provider.id"
                  class="profile-item"
                >
                  <div class="profile-item__top">
                    <div class="profile-item__title">
                      <strong>{{ provider.label }}</strong>
                      <span
                        class="status-badge"
                        :class="provider.has_api_key ? 'status-badge--success' : 'status-badge--warning'"
                      >
                        {{ provider.has_api_key ? 'API Key 已设置' : '未设置 API Key' }}
                      </span>
                    </div>
                    <div class="profile-item__meta">
                      {{ maskBaseUrl(provider.base_url) }} · 模型 {{ provider.model }} · 超时
                      {{ formatNumber(provider.timeout_ms) }} ms
                    </div>
                  </div>

                  <div class="profile-item__actions">
                    <button
                      type="button"
                      class="ghost-button"
                      :disabled="isBusy"
                      @click="openEditProvider(provider)"
                    >
                      {{ provider.has_api_key ? '编辑' : '设置 API Key' }}
                    </button>
                    <button
                      type="button" class="icon-button more-button"
                      aria-haspopup="menu" aria-expanded="false"
                      :aria-label="provider.label + '的更多操作'"
                      :disabled="isBusy"
                      @click="showProviderActions($event, provider)"
                    >
                      <AppIcon name="more" :size="16" />
                    </button>
                  </div>
                </article>
              </div>

              <div v-if="setupProvider?.has_api_key || cloudConsent || cloudProfiles.length" class="subsection-head divider">
                <div>
                  <h3>云端授权 · {{ cloudConsent ? (cloudEnabled ? '已启用' : '已关闭') : '未授权' }}</h3>
                  <p>授权和开关同时适用于云端检索与 AI 对话。</p>
                </div>
                <button v-if="!cloudReady" type="button" class="ghost-button" :disabled="isBusy" @click="enableCloud">
                  {{ cloudConsent ? '启用云端' : '授权并启用云端' }}
                </button>
              </div>

              <div v-if="(cloudReady && setupProvider?.has_api_key) || cloudProfiles.length" class="subsection-head divider">
                <div>
                  <h3>云端索引</h3>
                  <p>选择模型与数据范围，确认上传预览后构建。构建完成后绑定即可参与检索。</p>
                </div>
                <button
                  type="button" class="ghost-button"
                  :disabled="isBusy || !cloudReady || !setupProvider?.has_api_key"
                  @click="openCreateCloudProfile"
                >
                  <AppIcon name="plus" :size="14" />新建云端配置
                </button>
              </div>
              <p v-if="cloudReady && cloudProfiles.length && cloudGate" class="detail">{{ cloudGate }}</p>
              <div v-if="cloudProfiles.length" class="profile-list">
                <article
                  v-for="profile in cloudProfiles"
                  :key="profile.id"
                  class="profile-item"
                  :class="{ 'is-active': profile.is_cloud_bound }"
                >
                  <div class="profile-item__top">
                    <div class="profile-item__title">
                      <strong>{{ profile.label }}</strong>
                      <span
                        class="status-badge"
                        :class="`status-badge--${getIndexStatusPresentation(profile.status).tone}`"
                      >
                        {{ getIndexStatusPresentation(profile.status).label }}
                      </span>
                      <span v-if="profile.is_cloud_bound" class="current-tag">当前云端索引</span>
                    </div>
                    <div class="profile-item__meta">
                      {{ providerLabelFor(profile) }} · {{ profile.model }} · {{ profile.dim }} 维 ·
                      分块 {{ profile.chunk_size }} / {{ profile.chunk_overlap }}
                    </div>
                  </div>

                  <div class="profile-item__stats">
                    <span>文本块 <strong>{{ formatNumber(profile.chunk_count) }}</strong></span>
                    <span>最近刷新 <strong>{{ formatLastIndexedAt(profile.last_indexed_at) }}</strong></span>
                    <span>范围 <strong>{{ getProfileScopeSummary(profile) }}</strong></span>
                  </div>

                  <p
                    v-if="getCloudProfileStatusHint(profile)"
                    class="state-hint"
                    :class="
                      profile.status === 'stale'
                        ? 'state-hint--warning'
                        : profile.status === 'incompatible'
                          ? 'state-hint--danger'
                          : `state-hint--${getIndexStatusPresentation(profile.status).tone}`
                    "
                  >
                    {{ getCloudProfileStatusHint(profile) }}
                  </p>
                  <p v-if="profile.last_error" class="state-hint state-hint--danger">
                    {{ formatBackendError(profile.last_error) }}
                  </p>

                  <div class="profile-item__actions">
                    <button
                      type="button"
                      class="ghost-button"
                      v-if="!profile.is_cloud_bound"
                      :disabled="isBusy || !bindAvailability(profile).allowed"
                      :title="bindTitle(profile)"
                      @click="handleBindCloud(profile)"
                    >
                      {{ bindButtonLabel(profile) }}
                    </button>
                    <button
                      type="button"
                      class="ghost-button"
                      :disabled="isBusy || !cloudFullBuildAvailability(profile).allowed"
                      :title="
                        cloudFullBuildAvailability(profile).allowed
                          ? undefined
                          : cloudFullBuildAvailability(profile).reason
                      "
                      @click="requestCloudBuild(profile, 'full')"
                    >
                      {{ profile.status === 'absent' ? '构建索引' : '重建索引' }}
                    </button>
                    <button
                      v-if="profile.resumable"
                      type="button"
                      class="ghost-button"
                      :disabled="isBusy || !cloudResumeAvailability(profile).allowed"
                      :title="
                        cloudResumeAvailability(profile).allowed
                          ? undefined
                          : cloudResumeAvailability(profile).reason
                      "
                      @click="requestCloudBuild(profile, 'resume')"
                    >
                      继续构建
                    </button>
                    <button
                      v-if="isProfileRunning(profile.id)"
                      type="button"
                      class="ghost-button"
                      :disabled="isBusy"
                      @click="requestCancelCloud(profile)"
                    >
                      取消构建
                    </button>
                    <button
                      type="button" class="icon-button more-button"
                      aria-haspopup="menu" aria-expanded="false"
                      :aria-label="profile.label + '的更多操作'"
                      :disabled="isBusy"
                      @click="showCloudActions($event, profile)"
                    >
                      <AppIcon name="more" :size="16" />
                    </button>
                  </div>
                </article>
              </div>
            </template>

            <template v-else-if="manager === 'privacy'">
              <div class="subsection-head">
                <div>
                  <h3>云端授权 · {{ cloudConsent ? '已授权' : '未授权' }}</h3>
                  <p v-if="settings.privacy.cloud_consent_at">授权时间 {{ formatDate(settings.privacy.cloud_consent_at) }}</p>
                  <p>撤销授权将关闭云端检索和云端对话，保留已有配置。</p>
                </div>
                <button v-if="cloudConsent" type="button" class="ghost-button danger" :disabled="isBusy" @click="requestRevokeConsent">
                  撤销授权
                </button>
                <button v-else type="button" class="ghost-button" :disabled="isBusy" @click="openConsentDialog">授权并启用云端</button>
              </div>
              <div class="local-only-card">
                <div class="subsection-head">
                  <div>
                    <h3>永不上传的内容</h3>
                    <p>
                      勾选后立即保存。云端检索会排除这些内容，已生成的对应索引块会从本机清理。
                    </p>
                  </div>
                </div>
                <div
                  v-if="localOnlyCourses.length > 0 || localOnlyTags.length > 0"
                  class="chip-list"
                >
                  <span v-for="item in localOnlyCourses" :key="`c:${item.id}`" class="chip">
                    课程 · {{ item.name }}
                  </span>
                  <span v-for="item in localOnlyTags" :key="`t:${item.id}`" class="chip">
                    标签 · {{ item.name }}
                  </span>
                </div>

                <div class="local-only-grid">
                  <div class="picker-block">
                    <div class="picker-head">
                      <strong>课程</strong>
                      <span>已选 {{ settings.privacy.local_only_course_ids.length }}</span>
                    </div>
                    <div v-if="courses.length === 0" class="picker-empty">暂无课程</div>
                    <div v-else class="check-grid">
                      <label v-for="course in courses" :key="course.id" class="check-item">
                        <input
                          type="checkbox"
                          :checked="isLocalOnlyCourse(course.id)"
                          :disabled="isBusy"
                          @change="onLocalOnlyCourseChange(course.id, $event)"
                        />
                        <span>{{ course.name }}</span>
                      </label>
                    </div>
                  </div>
                  <div class="picker-block">
                    <div class="picker-head">
                      <strong>标签</strong>
                      <span>已选 {{ settings.privacy.local_only_tag_ids.length }}</span>
                    </div>
                    <div v-if="tags.length === 0" class="picker-empty">暂无标签</div>
                    <div v-else class="check-grid">
                      <label v-for="tag in tags" :key="tag.id" class="check-item">
                        <input
                          type="checkbox"
                          :checked="isLocalOnlyTag(tag.id)"
                          :disabled="isBusy"
                          @change="onLocalOnlyTagChange(tag.id, $event)"
                        />
                        <span>{{ tag.name }}</span>
                      </label>
                    </div>
                  </div>
                </div>
              </div>

              <div class="preview-card">
                <div class="preview-card__head">
                  <strong>上传内容预览</strong>
                  <span v-if="previewTargetProfile">
                    预览配置：{{ previewTargetProfile.label
                    }}{{ previewTargetProfile.is_cloud_bound ? '' : '（未绑定）' }}
                  </span>
                </div>
                <p class="preview-card__warning">{{ CLOUD_FULLTEXT_NOTICE }}</p>
                <p v-if="previewError" class="state-hint state-hint--danger" role="alert">
                  {{ previewError }}
                </p>
                <div v-else-if="previewLines" class="preview-lines">
                  <p>{{ previewLines.scopeLine }}</p>
                  <p>{{ previewLines.volumeLine }}</p>
                  <p>{{ previewLines.excludedLine }}</p>
                </div>
                <p v-else class="state-hint state-hint--neutral">
                  创建云端配置后，可在这里查看上传范围和预计用量。
                </p>
                <p v-if="previewTargetProfile" class="preview-card__scope">
                  配置范围摘要：{{ getProfileScopeSummary(previewTargetProfile) }}
                </p>
              </div>
            </template>
            <RowMenu v-if="manager !== 'privacy'" ref="rowMenu" />
          </div>
        </BaseModal>
      </template>
    </div>

    <IndexProfileFormDialog
      :open="formOpen"
      :profile="editingProfile"
      :default-chunk-size="defaultChunkSize"
      :default-chunk-overlap="defaultChunkOverlap"
      @close="closeForm"
      @saved="handleProfileSaved"
    />

    <CloudProviderDialog
      :open="providerFormOpen"
      :provider="editingProvider"
      @close="closeProviderForm"
      @saved="handleProviderSaved"
    />

    <CloudProfileFormDialog
      :open="cloudProfileFormOpen"
      :profile="editingCloudProfile"
      :providers="providers"
      :preferred-provider-id="setupProvider?.id"
      :courses="courses"
      :tags="tags"
      :cloud-consent="cloudConsent"
      :cloud-enabled="cloudEnabled"
      :default-chunk-size="defaultChunkSize"
      :default-chunk-overlap="defaultChunkOverlap"
      @close="closeCloudProfileForm"
      @saved="handleCloudProfileSaved"
    />

    <CloudConsentDialog
      :open="consentDialogOpen"
      :provider-label="consentContext?.providerLabel ?? ''"
      :base-url="consentContext?.baseUrl ?? ''"
      :model="consentContext?.model ?? ''"
      :scope-summary="consentContext?.scopeSummary ?? SCOPE_ALL_SUMMARY"
      :preview="consentPreview"
      :loading-preview="consentPreviewLoading"
      :preview-error="consentPreviewError"
      :busy="consentBusy"
      :error-message="consentError"
      :error-guidance="consentErrorGuidance"
      @cancel="cancelConsentDialog"
      @confirm="confirmConsent"
    />

    <ConfirmDialog
      :open="confirmOpen"
      :title="confirmTitle"
      :message="confirmMessage"
      :confirm-text="confirmButtonText"
      :confirm-tone="confirmTone"
      :busy="isBusy"
      @cancel="cancelConfirm"
      @confirm="confirmAction"
    />
  </section>
</template>

<style scoped>
.index-settings {
  border-top: 1px solid var(--color-border);
  min-width: 0;
}

.setting-block {
  display: flex;
  flex-direction: column;
  gap: 9px;
  padding: 20px 8px;
  border-bottom: 1px solid var(--color-border);
}

.setting-row,
.title-line,
.cloud-controls,
.manage-link,
.privacy-link {
  display: flex;
  align-items: center;
  gap: 10px;
}

.setting-row,
.privacy-link {
  flex-wrap: wrap;
  justify-content: space-between;
}

h2,
.privacy-link strong {
  font-size: var(--font-section);
  font-weight: 600;
}

h3 {
  font-size: 13px;
  font-weight: 600;
}

.summary {
  font-size: 13px;
  color: var(--color-text-secondary);
  min-width: 0;
  overflow-wrap: anywhere;
}

.summary strong {
  color: var(--color-text);
  font-weight: 500;
}

.detail {
  display: block;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.summary .detail,
.privacy-link .detail {
  margin-top: 4px;
}

.manage-link,
.privacy-link,
.routing-grid button,
.cloud-switch {
  background: transparent;
  border: 0;
  color: inherit;
}

.manage-link {
  gap: 3px;
  padding: 3px 0;
  color: var(--color-accent-strong);
  font-size: 12.5px;
}

.manage-link:hover { text-decoration: underline; }

.privacy-link {
  flex-direction: row;
  width: 100%;
  text-align: left;
  border-radius: var(--radius-md);
}

.privacy-link:hover,
.routing-grid {
  background: var(--color-surface-soft);
}

.privacy-link > svg { color: var(--color-text-muted); }

.routing-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.routing-grid button {
  padding: 6px 16px;
  border: 1px solid transparent;
  font-size: 12.5px;
  border-radius: var(--radius-sm);
  color: var(--color-text-secondary);
}

.routing-grid button:hover:enabled { background: var(--color-surface-hover); }
.routing-grid button:disabled { color: var(--color-text-muted); cursor: not-allowed; }
.routing-grid button[aria-pressed="true"] {
  background: var(--color-surface-raised);
  border-color: var(--color-border);
  color: var(--color-accent-strong);
  font-weight: 600;
}

.cloud-controls { gap: 18px; }

.cloud-switch {
  width: 34px;
  padding: 3px;
  border-radius: 999px;
  background: var(--color-text-muted);
}

.cloud-switch::after {
  content: '';
  display: block;
  width: 14px;
  height: 14px;
  border-radius: 50%;
  background: white;
}

.cloud-switch[aria-checked="true"] { background: var(--color-accent); }
.cloud-switch[aria-checked="true"]::after { transform: translateX(14px); }

.manager-body {
  display: flex;
  flex-direction: column;
  gap: 14px;
  overflow-wrap: anywhere;
}

.divider,
.local-only-card {
  border-top: 1px solid var(--color-border);
  padding-top: 14px;
}

.subsection-head > div { flex: 1 1 270px; }
.subsection-head .ghost-button,
.setting-block .ghost-button { height: 30px; font-size: 12px; }
.danger { color: var(--color-danger); }
.more-button { margin-left: auto; }
.progress-section,
.index-body > .alert-bar,
.index-body > .notice-bar { margin: 14px 8px 0; }

.subsection-head {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: flex-end;
  justify-content: space-between;
}

.subsection-head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.profile-item,
.progress-panel,
.preview-card {
  padding: 13px 14px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.profile-item {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.profile-item__title {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  align-items: center;
  min-width: 0;
}

.profile-item__title strong {
  font-size: 13.5px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.profile-item__meta {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.status-badge,
.current-tag {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 12px;
  white-space: nowrap;
}

.status-badge::before {
  content: '';
  width: 6px;
  height: 6px;
  background: currentColor;
  border-radius: 50%;
}

.status-badge--neutral { color: var(--color-text-muted); }
.status-badge--accent, .current-tag { color: var(--color-accent-strong); }
.status-badge--success { color: var(--color-success); }
.status-badge--warning { color: var(--color-warning); }
.status-badge--danger { color: var(--color-danger); }

.progress-section {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.progress-list {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.progress-panel {
  display: flex;
  flex-direction: column;
  gap: 9px;
  border-color: var(--color-accent-border);
}

.progress-panel__head {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  justify-content: space-between;
}

.progress-panel__head strong {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  align-items: center;
  font-size: 12.5px;
  font-weight: 600;
}

.progress-channel,
.progress-mode {
  padding: 1px 6px;
  font-size: 10px;
  font-weight: 500;
  border-radius: 999px;
}

.progress-channel {
  color: var(--color-text-secondary);
  background: var(--color-surface);
  border: 1px solid var(--color-border);
}

.progress-mode {
  color: var(--color-accent);
  background: var(--color-accent-soft);
}

.progress-panel__head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.progress-panel__percent {
  flex: 0 0 auto;
  color: var(--color-accent);
  font-size: 15px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.progress-track {
  height: 7px;
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.progress-fill {
  height: 100%;
  background: var(--color-accent);
  border-radius: inherit;
  transition: width var(--transition-base);
}

.progress-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 14px;
  color: var(--color-text-muted);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.progress-panel__actions {
  display: flex;
  justify-content: flex-end;
}

.progress-panel__actions .ghost-button {
  height: 29px;
  padding: 0 11px;
  font-size: 12px;
}

.index-empty {
  display: flex;
  flex-direction: column;
  gap: 3px;
  align-items: center;
  padding: 18px 14px;
  text-align: center;
}

.index-empty p {
  color: var(--color-text-secondary);
  font-size: 12.5px;
  font-weight: 600;
}

.index-empty span {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.profile-list {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.profile-item.is-active {
  border-color: var(--color-accent-border);
}

.profile-item__top {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.profile-item__stats {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 16px;
  color: var(--color-text-muted);
  font-size: 11px;
}

.profile-item__stats strong {
  color: var(--color-text-secondary);
  font-weight: 500;
  font-variant-numeric: tabular-nums;
}

.state-hint {
  padding: 6px 9px;
  font-size: 11.5px;
  line-height: 1.55;
  border-radius: var(--radius-sm);
  overflow-wrap: anywhere;
}

.state-hint--neutral {
  color: var(--color-text-muted);
  background: var(--color-surface);
}

.state-hint--accent {
  color: var(--color-accent);
  background: var(--color-accent-soft);
}

.state-hint--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
}

.state-hint--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.profile-item__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding-top: 2px;
}

.profile-item__actions .ghost-button,
.profile-item__actions .primary-button {
  height: 29px;
  padding: 0 10px;
  font-size: 11.5px;
}

.local-only-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.chip-list {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.chip {
  max-width: 100%;
  padding: 2px 8px;
  color: var(--color-text-secondary);
  font-size: 10.5px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 999px;
  overflow-wrap: anywhere;
}

.local-only-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.picker-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding: 9px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.picker-head {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
  font-size: 11.5px;
}

.picker-head span {
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.picker-empty {
  color: var(--color-text-muted);
  font-size: 11px;
}

.check-grid {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: 160px;
  overflow-y: auto;
}

.check-item {
  display: flex;
  gap: 7px;
  align-items: flex-start;
  padding: 3px 2px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.5;
  cursor: pointer;
  overflow-wrap: anywhere;
}

.check-item input {
  flex: 0 0 auto;
  margin-top: 2px;
}

.preview-card {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.preview-card__head {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 12px;
  align-items: baseline;
  justify-content: space-between;
  font-size: 12px;
}

.preview-card__head strong {
  font-weight: 600;
}

.preview-card__head span {
  color: var(--color-text-muted);
  font-size: 11px;
}

.preview-card__warning {
  color: var(--color-warning);
  font-size: 11.5px;
  line-height: 1.55;
}

.preview-lines {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.preview-lines p {
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
}

.preview-card__scope {
  color: var(--color-text-muted);
  font-size: 11px;
}

.alert-bar,
.notice-bar {
  display: flex;
  gap: 9px;
  align-items: flex-start;
  padding: 10px 12px;
  font-size: 12px;
  border-radius: var(--radius-sm);
}

.alert-bar {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.notice-bar {
  color: var(--color-success);
  background: var(--color-success-soft);
  align-items: center;
}

.alert-bar__content {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.alert-bar__content span,
.notice-bar span {
  overflow-wrap: anywhere;
}

.alert-bar__content small {
  color: var(--color-text-secondary);
  font-size: 11px;
  line-height: 1.5;
}

.alert-bar__action {
  flex: 0 0 auto;
  padding: 2px 8px;
  color: var(--color-danger);
  font-size: 11.5px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.alert-bar__dismiss {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 11.5px;
  background: transparent;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.settings-state {
  display: flex;
  gap: 9px;
  align-items: center;
  padding: 8px 0;
  color: var(--color-text-muted);
  font-size: 12.5px;
}

.settings-state--error {
  color: var(--color-danger);
}

.settings-state .ghost-button {
  margin-left: auto;
  height: 28px;
  font-size: 12px;
}

@container settings (max-width: 500px) {
  .routing-grid { width: 100%; }
  .routing-grid button { padding: 6px 2px; }
  .setting-block { padding: 16px 4px; }
  .cloud-controls { gap: 10px; }
}

@media (max-width: 540px) {
  .local-only-grid { grid-template-columns: minmax(0, 1fr); }
}
</style>
