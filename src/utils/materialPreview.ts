import type { PDFDocumentLoadingTask, PDFDocumentProxy } from 'pdfjs-dist'
import { materials, type Material, type MaterialSection } from '@/services/materials'
import { splitTextSections, textSectionsFromBlocks } from '@/utils/materialReading'
import MarkdownIt from 'markdown-it'

export type Block = { text?: string; heading?: boolean; image?: string; table?: string[][] }
export type Preview = {
  total: number
  blockCount?: () => number
  page?: (index: number) => Block[]
  text?: string
  pdf?: PDFDocumentProxy
  render?: (canvas: HTMLCanvasElement, index: number, zoom: number) => Promise<void>
  sections?: () => Promise<MaterialSection[]>
}
const md = new MarkdownIt({ html: false, breaks: true })
md.renderer.rules.image = () => '<em>〔外部图片已省略〕</em>'
md.renderer.rules.link_open = md.renderer.rules.link_close = () => ''
export const safeMarkdown = (text: string) => md.render(text)

type Files = Record<string, Uint8Array>
function unzip(data: Uint8Array, signal: AbortSignal) {
  return new Promise<Files>((resolve, reject) => {
    const w = new Worker(new URL('./office.worker.ts', import.meta.url), { type: 'module' })
    const done = () => {
      w.terminate()
      clearTimeout(timeout)
    }
    const timeout = setTimeout(() => {
      done()
      reject(Error('解压超时，请使用外部应用打开'))
    }, 15000)
    signal.addEventListener(
      'abort',
      () => {
        done()
        reject(Error('已取消'))
      },
      { once: true },
    )
    w.onmessage = (e) => {
      done()
      if (e.data.error) reject(Error(e.data.error))
      else resolve(e.data.files)
    }
    w.onerror = () => {
      done()
      reject(Error('无法解析 Office 文档'))
    }
    w.postMessage(data, [data.buffer])
  })
}
const nodes = (el: Document | Element, tag: string) =>
  Array.from(el.getElementsByTagNameNS('*', tag))
const attr = (el: Element, name: string) =>
  Array.from(el.attributes).find((a) => a.localName === name && a.prefix)?.value
const words = (el: Element) =>
  nodes(el, 't')
    .map((n) => n.textContent)
    .join('')
export function officePreview(files: Files, kind: string, signal: AbortSignal): Preview {
  const xml = (key: string) => {
    const bytes = files[key]
    if (!bytes || bytes.length > 12 * 1024 * 1024) throw Error('文档内容缺失或单页过大')
    const text = new TextDecoder().decode(bytes)
    if (/<!DOCTYPE/i.test(text)) throw Error('不支持该 XML 格式')
    const doc = new DOMParser().parseFromString(text, 'application/xml')
    if (doc.querySelector('parsererror')) throw Error('文档结构损坏')
    return doc
  }
  function links(key: string) {
    const prefix = key.slice(0, key.lastIndexOf('/') + 1)
    const target = prefix + '_rels/' + key.slice(prefix.length) + '.rels'
    const map = new Map<string, string>()
    if (files[target])
      for (const rel of nodes(xml(target), 'Relationship')) {
        const path = rel.getAttribute('Target') || ''
        if (rel.getAttribute('TargetMode') === 'External' || /[:\\]/.test(path)) continue
        const url = new URL(path, 'https://local.invalid/' + prefix)
        if (url.hostname === 'local.invalid')
          map.set(rel.getAttribute('Id') || '', decodeURIComponent(url.pathname.slice(1)))
      }
    return map
  }
  const docx = kind === 'docx'
  const keys: string[] = []
  if (docx) keys.push('word/document.xml')
  else {
    const key = 'ppt/presentation.xml'
    const mapping = links(key)
    for (const el of nodes(xml(key), 'sldId')) {
      const path = mapping.get(attr(el, 'id') || '')
      if (!path || !files[path]) throw Error('幻灯片关系不完整')
      keys.push(path)
    }
  }
  if (!keys.length) throw Error('没有可展示的内容')
  const urls = new Map<string, string>()
  signal.addEventListener('abort', () => urls.forEach((url) => URL.revokeObjectURL(url)), {
    once: true,
  })
  function page(index: number, withImages = true) {
    const key = keys[index - 1],
      doc = xml(key),
      mapping = links(key)
    const blocks: Block[] = []
    for (const el of doc.querySelectorAll('*')) {
      if (el.localName === 'tbl') {
        blocks.push({ table: nodes(el, 'tr').map((r) => nodes(r, 'tc').map(words)) })
      } else if (el.localName === 'p' && !el.closest('tbl')) {
        const text = words(el)
        if (text.trim())
          blocks.push({
            text,
            heading:
              /heading|title|标题/i.test(nodes(el, 'pStyle')[0]?.getAttribute('w:val') || '') ||
              (!docx && !blocks.length),
          })
      } else if (el.localName === 'blip' || el.localName === 'imagedata') {
        const path = mapping.get(attr(el, 'embed') || attr(el, 'id') || '') || ''
        const data = files[path]
        if (!data || !/\.(png|jpe?g|gif|webp|bmp)$/i.test(path)) {
          blocks.push({ text: '〔图片预览不可用〕' })
          continue
        }
        if (!withImages) {
          blocks.push({ text: '〔图片预览不可用〕' })
          continue
        }
        if (!urls.has(path))
          urls.set(
            path,
            URL.createObjectURL(
              new Blob([new Uint8Array(data)], {
                type: 'image/' + path.split('.').pop()!.replace(/^jpg$/i, 'jpeg'),
              }),
            ),
          )
        blocks.push({ image: urls.get(path) })
      }
    }
    if (!blocks.length) blocks.push({ text: '此页包含空白或复杂对象，请使用外部应用查看原件。' })
    return blocks
  }
  return {
    total: keys.length,
    blockCount: docx ? () => page(1, false).length : undefined,
    page: (index: number) => page(index),
    async sections() {
      signal.throwIfAborted()
      if (docx) return textSectionsFromBlocks(page(1, false), 'docx', 1)
      const sections: MaterialSection[] = []
      for (let index = 1; index <= keys.length && index <= 20_000; index++) {
        signal.throwIfAborted()
        sections.push(...textSectionsFromBlocks(page(index, false), 'pptx', index))
      }
      return sections
    },
  }
}
function pdfText(items: unknown[]): string {
  let output = ''
  for (const item of items) {
    if (!item || typeof item !== 'object' || !('str' in item)) continue
    const entry = item as { str?: string; hasEOL?: boolean }
    const piece = entry.str || ''
    if (piece) {
      if (output && /[A-Za-z0-9]$/.test(output) && /^[A-Za-z0-9]/.test(piece)) output += ' '
      output += piece
    }
    if (entry.hasEOL) output += '\n'
  }
  return output
    .replace(/[ \t]+\n/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
}

export async function preview(
  item: Material,
  temporary: boolean,
  signal: AbortSignal,
): Promise<Preview> {
  if (['txt', 'md'].includes(item.kind) && item.size > 8 * 1024 * 1024)
    throw Error('文本超过 8 MB 的阅读上限，可保留原件并用外部应用打开')
  const data = await materials.read(item, temporary, signal)
  if (item.kind === 'pdf') {
    const pdf = await import('pdfjs-dist/legacy/build/pdf.mjs')
    pdf.GlobalWorkerOptions.workerSrc = (
      await import('pdfjs-dist/legacy/build/pdf.worker.min.mjs?url')
    ).default
    signal.throwIfAborted()
    const assets = new URL(import.meta.env.DEV ? '/node_modules/pdfjs-dist/' : '/pdfjs/', document.baseURI)
    const task: PDFDocumentLoadingTask = pdf.getDocument({
      data,
      cMapUrl: assets.href + 'cmaps/',
      cMapPacked: true,
      standardFontDataUrl: assets.href + 'standard_fonts/',
      wasmUrl: assets.href + 'wasm/',
      iccUrl: assets.href + 'iccs/',
      useSystemFonts: true,
      disableAutoFetch: true,
    })
    signal.addEventListener('abort', () => void task.destroy(), { once: true })
    const doc = await task.promise.catch(() => {
      throw Error('PDF 已加密或损坏，请先解密或重新选择')
    })
    return {
      total: doc.numPages,
      pdf: doc,
      async render(canvas, index, zoom) {
        const page = await doc.getPage(index)
        const view = page.getViewport({ scale: 1 })
        const limit = zoom < 1 ? 280 : 2400
        const scale = Math.min(zoom * 1.5, limit / Math.max(view.width, view.height))
        const viewport = page.getViewport({ scale })
        canvas.width = viewport.width
        canvas.height = viewport.height
        await page.render({ canvas, viewport }).promise
      },
      async sections() {
        const sections: MaterialSection[] = []
        const total = Math.min(doc.numPages, 20_000)
        for (let index = 1; index <= total; index++) {
          signal.throwIfAborted()
          const page = await doc.getPage(index)
          const content = await page.getTextContent()
          const text = pdfText(content.items)
          const first = text.split('\n').find((line) => line.trim())
          sections.push({
            locator: `page:${index}`,
            title: (first || `第 ${index} 页`).trim().slice(0, 80),
            content: text,
          })
          page.cleanup()
        }
        return sections
      },
    }
  }
  if (['docx', 'pptx'].includes(item.kind))
    return officePreview(await unzip(data, signal), item.kind, signal)
  const text = new TextDecoder('utf8', { fatal: true }).decode(data)
  return {
    total: 1,
    text,
    async sections() {
      return splitTextSections(text, item.kind).map(({ locator, title, content }) => ({
        locator,
        title,
        content,
      }))
    },
  }
}
