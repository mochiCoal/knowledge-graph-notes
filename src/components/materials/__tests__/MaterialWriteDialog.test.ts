// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import {
  allNodes,
  createFakeNode,
  findButton,
  flush,
  renderer,
  tap,
  textOf,
  type FakeNode,
} from '@/test/webNodeRenderer'

const materialMock = vi.hoisted(() => ({
  addExcerpt: vi.fn(),
}))
const pointsMock = vi.hoisted(() => ({
  listByCourse: vi.fn(),
}))
const notesMock = vi.hoisted(() => ({
  listPointNotes: vi.fn(),
  getNote: vi.fn(),
  saveNote: vi.fn(),
  createIndependentNote: vi.fn(),
}))
const reviewMock = vi.hoisted(() => ({
  previewNoteCards: vi.fn(),
}))

vi.mock('@/services/materials', () => ({
  materials: materialMock,
  message: (error: unknown) => (error instanceof Error ? error.message : String(error)),
}))
vi.mock('@/services/knowledgePoints', () => ({ knowledgePointsApi: pointsMock }))
vi.mock('@/services/notes', () => ({ notesApi: notesMock }))
vi.mock('@/services/review', () => ({
  reviewApi: reviewMock,
  parseReviewError: (error: unknown) => ({
    message: error instanceof Error ? error.message : String(error),
  }),
}))
vi.mock('@/utils/markdown', () => ({ renderMarkdown: (value: string) => value }))
vi.mock('@/components/common/BaseModal.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'BaseModalStub',
      props: { open: Boolean, title: String, width: Number },
      emits: ['close'],
      setup(props, { slots }) {
        return () =>
          props.open
            ? h('div', { class: 'mock-modal' }, [
                h('h2', props.title),
                slots.default?.(),
                slots.footer?.(),
              ])
            : null
      },
    }),
  }
})

import MaterialWriteDialog from '@/components/materials/MaterialWriteDialog.vue'
import type { Material } from '@/services/materials'

const material: Material = {
  id: 'm1',
  name: '讲义',
  original: '讲义.pdf',
  original_only: false,
  missing: false,
  size: 1024,
  kind: 'pdf',
  digest: 'abc123',
  course_id: 'c1',
  course_name: '数据结构',
  created_at: '2026-12-25T00:00:00Z',
  expire_at: null,
}

function inputByPlaceholder(root: FakeNode, text: string): FakeNode {
  const node = allNodes(root).find(
    (item) => item.type === 'input' && String(item.props.placeholder || '').includes(text),
  )
  if (!node) throw new Error(`未找到输入框：${text}`)
  return node
}

function emitInput(node: FakeNode, value: string) {
  node.value = value
  const handler = node.props.onInput as ((event: { target: FakeNode }) => void) | undefined
  if (handler) handler({ target: node })
  for (const listener of node.listeners.input ?? []) listener({ target: node })
}

describe('MaterialWriteDialog 写入前预览确认', () => {
  const apps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    ;(globalThis as unknown as { window?: unknown }).window = {
      setTimeout: (handler: () => void, delay: number) => setTimeout(handler, delay),
      clearTimeout: (id: ReturnType<typeof setTimeout>) => clearTimeout(id),
    }
    materialMock.addExcerpt.mockReset().mockResolvedValue({ id: 'e1' })
    pointsMock.listByCourse.mockReset().mockResolvedValue([{ id: 'p1', title: '导数' }])
    notesMock.listPointNotes.mockReset().mockResolvedValue([])
    notesMock.getNote.mockReset().mockResolvedValue(null)
    notesMock.saveNote.mockReset().mockResolvedValue({ id:'A', title:'课堂笔记' })
    notesMock.createIndependentNote.mockReset().mockResolvedValue({ id: 'n2', title: '讲义 摘录' })
    reviewMock.previewNoteCards.mockReset()
  })

  afterEach(() => {
    while (apps.length) apps.pop()?.unmount()
  })

  function mount(props: {
    mode: 'excerpt' | 'note' | 'card'
    material?: Material
    locator?: string
    endLocator?: string | null
    chapter?: string
    quote?: string
    markdown?: string
  }) {
    const { material: materialOverride, ...rest } = props
    const root = createFakeNode('root')
    const events: Array<[string, unknown[]]> = []
    const app = renderer.createApp(
      defineComponent({
        name: 'Host',
        setup() {
          return () =>
            h(MaterialWriteDialog, {
              open: true,
              material: materialOverride ?? material,
              locator: 'page:2',
              ...rest,
              onClose: () => events.push(['close', []]),
              onSaved: (notice: string) => events.push(['saved', [notice]]),
            })
        },
      }),
    )
    app.mount(root)
    apps.push(app)
    return { root, events }
  }

  it.each([true,false])('追加到同名 A 核对原文并保留尾部空白，过期 %s', async stale => {
    notesMock.listPointNotes.mockResolvedValue([['B','课堂笔记'],['A','课堂笔记']])
    const a = {id:'A', knowledge_point_id:'p1', title:'课堂笔记', content:'原文  \n', updated_at:'t'}
    notesMock.getNote.mockResolvedValueOnce(a).mockResolvedValueOnce(stale ? {...a,content:'变化'} : a)
    const {root} = mount({mode:'note',markdown:'补充',quote:''})
    await flush()
    const target = allNodes(root).find(n => n.type === 'select' && n.options.some(o => o.value === 'A'))!
    expect(target.props.class).toContain('filter-select')
    target.value = 'A'
    ;(target.props.onChange as (event: unknown) => void)({ target })
    await flush()
    const btn = findButton(root,'确认写入笔记')
    expect(btn.props.disabled).toBe(false)
    tap(btn)
    tap(btn)
    await flush()
    expect(notesMock.createIndependentNote).not.toHaveBeenCalled()
    expect(notesMock.saveNote).toHaveBeenCalledTimes(stale ? 0 : 1)
    if (!stale) {
      const p = notesMock.saveNote.mock.calls[0][0]
      expect(p.noteId).toBe('A')
      expect(p.content.startsWith(a.content)).toBe(true)
      expect(p.content).toContain('material://m1#page:2')
    }
  })

  it('摘录模式展示来源定位并保存稳定引用需要的范围与笔记', async () => {
    const { root, events } = mount({
      mode: 'excerpt',
      locator: 'page:2',
      endLocator: 'page:3',
      chapter: '第一章',
      quote: '导数的定义',
    })
    await flush()
    const text = textOf(root)
    expect(text).toContain('来源：讲义（第 2 页 – 第 3 页）')
    const markup = allNodes(root)
      .map((node) => String(node.props.innerHTML || ''))
      .join('\n')
    expect(markup).toContain('### 第一章')
    expect(markup).toContain(
      '[来源：讲义（第 2 页 – 第 3 页）](material://m1#page:2)',
    )

    const textarea = allNodes(root).find((node) => node.type === 'textarea')
    expect(textarea).toBeTruthy()
    emitInput(textarea!, '重点摘录')

    const confirm = findButton(root, '确认保存摘录')
    expect(confirm.props.disabled).toBe(false)
    tap(confirm)
    await flush()
    expect(materialMock.addExcerpt).toHaveBeenCalledTimes(1)
    expect(materialMock.addExcerpt).toHaveBeenCalledWith({
      material_id: 'm1',
      knowledge_point_id: null,
      locator: 'page:2',
      end_locator: 'page:3',
      chapter: '第一章',
      quote: '导数的定义',
      note: '重点摘录',
    })
    expect(events).toContainEqual(['saved', ['已保存摘录']])
    expect(events).toContainEqual(['close', []])
  })

  it('选文制卡必须先填写问题并通过预览，写入内容附带来源链接', async () => {
    reviewMock.previewNoteCards
      .mockResolvedValueOnce({
        cards: [],
        diagnostics: [{ severity: 'error', message: '解析失败' }],
      })
      .mockResolvedValue({
        cards: [{ kind: 'basic', front_md: '什么是导数？', back_md: '导数的定义' }],
        diagnostics: [],
      })
    const { root } = mount({
      mode: 'card',
      locator: 'page:2',
      chapter: '',
      quote: '导数的定义',
    })
    await flush()
    expect(findButton(root, '确认写入笔记').props.disabled).toBe(true)
    expect(reviewMock.previewNoteCards).not.toHaveBeenCalled()
    expect(textOf(root)).toContain('请填写问题后将自动预览卡片')

    const front = inputByPlaceholder(root, '输入问题')
    emitInput(front, '什么是导数？')
    await new Promise((resolve) => setTimeout(resolve, 260))
    await flush()
    expect(reviewMock.previewNoteCards).toHaveBeenCalledWith({
      content: '什么是导数？ :: 导数的定义 #card',
      noteId: null,
    })
    expect(findButton(root, '确认写入笔记').props.disabled).toBe(true)
    expect(textOf(root)).toContain('解析失败')

    emitInput(front, '导数的定义是什么？')
    await new Promise((resolve) => setTimeout(resolve, 260))
    await flush()
    const confirm = findButton(root, '确认写入笔记')
    expect(confirm.props.disabled).toBe(false)
    tap(confirm)
    await flush()
    expect(notesMock.saveNote).not.toHaveBeenCalled()
    expect(notesMock.createIndependentNote).toHaveBeenCalledTimes(1)
    expect(notesMock.createIndependentNote).toHaveBeenCalledWith(
      expect.objectContaining({
        createId: expect.any(String),
        knowledgePointId: 'p1',
        title: '讲义 制卡',
      }),
    )
    const savedContent = String(
      (notesMock.createIndependentNote.mock.calls[0][0] as { content: string }).content,
    )
    expect(savedContent).toContain('导数的定义是什么？ :: 导数的定义 #card')
    expect(savedContent).toContain('[来源：讲义（第 2 页）](material://m1#page:2)')
  })

  it('按章节写入笔记时在预览确认后追加 Markdown 与范围来源', async () => {
    const { root, events } = mount({
      mode: 'note',
      material: { ...material, name: '笔记资料', kind: 'md' },
      locator: 'offset:10',
      endLocator: 'offset:20',
      chapter: '第一章',
      quote: '',
      markdown: '## 第一章\n\n正文内容',
    })
    await flush()
    const markup = allNodes(root)
      .map((node) => String(node.props.innerHTML || ''))
      .join('\n')
    expect(markup).toContain('## 第一章')
    expect(markup).toContain(
      '[来源：笔记资料（文本第 10 字 – 文本第 20 字）](material://m1#offset:10)',
    )
    const confirm = findButton(root, '确认写入笔记')
    expect(confirm.props.disabled).toBe(false)
    tap(confirm)
    await flush()
    expect(notesMock.createIndependentNote).toHaveBeenCalledWith({
      createId: expect.any(String),
      knowledgePointId: 'p1',
      title: '第一章',
      content:
        '## 第一章\n\n正文内容\n\n[来源：笔记资料（文本第 10 字 – 文本第 20 字）](material://m1#offset:10)',
    })
    expect(events).toContainEqual(['saved', ['已写入笔记「讲义 摘录」']])
  })
})
