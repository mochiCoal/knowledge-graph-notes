import { describe, expect, it } from 'vitest'
import { renderMarkdown } from '@/utils/markdown'
import { renderPreviewMarkdown } from '@/utils/markdownPreview'

function stripSourceLines(html: string): string {
  return html.replace(/ data-source-line="\d+"/g, '')
}

const SAMPLE = [
  '# 一级标题',
  '',
  '正文第一行',
  '正文第二行带 [外链](https://example.com) 与自动 https://foo.test 链接',
  '',
  '段落末尾制卡标签 #card',
  '',
  '#card/cloze',
  '',
  '- 列表甲',
  '  - 子列表乙',
  '',
  '> 引用块',
  '',
  '```ts',
  '// # 代码内标题',
  'const a = 1',
  '```',
  '',
  '| 列 A | 列 B |',
  '| --- | --- |',
  '| 1 | 2 |',
  '',
  '---',
  '',
].join('\n')

describe('renderPreviewMarkdown（E06 / E07，D8）', () => {
  it('去掉 data-source-line 后与 renderMarkdown 完全一致（卡片标签、外链属性、换行、代码与表格）', () => {
    const preview = renderPreviewMarkdown(SAMPLE)
    expect(stripSourceLines(preview)).toBe(renderMarkdown(SAMPLE))
    expect(preview).not.toContain('#card')
    expect(preview).toContain('target="_blank"')
    expect(preview).toContain('rel="noreferrer noopener"')
    expect(preview).toContain('<br>')
  })

  it('顶层块级元素带 0-based 起始源行 data-source-line，隐藏制卡段与嵌套项不产生多余顶层锚点', () => {
    const html = renderPreviewMarkdown([
      '# 标题', // line 0
      '',
      '第一段', // line 2
      '',
      '```ts', // line 4
      'const x = 1',
      '```',
      '',
      '| A |', // line 8
      '| - |',
      '| B |',
    ].join('\n'))

    expect(html).toContain('<h1 data-source-line="0">标题</h1>')
    expect(html).toContain('<p data-source-line="2">第一段</p>')
    expect(html).toContain('<pre data-source-line="4">')
    expect(html).toContain('<table data-source-line="8">')
    // 不重复打内部元素
    expect(html.match(/data-source-line=/g)?.length).toBe(4)
  })

  it('renderMarkdown 原输出不含 data-source-line，空字符串预览输出为空', () => {
    expect(renderMarkdown('# 标题\n\n正文')).toBe('<h1>标题</h1>\n<p>正文</p>\n')
    expect(renderPreviewMarkdown('')).toBe('')
  })
})
