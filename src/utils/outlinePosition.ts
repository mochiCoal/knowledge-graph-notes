import type { OutlineItem } from './markdownOutline'

/** 编辑区里的自动折行不会出现在源行号里。按相同的宽度、字体和换行规则一次排版所有章节。 */
export function measureEditorHeadings(
  editor: HTMLTextAreaElement,
  items: OutlineItem[],
  lineHeight: number,
): number[] {
  const doc = editor.ownerDocument
  if (!items.length || !editor.clientWidth || !doc?.body || !doc.defaultView) {
    return items.map((item) => item.line * lineHeight)
  }

  const style = doc.defaultView.getComputedStyle(editor)
  const lines = editor.value.split('\n')
  const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom)
  if (editor.scrollHeight <= Math.ceil(lines.length * lineHeight + padding)) {
    return items.map((item) => item.line * lineHeight)
  }

  const mirror = doc.createElement('div')
  Object.assign(mirror.style, {
    position: 'fixed', visibility: 'hidden', overflow: 'hidden', height: '0',
    boxSizing: 'border-box', width: `${editor.clientWidth}px`,
    paddingLeft: style.paddingLeft, paddingRight: style.paddingRight,
    fontFamily: style.fontFamily, fontSize: style.fontSize, fontWeight: style.fontWeight,
    lineHeight: style.lineHeight, letterSpacing: style.letterSpacing, tabSize: style.tabSize,
    whiteSpace: style.whiteSpace, overflowWrap: style.overflowWrap, wordBreak: style.wordBreak,
  })

  // 每个区块从标题行起，保留结尾的换行，确保连续空行也占据对应高度。
  function addBlock(start: number, end: number): HTMLElement {
    const block = doc.createElement('div')
    block.textContent = lines.slice(start, end).join('\n') + '\n'
    mirror.appendChild(block)
    return block
  }
  if (items[0].line > 0) addBlock(0, items[0].line)
  const blocks = items.map((item, i) => addBlock(item.line, items[i + 1]?.line ?? lines.length))
  doc.body.appendChild(mirror)
  try {
    return blocks.map((block) => block.offsetTop)
  } finally {
    mirror.remove()
  }
}

/** 以阅读区上沿所在章节为准。最后一节可能很短，滚到底时仍应能定位到它。 */
export function currentHeadingIndex(pane: HTMLElement, tops: number[]): number {
  if (!tops.length) return -1
  const scrollTop = pane.scrollTop || 0
  if (scrollTop <= 0) return 0
  if (pane.clientHeight > 0 && scrollTop + pane.clientHeight >= pane.scrollHeight - 1) {
    return tops.length - 1
  }
  // 保留 1px 容差，兼容滚动位置和标题坐标的取整差异。
  let left = 0
  let right = tops.length
  while (left + 1 < right) {
    const mid = Math.floor((left + right) / 2)
    if (tops[mid] <= scrollTop + 1) left = mid
    else right = mid
  }
  return left
}
