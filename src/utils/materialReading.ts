import { materials, type Material, type MaterialSection } from '@/services/materials'
import type { Preview } from '@/utils/materialPreview'

export type LocatorTag = 'page' | 'slide' | 'block' | 'offset'

export interface TextSection extends MaterialSection {
  offset: number
  end: number
}

export const MAX_SECTION_CHARS = 16_000
export const MIN_ZOOM = 0.5
export const MAX_ZOOM = 3

export function locatorTag(kind: string): LocatorTag {
  if (kind === 'pdf') return 'page'
  if (kind === 'pptx') return 'slide'
  if (kind === 'docx') return 'block'
  return 'offset'
}

export function parseLocator(locator: string | null | undefined) {
  if (!locator) return null
  const index = locator.indexOf(':')
  if (index <= 0 || index !== locator.lastIndexOf(':')) return null
  const tag = locator.slice(0, index)
  const raw = locator.slice(index + 1)
  if (!/^(0|[1-9]\d{0,9})$/.test(raw)) return null
  if (!['page', 'slide', 'block', 'offset'].includes(tag)) return null
  const value = Number(raw)
  if ((tag === 'page' || tag === 'slide') && (value < 1 || value > 2_000_000)) return null
  if (value > 20_000_000) return null
  return { tag: tag as LocatorTag, value }
}

export function formatLocator(kind: string, value: number): string {
  const tag = locatorTag(kind)
  const bounded =
    tag === 'page' || tag === 'slide'
      ? Math.max(1, Math.min(2_000_000, Math.trunc(value) || 1))
      : Math.max(0, Math.min(20_000_000, Math.trunc(value) || 0))
  return `${tag}:${bounded}`
}

export function validLocator(kind: string, locator: string | null | undefined): locator is string {
  const parsed = parseLocator(locator)
  return !!parsed && parsed.tag === locatorTag(kind)
}

export function locatorLabel(kind: string, locator: string): string {
  const parsed = parseLocator(locator)
  if (!parsed || parsed.tag !== locatorTag(kind)) return '文档位置'
  if (kind === 'pdf') return `第 ${parsed.value} 页`
  if (kind === 'pptx') return `第 ${parsed.value} 张`
  if (kind === 'docx') return `第 ${parsed.value + 1} 段`
  return `文本第 ${parsed.value} 字`
}

export function clampZoom(value: number): number {
  if (!Number.isFinite(value)) return 1
  return Math.round(Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, value)) * 100) / 100
}

export function stepZoom(current: number, delta: number): number {
  return clampZoom(current + delta)
}

const PLACEHOLDER = /^〔(?:图片预览不可用|外部图片已省略)〕$/
const MAX_OUTLINE_ENTRIES = 5000

function splitLong(section: TextSection): TextSection[] {
  if (section.content.length <= MAX_SECTION_CHARS) return [section]
  const pieces: TextSection[] = []
  let start = 0
  while (start < section.content.length) {
    let end = Math.min(section.content.length, start + MAX_SECTION_CHARS)
    if (end < section.content.length) {
      const newline = section.content.lastIndexOf('\n', end)
      if (newline > start + MAX_SECTION_CHARS / 2) end = newline + 1
      const code = section.content.charCodeAt(end - 1)
      if (code >= 0xd800 && code <= 0xdbff && end < section.content.length) end--
    }
    const raw = section.content.slice(start, end)
    const trimmed = raw.trim()
    if (trimmed) {
      const lead = raw.length - raw.trimStart().length
      const offset = section.offset + start + lead
      pieces.push({
        locator: `offset:${offset}`,
        offset,
        end: offset + trimmed.length,
        title: pieces.length ? `${section.title}（续）` : section.title,
        content: trimmed,
      })
    }
    if (end <= start) start++
    else start = end
  }
  return pieces.length ? pieces : [section]
}

export function splitTextSections(text: string, kind = 'md'): TextSection[] {
  if (!text) return []
  const markdown = kind === 'md'
  const sections: TextSection[] = []
  let start = -1
  let end = -1
  let inFence = false
  const flush = () => {
    if (start < 0) return
    const raw = text.slice(start, end)
    const trimmed = raw.trim()
    if (trimmed) {
      const lead = raw.length - raw.trimStart().length
      const offset = start + lead
      const firstLine = trimmed.split('\n', 1)[0].trim()
      const heading = markdown ? firstLine.replace(/^#{1,6}\s+/, '').trim() : ''
      const title = (heading || firstLine).slice(0, 80)
      sections.push({
        locator: `offset:${offset}`,
        offset,
        end: offset + trimmed.length,
        title,
        content: trimmed,
      })
    }
    start = -1
    end = -1
  }
  let pos = 0
  while (pos <= text.length) {
    const newline = text.indexOf('\n', pos)
    const lineEnd = newline < 0 ? text.length : newline
    const line = text.slice(pos, lineEnd)
    const next = newline < 0 ? text.length + 1 : newline + 1
    const trimmed = line.trim()
    if (markdown && /^(```|~~~)/.test(trimmed)) {
      if (!inFence && start >= 0) flush()
      inFence = !inFence
      if (start < 0) start = pos
      end = lineEnd
    } else if (!inFence && !trimmed) {
      flush()
    } else {
      const heading = markdown && !inFence && /^#{1,6}\s+/.test(trimmed)
      if (heading) flush()
      if (start < 0) {
        const lead = line.length - line.trimStart().length
        start = pos + lead
      }
      end = lineEnd
    }
    if (newline < 0) break
    pos = next
  }
  flush()
  return sections.flatMap(splitLong)
}

export function outlineTitle(kind: string, locator: string): string {
  return locatorLabel(kind, locator)
}

export interface OutlineEntry {
  locator: string
  title: string
}

export function buildOutline(
  kind: string,
  total: number,
  sections: MaterialSection[],
  text = '',
): OutlineEntry[] {
  const entries: OutlineEntry[] = []
  const seen = new Set<string>()
  for (const section of sections) {
    if (!validLocator(kind, section.locator) || seen.has(section.locator)) continue
    seen.add(section.locator)
    const title = section.title.trim().slice(0, 80) || outlineTitle(kind, section.locator)
    entries.push({ locator: section.locator, title })
    if (entries.length >= MAX_OUTLINE_ENTRIES) return entries
  }
  if (!entries.length && (kind === 'md' || kind === 'txt') && text) {
    return splitTextSections(text, kind)
      .slice(0, MAX_OUTLINE_ENTRIES)
      .map((section) => ({ locator: section.locator, title: section.title }))
  }
  if (!entries.length && (kind === 'pdf' || kind === 'pptx')) {
    const count = Math.min(Math.max(0, total), MAX_OUTLINE_ENTRIES)
    for (let index = 1; index <= count; index++) {
      const locator = formatLocator(kind, index)
      entries.push({ locator, title: locatorLabel(kind, locator) })
    }
  }
  return entries
}

export function stripPlaceholder(text: string | undefined): string {
  if (!text) return ''
  const trimmed = text.trim()
  if (!trimmed || PLACEHOLDER.test(trimmed) || trimmed.startsWith('此页包含空白或复杂对象')) return ''
  return trimmed
}

export function textSectionsFromBlocks(
  blocks: { text?: string; heading?: boolean; table?: string[][] }[],
  kind: 'docx' | 'pptx',
  pageNumber: number,
): MaterialSection[] {
  const sections: MaterialSection[] = []
  let heading = ''
  blocks.forEach((block, index) => {
    let content = ''
    if (block.table) {
      content = block.table.map((row) => row.map((cell) => cell.trim()).join('\t')).join('\n')
    } else {
      content = stripPlaceholder(block.text)
    }
    if (!content) return
    if (block.heading && content.length <= 120) heading = content
    const title =
      block.heading && content.length <= 120
        ? content.slice(0, 80)
        : (heading || content.split('\n', 1)[0]).slice(0, 80)
    const locator =
      kind === 'pptx' ? formatLocator('pptx', pageNumber) : formatLocator('docx', index)
    sections.push({ locator, title, content })
  })
  if (kind === 'pptx' && !sections.length) {
    return [
      {
        locator: formatLocator('pptx', pageNumber),
        title: locatorLabel('pptx', formatLocator('pptx', pageNumber)),
        content: '',
      },
    ]
  }
  return sections
}

export function toIndexSections(sections: MaterialSection[]): MaterialSection[] {
  const result: MaterialSection[] = []
  for (const section of sections) {
    const content = section.content.trim()
    if (!content) continue
    for (let start = 0; start < content.length;) {
      if (result.length >= 20_000) throw Error('超过 20000 段，未替换旧索引，请拆分文件')
      let end = Math.min(start + 120_000, content.length)
      if (end < content.length && /[\uD800-\uDBFF]/.test(content[end - 1])) end--
      result.push({ locator: section.locator, title: section.title.trim().slice(0, 120), content: content.slice(start, end) })
      start = end
    }
  }
  return result
}

export function writeMaterialIndex(item: Material, model: Preview, raw: MaterialSection[]) {
  const sections = toIndexSections(raw)
  const paged = item.kind === 'pdf' || item.kind === 'pptx'
  const total = paged ? model.total : model.blockCount?.() ?? model.text?.length ?? raw.length
  const visited = paged ? Math.min(20_000, total) : total
  return materials.indexSections(item.id, sections, { digest: item.digest, total, visited })
}

export async function rebuildMaterialIndex(item: Material, signal: AbortSignal): Promise<number> {
  const { preview } = await import('@/utils/materialPreview')
  const model = await preview(item, false, signal)
  if (!model.sections) throw Error('当前资料无法提取文字')
  const raw = await model.sections()
  signal.throwIfAborted()
  return writeMaterialIndex(item, model, raw)
}

export function nearestElementByAttr(
  container: HTMLElement | undefined,
  attr: 'offset' | 'block',
  top: number,
): string | null {
  if (!container) return null
  let best: { value: number; distance: number } | null = null
  for (const el of container.querySelectorAll<HTMLElement>(`[data-${attr}]`)) {
    const value = Number(el.dataset[attr])
    if (!Number.isFinite(value)) continue
    const rect = el.getBoundingClientRect()
    const rootRect = container.getBoundingClientRect()
    const relative = rect.top - rootRect.top
    const distance = Math.abs(relative - top)
    if (relative <= top + 24 && (!best || distance < best.distance)) {
      best = { value, distance }
    }
  }
  return best ? `${attr}:${best.value}` : null
}

export interface MaterialReference {
  raw: string
  materialId: string
  locator: string | null
}

export function materialReference(materialId: string, locator?: string | null): string {
  const id = materialId.trim()
  const loc = locator?.trim()
  return loc ? `material://${id}#${loc}` : `material://${id}`
}

export function parseMaterialReference(
  reference: string | null | undefined,
): MaterialReference | null {
  const raw = reference?.trim()
  if (!raw || !raw.startsWith('material://')) return null
  const rest = raw.slice('material://'.length)
  const hash = rest.indexOf('#')
  const id = (hash < 0 ? rest : rest.slice(0, hash)).trim()
  if (!id || /[\s/?]/.test(id)) return null
  const locRaw = hash < 0 ? '' : rest.slice(hash + 1).trim()
  if (hash >= 0 && !locRaw) return null
  return { raw, materialId: id, locator: locRaw || null }
}

export function extractMaterialReferences(markdown: string | null | undefined): string[] {
  if (!markdown) return []
  const seen = new Set<string>()
  const result: string[] = []
  const pattern = /\]\((material:\/\/[A-Za-z0-9_-]+(?:#[a-z]+:[0-9]+)?)\)/g
  for (const match of markdown.matchAll(pattern)) {
    const raw = match[1]
    if (!seen.has(raw)) {
      seen.add(raw)
      result.push(raw)
    }
  }
  return result
}

export function materialRangeLabel(
  kind: string,
  locator?: string | null,
  endLocator?: string | null,
): string {
  if (!validLocator(kind, locator)) return ''
  const start = locatorLabel(kind, locator)
  if (endLocator && endLocator !== locator && validLocator(kind, endLocator)) {
    return `${start} – ${locatorLabel(kind, endLocator)}`
  }
  return start
}

const escapeLinkText = (text: string) => text.replace(/([\[\]])/g, '\\$1')

export function materialSourceMarkdown(
  material: Pick<Material, 'id' | 'name' | 'kind'>,
  locator?: string | null,
  endLocator?: string | null,
): string {
  const range = materialRangeLabel(material.kind, locator, endLocator)
  const name = escapeLinkText(material.name || '资料')
  const suffix = range ? `（${range}）` : ''
  return `[来源：${name}${suffix}](${materialReference(material.id, locator)})`
}

export interface MaterialChapter {
  key: string
  title: string
  locator: string
  endLocator: string
  markdown: string
}

const headingText = (content: string) =>
  content
    .split('\n', 1)[0]
    .trim()
    .replace(/^#{1,6}\s+/, '')
    .trim()

export function buildMaterialChapters(kind: string, sections: MaterialSection[]): MaterialChapter[] {
  const usable = sections.filter(
    (section) => validLocator(kind, section.locator) && section.content.trim().length > 0,
  )
  if (!usable.length) return []
  const endOf = (section: MaterialSection, index: number) => {
    const withOffset = section as MaterialSection & { offset?: number; end?: number }
    if (typeof withOffset.end === 'number' && Number.isFinite(withOffset.end)) {
      return formatLocator(kind, withOffset.end)
    }
    const parsed = parseLocator(section.locator)
    const value = parsed ? parsed.value : index + 1
    if (kind === 'pdf' || kind === 'pptx' || kind === 'docx') return section.locator
    return formatLocator(kind, value + section.content.length)
  }
  const chapters: MaterialChapter[] = []
  if (kind === 'md') {
    for (let index = 0; index < usable.length; index++) {
      const section = usable[index]
      const startsHeading = /^#{1,6}\s+/.test(section.content.trimStart())
      if (startsHeading) {
        const title = headingText(section.content).slice(0, 120) || locatorLabel(kind, section.locator)
        chapters.push({
          key: `chapter-${index}`,
          title,
          locator: section.locator,
          endLocator: endOf(section, index),
          markdown: section.content.trim(),
        })
      } else if (chapters.length) {
        const last = chapters[chapters.length - 1]
        last.markdown += `\n\n${section.content.trim()}`
        last.endLocator = endOf(section, index)
      } else {
        chapters.push({
          key: `chapter-${index}`,
          title: '开篇',
          locator: section.locator,
          endLocator: endOf(section, index),
          markdown: section.content.trim(),
        })
      }
    }
    return chapters
  }
  if (kind === 'txt') {
    const first = usable[0]
    const last = usable[usable.length - 1]
    return [
      {
        key: 'chapter-0',
        title: '全文',
        locator: first.locator,
        endLocator: endOf(last, usable.length - 1),
        markdown: usable.map((section) => section.content.trim()).join('\n\n'),
      },
    ]
  }
  const groupByLocator = kind === 'pptx' || kind === 'pdf'
  let current: MaterialChapter | null = null
  let currentKey = ''
  for (let index = 0; index < usable.length; index++) {
    const section = usable[index]
    const heading = section.title.trim().slice(0, 120) || locatorLabel(kind, section.locator)
    const key = groupByLocator ? section.locator : heading
    if (!current || key !== currentKey) {
      current = {
        key: `chapter-${chapters.length}`,
        title: heading,
        locator: section.locator,
        endLocator: endOf(section, index),
        markdown: `## ${heading}

${section.content.trim()}`,
      }
      chapters.push(current)
      currentKey = key
    } else {
      current.markdown += `

${section.content.trim()}`
      current.endLocator = endOf(section, index)
    }
  }
  return chapters
}
