import type { PDFDocumentProxy } from 'pdfjs-dist'

export interface LayoutHint {
  page: number
  line: number
  rank: number
  strong: boolean
}
interface Fragment {
  str: string
  hasEOL?: boolean
  transform?: number[]
  fontName?: string
  height?: number
}

// Index non-empty lines exactly as the archived text does. Send geometry hints only.
export function pageLayout(page: number, items: Array<Fragment | { type: string }>, width: number) {
  const lines: { line: number; x: number; y: number; size: number; font: string }[] = []
  let open = false
  const fonts = new Map<string, number>()
  for (const item of items) {
    if (!('str' in item)) continue
    if (!open && item.str.trim()) {
      const t = item.transform
      const size = item.height || Math.abs(t?.[3] || 0)
      const font = item.fontName || ''
      fonts.set(font, (fonts.get(font) || 0) + 1)
      lines.push({ line: lines.length, x: t?.[4] || 0, y: t?.[5] || 0, size, font })
      open = true
    }
    if (item.hasEOL) open = false
  }
  const sizes = lines.map((l) => l.size).sort((a, b) => a - b)
  const typical = sizes[Math.floor((sizes.length - 1) / 2)] || 0
  const right = (x: number) => Number(x >= width * 0.46)
  const columns =
    lines.filter((l) => right(l.x)).length >= 2 && lines.filter((l) => !right(l.x)).length >= 2
  if (columns) lines.sort((a, b) => right(a.x) - right(b.x) || b.y - a.y || a.line - b.line)
  return lines
    .map(({ line, y, size, font }, rank) => {
      const gap = rank ? lines[rank - 1].y - y : 0
      const strong =
        !!typical &&
        (size >= typical * 1.18 ||
          (!!font && fonts.get(font) === 1 && size >= typical && gap > typical * 2.5))
      return { page, line, rank, strong }
    })
    .filter((h) => h.strong || h.line !== h.rank)
}

export async function pdfLayout(
  pdf: PDFDocumentProxy,
  signal: AbortSignal,
  progress: (page: number) => void,
) {
  const hints: LayoutHint[] = []
  for (let page = 1; page <= Math.min(20000, pdf.numPages); page++) {
    signal.throwIfAborted()
    const p = await pdf.getPage(page)
    try {
      signal.throwIfAborted()
      const { items } = await p.getTextContent()
      signal.throwIfAborted()
      const next = pageLayout(page, items, p.getViewport({ scale: 1 }).width)
      if (hints.length + next.length > 100000) throw Error('版面特征超过 10 万项，请拆分文件')
      for (const hint of next) hints.push(hint)
      progress(page)
    } finally {
      p.cleanup()
    }
  }
  return hints
}
