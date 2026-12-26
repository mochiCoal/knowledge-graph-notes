import type { PDFDocumentProxy } from 'pdfjs-dist'
import { formatLocator } from './materialReading'

export interface PdfChapter {
  title: string
  page: number
  depth: number
}

export function chapterIndexAt(chapters: PdfChapter[], page: number): number {
  let active = -1
  for (const [index, entry] of chapters.entries()) {
    if (entry.page > page) continue
    if (active < 0 || entry.page >= chapters[active].page) active = index
  }
  return active
}

type OutlineNode = Awaited<ReturnType<PDFDocumentProxy['getOutline']>>[number]

export async function pdfChapters(
  pdf: Pick<PDFDocumentProxy, 'getOutline' | 'getDestination' | 'getPageIndex' | 'numPages'>,
  signal: AbortSignal,
): Promise<PdfChapter[]> {
  const nodes = await pdf.getOutline()
  if (!nodes?.length) return []
  const stack = nodes.map(node => ({ node, depth: 0 })).reverse()
  const chapters: PdfChapter[] = []
  while (stack.length && chapters.length < 5000) {
    signal.throwIfAborted()
    const { node, depth } = stack.pop()!
    const children: OutlineNode[] = node.items || []
    for (let i = children.length - 1; i >= 0; i--) {
      stack.push({ node: children[i], depth: depth + 1 })
    }
    if (!node.dest || !node.title?.trim()) continue
    try {
      const dest = typeof node.dest === 'string' ? await pdf.getDestination(node.dest) : node.dest
      const ref = dest?.[0]
      const index = typeof ref === 'object' && ref ? await pdf.getPageIndex(ref) : ref
      if (Number.isInteger(index) && index >= 0 && index < pdf.numPages) {
        chapters.push({ title: node.title.trim(), page: index + 1, depth })
      }
    } catch {
      // Some PDFs contain dangling destinations. Keep the other entries.
    }
  }
  return chapters
}

export function pdfSelectionRange(start: number, end: number, total: number) {
  if (!Number.isInteger(start) || !Number.isInteger(end) || start < 1 || end < start || end > total) {
    return null
  }
  return {
    locator: formatLocator('pdf', start),
    endLocator: end === start ? null : formatLocator('pdf', end),
  }
}

export type PdfScaleMode = 'page-fit' | 'page-width' | 'custom'

export function initialPdfMode(savedMode: string | null, zoom?: number): PdfScaleMode {
  if (zoom === undefined) return 'page-width'
  if (savedMode === 'page-fit' || savedMode === 'page-width' || savedMode === 'custom') return savedMode
  // In the previous canvas viewer 1 was the default fit-to-width value.
  return zoom === 1 ? 'page-width' : 'custom'
}
