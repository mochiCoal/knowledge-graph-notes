import { it, expect } from 'vitest'
import { templates, buildNoteTemplate } from '../noteTemplates'
import { renderMarkdown } from '../markdown'

it('五个静态模板的章节、空行和首个光标位置', () => {
  const expected = [
    '核心概念 课堂例题 疑问 课堂总结','原题 错误原因 正确思路 举一反三',
    '问题描述 实现思路 实现代码 复杂度分析 注意事项','实验目的 实验步骤 实验结果 结果分析','重点知识 易错点 必背内容 自测',
  ]
  expect(templates.map(t => t.id)).toEqual(['lecture','mistake','programming','experiment','exam'])
  templates.forEach(({id}, i) => {
    const {content,selectionStart,selectionEnd} = buildNoteTemplate(id)
    expect(content).toBe(expected[i].split(' ').map(h => '## ' + h + '\n\n').join(''))
    expect(content[selectionStart]).toBe('\n')
    expect(selectionEnd).toBe(content.indexOf('\n') + 1)
    expect(renderMarkdown(content)).toContain('<h2')
  })
})
