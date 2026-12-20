<script setup lang="ts">
import { computed, nextTick, reactive, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import {
  cloudBackupApi,
  parseCloudBackupError,
  pickCloudBackupFolder,
  type CloudBackupErrorInfo,
} from '@/services/cloudBackup'
import type {
  CloudBackupConfigView,
  CloudBackupConnectionTestResult,
  CloudBackupCredentialState,
} from '@/types/cloudBackup'
import {
  INCLUDE_RAG_INDEX_CONFIRM_TITLE,
  INCLUDE_RAG_INDEX_WARNING,
  INSECURE_HTTP_CONFIRM_LABEL,
  INSECURE_HTTP_WARNING,
  INTERVAL_MAX,
  INTERVAL_MIN,
  PASSPHRASE_MIN_LENGTH,
  RETENTION_COUNT_MAX,
  RETENTION_COUNT_MIN,
  RETENTION_DAYS_MAX,
  RETENTION_DAYS_MIN,
  SET_PASSPHRASE_CONFIRM_MESSAGE,
  TIMEOUT_MAX,
  TIMEOUT_MIN,
  buildCloudBackupSaveInput,
  createCloudBackupFormValues,
  formatCloudBackupCredentialState,
  getCloudBackupErrorGuide,
  getEnableBackupConfirmMessage,
  hasCloudBackupFormErrors,
  isInsecureHttpEndpoint,
  resolveCloudBackupCredentialPlan,
  sanitizeCloudBackupText,
  validateCloudBackupForm,
  type CloudBackupFormErrors,
  type CloudBackupFormField,
  type CloudBackupFormValues,
} from '@/utils/cloudBackup'

const props = withDefaults(
  defineProps<{
    open: boolean
    config?: CloudBackupConfigView | null
    credentialState?: CloudBackupCredentialState | string | null
  }>(),
  {
    config: null,
    credentialState: null,
  },
)

const emit = defineEmits<{
  close: []
  saved: [config: CloudBackupConfigView]
  refresh: []
}>()

const form = reactive<CloudBackupFormValues>(createCloudBackupFormValues(null))
const errors = ref<CloudBackupFormErrors>({})
const submitError = ref<CloudBackupErrorInfo | null>(null)
const testResult = ref<CloudBackupConnectionTestResult | null>(null)
const busyAction = ref<'test' | 'save' | null>(null)
const folderPicking = ref(false)
const editingPassword = ref(false)
const showAdvanced = ref(false)
const confirmState = ref<'enable' | 'includeRag' | null>(null)
const persistedId = ref<string | null>(null)

const formRef = ref<HTMLFormElement | null>(null)
const labelInput = ref<HTMLInputElement | null>(null)
const passwordInput = ref<HTMLInputElement | null>(null)
const passphraseInput = ref<HTMLInputElement | null>(null)

const busy = computed(() => busyAction.value !== null || folderPicking.value)
const isEditing = computed(() => props.config !== null)
const title = computed(() => (isEditing.value ? '编辑云端备份配置' : '配置云端备份'))
const providerIsWebdav = computed(() => form.provider === 'webdav')
const insecureEndpoint = computed(
  () => form.provider === 'webdav' && isInsecureHttpEndpoint(form.endpoint),
)
const showPassphraseInputs = computed(() => form.rememberPassphrase && !form.clearPassphrase)
const hasRememberedPassphrase = computed(
  () =>
    Boolean(props.config?.has_passphrase) &&
    form.rememberPassphrase &&
    !form.clearPassphrase,
)
const willForgetPassphrase = computed(
  () =>
    Boolean(props.config?.has_passphrase) &&
    !form.rememberPassphrase &&
    !form.clearPassphrase,
)
const credentialHint = computed(() => {
  if (!props.config || !props.credentialState || props.credentialState === 'ok') return ''
  return formatCloudBackupCredentialState(props.credentialState)
})
const testResultMessage = computed(() =>
  testResult.value ? sanitizeCloudBackupText(testResult.value.message, 300) : '',
)
const submitErrorGuide = computed(() =>
  submitError.value ? getCloudBackupErrorGuide(submitError.value.code) : null,
)
const confirmOpen = computed(() => confirmState.value !== null)
const confirmTitle = computed(() =>
  confirmState.value === 'enable' ? '启用自动备份' : INCLUDE_RAG_INDEX_CONFIRM_TITLE,
)
const confirmMessage = computed(() =>
  confirmState.value === 'enable'
    ? getEnableBackupConfirmMessage(form.provider)
    : INCLUDE_RAG_INDEX_WARNING,
)
const confirmText = computed(() =>
  confirmState.value === 'enable' ? '启用并保存' : '包含检索索引',
)
const confirmTone = computed<'primary' | 'danger'>(() =>
  confirmState.value === 'enable' ? 'primary' : 'danger',
)
const confirmBusy = computed(() => confirmState.value === 'enable' && busyAction.value === 'save')

watch(
  () => props.open,
  (open) => {
    if (!open) {
      clearSensitive()
      errors.value = {}
      submitError.value = null
      testResult.value = null
      confirmState.value = null
      busyAction.value = null
      folderPicking.value = false
      return
    }
    Object.assign(form, createCloudBackupFormValues(props.config))
    errors.value = {}
    submitError.value = null
    testResult.value = null
    confirmState.value = null
    busyAction.value = null
    folderPicking.value = false
    persistedId.value = null
    showAdvanced.value = Boolean(props.config?.include_rag_index)
    editingPassword.value =
      props.config?.provider !== 'webdav' || !props.config?.has_password
    void nextTick(() => labelInput.value?.focus())
  },
  { immediate: true },
)

watch(
  () => form.provider,
  (provider) => {
    clearFieldError('endpoint')
    clearFieldError('password')
    clearFieldError('allowInsecureHttp')
    if (provider === 'webdav') {
      editingPassword.value = !props.config?.has_password || form.clearPassword
    } else {
      editingPassword.value = false
      form.allowInsecureHttp = false
    }
  },
)

function clearSensitive(): void {
  form.newPassword = ''
  form.newPassphrase = ''
  form.confirmPassphrase = ''
}

function clearFieldError(field: CloudBackupFormField): void {
  if (!errors.value[field]) return
  const next = { ...errors.value }
  delete next[field]
  errors.value = next
}

function setProvider(provider: CloudBackupFormValues['provider']): void {
  if (busy.value || form.provider === provider) return
  form.provider = provider
  clearFieldError('provider')
}

function close(): void {
  if (busy.value) return
  confirmState.value = null
  clearSensitive()
  errors.value = {}
  submitError.value = null
  testResult.value = null
  emit('close')
}

async function chooseFolder(): Promise<void> {
  if (busy.value) return
  folderPicking.value = true
  submitError.value = null
  try {
    const selected = await pickCloudBackupFolder()
    if (selected) {
      form.endpoint = selected
      clearFieldError('endpoint')
    }
  } catch (error) {
    submitError.value = parseCloudBackupError(error)
  } finally {
    folderPicking.value = false
  }
}

function beginChangePassword(): void {
  form.clearPassword = false
  editingPassword.value = true
  clearFieldError('password')
  void nextTick(() => passwordInput.value?.focus())
}

function cancelChangePassword(): void {
  form.newPassword = ''
  editingPassword.value = false
  clearFieldError('password')
}

function markClearPassword(): void {
  editingPassword.value = false
  form.clearPassword = true
  form.newPassword = ''
  clearFieldError('password')
}

function undoClearPassword(): void {
  form.clearPassword = false
  editingPassword.value = true
  clearFieldError('password')
  void nextTick(() => passwordInput.value?.focus())
}

function handleRememberToggle(): void {
  clearFieldError('rememberPassphrase')
  clearFieldError('passphrase')
  clearFieldError('confirmPassphrase')
  if (form.rememberPassphrase) {
    form.clearPassphrase = false
    void nextTick(() => passphraseInput.value?.focus())
  } else {
    form.newPassphrase = ''
    form.confirmPassphrase = ''
  }
}

function clearRememberedPassphrase(): void {
  form.clearPassphrase = true
  form.rememberPassphrase = false
  form.newPassphrase = ''
  form.confirmPassphrase = ''
  clearFieldError('rememberPassphrase')
  clearFieldError('passphrase')
  clearFieldError('confirmPassphrase')
}

function undoClearPassphrase(): void {
  form.clearPassphrase = false
  form.rememberPassphrase = true
  clearFieldError('rememberPassphrase')
  void nextTick(() => passphraseInput.value?.focus())
}

function handleIncludeRagChange(event: Event): void {
  const checked = (event.target as HTMLInputElement).checked
  form.includeRagIndex = checked
  if (checked && !confirmOpen.value) {
    confirmState.value = 'includeRag'
  }
}

function cancelConfirm(): void {
  if (confirmBusy.value) return
  if (confirmState.value === 'includeRag') {
    form.includeRagIndex = false
  }
  confirmState.value = null
}

function acceptConfirm(): void {
  if (confirmBusy.value) return
  if (confirmState.value === 'enable') {
    confirmState.value = null
    void executeSave()
    return
  }
  confirmState.value = null
}

function focusFirstError(nextErrors: CloudBackupFormErrors): void {
  const order: CloudBackupFormField[] = [
    'provider',
    'label',
    'endpoint',
    'allowInsecureHttp',
    'remotePath',
    'username',
    'password',
    'rememberPassphrase',
    'passphrase',
    'confirmPassphrase',
    'intervalMinutes',
    'retentionCount',
    'retentionDays',
    'timeoutMs',
  ]
  const field = order.find((item) => Boolean(nextErrors[item]))
  if (!field) return

  void nextTick(() => {
    if (field === 'passphrase') {
      passphraseInput.value?.focus()
      return
    }
    const wrapper = formRef.value?.querySelector<HTMLElement>(`[data-field="${field}"]`)
    const target = wrapper?.querySelector<HTMLElement>(
      'input:not([disabled]), select:not([disabled]), textarea:not([disabled])',
    )
    target?.focus()
  })
}

async function handleTestConnection(): Promise<void> {
  if (busy.value) return
  const nextErrors = validateCloudBackupForm(form, { mode: 'testConnection' })
  errors.value = nextErrors
  submitError.value = null
  testResult.value = null
  if (hasCloudBackupFormErrors(nextErrors)) {
    focusFirstError(nextErrors)
    return
  }

  busyAction.value = 'test'
  try {
    const draft = buildCloudBackupSaveInput(
      form,
      persistedId.value ?? props.config?.id ?? null,
      false,
    )
    const tempPassword =
      form.provider === 'webdav' && !form.clearPassword && form.newPassword.trim().length > 0
        ? form.newPassword
        : null
    testResult.value = await cloudBackupApi.testConnection(draft, tempPassword)
  } catch (error) {
    submitError.value = parseCloudBackupError(error)
  } finally {
    clearSensitive()
    busyAction.value = null
  }
}

async function executeSave(): Promise<void> {
  if (busy.value) return
  busyAction.value = 'save'
  submitError.value = null
  let savedView: CloudBackupConfigView | null = null

  try {
    const configId = persistedId.value ?? props.config?.id ?? null
    const saveInput = (id: string | null, enabled: boolean) =>
      buildCloudBackupSaveInput(form, id, enabled)

    savedView = await cloudBackupApi.saveConfig(saveInput(configId, false))
    persistedId.value = savedView.id

    const plan = resolveCloudBackupCredentialPlan(form, props.config)
    if (plan.clearPassword) {
      await cloudBackupApi.clearSecret(savedView.id, 'password')
    }
    if (plan.setPassword) {
      await cloudBackupApi.setSecret(savedView.id, 'password', plan.setPassword)
    }
    if (plan.clearPassphrase) {
      await cloudBackupApi.clearSecret(savedView.id, 'passphrase')
    }
    if (plan.setPassphrase) {
      await cloudBackupApi.setSecret(savedView.id, 'passphrase', plan.setPassphrase)
    }

    if (form.enable) {
      savedView = await cloudBackupApi.saveConfig(saveInput(savedView.id, true))
    }
  } catch (error) {
    submitError.value = parseCloudBackupError(error)
    if (persistedId.value) emit('refresh')
    clearSensitive()
    busyAction.value = null
    return
  }

  clearSensitive()
  errors.value = {}
  busyAction.value = null
  emit('saved', savedView)
}

function handleSubmit(): void {
  if (busy.value) return
  const nextErrors = validateCloudBackupForm(form, { mode: 'save' })
  errors.value = nextErrors
  submitError.value = null
  testResult.value = null
  if (hasCloudBackupFormErrors(nextErrors)) {
    focusFirstError(nextErrors)
    return
  }
  if (form.enable && !props.config?.enabled) {
    confirmState.value = 'enable'
    return
  }
  void executeSave()
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="620" @close="close">
    <form
      id="cloud-backup-config-form"
      ref="formRef"
      class="form-stack config-form"
      novalidate
      @submit.prevent="handleSubmit"
    >
      <p v-if="credentialHint" class="inline-notice inline-notice--warning" role="status">
        <AppIcon name="alert" :size="15" />
        <span>当前凭据状态：{{ credentialHint }}。请重新填写对应凭据后再保存或启用。</span>
      </p>

      <div class="field" data-field="provider">
        <span class="field__label">云端服务类型</span>
        <div class="provider-switch" role="group" aria-label="云端服务类型">
          <button
            type="button"
            class="provider-option"
            :class="{ 'is-active': form.provider === 'webdav' }"
            :aria-pressed="form.provider === 'webdav'"
            :disabled="busy"
            @click="setProvider('webdav')"
          >
            WebDAV
          </button>
          <button
            type="button"
            class="provider-option"
            :class="{ 'is-active': form.provider === 'folder' }"
            :aria-pressed="form.provider === 'folder'"
            :disabled="busy"
            @click="setProvider('folder')"
          >
            本地同步文件夹
          </button>
        </div>
        <span class="field__hint">
          所有远端请求由本机 Rust 端发出；S3 兼容对象存储将在后续版本开放。
        </span>
        <p v-if="errors.provider" class="form-error" role="alert">{{ errors.provider }}</p>
      </div>

      <label class="field" data-field="label">
        <span class="field__label">配置名称</span>
        <input
          ref="labelInput"
          v-model="form.label"
          class="input"
          type="text"
          maxlength="60"
          placeholder="例如：我的云端备份"
          autocomplete="off"
          :disabled="busy"
          @input="clearFieldError('label')"
        />
        <p v-if="errors.label" class="form-error" role="alert">{{ errors.label }}</p>
      </label>

      <div class="field" data-field="endpoint">
        <span class="field__label">
          {{ providerIsWebdav ? 'WebDAV 地址' : '同步文件夹' }}
        </span>
        <div v-if="providerIsWebdav" class="input-row">
          <input
            v-model="form.endpoint"
            class="input"
            type="text"
            inputmode="url"
            placeholder="例如：https://dav.example.com/dav"
            autocomplete="off"
            :disabled="busy"
            @input="
              clearFieldError('endpoint');
              clearFieldError('allowInsecureHttp')
            "
          />
        </div>
        <div v-else class="input-row input-row--picker">
          <input
            v-model="form.endpoint"
            class="input"
            type="text"
            placeholder="例如：D:\同步文件夹"
            autocomplete="off"
            :disabled="busy"
            @input="clearFieldError('endpoint')"
          />
          <button
            type="button"
            class="ghost-button"
            :disabled="busy"
            @click="chooseFolder"
          >
            <AppIcon name="folder" :size="15" />
            {{ folderPicking ? '选择中…' : '选择文件夹…' }}
          </button>
        </div>
        <span class="field__hint">
          {{
            providerIsWebdav
              ? '必须为 http(s) 绝对地址；地址内不能内嵌用户名、密码或敏感查询参数。'
              : '需为绝对路径；目录不存在时会尝试创建。'
          }}
        </span>
        <p v-if="errors.endpoint" class="form-error" role="alert">{{ errors.endpoint }}</p>

        <div v-if="insecureEndpoint" class="risk-box" data-field="allowInsecureHttp">
          <div class="risk-box__head">
            <AppIcon name="alert" :size="15" />
            <strong>局域网 HTTP 风险</strong>
          </div>
          <p>{{ INSECURE_HTTP_WARNING }}</p>
          <label class="checkbox-row">
            <input
              v-model="form.allowInsecureHttp"
              type="checkbox"
              :disabled="busy"
              @change="clearFieldError('allowInsecureHttp')"
            />
            <span>{{ INSECURE_HTTP_CONFIRM_LABEL }}</span>
          </label>
          <p v-if="errors.allowInsecureHttp" class="form-error" role="alert">
            {{ errors.allowInsecureHttp }}
          </p>
        </div>
      </div>

      <label class="field" data-field="remotePath">
        <span class="field__label">远端路径</span>
        <input
          v-model="form.remotePath"
          class="input"
          type="text"
          placeholder="knowledge-graph-notes"
          autocomplete="off"
          :disabled="busy"
          @input="clearFieldError('remotePath')"
        />
        <span class="field__hint">相对远端服务或同步文件夹的子目录，不能以 / 开头或包含 ..。</span>
        <p v-if="errors.remotePath" class="form-error" role="alert">{{ errors.remotePath }}</p>
      </label>

      <label v-if="providerIsWebdav" class="field" data-field="username">
        <span class="field__label">
          用户名
          <span class="field__hint">可选</span>
        </span>
        <input
          v-model="form.username"
          class="input"
          type="text"
          placeholder="WebDAV 账号或应用专用账号"
          autocomplete="off"
          :disabled="busy"
          @input="clearFieldError('username')"
        />
        <p v-if="errors.username" class="form-error" role="alert">{{ errors.username }}</p>
      </label>

      <div v-if="providerIsWebdav" class="field" data-field="password">
        <span class="field__label">WebDAV 密码</span>
        <div
          v-if="config?.has_password && !form.clearPassword && !editingPassword"
          class="secret-row"
        >
          <span class="secret-status">
            <AppIcon name="check" :size="14" />
            已设置
          </span>
          <button type="button" class="link-button" :disabled="busy" @click="beginChangePassword">
            更换
          </button>
          <button type="button" class="link-button" :disabled="busy" @click="markClearPassword">
            清除
          </button>
        </div>
        <div
          v-else-if="config?.has_password && form.clearPassword"
          class="secret-row secret-row--warning"
        >
          <span class="secret-status secret-status--warning">
            <AppIcon name="alert" :size="14" />
            保存后将清除已保存密码
          </span>
          <button type="button" class="link-button" :disabled="busy" @click="undoClearPassword">
            撤销
          </button>
        </div>
        <template v-else>
          <input
            ref="passwordInput"
            v-model="form.newPassword"
            class="input"
            type="password"
            autocomplete="new-password"
            :placeholder="
              config?.has_password
                ? '输入新密码；留空保持原密码不变'
                : '输入 WebDAV 密码或应用专用密码'
            "
            :disabled="busy"
            @input="clearFieldError('password')"
          />
          <span class="field__hint">
            密码只写入系统凭据库，不会回显、不会写入数据库或日志。
          </span>
          <button
            v-if="config?.has_password && editingPassword"
            type="button"
            class="link-button link-button--inline"
            :disabled="busy"
            @click="cancelChangePassword"
          >
            取消更换
          </button>
        </template>
        <p v-if="errors.password" class="form-error" role="alert">{{ errors.password }}</p>
      </div>

      <p v-else-if="config?.has_password" class="inline-notice">
        <AppIcon name="alert" :size="15" />
        <span>切换为本地同步文件夹并保存后，会清除已保存的 WebDAV 密码。</span>
      </p>

      <div class="field" data-field="rememberPassphrase">
        <span class="field__label">加密口令</span>
        <label class="checkbox-row">
          <input
            v-model="form.rememberPassphrase"
            type="checkbox"
            :disabled="busy"
            @change="handleRememberToggle"
          />
          <span>记住加密口令（用于自动备份；保存在本机系统凭据库）</span>
        </label>
        <span class="field__hint">
          默认不记住口令；未记住时可在立即备份或恢复时临时输入，口令只用于本次请求。
        </span>

        <div v-if="hasRememberedPassphrase" class="secret-row">
          <span class="secret-status">
            <AppIcon name="check" :size="14" />
            已记住口令
          </span>
          <button
            type="button"
            class="link-button"
            :disabled="busy"
            @click="clearRememberedPassphrase"
          >
            清除
          </button>
        </div>
        <div v-if="willForgetPassphrase" class="secret-row secret-row--warning">
          <span class="secret-status secret-status--warning">
            <AppIcon name="alert" :size="14" />
            保存后将清除已记住的口令，自动备份会暂停
          </span>
        </div>
        <div v-if="form.clearPassphrase" class="secret-row secret-row--warning">
          <span class="secret-status secret-status--warning">
            <AppIcon name="alert" :size="14" />
            保存后将清除已记住的口令
          </span>
          <button type="button" class="link-button" :disabled="busy" @click="undoClearPassphrase">
            撤销
          </button>
        </div>

        <p v-if="showPassphraseInputs" class="warning-note">
          <AppIcon name="alert" :size="14" />
          <span>{{ SET_PASSPHRASE_CONFIRM_MESSAGE }}</span>
        </p>

        <template v-if="showPassphraseInputs">
          <input
            ref="passphraseInput"
            v-model="form.newPassphrase"
            class="input"
            type="password"
            autocomplete="new-password"
            :placeholder="
              config?.has_passphrase
                ? '输入新口令（至少 12 位）；留空保持原口令'
                : '设置至少 12 位的加密口令'
            "
            :disabled="busy"
            @input="
              clearFieldError('passphrase');
              clearFieldError('confirmPassphrase')
            "
          />
          <input
            v-model="form.confirmPassphrase"
            class="input"
            type="password"
            autocomplete="new-password"
            placeholder="再次输入口令确认"
            :disabled="busy"
            @input="clearFieldError('confirmPassphrase')"
          />
          <span class="field__hint">
            口令至少 {{ PASSPHRASE_MIN_LENGTH }} 位，需二次确认；口令不会上传到云端，也不会写入数据库。
          </span>
        </template>
        <p v-if="errors.passphrase" class="form-error" role="alert">{{ errors.passphrase }}</p>
        <p v-if="errors.confirmPassphrase" class="form-error" role="alert">
          {{ errors.confirmPassphrase }}
        </p>
        <p v-if="errors.rememberPassphrase" class="form-error" role="alert">
          {{ errors.rememberPassphrase }}
        </p>
      </div>

      <div class="two-column">
        <label class="field" data-field="intervalMinutes">
          <span class="field__label">自动备份间隔（分钟）</span>
          <input
            v-model.number="form.intervalMinutes"
            class="input"
            type="number"
            :min="INTERVAL_MIN"
            :max="INTERVAL_MAX"
            step="1"
            :disabled="busy"
            @input="clearFieldError('intervalMinutes')"
          />
          <span class="field__hint">范围 {{ INTERVAL_MIN }}–{{ INTERVAL_MAX }}，默认 60。</span>
          <p v-if="errors.intervalMinutes" class="form-error" role="alert">
            {{ errors.intervalMinutes }}
          </p>
        </label>
        <label class="field" data-field="timeoutMs">
          <span class="field__label">请求超时（毫秒）</span>
          <input
            v-model.number="form.timeoutMs"
            class="input"
            type="number"
            :min="TIMEOUT_MIN"
            :max="TIMEOUT_MAX"
            step="1"
            :disabled="busy"
            @input="clearFieldError('timeoutMs')"
          />
          <span class="field__hint">范围 {{ TIMEOUT_MIN }}–{{ TIMEOUT_MAX }}，默认 60000。</span>
          <p v-if="errors.timeoutMs" class="form-error" role="alert">{{ errors.timeoutMs }}</p>
        </label>
      </div>

      <div class="two-column">
        <label class="field" data-field="retentionCount">
          <span class="field__label">保留份数</span>
          <input
            v-model.number="form.retentionCount"
            class="input"
            type="number"
            :min="RETENTION_COUNT_MIN"
            :max="RETENTION_COUNT_MAX"
            step="1"
            :disabled="busy"
            @input="clearFieldError('retentionCount')"
          />
          <span class="field__hint">
            范围 {{ RETENTION_COUNT_MIN }}–{{ RETENTION_COUNT_MAX }}，最新一份永不删除。
          </span>
          <p v-if="errors.retentionCount" class="form-error" role="alert">
            {{ errors.retentionCount }}
          </p>
        </label>
        <label class="field" data-field="retentionDays">
          <span class="field__label">保护天数</span>
          <input
            v-model.number="form.retentionDays"
            class="input"
            type="number"
            :min="RETENTION_DAYS_MIN"
            :max="RETENTION_DAYS_MAX"
            step="1"
            :disabled="busy"
            @input="clearFieldError('retentionDays')"
          />
          <span class="field__hint">
            范围 {{ RETENTION_DAYS_MIN }}–{{ RETENTION_DAYS_MAX }}，0 表示不设保护天数。
          </span>
          <p v-if="errors.retentionDays" class="form-error" role="alert">
            {{ errors.retentionDays }}
          </p>
        </label>
      </div>

      <div class="advanced-section">
        <button
          type="button"
          class="advanced-toggle"
          :aria-expanded="showAdvanced"
          @click="showAdvanced = !showAdvanced"
        >
          <AppIcon name="chevron-right" :size="14" :class="{ 'is-open': showAdvanced }" />
          高级选项
        </button>
        <div v-if="showAdvanced" class="advanced-body">
          <label class="checkbox-row">
            <input
              type="checkbox"
              :checked="form.includeRagIndex"
              :disabled="busy"
              @change="handleIncludeRagChange"
            />
            <span>快照包含检索索引（include_rag_index）</span>
          </label>
          <p class="warning-note">
            <AppIcon name="alert" :size="14" />
            <span>{{ INCLUDE_RAG_INDEX_WARNING }}</span>
          </p>
          <span class="field__hint">
            默认关闭，仅备份业务数据库；开启后会包含 RAG 索引表，恢复后仍会重建索引。
          </span>
        </div>
      </div>

      <label class="checkbox-row checkbox-row--enable">
        <input v-model="form.enable" type="checkbox" :disabled="busy" />
        <span>保存后启用自动备份</span>
      </label>
      <span class="field__hint field__hint--indented">
        {{
          providerIsWebdav
            ? '启用前需已设置 WebDAV 密码并勾选「记住加密口令」'
            : '启用前需勾选「记住加密口令」'
        }}；保存顺序为：保存配置 → 写入凭据 → 启用自动备份。
      </span>

      <div v-if="testResult" class="inline-notice" :class="testResult.ok ? 'inline-notice--success' : 'inline-notice--danger'" role="status">
        <AppIcon :name="testResult.ok ? 'check' : 'alert'" :size="15" />
        <span>
          {{ testResult.ok ? '连接测试成功' : '连接测试未通过' }}（{{ testResult.latencyMs }} ms）：
          {{ testResultMessage || '无附加信息' }}
        </span>
      </div>

      <div v-if="submitError && submitErrorGuide" class="inline-notice inline-notice--danger" role="alert">
        <AppIcon name="alert" :size="15" />
        <div class="inline-notice__content">
          <strong>{{ submitErrorGuide.title }}</strong>
          <span>{{ submitError.message }}</span>
          <small>{{ submitErrorGuide.guidance }}</small>
        </div>
      </div>
    </form>

    <template #footer>
      <button
        type="button"
        class="ghost-button footer-test"
        :disabled="busy"
        @click="handleTestConnection"
      >
        {{ busyAction === 'test' ? '测试中…' : '测试连接' }}
      </button>
      <button type="button" class="ghost-button" :disabled="busy" @click="close">取消</button>
      <button
        type="submit"
        form="cloud-backup-config-form"
        class="primary-button"
        :disabled="busy"
      >
        {{ busyAction === 'save' ? '保存中…' : '保存配置' }}
      </button>
    </template>
  </BaseModal>

  <ConfirmDialog
    :open="confirmOpen"
    :title="confirmTitle"
    :message="confirmMessage"
    :confirm-text="confirmText"
    :confirm-tone="confirmTone"
    :busy="confirmBusy"
    @cancel="cancelConfirm"
    @confirm="acceptConfirm"
  />
</template>

<style scoped>
.config-form {
  gap: 14px;
}

.two-column {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 12px;
}

.input-row {
  display: flex;
  gap: 8px;
  align-items: stretch;
}

.input-row .input {
  flex: 1;
  min-width: 0;
}

.input-row--picker .ghost-button {
  flex: 0 0 auto;
  height: auto;
  min-height: 36px;
}

.provider-switch {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 4px;
  padding: 3px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.provider-option {
  padding: 7px 10px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-sm);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.provider-option:hover:not(:disabled) {
  color: var(--color-text);
}

.provider-option.is-active {
  color: var(--color-text);
  background: var(--color-surface-raised);
  border-color: var(--color-border-strong);
  box-shadow: var(--shadow-sm);
}

.provider-option:disabled {
  cursor: not-allowed;
  opacity: 0.6;
}

.checkbox-row {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  line-height: 1.55;
  cursor: pointer;
}

.checkbox-row input {
  flex: 0 0 auto;
  margin-top: 2px;
}

.checkbox-row--enable {
  padding-top: 2px;
  color: var(--color-text);
  font-weight: 500;
}

.field__hint--indented {
  margin-top: -8px;
  padding-left: 22px;
}

.risk-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.6;
  background: var(--color-warning-soft);
  border: 1px solid var(--color-warning);
  border-radius: var(--radius-md);
}

.risk-box__head {
  display: flex;
  gap: 6px;
  align-items: center;
  color: var(--color-warning);
}

.risk-box p {
  overflow-wrap: anywhere;
}

.secret-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  min-height: 36px;
  padding: 7px 10px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.secret-row--warning {
  background: var(--color-warning-soft);
  border-color: var(--color-warning);
}

.secret-status {
  display: inline-flex;
  gap: 5px;
  align-items: center;
  margin-right: auto;
  color: var(--color-success);
  font-size: 12.5px;
  font-weight: 500;
}

.secret-status--warning {
  color: var(--color-warning);
}

.link-button {
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 12px;
  background: transparent;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.link-button:hover:not(:disabled) {
  color: var(--color-accent);
}

.link-button:disabled {
  cursor: not-allowed;
  opacity: 0.5;
}

.link-button--inline {
  align-self: flex-start;
}

.warning-note {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  padding: 8px 10px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.55;
  background: var(--color-warning-soft);
  border: 1px solid var(--color-warning);
  border-radius: var(--radius-sm);
}

.warning-note svg {
  flex: 0 0 auto;
  margin-top: 1px;
  color: var(--color-warning);
}

.advanced-section {
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.advanced-toggle {
  display: flex;
  gap: 5px;
  align-items: center;
  width: 100%;
  padding: 9px 11px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  background: transparent;
  border: 0;
  text-align: left;
}

.advanced-toggle:hover {
  color: var(--color-text);
}

.advanced-toggle svg {
  transition: transform var(--transition-fast);
}

.advanced-toggle svg.is-open {
  transform: rotate(90deg);
}

.advanced-body {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 11px 11px;
  border-top: 1px solid var(--color-border);
  padding-top: 10px;
}

.inline-notice {
  display: flex;
  gap: 8px;
  align-items: flex-start;
  padding: 9px 11px;
  color: var(--color-text-secondary);
  font-size: 12px;
  line-height: 1.6;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
}

.inline-notice svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.inline-notice span {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.inline-notice--warning {
  background: var(--color-warning-soft);
  border-color: var(--color-warning);
}

.inline-notice--warning svg {
  color: var(--color-warning);
}

.inline-notice--success {
  color: var(--color-success);
  background: var(--color-success-soft);
  border-color: var(--color-success);
}

.inline-notice--danger {
  color: var(--color-danger);
  background: var(--color-danger-soft);
  border-color: var(--color-danger);
}

.inline-notice__content {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.inline-notice__content strong {
  font-size: 12.5px;
}

.inline-notice__content small {
  font-size: 11.5px;
  line-height: 1.55;
}

.form-error {
  color: var(--color-danger);
  font-size: 12px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.footer-test {
  margin-right: auto;
}

@media (max-width: 520px) {
  .two-column,
  .provider-switch {
    grid-template-columns: minmax(0, 1fr);
  }

  .input-row {
    flex-wrap: wrap;
  }

  .input-row--picker .ghost-button {
    width: 100%;
  }

  .footer-test {
    margin-right: 0;
  }
}
</style>
