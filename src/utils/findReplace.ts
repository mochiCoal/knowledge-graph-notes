/**
 * 编辑器查找替换纯函数
 *
 * - 纯文本匹配（不支持正则）、不重叠、按出现顺序返回 UTF-16 偏移；
 * - 默认不区分大小写（通过 caseSensitive 参数控制），空查询不匹配；
 * - 替换按字面字符串插入，不解释 `$&` 等替换模式。
 *
 * 行为规约见 task_9.md 第 3.3 节与 D6。
 */

export interface FindMatch {
  start: number
  end: number
}

export function findMatches(
  source: string,
  query: string,
  caseSensitive: boolean,
): FindMatch[] {
  if (!query) return []
  const haystack = caseSensitive ? source : source.toLowerCase()
  const needle = caseSensitive ? query : query.toLowerCase()
  if (!needle) return []

  const matches: FindMatch[] = []
  let from = 0
  while (from <= haystack.length - needle.length) {
    const index = haystack.indexOf(needle, from)
    if (index === -1) break
    matches.push({ start: index, end: index + needle.length })
    from = index + needle.length
  }
  return matches
}

export function replaceAllMatches(
  source: string,
  query: string,
  replacement: string,
  caseSensitive: boolean,
): { content: string; count: number } {
  if (!query) return { content: source, count: 0 }

  const matches = findMatches(source, query, caseSensitive)
  if (matches.length === 0) return { content: source, count: 0 }

  let content = ''
  let cursor = 0
  for (const match of matches) {
    content += source.slice(cursor, match.start) + replacement
    cursor = match.end
  }
  content += source.slice(cursor)

  return { content, count: matches.length }
}
