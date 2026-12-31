export interface EditorSelectionSnapshot {
  sessionKey: string | number | undefined
  revision: number
  start: number
  end: number
  text: string
  direction: 'forward' | 'backward' | 'none'
  scrollTop: number
  scrollLeft: number
}
export type SelectionCardAction = 'basic' | 'cloze' | 'ai'
export type Anchor = { x: number, y: number }
export function validSelection(s: EditorSelectionSnapshot, source: string,
  session: EditorSelectionSnapshot['sessionKey'], revision: number) {
  return s.sessionKey === session && s.revision === revision && Number.isInteger(s.start) &&
    Number.isInteger(s.end) && s.start >= 0 && s.start < s.end && s.end <= source.length &&
    !!s.text.trim() && source.slice(s.start, s.end) === s.text
}

export function menuPosition(width: number, height: number, menuWidth: number, menuHeight: number, anchor?: Anchor) {
  if (!anchor || !Number.isFinite(anchor.x + anchor.y)) return { left: 6, top: 6 }
  const left = Math.max(0, Math.min(width - menuWidth - 4, anchor.x - menuWidth / 2))
  const above = anchor.y - menuHeight - 12
  const top = Math.max(0, Math.min(height - menuHeight - 4, above >= 4 ? above : anchor.y + 14))
  return { left, top }
}
