<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import AppIcon from '@/components/common/AppIcon.vue'
import { useAppStore } from '@/stores/app'
import { useNotesStore } from '@/stores/notes'
import { useThemeStore } from '@/stores/theme'

const appWindow = isTauri() ? getCurrentWindow() : null
const appStore = useAppStore()
const notesStore = useNotesStore()
const themeStore = useThemeStore()

const isMaximized = ref(false)
const isClosing = ref(false)
const openMenu = ref<'file' | 'edit' | 'view' | 'help' | null>(null)
const menuBarRef = ref<HTMLElement | null>(null)

let unlistenResized: (() => void) | null = null
let unlistenClose: (() => void) | null = null
let disposed = false

watch(
  () => themeStore.resolvedTheme,
  () => {
    if (!appWindow) return
    const color = getComputedStyle(document.documentElement)
      .getPropertyValue('--color-bg')
      .trim()
    if (!color) return
    void appWindow.setBackgroundColor(color).catch(() => {})
  },
  { immediate: true },
)

async function syncMaximized(): Promise<void> {
  if (!appWindow) return
  try {
    isMaximized.value = await appWindow.isMaximized()
  } catch {
    // 窗口尚未就绪时忽略
  }
}

onMounted(async () => {
  document.addEventListener('pointerdown', handleDocumentPointerDown)
  document.addEventListener('keydown', handleDocumentKeydown)

  if (!appWindow) return

  await syncMaximized()

  const stopResize = await appWindow.onResized(() => {
    void syncMaximized()
  })
  if (disposed) {
    stopResize()
  } else {
    unlistenResized = stopResize
  }

  const stopClose = await appWindow.onCloseRequested(async (event) => {
    if (isClosing.value) return

    event.preventDefault()
    isClosing.value = true

    try {
      await notesStore.flushSave()
    } finally {
      // 使用 destroy 直接销毁窗口，避免再次触发 closeRequested 造成循环
      await appWindow.destroy()
    }
  })
  if (disposed) {
    stopClose()
  } else {
    unlistenClose = stopClose
  }
})

onBeforeUnmount(() => {
  disposed = true
  document.removeEventListener('pointerdown', handleDocumentPointerDown)
  document.removeEventListener('keydown', handleDocumentKeydown)
  unlistenResized?.()
  unlistenClose?.()
  unlistenResized = null
  unlistenClose = null
})

function minimize(): void {
  void appWindow?.minimize()
}

function toggleMaximize(): void {
  void appWindow?.toggleMaximize()
}

function close(): void {
  void appWindow?.close()
}

function toggleMenu(menu: NonNullable<typeof openMenu.value>): void {
  openMenu.value = openMenu.value === menu ? null : menu
}

function closeMenu(): void {
  openMenu.value = null
}

function runAction(action: () => void): void {
  closeMenu()
  action()
}

function handleDocumentPointerDown(event: PointerEvent): void {
  if (!menuBarRef.value?.contains(event.target as Node)) closeMenu()
}

function handleDocumentKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') closeMenu()
}

const maximizeLabel = computed(() => (isMaximized.value ? '还原' : '最大化'))
</script>

<template>
  <header class="title-bar">
    <nav ref="menuBarRef" class="title-bar__menus" aria-label="应用菜单">
      <div class="title-bar__menu">
        <button
          type="button"
          class="title-bar__menu-trigger"
          :aria-expanded="openMenu === 'file'"
          @click="toggleMenu('file')"
        >
          文件
        </button>
        <div v-if="openMenu === 'file'" class="title-bar__dropdown" role="menu">
          <RouterLink to="/notes" role="menuitem" @click="closeMenu">
            <AppIcon name="notes" :size="15" />
            打开笔记工作区
          </RouterLink>
          <RouterLink to="/courses" role="menuitem" @click="closeMenu">
            <AppIcon name="courses" :size="15" />
            课程管理
          </RouterLink>
          <RouterLink to="/note-library" role="menuitem" @click="closeMenu">
            <AppIcon name="library" :size="15" />
            笔记库
          </RouterLink>
        </div>
      </div>

      <div class="title-bar__menu title-bar__menu--optional">
        <button
          type="button"
          class="title-bar__menu-trigger"
          :aria-expanded="openMenu === 'edit'"
          @click="toggleMenu('edit')"
        >
          编辑
        </button>
        <div v-if="openMenu === 'edit'" class="title-bar__dropdown" role="menu">
          <RouterLink to="/knowledge-points" role="menuitem" @click="closeMenu">
            <AppIcon name="tree" :size="15" />
            知识点管理
          </RouterLink>
          <RouterLink to="/tags" role="menuitem" @click="closeMenu">
            <AppIcon name="tag" :size="15" />
            标签管理
          </RouterLink>
          <RouterLink to="/relations" role="menuitem" @click="closeMenu">
            <AppIcon name="link" :size="15" />
            知识关联
          </RouterLink>
        </div>
      </div>

      <div class="title-bar__menu">
        <button
          type="button"
          class="title-bar__menu-trigger"
          :aria-expanded="openMenu === 'view'"
          @click="toggleMenu('view')"
        >
          视图
        </button>
        <div v-if="openMenu === 'view'" class="title-bar__dropdown" role="menu">
          <RouterLink to="/" role="menuitem" @click="closeMenu">
            <AppIcon name="home" :size="15" />
            首页
          </RouterLink>
          <RouterLink to="/graph" role="menuitem" @click="closeMenu">
            <AppIcon name="graph" :size="15" />
            知识图谱
          </RouterLink>
          <div class="title-bar__dropdown-divider" role="separator"></div>
          <button
            type="button"
            role="menuitem"
            @click="runAction(() => appStore.toggleSidebar())"
          >
            <AppIcon name="panel-left" :size="15" />
            {{ appStore.sidebarCollapsed ? '展开侧边栏' : '收起侧边栏' }}
          </button>
          <button
            type="button"
            role="menuitem"
            @click="runAction(() => themeStore.setMode(themeStore.isDark ? 'light' : 'dark'))"
          >
            <AppIcon :name="themeStore.isDark ? 'sun' : 'moon'" :size="15" />
            切换到{{ themeStore.isDark ? '浅色' : '深色' }}主题
          </button>
        </div>
      </div>

      <div class="title-bar__menu title-bar__menu--optional">
        <button
          type="button"
          class="title-bar__menu-trigger"
          :aria-expanded="openMenu === 'help'"
          @click="toggleMenu('help')"
        >
          帮助
        </button>
        <div v-if="openMenu === 'help'" class="title-bar__dropdown title-bar__dropdown--help" role="menu">
          <div class="title-bar__shortcut" role="none">
            <span>全局搜索</span>
            <kbd>Ctrl K</kbd>
          </div>
          <div class="title-bar__shortcut" role="none">
            <span>关闭面板</span>
            <kbd>Esc</kbd>
          </div>
          <div class="title-bar__dropdown-divider" role="separator"></div>
          <RouterLink to="/settings" role="menuitem" @click="closeMenu">
            <AppIcon name="settings" :size="15" />
            设置与数据备份
          </RouterLink>
        </div>
      </div>
    </nav>

    <div class="title-bar__spacer" data-tauri-drag-region></div>

    <button
      type="button"
      class="title-bar__search"
      :class="{ 'is-active': appStore.searchOpen }"
      aria-label="打开全局搜索"
      title="全局搜索（Ctrl + K）"
      @click="appStore.openSearch()"
    >
      <AppIcon name="search" :size="15" />
      <kbd>Ctrl K</kbd>
    </button>

    <RouterLink
      to="/settings"
      class="title-bar__avatar"
      aria-label="本地用户设置"
      title="本地工作区"
    >
      本
    </RouterLink>

    <div v-if="appWindow" class="window-controls">
      <button
        type="button"
        class="window-control"
        title="最小化"
        aria-label="最小化"
        @click="minimize"
      >
        <AppIcon name="minimize" :size="14" />
      </button>
      <button
        type="button"
        class="window-control"
        :title="maximizeLabel"
        :aria-label="maximizeLabel"
        @click="toggleMaximize"
      >
        <AppIcon :name="isMaximized ? 'restore' : 'maximize'" :size="13" />
      </button>
      <button
        type="button"
        class="window-control window-control--close"
        title="关闭"
        aria-label="关闭"
        @click="close"
      >
        <AppIcon name="x" :size="14" />
      </button>
    </div>
    <div v-else class="title-bar__browser-space" aria-hidden="true"></div>
  </header>
</template>

<style scoped>
.title-bar {
  position: relative;
  z-index: 100;
  display: flex;
  flex: 0 0 var(--header-height);
  align-items: center;
  height: var(--header-height);
  min-width: 0;
  padding-left: 10px;
  background: var(--color-bg);
  border: 0;
  box-shadow: none;
  user-select: none;
  -webkit-user-select: none;
}

.title-bar__menus {
  display: flex;
  flex: 0 0 auto;
  gap: 1px;
  align-items: center;
}

.title-bar__menu {
  position: relative;
}

.title-bar__menu-trigger {
  height: 28px;
  padding: 0 8px;
  color: var(--color-text-secondary);
  font-size: 13px;
  line-height: 1;
  background: transparent;
  border: 0;
  border-radius: var(--radius-sm);
  transition:
    color var(--transition-fast),
    background-color var(--transition-fast);
}

.title-bar__menu-trigger:hover,
.title-bar__menu-trigger[aria-expanded='true'] {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.title-bar__dropdown {
  position: absolute;
  top: calc(100% + 5px);
  left: 0;
  width: 196px;
  padding: 4px;
  background: var(--color-surface-raised);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  box-shadow: var(--shadow-md);
}

.title-bar__dropdown--help {
  width: 208px;
}

.title-bar__dropdown a,
.title-bar__dropdown button {
  display: flex;
  gap: 9px;
  align-items: center;
  width: 100%;
  height: 34px;
  padding: 0 9px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  text-align: left;
  background: transparent;
  border: 0;
  border-radius: var(--radius-sm);
}

.title-bar__dropdown a:hover,
.title-bar__dropdown button:hover {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.title-bar__dropdown-divider {
  height: 1px;
  margin: 4px;
  background: var(--color-border);
}

.title-bar__shortcut {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 6px 9px;
  color: var(--color-text-secondary);
  font-size: 12px;
}

.title-bar__shortcut kbd {
  color: var(--color-text-muted);
  font-family: var(--font-sans);
  font-size: 10px;
}

.title-bar__spacer {
  flex: 1;
  align-self: stretch;
  min-width: 24px;
}

.title-bar__search {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 7px;
  align-items: center;
  justify-content: center;
  height: 28px;
  margin-right: 6px;
  padding: 0 7px;
  color: var(--color-text-muted);
  background: transparent;
  border: 0;
  border-radius: var(--radius-sm);
  transition:
    color var(--transition-fast),
    background-color var(--transition-fast);
}

.title-bar__search:hover,
.title-bar__search.is-active {
  color: var(--color-text-secondary);
  background: var(--color-surface-hover);
}

.title-bar__search kbd {
  height: 16px;
  color: var(--color-text-muted);
  font-family: var(--font-sans);
  font-size: 9.5px;
  line-height: 16px;
}

.title-bar__avatar {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 25px;
  height: 25px;
  margin-right: 10px;
  color: var(--color-accent-strong);
  font-size: 11px;
  font-weight: 600;
  background: var(--color-accent-soft);
  border: 1px solid var(--color-accent-border);
  border-radius: 50%;
  transition: background-color var(--transition-fast);
}

.title-bar__avatar:hover {
  background: var(--color-surface-hover);
}

.window-controls {
  display: flex;
  flex: 0 0 auto;
  align-self: stretch;
}

.window-control {
  display: grid;
  place-items: center;
  width: 42px;
  height: 100%;
  padding: 0;
  color: var(--color-text-secondary);
  background: transparent;
  border: none;
  transition:
    background-color var(--transition-fast),
    color var(--transition-fast);
}

.window-control:hover {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.window-control:active {
  background: var(--color-border);
}

.window-control:focus-visible {
  outline-offset: -2px;
}

.window-control--close:hover {
  color: #fff;
  background: #e81123;
}

.window-control--close:active {
  color: #fff;
  background: #c50f1f;
}

.title-bar__browser-space {
  width: 10px;
}

@media (max-width: 800px) {
  .title-bar__menu--optional {
    display: none;
  }
}

@media (max-width: 560px) {
  .title-bar__search kbd {
    display: none;
  }

  .title-bar__avatar {
    margin-right: 6px;
  }
}
</style>
