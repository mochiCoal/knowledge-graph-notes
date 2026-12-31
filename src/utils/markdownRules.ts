import MarkdownIt, { type MarkdownIt as MarkdownItInstance, type StateCore } from 'markdown-it'
import { convertFileSrc, isTauri } from '@tauri-apps/api/core'
import { enableMath } from './markdownMath'

type CoreRuleState = StateCore

export const BASE_MARKDOWN_OPTIONS = {
  html: false,
  linkify: true,
  breaks: true,
  typographer: false,
} as const

/**
 * 共享的制卡标签隐藏规则：只隐藏顶层段落末尾的 `#card` / `#card/cloze`，
 * 保留原始 Markdown 内容；供 `markdown.ts` 与 `markdownPreview.ts` 共用（D8）。
 */
export function hideReviewCardTags(state: CoreRuleState): void {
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
}

/** 创建与 `renderMarkdown` 基础配置、外链属性与制卡标签规则完全一致的 Markdown-it 实例 */
export function createMarkdownInstance(): MarkdownItInstance {
  const md = new MarkdownIt(BASE_MARKDOWN_OPTIONS)
  enableMath(md)

  const defaultImage = md.renderer.rules.image!
  md.renderer.rules.image = (tokens, index, options, env, self) => {
    const token = tokens[index]
    const local = /^attachments\/([a-f0-9]{64}\.(?:png|jpg|gif|webp))$/.exec(String(token.attrGet('src')))
    if (local && isTauri()) token.attrSet('src', convertFileSrc(local[1], 'noteimage'))
    return defaultImage(tokens, index, options, env, self)
  }

  const defaultLinkOpen =
    md.renderer.rules.link_open ??
    ((tokens, index, options, _env, self) => self.renderToken(tokens, index, options))

  md.renderer.rules.link_open = (tokens, index, options, env, self) => {
    tokens[index].attrSet('target', '_blank')
    tokens[index].attrSet('rel', 'noreferrer noopener')
    return defaultLinkOpen(tokens, index, options, env, self)
  }

  md.core.ruler.after('inline', 'hide-review-card-tags', hideReviewCardTags)
  return md
}
