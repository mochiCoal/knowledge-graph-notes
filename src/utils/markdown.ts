import MarkdownIt from 'markdown-it'

/**
 * Markdown 渲染实例
 *
 * - html: false —— 禁用内联 HTML，避免预览中执行不可信内容；
 * - linkify: true —— 自动识别链接；
 * - breaks: true —— 单个换行也渲染为换行，符合中文笔记的书写习惯。
 */
const markdown = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: true,
  typographer: false,
})

// 外链在新窗口打开，避免覆盖应用界面
const defaultLinkOpen =
  markdown.renderer.rules.link_open ??
  ((tokens, index, options, _env, self) => self.renderToken(tokens, index, options))

markdown.renderer.rules.link_open = (tokens, index, options, env, self) => {
  tokens[index].attrSet('target', '_blank')
  tokens[index].attrSet('rel', 'noreferrer noopener')
  return defaultLinkOpen(tokens, index, options, env, self)
}

// 与外层段落对齐：只隐藏顶层段落末尾的受支持制卡标签，保留编辑器与原始 Markdown 内容
markdown.core.ruler.after('inline', 'hide-review-card-tags', (state) => {
  const tokens = state.tokens

  for (let index = 0; index < tokens.length; index += 1) {
    const open = tokens[index]
    if (open.type !== 'paragraph_open' || open.level !== 0) continue

    const inline = tokens[index + 1]
    const close = tokens[index + 2]
    if (inline?.type !== 'inline' || close?.type !== 'paragraph_close' || close.level !== 0) {
      continue
    }

    const children = inline.children
    if (!children || children.length === 0) continue

    const last = children[children.length - 1]
    if (last.type !== 'text') continue

    const match = /#card(?:\/cloze)?\s*$/.exec(last.content)
    if (!match) continue

    const tagStart = match.index
    if (tagStart > 0 && !/\s/.test(last.content[tagStart - 1])) continue
    if (tagStart === 0 && children.length > 1) {
      const previous = children[children.length - 2]
      if (previous.type === 'text' && !/\s$/.test(previous.content)) continue
      if (previous.type !== 'softbreak' && previous.type !== 'hardbreak' && previous.type !== 'text') {
        continue
      }
    }

    const visible = last.content.slice(0, tagStart).trimEnd()
    if (visible.length > 0) {
      last.content = visible
      continue
    }

    children.pop()
    while (children.length > 0) {
      const tail = children[children.length - 1]
      if (tail.type !== 'softbreak' && tail.type !== 'hardbreak') break
      children.pop()
    }

    if (children.length === 0) {
      open.hidden = true
      close.hidden = true
    }
  }
})

export function renderMarkdown(source: string): string {
  return markdown.render(source)
}
