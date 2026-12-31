// @vitest-environment web-node
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { useAppStore } from '../app'
import { useWorkspaceStore } from '../workspace'

const saved = new Map<string, string>()
const sizes: Record<string, string> = {
  '--sidebar-width': '216px',
  '--sidebar-width-collapsed': '60px',
  '--meta-width': '288px',
}

beforeEach(() => {
  saved.clear()
  vi.stubGlobal('window', {
    innerWidth: 1440,
    localStorage: {
      getItem: (key: string) => saved.get(key) ?? null,
      setItem: (key: string, value: string) => saved.set(key, value),
    },
  })
  vi.stubGlobal('document', { documentElement: {} })
  vi.stubGlobal('getComputedStyle', () => ({ getPropertyValue: (name: string) => sizes[name] }))
  setActivePinia(createPinia())
})
afterEach(() => vi.unstubAllGlobals())

it('写笔记使用独立的图标导航偏好，其他页面保持原选项', async () => {
  const app = useAppStore()
  expect(app.sidebarCollapsed).toBe(false)
  app.notesNavigation = true
  expect(app.sidebarCollapsed).toBe(true)
  app.toggleSidebar()
  expect(app.sidebarCollapsed).toBe(false)
  app.notesNavigation = false
  app.toggleSidebar()
  await nextTick()

  setActivePinia(createPinia())
  const reopened = useAppStore()
  expect(reopened.sidebarCollapsed).toBe(true)
  reopened.notesNavigation = true
  expect(reopened.sidebarCollapsed).toBe(false)
})

it('默认目录 240px，切换分屏、专注和窄屏抽屉后恢复用户调整的布局', async () => {
  const app = useAppStore()
  app.notesNavigation = true
  const workspace = useWorkspaceStore()
  expect(workspace.sidebarWidth).toBe(240)
  expect(workspace.metaOpen).toBe(false)
  expect(workspace.sidebarCollapsed).toBe(false)
  workspace.setSidebarWidth(290)
  workspace.toggleMeta()
  expect(workspace.metaOpen).toBe(true)
  workspace.setEditorMode('split')
  await nextTick()
  expect(workspace.sidebarCollapsed).toBe(true)
  expect(workspace.metaOpen).toBe(false)
  workspace.toggleSidebar()
  expect(workspace.drawer).toBe('directory')
  workspace.setEditorMode('edit')
  await nextTick()
  expect(workspace.drawer).toBeNull()
  app.focusMode = true
  expect(workspace.sidebarCollapsed).toBe(true)
  expect(workspace.metaOpen).toBe(false)
  app.focusMode = false
  expect(workspace.sidebarCollapsed).toBe(false)
  expect(workspace.metaOpen).toBe(true)
  expect(workspace.sidebarWidth).toBe(290)
})

it('辅助面板默认大纲，切到复习不会收起已打开的侧栏或抽屉', async () => {
  useAppStore().notesNavigation = true
  const workspace = useWorkspaceStore()
  expect(workspace.metaTab).toBe('outline')
  workspace.showMeta('knowledge')
  expect(workspace.metaOpen).toBe(true)
  expect(workspace.drawer).toBeNull()
  workspace.showMeta('review')
  expect(workspace.metaTab).toBe('review')
  expect(workspace.metaOpen).toBe(true)
  workspace.width = 960
  await nextTick()
  expect(workspace.metaOpen).toBe(false)
  workspace.showMeta('outline')
  expect(workspace.drawer).toBe('meta')
  workspace.showMeta('review')
  expect(workspace.drawer).toBe('meta')
  workspace.toggleMeta()
  expect(workspace.metaOpen).toBe(false)
  expect(workspace.metaTab).toBe('review')
})

it('已有目录宽度、面板和视图偏好继续生效', () => {
  saved.set('kgn:notes:ui', JSON.stringify({
    sidebarWidth: 260, sidebarCollapsed: true, metaOpen: true, editorMode: 'preview',
  }))
  useAppStore().notesNavigation = true
  const workspace = useWorkspaceStore()
  expect(workspace.sidebarWidth).toBe(260)
  expect(workspace.sidebarCollapsed).toBe(true)
  expect(workspace.metaOpen).toBe(true)
  expect(workspace.editorMode).toBe('preview')
})
