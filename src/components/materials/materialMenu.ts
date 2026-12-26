import type { IconName } from '@/components/common/icons'

// 资料库菜单和课程详情的下拉框共用操作顺序与命令。
export const materialActions = [
  { value: 'study', label: '资料问答、总结与出题', icon: 'assistant' },
  { value: 'links', label: '关联与标签', icon: 'tag' },
  { value: 'rename', label: '重命名', icon: 'pencil' },
  { value: 'move', label: '移动到课程', icon: 'folder' },
  { value: 'export', label: '导出原件', icon: 'download' },
  { value: 'open', label: '外部打开', icon: 'monitor' },
  { value: 'repair', label: '重新关联', icon: 'link' },
  { value: 'rebuild', label: '重建全文索引', icon: 'refresh' },
  { value: 'clear', label: '清除全文索引', icon: 'x' },
  { value: 'trash', label: '移入回收站', icon: 'trash' },
] as const satisfies readonly { value: string; label: string; icon: IconName }[]

export type MaterialAction = (typeof materialActions)[number]['value']

export function menuPlacement(
  anchor: Pick<DOMRect, 'top' | 'bottom' | 'right'>,
  width: number,
  height: number,
  viewportWidth: number,
  viewportHeight: number,
) {
  const margin = 8
  const gap = 6
  const above = anchor.top - gap - margin
  const below = viewportHeight - anchor.bottom - gap - margin
  const flip = below < height && above > below
  const maxHeight = Math.max(0, flip ? above : below)
  const top = flip ? anchor.top - gap - Math.min(height, maxHeight) : anchor.bottom + gap
  const left = Math.max(margin, Math.min(anchor.right - width, viewportWidth - width - margin))
  return { top, left, maxHeight }
}
