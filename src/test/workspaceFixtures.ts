import type { KnowledgePoint, Note } from '@/types'

const time = '2026-12-20T01:00:00Z'
export const createC = '18c842fb-f9ba-4093-a2d1-4cc8226fc072'
export const workspacePoints: KnowledgePoint[] = [
  ['parent', 'course', '查找', null],
  ['P', 'course', '二分查找', 'parent'],
  ['Q', 'course', '排序', null],
  ['R', 'other', '二分查找', null],
].map(([id, course_id, title, parent_id]) => ({
  id: id!, course_id: course_id!, title: title!, parent_id,
  description: '', created_at: time, updated_at: time,
}))

export const workspaceSample = [
  '## 二分查找 🔍', '', '闭区间的左右端点都可能是答案。', '',
  '- [x] 手算边界', '- [ ] 补充反例', '',
  '闭区间何时停止查找？ :: 左指针大于右指针时 #card', '',
  '闭区间的比较条件是 {{c1::小于等于}}。 #card/cloze', '',
  '```text', '# 这里是代码', '1. 不应改成列表', '```', '',
  '| 列一 | 列二 |', '| --- | --- |', '| 左 | 右 |', '',
  '[讲义](material://fixture?page=2)', '',
].join('\n')

export function workspaceNote(id: string, content = workspaceSample): Note {
  return { id, title: id === 'A' ? '课堂笔记' : '错题复盘', content,
    knowledge_point_id: id === 'D' ? 'R' : 'P', created_at: time,
    updated_at: id === 'A' ? time : '2026-12-21T02:00:00Z' }
}

export function workspaceLongText(length: number) {
  const part = workspaceSample + '长行'.repeat(250) + '\n\n'
  return part.repeat(Math.ceil(length / part.length)).slice(0, length)
}

export const hundredTitles = Array.from({ length: 100 }, (_, index) =>
  ({ id: 'article-' + index, title: '课堂笔记' }))
