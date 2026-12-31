// @vitest-environment web-node
import { afterEach, describe, expect, it } from 'vitest'
import { defineComponent, h, nextTick, ref } from 'vue'
import EditorOutlinePanel from '@/components/notes/EditorOutlinePanel.vue'
import type { OutlineItem } from '@/utils/markdownOutline'
import { allNodes, createFakeNode, renderer, type FakeNode } from '@/test/webNodeRenderer'

const SAMPLE_ITEMS: OutlineItem[] = [
  { level: 1, text: '第一章 总纲', line: 0 },
  { level: 3, text: '第三节 细则', line: 8 },
  { level: 2, text: '一个很长的标题'.repeat(30), line: 20 },
]

function findByAriaLabel(root: FakeNode, tag: string, label: string): FakeNode {
  const node = allNodes(root).find(
    (item) => item.type === tag && item.props['aria-label'] === label,
  )
  if (!node) throw new Error(`未找到节点：${tag}[aria-label=${label}]`)
  return node
}

function textOf(node: FakeNode): string {
  if (node.type === '#comment') return ''
  let result = node.text
  for (const child of node.children) result += textOf(child)
  return result
}

function keyEvent(key: string, extra: Record<string, unknown> = {}) {
  return {
    key,
    isComposing: false,
    keyCode: 0,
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

describe('EditorOutlinePanel（V11）', () => {
  const cleanups: Array<() => void> = []

  afterEach(() => {
    while (cleanups.length) cleanups.pop()?.()
  })

  function mountPanel(items: OutlineItem[]) {
    const selected: Array<{ item: OutlineItem; index: number }> = []
    let closeCount = 0
    const panelRef = ref<InstanceType<typeof EditorOutlinePanel> | null>(null)
    const App = defineComponent({
      setup() {
        return () =>
          h(EditorOutlinePanel, {
            ref: panelRef,
            items,
            onSelect: (item: OutlineItem, index: number) => selected.push({ item, index }),
            onClose: () => {
              closeCount += 1
            },
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(App)
    app.mount(root)
    cleanups.push(() => app.unmount())
    return { root, selected, getCloseCount: () => closeCount, panelRef }
  }

  it('标题项为 button、具备可读 aria-label / title，按级别设置缩进，面板具备 region 与 aria-label', async () => {
    const { root, panelRef } = mountPanel(SAMPLE_ITEMS)
    await nextTick()

    const region = findByAriaLabel(root, 'div', '文章目录')
    expect(region.props.role).toBe('region')
    expect(panelRef.value?.root).toBe(region)
    expect(textOf(region)).toBe(SAMPLE_ITEMS.map((item) => item.text).join(''))

    const buttons = allNodes(region).filter((node) => node.type === 'button')
    expect(buttons).toHaveLength(SAMPLE_ITEMS.length)
    expect(buttons[0].props.type).toBe('button')
    expect(buttons[0].props['aria-label']).toBe('跳转到标题：第一章 总纲')
    expect((buttons[0].props.style as Record<string, string>).paddingLeft).toBe('12px')
    expect((buttons[1].props.style as Record<string, string>).paddingLeft).toBe('36px')
    expect(buttons[1].props['aria-label']).toBe('跳转到标题：第三节 细则')
    expect(buttons[2].props.title).toBe(SAMPLE_ITEMS[2].text)
    expect(textOf(buttons[1])).toContain('第三节 细则')
  })

  it('点击标题项发出 select（携带 item 与下标）且不主动关闭', async () => {
    const { root, selected, getCloseCount } = mountPanel(SAMPLE_ITEMS)
    const buttons = allNodes(root).filter(
      (node) => node.type === 'button' && node.props.class === 'outline-item',
    )
    ;(buttons[2].props.onClick as (e?: unknown) => void)()
    expect(selected).toEqual([{ item: SAMPLE_ITEMS[2], index: 2 }])
    expect(getCloseCount()).toBe(0)
  })

  it('空目录显示「暂无标题」且不渲染标题按钮', () => {
    const { root } = mountPanel([])
    expect(textOf(root)).toBe('暂无标题')
    expect(allNodes(root).some((node) => node.type === 'button')).toBe(false)
  })

  it('Esc 阻止冒泡并关闭，输入法组合期间 Esc 只阻止冒泡不关闭', () => {
    const { root, getCloseCount } = mountPanel(SAMPLE_ITEMS)
    const panel = findByAriaLabel(root, 'div', '文章目录')
    const onKeydown = panel.props.onKeydown as (e: unknown) => void

    const composing = keyEvent('Escape', { isComposing: true, keyCode: 229 })
    onKeydown(composing)
    expect(composing.propagationStopped).toBe(true)
    expect(composing.defaultPrevented).toBe(false)
    expect(getCloseCount()).toBe(0)

    const normal = keyEvent('Escape')
    onKeydown(normal)
    expect(normal.propagationStopped).toBe(true)
    expect(normal.defaultPrevented).toBe(true)
    expect(getCloseCount()).toBe(1)
  })
})
