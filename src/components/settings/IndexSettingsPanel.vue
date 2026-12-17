<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'
import AppIcon from '@/components/common/AppIcon.vue'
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
  IndexStatusView,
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
  CLOUD_LOCAL_SUMMARY_COPY,
  CLOUD_NO_AUTO_UPLOAD_COPY,
  RETRIEVAL_ROUTING_OPTIONS,
  REVOKE_CONSENT_MESSAGE,
  ROUTING_SCOPE_NOTE,
  SCOPE_ALL_SUMMARY,
  SHAPE_A_CLOUD_DISABLED_HINT,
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
const indexStatus = ref<IndexStatusView | null>(null)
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
const selectedBackend = ref<'local' | 'cloud'>('local')

type SettingsGroup = 'local' | 'cloud' | 'privacy'
const activeGroup = ref<SettingsGroup>('local')
const groupTabs: Array<{ value: SettingsGroup; label: string }> = [
  { value: 'local', label: '本地索引' },
  { value: 'cloud', label: '云端与融合' },
  { value: 'privacy', label: '隐私与授权' },
]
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
const boundPreview = computed(() => {
  const bound = boundCloudProfile.value
  if (!bound) return null
  const preview = cloudPreview.value
  if (!preview) return null
  if (!preview.profile_id || preview.profile_id === bound.id) return preview
  return null
})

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
const hasCloudRunningTask = computed(
  () =>
    cloudProfiles.value.some((profile) => profile.status === 'building') ||
    progressEntries.value.some((entry) =>
      cloudProfiles.value.some((profile) => profile.id === entry.profile_id),
    ),
)
const groupBadges = computed<
  Record<SettingsGroup, { text: string; tone: 'accent' | 'warning' } | null>
>(() => ({
  local: hasLocalRunningTask.value ? { text: '构建中', tone: 'accent' } : null,
  cloud: hasCloudRunningTask.value ? { text: '构建中', tone: 'accent' } : null,
  privacy: !cloudConsent.value ? { text: '未授权', tone: 'warning' } : null,
}))

watch(errorCode, (code) => {
  if (code === 'CONSENT_REQUIRED' || code === 'CLOUD_NOT_ENABLED') {
    activeGroup.value = 'privacy'
  }
})

function onGroupKeydown(event: KeyboardEvent): void {
  const keys = ['ArrowLeft', 'ArrowRight', 'Home', 'End']
  if (!keys.includes(event.key)) return
  event.preventDefault()
  const index = groupTabs.findIndex((tab) => tab.value === activeGroup.value)
  let next = index
  if (event.key === 'ArrowLeft') next = (index + groupTabs.length - 1) % groupTabs.length
  if (event.key === 'ArrowRight') next = (index + 1) % groupTabs.length
  if (event.key === 'Home') next = 0
  if (event.key === 'End') next = groupTabs.length - 1
  activeGroup.value = groupTabs[next].value
  const buttons = (event.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>(
    '[role="tab"]',
  )
  buttons[next]?.focus()
}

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
      return '手动刷新云端索引'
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
    indexStatus.value = settingsView.index_status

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

async function handleCloudFullBuild(profile: EmbeddingProfileView): Promise<void> {
  if (isBusy.value) return
  const availability = cloudFullBuildAvailability(profile)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }
  await runAction(`cloud-rebuild:${profile.id}`, async () => {
    await ragApi.startIndexBuild(profile.id, 'full', {
      activateOnSuccess: false,
      fullScan: false,
    })
    noticeMessage.value = `已开始全量构建云端配置「${profile.label}」`
    await loadIndexData({ silent: true })
  })
}

async function handleCloudResume(profile: EmbeddingProfileView): Promise<void> {
  if (isBusy.value) return
  const availability = cloudResumeAvailability(profile)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }
  await runAction(`cloud-resume:${profile.id}`, async () => {
    await ragApi.startIndexBuild(profile.id, 'resume', {
      activateOnSuccess: false,
      fullScan: false,
    })
    noticeMessage.value = `已开始继续构建云端配置「${profile.label}」`
    await loadIndexData({ silent: true })
  })
}

async function requestManualRefresh(profile: EmbeddingProfileView): Promise<void> {
  if (isBusy.value) return
  const availability = manualRefreshAvailability(profile)
  if (!availability.allowed) {
    errorMessage.value = availability.reason
    return
  }
  if (!cloudPreview.value || cloudPreview.value.profile_id !== profile.id) {
    await loadPreviewFor(profile.id)
  }
  const plan = resolveCloudManualRefreshPlan(profile)
  confirmState.value = {
    kind: 'manualRefresh',
    profileId: profile.id,
    label: profile.label,
    mode: plan.mode,
    fullScan: plan.fullScan,
    message: buildManualRefreshConfirmMessage(profile.label, cloudPreview.value),
  }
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
    noticeMessage.value = `检索路由已切换为「${getRoutingLabel(routing)}」；${ROUTING_SCOPE_NOTE}`
    await loadIndexData({ silent: true })
  })
}

async function openConsentDialog(): Promise<void> {
  if (consentDialogOpen.value) return
  const bound = boundCloudProfile.value
  const candidate = bound ?? cloudProfiles.value[0] ?? null
  const provider = candidate
    ? providers.value.find((item) => item.id === candidate.provider_id) ?? null
    : (cloudProviders.value[0] ?? null)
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
  if (!cloudConsent.value) {
    await openConsentDialog()
    return
  }
  await runAction('cloud-enable', async () => {
    await ragApi.updateBackendSettings({ chat: { cloud_enabled: true } })
    noticeMessage.value = '云端能力已启用'
    await loadIndexData({ silent: true })
  })
}

async function toggleCloudEnabled(next: boolean): Promise<void> {
  if (isBusy.value) return
  if (next && !cloudConsent.value) {
    errorMessage.value = '请先完成云端授权后再启用云端能力'
    await openConsentDialog()
    return
  }
  const ok = await runAction('cloud-toggle', async () => {
    await ragApi.updateBackendSettings({ chat: { cloud_enabled: next } })
    noticeMessage.value = next
      ? '云端能力已启用'
      : '云端能力已关闭，云端优先 / 混合路由将降级为本地检索'
    await loadIndexData({ silent: true })
  })
  if (!ok) await loadIndexData({ silent: true })
}

async function onCloudSwitchChange(event: Event): Promise<void> {
  const checked = (event.target as HTMLInputElement).checked
  await toggleCloudEnabled(checked)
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
    <div class="index-settings__head">
      <div class="index-settings__title">
        <span class="index-settings__icon">
          <AppIcon name="sparkles" :size="16" />
        </span>
        <div>
          <h2>智能能力 · 检索索引</h2>
          <p>
            本地索引常驻本机；云端索引与融合检索按需启用，外发内容始终由你授权并控制范围。
          </p>
        </div>
      </div>
    </div>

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
          <div class="section-heading">
            <div>
              <h3>索引构建进度</h3>
              <p>本地与云端任务按任务标识分别展示，可同时构建并分别取消。</p>
            </div>
          </div>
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

        <div
          class="index-tabs"
          role="tablist"
          aria-label="检索索引设置分组"
          @keydown="onGroupKeydown"
        >
          <button
            v-for="tab in groupTabs"
            :key="tab.value"
            type="button"
            class="index-tab"
            :class="{ 'is-active': activeGroup === tab.value }"
            role="tab"
            :aria-selected="activeGroup === tab.value"
            :tabindex="activeGroup === tab.value ? 0 : -1"
            @click="activeGroup = tab.value"
          >
            <span class="index-tab__label">{{ tab.label }}</span>
            <span
              v-if="groupBadges[tab.value]"
              class="index-tab__badge"
              :class="`index-tab__badge--${groupBadges[tab.value]?.tone}`"
            >
              {{ groupBadges[tab.value]?.text }}
            </span>
          </button>
        </div>

        <div
          class="index-group"
          :class="{ 'is-hidden': activeGroup !== 'local' }"
          role="tabpanel"
          aria-label="本地索引"
        >
        <!-- 形态 A -->
        <section class="index-subsection shape-section">
          <div class="section-heading">
            <div>
              <h3>单活索引（形态 A）</h3>
              <p>本地常驻索引；切换或重建期间旧索引继续可用，完成后自动切换。</p>
            </div>
            <span class="shape-badge">形态 A</span>
          </div>

          <div v-if="activeProfile" class="current-card">
            <div class="current-card__top">
              <div class="current-card__name">
                <strong>{{ activeProfile.label }}</strong>
                <span class="status-badge" :class="`status-badge--${activePresentation.tone}`">
                  {{ activePresentation.label }}
                </span>
                <span class="current-tag">当前生效</span>
              </div>
              <span class="current-card__model">
                {{ activeProfile.model }} · {{ activeProfile.dim }} 维
              </span>
            </div>

            <dl class="current-facts">
              <div>
                <dt>文本块</dt>
                <dd>{{ formatNumber(activeProfile.chunk_count) }}</dd>
              </div>
              <div>
                <dt>最近索引</dt>
                <dd>{{ formatLastIndexedAt(activeProfile.last_indexed_at) }}</dd>
              </div>
              <div>
                <dt>分块参数</dt>
                <dd>{{ activeProfile.chunk_size }} / {{ activeProfile.chunk_overlap }}</dd>
              </div>
            </dl>

            <p
              v-if="activeHint"
              class="state-hint"
              :class="`state-hint--${activePresentation.tone}`"
            >
              {{ activeHint }}
            </p>
            <p v-if="activeProfile.last_error" class="state-hint state-hint--danger">
              {{ formatBackendError(activeProfile.last_error) }}
            </p>
          </div>

          <div v-else class="current-empty">
            <div>
              <strong>尚未建立本地常驻索引</strong>
              <p>新建本地索引配置并完成首次构建后，即可在本地检索笔记与知识点。</p>
            </div>
            <button type="button" class="primary-button" :disabled="isBusy" @click="openCreate">
              <AppIcon name="plus" :size="15" />
              新建本地索引配置
            </button>
          </div>

          <div class="index-subsection nested-subsection">
            <h3>索引后端</h3>
            <div class="backend-grid" role="radiogroup" aria-label="索引后端">
              <button
                type="button"
                class="backend-option"
                :class="{ 'is-selected': selectedBackend === 'local' }"
                role="radio"
                :aria-checked="selectedBackend === 'local'"
                @click="selectedBackend = 'local'"
              >
                <span class="backend-option__head">
                  <strong>本地</strong>
                  <span class="backend-option__badge">已选中</span>
                </span>
                <small>使用本地 ONNX 模型生成向量，笔记内容不会离开本机。</small>
              </button>
              <button
                type="button"
                class="backend-option is-disabled"
                role="radio"
                aria-checked="false"
                aria-disabled="true"
                disabled
              >
                <span class="backend-option__head">
                  <strong>云端</strong>
                  <span class="backend-option__badge">不在本期</span>
                </span>
                <small>{{ SHAPE_A_CLOUD_DISABLED_HINT }}</small>
              </button>
            </div>
          </div>

          <div class="index-subsection nested-subsection">
            <div class="subsection-head">
              <div>
                <h3>本地索引配置</h3>
                <p>切换嵌入模型需要重建索引；构建完成前旧索引保持可查询。</p>
              </div>
              <button type="button" class="ghost-button" :disabled="isBusy" @click="openCreate">
                <AppIcon name="plus" :size="14" />
                新建本地配置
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
                    type="button"
                    class="ghost-button"
                    :disabled="isBusy || !getEditAvailability(profile, hasLocalRunningTask).allowed"
                    :title="editTitle(profile)"
                    @click="openEdit(profile)"
                  >
                    编辑
                  </button>
                  <button
                    type="button"
                    class="ghost-button profile-delete"
                    :disabled="
                      isBusy || !getDeleteAvailability(profile, hasLocalRunningTask).allowed
                    "
                    :title="deleteTitle(profile)"
                    @click="requestDeleteLocal(profile)"
                  >
                    删除
                  </button>
                </div>
              </article>
            </div>
          </div>
        </section>
        </div>

        <div
          class="index-group"
          :class="{ 'is-hidden': activeGroup !== 'cloud' }"
          role="tabpanel"
          aria-label="云端与融合"
        >
        <!-- 形态 B -->
        <section class="index-subsection shape-section shape-section--split">
          <div class="section-heading">
            <div>
              <h3>双索引与融合（形态 B）</h3>
              <p>本地常驻索引与云端索引并行；检索按所选路由合并两路结果。</p>
            </div>
            <span class="shape-badge shape-badge--b">形态 B</span>
          </div>

          <div class="summary-card">
            <div class="summary-card__head">
              <strong>本地常驻索引摘要</strong>
              <span
                v-if="activeProfile"
                class="status-badge"
                :class="`status-badge--${activePresentation.tone}`"
              >
                {{ activePresentation.label }}
              </span>
            </div>
            <template v-if="activeProfile">
              <div class="summary-card__meta">
                <strong>{{ activeProfile.label }}</strong>
                <span>{{ activeProfile.model }} · {{ activeProfile.dim }} 维</span>
                <span>文本块 {{ formatNumber(activeProfile.chunk_count) }}</span>
              </div>
              <p class="summary-card__note">{{ CLOUD_LOCAL_SUMMARY_COPY }}</p>
            </template>
            <p v-else class="state-hint state-hint--neutral">
              尚未建立本地常驻索引，请先在「本地索引」分组完成本地配置与构建。
            </p>
          </div>

          <div class="cloud-card">
            <div class="cloud-card__head">
              <div>
                <h4>云端索引</h4>
                <p>仅在你手动刷新 / 重建时向云端发送允许范围内容。</p>
              </div>
            </div>

            <template v-if="boundCloudProfile">
              <div class="profile-item__title">
                <strong>{{ boundCloudProfile.label }}</strong>
                <span
                  class="status-badge"
                  :class="`status-badge--${getIndexStatusPresentation(boundCloudProfile.status).tone}`"
                >
                  {{ getIndexStatusPresentation(boundCloudProfile.status).label }}
                </span>
                <span class="current-tag">当前云端索引</span>
              </div>
              <div class="profile-item__meta">
                {{ providerLabelFor(boundCloudProfile) }} · {{ boundCloudProfile.model }} ·
                {{ boundCloudProfile.dim }} 维 · 分块 {{ boundCloudProfile.chunk_size }} /
                {{ boundCloudProfile.chunk_overlap }}
              </div>

              <dl class="current-facts">
                <div>
                  <dt>文本块</dt>
                  <dd>{{ formatNumber(boundCloudProfile.chunk_count) }}</dd>
                </div>
                <div>
                  <dt>最近刷新</dt>
                  <dd>{{ formatLastIndexedAt(boundCloudProfile.last_indexed_at) }}</dd>
                </div>
                <div>
                  <dt>允许范围</dt>
                  <dd>{{ getProfileScopeSummary(boundCloudProfile) }}</dd>
                </div>
                <div>
                  <dt>仅本地排除</dt>
                  <dd v-if="boundPreview">
                    课程 {{ boundPreview.excluded_course_count }} / 知识点
                    {{ boundPreview.excluded_point_count }} / 笔记
                    {{ boundPreview.excluded_note_count }}
                  </dd>
                  <dd v-else>—</dd>
                </div>
              </dl>

              <p
                v-if="getCloudProfileStatusHint(boundCloudProfile)"
                class="state-hint"
                :class="
                  boundCloudProfile.status === 'stale'
                    ? 'state-hint--warning'
                    : boundCloudProfile.status === 'incompatible'
                      ? 'state-hint--danger'
                      : `state-hint--${getIndexStatusPresentation(boundCloudProfile.status).tone}`
                "
              >
                {{ getCloudProfileStatusHint(boundCloudProfile) }}
              </p>
              <p v-if="boundCloudProfile.last_error" class="state-hint state-hint--danger">
                {{ formatBackendError(boundCloudProfile.last_error) }}
              </p>
              <p class="cloud-auto-note">{{ CLOUD_NO_AUTO_UPLOAD_COPY }}</p>

              <div class="profile-item__actions cloud-actions">
                <button
                  type="button"
                  class="primary-button"
                  :disabled="isBusy || !manualRefreshAvailability(boundCloudProfile).allowed"
                  :title="
                    manualRefreshAvailability(boundCloudProfile).allowed
                      ? undefined
                      : manualRefreshAvailability(boundCloudProfile).reason
                  "
                  @click="requestManualRefresh(boundCloudProfile)"
                >
                  {{ busyActionKey === 'preview-refresh' ? '准备中…' : '手动刷新云端索引' }}
                </button>
                <button
                  type="button"
                  class="ghost-button"
                  :disabled="isBusy || !cloudFullBuildAvailability(boundCloudProfile).allowed"
                  :title="
                    cloudFullBuildAvailability(boundCloudProfile).allowed
                      ? undefined
                      : cloudFullBuildAvailability(boundCloudProfile).reason
                  "
                  @click="handleCloudFullBuild(boundCloudProfile)"
                >
                  {{
                    busyActionKey === `cloud-rebuild:${boundCloudProfile.id}`
                      ? '启动中…'
                      : '全量重建'
                  }}
                </button>
                <button
                  v-if="boundCloudProfile.resumable"
                  type="button"
                  class="ghost-button"
                  :disabled="isBusy || !cloudResumeAvailability(boundCloudProfile).allowed"
                  :title="
                    cloudResumeAvailability(boundCloudProfile).allowed
                      ? undefined
                      : cloudResumeAvailability(boundCloudProfile).reason
                  "
                  @click="handleCloudResume(boundCloudProfile)"
                >
                  继续构建
                </button>
                <button
                  v-if="isProfileRunning(boundCloudProfile.id)"
                  type="button"
                  class="ghost-button"
                  :disabled="isBusy"
                  @click="requestCancelCloud(boundCloudProfile)"
                >
                  取消构建
                </button>
                <button
                  type="button"
                  class="ghost-button"
                  :disabled="isBusy || isProfileRunning(boundCloudProfile.id)"
                  @click="openEditCloudProfile(boundCloudProfile)"
                >
                  编辑范围 / 标签
                </button>
                <button
                  type="button"
                  class="ghost-button"
                  :disabled="isBusy || isProfileRunning(boundCloudProfile.id)"
                  :title="
                    isProfileRunning(boundCloudProfile.id)
                      ? '云端索引构建进行中，请等待完成或先取消'
                      : undefined
                  "
                  @click="requestUnbindCloud"
                >
                  解绑
                </button>
                <button
                  type="button"
                  class="ghost-button profile-delete"
                  disabled
                  :title="cloudDeleteAvailability(boundCloudProfile).reason"
                >
                  删除配置
                </button>
              </div>
            </template>

            <div v-else class="cloud-empty">
              <strong>尚未绑定云端索引</strong>
              <p>
                在下方云端配置列表中完成手动构建后点击「绑定」，即可用于云端优先 / 混合检索。
              </p>
              <p class="cloud-auto-note">{{ CLOUD_NO_AUTO_UPLOAD_COPY }}</p>
            </div>

            <p
              v-if="cloudGate && boundCloudProfile"
              class="state-hint state-hint--warning cloud-gate"
              role="status"
            >
              {{ cloudGate }}
            </p>
            <p
              v-else-if="cloudGate"
              class="state-hint state-hint--neutral cloud-gate"
              role="status"
            >
              {{ cloudGate }}
            </p>
          </div>

          <div class="summary-card cloud-config-section">
            <div class="subsection-head">
              <div>
                <h4>云端配置列表</h4>
                <p>
                  未绑定配置可编辑范围、构建与删除，但不会参与查询；已绑定配置标记为「当前云端索引」。
                </p>
              </div>
              <button
                type="button"
                class="ghost-button"
                :disabled="isBusy"
                @click="openCreateCloudProfile"
              >
                <AppIcon name="plus" :size="14" />
                新建云端配置
              </button>
            </div>

            <div v-if="cloudProfiles.length === 0" class="empty-panel index-empty">
              <p>还没有云端索引配置</p>
              <span>先在下方配置云端服务提供方与 API Key，再授权并创建云端配置。</span>
            </div>

            <div v-else class="profile-list">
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
                    @click="handleCloudFullBuild(profile)"
                  >
                    全量构建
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
                    @click="handleCloudResume(profile)"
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
                    type="button"
                    class="ghost-button"
                    :disabled="isBusy || isProfileRunning(profile.id)"
                    @click="openEditCloudProfile(profile)"
                  >
                    编辑范围 / 标签
                  </button>
                  <button
                    type="button"
                    class="ghost-button profile-delete"
                    :disabled="isBusy || !cloudDeleteAvailability(profile).allowed"
                    :title="
                      cloudDeleteAvailability(profile).allowed
                        ? undefined
                        : cloudDeleteAvailability(profile).reason
                    "
                    @click="requestDeleteCloud(profile)"
                  >
                    删除
                  </button>
                </div>
              </article>
            </div>
          </div>

          <div class="routing-section">
            <div class="subsection-head">
              <div>
                <h4>检索路由</h4>
                <p>{{ ROUTING_SCOPE_NOTE }}</p>
              </div>
            </div>
            <div class="routing-grid" role="radiogroup" aria-label="检索路由">
              <button
                v-for="option in RETRIEVAL_ROUTING_OPTIONS"
                :key="option.value"
                type="button"
                class="routing-option"
                :class="{
                  'is-selected': settings.retrieval.routing === option.value,
                  'is-disabled': !isRoutingSelectable(option.value, routingState),
                }"
                role="radio"
                :aria-checked="settings.retrieval.routing === option.value"
                :disabled="isBusy || !isRoutingSelectable(option.value, routingState)"
                :title="getRoutingDisabledReason(option.value, routingState) || undefined"
                @click="handleRoutingChange(option.value)"
              >
                <span class="routing-option__title">
                  <strong>{{ option.label }}</strong>
                  <span class="routing-code">{{ option.value }}</span>
                </span>
                <small>{{ option.description }}</small>
                <small
                  v-if="getRoutingDisabledReason(option.value, routingState)"
                  class="routing-disabled"
                >
                  {{ getRoutingDisabledReason(option.value, routingState) }}
                </small>
              </button>
            </div>
            <p v-if="routingSummary && routingSummary.degraded" class="state-hint state-hint--warning">
              已配置：{{ routingSummary.configuredLabel }}；当前实际生效：{{
                routingSummary.effectiveLabel
              }}。{{ routingSummary.notice }}
            </p>
            <p v-else-if="routingSummary" class="state-hint state-hint--neutral">
              当前路由：{{ routingSummary.configuredLabel }}（{{ routingSummary.effectiveLabel }}）
            </p>
          </div>

          <div class="provider-section">
            <div class="subsection-head">
              <div>
                <h4>云端服务配置</h4>
                <p>
                  支持 OpenAI 兼容嵌入服务；API Key 仅写入系统凭据库，数据库只保存引用，界面不回显明文。
                </p>
              </div>
              <button
                type="button"
                class="ghost-button"
                :disabled="isBusy"
                @click="openCreateProvider"
              >
                <AppIcon name="plus" :size="14" />
                新建提供方
              </button>
            </div>

            <div v-if="cloudProviders.length === 0" class="empty-panel index-empty">
              <p>尚未配置云端服务提供方</p>
              <span>新建 openai_compatible 提供方并设置 API Key 后，才能创建云端索引配置。</span>
            </div>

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
                    编辑
                  </button>
                  <button
                    v-if="provider.has_api_key"
                    type="button"
                    class="ghost-button"
                    :disabled="isBusy"
                    @click="requestClearProviderKey(provider)"
                  >
                    清除 Key
                  </button>
                  <button
                    type="button"
                    class="ghost-button profile-delete"
                    :disabled="isBusy"
                    @click="requestDeleteProvider(provider)"
                  >
                    删除
                  </button>
                </div>
              </article>
            </div>
          </div>
        </section>
        </div>

        <div
          class="index-group"
          :class="{ 'is-hidden': activeGroup !== 'privacy' }"
          role="tabpanel"
          aria-label="隐私与授权"
        >
          <div class="privacy-section">
            <div class="section-heading">
              <div>
                <h3>隐私与云端授权</h3>
                <p>云端请求需先授权并打开云端能力总开关；标记为仅本地的内容不会上传。</p>
              </div>
            </div>

            <div class="auth-card">
              <div class="auth-grid">
                <div class="auth-fact">
                  <span class="auth-fact__label">授权状态</span>
                  <strong :class="cloudConsent ? 'text-success' : 'text-muted'">
                    {{ cloudConsent ? '已授权' : '未授权' }}
                  </strong>
                  <small>
                    {{
                      settings.privacy.cloud_consent_at
                        ? `首次授权时间：${formatDate(settings.privacy.cloud_consent_at)}`
                        : '首次授权时间：未授权'
                    }}
                  </small>
                </div>
                <div class="auth-fact">
                  <span class="auth-fact__label">云端能力总开关</span>
                  <label class="switch-line" :class="{ 'is-disabled': !cloudConsent || isBusy }">
                    <input
                      type="checkbox"
                      :checked="cloudEnabled"
                      :disabled="!cloudConsent || isBusy"
                      @change="onCloudSwitchChange"
                    />
                    <span>{{ cloudEnabled ? '已启用' : '已关闭' }}</span>
                  </label>
                  <small v-if="!cloudConsent">需先完成云端授权后才能打开</small>
                  <small v-else>关闭后云端优先 / 混合路由将降级为本地检索</small>
                </div>
              </div>

              <div class="auth-actions">
                <button
                  v-if="!cloudConsent"
                  type="button"
                  class="primary-button"
                  :disabled="isBusy"
                  @click="openConsentDialog"
                >
                  授权并启用云端
                </button>
                <button
                  v-else-if="!cloudEnabled"
                  type="button"
                  class="primary-button"
                  :disabled="isBusy"
                  @click="enableCloud"
                >
                  启用云端
                </button>
                <span v-else class="auth-enabled-note">云端能力已授权并启用</span>
                <button
                  v-if="cloudConsent"
                  type="button"
                  class="ghost-button"
                  :disabled="isBusy"
                  @click="requestRevokeConsent"
                >
                  撤销授权
                </button>
              </div>
            </div>

            <div class="local-only-card">
              <div class="subsection-head">
                <div>
                  <h5>仅本地课程与标签</h5>
                  <p>
                    勾选后立即保存；后续云端查询会排除这些内容，现有云端块中的排除内容会从本地库清理并标记待刷新，不会自动上传。
                  </p>
                </div>
              </div>
              <div class="local-only-summary">
                <span>仅本地课程已选 {{ settings.privacy.local_only_course_ids.length }} 门</span>
                <span>仅本地标签已选 {{ settings.privacy.local_only_tag_ids.length }} 个</span>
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
                <strong>外发预览</strong>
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
                尚未创建云端配置，暂无法统计外发内容；创建云端配置后会在此显示课程 / 知识点 /
                笔记数量、预计块数、字符数与请求批次数。
              </p>
              <p v-if="previewTargetProfile" class="preview-card__scope">
                配置范围摘要：{{ getProfileScopeSummary(previewTargetProfile) }}
              </p>
            </div>
          </div>

        </div>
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
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-lg);
}

.index-settings__head {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 22px 0;
}

.index-settings__title {
  display: flex;
  gap: 11px;
  align-items: flex-start;
}

.index-settings__icon {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 30px;
  height: 30px;
  margin-top: 1px;
  color: var(--color-text-secondary);
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 7px;
}

.index-settings__head h2 {
  font-size: 14px;
  font-weight: 600;
}

.index-settings__head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.6;
}

.index-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 16px 22px 20px;
}

.index-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 4px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.index-tab {
  display: inline-flex;
  flex: 1 1 auto;
  gap: 7px;
  align-items: center;
  justify-content: center;
  height: 32px;
  padding: 0 14px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  white-space: nowrap;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.index-tab:hover {
  color: var(--color-text);
}

.index-tab.is-active {
  color: var(--color-text);
  background: var(--color-surface);
  border-color: var(--color-border);
  box-shadow: var(--shadow-sm);
}

.index-tab__badge {
  padding: 1px 7px;
  font-size: 10px;
  font-weight: 600;
  border-radius: 999px;
}

.index-tab__badge--accent {
  color: var(--color-accent);
  background: var(--color-accent-soft);
}

.index-tab__badge--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
}

.index-group {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.index-group.is-hidden {
  display: none;
}

.index-group:not(.is-hidden) {
  animation: index-group-in 0.2s ease;
}

@keyframes index-group-in {
  from {
    opacity: 0;
    transform: translateY(3px);
  }

  to {
    opacity: 1;
    transform: none;
  }
}

@media (prefers-reduced-motion: reduce) {
  .index-group:not(.is-hidden) {
    animation: none;
  }
}

.index-group > .privacy-section {
  padding-top: 0;
  border-top: 0;
}

.index-subsection {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.index-subsection h3,
.section-heading h3 {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--color-text-secondary);
}

.shape-section {
  gap: 14px;
  padding-top: 14px;
  border-top: 1px solid var(--color-border);
}

.shape-section:first-of-type {
  padding-top: 0;
  border-top: 0;
}

.section-heading {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: flex-start;
  justify-content: space-between;
}

.section-heading p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.shape-badge {
  flex: 0 0 auto;
  padding: 2px 8px;
  color: var(--color-accent);
  font-size: 10.5px;
  font-weight: 600;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 999px;
}

.shape-badge--b {
  color: var(--color-text-secondary);
  background: var(--color-surface-soft);
  border-color: var(--color-border);
}

.nested-subsection {
  gap: 7px;
}

.subsection-head {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: flex-end;
  justify-content: space-between;
}

.subsection-head h4,
.subsection-head h5 {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--color-text-secondary);
}

.subsection-head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.subsection-head .ghost-button,
.current-empty .primary-button,
.cloud-card__head .ghost-button {
  height: 30px;
  padding: 0 11px;
  font-size: 12px;
}

.current-card,
.profile-item,
.progress-panel,
.summary-card,
.cloud-card,
.auth-card,
.local-only-card,
.preview-card {
  padding: 13px 14px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.current-card,
.profile-item {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.current-card__top {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
}

.current-card__name,
.profile-item__title {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  align-items: center;
  min-width: 0;
}

.current-card__name strong,
.profile-item__title strong {
  font-size: 13.5px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.current-card__model,
.profile-item__meta {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.current-facts {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(120px, 1fr));
  gap: 8px;
  margin: 0;
}

.current-facts > div {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
  padding: 7px 9px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.current-facts dt {
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.current-facts dd {
  margin: 0;
  color: var(--color-text);
  font-size: 12.5px;
  overflow-wrap: anywhere;
}

.current-empty {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  align-items: center;
  justify-content: space-between;
  padding: 14px;
  background: var(--color-surface-soft);
  border: 1px dashed var(--color-border-strong);
  border-radius: var(--radius-md);
}

.current-empty strong {
  font-size: 13px;
  font-weight: 600;
}

.current-empty p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.status-badge,
.current-tag {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  font-size: 10.5px;
  font-weight: 600;
  white-space: nowrap;
  border: 1px solid transparent;
  border-radius: 999px;
}

.status-badge--neutral {
  color: var(--color-text-muted);
  background: var(--color-surface);
  border-color: var(--color-border);
}

.status-badge--accent {
  color: var(--color-accent);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.status-badge--success {
  color: var(--color-success);
  background: var(--color-success-soft);
}

.status-badge--warning {
  color: var(--color-warning);
  background: var(--color-warning-soft);
}

.status-badge--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.current-tag {
  color: var(--color-accent);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.backend-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 9px;
}

.backend-option {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 10px 12px;
  text-align: left;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    border-color var(--transition-fast),
    background-color var(--transition-fast);
}

.backend-option:hover:not(:disabled) {
  border-color: var(--color-accent-border);
}

.backend-option.is-selected {
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.backend-option.is-disabled,
.backend-option:disabled {
  cursor: not-allowed;
  color: var(--color-text-muted);
  opacity: 0.7;
}

.backend-option__head {
  display: flex;
  gap: 7px;
  align-items: center;
  justify-content: space-between;
}

.backend-option__head strong {
  font-size: 12.5px;
  font-weight: 600;
}

.backend-option__badge {
  padding: 1px 6px;
  color: var(--color-text-muted);
  font-size: 10px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.backend-option.is-selected .backend-option__badge {
  color: var(--color-accent);
  border-color: var(--color-accent-border);
}

.backend-option small {
  color: inherit;
  font-size: 11px;
  line-height: 1.55;
}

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

.profile-delete {
  margin-left: auto;
  color: var(--color-danger);
}

.profile-delete:hover:not(:disabled) {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger-soft);
}

.summary-card {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.summary-card__head {
  display: flex;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  font-weight: 600;
}

.summary-card__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 4px 10px;
  align-items: baseline;
  color: var(--color-text-secondary);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.summary-card__meta span {
  color: var(--color-text-muted);
  font-size: 11.5px;
}

.summary-card__note {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.cloud-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.cloud-card__head {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  align-items: flex-start;
  justify-content: space-between;
}

.cloud-card__head h4 {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--color-text-secondary);
}

.cloud-card__head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.5;
}

.cloud-card .profile-item__title strong {
  font-size: 13.5px;
}

.cloud-auto-note {
  padding: 7px 9px;
  color: var(--color-accent);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-accent-soft);
  border-radius: var(--radius-sm);
}

.cloud-empty {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 11px;
  background: var(--color-surface);
  border: 1px dashed var(--color-border-strong);
  border-radius: var(--radius-sm);
}

.cloud-empty strong {
  font-size: 12.5px;
  font-weight: 600;
}

.cloud-empty p {
  color: var(--color-text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

.cloud-config-section .subsection-head h4 {
  font-size: 12px;
}

.cloud-actions .primary-button {
  height: 29px;
  padding: 0 11px;
  font-size: 11.5px;
}

.cloud-gate {
  margin-top: 2px;
}

.routing-section,
.privacy-section,
.provider-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 12px;
  border-top: 1px solid var(--color-border);
}

.routing-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
  gap: 9px;
}

.routing-option {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 10px 11px;
  text-align: left;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    border-color var(--transition-fast),
    background-color var(--transition-fast);
}

.routing-option:hover:not(:disabled) {
  border-color: var(--color-accent-border);
}

.routing-option.is-selected {
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
}

.routing-option.is-disabled,
.routing-option:disabled {
  cursor: not-allowed;
  opacity: 0.65;
}

.routing-option__title {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
  justify-content: space-between;
}

.routing-option__title strong {
  font-size: 12.5px;
  font-weight: 600;
}

.routing-code {
  padding: 1px 6px;
  color: var(--color-text-muted);
  font-family: var(--font-mono);
  font-size: 10px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.routing-option small {
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.routing-disabled {
  color: var(--color-warning) !important;
}

.auth-card {
  display: flex;
  flex-direction: column;
  gap: 11px;
}

.auth-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 9px;
}

.auth-fact {
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding: 9px 10px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.auth-fact__label {
  color: var(--color-text-muted);
  font-size: 10.5px;
}

.auth-fact strong {
  font-size: 12.5px;
  font-weight: 600;
}

.auth-fact small {
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.text-success {
  color: var(--color-success);
}

.text-muted {
  color: var(--color-text-muted);
}

.switch-line {
  display: flex;
  gap: 7px;
  align-items: center;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  cursor: pointer;
}

.switch-line.is-disabled {
  cursor: not-allowed;
  opacity: 0.65;
}

.switch-line input {
  width: 15px;
  height: 15px;
}

.auth-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.auth-actions .primary-button,
.auth-actions .ghost-button {
  height: 30px;
  padding: 0 11px;
  font-size: 12px;
}

.auth-enabled-note {
  color: var(--color-success);
  font-size: 12px;
  font-weight: 600;
}

.local-only-card {
  display: flex;
  flex-direction: column;
  gap: 9px;
}

.local-only-summary {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 14px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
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

.provider-section .profile-item {
  gap: 7px;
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

@media (max-width: 640px) {
  .local-only-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}

@media (max-width: 600px) {
  .index-settings__head {
    padding: 16px 16px 0;
  }

  .index-body {
    padding: 14px 16px 18px;
  }

  .profile-delete {
    margin-left: 0;
  }

  .current-empty {
    align-items: stretch;
  }

  .current-empty .primary-button {
    width: 100%;
  }

  .backend-grid,
  .routing-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .cloud-card__head,
  .subsection-head {
    align-items: stretch;
  }
}
</style>
