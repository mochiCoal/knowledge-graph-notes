// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { defineComponent, h, nextTick, ref, shallowRef } from 'vue'
import type { EditorMode, KnowledgePoint, Note } from '@/types'
import MarkdownEditorPanes from '@/components/notes/MarkdownEditorPanes.vue'
import MaterialNoteSplit from '@/components/materials/MaterialNoteSplit.vue'
import { renderMarkdown } from '@/utils/markdown'
import { useNotesStore } from '@/stores/notes'
import {
  allNodes,
  createFakeNode,
  renderer,
  type FakeNode,
} from '@/test/webNodeRenderer'

const notesApiMock = vi.hoisted(() => ({
  getNote: vi.fn(),
  saveNote: vi.fn(),
  deleteNote: vi.fn(),
  restoreNoteVersion: vi.fn(),
}))

const materialMock = vi.hoisted(() => ({
  noteDraft: vi.fn(),
  saveNoteDraft: vi.fn(),
}))

const images = vi.hoisted(() => ({ pickNoteImages: vi.fn(), saveNoteImage: vi.fn() }))
vi.mock('@/services/noteImages', () => images)

vi.mock('@/services/notes', () => ({ notesApi: notesApiMock }))
vi.mock('@/services/courses', () => ({ coursesApi: {} }))
vi.mock('@/services/relations', () => ({ relationsApi: { generateSuggestions: async () => [] } }))
vi.mock('@/services/tags', () => ({ tagsApi: { listNoteTags: async () => [] } }))
vi.mock('@/services/materials', () => ({
  materials: materialMock,
  message: (error: unknown) => (error instanceof Error ? error.message : String(error)),
}))
vi.mock('@/components/notes/SaveStatusIndicator.vue', () => ({
  default: defineComponent({ name: 'StubSaveStatus', setup: () => () => null }),
}))

interface FakeTextarea extends FakeNode {
  value: string
  selectionStart: number
  selectionEnd: number
  clientHeight: number
  scrollHeight: number
  scrollTop: number
  setSelectionRange: (start: number, end: number) => void
  focus: () => void
}

interface KeyInit {
  key: string
  ctrlKey?: boolean
  metaKey?: boolean
  shiftKey?: boolean
  altKey?: boolean
  isComposing?: boolean
}

function getTextarea(root: FakeNode): FakeTextarea {
  const found = allNodes(root).find((node) => node.type === 'textarea')
  if (!found) throw new Error('未找到 textarea')
  const node = found as FakeTextarea
  if (typeof node.setSelectionRange !== 'function') {
    node.setSelectionRange = (start: number, end: number) => {
      node.selectionStart = start
      node.selectionEnd = end
    }
  }
  if (typeof node.focus !== 'function') node.focus = () => {}
  if (typeof node.selectionStart !== 'number') {
    node.selectionStart = String(node.value ?? '').length
    node.selectionEnd = node.selectionStart
  }
  if (typeof node.clientHeight !== 'number') node.clientHeight = 0
  if (typeof node.scrollHeight !== 'number') node.scrollHeight = 0
  if (typeof node.scrollTop !== 'number') node.scrollTop = 0
  return node
}

function select(node: FakeTextarea, start: number, end: number): void {
  node.selectionStart = start
  node.selectionEnd = end
}

function pressKey(node: FakeTextarea, init: KeyInit) {
  const event = {
    key: init.key,
    ctrlKey: init.ctrlKey ?? false,
    metaKey: init.metaKey ?? false,
    shiftKey: init.shiftKey ?? false,
    altKey: init.altKey ?? false,
    isComposing: init.isComposing ?? false,
    defaultPrevented: false,
    propagationStopped: false,
    preventDefault() {
      this.defaultPrevented = true
    },
    stopPropagation() {
      this.propagationStopped = true
    },
  }
  const handler = node.props.onKeydown as ((e: unknown) => void) | undefined
  handler?.(event)
  return event
}

function currentValue(node: FakeTextarea): string {
  return typeof node.value === 'string' ? node.value : String(node.props.value ?? '')
}

function hasClass(node: FakeNode, className: string): boolean {
  return String(node.props.class ?? '').split(/\s+/).includes(className)
}

function findOne(root: FakeNode, tag: string, ariaLabel: string): FakeNode {
  const node = allNodes(root).find(
    (item) => item.type === tag && item.props['aria-label'] === ariaLabel,
  )
  if (!node) throw new Error(`未找到节点：${tag}[aria-label=${ariaLabel}]`)
  return node
}

function maybeFindBar(root: FakeNode): FakeNode | undefined {
  return allNodes(root).find((node) => hasClass(node, 'editor-find-bar'))
}

function getFindBar(root: FakeNode): FakeNode {
  const bar = maybeFindBar(root)
  if (!bar) throw new Error('查找条未打开')
  return bar
}

function makeDomEvent(key: string, extra: Record<string, unknown> = {}) {
  return {
    key,
    shiftKey: false,
    isComposing: false,
    defaultPrevented: false,
    propagationStopped: false,
    preventDefault() {
      this.defaultPrevented = true
    },
    stopPropagation() {
      this.propagationStopped = true
    },
    ...extra,
  }
}

function makePoint(): KnowledgePoint {
  return {
    id: 'kp-1',
    course_id: 'course-1',
    parent_id: null,
    title: '知识点',
    description: '',
    created_at: '2026-05-01T00:00:00Z',
    updated_at: '2026-05-01T00:00:00Z',
  }
}

function makeNote(content: string, updatedAt = '2026-05-01T00:00:00Z'): Note {
  return {
    id: 'note-1',
    knowledge_point_id: 'kp-1',
    title: '笔记',
    content,
    created_at: '2026-05-01T00:00:00Z',
    updated_at: updatedAt,
  }
}

describe('MarkdownEditorPanes 键盘命令接入', () => {
  const apps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    vi.stubGlobal('window', {
      setTimeout: (handler: TimerHandler, timeout?: number) =>
        globalThis.setTimeout(handler, timeout) as unknown as number,
      clearTimeout: (handle: number) => globalThis.clearTimeout(handle),
      setInterval: (handler: TimerHandler, timeout?: number) =>
        globalThis.setInterval(handler, timeout) as unknown as number,
      clearInterval: (handle: number) => globalThis.clearInterval(handle),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
    })
    setActivePinia(createPinia())
    notesApiMock.saveNote.mockReset()
    notesApiMock.saveNote.mockImplementation(async (payload: { noteId: string | null; content: string }) =>
      makeNote(payload.content, '2026-05-01T00:10:00Z'),
    )
    materialMock.noteDraft.mockReset()
    materialMock.saveNoteDraft.mockReset()
    materialMock.saveNoteDraft.mockResolvedValue('2026-12-28T00:00:00Z')
    images.pickNoteImages.mockReset()
    images.saveNoteImage.mockReset().mockResolvedValue('attachments/test.png')
  })

  afterEach(() => {
    vi.useRealTimers()
    while (apps.length) apps.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  function mountPanes(
    initial: string,
    options: {
      mode?: EditorMode
      allowCards?: boolean
      onCard?: (action: string, snapshot: unknown) => void
      disabled?: boolean
      onModelUpdate?: (value: string) => void
      parentKeydown?: (event: KeyboardEvent) => void
    } = {},
  ) {
    const model = ref(initial)
    const modeRef = ref<EditorMode>(options.mode ?? 'edit')
    const disabledRef = ref(options.disabled ?? false)
    const outlineTarget = shallowRef<HTMLElement | null>(null)
    const emitted: string[] = []
    const panesRef = ref<InstanceType<typeof MarkdownEditorPanes> | null>(null)
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(MarkdownEditorPanes, {
            ref: panesRef,
            outlineTarget: outlineTarget.value,
            allowCards: options.allowCards,
            onCard: options.onCard,
            modelValue: model.value,
            'onUpdate:modelValue': (value: string) => {
              emitted.push(value)
              model.value = value
              options.onModelUpdate?.(value)
            },
            mode: modeRef.value,
            disabled: disabledRef.value,
            onKeydown: options.parentKeydown,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    app.mount(root)
    apps.push(app)
    const textarea = getTextarea(root)
    return { root, model, modeRef, disabledRef, panesRef, emitted, textarea, outlineTarget }
  }

  it('工具栏选择图片、粘贴截图和拖入图片都通过正文写回，普通文本粘贴交给浏览器', async () => {
    const { root, textarea, emitted } = mountPanes('甲乙')
    textarea.value = '甲乙'
    select(textarea, 1, 1)
    images.pickNoteImages.mockResolvedValue(['D:/example.png'])
    const image = findOne(root, 'button', '插入图片')
    ;(image.props.onClick as () => void)()
    await vi.waitFor(() => expect(emitted).toHaveLength(1))
    expect(emitted[0]).toBe('甲![图片](attachments/test.png)乙')
    const file = { name: '截图.png', type: 'image/png' }
    const preventDefault = vi.fn()
    const paste = textarea.props.onPaste as (e: unknown) => Promise<void>
    await paste({ preventDefault, clipboardData: { files: [] } })
    expect(preventDefault).not.toHaveBeenCalled()
    await paste({ preventDefault, clipboardData: { files: [file] } })
    const drop = textarea.props.onDrop as (e: unknown) => Promise<void>
    await drop({ preventDefault, dataTransfer: { files: [file, file] } })
    expect(preventDefault).toHaveBeenCalledTimes(2)
    expect(emitted).toHaveLength(3)
    expect(emitted[2].match(/!\[图片\]/g)).toHaveLength(4)
    expect(images.saveNoteImage).toHaveBeenCalledTimes(4)
  })

  it('图片保存中继续输入、取消选图或切换为只读时不覆盖正文', async () => {
    const { root, textarea, emitted, disabledRef } = mountPanes('原文')
    textarea.value = '原文'
    images.pickNoteImages.mockResolvedValue(null)
    ;(findOne(root, 'button', '插入图片').props.onClick as () => void)()
    await nextTick()
    expect(emitted).toEqual([])
    const paste = textarea.props.onPaste as (e: unknown) => Promise<void>
    const event = { preventDefault: vi.fn(), clipboardData: { files: [{ type: 'image/png' }] } }
    const pending = paste(event)
    textarea.value = '新内容'
    ;(textarea.props.onInput as (event: unknown) => void)({ target: textarea })
    await pending
    expect(textarea.value).toBe('新内容')
    disabledRef.value = true
    await nextTick()
    await paste(event)
    expect(images.saveNoteImage).toHaveBeenCalledTimes(1)
    expect(emitted).toEqual(['新内容'])
  })

  it('两个公式按钮将选区包裹为行内公式或独立公式', () => {
    for (const [label, expected] of [['插入行内公式', '$x^2$'], ['插入独立公式', '$$\nx^2\n$$']]) {
      const { root, textarea, emitted } = mountPanes('x^2')
      textarea.value = 'x^2'
      select(textarea, 0, 3)
      ;(findOne(root, 'button', label).props.onClick as () => void)()
      expect(emitted).toEqual([expected])
    }
  })

  it('拖选、键盘扩选与 Escape，只有点击才发出精确选区制卡事件', async () => {
    vi.useFakeTimers()
    const onCard = vi.fn()
    const {root,textarea,emitted,modeRef} = mountPanes('甲🔍乙',{allowCards:true,onCard})
    const visible = () => allNodes(root).some(n => hasClass(n,'selection-menu'))
    select(textarea,1,3)
    ;(textarea.props.onPointerdown as () => void)()
    expect(visible()).toBe(false)
    ;(textarea.props.onPointerup as (e:unknown) => void)({clientX:30,clientY:20})
    await nextTick()
    expect(visible()).toBe(true)
    expect(onCard).not.toHaveBeenCalled()
    expect(pressKey(textarea,{key:'Escape'}).defaultPrevented).toBe(true)
    await nextTick()
    expect(visible()).toBe(false)
    ;(textarea.props.onKeyup as (e:unknown) => void)({key:'ArrowRight',shiftKey:true})
    await vi.advanceTimersByTimeAsync(120)
    expect(visible()).toBe(true)
    const ai = allNodes(root).find(n => n.type === 'button' && n.text === 'AI 制卡')!
    ;(ai.props.onClick as () => void)()
    expect(onCard).toHaveBeenCalledWith('ai',expect.objectContaining({start:1,end:3,text:'🔍'}))
    expect(emitted).toEqual([])
    modeRef.value = 'preview'
    await nextTick()
    expect(visible()).toBe(false)
  })

  it('默认宿主只支持选区格式，空白与失效范围不写', async () => {
    const {root,textarea,emitted} = mountPanes('  正文')
    const show = () => (textarea.props.onDblclick as (e:unknown) => void)({})
    select(textarea,0,2)
    show()
    await nextTick()
    expect(allNodes(root).some(n => hasClass(n,'selection-menu'))).toBe(false)
    select(textarea,2,4)
    show()
    await nextTick()
    const menu = allNodes(root).find(n => hasClass(n,'selection-menu'))!
    expect(allNodes(menu).filter(n=>n.type === 'button')).toHaveLength(4)
    select(textarea,1,1)
    ;(allNodes(menu).find(n=>n.type === 'button')!.props.onClick as () => void)()
    expect(emitted).toEqual([])
  })

  it('工具栏夺焦后恢复正文，禁用与组合输入不写，预览隐藏命令', async () => {
    const { root, textarea, modeRef, emitted, disabledRef } = mountPanes('甲🔍乙')
    select(textarea,1,3)
    textarea.focus = vi.fn()
    const bold = findOne(root,'button','加粗')
    const click = bold.props.onClick as () => void
    ;(textarea.props.onCompositionstart as () => void)()
    click()
    expect(emitted).toEqual([])
    ;(textarea.props.onCompositionend as () => void)()
    click()
    expect(emitted).toEqual(['甲**🔍**乙'])
    expect(textarea.focus).toHaveBeenCalledOnce()
    expect([textarea.selectionStart,textarea.selectionEnd]).toEqual([3,5])
    disabledRef.value = true
    await nextTick()
    expect(bold.props.disabled).toBe(true)
    click()
    expect(emitted).toHaveLength(1)
    modeRef.value = 'preview'
    await nextTick()
    expect(allNodes(root).some(n => n.props['aria-label'] === 'Markdown 格式')).toBe(false)
  })

  it('常用格式提供带可读名称的图标，选中正文后点击列表与查找仍走原命令', async () => {
    const { root, textarea, emitted } = mountPanes('甲乙')
    for (const name of ['加粗', '斜体', '行内代码', '链接', '无序列表', '有序列表', '任务列表', '引用', '查找替换', '选区操作']) {
      const button = findOne(root, 'button', name)
      expect(button.props.title).toContain(name)
      expect(allNodes(button).some(node => node.type === 'svg')).toBe(true)
    }
    expect(findOne(root, 'button', '加粗').props.title).toContain('Ctrl/Cmd + B')
    select(textarea, 0, 2)
    ;(findOne(root, 'button', '有序列表').props.onClick as () => void)()
    await nextTick()
    expect(emitted).toEqual(['1. 甲乙'])
    ;(findOne(root, 'button', '查找替换').props.onClick as () => void)()
    await nextTick()
    expect(maybeFindBar(root)).toBeTruthy()
  })

  it('格式栏复用公共下拉，重复选择同一级标题可设置再取消，禁用状态同步', async () => {
    const { root, textarea, emitted, disabledRef } = mountPanes('甲乙')
    const heading = findOne(root, 'select', '标题')
    const more = findOne(root, 'select', '更多格式')
    expect(hasClass(heading, 'filter-select')).toBe(true)
    expect(hasClass(more, 'filter-select')).toBe(true)
    for (let i = 0; i < 2; i++) {
      select(textarea, 0, 0)
      heading.value = '2'
      ;(heading.props.onChange as (event: unknown) => void)({ target: heading })
      await nextTick()
      expect(heading.value).toBe('')
    }
    expect(emitted).toEqual(['## 甲乙', '甲乙'])
    disabledRef.value = true
    await nextTick()
    expect(heading.props.disabled).toBe(true)
    expect(more.props.disabled).toBe(true)
  })

  it('下拉选项接收 Esc 时仅阻止冒泡，收起后仍能由外层处理 Esc', () => {
    const { root } = mountPanes('甲乙')
    const heading = findOne(root, 'select', '标题')
    const keydown = heading.props.onKeydown as (event: unknown) => void
    const event = { key: 'Escape', preventDefault: vi.fn(), stopPropagation: vi.fn() }
    keydown({ ...event, target: heading.options[1] })
    expect(event.stopPropagation).toHaveBeenCalledOnce()
    expect(event.preventDefault).not.toHaveBeenCalled()
    keydown({ ...event, target: heading })
    expect(event.stopPropagation).toHaveBeenCalledOnce()
  })

  it('更多命令沿用编辑写回，查找复用原查找条', async () => {
    const { root, textarea, emitted } = mountPanes('甲乙')
    select(textarea,0,2)
    const change = findOne(root,'select','更多格式').props.onChange as (e:unknown) => void
    change({ target: { value: 'ordered' } })
    await nextTick()
    expect(emitted).toEqual(['1. 甲乙'])
    change({ target: { value: 'find' } })
    await nextTick()
    expect(maybeFindBar(root)).toBeTruthy()
    expect(emitted).toHaveLength(1)
  })

  describe('V01 行内格式与链接快捷键', () => {
    it('Ctrl/Cmd+B、Ctrl/Cmd+I 包裹、取消包裹并保持内部文字选中', async () => {
      const { textarea } = mountPanes('hello world')
      select(textarea, 6, 11)
      let event = pressKey(textarea, { key: 'b', ctrlKey: true })
      expect(event.defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea)).toBe('hello **world**')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([8, 13])

      event = pressKey(textarea, { key: 'B', metaKey: true })
      expect(event.defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea)).toBe('hello world')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([6, 11])

      select(textarea, 0, 5)
      pressKey(textarea, { key: 'i', metaKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('*hello* world')
      pressKey(textarea, { key: 'i', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('hello world')
    })

    it('空选区插入占位并定位光标，再触发取消占位', async () => {
      const { textarea } = mountPanes('ab')
      select(textarea, 1, 1)
      pressKey(textarea, { key: 'b', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('a****b')
      expect(textarea.selectionStart).toBe(3)
      expect(textarea.selectionEnd).toBe(3)

      pressKey(textarea, { key: 'b', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('ab')
      expect(textarea.selectionStart).toBe(1)
    })

    it('行内代码 Ctrl/Cmd+E、多行选区按规约包裹、行内代码含换行不处理', async () => {
      const { textarea } = mountPanes('const x = 1')
      select(textarea, 6, 7)
      pressKey(textarea, { key: 'e', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('const `x` = 1')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([7, 8])

      pressKey(textarea, { key: 'e', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('const x = 1')

      // 多行选区包裹加粗
      textarea.value = 'one\ntwo'
      textarea.props.value = 'one\ntwo'
      select(textarea, 0, 7)
      pressKey(textarea, { key: 'b', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('**one\ntwo**')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 9])

      // 行内代码含换行选区不处理（不 preventDefault）
      const before = currentValue(textarea)
      select(textarea, 0, currentValue(textarea).length)
      const event = pressKey(textarea, { key: 'e', ctrlKey: true })
      expect(event.defaultPrevented).toBe(false)
      expect(currentValue(textarea)).toBe(before)
    })

    it('中文与 emoji 选区按 UTF-16 偏移处理', async () => {
      const { textarea } = mountPanes('你好😀世界')
      select(textarea, 2, 5)
      pressKey(textarea, { key: 'b', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('你好**😀世**界')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([4, 7])

      pressKey(textarea, { key: 'b', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('你好😀世界')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 5])
    })

    it('Ctrl/Cmd+L 插入链接并拦截浏览器默认行为（不触发 Ctrl+K 搜索）', async () => {
      const parentKeydown = vi.fn()
      const { textarea } = mountPanes('see text here', { parentKeydown })
      select(textarea, 4, 8)
      const event = pressKey(textarea, { key: 'l', ctrlKey: true })
      expect(event.defaultPrevented).toBe(true)
      expect(event.propagationStopped).toBe(false)
      await nextTick()
      expect(currentValue(textarea)).toBe('see [text]() here')
      expect(textarea.selectionStart).toBe(11)
      expect(textarea.selectionEnd).toBe(11)
      expect(currentValue(textarea)[10]).toBe('(')
      expect(currentValue(textarea)[11]).toBe(')')

      // 无选区
      select(textarea, 0, 0)
      pressKey(textarea, { key: 'l', metaKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('[]()see [text]() here')
      expect(textarea.selectionStart).toBe(1)
      expect(parentKeydown).toHaveBeenCalledTimes(2)
    })

    it('围栏代码块内格式命令不生效且不拦截，代码块外恢复', async () => {
      const source = '```\nhello\n```\nafter'
      const { textarea, emitted } = mountPanes(source)
      select(textarea, 5, 8)
      const event = pressKey(textarea, { key: 'b', ctrlKey: true })
      expect(event.defaultPrevented).toBe(false)
      expect(emitted).toEqual([])
      expect(currentValue(textarea)).toBe(source)

      const tail = source.indexOf('after')
      select(textarea, tail, source.length)
      pressKey(textarea, { key: 'b', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('```\nhello\n```\n**after**')
    })

    it('格式命令进入 notes.updateContent 草稿流并触发脏状态与 800ms 自动保存', async () => {
      vi.useFakeTimers()
      const store = useNotesStore()
      store.knowledgePoints = [makePoint()]
      store.selectedPointId = 'kp-1'
      store.note = makeNote('hello world')
      store.draft.title = '笔记'
      store.draft.content = 'hello world'
      store.saveStatus = 'saved'

      const Wrapper = defineComponent({
        setup() {
          return () =>
            h(MarkdownEditorPanes, {
              modelValue: store.draft.content,
              'onUpdate:modelValue': (value: string) => store.updateContent(value),
              mode: 'edit',
            })
        },
      })
      const root = createFakeNode('root')
      const app = renderer.createApp(Wrapper)
      app.mount(root)
      apps.push(app)
      const textarea = getTextarea(root)

      select(textarea, 6, 11)
      pressKey(textarea, { key: 'b', ctrlKey: true })
      await vi.advanceTimersByTimeAsync(0)
      expect(store.draft.content).toBe('hello **world**')
      expect(store.saveStatus).toBe('dirty')
      expect(notesApiMock.saveNote).not.toHaveBeenCalled()

      await vi.advanceTimersByTimeAsync(799)
      expect(notesApiMock.saveNote).not.toHaveBeenCalled()
      await vi.advanceTimersByTimeAsync(1)
      expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)
      expect(notesApiMock.saveNote).toHaveBeenCalledWith(
        expect.objectContaining({ knowledgePointId: 'kp-1', content: 'hello **world**' }),
      )
      await vi.advanceTimersByTimeAsync(0)
      expect(store.saveStatus).toBe('saved')
    })
  })

  describe('V02 标题快捷键 Ctrl/Cmd+1 至 6', () => {
    it('1 到 6 逐级设置标题前缀', async () => {
      for (let level = 1; level <= 6; level += 1) {
        const { textarea } = mountPanes('title')
        select(textarea, 2, 2)
        const event = pressKey(textarea, { key: String(level), ctrlKey: true })
        expect(event.defaultPrevented).toBe(true)
        await nextTick()
        expect(currentValue(textarea)).toBe(`${'#'.repeat(level)} title`)
        expect(textarea.selectionStart).toBe(2 + level + 1)
      }
    })

    it('当前行与多行选区支持替换级别、同级取消，空行规则正确', async () => {
      const { textarea } = mountPanes('# title')
      select(textarea, 4, 4)
      pressKey(textarea, { key: '3', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('### title')
      pressKey(textarea, { key: '3', metaKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('title')
      expect(textarea.selectionStart).toBe(2)

      // 空行加前缀（光标模式）
      textarea.value = ''
      select(textarea, 0, 0)
      pressKey(textarea, { key: '2', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('## ')
      expect(textarea.selectionStart).toBe(3)

      // 多行选区跳过空行并统一级别
      const source = '# A\n\nplain\n### C'
      textarea.value = source
      select(textarea, 0, source.length)
      pressKey(textarea, { key: '2', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('## A\n\n## plain\n## C')
      expect(textarea.selectionEnd).toBe(currentValue(textarea).length)
    })

    it('保留行尾文本，围栏代码块内标题命令不拦截', async () => {
      const { textarea } = mountPanes('plain  ')
      select(textarea, 5, 5)
      pressKey(textarea, { key: '1', ctrlKey: true })
      await nextTick()
      expect(currentValue(textarea)).toBe('# plain  ')

      const fenced = '```\n# inside\n```'
      textarea.value = fenced
      select(textarea, 0, fenced.length)
      const event = pressKey(textarea, { key: '1', ctrlKey: true })
      expect(event.defaultPrevented).toBe(false)
      expect(currentValue(textarea)).toBe(fenced)
    })
  })

  describe('V03 列表续行与 V04 Tab / Shift+Tab / Esc', () => {
    it.each([
      ['- item', '- item\n- '],
      ['* item', '* item\n* '],
      ['+ item', '+ item\n+ '],
      ['  - child', '  - child\n  - '],
      ['- [ ] todo', '- [ ] todo\n- [ ] '],
      ['- [x] done', '- [x] done\n- [ ] '],
      ['1. first', '1. first\n2. '],
      ['9) nine', '9) nine\n10) '],
      ['  1) item', '  1) item\n  2) '],
    ])('空选区回车在 %s 后续行 %s', async (source, expected) => {
      const { textarea } = mountPanes(source)
      select(textarea, source.length, source.length)
      const event = pressKey(textarea, { key: 'Enter' })
      expect(event.defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea)).toBe(expected)
      expect(textarea.selectionStart).toBe(expected.length)
      expect(textarea.selectionEnd).toBe(expected.length)
    })

    it('光标在行中换行生成前缀，空列表项回车退出列表', async () => {
      const { textarea } = mountPanes('- abcd')
      select(textarea, 4, 4)
      pressKey(textarea, { key: 'Enter' })
      await nextTick()
      expect(currentValue(textarea)).toBe('- ab\n- cd')
      expect(textarea.selectionStart).toBe(7)

      textarea.value = 'a\n- '
      select(textarea, 4, 4)
      pressKey(textarea, { key: 'Enter' })
      await nextTick()
      expect(currentValue(textarea)).toBe('a\n')
      expect(textarea.selectionStart).toBe(2)
    })

    it('非列表、非空选区、围栏代码块、修饰键回车与输入法组合不拦截', async () => {
      const { textarea } = mountPanes('- item')
      // 非空选区
      select(textarea, 0, 3)
      expect(pressKey(textarea, { key: 'Enter' }).defaultPrevented).toBe(false)

      // 围栏代码块内
      textarea.value = '```\n- item\n```'
      select(textarea, 8, 8)
      expect(pressKey(textarea, { key: 'Enter' }).defaultPrevented).toBe(false)

      // 非列表行 / Shift+Enter / Ctrl+Enter
      textarea.value = 'plain'
      select(textarea, 5, 5)
      expect(pressKey(textarea, { key: 'Enter' }).defaultPrevented).toBe(false)

      textarea.value = '- item'
      select(textarea, 6, 6)
      expect(pressKey(textarea, { key: 'Enter', shiftKey: true }).defaultPrevented).toBe(false)
      expect(pressKey(textarea, { key: 'Enter', ctrlKey: true }).defaultPrevented).toBe(false)

      // 中文输入法组合期间回车不拦截
      expect(pressKey(textarea, { key: 'Enter', isComposing: true }).defaultPrevented).toBe(false)
      expect(currentValue(textarea)).toBe('- item')
    })

    it('Tab 单行插入 2 空格、单行选区替换、跨行非空行加 2 空格并保持选区', async () => {
      const { textarea } = mountPanes('abc')
      select(textarea, 1, 1)
      let event = pressKey(textarea, { key: 'Tab' })
      expect(event.defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea)).toBe('a  bc')
      expect(textarea.selectionStart).toBe(3)

      textarea.value = 'abcdef'
      select(textarea, 1, 4)
      pressKey(textarea, { key: 'Tab' })
      await nextTick()
      expect(currentValue(textarea)).toBe('a  ef')
      expect(textarea.selectionStart).toBe(3)

      const multi = 'one\n\nthree'
      textarea.value = multi
      select(textarea, 0, multi.length)
      pressKey(textarea, { key: 'Tab' })
      await nextTick()
      expect(currentValue(textarea)).toBe('  one\n\n  three')
      expect(textarea.selectionEnd).toBe(currentValue(textarea).length)
    })

    it('Shift+Tab 反缩进移除最多 2 个空格或 1 个制表符', async () => {
      const source = '  a\n\tb\n    c'
      const { textarea } = mountPanes(source)
      select(textarea, 0, source.length)
      const event = pressKey(textarea, { key: 'Tab', shiftKey: true })
      expect(event.defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea)).toBe('a\nb\n  c')
      expect(textarea.selectionStart).toBe(0)
      expect(textarea.selectionEnd).toBe(currentValue(textarea).length)
    })

    it('Esc 后下一次 Tab 放行且不阻止冒泡，继续按键、输入或点击后恢复拦截', async () => {
      const { textarea } = mountPanes('ab')
      select(textarea, 1, 1)

      const esc = pressKey(textarea, { key: 'Escape' })
      expect(esc.defaultPrevented).toBe(false)
      expect(esc.propagationStopped).toBe(false)

      const passTab = pressKey(textarea, { key: 'Tab' })
      expect(passTab.defaultPrevented).toBe(false)
      await nextTick()
      expect(currentValue(textarea)).toBe('ab')

      // 下一次 Tab 恢复拦截（放行标志只生效一次）
      const nextTab = pressKey(textarea, { key: 'Tab' })
      expect(nextTab.defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea)).toBe('a  b')

      // Esc → 其它按键 → Tab 恢复拦截
      pressKey(textarea, { key: 'Escape' })
      pressKey(textarea, { key: 'ArrowRight' })
      expect(pressKey(textarea, { key: 'Tab' }).defaultPrevented).toBe(true)

      // Esc → 点击 → Tab 恢复拦截
      await nextTick()
      select(textarea, 1, 1)
      pressKey(textarea, { key: 'Escape' })
      ;(textarea.props.onClick as (() => void) | undefined)?.()
      expect(pressKey(textarea, { key: 'Tab' }).defaultPrevented).toBe(true)

      // Esc → 输入 → Tab 恢复拦截
      await nextTick()
      select(textarea, 0, 1)
      pressKey(textarea, { key: 'Escape' })
      ;(textarea.props.onInput as (e: unknown) => void)({ target: { value: 'x' + currentValue(textarea) } })
      await nextTick()
      expect(pressKey(textarea, { key: 'Tab' }).defaultPrevented).toBe(true)
    })
  })

  describe('V05 透传边界、D13 写回与资料分屏共享', () => {
    it('Ctrl/Cmd+S 与全局 Ctrl/Cmd+K 透传、不阻止冒泡、不改正文', () => {
      const parentKeydown = vi.fn()
      const { textarea, emitted } = mountPanes('hello', { parentKeydown })

      const save = pressKey(textarea, { key: 's', ctrlKey: true })
      expect(save.defaultPrevented).toBe(false)
      expect(save.propagationStopped).toBe(false)

      const search = pressKey(textarea, { key: 'k', metaKey: true })
      expect(search.defaultPrevented).toBe(false)
      expect(search.propagationStopped).toBe(false)

      // 未列出的组合键不拦截
      expect(pressKey(textarea, { key: 'b', ctrlKey: true, shiftKey: true }).defaultPrevented).toBe(false)
      expect(pressKey(textarea, { key: 'b', ctrlKey: true, altKey: true }).defaultPrevented).toBe(false)

      expect(emitted).toEqual([])
      expect(currentValue(textarea)).toBe('hello')
      expect(parentKeydown).toHaveBeenCalledTimes(4)
    })

    it('输入法组合期间与禁用状态下不拦截编辑键，仍透传 keydown', () => {
      const parentKeydown = vi.fn()
      const { textarea, emitted } = mountPanes('- item', { parentKeydown })

      expect(pressKey(textarea, { key: 'b', ctrlKey: true, isComposing: true }).defaultPrevented).toBe(false)
      expect(pressKey(textarea, { key: 'Tab', isComposing: true }).defaultPrevented).toBe(false)
      expect(pressKey(textarea, { key: 'Enter', isComposing: true }).defaultPrevented).toBe(false)
      expect(emitted).toEqual([])

      const disabled = mountPanes('- item', { disabled: true, parentKeydown })
      select(disabled.textarea, 0, 4)
      expect(pressKey(disabled.textarea, { key: 'b', ctrlKey: true }).defaultPrevented).toBe(false)
      expect(pressKey(disabled.textarea, { key: 'Tab' }).defaultPrevented).toBe(false)
      expect(disabled.emitted).toEqual([])
      expect(parentKeydown).toHaveBeenCalledTimes(5)
    })

    it('D13 回退路径：直接 emit 一次 update:modelValue 并恢复选区，普通输入透传', async () => {
      // web-node 下没有 document.execCommand → 直接走回退
      const { textarea, emitted } = mountPanes('hello')
      select(textarea, 0, 5)
      pressKey(textarea, { key: 'b', ctrlKey: true })
      expect(emitted).toEqual(['**hello**'])
      expect(textarea.value).toBe('**hello**')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 7])

      // 普通输入事件不受影响
      ;(textarea.props.onInput as (e: unknown) => void)({ target: { value: 'typed' } })
      expect(emitted).toEqual(['**hello**', 'typed'])
    })

    it('D13 execCommand 路径：最小差异替换、原生 input 不重复 emit、恢复目标选区', async () => {
      let ta: FakeTextarea | null = null
      const execCommand = vi.fn((command: string, _showUi: boolean, text: string) => {
        const node = ta
        if (command !== 'insertText' || !node) return false
        const start = node.selectionStart
        const end = node.selectionEnd
        const value = node.value ?? ''
        node.value = value.slice(0, start) + text + value.slice(end)
        node.selectionStart = node.selectionEnd = start + text.length
        // 模拟浏览器同步触发原生 input 事件
        ;(node.props.onInput as ((e: unknown) => void) | undefined)?.({
          target: { value: node.value },
        })
        return true
      })
      const mounted = mountPanes('hello world')
      ta = mounted.textarea
      vi.stubGlobal('document', { activeElement: ta, execCommand })
      select(ta, 6, 11)
      pressKey(ta, { key: 'b', ctrlKey: true })
      await nextTick()

      expect(execCommand).toHaveBeenCalledTimes(1)
      expect(execCommand).toHaveBeenLastCalledWith('insertText', false, '**world**')
      expect(mounted.emitted).toEqual(['hello **world**'])
      expect(mounted.model.value).toBe('hello **world**')
      expect([ta.selectionStart, ta.selectionEnd]).toEqual([8, 13])

      // 取消包裹：最小差异区间与选区都正确
      pressKey(ta, { key: 'b', ctrlKey: true })
      await nextTick()
      expect(mounted.model.value).toBe('hello world')
      expect(mounted.emitted).toEqual(['hello **world**', 'hello world'])
      expect([ta.selectionStart, ta.selectionEnd]).toEqual([6, 11])
    })

    it('D13 execCommand 返回 false、抛错或结果不符时回退且不丢内容', async () => {
      for (const mode of ['false', 'throw', 'mismatch'] as const) {
        const execCommand = vi.fn(() => {
          if (mode === 'throw') throw new Error('unsupported')
          return mode === 'mismatch'
        })
        const { textarea, emitted } = mountPanes('ab')
        vi.stubGlobal('document', { activeElement: textarea, execCommand })
        select(textarea, 0, 1)
        pressKey(textarea, { key: 'b', ctrlKey: true })
        expect(execCommand).toHaveBeenCalledTimes(1)
        expect(emitted).toEqual(['**a**b'])
        expect(currentValue(textarea)).toBe('**a**b')
        expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 3])
        vi.unstubAllGlobals()
      }
    })

    it('D14 假渲染器缺少 setSelectionRange 时不抛错并回退写回', () => {
      const execCommand = vi.fn(() => true)
      const { textarea, emitted } = mountPanes('hello')
      vi.stubGlobal('document', { activeElement: textarea, execCommand })
      select(textarea, 0, 5)
      textarea.setSelectionRange = undefined as unknown as (start: number, end: number) => void
      expect(() => pressKey(textarea, { key: 'b', ctrlKey: true })).not.toThrow()
      expect(emitted).toEqual(['**hello**'])
      expect(textarea.value).toBe('**hello**')
    })

    it('资料分屏 MaterialNoteSplit 共享快捷键、列表与缩进且 Ctrl+S / 800ms 保存不变', async () => {
      materialMock.noteDraft.mockResolvedValue({
        content: '  - 草稿\n\nconst x = 1',
        updated_at: '2026-12-20T00:00:00Z',
      })
      vi.useFakeTimers()
      const Wrapper = defineComponent({
        setup() {
          return () => h(MaterialNoteSplit, { materialId: 'm1', materialName: '资料' })
        },
      })
      const root = createFakeNode('root')
      const app = renderer.createApp(Wrapper)
      app.mount(root)
      apps.push(app)
      await vi.advanceTimersByTimeAsync(0)
      await vi.advanceTimersByTimeAsync(0)

      const textarea = getTextarea(root)
      expect(currentValue(textarea)).toBe('  - 草稿\n\nconst x = 1')

      // 1) Ctrl+B 行内格式 → 走资料自己的 800ms 保存
      const xIndex = currentValue(textarea).indexOf('x')
      select(textarea, xIndex, xIndex + 1)
      expect(pressKey(textarea, { key: 'b', ctrlKey: true }).defaultPrevented).toBe(true)
      await vi.advanceTimersByTimeAsync(0)
      expect(currentValue(textarea)).toContain('**x**')
      expect(materialMock.saveNoteDraft).not.toHaveBeenCalled()

      await vi.advanceTimersByTimeAsync(800)
      expect(materialMock.saveNoteDraft).toHaveBeenCalledTimes(1)
      expect(materialMock.saveNoteDraft).toHaveBeenCalledWith('m1', currentValue(textarea))

      // 2) 列表回车续行 → 800ms 自动保存
      const itemEnd = currentValue(textarea).indexOf('草稿') + 2
      select(textarea, itemEnd, itemEnd)
      pressKey(textarea, { key: 'Enter' })
      await vi.advanceTimersByTimeAsync(0)
      expect(currentValue(textarea)).toContain('  - 草稿\n  - ')
      await vi.advanceTimersByTimeAsync(800)
      expect(materialMock.saveNoteDraft).toHaveBeenCalledTimes(2)
      expect(materialMock.saveNoteDraft).toHaveBeenLastCalledWith('m1', currentValue(textarea))

      // 3) Tab 缩进后 Ctrl+S 立即落盘（不等待 800ms），由父级处理
      select(textarea, 1, 1)
      pressKey(textarea, { key: 'Tab' })
      await vi.advanceTimersByTimeAsync(0)
      expect(currentValue(textarea).startsWith('    - 草稿')).toBe(true)

      pressKey(textarea, { key: 's', ctrlKey: true })
      await vi.advanceTimersByTimeAsync(0)
      expect(materialMock.saveNoteDraft).toHaveBeenCalledTimes(3)
      expect(materialMock.saveNoteDraft).toHaveBeenLastCalledWith('m1', currentValue(textarea))
    })
  })

  describe('E03 查找替换（V06–V09 与 V05 资料分屏查找）', () => {
    function queryInput(root: FakeNode): FakeNode {
      return findOne(root, 'input', '查找内容')
    }
    function replacementInput(root: FakeNode): FakeNode {
      return findOne(root, 'input', '替换内容')
    }
    function barText(root: FakeNode): string {
      return allNodes(getFindBar(root))
        .map((n) => n.text)
        .filter(Boolean)
        .join('|')
    }
    function typeQuery(root: FakeNode, value: string) {
      ;(queryInput(root).props.onInput as (e: unknown) => void)({ target: { value } })
    }
    function typeReplacement(root: FakeNode, value: string) {
      ;(replacementInput(root).props.onInput as (e: unknown) => void)({ target: { value } })
    }
    async function openFindViaKey(textarea: FakeTextarea) {
      const event = pressKey(textarea, { key: 'f', ctrlKey: true })
      await nextTick()
      await nextTick()
      return event
    }

    it('V06 Ctrl/Cmd+F 打开并聚焦查找框、从光标后定位查询首个匹配；再次 Ctrl+F 仅重聚焦；Esc 还原焦点与选区', async () => {
      vi.useFakeTimers()
      const { root, textarea } = mountPanes('foo bar foo')
      select(textarea, 2, 2)
      textarea.focusCalls = 0

      const openEvent = await openFindViaKey(textarea)
      expect(openEvent.defaultPrevented).toBe(true)
      expect(openEvent.propagationStopped).toBe(false)
      expect(queryInput(root).focusCalls).toBe(1)
      // 空查询不匹配、不移动原选区
      expect(barText(root)).toContain('共 0 项')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 2])

      typeQuery(root, 'foo')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('第 2 项，共 2 项')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([8, 11])

      // 再次 Ctrl+F 只重新聚焦查找框，不改动当前匹配选区
      const input = queryInput(root)
      pressKey(textarea, { key: 'f', metaKey: true })
      await nextTick()
      expect(input.focusCalls).toBe(2)
      expect(textarea.focusCalls).toBe(0)
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([8, 11])

      // 查找条内 Esc：阻止冒泡并还原到最初打开前选区 (2,2)
      const esc = makeDomEvent('Escape')
      ;(getFindBar(root).props.onKeydown as (e: unknown) => void)(esc)
      expect(esc.propagationStopped).toBe(true)
      expect(esc.defaultPrevented).toBe(true)
      await nextTick()
      expect(maybeFindBar(root)).toBeUndefined()
      expect(textarea.focusCalls).toBe(1)
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 2])
    })

    it('V06 循环导航：按钮、Enter / Shift+Enter 与回绕，匹配被选中且焦点不离开查找框', async () => {
      vi.useFakeTimers()
      const { root, textarea } = mountPanes('one two one two one')
      select(textarea, 0, 0)
      await openFindViaKey(textarea)
      typeQuery(root, 'one')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()

      expect(barText(root)).toContain('第 1 项，共 3 项')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([0, 3])

      const nextBtn = findOne(root, 'button', '下一个匹配')
      const prevBtn = findOne(root, 'button', '上一个匹配')
      ;(nextBtn.props.onClick as () => void)()
      await nextTick()
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([8, 11])
      expect(barText(root)).toContain('第 2 项，共 3 项')

      ;(nextBtn.props.onClick as () => void)()
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([16, 19])
      // 再下一个回绕到文档开头
      ;(nextBtn.props.onClick as () => void)()
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([0, 3])
      // 上一个再回绕到末尾
      ;(prevBtn.props.onClick as () => void)()
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([16, 19])

      const input = queryInput(root)
      const enter = makeDomEvent('Enter')
      ;(input.props.onKeydown as (e: unknown) => void)(enter)
      expect(enter.defaultPrevented).toBe(true)
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([0, 3])
      ;(input.props.onKeydown as (e: unknown) => void)(makeDomEvent('Enter', { shiftKey: true }))
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([16, 19])
      // 导航全程没有调用 textarea.focus（焦点留在查找框）
      expect(textarea.focusCalls).toBe(0)
    })

    it('V06 中文、emoji、大小写开关、无匹配提示与匹配滚动可见', async () => {
      vi.useFakeTimers()
      const { root, textarea } = mountPanes('中文😀ABC abc 中文')
      select(textarea, 12, 12)
      await openFindViaKey(textarea)
      expect(barText(root)).toContain('共 0 项')
      expect(
        (findOne(root, 'button', '替换当前') as FakeNode).props.disabled,
      ).toBe(true)

      typeQuery(root, 'abc')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('第 1 项，共 2 项')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([4, 7])

      const caseBox = findOne(root, 'input', '区分大小写')
      ;(caseBox.props.onChange as (e: unknown) => void)({ target: { checked: true } })
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('第 1 项，共 1 项')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([8, 11])

      typeQuery(root, '不存在')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('无匹配结果')

      typeQuery(root, '😀')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 4])

      // 长文档：匹配远离可视区时调整 textarea.scrollTop（lineHeight=20, clientHeight=120）
      ;(window as unknown as { getComputedStyle: unknown }).getComputedStyle = () => ({
        lineHeight: '20px',
      })
      const lines = Array.from({ length: 30 }, (_, i) => `line${i}`).join('\n')
      textarea.clientHeight = 120
      textarea.scrollHeight = 600
      textarea.scrollTop = 0
      textarea.value = lines
      ;(textarea.props.onInput as (e: unknown) => void)({ target: { value: lines } })
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      select(textarea, 0, 0)
      typeQuery(root, 'line25')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('第 1 项，共 1 项')
      // line25 行顶 25*20=500，期望 scrollTop = 500 - 120/3 = 460
      expect(textarea.scrollTop).toBe(460)
      expect(textarea.value.slice(textarea.selectionStart, textarea.selectionEnd)).toBe('line25')
    })

    it('V07 替换当前前进到下一处、全部替换提示数量并进入 800ms 自动保存', async () => {
      vi.useFakeTimers()
      const store = useNotesStore()
      store.knowledgePoints = [makePoint()]
      store.selectedPointId = 'kp-1'
      store.note = makeNote('Foo foo foo')
      store.draft.title = '笔记'
      store.draft.content = 'Foo foo foo'
      store.saveStatus = 'saved'

      const Wrapper = defineComponent({
        setup() {
          return () =>
            h(MarkdownEditorPanes, {
              modelValue: store.draft.content,
              'onUpdate:modelValue': (value: string) => store.updateContent(value),
              mode: 'edit',
            })
        },
      })
      const root = createFakeNode('root')
      const app = renderer.createApp(Wrapper)
      app.mount(root)
      apps.push(app)
      const textarea = getTextarea(root)
      select(textarea, 0, 0)

      pressKey(textarea, { key: 'f', ctrlKey: true })
      await vi.advanceTimersByTimeAsync(0)
      typeQuery(root, 'foo')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('第 1 项，共 3 项')

      typeReplacement(root, 'bar')
      await nextTick()

      ;(findOne(root, 'button', '替换当前').props.onClick as (e?: unknown) => void)()
      await nextTick()
      expect(store.draft.content).toBe('bar foo foo')
      expect(store.saveStatus).toBe('dirty')
      expect(textarea.value.slice(textarea.selectionStart, textarea.selectionEnd)).toBe('foo')
      expect(textarea.selectionStart).toBe(4)
      expect(barText(root)).toContain('第 1 项，共 2 项')

      ;(findOne(root, 'button', '全部替换').props.onClick as (e?: unknown) => void)()
      await nextTick()
      expect(store.draft.content).toBe('bar bar bar')
      expect(barText(root)).toContain('已替换 2 处')
      expect(barText(root)).toContain('无匹配结果')
      expect(notesApiMock.saveNote).not.toHaveBeenCalled()

      await vi.advanceTimersByTimeAsync(800)
      expect(notesApiMock.saveNote).toHaveBeenCalledTimes(1)
      expect(notesApiMock.saveNote).toHaveBeenLastCalledWith(
        expect.objectContaining({ content: 'bar bar bar' }),
      )
    })

    it('V07 焦点留在替换框时，连续替换和全部替换只写正文，不把差异文本插入替换词', async () => {
      vi.useFakeTimers()
      const { root, textarea, emitted } = mountPanes('Aa Aa Aa')
      select(textarea, 0, 0)
      await openFindViaKey(textarea)
      typeQuery(root, 'Aa')
      typeReplacement(root, 'B')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)

      const input = replacementInput(root)
      const execCommand = vi.fn((_command: string, _showUi: boolean, text: string) => {
        // WebView2 的 insertText 写入当前焦点所在的输入框。
        typeReplacement(root, String(input.value) + text)
        return true
      })
      vi.stubGlobal('document', { activeElement: input, execCommand })
      for (const label of ['替换当前', '替换当前', '全部替换']) {
        const button = findOne(root, 'button', label)
        ;(button.props.onClick as () => void)()
        await nextTick()
      }
      expect(emitted).toEqual(['B Aa Aa', 'B B Aa', 'B B B'])
      expect(input.value).toBe('B')
      expect(execCommand).not.toHaveBeenCalled()
    })

    it.each(['替换当前', '全部替换'])('V08 %s 后无匹配时焦点回到查找框，Esc 恢复选区并清空本次输入', async (label) => {
      vi.useFakeTimers()
      const { root, textarea } = mountPanes('Aa example')
      select(textarea, 3, 6)
      await openFindViaKey(textarea)
      typeQuery(root, 'Aa')
      typeReplacement(root, 'Bb')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)

      const query = queryInput(root)
      const before = query.focusCalls
      const button = findOne(root, 'button', label)
      ;(button.props.onClick as () => void)()
      await nextTick()
      expect(button.props.disabled).toBe(true)
      expect(query.focusCalls).toBe(before + 1)
      const esc = makeDomEvent('Escape')
      ;(getFindBar(root).props.onKeydown as (event: unknown) => void)(esc)
      await nextTick()
      expect(esc.propagationStopped).toBe(true)
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([3, 6])
      await openFindViaKey(textarea)
      expect(queryInput(root).value).toBe('')
      expect(replacementInput(root).value).toBe('')
    })

    it('V07 全部替换字面插入 $ 字符；空查询不匹配且禁用替换、即使触发也不改文', async () => {
      vi.useFakeTimers()
      const { root, model, textarea } = mountPanes('foo foo')
      await openFindViaKey(textarea)
      typeQuery(root, 'foo')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      typeReplacement(root, '$&')
      await nextTick()
      ;(findOne(root, 'button', '全部替换').props.onClick as (e?: unknown) => void)()
      expect(model.value).toBe('$& $&')

      typeQuery(root, '')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      const replaceAll = findOne(root, 'button', '全部替换')
      expect(replaceAll.props.disabled).toBe(true)
      ;(replaceAll.props.onClick as (e?: unknown) => void)()
      expect(model.value).toBe('$& $&')
    })

    it('V08 查找条/编辑区 Esc 不触发抽屉关闭且不进入 Tab 放行；关闭按钮与禁用行为正确', async () => {
      const { root, textarea, disabledRef, panesRef } = mountPanes('abcd')
      // 模拟原生 DOM 冒泡：若组件未 stopPropagation，则到达外层（NotesView 根节点 Esc 关抽屉）
      let drawerCloseCount = 0
      function nativeBubbleToRoot(event: { key: string; propagationStopped: boolean }) {
        if (!event.propagationStopped && event.key === 'Escape') drawerCloseCount += 1
      }

      select(textarea, 1, 3)
      await openFindViaKey(textarea)

      // 1) 查找条打开时编辑区 Esc 关闭查找条并阻止冒泡（抽屉不关、Tab 放行不激活）
      const escInEditor = pressKey(textarea, { key: 'Escape' })
      nativeBubbleToRoot(escInEditor)
      expect(escInEditor.defaultPrevented).toBe(true)
      expect(escInEditor.propagationStopped).toBe(true)
      expect(drawerCloseCount).toBe(0)
      await nextTick()
      expect(maybeFindBar(root)).toBeUndefined()
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([1, 3])

      // 关闭查找条的 Esc 不设置 Tab 放行 → 下一次 Tab 仍用于缩进（非空选区替换为 2 空格）
      expect(pressKey(textarea, { key: 'Tab' }).defaultPrevented).toBe(true)
      await nextTick()
      expect(textarea.value).toBe('a  d')

      // 2) 还原原文后用关闭按钮还原选区
      textarea.value = 'abcd'
      select(textarea, 2, 4)
      await openFindViaKey(textarea)
      ;(findOne(root, 'button', '关闭查找替换').props.onClick as () => void)()
      await nextTick()
      expect(maybeFindBar(root)).toBeUndefined()
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([2, 4])

      // 3) 查找条内输入法组合 Esc：只阻止冒泡不关闭；普通 Esc 关闭且不触发抽屉
      await openFindViaKey(textarea)
      const barKeydown = getFindBar(root).props.onKeydown as (e: unknown) => void
      const imeEsc = makeDomEvent('Escape', { isComposing: true })
      barKeydown(imeEsc)
      nativeBubbleToRoot(imeEsc)
      expect(maybeFindBar(root)).toBeDefined()
      const plainEsc = makeDomEvent('Escape')
      barKeydown(plainEsc)
      nativeBubbleToRoot(plainEsc)
      await nextTick()
      expect(maybeFindBar(root)).toBeUndefined()
      expect(drawerCloseCount).toBe(0)

      // 4) 查找词输入法组合 Enter 不触发导航
      panesRef.value?.openFind()
      await nextTick()
      ;(queryInput(root).props.onKeydown as (e: unknown) => void)(
        makeDomEvent('Enter', { isComposing: true }),
      )

      // 5) disabled 变为 true 时自动关闭查找条
      disabledRef.value = true
      await nextTick()
      expect(maybeFindBar(root)).toBeUndefined()
    })

    it('V09 正文继续输入、外部恢复缩短文本后匹配重算，无焦点循环与越界', async () => {
      vi.useFakeTimers()
      const { root, model, textarea } = mountPanes('abc abc abc abc')
      await openFindViaKey(textarea)
      typeQuery(root, 'abc')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()

      // 跳到最后一项（上一个从索引 0 回绕到索引 3）
      ;(findOne(root, 'button', '上一个匹配').props.onClick as () => void)()
      await nextTick()
      expect(barText(root)).toContain('第 4 项，共 4 项')

      // 外部修改（历史恢复/制卡/导入）缩短正文，匹配数变少 → 索引收敛到范围内
      model.value = 'abc'
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('第 1 项，共 1 项')
      expect(textarea.selectionEnd).toBeLessThanOrEqual(textarea.value.length)

      // 用户在编辑区继续输入：匹配重算但不抢焦点、不覆盖用户刚移动的选区
      const textareaFocusCalls = textarea.focusCalls
      textarea.value = 'abc abc abc'
      select(textarea, 5, 5)
      ;(textarea.props.onInput as (e: unknown) => void)({ target: { value: 'abc abc abc' } })
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('共 3 项')
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([5, 5])
      expect(textarea.focusCalls).toBe(textareaFocusCalls)
    })

    it('V05 资料分屏共享查找替换且自动保存正常，切换资料关闭查找条', async () => {
      materialMock.noteDraft.mockImplementation(async (id: string) => ({
        content: id === 'm1' ? '草稿 草稿' : '第二份草稿',
        updated_at: '2026-12-20T00:00:00Z',
      }))
      vi.useFakeTimers()
      const currentId = ref('m1')
      const Wrapper = defineComponent({
        setup() {
          return () => h(MaterialNoteSplit, { materialId: currentId.value, materialName: '资料' })
        },
      })
      const root = createFakeNode('root')
      const app = renderer.createApp(Wrapper)
      app.mount(root)
      apps.push(app)
      await vi.advanceTimersByTimeAsync(0)
      await vi.advanceTimersByTimeAsync(0)

      const textarea = getTextarea(root)
      select(textarea, 0, 0)
      await openFindViaKey(textarea)
      typeQuery(root, '草稿')
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(barText(root)).toContain('共 2 项')
      typeReplacement(root, '笔记')
      await nextTick()
      ;(findOne(root, 'button', '全部替换').props.onClick as (e?: unknown) => void)()
      expect(currentValue(textarea)).toBe('笔记 笔记')

      await vi.advanceTimersByTimeAsync(800)
      expect(materialMock.saveNoteDraft).toHaveBeenCalledWith('m1', '笔记 笔记')

      // 再次打开查找并输入后切换资料 → 查找条关闭
      await openFindViaKey(textarea)
      typeQuery(root, '笔记')
      currentId.value = 'm2'
      await nextTick()
      await vi.advanceTimersByTimeAsync(0)
      await vi.advanceTimersByTimeAsync(0)
      expect(maybeFindBar(root)).toBeUndefined()
      expect(currentValue(textarea)).toBe('第二份草稿')
    })
  })

  describe('E04 大纲与标题跳转（V10–V12、V05 与 D7/D8）', () => {
    function maybeOutlinePanel(root: FakeNode): FakeNode | undefined {
      return allNodes(root).find(
        (node) => node.type === 'div' && node.props['aria-label'] === '文章目录',
      )
    }

    function getOutlinePanel(root: FakeNode): FakeNode {
      const panel = maybeOutlinePanel(root)
      if (!panel) throw new Error('目录面板未打开')
      return panel
    }

    function outlineButtons(root: FakeNode): FakeNode[] {
      return allNodes(root).filter(
        (node) => node.type === 'button' && hasClass(node, 'outline-item'),
      )
    }

    function currentHeadings(root: FakeNode): string[] {
      return outlineButtons(root)
        .filter((node) => node.props['aria-current'] === 'location')
        .map(textOfAll)
    }

    function clickToggle(root: FakeNode) {
      const toggle = findOne(root, 'button', '目录')
      expect(toggle.style.display).not.toBe('none')
      ;(toggle.props.onClick as (e?: unknown) => void)()
      return toggle
    }

    function escapeOutline(root: FakeNode) {
      const panel = getOutlinePanel(root)
      const esc = makeDomEvent('Escape', { target: panel })
      ;(panel.props.onKeydown as (e: unknown) => void)(esc)
      return esc
    }

    function outlinePointer(root: FakeNode, action: 'enter' | 'leave', pointerType = 'mouse', buttons = 0) {
      const dock = findOne(root, 'button', '目录').parent!
      const handler = dock.props[action === 'enter' ? 'onPointerenter' : 'onPointerleave']
      ;(handler as (e: unknown) => void)({ pointerType, buttons })
    }

    it('侧栏大纲与浮动目录互斥，跳转与防抖刷新共享定位且不占用选区菜单', async () => {
      vi.useFakeTimers()
      const { root, textarea, model, outlineTarget } = mountPanes('## 概述\n正文\n### 示例')
      clickToggle(root)
      await nextTick()
      expect(outlineButtons(root)).toHaveLength(2)
      const target = createFakeNode('aside')
      outlineTarget.value = target as unknown as HTMLElement
      await nextTick()
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()
      expect(outlineButtons(target)).toHaveLength(2)
      ;(outlineButtons(target)[1].props.onClick as () => void)()
      await nextTick()
      expect(textarea.selectionStart).toBe(model.value.indexOf('### 示例'))
      expect(currentHeadings(target)).toEqual(['示例'])
      select(textarea, 3, 5)
      ;(findOne(root, 'button', '选区操作').props.onClick as () => void)()
      await nextTick()
      expect(allNodes(root).some(node => hasClass(node, 'selection-menu'))).toBe(true)
      model.value = '## 更新'
      await nextTick()
      expect(outlineButtons(target)).toHaveLength(2)
      await vi.advanceTimersByTimeAsync(150)
      expect(outlineButtons(target).map(textOfAll)).toEqual(['更新'])
      outlineTarget.value = null
      await nextTick()
      expect(maybeOutlinePanel(target)).toBeUndefined()
      clickToggle(root)
      await nextTick()
      expect(outlineButtons(root).map(textOfAll)).toEqual(['更新'])
    })

    it('悬浮目录不占工具栏，短暂经过、拖选和触屏接触不展开，停留后展开且不抢焦点', async () => {
      vi.useFakeTimers()
      const { root, textarea } = mountPanes('# 概述\n## 示例')
      expect(allNodes(root).some((node) => hasClass(node, 'editor-toolbar'))).toBe(false)
      const toggle = findOne(root, 'button', '目录')
      expect(allNodes(toggle).filter((node) => hasClass(node, 'outline-stroke'))).toHaveLength(5)
      outlinePointer(root, 'enter')
      await vi.advanceTimersByTimeAsync(80)
      outlinePointer(root, 'leave')
      await vi.advanceTimersByTimeAsync(300)
      expect(maybeOutlinePanel(root)).toBeUndefined()
      outlinePointer(root, 'enter', 'touch')
      outlinePointer(root, 'enter', 'mouse', 1)
      await vi.advanceTimersByTimeAsync(300)
      expect(maybeOutlinePanel(root)).toBeUndefined()

      outlinePointer(root, 'enter')
      await vi.advanceTimersByTimeAsync(160)
      expect(outlineButtons(root)).toHaveLength(2)
      expect(toggle.props['aria-expanded']).toBe(true)
      expect(toggle.style.display).toBe('none')
      // 短暂移出再移回时保持展开。
      outlinePointer(root, 'leave')
      await vi.advanceTimersByTimeAsync(100)
      outlinePointer(root, 'enter')
      await vi.advanceTimersByTimeAsync(250)
      expect(maybeOutlinePanel(root)).toBeDefined()
      outlinePointer(root, 'leave')
      await vi.advanceTimersByTimeAsync(200)
      expect(maybeOutlinePanel(root)).toBeUndefined()
      expect(toggle.style.display).not.toBe('none')
      expect(textarea.focusCalls).toBe(0)
    })

    it('点击展开后隐藏入口，移出仍保持展开，面板上按 Esc 恢复入口并阻止冒泡', async () => {
      vi.useFakeTimers()
      const { root, textarea } = mountPanes('# 标题')
      const focusEditor = vi.spyOn(textarea, 'focus')
      outlinePointer(root, 'enter')
      await vi.advanceTimersByTimeAsync(50)
      const toggle = clickToggle(root)
      outlinePointer(root, 'leave')
      await vi.advanceTimersByTimeAsync(300)
      expect(maybeOutlinePanel(root)).toBeDefined()
      expect(toggle.style.display).toBe('none')
      const esc = escapeOutline(root)
      await nextTick()
      expect(esc.propagationStopped).toBe(true)
      expect(toggle.props['aria-expanded']).toBe(false)
      expect(toggle.style.display).not.toBe('none')
      expect(focusEditor).toHaveBeenCalledWith({ preventScroll: true })
    })

    it('切换笔记、禁用或点击开关时取消尚未触发的悬停展开', async () => {
      vi.useFakeTimers()
      const { root, panesRef, disabledRef } = mountPanes('# 标题')
      outlinePointer(root, 'enter')
      panesRef.value?.closeOutline(false)
      await vi.advanceTimersByTimeAsync(300)
      expect(maybeOutlinePanel(root)).toBeUndefined()
      outlinePointer(root, 'enter')
      disabledRef.value = true
      await nextTick()
      disabledRef.value = false
      await vi.advanceTimersByTimeAsync(300)
      expect(maybeOutlinePanel(root)).toBeUndefined()
      outlinePointer(root, 'enter')
      clickToggle(root)
      await nextTick()
      escapeOutline(root)
      await vi.advanceTimersByTimeAsync(300)
      expect(maybeOutlinePanel(root)).toBeUndefined()
    })

    it('V11 目录按钮在三种模式可用、aria-expanded 与空态正确，Esc 关闭还原焦点且不进入 Tab 放行', async () => {
      const { root, modeRef, textarea } = mountPanes('正文，没有标题')
      const toggle = findOne(root, 'button', '目录')
      expect(toggle.props['aria-expanded']).toBe(false)
      expect(toggle.props['aria-label']).toBe('目录')

      clickToggle(root)
      await nextTick()
      expect(toggle.props['aria-expanded']).toBe(true)
      const panel = getOutlinePanel(root)
      expect(panel.props.role).toBe('region')
      expect(allNodes(panel).some((n) => textOfAll(n).includes('暂无标题'))).toBe(true)
      expect(outlineButtons(root)).toHaveLength(0)

      // 面板内 Esc：阻止冒泡（不触发抽屉）并把焦点还给 textarea
      const textareaFocusBefore = textarea.focusCalls
      const esc = makeDomEvent('Escape')
      ;(panel.props.onKeydown as (e: unknown) => void)(esc)
      expect(esc.propagationStopped).toBe(true)
      expect(esc.defaultPrevented).toBe(true)
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()
      expect(toggle.props['aria-expanded']).toBe(false)
      expect(textarea.focusCalls).toBe(textareaFocusBefore + 1)

      // Esc 关闭目录后下一次 Tab 仍用于缩进（未设置 Tab 放行）
      select(textarea, 0, 0)
      expect(pressKey(textarea, { key: 'Tab' }).defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea).startsWith('  ')).toBe(true)

      // 预览模式同样可打开目录
      modeRef.value = 'preview'
      await nextTick()
      clickToggle(root)
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeDefined()
      expect(toggle.props['aria-expanded']).toBe(true)
    })

    it.each(['edit', 'split'] as const)('%s 打开目录跟随当前视口，滚动、关闭再打开不移动正文和光标', async (mode) => {
      const source = Array.from({ length: 40 }, (_, i) => `## 小节 ${i}\n正文`).join('\n')
      const { root, textarea } = mountPanes(source, { mode })
      window.getComputedStyle = () => ({ lineHeight: '20px' }) as CSSStyleDeclaration
      textarea.clientHeight = 200
      textarea.scrollHeight = 1600
      textarea.scrollTop = 825
      select(textarea, 0, 5)
      clickToggle(root)
      await nextTick()
      expect(currentHeadings(root)).toEqual(['小节 20'])
      expect(textarea.scrollTop).toBe(825)
      expect([textarea.selectionStart, textarea.selectionEnd]).toEqual([0, 5])
      expect(textarea.focusCalls).toBe(0)

      textarea.scrollTop = 1400
      ;(textarea.props.onScroll as (e: unknown) => void)({ currentTarget: textarea })
      await nextTick()
      expect(currentHeadings(root)).toEqual(['小节 39'])
      escapeOutline(root)
      await nextTick()
      textarea.scrollTop = 0
      clickToggle(root)
      await nextTick()
      expect(currentHeadings(root)).toEqual(['小节 0'])
    })

    it('预览按标题的实际位置高亮，标题同名时也只选中当前位置对应的一项', async () => {
      const { root, panesRef } = mountPanes('# 开头\n## 说明\n正文\n## 说明', { mode: 'preview' })
      const preview = panesRef.value!.preview!
      Object.assign(preview, {
        clientHeight: 240, scrollHeight: 1800, scrollTop: 650,
        getBoundingClientRect: () => ({ top: 100 }),
        querySelectorAll: () => [20, 620, 1200].map((top) => ({
          getBoundingClientRect: () => ({ top: 100 + top - preview.scrollTop }),
        })),
      })
      clickToggle(root)
      await nextTick()
      expect(preview.scrollTop).toBe(650)
      expect(currentHeadings(root)).toEqual(['说明'])
      expect(outlineButtons(root)[1].props['aria-current']).toBe('location')
      preview.scrollTop = 1200
      const node = preview as unknown as FakeNode
      ;(node.props.onScroll as (e: unknown) => void)({ currentTarget: preview })
      await nextTick()
      expect(currentHeadings(root)).toEqual(['说明'])
      expect(outlineButtons(root)[2].props['aria-current']).toBe('location')
    })

    it('V11 编辑 / 分屏点击目录项跳标题行首、聚焦并滚动可见且面板保持打开；编辑区 Esc 优先关查找再关目录', async () => {
      const lines = Array.from({ length: 45 }, (_, i) => `段落 ${i}`)
      lines[0] = '# 第一章'
      lines[40] = '## 目标标题'
      const initial = lines.join('\n')
      const { root, textarea, modeRef } = mountPanes(initial)
      ;(window as unknown as { getComputedStyle: unknown }).getComputedStyle = () => ({
        lineHeight: '20px',
      })
      textarea.clientHeight = 90
      textarea.scrollHeight = 2000
      textarea.scrollTop = 0

      clickToggle(root)
      await nextTick()
      const buttons = outlineButtons(root)
      expect(buttons).toHaveLength(2)
      ;(buttons[1].props.onClick as (e?: unknown) => void)()
      await nextTick()

      const expectedOffset = lines.slice(0, 40).reduce((sum, line) => sum + line.length + 1, 0)
      expect(textarea.selectionStart).toBe(expectedOffset)
      expect(textarea.selectionEnd).toBe(expectedOffset)
      expect(textarea.focusCalls).toBe(1)
      // 40*20=800 行顶，期望 scrollTop = 800 - 90/3 = 770
      expect(textarea.scrollTop).toBe(770)
      expect(currentHeadings(root)).toEqual(['目标标题'])
      escapeOutline(root)
      await nextTick()
      clickToggle(root)
      await nextTick()
      expect(currentHeadings(root)).toEqual(['目标标题'])
      expect(currentValue(textarea)).toBe(initial)
      expect(maybeOutlinePanel(root)).toBeDefined()

      // 连续点击第 0 项回到第一行行首
      ;(outlineButtons(root)[0].props.onClick as (e?: unknown) => void)()
      expect(textarea.selectionStart).toBe(0)
      expect(textarea.selectionEnd).toBe(0)

      // 查找与目录同时打开时，编辑区 Esc 先关查找条且保留目录
      modeRef.value = 'split'
      await nextTick()
      pressKey(textarea, { key: 'f', ctrlKey: true })
      await nextTick()
      expect(maybeFindBar(root)).toBeDefined()
      expect(maybeOutlinePanel(root)).toBeDefined()

      const esc1 = pressKey(textarea, { key: 'Escape' })
      expect(esc1.defaultPrevented).toBe(true)
      expect(esc1.propagationStopped).toBe(true)
      await nextTick()
      expect(maybeFindBar(root)).toBeUndefined()
      expect(maybeOutlinePanel(root)).toBeDefined()

      // 第二次 Esc 关闭目录并阻止冒泡，不进入 Tab 放行
      const esc2 = pressKey(textarea, { key: 'Escape' })
      expect(esc2.defaultPrevented).toBe(true)
      expect(esc2.propagationStopped).toBe(true)
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()

      select(textarea, 2, 2)
      expect(pressKey(textarea, { key: 'Tab' }).defaultPrevented).toBe(true)
      await nextTick()
      expect(currentValue(textarea)[2] === ' ' || currentValue(textarea).startsWith('  ')).toBe(true)

      // 两者均关闭时 Esc 保持原生冒泡与 Tab 放行（D3）
      const esc3 = pressKey(textarea, { key: 'Escape' })
      expect(esc3.defaultPrevented).toBe(false)
      expect(esc3.propagationStopped).toBe(false)
      expect(pressKey(textarea, { key: 'Tab' }).defaultPrevented).toBe(false)
    })

    it('V11 预览模式点击目录按序滚动预览容器到对应标题，越界索引不抛错', async () => {
      const source = '# 甲\n正文\n## 乙\n正文\n### 丙\n正文'
      const { root } = mountPanes(source, { mode: 'preview' })
      clickToggle(root)
      await nextTick()

      const previewPane = allNodes(root).find((n) => hasClass(n, 'note-pane--preview'))
      if (!previewPane) throw new Error('未找到预览面板')
      const container = previewPane.children.find((n) => hasClass(n, 'note-pane__inner'))
      if (!container) throw new Error('未找到预览滚动容器')

      const tops = [300, 600, 900]
      const fakeHeadings = tops.map((top) => ({
        getBoundingClientRect: () => ({ top }),
        offsetTop: top,
      }))
      const mutable = container as unknown as Record<string, unknown>
      mutable.querySelectorAll = (selector: string) => {
        expect(selector).toBe('h1, h2, h3, h4, h5, h6')
        return fakeHeadings
      }
      mutable.getBoundingClientRect = () => ({ top: 100 })
      mutable.scrollTop = 20

      const buttons = outlineButtons(root)
      expect(buttons).toHaveLength(3)
      // 第 3 个标题绝对偏移 = 900 - 100 + 20 = 820
      ;(buttons[2].props.onClick as (e?: unknown) => void)()
      expect(mutable.scrollTop).toBe(820)
      // 连续点击第 1 个标题：300 - 100 + 820 = 1020（基于最新 scrollTop 换算）
      ;(outlineButtons(root)[0].props.onClick as (e?: unknown) => void)()
      expect(mutable.scrollTop).toBe(1020)
      expect(maybeOutlinePanel(root)).toBeDefined()

      // querySelectorAll 不足对应下标时静默忽略
      mutable.querySelectorAll = () => []
      expect(() => (outlineButtons(root)[0].props.onClick as (e?: unknown) => void)()).not.toThrow()
      expect(mutable.scrollTop).toBe(1020)

      // D7/D8：renderMarkdown 输出完全不变
      expect(renderMarkdown(source)).toContain('<h1>甲</h1>')
      expect(renderMarkdown('# 标题')).toBe('<h1>标题</h1>\n')
    })

    it('V11/V12 点击外部或按 Esc 收起目录，内部点击不误关；正文 150ms 防抖刷新大纲', async () => {
      const docListeners: Record<string, Array<(e: unknown) => void>> = {}
      const fakeDocument = {
        addEventListener(name: string, fn: (e: unknown) => void) {
          ;(docListeners[name] ??= []).push(fn)
        },
        removeEventListener(name: string, fn: (e: unknown) => void) {
          const list = docListeners[name] ?? []
          const index = list.indexOf(fn)
          if (index >= 0) list.splice(index, 1)
        },
      }
      vi.stubGlobal('document', fakeDocument)

      const { root, model, textarea, panesRef } = mountPanes('# 旧标题\n正文')
      const fireMousedown = (target: unknown) => {
        for (const fn of (docListeners.mousedown ?? []).slice()) fn({ target })
      }

      clickToggle(root)
      await nextTick()
      expect(docListeners.mousedown).toHaveLength(1)

      // 面板内的 mousedown 不关闭
      fireMousedown(outlineButtons(root)[0])
      fireMousedown(getOutlinePanel(root))
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeDefined()

      // 外部 mousedown 关闭面板并移除监听
      fireMousedown(createFakeNode('div'))
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()
      expect(docListeners.mousedown).toHaveLength(0)

      // 正文变化 150ms 防抖重算
      vi.useFakeTimers()
      clickToggle(root)
      await nextTick()
      expect(outlineButtons(root)).toHaveLength(1)
      model.value = '# 新标题\n\n## 新子标题'
      await nextTick()
      await vi.advanceTimersByTimeAsync(100)
      await nextTick()
      expect(outlineButtons(root)).toHaveLength(1)
      await vi.advanceTimersByTimeAsync(50)
      await nextTick()
      expect(outlineButtons(root)).toHaveLength(2)
      expect(textOfAll(outlineButtons(root)[0])).toContain('新标题')
      expect(textOfAll(outlineButtons(root)[1])).toContain('新子标题')

      // 焦点在标题项时，Esc 收起面板并把焦点还给编辑器
      const esc = makeDomEvent('Escape', { target: outlineButtons(root)[0] })
      ;(getOutlinePanel(root).props.onKeydown as (e: unknown) => void)(esc)
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()
      expect(textarea.focusCalls).toBeGreaterThan(0)
      expect(docListeners.mousedown).toHaveLength(0)

      clickToggle(root)
      await nextTick()
      expect(outlineButtons(root)).toHaveLength(2)
      // NoteWorkspace 切换笔记调用的外部关闭复位接口
      panesRef.value?.closeOutline(false)
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()
    })

    it('V11/V12 编辑器被禁用时目录自动关闭', async () => {
      const { root, disabledRef } = mountPanes('# 标题')
      clickToggle(root)
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeDefined()
      disabledRef.value = true
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()
    })

    function textOfAll(node: FakeNode): string {
      if (node.type === '#comment') return ''
      let text = node.text
      for (const child of node.children) text += textOfAll(child)
      return text
    }

    it('V05 / V12 资料分屏共享目录跳转且 800ms 草稿保存不变，切换资料关闭并复位目录面板', async () => {
      materialMock.noteDraft.mockImplementation(async (id: string) => ({
        content: id === 'm1' ? '# 第一章\n正文\n## 小节' : '# 第二章\n内容',
        updated_at: '2026-12-20T00:00:00Z',
      }))
      vi.useFakeTimers()
      const currentId = ref('m1')
      const Wrapper = defineComponent({
        setup() {
          return () => h(MaterialNoteSplit, { materialId: currentId.value, materialName: '资料' })
        },
      })
      const root = createFakeNode('root')
      const app = renderer.createApp(Wrapper)
      app.mount(root)
      apps.push(app)
      await vi.advanceTimersByTimeAsync(0)
      await vi.advanceTimersByTimeAsync(0)
      await nextTick()

      const textarea = getTextarea(root)
      clickToggle(root)
      await nextTick()
      expect(outlineButtons(root)).toHaveLength(2)

      ;(outlineButtons(root)[1].props.onClick as (e?: unknown) => void)()
      expect(textarea.selectionStart).toBe(currentValue(textarea).indexOf('## 小节'))
      expect(textarea.selectionEnd).toBe(textarea.selectionStart)

      // 修改资料草稿后 800ms 保存机制不变
      const expectedDraft = `${currentValue(textarea)}\n补充`
      ;(textarea.props.onInput as (e: unknown) => void)({
        target: { value: expectedDraft },
      })
      await vi.advanceTimersByTimeAsync(800)
      expect(materialMock.saveNoteDraft).toHaveBeenCalledWith('m1', expectedDraft)

      // 切换资料 → 目录面板关闭并重置
      currentId.value = 'm2'
      await nextTick()
      await vi.advanceTimersByTimeAsync(0)
      await vi.advanceTimersByTimeAsync(0)
      await nextTick()
      expect(maybeOutlinePanel(root)).toBeUndefined()
      expect(findOne(root, 'button', '目录').props['aria-expanded']).toBe(false)
      expect(currentValue(textarea)).toContain('# 第二章')

      clickToggle(root)
      await nextTick()
      expect(outlineButtons(root)).toHaveLength(1)
      expect(textOfAll(outlineButtons(root)[0])).toContain('第二章')
    })
  })
})
