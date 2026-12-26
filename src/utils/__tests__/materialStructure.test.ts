import { expect, it } from 'vitest'
import { extractStructure, recommendCourse, selectedNodes } from '../materialStructure'
import { splitTextSections } from '../materialReading'

const sections = splitTextSections('# 数据结构\n课程概述\n## 树\n### 二叉树\n## 图\n## 树')

it('优先推荐文件名精确匹配的已有课程，空库时生成可编辑简介', () => {
  const courses = [{ id: 'a', name: '数据' }, { id: 'b', name: '数据结构' }]
  expect(recommendCourse('数据结构.md', sections, courses).existing?.id).toBe('b')
  expect(recommendCourse('讲义.md', sections, courses).existing?.id).toBe('b')
  const suggestion = recommendCourse('讲义.md', sections, [])
  expect(suggestion.existing).toBeUndefined()
  expect(suggestion.name).toBe('数据结构')
  expect(suggestion.description).toContain('课程概述')
})

it('按标题生成无重复的父子结构并保留来源', () => {
  const rows = extractStructure(sections)
  expect(rows.map(row => row.title)).toEqual(['数据结构', '树', '二叉树', '图'])
  expect(rows.map(row => row.parent)).toEqual([null, 0, 1, 0])
  expect(rows[2].locator).toBe(sections[2].locator)
})

it('取消中间层后子项上移，编辑和手选合并反映在确认参数中', () => {
  const rows = extractStructure(sections)
  rows[1].selected = false
  rows[0].merge = 'point'
  rows[2].title = ' 二叉查找树 '
  const nodes = selectedNodes(rows)
  expect(nodes.map(n => n.parent)).toEqual([null, 0, 0])
  expect(nodes[0].merge).toBe('point')
  expect(nodes[1].title).toBe('二叉查找树')
  expect(selectedNodes(rows.map(r => ({ ...r, selected: false })))).toEqual([])
})

it('排除空页并解析编号和中文章节目次', () => {
  const rows = extractStructure(['', '第一章 线性表', '第一节 顺序表', '2. 图', '2.1 邻接表'].map((content, i) =>
    ({ locator: 'page:' + (i+1), content, title: content })))
  expect(rows.map(r => [r.title, r.parent])).toEqual([['线性表', null], ['顺序表', 0], ['图', null], ['邻接表', 2]])
})
