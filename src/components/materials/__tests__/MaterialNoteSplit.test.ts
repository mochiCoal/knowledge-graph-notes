// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'
import { defineComponent, h, ref } from 'vue'

const materialMock = vi.hoisted(() => ({
  noteDraft: vi.fn(),
  saveNoteDraft: vi.fn(),
}))

vi.mock('@/services/materials', () => ({
  materials: materialMock,
  message: (error: unknown) => (error instanceof Error ? error.message : String(error)),
}))
vi.mock('@/utils/markdown', () => ({ renderMarkdown: (value: string) => value }))
vi.mock('@/components/notes/SaveStatusIndicator.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'StubSaveStatus',
      inheritAttrs: false,
      setup: () => () => null,
    }),
  }
})

import MaterialNoteSplit from '@/components/materials/MaterialNoteSplit.vue'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  style: Record<string, string>
}

function createFakeNode(type: string, text = ''): FakeNode {
  return { type, props: {}, children: [], parent: null, text, style: {} }
}

const renderer = createRenderer<FakeNode, FakeNode>({
  patchProp(el, key, _prev, next) {
    el.props[key] = next
  },
  insert(child, parent, anchor) {
    child.parent = parent
    if (anchor) {
      const index = parent.children.indexOf(anchor)
      if (index >= 0) {
        parent.children.splice(index, 0, child)
        return
      }
    }
    parent.children.push(child)
  },
  remove(child) {
    const parent = child.parent
    if (!parent) return
    const index = parent.children.indexOf(child)
    if (index >= 0) parent.children.splice(index, 1)
    child.parent = null
  },
  createElement(type) {
    return createFakeNode(type)
  },
  createText(text) {
    return createFakeNode('#text', text)
  },
  createComment(text) {
    return createFakeNode('#comment', text)
  },
  setText(node, text) {
    node.text = text
  },
  setElementText(node, text) {
    node.children = []
    node.text = text
  },
  parentNode(node) {
    return node.parent
  },
  nextSibling(node) {
    const parent = node.parent
    if (!parent) return null
    const index = parent.children.indexOf(node)
    return parent.children[index + 1] ?? null
  },
  querySelector() {
    return null
  },
  setScopeId(el, id) {
    el.props[id] = true
  },
  cloneNode(node) {
    return { ...node, props: { ...node.props }, children: [], parent: null }
  },
  insertStaticContent(_content, parent, anchor) {
    const node = createFakeNode('#static')
    node.parent = parent
    if (anchor) {
      const index = parent.children.indexOf(anchor)
      if (index >= 0) {
        parent.children.splice(index, 0, node)
        return [node, node]
      }
    }
    parent.children.push(node)
    return [node, node]
  },
})

function triggerInput(node: FakeNode | undefined, value: string) {
  const handler = node?.props.onInput as ((event: { target: { value: string } }) => void) | undefined
  handler?.({ target: { value } })
}

function allNodes(node: FakeNode, acc: FakeNode[] = []): FakeNode[] {
  acc.push(node)
  for (const child of node.children) allNodes(child, acc)
  return acc
}

async function flush(rounds = 12): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

describe('MaterialNoteSplit 分屏笔记草稿', () => {
  const apps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    ;(globalThis as unknown as { window?: unknown }).window = {
      setTimeout: (handler: () => void, delay: number) => setTimeout(handler, delay),
      clearTimeout: (id: ReturnType<typeof setTimeout>) => clearTimeout(id),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }
    materialMock.noteDraft.mockReset()
    materialMock.saveNoteDraft.mockReset().mockResolvedValue('2026-12-25T00:00:00Z')
  })

  afterEach(() => {
    while (apps.length) apps.pop()?.unmount()
  })

  function mount(id: string) {
    const current = ref(id)
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(MaterialNoteSplit, {
            materialId: current.value,
            materialName: '测试资料',
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    app.mount(root)
    apps.push(app)
    return { current, root }
  }

  it('切换资料前先保存上一份资料的未落盘修改，再加载新资料草稿', async () => {
    materialMock.noteDraft.mockImplementation(async (id: string) =>
      id === 'm1'
        ? { content: '资料一草稿', updated_at: '2026-12-20T00:00:00Z' }
        : { content: '资料二草稿', updated_at: '2026-12-21T00:00:00Z' },
    )
    const { current, root } = mount('m1')
    await flush()

    let textarea = allNodes(root).find((node) => node.type === 'textarea')
    expect(textarea?.props.value).toBe('资料一草稿')

    triggerInput(textarea, '修改后的草稿')
    await flush()
    expect(materialMock.saveNoteDraft).not.toHaveBeenCalled()

    current.value = 'm2'
    await flush()

    expect(materialMock.saveNoteDraft).toHaveBeenCalledTimes(1)
    expect(materialMock.saveNoteDraft).toHaveBeenCalledWith('m1', '修改后的草稿')
    expect(materialMock.noteDraft).toHaveBeenLastCalledWith('m2')
    textarea = allNodes(root).find((node) => node.type === 'textarea')
    expect(textarea?.props.value).toBe('资料二草稿')
  })

  it('关闭分屏组件时立即保存尚未到防抖时间的草稿', async () => {
    materialMock.noteDraft.mockResolvedValue({
      content: '初始内容',
      updated_at: '2026-12-20T00:00:00Z',
    })
    const { root } = mount('m1')
    await flush()

    const textarea = allNodes(root).find((node) => node.type === 'textarea')
    triggerInput(textarea, '关闭前未保存的内容')
    await flush()
    expect(materialMock.saveNoteDraft).not.toHaveBeenCalled()

    apps.pop()?.unmount()
    await flush()
    expect(materialMock.saveNoteDraft).toHaveBeenCalledWith('m1', '关闭前未保存的内容')
  })
})
