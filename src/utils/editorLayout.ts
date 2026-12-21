import type { EditorMode } from '@/types'

export interface EditorLayoutInput {
  width: number
  navWidth: number
  railWidth: number
  directoryWidth: number
  metaWidth: number
  showMeta: boolean
  showDirectory: boolean
  compact: boolean
  expandNav: boolean
  mode: EditorMode
}

/** 先让出信息栏，再收起全局导航和目录。正文宽度包含两侧阅读边距。 */
export function editorLayout(input: EditorLayoutInput) {
  const { width, navWidth, railWidth, metaWidth, directoryWidth, mode } = input
  const minimum = mode === 'split' ? 2 * (640 + 56) : 640 + 56
  let available = width - (input.compact ? railWidth : navWidth)
  if (input.showDirectory) available -= directoryWidth
  const meta = input.showMeta && available - metaWidth >= minimum
  const compact = available < minimum && !input.expandNav
  if (compact && !input.compact) available += navWidth - railWidth
  return { compact, meta, directory: input.showDirectory && available >= minimum }
}
