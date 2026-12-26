/**
 * 主题基础能力
 *
 * 主题有三种模式：
 * - auto：跟随操作系统（Windows）深浅色变化
 * - light：强制日间
 * - dark：强制夜间
 *
 * 配色独立于明暗模式，分别通过根元素的 data-palette、data-theme 生效。
 */

export type ThemeMode = 'auto' | 'light' | 'dark'
export type ResolvedTheme = 'light' | 'dark'

/** 与 index.html 首屏脚本中的键保持一致 */
export const THEME_STORAGE_KEY = 'kgn:theme-mode'
export const PALETTE_STORAGE_KEY = 'kgn:palette'

export const PALETTE_OPTIONS = [
  { value: 'green', label: '松绿' },
  { value: 'blue', label: '雾蓝' },
  { value: 'sand', label: '暖砂' },
  { value: 'purple', label: '鸢紫' },
] as const
export type Palette = (typeof PALETTE_OPTIONS)[number]['value']
export const DEFAULT_PALETTE: Palette = 'green'

export interface ThemeOption {
  value: ThemeMode
  label: string
  description: string
}

export const THEME_OPTIONS: readonly ThemeOption[] = [
  { value: 'auto', label: '自动', description: '跟随 Windows 系统主题' },
  { value: 'light', label: '日间', description: '始终使用浅色主题' },
  { value: 'dark', label: '夜间', description: '始终使用深色主题' },
]

export function isThemeMode(value: unknown): value is ThemeMode {
  return value === 'auto' || value === 'light' || value === 'dark'
}

export function readStoredThemeMode(): ThemeMode {
  try {
    const stored = window.localStorage.getItem(THEME_STORAGE_KEY)
    return isThemeMode(stored) ? stored : 'auto'
  } catch {
    return 'auto'
  }
}

export function readStoredPalette(): Palette {
  try {
    const stored = window.localStorage.getItem(PALETTE_STORAGE_KEY)
    return PALETTE_OPTIONS.find(({ value }) => value === stored)?.value ?? DEFAULT_PALETTE
  } catch {
    return DEFAULT_PALETTE
  }
}

function persistPreference(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value)
  } catch {
    // localStorage 不可用时忽略，仅影响主题偏好的记忆
  }
}

export function persistThemeMode(mode: ThemeMode): void {
  persistPreference(THEME_STORAGE_KEY, mode)
}

export function persistPalette(palette: Palette): void {
  persistPreference(PALETTE_STORAGE_KEY, palette)
}

export function getSystemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false
  }
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

export function resolveTheme(mode: ThemeMode, systemPrefersDark: boolean): ResolvedTheme {
  if (mode === 'auto') {
    return systemPrefersDark ? 'dark' : 'light'
  }
  return mode
}

export function applyTheme(theme: ResolvedTheme, palette: Palette): void {
  document.documentElement.setAttribute('data-theme', theme)
  document.documentElement.setAttribute('data-palette', palette)
}
