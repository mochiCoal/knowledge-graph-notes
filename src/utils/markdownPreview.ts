import { createMarkdownInstance } from '@/utils/markdownRules'

/**
 * 编辑器专用预览渲染器（D8 / 3.7）：
 * 与 `renderMarkdown` 共用配置、外链属性与卡片标签隐藏规则，
 * 仅在顶层块级元素上附加 `data-source-line`（0-based 起始源行，取自 token.map）。
 * 其它 `renderMarkdown` 调用点输出不包含该属性。
 */
const previewMarkdown = createMarkdownInstance()

previewMarkdown.core.ruler.push('preview-source-line', (state) => {
  for (const token of state.tokens) {
    if (token.level !== 0 || token.hidden || !token.map) continue
    const isBlock = token.type.endsWith('_open') || token.type === 'hr' || token.type === 'math_block'
    if (!isBlock) continue
    token.attrSet('data-source-line', String(Math.max(0, token.map[0])))
  }
})

// 内置 fence / code_block 规则把 token 属性写到 <code>，这里包装外层 <pre> 以对齐块级锚点
for (const ruleName of ['fence', 'code_block'] as const) {
  const defaultRule = previewMarkdown.renderer.rules[ruleName]
  if (!defaultRule) continue
  previewMarkdown.renderer.rules[ruleName] = (tokens, index, options, env, self) => {
    const html = defaultRule(tokens, index, options, env, self)
    const token = tokens[index]
    const line = token.map?.[0]
    if (token.hidden || line === undefined || !html.startsWith('<pre')) return html
    return `<pre data-source-line="${Math.max(0, line)}"${html.slice('<pre'.length)}`
  }
}

export function renderPreviewMarkdown(source: string): string {
  return previewMarkdown.render(source)
}
