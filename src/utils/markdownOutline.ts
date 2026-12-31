import { createMarkdownInstance } from './markdownRules'

export interface OutlineItem {
  level: 1 | 2 | 3 | 4 | 5 | 6
  text: string
  line: number
}

// 独立实例，与 markdown.ts 解析规则一致，但不修改共享 renderMarkdown 输出
const outlineMarkdown = createMarkdownInstance()

type InlineTokenLike = {
  type: string
  content?: string
  children?: InlineTokenLike[] | null
}

function collectInlineText(tokens: InlineTokenLike[] | null | undefined): string {
  if (!tokens) return ''
  let result = ''
  for (const token of tokens) {
    switch (token.type) {
      case 'text':
      case 'code_inline':
      case 'math_inline':
      case 'math_display':
      case 'text_special':
        result += token.content ?? ''
        break
      case 'softbreak':
      case 'hardbreak':
        result += ' '
        break
      case 'image':
        result += collectInlineText(token.children) || (token.content ?? '')
        break
      default:
        // 格式标记（em / strong / link 等）包裹的是同级兄弟 token，不额外拼接
        if (token.children?.length) result += collectInlineText(token.children)
        break
    }
  }
  return result
}

/** 提取 ATX 与 Setext 标题；跳过围栏代码块与行内代码；line 为 0-based 标题起始行 */
export function extractMarkdownOutline(source: string): OutlineItem[] {
  if (!source) return []
  const tokens = outlineMarkdown.parse(source, {})
  const items: OutlineItem[] = []

  for (let index = 0; index < tokens.length; index += 1) {
    const token = tokens[index]
    if (token.type !== 'heading_open') continue
    const level = Number(token.tag.slice(1))
    if (!Number.isInteger(level) || level < 1 || level > 6) continue

    const inline = tokens[index + 1]
    if (!inline || inline.type !== 'inline') continue

    const text = collectInlineText(inline.children)
      .replace(/\s+/g, ' ')
      .trim()
    const mapStart = token.map?.[0]
    const line = typeof mapStart === 'number' && mapStart >= 0 ? mapStart : 0
    items.push({ level: level as OutlineItem['level'], text, line })
  }

  return items
}
