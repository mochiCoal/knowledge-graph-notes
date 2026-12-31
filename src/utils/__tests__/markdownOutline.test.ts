import { describe, expect, it } from 'vitest'
import { extractMarkdownOutline } from '@/utils/markdownOutline'
import { renderMarkdown } from '@/utils/markdown'

describe('extractMarkdownOutline（V10 / D7）', () => {
  it('提取 1–6 级 ATX 标题与 0-based 行号，按出现顺序排列', () => {
    const source = ['开头正文', '', '# 一级', '正文', '### 三级', '###### 六级', '## 二级'].join('\n')
    expect(extractMarkdownOutline(source)).toEqual([
      { level: 1, text: '一级', line: 2 },
      { level: 3, text: '三级', line: 4 },
      { level: 6, text: '六级', line: 5 },
      { level: 2, text: '二级', line: 6 },
    ])
  })

  it('提取 Setext 一级 / 二级标题，行号取标题首行而非下划线行，多行标题合并空白', () => {
    const source = ['导语', '', '标题一', '=====', '', '副标题', '---', '', '多行', '标题行', '==='].join('\n')
    expect(extractMarkdownOutline(source)).toEqual([
      { level: 1, text: '标题一', line: 2 },
      { level: 2, text: '副标题', line: 5 },
      { level: 1, text: '多行 标题行', line: 8 },
    ])
  })

  it('忽略围栏代码块、缩进代码、行内代码与行内 # 文本', () => {
    const source = [
      '```markdown',
      '# 围栏内标题',
      '```',
      '',
      '~~~',
      '## 波浪围栏标题',
      '~~~',
      '',
      '    # 缩进代码标题',
      '    代码块后续仍含缩进',
      '',
      '正文 `# 行内代码标题` 与 #标签 与 ####### 七级井号',
      '',
      '# 真正标题',
    ].join('\n')
    const items = extractMarkdownOutline(source)
    expect(items).toEqual([{ level: 1, text: '真正标题', line: 13 }])
  })

  it('剥离行内标记、链接地址并保留代码 / 图片 alt / 实体解码后的纯文本（html:false 下与预览可见文本一致）', () => {
    const source = '## **粗体** *斜体* `code` [链接文字](https://example.com) ![图片说明](a.png) &amp;  多空格 <b>标签</b>'
    expect(extractMarkdownOutline(source)).toEqual([
      {
        level: 2,
        text: '粗体 斜体 code 链接文字 图片说明 & 多空格 <b>标签</b>',
        line: 0,
      },
    ])
  })

  it('空字符串、纯空白与无标题正文返回空数组', () => {
    expect(extractMarkdownOutline('')).toEqual([])
    expect(extractMarkdownOutline('   \n\n  ')).toEqual([])
    expect(extractMarkdownOutline('普通段落\n#不是标题\n- 列表项\n')).toEqual([])
  })

  it('不改变共享 renderMarkdown 的既有输出（D7 / D8）', () => {
    expect(renderMarkdown('# 标题')).toBe('<h1>标题</h1>\n')
    expect(renderMarkdown('Setext\n======')).toBe('<h1>Setext</h1>\n')
  })
})
