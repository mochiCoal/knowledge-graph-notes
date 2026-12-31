import { describe, expect, it } from 'vitest'
import {
  MAX_SECTION_CHARS,
  buildMaterialChapters,
  buildOutline,
  clampZoom,
  extractMaterialReferences,
  formatLocator,
  locatorLabel,
  locatorTag,
  materialRangeLabel,
  materialReference,
  materialSourceMarkdown,
  parseLocator,
  parseMaterialReference,
  splitTextSections,
  stepZoom,
  stripPlaceholder,
  textSectionsFromBlocks,
  toIndexSections,
  validLocator,
} from '@/utils/materialReading'

describe('资料定位与缩放', () => {
  it('按资料格式映射定位标签并校验范围', () => {
    expect(locatorTag('pdf')).toBe('page')
    expect(locatorTag('pptx')).toBe('slide')
    expect(locatorTag('docx')).toBe('block')
    expect(locatorTag('md')).toBe('offset')
    expect(locatorTag('txt')).toBe('offset')

    expect(parseLocator('page:12')).toEqual({ tag: 'page', value: 12 })
    expect(parseLocator('offset:0')).toEqual({ tag: 'offset', value: 0 })
    expect(parseLocator('block:20')).toEqual({ tag: 'block', value: 20 })
    expect(parseLocator('page:0')).toBeNull()
    expect(parseLocator('slide:-1')).toBeNull()
    expect(parseLocator('page:01')).toBeNull()
    expect(parseLocator('page:1:2')).toBeNull()
    expect(parseLocator('unknown:1')).toBeNull()
    expect(parseLocator('')).toBeNull()
    expect(parseLocator(null)).toBeNull()

    expect(validLocator('pdf', 'page:3')).toBe(true)
    expect(validLocator('pdf', 'slide:3')).toBe(false)
    expect(validLocator('docx', 'block:0')).toBe(true)
    expect(validLocator('md', 'offset:5')).toBe(true)
    expect(validLocator('txt', 'block:5')).toBe(false)
  })

  it('格式化定位时按格式夹紧取值范围并生成中文标签', () => {
    expect(formatLocator('pdf', 0)).toBe('page:1')
    expect(formatLocator('pptx', 2.9)).toBe('slide:2')
    expect(formatLocator('docx', -3)).toBe('block:0')
    expect(formatLocator('md', 99)).toBe('offset:99')

    expect(locatorLabel('pdf', 'page:4')).toBe('第 4 页')
    expect(locatorLabel('pptx', 'slide:2')).toBe('第 2 张')
    expect(locatorLabel('docx', 'block:3')).toBe('第 4 段')
    expect(locatorLabel('md', 'offset:12')).toBe('文本第 12 字')
    expect(locatorLabel('pdf', 'block:1')).toBe('文档位置')
  })

  it('限制缩放范围并保留百分位精度', () => {
    expect(clampZoom(Number.NaN)).toBe(1)
    expect(clampZoom(0)).toBe(0.5)
    expect(clampZoom(9)).toBe(3)
    expect(clampZoom(1.234)).toBe(1.23)
    expect(stepZoom(1, 0.25)).toBe(1.25)
    expect(stepZoom(2.9, 0.25)).toBe(3)
    expect(stepZoom(0.5, -0.25)).toBe(0.5)
  })
})

describe('文本分段与目录', () => {
  const text = [
    '# 标题',
    '',
    '第一段 #card',
    '第二行',
    '',
    '```ts',
    '# 不是标题',
    '',
    'code',
    '```',
    '',
    '## 小节',
    '正文',
  ].join('\n')

  it('按标题与空行切分 Markdown，保留准确偏移并跳过代码块内部标记', () => {
    const sections = splitTextSections(text, 'md')
    expect(sections.map((s) => s.content)).toEqual([
      '# 标题',
      '第一段 #card\n第二行',
      '```ts\n# 不是标题\n\ncode\n```',
      '## 小节\n正文',
    ])
    expect(sections.map((s) => s.title)).toEqual(['标题', '第一段 #card', '```ts', '小节'])
    expect(sections[0].offset).toBe(0)
    expect(sections[1].offset).toBe(text.indexOf('第一段'))
    expect(sections[2].offset).toBe(text.indexOf('```ts'))
    expect(sections[3].offset).toBe(text.indexOf('## 小节'))
    expect(sections[0].locator).toBe('offset:0')
    expect(sections[1].locator).toBe(`offset:${text.indexOf('第一段')}`)
    for (const section of sections) {
      expect(text.slice(section.offset, section.end)).toBe(section.content)
      expect(section.end - section.offset).toBe(section.content.length)
    }
  })

  it('纯文本不特殊处理 Markdown 标题', () => {
    const sections = splitTextSections('# 标题\n\n第一段', 'txt')
    expect(sections.map((s) => s.title)).toEqual(['# 标题', '第一段'])
    expect(splitTextSections('', 'md')).toEqual([])
  })

  it('超长分段按换行或安全字符边界切分并保持偏移连续', () => {
    const long = 'a'.repeat(MAX_SECTION_CHARS - 1) + '😀' + 'b'.repeat(200)
    const sections = splitTextSections(long, 'txt')
    expect(sections.length).toBe(2)
    expect(sections[0].content).toBe('a'.repeat(MAX_SECTION_CHARS - 1))
    expect(sections[0].offset).toBe(0)
    const last = sections[0].content.charCodeAt(sections[0].content.length - 1)
    expect(last >= 0xd800 && last <= 0xdbff).toBe(false)
    expect(sections[1].offset).toBe(MAX_SECTION_CHARS - 1)
    expect(sections[1].title.endsWith('（续）')).toBe(true)
    expect(sections.map((s) => s.content).join('')).toBe(long)

    const wrapped = 'x'.repeat(MAX_SECTION_CHARS) + '\n' + 'y'.repeat(100)
    const wrappedSections = splitTextSections(wrapped, 'txt')
    expect(wrappedSections.length).toBe(2)
    expect(wrappedSections[0].content.length).toBe(MAX_SECTION_CHARS)
    expect(wrappedSections[1].content).toBe('y'.repeat(100))
    expect(wrappedSections[1].offset).toBe(MAX_SECTION_CHARS + 1)
  })

  it('从分段构造目录，去重无效项并为 PDF/PPTX 与文本回退', () => {
    expect(
      buildOutline('pdf', 5, [
        { locator: 'page:2', title: '第二章', content: '' },
        { locator: 'page:2', title: '重复', content: '' },
        { locator: 'block:1', title: '格式不符', content: '' },
        { locator: 'page:4', title: '   ', content: '' },
      ]),
    ).toEqual([
      { locator: 'page:2', title: '第二章' },
      { locator: 'page:4', title: '第 4 页' },
    ])
    expect(buildOutline('pptx', 2, [])).toEqual([
      { locator: 'slide:1', title: '第 1 张' },
      { locator: 'slide:2', title: '第 2 张' },
    ])
    expect(buildOutline('pdf', 0, [])).toEqual([])
    expect(buildOutline('md', 1, [], '# 一\n\n二').map((entry) => entry.title)).toEqual(['一', '二'])
  })

  it('从 Office 块生成分段，跳过占位并保留原始块索引', () => {
    const blocks = [
      { text: '〔图片预览不可用〕' },
      { text: '   ' },
      { heading: true, text: '第一章' },
      { text: '正文内容' },
      { table: [['a', ' b '], ['c', 'd']] },
    ]
    const docx = textSectionsFromBlocks(blocks, 'docx', 1)
    expect(docx).toEqual([
      { locator: 'block:2', title: '第一章', content: '第一章' },
      { locator: 'block:3', title: '第一章', content: '正文内容' },
      { locator: 'block:4', title: '第一章', content: 'a\tb\nc\td' },
    ])
    expect(textSectionsFromBlocks([], 'pptx', 3)).toEqual([
      { locator: 'slide:3', title: '第 3 张', content: '' },
    ])
    expect(stripPlaceholder('此页包含空白或复杂对象，请使用外部应用查看原件。')).toBe('')
    expect(stripPlaceholder('正文')).toBe('正文')
  })

  it('索引分段时过滤空内容并保留超长段的尾部', () => {
    const indexed = toIndexSections([
      { locator: 'page:1', title: '  标题  ', content: '  正文  ' },
      { locator: 'page:2', title: '空', content: '   ' },
    ])
    expect(indexed).toEqual([{ locator: 'page:1', title: '标题', content: '正文' }])
    const long = toIndexSections([
      { locator: 'page:1', title: 'x'.repeat(200), content: 'y'.repeat(130_000) },
    ])
    expect(long[0].title.length).toBe(120)
    expect(long[0].content.length).toBe(120_000)
    expect(long.map(p => p.content).join('').length).toBe(130_000)
    expect(long[1].locator).toBe('page:1')
  })
})

describe('资料来源引用与章节转换', () => {
  it('生成并解析稳定来源引用，提取去重且保留顺序', () => {
    expect(materialReference('m1', 'page:2')).toBe('material://m1#page:2')
    expect(materialReference('m1', null)).toBe('material://m1')
    expect(parseMaterialReference('material://m1#slide:3')).toEqual({
      raw: 'material://m1#slide:3',
      materialId: 'm1',
      locator: 'slide:3',
    })
    expect(parseMaterialReference('material://m1')).toEqual({
      raw: 'material://m1',
      materialId: 'm1',
      locator: null,
    })
    expect(parseMaterialReference('https://example.invalid')).toBeNull()
    expect(parseMaterialReference('material://')).toBeNull()
    expect(parseMaterialReference('material://m1#')).toBeNull()
    expect(parseMaterialReference('material://bad id#page:1')).toBeNull()

    const markdown = [
      '[来源](material://m2#offset:5)',
      '[重复](material://m2#offset:5)',
      '[另一处](material://m1#page:3)',
      '[无定位](material://m3)',
      '普通文本 material://bad id',
    ].join('\n')
    expect(extractMaterialReferences(markdown)).toEqual([
      'material://m2#offset:5',
      'material://m1#page:3',
      'material://m3',
    ])
    expect(extractMaterialReferences('没有引用')).toEqual([])
  })

  it('格式化范围与来源 Markdown，并转义名称中的方括号', () => {
    expect(materialRangeLabel('pdf', 'page:2')).toBe('第 2 页')
    expect(materialRangeLabel('pdf', 'page:2', 'page:4')).toBe('第 2 页 – 第 4 页')
    expect(materialRangeLabel('pdf', 'page:2', 'page:2')).toBe('第 2 页')
    expect(materialRangeLabel('md', 'offset:1', 'offset:5')).toBe('文本第 1 字 – 文本第 5 字')
    expect(materialRangeLabel('pdf', 'slide:1', 'slide:2')).toBe('')
    expect(materialRangeLabel('pptx', null)).toBe('')

    expect(
      materialSourceMarkdown({ id: 'm1', name: '讲义[上]', kind: 'pdf' }, 'page:2', 'page:3'),
    ).toBe('[来源：讲义\\[上\\]（第 2 页 – 第 3 页）](material://m1#page:2)')
    expect(materialSourceMarkdown({ id: 'm1', name: '全文', kind: 'txt' })).toBe(
      '[来源：全文](material://m1)',
    )
  })

  it('按章节转换 Markdown：合并续段、纯文本与幻灯片按页分组', () => {
    expect(buildMaterialChapters('md', [])).toEqual([])
    const mdSections = splitTextSections('# 第一章\n\n定义\n\n## 第二章\n\n证明', 'md')
    const mdChapters = buildMaterialChapters('md', mdSections)
    expect(mdChapters.map((chapter) => chapter.title)).toEqual(['第一章', '第二章'])
    expect(mdChapters[0].locator).toBe('offset:0')
    expect(mdChapters[0].markdown).toContain('# 第一章')
    expect(mdChapters[0].markdown).toContain('定义')
    expect(mdChapters[0].endLocator).toBe(formatLocator('md', mdSections[1].end))
    expect(mdChapters[1].markdown).toContain('## 第二章')

    const txtChapters = buildMaterialChapters('txt', [
      { locator: 'offset:0', title: '一', content: '第一段' },
      { locator: 'offset:4', title: '二', content: '第二段' },
    ])
    expect(txtChapters).toEqual([
      {
        key: 'chapter-0',
        title: '全文',
        locator: 'offset:0',
        endLocator: 'offset:7',
        markdown: '第一段\n\n第二段',
      },
    ])

    const slideChapters = buildMaterialChapters('pptx', [
      { locator: 'slide:1', title: '封面', content: '标题' },
      { locator: 'slide:1', title: '封面', content: '副标题' },
      { locator: 'slide:2', title: '目录', content: '第一章' },
      { locator: 'bad', title: '忽略', content: '不合法' },
      { locator: 'slide:3', title: '空', content: '   ' },
    ])
    expect(slideChapters).toHaveLength(2)
    expect(slideChapters[0]).toMatchObject({
      title: '封面',
      locator: 'slide:1',
      endLocator: 'slide:1',
      markdown: '## 封面\n\n标题\n\n副标题',
    })
    expect(slideChapters[1].title).toBe('目录')

    const docxChapters = buildMaterialChapters('docx', [
      { locator: 'block:1', title: '第一章', content: '正文一' },
      { locator: 'block:2', title: '第一章', content: '正文二' },
      { locator: 'block:4', title: '第二章', content: '正文三' },
    ])
    expect(docxChapters).toHaveLength(2)
    expect(docxChapters[0]).toMatchObject({
      locator: 'block:1',
      endLocator: 'block:2',
      markdown: '## 第一章\n\n正文一\n\n正文二',
    })
    expect(docxChapters[1]).toMatchObject({
      locator: 'block:4',
      endLocator: 'block:4',
    })
  })
})
