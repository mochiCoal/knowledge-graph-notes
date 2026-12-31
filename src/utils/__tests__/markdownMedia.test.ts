import { afterEach, expect, it, vi } from 'vitest'
import { renderMarkdown, renderStudyMarkdown } from '../markdown'
import { renderPreviewMarkdown } from '../markdownPreview'
import { buildSelectionCardPlan } from '../review'
import { insertFormula } from '../markdownEditing'
import { extractMarkdownOutline } from '../markdownOutline'

afterEach(() => vi.unstubAllGlobals())

it('笔记与卡片的图片、行内公式和多行公式共用同一套渲染规则', () => {
  const filename = 'a'.repeat(64) + '.png'
  const convertFileSrc = vi.fn(() => 'http://noteimage.localhost/' + filename)
  vi.stubGlobal('isTauri', true)
  vi.stubGlobal('window', { __TAURI_INTERNALS__: { convertFileSrc } })
  const text = '![图](attachments/' + filename + ')\n质量为$m$，能量为 $E=mc^2$。\n\n$$\n\\frac{1}{x^{2}}\n$$'
  const html = renderMarkdown(text)
  expect(html).toContain('<img src="http://noteimage.localhost/' + filename + '" alt="图"')
  expect(convertFileSrc).toHaveBeenCalledWith(filename, 'noteimage')
  expect(html.match(/class="katex"/g)).toHaveLength(3)
  expect(html).toContain('class="katex-display"')
  expect(html).toContain('class="mfrac"')
  const preview = renderPreviewMarkdown(text)
  expect(preview).toContain('<div data-source-line="3">')
  expect(preview.replace(/ data-source-line="\d+"/g, '')).toBe(html)
  expect(renderMarkdown('![外链](https://example.com/p.png)')).toContain('src="https://example.com/p.png"')
  expect(renderStudyMarkdown(text)).not.toContain('<img')
})

it('选区挖空保留公式内的嵌套括号，卡片答案和带制卡标记的段落均可显示公式', () => {
  const formula = '$\\frac{{a}}{b^{2}}$'
  const content = '结果是' + formula + '。'
  const plan = buildSelectionCardPlan({ content, selectionStart: 3, selectionEnd: content.length - 1, kind: 'cloze' })
  expect(plan.cardParagraph).toBe('结果是{{c1::' + formula + '}}。 #card/cloze')
  expect(renderMarkdown('结果是**' + formula + '**。')).toContain('class="mfrac"')
  const html = renderMarkdown('面积 :: $$\\pi r^2$$ #card')
  expect(html).toContain('class="katex-display"')
  expect(html).not.toContain('#card')
  expect(extractMarkdownOutline('# $x^2$ 公式')[0].text).toBe('x^2 公式')
})

it('代码、转义美元符、价格与未闭合的公式按原文显示，错误命令无法注入 HTML', () => {
  const plain = ['CODE', '    $$a$$', '\\$x\\$', '$5 和 $10', '$x 未结束', '$$\nx'].join('\n\n')
  expect(renderMarkdown(plain.replace('CODE', String.fromCharCode(96) + '$x$' + String.fromCharCode(96)))).not.toContain('katex')
  const html = renderMarkdown('$\\bad{<script>}$ $\\href{javascript:alert(1)}{x}$ 正文')
  expect(html).not.toContain('<script>')
  expect(html).not.toContain('href="javascript:')
  expect(html).toContain('正文')
})

it('选择文字可直接包裹为公式，空选区选中示例，独立公式另起一行', () => {
  expect(insertFormula('前x^2后', 1, 4, false)).toEqual({ content: '前$x^2$后', selectionStart: 2, selectionEnd: 5 })
  const block = insertFormula('前后', 1, 1, true)!
  expect(block.content).toBe('前\n$$\nE=mc^2\n$$\n后')
  expect(block.content.slice(block.selectionStart, block.selectionEnd)).toBe('E=mc^2')
  expect(insertFormula('a\nb', 0, 3, false)).toBeNull()
  expect(insertFormula('~~~\na\n~~~', 4, 5, true)).toBeNull()
})
