import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import { PALETTE_OPTIONS, PALETTE_STORAGE_KEY, THEME_STORAGE_KEY } from '@/services/theme'
import { useThemeStore } from '@/stores/theme'

describe('外观偏好', () => {
  const storage = new Map<string, string>()
  const attributes = new Map<string, string>()

  beforeEach(() => {
    storage.clear()
    attributes.clear()
    setActivePinia(createPinia())
    vi.stubGlobal('document', { documentElement: { setAttribute: attributes.set.bind(attributes) } })
    vi.stubGlobal('window', {
      localStorage: { getItem: storage.get.bind(storage), setItem: storage.set.bind(storage) },
    })
  })

  afterEach(() => vi.unstubAllGlobals())

  it('旧版配置和无效配色沿用松绿，保留原有明暗模式', () => {
    storage.set(THEME_STORAGE_KEY, 'dark')
    for (const value of [undefined, 'unknown']) {
      if (value) storage.set(PALETTE_STORAGE_KEY, value)
      const theme = useThemeStore(createPinia())
      expect(theme.palette).toBe('green')
      expect(attributes.get('data-theme')).toBe('dark')
      expect(attributes.get('data-palette')).toBe('green')
    }
  })

  it.each(PALETTE_OPTIONS)('$label 配色独立保存，切换模式后可恢复', async ({ value }) => {
    storage.set(PALETTE_STORAGE_KEY, value === 'green' ? 'sand' : 'green')
    const theme = useThemeStore()
    theme.setPalette(value)
    await nextTick()
    expect(storage.get(PALETTE_STORAGE_KEY)).toBe(value)
    expect(attributes.get('data-palette')).toBe(value)
    expect(theme.mode).toBe('auto')
    theme.systemPrefersDark = true
    await nextTick()
    expect(attributes.get('data-theme')).toBe('dark')
    expect(attributes.get('data-palette')).toBe(value)
    theme.setMode('light')
    await nextTick()
    expect(attributes.get('data-theme')).toBe('light')
    const restored = useThemeStore(createPinia())
    expect(restored.mode).toBe('light')
    expect(restored.palette).toBe(value)
  })

  it('本地存储被禁用时依然可以切换配色', async () => {
    vi.stubGlobal('window', {})
    const theme = useThemeStore()
    expect(theme.palette).toBe('green')
    theme.setPalette('sand')
    await nextTick()
    expect(attributes.get('data-palette')).toBe('sand')
  })
})
