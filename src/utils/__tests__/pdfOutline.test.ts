import { describe, expect, it } from 'vitest'
import type { Entry, Version } from '@/services/pdfOutline'
import {
  visibleTree,
  activeIndex,
  editTree,
  checkVersion,
  changeSummary,
  partial,
} from '../pdfOutline'

function data(): Version {
  const entries: Entry[] = ['章一', '学习', '例题', '习题', '章二'].map((title, i) => ({
    title,
    page: [2, 3, 3, 3, 7][i],
    depth: [0, 1, 2, 1, 0][i],
    id: String(i),
    edited: false,
    reviewed: true,
    origin: 'text',
  }))
  return { entries, levels: 3, coverage: { visited: 9, missing: [], ocr: [], gaps: [] } }
}
describe('PDF navigation', () => {
  it('preserves ancestor paths without modifying collapsed branches', () => {
    const { entries } = data(),
      fold = new Set([0, 1])
    expect(visibleTree(entries, fold, '', 2)).toEqual({ current: 0, indices: [0, 4] })
    expect(visibleTree(entries, fold, '例', 2)).toEqual({ current: 2, indices: [0, 1, 2] })
    expect(visibleTree(entries, fold, '', 2).indices).toEqual([0, 4])
    expect(activeIndex(entries, 1, -1)).toBe(-1)
    expect(activeIndex(entries, 3, 1)).toBe(1)
    expect(activeIndex(entries, 3, -1)).toBe(3)
    expect(activeIndex(entries, 9, 1)).toBe(4)
  })
  it('searches the final item of 5000', () => {
    const v = data()
    v.entries = Array.from({ length: 5000 }, (_, i) => ({
      ...v.entries[0],
      id: String(i),
      title: '章节 ' + (i + 1),
    }))
    expect(checkVersion(v, 10)).toBe('')
    expect(visibleTree(v.entries, new Set(), '章节 5000', 0).indices).toEqual([4999])
    editTree(v, 0, 'sibling', 1)
    expect(v.entries).toHaveLength(5000)
    v.entries.push(v.entries[0])
    expect(checkVersion(v, 10)).toContain('5000')
  })
})
describe('manual changes', () => {
  it('adds and moves branches, promotes children or removes a whole branch', () => {
    const v = data()
    expect(editTree(v, 1, 'sibling', 3)).toBe(3)
    const e = v.entries[3]
    expect(e.origin).toBe('manual')
    expect(checkVersion(v, 10)).toContain('标题')
    e.title = '新小节'
    editTree(v, 3, 'demote', 3)
    expect(e.depth).toBe(2)
    editTree(v, 3, 'promote', 3)
    expect(e.depth).toBe(1)
    editTree(v, 1, 'remove', 3)
    expect(v.entries[1].depth).toBe(1)
    expect(v.entries[1].edited).toBe(true)
    editTree(v, 0, 'branch', 3)
    expect(v.entries).toHaveLength(1)
    expect(editTree(v, 0, 'child', 8)).toBe(1)
    expect(v.entries[1].depth).toBe(1)
  })
  it('rejects invalid text, order, bounds, depth and source', () => {
    for (const patch of [
      { title: ' ' },
      { title: 'x'.repeat(201) },
      { title: 'bad\ntext' },
      { page: 1 },
      { page: 10 },
      { page: 3.5 },
      { depth: 2 },
      { depth: 3 },
      { id: '0' },
      { origin: 'manual' },
    ]) {
      const v = data()
      Object.assign(v.entries[1], patch)
      expect(checkVersion(v, 9)).not.toBe('')
    }
    const v = data()
    const old = data()
    old.entries[0].edited = true
    v.entries[0].title = '更名'
    expect(changeSummary(old.entries, v.entries)).toEqual({ manual: 1, removed: 1, added: 1 })
    expect(partial(v, 9)).toBe(false)
    v.coverage.missing = [[2, 3]]
    expect(partial(v, 9)).toBe(true)
  })
})
