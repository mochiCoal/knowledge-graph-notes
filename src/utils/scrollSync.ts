export interface PreviewAnchor {
  line: number
  top: number
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max)
}

/**
 * 由编辑区顶部可见源行 `topLine` 计算预览滚动位置（D11）：
 * - 无有效锚点（或 `topLine` 非有限数值）时回退编辑/预览比例算法；
 * - 锚点先过滤非法行号、排序并按行去重；相邻锚点间按源行线性插值；
 * - 顶部从文档起始 `(0, 0)` 向首锚点插值，底部向末尾估算锚点 `(previewMaxScroll)` 插值并两端钳制；
 * - 输出恒为有限数值且落在 `[0, previewMaxScroll]`。
 */
export function computeAnchorScrollTop(input: {
  anchors: PreviewAnchor[]
  topLine: number
  editorScrollTop: number
  editorMaxScroll: number
  previewMaxScroll: number
}): number {
  const previewMax = Number.isFinite(input.previewMaxScroll)
    ? Math.max(0, input.previewMaxScroll)
    : 0
  if (previewMax === 0) return 0

  const ratioFallback = (): number => {
    if (
      !Number.isFinite(input.editorMaxScroll) ||
      input.editorMaxScroll <= 0 ||
      !Number.isFinite(input.editorScrollTop)
    ) {
      return 0
    }
    const ratio = clamp(input.editorScrollTop / input.editorMaxScroll, 0, 1)
    return clamp(ratio * previewMax, 0, previewMax)
  }

  if (!Array.isArray(input.anchors) || !Number.isFinite(input.topLine)) {
    return ratioFallback()
  }

  const sorted = input.anchors
    .filter(
      (item): item is PreviewAnchor =>
        !!item && Number.isFinite(item.line) && Number.isFinite(item.top) && item.line >= 0,
    )
    .map((item) => ({
      line: Math.floor(item.line),
      top: clamp(item.top, 0, previewMax),
    }))
    .sort((a, b) => a.line - b.line || a.top - b.top)

  const anchors: PreviewAnchor[] = []
  for (const item of sorted) {
    if (anchors.length > 0 && anchors[anchors.length - 1].line === item.line) continue
    anchors.push(item)
  }
  if (anchors.length === 0) return ratioFallback()

  const targetLine = Math.max(0, input.topLine)
  const first = anchors[0]
  const last = anchors[anchors.length - 1]

  if (targetLine <= first.line) {
    if (first.line === 0) return clamp(first.top, 0, previewMax)
    return clamp((targetLine / first.line) * first.top, 0, previewMax)
  }

  for (let index = 0; index < anchors.length - 1; index += 1) {
    const current = anchors[index]
    const next = anchors[index + 1]
    if (targetLine <= next.line) {
      const span = next.line - current.line
      if (span <= 0) return clamp(current.top, 0, previewMax)
      const ratio = clamp((targetLine - current.line) / span, 0, 1)
      return clamp(current.top + ratio * (next.top - current.top), 0, previewMax)
    }
  }

  // 低于最后一个真实锚点：按末段锚点间距估算延伸段，直至 previewMaxScroll 并钳制
  const gap =
    anchors.length >= 2
      ? Math.max(1, last.line - anchors[anchors.length - 2].line)
      : Math.max(1, last.line)
  const ratio = clamp((targetLine - last.line) / gap, 0, 1)
  return clamp(last.top + ratio * (previewMax - last.top), 0, previewMax)
}
