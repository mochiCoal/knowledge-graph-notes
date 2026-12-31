import katex from 'katex'
import type { MarkdownIt } from 'markdown-it'

/** 返回结束符后的偏移。代码、转义及链接地址由 Markdown 的其他规则优先消费。 */
function mathEnd(source: string, start: number, limit: number): number {
  const display = source[start + 1] === '$'
  const first = start + (display ? 2 : 1)
  if (!display && /\s/.test(source[first])) return -1
  for (let i = first; i < limit; i++) {
    if (source[i] === '\\') {
      i++
      continue
    }
    if (!display && source[i] === '\n') return -1
    if (source[i] !== '$') continue
    if (display) {
      if (i + 1 < limit && source[i + 1] === '$') return i + 2
      continue
    }
    // 不把 “$5 和 $10” 之间的文字当作公式。
    if (/\s/.test(source[i - 1]) || /\d/.test(source[i + 1])) return -1
    return i + 1
  }
  return -1
}

/** 制卡时只转义普通文字，保留公式中的嵌套花括号等 LaTeX 语法。 */
export function mapOutsideMath(source: string, transform: (text: string) => string): string {
  let result = ''
  let from = 0
  for (let i = 0; i < source.length; i++) {
    if (source[i] === '\\') { i++; continue }
    if (source[i] !== '$') continue
    const end = mathEnd(source, i, source.length)
    if (end === -1) continue
    result += transform(source.slice(from, i)) + source.slice(i, end)
    from = end
    i = end - 1
  }
  return result + transform(source.slice(from))
}

export function enableMath(md: MarkdownIt) {
  md.inline.ruler.before('escape', 'math', (state, silent) => {
    const start = state.pos
    if (state.src[start] !== '$') return false
    const end = mathEnd(state.src, start, state.posMax)
    if (end === -1) return false
    const display = state.src[start + 1] === '$'
    const width = display ? 2 : 1
    const body = state.src.slice(start + width, end - width)
    if (!body.trim()) return false
    if (!silent) state.push(display ? 'math_display' : 'math_inline', 'math', 0).content = body
    state.pos = end
    return true
  })

  // 单独成行的 $$ 块优先于段落、列表等规则，保留对齐环境及内部换行。
  md.block.ruler.before('fence', 'math_block', (state, line, end, silent) => {
    if (state.sCount[line] - state.blkIndent >= 4) return false
    const offset = state.bMarks[line] + state.tShift[line]
    if (!state.src.startsWith('$$', offset)) return false
    const close = mathEnd(state.src, offset, state.eMarks[end - 1])
    if (close < 0) return false
    let last = line
    while (last < end && state.eMarks[last] < close) last++
    if (last === end || state.src.slice(close, state.eMarks[last]).trim()) return false
    const body = state.getLines(line, last + 1, state.blkIndent, false).trim().slice(2, -2).trim()
    if (!body) return false
    if (silent) return true
    const token = state.push('math_block', 'div', 0)
    token.content = body
    token.map = [line, last + 1]
    state.line = last + 1
    return true
  }, { alt: ['paragraph'] })

  const render: NonNullable<typeof md.renderer.rules.math_inline> = (tokens, i, _opts, _env, self) => {
    const token = tokens[i]
    let html: string
    try {
      html = katex.renderToString(token.content, {
        displayMode: token.type !== 'math_inline',
        trust: false, throwOnError: false, maxExpand: 1000, maxSize: 20,
      })
    } catch {
      html = '<code class="katex-error">' + md.utils.escapeHtml(token.content) + '</code>'
    }
    return token.block ? '<div' + self.renderAttrs(token) + '>' + html + '</div>\n' : html
  }
  md.renderer.rules.math_inline = md.renderer.rules.math_display = md.renderer.rules.math_block = render
}
