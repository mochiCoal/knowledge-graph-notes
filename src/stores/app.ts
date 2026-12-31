import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'

const SIDEBAR_STORAGE_KEY = 'kgn:sidebar-collapsed'
const NOTES_SIDEBAR_STORAGE_KEY = 'kgn:notes:nav-collapsed'

function readStoredCollapsed(key: string, fallback: boolean): boolean {
  try {
    const value = window.localStorage.getItem(key)
    return value === '1' || (value !== '0' && fallback)
  } catch {
    return fallback
  }
}

function persistCollapsed(key: string, collapsed: boolean): void {
  try {
    window.localStorage.setItem(key, collapsed ? '1' : '0')
  } catch {
    // localStorage 不可用时忽略，仅影响侧边栏折叠状态的记忆
  }
}

/**
 * 应用级界面状态。
 *
 * 管理侧边栏折叠（持久化到 localStorage）与全局搜索面板的开关；
 * 搜索面板由 AppLayout 挂载，任何页面都可以通过 `openSearch()` 打开。
 */
export const useAppStore = defineStore('app', () => {
  // 写作区默认只显示图标。窗口变窄时的临时收起不写入任一偏好。
  const notesNavigation = ref(false)
  const globalCollapsed = ref(readStoredCollapsed(SIDEBAR_STORAGE_KEY, false))
  const writingCollapsed = ref(readStoredCollapsed(NOTES_SIDEBAR_STORAGE_KEY, true))
  const preferredCollapsed = computed(() =>
    notesNavigation.value ? writingCollapsed.value : globalCollapsed.value,
  )
  const compactNavigation = ref(false)
  const expandedOverride = ref(false)
  const focusMode = ref(false)
  const sidebarCollapsed = computed(() =>
    preferredCollapsed.value || (compactNavigation.value && !expandedOverride.value),
  )
  const searchOpen = ref(false)

  function toggleSidebar(): void {
    setSidebarCollapsed(!sidebarCollapsed.value)
  }

  function setSidebarCollapsed(collapsed: boolean): void {
    if (notesNavigation.value) writingCollapsed.value = collapsed
    else globalCollapsed.value = collapsed
    expandedOverride.value = !collapsed
  }

  function openSearch(): void {
    searchOpen.value = true
  }

  function closeSearch(): void {
    searchOpen.value = false
  }

  function toggleSearch(): void {
    searchOpen.value = !searchOpen.value
  }

  watch(globalCollapsed, value => persistCollapsed(SIDEBAR_STORAGE_KEY, value))
  watch(writingCollapsed, value => persistCollapsed(NOTES_SIDEBAR_STORAGE_KEY, value))

  return {
    sidebarCollapsed,
    notesNavigation,
    preferredCollapsed,
    compactNavigation,
    expandedOverride,
    focusMode,
    searchOpen,
    toggleSidebar,
    setSidebarCollapsed,
    openSearch,
    closeSearch,
    toggleSearch,
  }
})
