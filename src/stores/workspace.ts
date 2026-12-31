import { editorLayout } from '@/utils/editorLayout'
import { useAppStore } from './app'
import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import type { EditorMode } from '@/types'

/**
 * 笔记工作区的布局偏好（与业务数据无关，单独放在一个 store）
 *
 * 包括：左侧目录宽度、是否折叠、右侧辅助面板是否显示、编辑区视图模式。
 * 全部持久化到 localStorage，重新打开应用后保持上次的布局。
 */

const STORAGE_KEY = 'kgn:notes:ui'
const DEFAULT_SIDEBAR_WIDTH = 240
const MIN_SIDEBAR_WIDTH = 200
const MAX_SIDEBAR_WIDTH = 380
export type MetaTab = 'outline' | 'knowledge' | 'review'

interface StoredLayout {
  sidebarWidth: number
  sidebarCollapsed: boolean
  metaOpen: boolean
  editorMode: EditorMode
}

function isEditorMode(value: unknown): value is EditorMode {
  return value === 'edit' || value === 'split' || value === 'preview'
}

function clampWidth(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_SIDEBAR_WIDTH
  return Math.min(MAX_SIDEBAR_WIDTH, Math.max(MIN_SIDEBAR_WIDTH, Math.round(value)))
}

function readLayout(): StoredLayout {
  const fallback: StoredLayout = {
    sidebarWidth: DEFAULT_SIDEBAR_WIDTH,
    sidebarCollapsed: false,
    metaOpen: false,
    editorMode: 'edit',
  }

  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return fallback

    const parsed = JSON.parse(raw) as Partial<StoredLayout>

    return {
      sidebarWidth: clampWidth(
        typeof parsed.sidebarWidth === 'number' ? parsed.sidebarWidth : fallback.sidebarWidth,
      ),
      sidebarCollapsed:
        typeof parsed.sidebarCollapsed === 'boolean'
          ? parsed.sidebarCollapsed
          : fallback.sidebarCollapsed,
      metaOpen: typeof parsed.metaOpen === 'boolean' ? parsed.metaOpen : fallback.metaOpen,
      editorMode: isEditorMode(parsed.editorMode) ? parsed.editorMode : fallback.editorMode,
    }
  } catch {
    return fallback
  }
}

export const useWorkspaceStore = defineStore('workspace', () => {
  const initial = readLayout()

  const sidebarWidth = ref(initial.sidebarWidth)
  const preferCollapsed = ref(initial.sidebarCollapsed)
  const preferMeta = ref(initial.metaOpen)
  const metaTab = ref<MetaTab>('outline')
  const editorMode = ref<EditorMode>(initial.editorMode)
  const resizing = ref(false)

  const positions = new Map<string, {
    start: number
    end: number
    direction: HTMLTextAreaElement['selectionDirection']
    top: number
    preview: number
  }>()
  const app = useAppStore()
  const width = ref(window.innerWidth)
  const css = getComputedStyle(document.documentElement)
  const size = (name: string) => parseFloat(css.getPropertyValue(name))
  const navWidth = size('--sidebar-width')
  const railWidth = size('--sidebar-width-collapsed')
  const metaWidth = size('--meta-width')
  const drawer = ref<'directory' | 'meta' | null>(null)
  const layout = computed(() => editorLayout({
    width: width.value, navWidth, railWidth, metaWidth,
    directoryWidth: sidebarWidth.value,
    showDirectory: !preferCollapsed.value,
    showMeta: preferMeta.value,
    compact: app.preferredCollapsed,
    expandNav: app.expandedOverride,
    mode: editorMode.value,
  }))
  const sidebarCollapsed = computed(() => app.focusMode ||
    (!layout.value.directory && drawer.value !== 'directory'))
  const metaOpen = computed(() => !app.focusMode && (layout.value.meta || drawer.value === 'meta'))

  function resetTemporaryLayout() {
    drawer.value = null
    app.expandedOverride = false
  }
  watch([width, editorMode], resetTemporaryLayout)
  watch(layout, (next) => {
    if (drawer.value && next[drawer.value]) drawer.value = null
  })

  function setSidebarWidth(width: number): void {
    sidebarWidth.value = clampWidth(width)
  }

  function toggleSidebar(): void {
    if (drawer.value === 'directory') {
      drawer.value = null
      return
    }
    preferCollapsed.value = !sidebarCollapsed.value
    drawer.value = !preferCollapsed.value && !layout.value.directory ? 'directory' : null
  }

  function toggleMeta(): void {
    if (drawer.value === 'meta') {
      drawer.value = null
      return
    }
    preferMeta.value = !metaOpen.value
    drawer.value = preferMeta.value && !layout.value.meta ? 'meta' : null
  }

  function showMeta(tab: MetaTab): void {
    metaTab.value = tab
    if (!metaOpen.value) toggleMeta()
  }

  function setEditorMode(mode: EditorMode): void {
    editorMode.value = mode
  }

  function beginResize(): void {
    resizing.value = true
  }

  function endResize(): void {
    resizing.value = false
  }

  watch([sidebarWidth, preferCollapsed, preferMeta, editorMode], () => {
    try {
      const layout: StoredLayout = {
        sidebarWidth: sidebarWidth.value,
        sidebarCollapsed: preferCollapsed.value,
        metaOpen: preferMeta.value,
        editorMode: editorMode.value,
      }
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(layout))
    } catch {
      // localStorage 不可用时忽略，仅影响布局记忆
    }
  })

  return {
    positions,
    width,
    layout,
    drawer,
    resetTemporaryLayout,
    sidebarWidth,
    sidebarCollapsed,
    metaOpen,
    metaTab,
    showMeta,
    editorMode,
    resizing,
    setSidebarWidth,
    toggleSidebar,
    toggleMeta,
    setEditorMode,
    beginResize,
    endResize,
  }
})
