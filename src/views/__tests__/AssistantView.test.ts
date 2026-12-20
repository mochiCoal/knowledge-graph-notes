// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createRenderer } from '@vue/runtime-core'

const apiMock = vi.hoisted(() => ({
  listConversations: vi.fn(),
  getConversation: vi.fn(),
  renameConversation: vi.fn(),
  deleteConversation: vi.fn(),
  startRun: vi.fn(),
  cancelRun: vi.fn(),
  applyChatAction: vi.fn(),
  rejectChatAction: vi.fn(),
  undoChatAction: vi.fn(),
}))

const ragMock = vi.hoisted(() => ({
  listInferenceProviders: vi.fn(),
  getBackendSettings: vi.fn(),
  updateBackendSettings: vi.fn(),
}))

const routerMock = vi.hoisted(() => ({
  route: { query: {} as Record<string, unknown> },
  replace: vi.fn(),
  push: vi.fn(),
}))

const focusMock = vi.hoisted(() => vi.fn())

vi.mock('vue-router', () => ({
  useRoute: () => routerMock.route,
  useRouter: () => ({ replace: routerMock.replace, push: routerMock.push }),
}))

vi.mock('@/services/assistant', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/assistant')>()
  return {
    ...actual,
    assistantApi: apiMock,
    listenChatRunStarted: () => Promise.resolve(vi.fn()),
    listenChatDelta: () => Promise.resolve(vi.fn()),
    listenChatStep: () => Promise.resolve(vi.fn()),
    listenChatRunFinished: () => Promise.resolve(vi.fn()),
  }
})

vi.mock('@/services/rag', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/rag')>()
  return { ...actual, ragApi: ragMock }
})

vi.mock('@/components/assistant/AssistantConversationList.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'AssistantConversationListStub',
      inheritAttrs: false,
      setup() {
        return () => h('div', { class: 'stub-conversation-list' })
      },
    }),
  }
})

vi.mock('@/components/assistant/AssistantTopBar.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'AssistantTopBarStub',
      inheritAttrs: false,
      setup() {
        return () => h('div', { class: 'stub-top-bar' })
      },
    }),
  }
})

vi.mock('@/components/assistant/AssistantMessageList.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'AssistantMessageListStub',
      inheritAttrs: false,
      setup() {
        return () => h('div', { class: 'stub-message-list' })
      },
    }),
  }
})

vi.mock('@/components/assistant/AssistantComposer.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'AssistantComposerStub',
      inheritAttrs: false,
      props: {
        modelValue: { type: String, default: '' },
        mode: { type: String, default: 'qa' },
      },
      emits: ['update:modelValue', 'send', 'stop'],
      setup(props, { expose }) {
        expose({ focus: focusMock })
        return () => h('div', { class: 'stub-composer' }, props.modelValue)
      },
    }),
  }
})

vi.mock('@/components/common/BaseModal.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'BaseModalStub',
      inheritAttrs: false,
      setup() {
        return () => null
      },
    }),
  }
})

vi.mock('@/components/common/ConfirmDialog.vue', async () => {
  const { defineComponent } = await import('vue')
  return {
    default: defineComponent({
      name: 'ConfirmDialogStub',
      inheritAttrs: false,
      setup() {
        return () => null
      },
    }),
  }
})

import AssistantView from '@/views/AssistantView.vue'
import { useAssistantStore } from '@/stores/assistant'
import type { InferenceProvider } from '@/types/rag'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  listeners: Record<string, Array<(event: unknown) => void>>
  addEventListener: (name: string, handler: (event: unknown) => void) => void
  removeEventListener: (name: string, handler: (event: unknown) => void) => void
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
    getRootNode() {
      return null
    },
  }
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
  for (let round = 0; round < 6; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

function makeProvider(): InferenceProvider {
  return {
    id: 'p-ollama',
    kind: 'ollama',
    label: '本地 Ollama',
    base_url: 'http://127.0.0.1:11434',
    model: 'qwen2.5:7b',
    api_key_ref: null,
    has_api_key: false,
    capabilities: {},
    timeout_ms: 60000,
    enabled: true,
    is_builtin: true,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
  }
}

describe('AssistantView 路由 query 入口', () => {
  const mountedApps: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    setActivePinia(createPinia())
    routerMock.route.query = {}
    routerMock.replace.mockReset().mockResolvedValue(undefined)
    routerMock.push.mockReset().mockResolvedValue(undefined)
    focusMock.mockReset()
    apiMock.listConversations.mockReset().mockResolvedValue([])
    apiMock.getConversation.mockReset()
    apiMock.renameConversation.mockReset()
    apiMock.deleteConversation.mockReset()
    apiMock.startRun.mockReset()
    apiMock.cancelRun.mockReset()
    apiMock.applyChatAction.mockReset()
    apiMock.rejectChatAction.mockReset()
    apiMock.undoChatAction.mockReset()
    ragMock.listInferenceProviders.mockReset().mockResolvedValue([makeProvider()])
    ragMock.getBackendSettings.mockReset().mockResolvedValue({
      embedding: {
        mode: 'local',
        active_profile_id: 'profile-1',
        auto_update: true,
        chunk_size: 400,
        chunk_overlap: 60,
      },
      retrieval: { routing: 'local_first', cloud_profile_id: null },
      chat: {
        default_provider_id: 'p-ollama',
        routing: 'local_first',
        allow_cloud_fallback: false,
        cloud_enabled: false,
      },
      privacy: {
        local_only_course_ids: [],
        local_only_tag_ids: [],
        cloud_consent_at: '2026-01-01T00:00:00Z',
      },
      index: { batch_size: 16, max_concurrency: 2 },
      usage: { retention_days: 30 },
      index_status: {
        profile_id: 'profile-1',
        status: 'ready',
        is_queryable: true,
        active_generation: 1,
        building_generation: null,
        resumable: false,
        chunk_count: 10,
        last_indexed_at: '2026-01-01T00:00:00Z',
        last_error: null,
        updated_at: '2026-01-01T00:00:00Z',
        active_task: null,
      },
      retrieval_status: {
        routing: 'local_first',
        cloud_profile_id: null,
        local_profile_id: 'profile-1',
        cloud_bound: false,
        cloud_queryable: false,
        cloud_status: null,
        cloud_consent: false,
        cloud_consent_at: null,
        cloud_enabled: false,
        effective_routing: 'local_first',
        degraded_reason: null,
      },
    })
    ragMock.updateBackendSettings.mockReset()
  })

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  it('消费 mode / kp / draft 初始化整理模式、焦点与草稿，并清理 query', async () => {
    routerMock.route.query = {
      mode: 'agent',
      kp: ' kp-1 ',
      draft: ' 整理当前笔记 ',
    }
    const store = useAssistantStore()
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    expect(apiMock.listConversations).toHaveBeenCalledTimes(1)
    expect(store.mode).toBe('agent')
    expect(store.contextKnowledgePointId).toBe('kp-1')
    expect(routerMock.replace).toHaveBeenCalledTimes(1)
    expect(routerMock.replace).toHaveBeenCalledWith({ path: '/assistant' })
    expect(focusMock).toHaveBeenCalled()

    const composer = allNodes(root).find((node) =>
      JSON.stringify(node.props.class ?? '').includes('stub-composer'),
    )
    expect(composer).toBeDefined()
    expect(textOf(composer!)).toBe('整理当前笔记')
  })

  it('无 query 时不清理路由也不覆盖当前草稿', async () => {
    const store = useAssistantStore()
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    expect(store.mode).toBe('qa')
    expect(store.contextKnowledgePointId).toBeNull()
    expect(routerMock.replace).not.toHaveBeenCalled()
    const composer = allNodes(root).find((node) =>
      JSON.stringify(node.props.class ?? '').includes('stub-composer'),
    )
    expect(composer).toBeDefined()
    expect(textOf(composer!)).toBe('')
  })
})
