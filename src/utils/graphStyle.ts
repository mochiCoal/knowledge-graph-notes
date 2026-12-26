/** 样式只改变节点的外观和连线锚点，布局始终使用同一块占位区域。 */
export const GRAPH_STYLES = {
  card: { label: '经典卡片', description: '层级、子项与笔记数', width: 200, height: 80 },
  compact: { label: '极简标签', description: '精简信息，突出标题', width: 166, height: 48 },
  mindmap: { label: '思维导图', description: '沿分支阅读父子层级', width: 172, height: 48 },
  bubble: { label: '气泡网络', description: '用圆形节点查看关联', width: 84, height: 84 },
} as const

export type GraphStyle = keyof typeof GRAPH_STYLES
export const GRAPH_STYLE_OPTIONS = Object.keys(GRAPH_STYLES) as GraphStyle[]
export const DEFAULT_GRAPH_STYLE: GraphStyle = 'card'
export const GRAPH_STYLE_STORAGE_KEY = 'kgn:graph:style'

export function readGraphStyle(): GraphStyle {
  try {
    const saved = window.localStorage.getItem(GRAPH_STYLE_STORAGE_KEY)
    return GRAPH_STYLE_OPTIONS.find((style) => style === saved) ?? DEFAULT_GRAPH_STYLE
  } catch {
    return DEFAULT_GRAPH_STYLE
  }
}
