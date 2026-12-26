import type { MaterialSection } from '@/services/materials'
import type { StructureDraft } from '@/services/materialStudy'

export function recommendCourse(name: string, sections: MaterialSection[], courses: { id: string; name: string }[]) {
  const stem = name.replace(/\.[^.]+$/, '').trim()
  const sample = sections.slice(0, 12).map(s => s.content.slice(0, 300)).join('\n')
  const simple = (value: string) => value.replace(/\s+/g, '').toLowerCase()
  const file = simple(stem)
  const body = simple(sample)
  const best = courses.map(c => {
    const key = simple(c.name)
    const score = !key ? 0 : file === key ? 4 : file.includes(key) ? 3 : body.startsWith(key) ? 2 : body.includes(key) ? 1 : 0
    return { ...c, score }
  }).filter(c => c.score).sort((a,b) => b.score - a.score || b.name.length - a.name.length)[0]
  const heading = sample.match(/^#\s+([^\n]+)/m)?.[1] || stem
  const description = sample.replace(/^#+\s*/gm, '').replace(/\s+/g, ' ').trim().slice(0, 220)
  return { existing: best, name: heading.slice(0, 60), description }
}

export type DraftRow = {
  title: string
  parent: number | null
  merge: string
  selected: boolean
  locator: string
}

export function extractStructure(sections: MaterialSection[]): DraftRow[] {
  const rows: DraftRow[] = []
  const stack: { level: number; index: number }[] = []
  const seen = new Set<string>()
  for (const section of sections) {
    if (rows.length >= 100) break
    const line = section.content.trim().split('\n', 1)[0]
    if (!line || line.startsWith('```') || line.startsWith('~~~')) continue
    const md = line.match(/^(#{1,6})\s+(.+)/)
    const number = line.match(/^(\d+(?:\.\d+)*)(?:[、. ]+|(?=[\u3400-\u9fff]))(.+)/)
    const cn = line.match(/^第[一二三四五六七八九十百零\d]+([章节篇])\s*(.+)/)
    const title = (md?.[2] || cn?.[2] || number?.[2] || section.title || line)
      .split(/[。；！？]/, 1)[0].trim().slice(0, 80)
    if (!title || seen.has(title.toLowerCase())) continue
    seen.add(title.toLowerCase())
    const level = md?.[1].length ?? (cn ? (cn[1] === '节' ? 2 : 1) : number ? number[1].split('.').length : 1)
    const heading = !!(md || cn || number)
    if (heading) while (stack.length && stack[stack.length - 1].level >= level) stack.pop()
    rows.push({
      title, parent: stack[stack.length - 1]?.index ?? null, selected: heading || line.length <= 48,
      merge: '', locator: section.locator,
    })
    if (heading) stack.push({ level, index: rows.length - 1 })
  }
  return rows
}

// 取消父节点时，将其被选中的子节点提升到最近仍选中的祖先。
export function selectedNodes(rows: DraftRow[]): StructureDraft['nodes'] {
  const result: StructureDraft['nodes'] = []
  const mapped: (number | null)[] = []
  for (const row of rows) {
    const parent = row.parent === null ? null : mapped[row.parent] ?? null
    mapped.push(row.selected ? result.length : parent)
    if (row.selected) result.push({ title: row.title.trim(), locator: row.locator, merge: row.merge || null, parent })
  }
  return result
}
