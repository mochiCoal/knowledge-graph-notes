import { editStructure, insertFormula, insertLink, toggleBold, toggleHeading, toggleInlineCode, toggleItalic,
  type StructureKind, type TextEditResult } from './markdownEditing'

export type FormatCommand = { kind: 'heading', level: number } |
  { kind: 'bold' | 'italic' | 'inlineCode' | 'link' | 'formula' | 'equation' | StructureKind }

export function runFormatCommand(source: string, start: number, end: number, command: FormatCommand): TextEditResult | null {
  switch (command.kind) {
    case 'bold': return toggleBold(source, start, end)
    case 'italic': return toggleItalic(source, start, end)
    case 'inlineCode': return toggleInlineCode(source, start, end)
    case 'link': return insertLink(source, start, end)
    case 'formula':
    case 'equation': return insertFormula(source, start, end, command.kind === 'equation')
    case 'heading': return toggleHeading(source, start, end, command.level)
    default: return editStructure(source, start, end, command.kind)
  }
}

export function shortcut(key: string): FormatCommand | null {
  if (/^[1-6]$/.test(key)) return { kind: 'heading', level: Number(key) }
  const keys = { b:'bold', i:'italic', e:'inlineCode', l:'link' } as const
  const kind = keys[key.toLowerCase() as keyof typeof keys]
  return kind ? { kind } : null
}
