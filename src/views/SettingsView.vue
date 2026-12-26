<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import ConfirmDialog from '@/components/common/ConfirmDialog.vue'
import PageHeader from '@/components/common/PageHeader.vue'
import ThemeSwitcher from '@/components/common/ThemeSwitcher.vue'
import CloudMaterials from '@/components/materials/CloudMaterials.vue'
import CloudBackupPanel from '@/components/settings/CloudBackupPanel.vue'
import DefaultChatModelPanel from '@/components/settings/DefaultChatModelPanel.vue'
import IndexSettingsPanel from '@/components/settings/IndexSettingsPanel.vue'
import PaletteSwitcher from '@/components/settings/PaletteSwitcher.vue'
import RetentionSettingRow from '@/components/settings/RetentionSettingRow.vue'
import { APP_NAME, APP_VERSION } from '@/config'
import {
  databaseApi,
  pickDatabaseBackupPath,
  pickDatabaseRestoreFile,
  revealDatabaseFile,
} from '@/services/database'
import { reviewApi } from '@/services/review'
import { useThemeStore } from '@/stores/theme'
import { useTrashStore } from '@/stores/trash'
import type { DatabaseInfo } from '@/types'
import { formatDate, formatFileSize, formatNumber } from '@/utils/format'

const themeStore = useThemeStore()
const trash = useTrashStore()

async function loadTrashDays(): Promise<number> {
  await trash.loadSettings()
  if (trash.settingsError) throw new Error(trash.settingsError)
  return trash.settings.retention_days
}

async function saveTrashDays(days: number): Promise<number> {
  if (!await trash.updateRetentionDays(days)) throw new Error(trash.actionError || '保存失败')
  return trash.settings.retention_days
}

type SettingsSection = 'appearance' | 'assistant' | 'intelligence' | 'data' | 'about'
const route = useRoute()
const indexPanel = ref<InstanceType<typeof IndexSettingsPanel> | null>(null)
const activeSection = ref<SettingsSection>(
  route.query.section === 'assistant' || route.query.section === 'intelligence'
    ? route.query.section
    : 'appearance',
)
function manageCloud() {
  activeSection.value = 'intelligence'
  indexPanel.value?.openCloudManager()
}

const sectionItems: Array<{
  value: SettingsSection
  label: string
  description: string
  icon: 'sun' | 'assistant' | 'sparkles' | 'database' | 'graph'
}> = [
  { value: 'appearance', label: '外观', description: '主题与配色', icon: 'sun' },
  { value: 'assistant', label: 'AI 助手', description: '默认对话模型', icon: 'assistant' },
  { value: 'intelligence', label: '智能检索', description: '索引 · 云端 · 隐私', icon: 'sparkles' },
  { value: 'data', label: '数据与备份', description: '保留期限、备份与恢复', icon: 'database' },
  { value: 'about', label: '关于', description: '版本与存储', icon: 'graph' },
]

function onSectionKeydown(event: KeyboardEvent): void {
  const keys = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End']
  if (!keys.includes(event.key)) return
  event.preventDefault()
  const index = sectionItems.findIndex((item) => item.value === activeSection.value)
  let next = index
  if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
    next = (index + sectionItems.length - 1) % sectionItems.length
  }
  if (event.key === 'ArrowDown' || event.key === 'ArrowRight') {
    next = (index + 1) % sectionItems.length
  }
  if (event.key === 'Home') next = 0
  if (event.key === 'End') next = sectionItems.length - 1
  activeSection.value = sectionItems[next].value
  const buttons = (event.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>(
    '[role="tab"]',
  )
  buttons[next]?.focus()
}

const database = ref<DatabaseInfo | null>(null)
const isLoading = ref(true)
const loadError = ref('')
const actionError = ref('')
const notice = ref('')

const backupBusy = ref(false)
const restoreBusy = ref(false)
const restoreCandidate = ref<string | null>(null)

let reloadTimer: number | null = null

const resolvedThemeLabel = computed(() => {
  const label = themeStore.isDark ? '夜间' : '日间'
  return themeStore.mode === 'auto' ? `跟随系统，当前为${label}模式` : `始终使用${label}模式`
})

const showRestoreConfirm = computed(() => restoreCandidate.value !== null)

const restoreMessage = computed(() => {
  const source = restoreCandidate.value
  if (!source) return ''

  return (
    `确定从「${source}」恢复吗？当前数据库会被备份文件覆盖，` +
    '恢复将替换当前资料，旧备份可能不含原件。恢复前会自动保存一份当前数据的安全副本。恢复完成后应用将重新加载。'
  )
})

const dataCounts = computed(() => {
  const info = database.value
  if (!info) return []

  return [
    { label: '课程', value: info.course_count },
    { label: '知识点', value: info.knowledge_point_count },
    { label: '笔记', value: info.note_count },
    { label: '标签', value: info.tag_count },
    { label: '关联', value: info.relation_count },
  ]
})

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

async function loadDatabaseInfo(): Promise<void> {
  isLoading.value = true
  loadError.value = ''

  try {
    database.value = await databaseApi.info()
  } catch (error) {
    loadError.value = errorText(error)
  } finally {
    isLoading.value = false
  }
}

async function backupDatabase(): Promise<void> {
  if (backupBusy.value) return

  actionError.value = ''
  notice.value = ''

  try {
    const destination = await pickDatabaseBackupPath()
    if (!destination) return

    backupBusy.value = true
    const result = await databaseApi.backup(destination)
    notice.value = `已备份到 ${result.path}（${formatFileSize(result.size_bytes)}）`

    await loadDatabaseInfo()
  } catch (error) {
    actionError.value = errorText(error)
  } finally {
    backupBusy.value = false
  }
}

async function chooseRestoreFile(): Promise<void> {
  if (restoreBusy.value) return

  actionError.value = ''
  notice.value = ''

  try {
    const source = await pickDatabaseRestoreFile()
    if (source) restoreCandidate.value = source
  } catch (error) {
    actionError.value = errorText(error)
  }
}

function cancelRestore(): void {
  if (restoreBusy.value) return
  restoreCandidate.value = null
}

async function confirmRestore(): Promise<void> {
  const source = restoreCandidate.value
  if (!source || restoreBusy.value) return

  restoreBusy.value = true
  actionError.value = ''
  notice.value = ''

  try {
    const result = await databaseApi.restore(source)
    restoreCandidate.value = null
    database.value = result.database
    notice.value =
      `已从备份恢复，恢复前的数据保存在 ${result.safety_backup_path}。` +
      '应用即将重新加载以读取最新数据…'

    reloadTimer = window.setTimeout(() => {
      window.location.reload()
    }, 1800)
  } catch (error) {
    actionError.value = errorText(error)
    restoreCandidate.value = null
  } finally {
    restoreBusy.value = false
  }
}

async function openDatabaseDirectory(): Promise<void> {
  if (!database.value) return

  actionError.value = ''

  try {
    await revealDatabaseFile(database.value.path)
  } catch (error) {
    actionError.value = errorText(error)
  }
}

onMounted(() => {
  void loadDatabaseInfo()
})

onBeforeUnmount(() => {
  if (reloadTimer !== null) window.clearTimeout(reloadTimer)
})
</script>

<template>
  <div class="page settings-page">
    <PageHeader title="设置" />

    <div v-if="actionError" class="alert-bar" role="alert">
      <AppIcon name="alert" :size="16" />
      <span>{{ actionError }}</span>
      <button type="button" class="alert-bar__dismiss" @click="actionError = ''">关闭</button>
    </div>

    <div v-if="notice" class="notice-bar" role="status">
      <AppIcon name="check" :size="15" />
      <span>{{ notice }}</span>
      <button type="button" class="alert-bar__dismiss" @click="notice = ''">关闭</button>
    </div>

    <div class="settings-layout">
      <nav
        class="settings-nav"
        role="tablist"
        aria-label="设置分类"
        aria-orientation="vertical"
        @keydown="onSectionKeydown"
      >
        <button
          v-for="item in sectionItems"
          :key="item.value"
          type="button"
          class="settings-nav__item"
          :class="{ 'is-active': activeSection === item.value }"
          role="tab"
          :aria-selected="activeSection === item.value"
          :tabindex="activeSection === item.value ? 0 : -1"
          @click="activeSection = item.value"
        >
          <span class="settings-nav__icon">
            <AppIcon :name="item.icon" :size="16" />
          </span>
          <span class="settings-nav__text">
            <strong>{{ item.label }}</strong>
            <small>{{ item.description }}</small>
          </span>
        </button>
      </nav>

      <div class="settings-content">
        <div
          class="settings-pane"
          :class="{ 'is-hidden': activeSection !== 'appearance' }"
          role="tabpanel"
          aria-label="外观"
        >
          <section class="settings-card">
            <div class="settings-card__head">
              <div class="settings-card__title">
                <div>
                  <h2>外观</h2>
                  <p>更改会立即生效，并保存在本机。</p>
                </div>
              </div>
            </div>

            <div class="settings-row">
              <div class="settings-row__label">
                <span>主题模式</span>
                <small>{{ resolvedThemeLabel }}</small>
              </div>
              <ThemeSwitcher :show-labels="true" />
            </div>

            <div class="settings-row">
              <div class="settings-row__label">
                <span>界面配色</span>
                <small>切换明暗模式时保留所选配色</small>
              </div>
              <PaletteSwitcher />
            </div>
          </section>
        </div>

        <div v-if="activeSection === 'assistant'" class="settings-pane" role="tabpanel" aria-label="AI 助手">
          <DefaultChatModelPanel @manage-cloud="manageCloud" />
        </div>

        <div
          class="settings-pane"
          :class="{ 'is-hidden': activeSection !== 'intelligence' }"
          role="tabpanel"
          aria-label="智能检索"
        >
          <IndexSettingsPanel ref="indexPanel" />
        </div>

        <div
          class="settings-pane"
          :class="{ 'is-hidden': activeSection !== 'data' }"
          role="tabpanel"
          aria-label="数据与备份"
        >
          <section class="settings-card" aria-label="数据保留期限">
            <div class="settings-card__head">
              <h2>数据保留期限</h2>
              <p>可分别设置 1–365 天。保存设置时不会删除数据。</p>
            </div>
            <RetentionSettingRow label="回收站" :load="loadTrashDays" :save="saveTrashDays">
              笔记、知识点和课程到期后会自动彻底删除。新期限仅适用于之后移入回收站的内容。
            </RetentionSettingRow>
            <RetentionSettingRow
              label="孤儿卡片"
              :load="reviewApi.getOrphanRetentionDays"
              :save="reviewApi.updateOrphanRetentionDays"
            >
              从笔记中移除的复习卡片会暂时保留。同步对应笔记或手动清理时，超过新期限的孤儿卡片及其复习记录会被永久删除。
            </RetentionSettingRow>
          </section>

          <section class="settings-card">
            <div class="settings-card__head">
              <div class="settings-card__title">
                <div>
                  <h2>数据与备份</h2>
                  <p>备份包含整个知识库。恢复会覆盖当前数据库。</p>
                </div>
              </div>
            </div>

            <div v-if="isLoading" class="settings-state" role="status">
              <span class="spinner" />
              <span>正在读取数据库信息…</span>
            </div>

            <div v-else-if="loadError" class="settings-state settings-state--error" role="alert">
              <AppIcon name="alert" :size="18" />
              <span>{{ loadError }}</span>
              <button type="button" class="ghost-button" @click="loadDatabaseInfo">重新加载</button>
            </div>

            <template v-else-if="database">
              <dl class="data-grid">
                <div class="data-grid__row data-grid__row--path">
                  <dt>数据库文件</dt>
                  <dd class="data-grid__path">{{ database.path }}</dd>
                </div>
                <div class="data-grid__row">
                  <dt>文件大小</dt>
                  <dd>{{ formatFileSize(database.size_bytes) }}</dd>
                </div>
                <div class="data-grid__row">
                  <dt>最后修改</dt>
                  <dd>{{ database.modified_at ? formatDate(database.modified_at) : '—' }}</dd>
                </div>
                <div class="data-grid__row">
                  <dt>SQLite 版本</dt>
                  <dd>{{ database.sqlite_version }}</dd>
                </div>
              </dl>

              <div class="data-counts" aria-label="数据库记录数">
                <span v-for="item in dataCounts" :key="item.label" class="data-count">
                  <strong>{{ formatNumber(item.value) }}</strong>
                  {{ item.label }}
                </span>
              </div>

              <div class="settings-actions">
                <button
                  type="button"
                  class="primary-button"
                  :disabled="backupBusy"
                  @click="backupDatabase"
                >
                  <AppIcon name="download" :size="15" />
                  {{ backupBusy ? '正在备份…' : '备份数据库' }}
                </button>
                <button
                  type="button"
                  class="ghost-button"
                  :disabled="restoreBusy"
                  @click="chooseRestoreFile"
                >
                  <AppIcon name="upload" :size="15" />
                  恢复数据库
                </button>
                <button type="button" class="ghost-button" @click="openDatabaseDirectory">
                  <AppIcon name="folder" :size="15" />
                  在文件夹中显示
                </button>
              </div>

              <p class="settings-note">
                <AppIcon name="alert" :size="14" />
                恢复前会自动在当前数据库旁保存一份
                <code>knowledge_graph-before-restore-*.db</code> 安全副本，可用于回滚。
              </p>
            </template>
          </section>

          <CloudMaterials />
          <CloudBackupPanel />
        </div>

        <div
          class="settings-pane"
          :class="{ 'is-hidden': activeSection !== 'about' }"
          role="tabpanel"
          aria-label="关于"
        >
          <section class="settings-card">
            <div class="settings-card__head">
              <div class="settings-card__title">
                <div>
                  <h2>关于</h2>
                </div>
              </div>
            </div>

            <dl class="about-list">
              <div class="about-list__row">
                <dt>应用名称</dt>
                <dd>{{ APP_NAME }}</dd>
              </div>
              <div class="about-list__row">
                <dt>版本</dt>
                <dd>v{{ APP_VERSION }}</dd>
              </div>
              <div class="about-list__row">
                <dt>数据存储</dt>
                <dd>笔记以 Markdown 格式保存在本机。</dd>
              </div>
            </dl>
          </section>
        </div>
      </div>
    </div>

    <ConfirmDialog
      :open="showRestoreConfirm"
      title="恢复数据库"
      :message="restoreMessage"
      confirm-text="恢复并覆盖"
      :busy="restoreBusy"
      @cancel="cancelRestore"
      @confirm="confirmRestore"
    />
  </div>
</template>

<style scoped>
.settings-page {
  container: page / inline-size;
  height: 100%;
  padding: 24px var(--space-page) 0;
  gap: 20px;
}

.settings-layout {
  display: grid;
  flex: 1;
  min-height: 0;
  grid-template-rows: minmax(0, 1fr);
  grid-template-columns: clamp(200px, 17%, 300px) minmax(0, 1fr);
  gap: 20px;
}

.settings-nav {
  display: flex;
  overflow-y: auto;
  flex-direction: column;
  gap: 4px;
}

.settings-nav__item {
  display: flex;
  gap: 10px;
  align-items: center;
  padding: 9px 11px;
  text-align: left;
  background: transparent;
  border: 1px solid transparent;
  border-radius: var(--radius-md);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.settings-nav__item:hover {
  background: var(--color-surface-soft);
}

.settings-nav__item.is-active {
  background: var(--color-accent-soft);
  color: var(--color-accent-strong);
}
.settings-nav__icon { display: flex; color: var(--color-text-muted); }
.settings-nav__item.is-active .settings-nav__icon { color: var(--color-accent-strong); }

.settings-nav__text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.settings-nav__text strong {
  color: var(--color-text-secondary);
  font-size: 13px;
  font-weight: 500;
}

.settings-nav__item.is-active .settings-nav__text strong {
  color: var(--color-accent-strong);
}

.settings-nav__text small {
  color: var(--color-text-muted);
  font-size: 11px;
}

.settings-content {
  container: settings / inline-size;
  min-width: 0;
  min-height: 0;
}

.settings-pane {
  display: flex;
  flex-direction: column;
  gap: 20px;
  height: 100%;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 0 8px 40px 0;
}

.settings-pane > * {
  flex-shrink: 0;
}

.settings-pane.is-hidden {
  display: none;
}

.settings-card {
  min-width: 0;
  border-top: 1px solid var(--color-border);
}

.settings-card__head {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 8px 0;
}

.settings-card__title {
  display: flex;
  gap: 11px;
  align-items: flex-start;
}

.settings-card__head h2 {
  font-size: var(--font-section);
  font-weight: 600;
}

.settings-card__head p {
  margin-top: 2px;
  color: var(--color-text-muted);
  font-size: 12.5px;
  line-height: 1.6;
}

.settings-row {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
  align-items: center;
  justify-content: space-between;
  padding: 14px 8px 18px;
}

.settings-row__label {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.settings-row__label span {
  font-size: 14px;
}

.settings-row__label small {
  color: var(--color-text-muted);
  font-size: 12px;
}

.settings-state {
  display: flex;
  gap: 9px;
  align-items: center;
  padding: 16px 22px 20px;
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

.data-grid {
  display: flex;
  flex-direction: column;
  margin: 12px 22px 0;
  overflow: hidden;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
}

.data-grid__row {
  display: grid;
  grid-template-columns: minmax(110px, 0.8fr) minmax(0, 2.2fr);
  gap: 14px;
  padding: 9px 12px;
  border-top: 1px solid var(--color-border);
}

.data-grid__row:first-child {
  border-top: 0;
}

.data-grid dt {
  color: var(--color-text-muted);
  font-size: 12px;
}

.data-grid dd {
  min-width: 0;
  color: var(--color-text-secondary);
  font-size: 12.5px;
}

.data-grid__row--path dd {
  overflow-wrap: anywhere;
}

.data-grid__path {
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.55;
}

.data-counts {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding: 12px 22px 0;
}

.data-count {
  display: inline-flex;
  gap: 5px;
  align-items: baseline;
  padding: 3px 9px;
  color: var(--color-text-muted);
  font-size: 11px;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: 999px;
}

.data-count strong {
  color: var(--color-text);
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.settings-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  padding: 14px 22px 0;
}

.settings-note {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  margin: 12px 22px 18px;
  padding: 9px 11px;
  color: var(--color-text-muted);
  font-size: 11px;
  line-height: 1.6;
  background: var(--color-surface-soft);
  border-radius: var(--radius-sm);
}

.settings-note svg {
  flex: 0 0 auto;
  margin-top: 1px;
}

.settings-note code {
  font-size: 10.5px;
}

.about-list {
  padding: 8px 0 6px;
}

.about-list__row {
  display: grid;
  grid-template-columns: minmax(90px, 0.4fr) minmax(0, 1.6fr);
  gap: 16px;
  padding: 9px 22px;
  border-top: 1px solid var(--color-border);
}

.about-list__row:first-child {
  border-top: 0;
}

.about-list dt {
  color: var(--color-text-muted);
  font-size: 12px;
}

.about-list dd {
  color: var(--color-text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.alert-bar,
.notice-bar {
  display: flex;
  gap: 9px;
  align-items: center;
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
}

.alert-bar span,
.notice-bar span {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.alert-bar__dismiss {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 12px;
  background: transparent;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}

@media (max-width: 800px) {
  .settings-page { padding: 18px 20px 0; }
}

@media (max-width: 520px) {
  .settings-page { padding: 16px 12px 0; }
}

@container page (max-width: 820px) {
  .settings-layout {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto minmax(0, 1fr);
    gap: 14px;
  }

  .settings-nav {
    display: grid;
    grid-template-columns: repeat(5, minmax(0, 1fr));
  }

  .settings-nav__text small {
    display: none;
  }
}

@container page (max-width: 600px) {
  .settings-nav {
    display: flex;
    flex-direction: row;
    flex-wrap: wrap;
  }
  .settings-nav__item { padding: 8px; gap: 5px; }
  .settings-nav__icon { display: none; }
}

@container settings (max-width: 600px) {
  .settings-row {
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }

  .data-grid,
  .settings-actions {
    align-items: stretch;
  }

  .data-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .data-grid__row {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .about-list__row {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
}
</style>
