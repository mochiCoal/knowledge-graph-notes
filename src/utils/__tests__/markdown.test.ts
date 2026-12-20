import { describe, expect, it } from 'vitest'

import { renderMarkdown } from '@/utils/markdown'

describe('renderMarkdown', () => {
  it('渲染常见 Markdown 语法', () => {
    const html = renderMarkdown('# 标题\n\n**重点** 与 `代码`')
    expect(html).toContain('<h1>标题</h1>')
    expect(html).toContain('<strong>重点</strong>')
    expect(html).toContain('<code>代码</code>')
  })

  it('禁用内联 HTML，脚本与事件属性按文本转义（防 XSS）', () => {
    const script = renderMarkdown('<script>alert(1)</script>')
    expect(script).not.toContain('<script>')
    expect(script).toContain('&lt;script&gt;')

    const image = renderMarkdown('<img src=x onerror=alert(1)>')
    expect(image).not.toContain('<img')
    expect(image).toContain('&lt;img')
  })

  it('链接在新窗口打开并附带安全 rel', () => {
    const html = renderMarkdown('[示例](https://example.com)')
    expect(html).toContain('target="_blank"')
    expect(html).toContain('rel="noreferrer noopener"')
    expect(html).toContain('href="https://example.com"')
  })

  it('单个换行渲染为换行，空输入返回空串', () => {
    expect(renderMarkdown('第一行\n第二行')).toContain('<br')
    expect(renderMarkdown('')).toBe('')
  })

  it('预览隐藏顶层段落末尾的问答卡与挖空卡标签，保留卡片内容', () => {
    const basic = renderMarkdown('问题 :: **答案** #card')
    expect(basic).toContain('问题 :: <strong>答案</strong>')
    expect(basic).not.toContain('#card')

    const cloze = renderMarkdown('填空 {{c1::答案}} #card/cloze')
    expect(cloze).toContain('填空 {{c1::答案}}')
    expect(cloze).not.toContain('#card/cloze')

    expect(renderMarkdown('#card')).not.toContain('#card')
  })

  it('不隐藏代码、非顶层容器、段中及非独立边界的 #card 文本', () => {
    expect(renderMarkdown('写法 `#card` 示例')).toContain('<code>#card</code>')
    expect(renderMarkdown('```\n问题 :: 答案 #card\n```')).toContain('问题 :: 答案 #card')
    expect(renderMarkdown('- 列表 :: 项 #card')).toContain('#card')
    expect(renderMarkdown('> 引用 :: 内容 #card')).toContain('#card')
    expect(renderMarkdown('问题 #card 不是末尾')).toContain('#card')
    expect(renderMarkdown('C#card')).toContain('C#card')
    expect(renderMarkdown('问题 :: 答案 #card/both')).toContain('#card/both')
  })
})
