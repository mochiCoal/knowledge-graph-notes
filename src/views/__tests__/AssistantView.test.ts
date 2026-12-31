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

const notesMock = vi.hoisted(() => ({
  getNote: vi.fn(),
  listNotes: vi.fn(),
}))

const composerStub = vi.hoisted(() => ({
  props: null as Record<string, unknown> | null,
  emit: null as ((event: string, ...args: unknown[]) => void) | null,
}))

const topBarStub = vi.hoisted(() => ({
  props: null as Record<string, unknown> | null,
}))

const conversationListStub = vi.hoisted(() => ({
  emit: null as ((event: string, ...args: unknown[]) => void) | null,
}))

const messageListStub = vi.hoisted(() => ({
  emit: null as ((event: string, ...args: unknown[]) => void) | null,
}))

const focusMock = vi.hoisted(() => vi.fn())
const materialList = vi.hoisted(() => vi.fn())
vi.mock('@/services/materials', () => ({ materials: { list: materialList } }))
const focusAtEndMock = vi.hoisted(() => vi.fn())

vi.mock('vue-router', async () => {
  const { reactive } = await import('vue')
  routerMock.route = reactive(routerMock.route)
  return {
    useRoute: () => routerMock.route,
    useRouter: () => ({ replace: routerMock.replace, push: routerMock.push }),
  }
})

vi.mock('@/services/notes', () => ({
  notesApi: {
    getNote: (...args: unknown[]) => notesMock.getNote(...args),
    listNotes: (...args: unknown[]) => notesMock.listNotes(...args),
  },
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
      setup(_props, { emit }) {
        conversationListStub.emit = emit as (event: string, ...args: unknown[]) => void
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
      props: {
        mode: { type: String, default: 'qa' },
        targetNoteTitle: { type: String, default: undefined },
        targetNoteStatus: { type: String, default: undefined },
        targetNoteRecent: { type: Boolean, default: undefined },
      },
      setup(props) {
        topBarStub.props = props as unknown as Record<string, unknown>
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
      setup(_props, { emit }) {
        messageListStub.emit = emit as (event: string, ...args: unknown[]) => void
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
        mentions: { type: Array, default: () => [] },
        materialTask: String,
        mode: { type: String, default: 'qa' },
      },
      emits: ['update:modelValue', 'update:mentions', 'send', 'stop'],
      setup(props, { emit, expose }) {
        composerStub.props = props as unknown as Record<string, unknown>
        composerStub.emit = emit as (event: string, ...args: unknown[]) => void
        expose({ focus: focusMock, focusAtEnd: focusAtEndMock })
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
    focusAtEndMock.mockReset()
    notesMock.getNote.mockReset()
    notesMock.listNotes.mockReset().mockResolvedValue([])
    composerStub.props = null
    composerStub.emit = null
    topBarStub.props = null
    conversationListStub.emit = null
    messageListStub.emit = null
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

  it('单份入口仅按指定课程选资料，无模型也可本地检索且不会新建普通聊天', async () => {
    materialList.mockResolvedValue([{ id: 'f', course_id: 'c', name: '教材' }])
    ragMock.listInferenceProviders.mockResolvedValue([])
    routerMock.route.query = { source: 'materials', material: 'f', course: 'c' }
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()
    expect(materialList).toHaveBeenCalledWith(false)
    expect(composerStub.props?.materialTask).toBe('qa')
    expect(routerMock.replace).toHaveBeenCalledTimes(1)
    expect(composerStub.props?.mode).toBe('qa')
    expect(apiMock.startRun).not.toHaveBeenCalled()
    expect(useAssistantStore().currentConversationId).toBeNull()
  })

  it('同页进入资料再退出，保留历史、知识点、普通草稿与提及', async () => {
    apiMock.getConversation.mockResolvedValue(makeHistoryDetail())
    materialList.mockResolvedValue([{ id: 'f', course_id: 'c', name: '教材' }])
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()
    const store = useAssistantStore()
    conversationListStub.emit?.('select', 'conv-1')
    await flush()
    store.applyRouteQuery('qa', 'kp-1')
    const mentions = [{ noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 }]
    composerStub.emit?.('update:modelValue', '@链表笔记 提问')
    composerStub.emit?.('update:mentions', mentions)
    await flush()
    routerMock.route.query = { source: 'materials', material: 'f', course: 'c' }
    await flush()
    expect(composerStub.props).toMatchObject({ materialTask: 'qa', modelValue: '', mentions: [] })
    composerStub.emit?.('update:modelValue', '资料专用的问题')
    await flush()
    expect(store.currentDetail?.messages).toHaveLength(2)
    conversationListStub.emit?.('select', 'conv-1')
    await flush()
    expect(composerStub.props).toMatchObject({ modelValue: '@链表笔记 提问', mentions })
    expect(store.currentConversationId).toBe('conv-1')
    expect(store.contextKnowledgePointId).toBe('kp-1')
    expect(store.currentDetail?.messages).toHaveLength(2)
    expect(apiMock.startRun).not.toHaveBeenCalled()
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

  it('消费 note 查询目标笔记，生成内联提及草稿、聚焦末尾并展示顶栏目标', async () => {
    routerMock.route.query = {
      mode: 'agent',
      kp: ' kp-1 ',
      note: ' note-a ',
      draft: ' 整理当前笔记 ',
    }
    notesMock.getNote.mockResolvedValue({
      id: 'note-a',
      knowledge_point_id: 'kp-1',
      title: ' 链表笔记 ',
      content: '正文',
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    })
    const store = useAssistantStore()
    store.currentConversationId = 'conv-old'
    const createSpy = vi.spyOn(store, 'createConversation')
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    expect(createSpy).toHaveBeenCalledTimes(1)
    expect(store.currentConversationId).toBeNull()
    expect(notesMock.getNote).toHaveBeenCalledWith('kp-1', 'note-a')
    expect(store.mode).toBe('agent')
    expect(store.contextKnowledgePointId).toBe('kp-1')
    expect(composerStub.props?.modelValue).toBe('@链表笔记 整理当前笔记')
    expect(composerStub.props?.mentions).toEqual([
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
    ])
    expect(focusAtEndMock).toHaveBeenCalled()
    expect(routerMock.replace).toHaveBeenCalledTimes(1)
    expect(routerMock.replace).toHaveBeenCalledWith({ path: '/assistant' })
    expect(topBarStub.props).toMatchObject({
      targetNoteTitle: '链表笔记',
      targetNoteStatus: 'available',
      targetNoteRecent: false,
    })
  })

  it('note 查询失败时不生成假目标，保留草稿文本并提示重新选择', async () => {
    routerMock.route.query = {
      mode: 'agent',
      kp: 'kp-1',
      note: 'note-deleted',
      draft: '整理当前笔记',
    }
    notesMock.getNote.mockRejectedValue(new Error('NOTE_NOT_FOUND'))
    const store = useAssistantStore()
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    expect(notesMock.getNote).toHaveBeenCalledWith('kp-1', 'note-deleted')
    expect(store.mode).toBe('agent')
    expect(composerStub.props?.modelValue).toBe('整理当前笔记')
    expect(composerStub.props?.mentions).toEqual([])
    expect(textOf(root)).toContain('目标笔记已删除或不可用，请重新选择')
    expect(topBarStub.props?.targetNoteTitle).toBeUndefined()
    expect(routerMock.replace).toHaveBeenCalledWith({ path: '/assistant' })
  })

  it('note 缺少 kp 时通过 listNotes 校验有效笔记并默认补全整理草稿', async () => {
    routerMock.route.query = { mode: 'agent', note: 'note-b' }
    notesMock.listNotes.mockResolvedValue([
      {
        id: 'note-b',
        knowledge_point_id: 'kp-2',
        title: '数组笔记',
        excerpt: '正文',
        created_at: '2026-01-01T00:00:00Z',
        updated_at: '2026-01-01T00:00:00Z',
        knowledge_point_title: '线性表',
        course_id: 'course-1',
        course_name: '数据结构',
        character_count: 2,
        tag_names: [],
      },
    ])
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    expect(notesMock.getNote).not.toHaveBeenCalled()
    expect(notesMock.listNotes).toHaveBeenCalled()
    expect(composerStub.props?.modelValue).toBe('@数组笔记 整理当前笔记')
    expect(composerStub.props?.mentions).toEqual([
      { noteId: 'note-b', title: '数组笔记', startOffset: 0, endOffset: 5 },
    ])
    expect(routerMock.replace).toHaveBeenCalledWith({ path: '/assistant' })
  })

  it('发送时携带 mentions，成功后清空草稿与提及并回到无目标状态', async () => {
    routerMock.route.query = {
      mode: 'agent',
      kp: 'kp-1',
      note: 'note-a',
      draft: '整理当前笔记',
    }
    notesMock.getNote.mockResolvedValue({
      id: 'note-a',
      knowledge_point_id: 'kp-1',
      title: '链表笔记',
      content: '正文',
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    })
    apiMock.startRun.mockResolvedValue({
      run_id: 'run-1',
      conversation_id: 'conv-1',
      user_message_id: 'user-1',
      assistant_message_id: 'assistant-1',
    })
    apiMock.getConversation.mockResolvedValue({
      conversation: {
        id: 'conv-1',
        title: '整理：链表笔记',
        provider_id: 'p-ollama',
        created_at: '2026-01-01T00:00:00Z',
        updated_at: '2026-01-01T00:00:00Z',
      },
      messages: [],
      actions: [],
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    composerStub.emit?.('send')
    await flush()

    expect(apiMock.startRun).toHaveBeenCalledTimes(1)
    expect(apiMock.startRun).toHaveBeenCalledWith({
      conversationId: null,
      content: '@链表笔记 整理当前笔记',
      options: expect.objectContaining({
        mode: 'agent',
        providerId: 'p-ollama',
        mentions: [
          { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
        ],
      }),
    })
    expect(composerStub.props?.modelValue).toBe('')
    expect(composerStub.props?.mentions).toEqual([])
    expect(focusMock).toHaveBeenCalled()
  })

  it('发送失败时保留草稿与 mentions', async () => {
    routerMock.route.query = {
      mode: 'agent',
      kp: 'kp-1',
      note: 'note-a',
      draft: '整理当前笔记',
    }
    notesMock.getNote.mockResolvedValue({
      id: 'note-a',
      knowledge_point_id: 'kp-1',
      title: '链表笔记',
      content: '正文',
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    })
    apiMock.startRun.mockRejectedValue(new Error('服务暂不可用'))
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()
    focusMock.mockClear()

    composerStub.emit?.('send')
    await flush()

    expect(apiMock.startRun).toHaveBeenCalledTimes(1)
    expect(composerStub.props?.modelValue).toBe('@链表笔记 整理当前笔记')
    expect(composerStub.props?.mentions).toEqual([
      { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
    ])
    expect(focusMock).not.toHaveBeenCalled()
  })

  it('新建会话清空草稿、mentions 与顶栏目标上下文', async () => {
    routerMock.route.query = {
      mode: 'agent',
      kp: 'kp-1',
      note: 'note-a',
      draft: '整理当前笔记',
    }
    notesMock.getNote.mockResolvedValue({
      id: 'note-a',
      knowledge_point_id: 'kp-1',
      title: '链表笔记',
      content: '正文',
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()
    expect(topBarStub.props?.targetNoteTitle).toBe('链表笔记')

    conversationListStub.emit?.('create')
    await flush()

    expect(composerStub.props?.modelValue).toBe('')
    expect(composerStub.props?.mentions).toEqual([])
    expect(topBarStub.props?.targetNoteTitle).toBeUndefined()
    expect(focusMock).toHaveBeenCalled()
  })

  function makeHistoryDetail(noteStatus: 'available' | 'trashed' = 'available') {
    return {
      conversation: {
        id: 'conv-1',
        title: '历史整理',
        provider_id: 'p-ollama',
        created_at: '2026-01-01T00:00:00Z',
        updated_at: '2026-01-01T00:00:00Z',
      },
      messages: [
        {
          id: 'u-hist',
          conversation_id: 'conv-1',
          role: 'user',
          mode: 'agent',
          content: '@链表笔记 整理当前笔记',
          status: 'complete',
          provider_id: null,
          model: null,
          retrieval_status: 'skipped',
          sources: [],
          error_code: null,
          error_message: null,
          created_at: '2026-01-01T00:00:00Z',
          updated_at: '2026-01-01T00:00:00Z',
          actions: [],
          mentions: [
            {
              id: 'mention-hist',
              message_id: 'u-hist',
              note_id: 'note-a',
              note_title: '链表笔记',
              role: 'target',
              start_offset: 0,
              end_offset: 5,
              note_status: noteStatus,
            },
          ],
        },
        {
          id: 'a-hist',
          conversation_id: 'conv-1',
          role: 'assistant',
          mode: 'agent',
          content: '',
          status: 'error',
          provider_id: 'p-ollama',
          model: 'qwen2.5:7b',
          retrieval_status: 'unavailable',
          sources: [],
          error_code: 'CHAT_TIMEOUT',
          error_message: 'CHAT_TIMEOUT: 请求超时，请稍后重试',
          created_at: '2026-01-01T00:00:00Z',
          updated_at: '2026-01-01T00:00:00Z',
          actions: [],
          mentions: [],
        },
      ],
      actions: [],
    }
  }

  it('历史会话无草稿时以最近目标提及作为顶栏最近整理目标并保留失效状态', async () => {
    apiMock.getConversation.mockResolvedValue(makeHistoryDetail('trashed'))
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    const store = useAssistantStore()
    expect(store.setMode('agent')).toBe(true)
    conversationListStub.emit?.('select', 'conv-1')
    await flush()

    expect(apiMock.getConversation).toHaveBeenCalledWith('conv-1')
    expect(topBarStub.props).toMatchObject({
      targetNoteTitle: '链表笔记',
      targetNoteStatus: 'trashed',
      targetNoteRecent: true,
    })
  })

  it('草稿非空时不回退历史整理目标', async () => {
    routerMock.route.query = {
      mode: 'agent',
      kp: 'kp-1',
      draft: '整理新的问题',
    }
    apiMock.getConversation.mockResolvedValue(makeHistoryDetail('available'))
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    conversationListStub.emit?.('select', 'conv-1')
    await flush()

    expect(apiMock.getConversation).toHaveBeenCalledWith('conv-1')
    expect(topBarStub.props?.targetNoteTitle).toBeUndefined()
  })

  it('重试错误助手消息时携带原用户 mention 发起新运行', async () => {
    apiMock.getConversation.mockResolvedValue(makeHistoryDetail('available'))
    apiMock.startRun.mockResolvedValue({
      run_id: 'run-retry',
      conversation_id: 'conv-1',
      user_message_id: 'u-retry',
      assistant_message_id: 'a-retry',
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(AssistantView)
    mountedApps.push(app)
    app.mount(root)
    await flush()

    const store = useAssistantStore()
    expect(store.setMode('agent')).toBe(true)
    conversationListStub.emit?.('select', 'conv-1')
    await flush()
    expect(topBarStub.props).toMatchObject({
      targetNoteTitle: '链表笔记',
      targetNoteStatus: 'available',
      targetNoteRecent: true,
    })

    messageListStub.emit?.('retry', 'a-hist')
    await flush()

    expect(apiMock.startRun).toHaveBeenCalledTimes(1)
    expect(apiMock.startRun).toHaveBeenCalledWith({
      conversationId: 'conv-1',
      content: '@链表笔记 整理当前笔记',
      options: expect.objectContaining({
        mode: 'agent',
        providerId: 'p-ollama',
        mentions: [
          { noteId: 'note-a', title: '链表笔记', startOffset: 0, endOffset: 5 },
        ],
      }),
    })
  })
})
