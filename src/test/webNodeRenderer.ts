import { createRenderer } from '@vue/runtime-core'

export interface FakeNode {
  type: string
  tagName: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  style: Record<string, string>
  focusCalls: number
  focus: () => void
  value?: string
  checked?: boolean
  selected?: boolean
  selectedIndex?: number
  listeners: Record<string, Array<(event: unknown) => void>>
  get options(): FakeNode[]
  addEventListener: (name: string, handler: (event: unknown) => void) => void
  removeEventListener: (name: string, handler: (event: unknown) => void) => void
  getRootNode: () => null
}

export function createFakeNode(type: string, text = ''): FakeNode {
  return {
    type,
    tagName: type.toUpperCase(),
    props: {},
    children: [],
    parent: null,
    text,
    style: {},
    focusCalls: 0,
    focus() {
      this.focusCalls += 1
    },
    listeners: {},
    get options() {
      return this.children.filter((child) => child.type === 'option')
    },
    addEventListener(name, handler) {
      ;(this.listeners[name] ??= []).push(handler)
    },
    removeEventListener(name, handler) {
      const list = this.listeners[name]
      if (!list) return
      const index = list.indexOf(handler)
      if (index >= 0) list.splice(index, 1)
    },
    getRootNode() {
      return null
    },
  }
}

export const renderer = createRenderer<FakeNode, FakeNode>({
  patchProp(el, key, _prev, next) {
    el.props[key] = next
    if (key === 'value') el.value = String(next ?? '')
    if (key === 'checked') el.checked = Boolean(next)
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
    return {
      ...node,
      props: { ...node.props },
      style: { ...node.style },
      children: [],
      parent: null,
      listeners: {},
    }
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

export function allNodes(node: FakeNode, acc: FakeNode[] = []): FakeNode[] {
  acc.push(node)
  for (const child of node.children) allNodes(child, acc)
  return acc
}

export function textOf(node: FakeNode): string {
  if (node.type === '#comment') return ''
  let text = node.text
  for (const child of node.children) text += textOf(child)
  return text
}

export async function flush(rounds = 6): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

export function findByText(
  root: FakeNode,
  type: string,
  label: string,
  exact = false,
): FakeNode | undefined {
  return allNodes(root).find((node) => {
    if (node.type !== type) return false
    const text = textOf(node).replace(/\s+/g, ' ').trim()
    return exact ? text === label : text.includes(label)
  })
}

export function findButton(root: FakeNode, label: string, exact = false): FakeNode {
  const node = findByText(root, 'button', label, exact)
  if (!node) throw new Error(`未找到按钮：${label}`)
  return node
}

export function tap(node: FakeNode): void {
  const handler = node.props.onClick
  if (typeof handler !== 'function') throw new Error('节点缺少 onClick')
  ;(handler as (event?: unknown) => void)({ preventDefault() {}, stopPropagation() {} })
}

export function findLink(root: FakeNode, label: string): FakeNode {
  const node = findByText(root, 'a', label)
  if (!node) throw new Error(`未找到链接：${label}`)
  return node
}
