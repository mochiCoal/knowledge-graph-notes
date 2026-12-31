import MarkdownIt from 'markdown-it'
import { createMarkdownInstance } from '@/utils/markdownRules'

/**
 * Markdown 渲染实例（配置、外链属性与卡片标签规则集中在 markdownRules.ts 共享）
 *
 * - html: false —— 禁用内联 HTML，避免预览中执行不可信内容；
 * - linkify: true —— 自动识别链接；
 * - breaks: true —— 单个换行也渲染为换行，符合中文笔记的书写习惯。
 */
const markdown = createMarkdownInstance()

export function renderMarkdown(source: string): string {
  return markdown.render(source)
}

// 资料回答不能加载外部资源或自行生成可点击的来源。引用由界面按编号绘制。
const studyMarkdown = new MarkdownIt({ html: false, linkify: false, breaks: true })
studyMarkdown.renderer.rules.image = () => ''
studyMarkdown.renderer.rules.link_open = () => ''
studyMarkdown.renderer.rules.link_close = () => ''

export function renderStudyMarkdown(source: string): string {
  return studyMarkdown.render(source)
}
