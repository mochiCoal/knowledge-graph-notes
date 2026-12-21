import { describe, expect, it } from 'vitest'
import type { ChatSource } from '@/types/assistant'
import {
  ASSISTANT_CITATION_SCHEME,
  citationHref,
  findSourceByIndex,
  linkAssistantCitations,
  parseCitationIndex,
  resolveSourceNavigation,
} from '@/utils/assistantCitations'
import { renderMarkdown } from '@/utils/markdown'

function makeSource(overrides: Partial<ChatSource> = {}): ChatSource {
  return {
    index: 1,
    chunk_id: 'chunk-1',
    note_id: 'note-1',
    knowledge_point_id: 'kp-1',
    course_id: 'course-1',
    heading: '第一章',
    label: '数据结构 / 线性表 / 链表笔记 · 第一章',
    snippet: '链表是一种线性数据结构。',
    stale: false,
    ...overrides,
  }
}

describe('citationHref 与 parseCitationIndex', () => {
  it('生成并解析合法引用编号', () => {
    expect(citationHref(2)).toBe(`${ASSISTANT_CITATION_SCHEME}2`)
    expect(parseCitationIndex('kgn-citation://2')).toBe(2)
    expect(parseCitationIndex('kgn-citation://01')).toBe(1)
  })

  it('拒绝非引用链接与非法编号', () => {
    for (const href of [
      'https://example.com',
      'kgn-citation://',
      'kgn-citation://0',
      'kgn-citation://-1',
      'kgn-citation://abc',
      'kgn-citation://1/extra',
      '',
    ]) {
      expect(parseCitationIndex(href)).toBeNull()
    }
  })
})

describe('linkAssistantCitations', () => {
  const sources = [
    makeSource({ index: 1 }),
    makeSource({ index: 3, chunk_id: 'chunk-3' }),
  ]

  it('将有效 [n] 转为 Markdown 链接，无效编号保持纯文本', () => {
    const linked = linkAssistantCitations('结论[1]，未知[2]，再次[3]。', sources)
    expect(linked).toBe(
      '结论[\\[1\\]](kgn-citation://1)，未知[2]，再次[\\[3\\]](kgn-citation://3)。',
    )
  })

  it('跳过代码块、行内代码、转义括号与已有链接', () => {
    const source = [
      '正文[1] `inline[1]` 与 \\[1\\]',
      '[1](https://example.com) 和 [1][ref]',
      '```ts',
      'const value = [1]',
      '```',
      '结尾[1]',
    ].join('\n')
    const linked = linkAssistantCitations(source, sources)
    expect(linked).toContain('正文[\\[1\\]](kgn-citation://1) `inline[1]` 与 \\[1\\]')
    expect(linked).toContain('[1](https://example.com) 和 [1][ref]')
    expect(linked).toContain('const value = [1]')
    expect(linked.endsWith('结尾[\\[1\\]](kgn-citation://1)')).toBe(true)
  })

  it('没有匹配来源时原样返回', () => {
    expect(linkAssistantCitations('回答[1]', [])).toBe('回答[1]')
    expect(linkAssistantCitations('回答[9]', sources)).toBe('回答[9]')
  })

  it('渲染后引用成为可点击锚点且保留 [n] 文本', () => {
    const html = renderMarkdown(linkAssistantCitations('回答[1]，未知[9]', sources))
    expect(html).toContain('href="kgn-citation://1"')
    expect(html).toContain('>[1]</a>')
    expect(html).not.toContain('kgn-citation://9')
    expect(html).toContain('[9]')
  })
})

describe('source mapping', () => {
  it('按 index 查找来源', () => {
    const source = makeSource({ index: 3 })
    expect(findSourceByIndex([makeSource(), source], 3)).toBe(source)
    expect(findSourceByIndex([makeSource()], 2)).toBeNull()
  })

  it('按 note + knowledge point / 仅知识点 / 仅课程映射跳转路由', () => {
    expect(
      resolveSourceNavigation(
        makeSource({ note_id: 'note-1', knowledge_point_id: 'kp-1', course_id: 'course-1' }),
      ),
    ).toBe('/notes?point=kp-1&note=note-1')
    expect(
      resolveSourceNavigation(
        makeSource({ note_id: null, knowledge_point_id: 'kp-2', course_id: 'course-1' }),
      ),
    ).toBe('/knowledge-points?point=kp-2')
    expect(
      resolveSourceNavigation(
        makeSource({ note_id: null, knowledge_point_id: null, course_id: 'course-9' }),
      ),
    ).toBe('/courses/course-9')
  })

  it('缺少定位信息或只有笔记时降级处理', () => {
    expect(
      resolveSourceNavigation(
        makeSource({ note_id: 'note-1', knowledge_point_id: null, course_id: null }),
      ),
    ).toBe('/notes')
    expect(
      resolveSourceNavigation(
        makeSource({ note_id: null, knowledge_point_id: null, course_id: null }),
      ),
    ).toBeNull()
    expect(
      resolveSourceNavigation(
        makeSource({ note_id: null, knowledge_point_id: 'kp/特殊', course_id: null }),
      ),
    ).toBe('/knowledge-points?point=kp%2F%E7%89%B9%E6%AE%8A')
  })
})
