// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, ref } from 'vue'
import { renderMarkdown } from '@/utils/markdown'
import { renderPreviewMarkdown } from '@/utils/markdownPreview'
import { allNodes, createFakeNode, renderer, type FakeNode } from '@/test/webNodeRenderer'
import type { EditorMode } from '@/types'

vi.mock('@/utils/markdownPreview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/utils/markdownPreview')>()
  return {
    renderPreviewMarkdown: vi.fn(actual.renderPreviewMarkdown),
  }
})

import MarkdownEditorPanes from '@/components/notes/MarkdownEditorPanes.vue'

const renderSpy = vi.mocked(renderPreviewMarkdown)

function getTextarea(root: FakeNode): FakeNode & {
  setSelectionRange: (s: number, e: number) => void
  selectionStart: number
  selectionEnd: number
} {
  const node = allNodes(root).find((item) => item.type === 'textarea')
  if (!node) throw new Error('未找到 textarea')
  const el = node as FakeNode & {
    selectionStart?: number
    selectionEnd?: number
    setSelectionRange?: (s: number, e: number) => void
  }
  el.setSelectionRange = (s: number, e: number) => {
    el.selectionStart = s
    el.selectionEnd = e
  }
  el.selectionStart = 0
  el.selectionEnd = 0
  return el as ReturnType<typeof getTextarea>
}

function findArticle(root: FakeNode): FakeNode | undefined {
  return allNodes(root).find((node) => node.type === 'article')
}

const SAMPLES_SOURCE = [
  '首行换行测试',
  '第二行 [链接](https://example.com)',
  '',
  '标签段落 #card',
  '',
  '#card/cloze',
].join('\n')

describe('MarkdownEditorPanes E06 预览防抖（V16 / D10）', () => {
  const apps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    vi.useFakeTimers()
    renderSpy.mockClear()
  })

  afterEach(() => {
    while (apps.length) apps.pop()?.unmount()
    vi.clearAllTimers()
    vi.useRealTimers()
  })

  function mountPanes(initial: string, initialMode: EditorMode) {
    const model = ref(initial)
    const mode = ref<EditorMode>(initialMode)
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(MarkdownEditorPanes, {
            modelValue: model.value,
            'onUpdate:modelValue': (value: string) => {
              model.value = value
            },
            mode: mode.value,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    app.mount(root)
    apps.push(app)
    const textarea = getTextarea(root)
    async function typeText(next: string) {
      textarea.value = next
      textarea.props.value = next
      ;(textarea.props.onInput as (event: unknown) => void)({ target: textarea })
      await nextTick()
    }
    return { root, model, mode, textarea, typeText }
  }

  it('edit 模式输入不触发预览渲染', async () => {
    const { typeText, root } = mountPanes('初始', 'edit')
    expect(renderSpy).toHaveBeenCalledTimes(0)
    await typeText('初始第一笔')
    await typeText('初始第二笔')
    await vi.advanceTimersByTimeAsync(1000)
    expect(renderSpy).toHaveBeenCalledTimes(0)
    expect(findArticle(root)).toBeUndefined()
  })

  it('split 下 150ms 内多次输入只渲染一次并在结束后刷新为最新内容', async () => {
    const { root, typeText } = mountPanes('第一段', 'split')
    // 初次挂载立即渲染 1 次
    expect(renderSpy).toHaveBeenCalledTimes(1)
    renderSpy.mockClear()

    await typeText('第一段甲')
    await vi.advanceTimersByTimeAsync(50)
    await typeText('第一段甲乙')
    await vi.advanceTimersByTimeAsync(50)
    await typeText('第一段甲乙丙')
    // 距最后一次输入 149ms：尚未渲染
    await vi.advanceTimersByTimeAsync(149)
    expect(renderSpy).not.toHaveBeenCalled()

    // 满 150ms：只渲染一次最新内容
    await vi.advanceTimersByTimeAsync(1)
    expect(renderSpy).toHaveBeenCalledTimes(1)
    expect(renderSpy).toHaveBeenLastCalledWith('第一段甲乙丙')
    await nextTick()
    const article = findArticle(root)
    expect(article).toBeDefined()
    expect(article!.props.innerHTML).toBe(renderPreviewMarkdown('第一段甲乙丙'))
  })

  it('从 edit 切入 split / preview 立即渲染最新内容，取消 edit 期间未执行的预览刷新', async () => {
    const { mode, root, typeText } = mountPanes('初始内容', 'edit')
    expect(renderSpy).not.toHaveBeenCalled()

    mode.value = 'split'
    await nextTick()
    expect(renderSpy).toHaveBeenCalledTimes(1)
    expect(findArticle(root)!.props.innerHTML).toBe(renderPreviewMarkdown('初始内容'))
    renderSpy.mockClear()

    await typeText('切走前的输入')
    expect(renderSpy).not.toHaveBeenCalled()
    mode.value = 'preview'
    await nextTick()
    expect(renderSpy).toHaveBeenCalledTimes(1)
    expect(renderSpy).toHaveBeenLastCalledWith('切走前的输入')
    // 切到 preview 前未决的防抖定时器已被取消
    await vi.advanceTimersByTimeAsync(500)
    expect(renderSpy).toHaveBeenCalledTimes(1)
  })

  it('切换笔记或外部正文变化立即渲染，不等待 150ms 防抖', async () => {
    const { model, typeText } = mountPanes('笔记 A 正文', 'split')
    renderSpy.mockClear()

    // 先有一次输入排入防抖，随后立即切换笔记
    await typeText('笔记 A 未保存的输入')
    model.value = '笔记 B 的正文内容'
    await nextTick()
    expect(renderSpy).toHaveBeenCalledTimes(1)
    expect(renderSpy).toHaveBeenLastCalledWith('笔记 B 的正文内容')

    // 推进定时器不会把旧笔记内容写回预览
    await vi.advanceTimersByTimeAsync(1000)
    expect(renderSpy).toHaveBeenCalledTimes(1)
    expect(renderSpy.mock.calls[renderSpy.mock.calls.length - 1][0]).toBe('笔记 B 的正文内容')
  })

  it('最终预览 HTML 与 renderMarkdown 仅差 data-source-line 属性（卡片标签、外链、换行一致）', async () => {
    const { root, mode, model } = mountPanes(SAMPLES_SOURCE, 'preview')
    await nextTick()
    const article = findArticle(root)!
    const html = String(article.props.innerHTML)
    expect(html.replace(/ data-source-line="\d+"/g, '')).toBe(renderMarkdown(SAMPLES_SOURCE))
    expect(html).not.toContain('#card')
    expect(html).toContain('target="_blank"')
    expect(html).toContain('rel="noreferrer noopener"')
    expect(html).toContain('<br>')

    model.value = '## 新标题\n正文'
    mode.value = 'split'
    await nextTick()
    expect(String(findArticle(root)!.props.innerHTML)).toBe(renderPreviewMarkdown('## 新标题\n正文'))
  })

  it('组件卸载时清理预览防抖定时器', async () => {
    const { typeText } = mountPanes('卸载前', 'split')
    renderSpy.mockClear()
    await typeText('卸载前的最后输入')
    apps.pop()!.unmount()
    await vi.advanceTimersByTimeAsync(500)
    expect(renderSpy).not.toHaveBeenCalled()
  })
})
