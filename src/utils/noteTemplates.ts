import type { TextEditResult } from './markdownEditing'

export const templates = [
  { id: 'lecture', name: '课堂笔记', description: '记录概念、例题和课后疑问', headings: ['核心概念','课堂例题','疑问','课堂总结'] },
  { id: 'mistake', name: '错题复盘', description: '定位错误原因，再整理正确思路', headings: ['原题','错误原因','正确思路','举一反三'] },
  { id: 'programming', name: '编程笔记', description: '从问题描述到代码与复杂度', headings: ['问题描述','实现思路','实现代码','复杂度分析','注意事项'] },
  { id: 'experiment', name: '实验记录', description: '记录步骤和结果，分析实验现象', headings: ['实验目的','实验步骤','实验结果','结果分析'] },
  { id: 'exam', name: '考前复习', description: '归纳重点并安排自测', headings: ['重点知识','易错点','必背内容','自测'] },
] as const
export type NoteTemplateId = typeof templates[number]['id']

export function buildNoteTemplate(id: NoteTemplateId): TextEditResult {
  const template = templates.find(item => item.id === id)!
  const content = template.headings.map(text => '## ' + text + '\n\n').join('')
  const start = content.indexOf('\n') + 1
  return { content, selectionStart: start, selectionEnd: start }
}
