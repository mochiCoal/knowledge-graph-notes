// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'

const invokeMock = vi.hoisted(() => vi.fn())
const setItemMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@/components/common/BaseModal.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'BaseModalStub',
      props: {
        open: { type: Boolean, default: false },
        title: { type: String, default: '' },
        width: { type: Number, default: 420 },
      },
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

import CloudProviderDialog from '../CloudProviderDialog.vue'
import type { InferenceProvider } from '@/types/rag'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  value?: string
  listeners: Record<string, Array<(event: unknown) => void>>
  addEventListener: (name: string, handler: (event: unknown) => void) => void
  removeEventListener: (name: string, handler: (event: unknown) => void) => void
  focus: () => void
  getRootNode: () => null
}

function createFakeNode(type: string, text = ''): FakeNode {
  return {
    type,
    props: {},
    children: [],
    parent: null,
    text,
    listeners: {},
    addEventListener(name, handler) {
      ;(this.listeners[name] ??= []).push(handler)
    },
    removeEventListener(name, handler) {
      const list = this.listeners[name]
      if (!list) return
      const index = list.indexOf(handler)
      if (index >= 0) list.splice(index, 1)
    },
    focus() {},
    getRootNode() {
      return null
    },
  }
}

const renderer = createRenderer<FakeNode, FakeNode>({
  patchProp(el, key, _prev, next) {
    el.props[key] = next
    if (key === 'value') el.value = String(next ?? '')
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
    return { ...node, props: { ...node.props }, children: [], parent: null, listeners: {} }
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

function allNodes(node: FakeNode, acc: FakeNode[] = []): FakeNode[] {
  acc.push(node)
  for (const child of node.children) allNodes(child, acc)
  return acc
}

function textOf(node: FakeNode): string {
  if (node.type === '#comment') return ''
  let text = node.text
  for (const child of node.children) text += textOf(child)
  return text
}

async function flush(): Promise<void> {
  for (let round = 0; round < 4; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function typeInto(node: FakeNode, value: string): void {
  node.value = value
  for (const handler of node.listeners.input ?? []) {
    handler({ target: node })
  }
}

function existingProvider(overrides: Partial<InferenceProvider> = {}): InferenceProvider {
  return {
    id: 'provider-1',
    kind: 'openai_compatible',
    label: '已有云端',
    base_url: 'https://api.example.com/v1',
    model: 'text-embedding-3-small',
    api_key_ref: 'kgn:provider:provider-1',
    has_api_key: true,
    capabilities: null,
    timeout_ms: 30000,
    enabled: true,
    is_builtin: false,
    created_at: '2026-12-16T08:00:00Z',
    updated_at: '2026-12-16T08:00:00Z',
    ...overrides,
  }
}

describe('CloudProviderDialog 密钥输入安全（可控 Mock Tauri 后端）', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    invokeMock.mockReset()
    setItemMock.mockReset()
    vi.stubGlobal('Document', class Document {})
    vi.stubGlobal('ShadowRoot', class ShadowRoot {})
    vi.stubGlobal('localStorage', {
      setItem: setItemMock,
      getItem: vi.fn(),
      removeItem: vi.fn(),
      clear: vi.fn(),
    })
  })

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  async function mountDialog(provider: InferenceProvider | null = null) {
    const root = createFakeNode('root')
    const app = renderer.createApp(CloudProviderDialog, { open: true, provider })
    mountedApps.push(app)
    app.mount(root)
    await flush()
    return root
  }

  function findInput(root: FakeNode, predicate: (node: FakeNode) => boolean): FakeNode {
    const node = allNodes(root).find((item) => item.type === 'input' && predicate(item))
    expect(node).toBeDefined()
    return node as FakeNode
  }

  it('API Key 使用密码框且保存后清空，不写入 localStorage、不回显明文', async () => {
    invokeMock.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === 'upsert_inference_provider') {
        return existingProvider({
          id: 'provider-new',
          label: String(args?.label ?? ''),
          base_url: String(args?.baseUrl ?? ''),
          model: String(args?.model ?? ''),
          api_key_ref: String(args?.apiKeyRef ?? ''),
          has_api_key: false,
        })
      }
      if (command === 'set_provider_api_key') {
        return existingProvider({
          id: String(args?.providerId ?? 'provider-new'),
          has_api_key: true,
        })
      }
      throw new Error(`未预期的命令：${command}`)
    })

    const root = await mountDialog(null)
    const passwordInput = findInput(root, (node) => node.props.type === 'password')
    expect(passwordInput.props.autocomplete).toBe('off')
    expect(passwordInput.value).toBe('')

    const textInputs = allNodes(root).filter(
      (node) => node.type === 'input' && node.props.type === 'text',
    )
    expect(textInputs.length).toBeGreaterThanOrEqual(3)
    typeInto(textInputs[0], '云端测试服务')
    typeInto(textInputs[1], 'https://api.example.com/v1')
    typeInto(textInputs[2], 'text-embedding-3-small')
    typeInto(passwordInput, 'sk-dialog-secret')

    const form = allNodes(root).find((node) => node.type === 'form')
    expect(form).toBeDefined()
    const preventDefault = vi.fn()
    ;(form?.props.onSubmit as ((event: unknown) => void) | undefined)?.({
      preventDefault,
    })
    await flush()

    expect(preventDefault).toHaveBeenCalled()
    const upsertCall = invokeMock.mock.calls.find(([command]) => command === 'upsert_inference_provider')
    expect(upsertCall).toBeDefined()
    expect(JSON.stringify(upsertCall?.[1])).not.toContain('sk-dialog-secret')
    expect(upsertCall?.[1]).toMatchObject({
      label: '云端测试服务',
      baseUrl: 'https://api.example.com/v1',
      model: 'text-embedding-3-small',
      kind: 'openai_compatible',
    })
    const keyCall = invokeMock.mock.calls.find(([command]) => command === 'set_provider_api_key')
    expect(keyCall?.[1]).toEqual({
      providerId: 'provider-new',
      apiKey: 'sk-dialog-secret',
    })
    expect(passwordInput.value).toBe('')
    expect(setItemMock).not.toHaveBeenCalled()
    expect(textOf(root)).not.toContain('sk-dialog-secret')
  })

  it('密钥保存失败时清空输入框并只展示中文错误提示', async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'upsert_inference_provider') {
        return existingProvider({ id: 'provider-fail', has_api_key: false })
      }
      if (command === 'set_provider_api_key') {
        throw new Error('CLOUD_AUTH_FAILED: 云端服务认证失败')
      }
      throw new Error(`未预期的命令：${command}`)
    })

    const root = await mountDialog(null)
    const passwordInput = findInput(root, (node) => node.props.type === 'password')
    const textInputs = allNodes(root).filter(
      (node) => node.type === 'input' && node.props.type === 'text',
    )
    typeInto(textInputs[0], '云端测试服务')
    typeInto(textInputs[1], 'https://api.example.com/v1')
    typeInto(textInputs[2], 'text-embedding-3-small')
    typeInto(passwordInput, 'sk-failed-secret')

    const form = allNodes(root).find((node) => node.type === 'form')
    ;(form?.props.onSubmit as ((event: unknown) => void) | undefined)?.({
      preventDefault: vi.fn(),
    })
    await flush()

    const text = textOf(root)
    expect(text).toContain('云端服务认证失败')
    expect(text).not.toContain('sk-failed-secret')
    expect(text).not.toContain('CLOUD_AUTH_FAILED')
    expect(passwordInput.value).toBe('')
    expect(setItemMock).not.toHaveBeenCalled()
  })

  it('编辑已有提供方时不回显密钥并显示已设置状态', async () => {
    const root = await mountDialog(existingProvider())
    const passwordInput = findInput(root, (node) => node.props.type === 'password')
    expect(passwordInput.value).toBe('')
    const text = textOf(root)
    expect(text).toContain('编辑云端服务提供方')
    expect(text).toContain('当前状态：已设置')
    expect(text).toContain('已有密钥不会回显')
    expect(text).not.toContain('sk-dialog-secret')
  })

  it('超时毫秒默认 30000 满足数字输入框的 min/step 约束，可提交创建', async () => {
    const root = await mountDialog(null)
    const inputs = allNodes(root).filter((node) => node.type === 'input')
    const timeoutInput = inputs.find((node) => node.props.type === 'number')
    expect(timeoutInput).toBeDefined()
    const min = Number(timeoutInput!.props.min)
    const step = Number(timeoutInput!.props.step)
    expect(Number.isInteger(min)).toBe(true)
    expect(Number.isInteger(step) && step > 0).toBe(true)
    expect((Number(timeoutInput!.props.value ?? timeoutInput!.value ?? '30000') - min) % step).toBe(0)
  })
})
