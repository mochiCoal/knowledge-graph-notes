// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'
import { defineComponent, h, reactive } from 'vue'
import { createPinia, setActivePinia } from 'pinia'

const apiMock = vi.hoisted(() => ({
  startGeneration: vi.fn(),
  cancelGeneration: vi.fn(),
  getProposal: vi.fn(),
  applyProposal: vi.fn(),
  rejectProposal: vi.fn(),
  undoProposal: vi.fn(),
}))

const ragMock = vi.hoisted(() => ({
  listInferenceProviders: vi.fn(),
  getBackendSettings: vi.fn(),
}))

const listenerMock = vi.hoisted(() => ({
  handlers: [] as Array<(event: unknown) => void>,
}))

const notesStoreMock = vi.hoisted(() => ({
  note: null as null | {
    id: string
    knowledge_point_id: string
    title: string
    content: string
    created_at: string
    updated_at: string
  },
  draft: { title: '', content: '' },
  flushSave: vi.fn(),
  applyRestoredNote: vi.fn(),
}))

vi.mock('@/services/aiCards', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/aiCards')>()
  return {
    ...actual,
    aiCardsApi: apiMock,
    listenAiCardGenerationFinished: (handler: (event: unknown) => void) => {
      listenerMock.handlers.push(handler)
      return Promise.resolve(vi.fn())
    },
  }
})

vi.mock('@/services/rag', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/rag')>()
  return {
    ...actual,
    ragApi: ragMock,
  }
})

vi.mock('@/stores/notes', () => ({ useNotesStore: () => notesStoreMock }))

vi.mock('@/components/common/AppIcon.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'AppIconStub',
      props: { name: String, size: Number },
      setup() {
        return () => h('span', { class: 'mock-icon' })
      },
    }),
  }
})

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

import AiSelectionCardDialog from '../AiSelectionCardDialog.vue'
import { sha256Hex } from '@/utils/hash'
import { AI_CARD_CONFLICT_MESSAGE } from '@/utils/aiCards'
import type {
  AiCardCandidateView,
  AiCardDialogSession,
  AiCardProposalView,
  ApplyAiCardProposalResult,
} from '@/types/aiCards'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'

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

function flushAsync(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0))
}

async function flush(): Promise<void> {
  for (let round = 0; round < 6; round += 1) {
    await Promise.resolve()
    await flushAsync()
  }
}

function findButton(root: FakeNode, label: string): FakeNode {
  const node = allNodes(root).find(
    (item) => item.type === 'button' && textOf(item).trim() === label,
  )
  expect(node, `未找到按钮：${label}`).toBeDefined()
  return node as FakeNode
}

function hasButton(root: FakeNode, label: string): boolean {
  return allNodes(root).some(
    (item) => item.type === 'button' && textOf(item).trim() === label,
  )
}

function findByLabel(root: FakeNode, label: string): FakeNode | undefined {
  return allNodes(root).find((item) => item.props['aria-label'] === label)
}

function tap(node: FakeNode): void {
  const handler = node.props.onClick
  expect(typeof handler).toBe('function')
  ;(handler as () => void)()
}

function typeInto(node: FakeNode, value: string): void {
  node.value = value
  const onInput = node.props.onInput
  expect(typeof onInput).toBe('function')
  ;(onInput as (event: unknown) => void)({ target: node })
}

function makeProvider(overrides: Partial<InferenceProvider> = {}): InferenceProvider {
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
    ...overrides,
  }
}

function makeSettings(): BackendSettingsView {
  return {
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
  } as unknown as BackendSettingsView
}

function makeSession(content = '链表特点插入删除 O(1)'): AiCardDialogSession {
  return {
    noteId: 'note-1',
    noteTitle: '链表笔记',
    selectionStart: 0,
    selectionEnd: 4,
    selectedText: '链表特点',
    baseContentHash: sha256Hex(content),
  }
}

function makeNote(content = '链表特点插入删除 O(1)') {
  return {
    id: 'note-1',
    knowledge_point_id: 'kp-1',
    title: '链表笔记',
    content,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-22T00:00:00Z',
  }
}

function makeCandidate(overrides: Partial<AiCardCandidateView> = {}): AiCardCandidateView {
  return {
    index: 0,
    kind: 'basic',
    front: '链表特点？',
    back: '插入删除 O(1)',
    text: null,
    evidence: '插入删除 O(1)',
    evidence_verified: true,
    duplicate_of_card_id: null,
    duplicate_of_front_md: null,
    duplicate_of_index: null,
    front_md: '链表特点？',
    back_md: '插入删除 O(1)',
    diagnostics: [],
    selectable_default: true,
    ...overrides,
  }
}

function makeProposal(candidates: AiCardCandidateView[]): AiCardProposalView {
  return {
    id: 'proposal-1',
    note_id: 'note-1',
    selection_start: 0,
    selection_end: 4,
    selected_text: '链表特点',
    card_kind: 'basic',
    requested_count: 3,
    base_content_hash: sha256Hex('链表特点插入删除 O(1)'),
    status: 'pending',
    candidates,
    diagnostics: [],
    error_message: null,
    created_at: '2026-12-22T00:00:00Z',
    decided_at: null,
  }
}

function makeApplyResult(): ApplyAiCardProposalResult {
  return {
    note: makeNote('链表特点插入删除 O(1) #card'),
    proposal_id: 'proposal-1',
    inserted_count: 1,
    actual_new_count: 1,
    restored_count: 0,
    undo_available: true,
    sync: {
      notes_scanned: 1,
      cards_created: 1,
      cards_updated: 0,
      cards_orphaned: 0,
      cards_restored: 0,
      orphans_purged: 0,
    },
  }
}

function emitFinished(event: Record<string, unknown>): void {
  expect(listenerMock.handlers.length).toBeGreaterThan(0)
  for (const handler of listenerMock.handlers) handler(event)
}

describe('AiSelectionCardDialog', () => {
  const mounted: Array<{ unmount: () => void }> = []

  beforeEach(() => {
    vi.stubGlobal('Document', class Document {})
    vi.stubGlobal('ShadowRoot', class ShadowRoot {})
    setActivePinia(createPinia())
    listenerMock.handlers.length = 0
    for (const fn of Object.values(apiMock)) fn.mockReset()
    ragMock.listInferenceProviders.mockReset()
    ragMock.getBackendSettings.mockReset()
    notesStoreMock.flushSave.mockReset()
    notesStoreMock.applyRestoredNote.mockReset()
    notesStoreMock.note = makeNote()
    notesStoreMock.draft = { title: '链表笔记', content: '链表特点插入删除 O(1)' }

    ragMock.listInferenceProviders.mockResolvedValue([makeProvider()])
    ragMock.getBackendSettings.mockResolvedValue(makeSettings())
    apiMock.cancelGeneration.mockResolvedValue(undefined)
    apiMock.rejectProposal.mockResolvedValue(undefined)
    apiMock.getProposal.mockResolvedValue(makeProposal([makeCandidate()]))
    apiMock.startGeneration.mockResolvedValue({ job_id: 'job-1', note_id: 'note-1' })
    notesStoreMock.flushSave.mockResolvedValue(true)
  })

  afterEach(() => {
    while (mounted.length > 0) mounted.pop()?.unmount()
    vi.unstubAllGlobals()
  })

  async function mountDialog(
    session: AiCardDialogSession | null = makeSession(),
    handlers: {
      onClose?: () => void
      onApplied?: (result: ApplyAiCardProposalResult) => void
      onManual?: (kind: string) => void
      onOpenSettings?: () => void
    } = {},
  ) {
    const resolvedHandlers = {
      onClose: handlers.onClose ?? vi.fn(),
      onApplied: handlers.onApplied ?? vi.fn(),
      onManual: handlers.onManual ?? vi.fn(),
      onOpenSettings: handlers.onOpenSettings ?? vi.fn(),
    }
    const state = reactive({ open: false, session })
    const Wrapper = defineComponent({
      setup() {
        return () =>
          h(AiSelectionCardDialog, {
            open: state.open,
            session: state.session,
            onClose: resolvedHandlers.onClose,
            onApplied: resolvedHandlers.onApplied,
            onManual: resolvedHandlers.onManual,
            onOpenSettings: resolvedHandlers.onOpenSettings,
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(Wrapper)
    mounted.push(app)
    app.mount(root)
    await flush()
    state.open = true
    await flush()
    return { root, state, handlers: resolvedHandlers }
  }

  async function openReadyDialog(candidates: AiCardCandidateView[]) {
    apiMock.getProposal.mockResolvedValueOnce(makeProposal(candidates))
    const handlers = {
      onClose: vi.fn(),
      onApplied: vi.fn(),
      onManual: vi.fn(),
      onOpenSettings: vi.fn(),
    }
    const mountedDialog = await mountDialog(makeSession(), handlers)
    tap(findButton(mountedDialog.root, '开始生成'))
    await flush()
    emitFinished({
      job_id: 'job-1',
      note_id: 'note-1',
      status: 'ready',
      proposal_id: 'proposal-1',
      error_code: null,
      error_message: null,
      created_at: '2026-12-22T00:00:00Z',
    })
    await flush()
    return { ...mountedDialog, handlers }
  }

  it('展示选区与默认配置，开始生成时传递哈希、类型、数量与提供方', async () => {
    const { root } = await mountDialog()
    const text = textOf(root)
    expect(text).toContain('AI 选文制卡')
    expect(text).toContain('链表笔记')
    expect(text).toContain('4 字')
    expect(text).toContain('查看选中的文字')
    expect(findButton(root, '问答卡').props['aria-pressed']).toBe(true)
    expect(findByLabel(root, '模型提供方')?.value).toBe('p-ollama')

    tap(findButton(root, '开始生成'))
    await flush()
    expect(apiMock.startGeneration).toHaveBeenCalledWith({
      noteId: 'note-1',
      selectionStart: 0,
      selectionEnd: 4,
      selectedText: '链表特点',
      baseContentHash: sha256Hex('链表特点插入删除 O(1)'),
      cardKind: 'basic',
      requestedCount: 3,
      providerId: 'p-ollama',
    })
    expect(textOf(root)).toContain('正在生成卡片…')
    expect(hasButton(root, '取消生成')).toBe(true)
  })

  it('候选编辑非法时禁用插入，未核对与重复候选按规则展示并支持拒绝', async () => {
    const { root } = await openReadyDialog([
      makeCandidate(),
      makeCandidate({
        index: 1,
        front: '栈特点？',
        back: '后进先出',
        duplicate_of_card_id: 'card-1',
        selectable_default: false,
      }),
      makeCandidate({
        index: 2,
        front: '队列特点？',
        back: '先进先出',
        evidence: '不存在的依据',
        evidence_verified: false,
        selectable_default: true,
      }),
      makeCandidate({
        index: 3,
        kind: 'cloze',
        front: null,
        back: null,
        text: '链表是 {{c1::线性表}}',
        evidence: '链表是线性表',
        front_md: '链表是 […]',
        back_md: '链表是 **线性表**',
      }),
    ])

    const text = textOf(root)
    expect(text).toContain('与现有卡片重复')
    expect(text).toContain('原文依据未在选中文字中找到，无法选择该卡片')
    expect(findButton(root, '插入选中的 2 张卡片')).toBeDefined()

    const duplicateCheckbox = findByLabel(root, '选择第 2 张候选卡片')
    expect(duplicateCheckbox?.props.checked).toBe(false)
    expect(duplicateCheckbox?.props.disabled).toBe(false)
    const unverifiedCheckbox = findByLabel(root, '选择第 3 张候选卡片')
    expect(unverifiedCheckbox?.props.disabled).toBe(true)

    const frontInput = findByLabel(root, '第 1 张候选正面')
    expect(frontInput).toBeDefined()
    typeInto(frontInput as FakeNode, '')
    await flush()
    expect(textOf(root)).toContain('问答卡正面不能为空')
    expect(findButton(root, '插入选中的 2 张卡片').props.disabled).toBe(true)

    typeInto(frontInput as FakeNode, '链表插入删除特点？')
    await flush()
    expect(findButton(root, '插入选中的 2 张卡片').props.disabled).toBe(false)

    tap(findButton(root, '拒绝'))
    await flush()
    expect(findByLabel(root, '第 1 张候选正面')).toBeUndefined()
    expect(findByLabel(root, '第 2 张候选正面')?.value).toBe('栈特点？')
  })

  it('重复点击插入只调用一次应用，成功后触发 applied', async () => {
    let resolveApply!: (value: ApplyAiCardProposalResult) => void
    const applyPromise = new Promise<ApplyAiCardProposalResult>((resolve) => {
      resolveApply = resolve
    })
    apiMock.applyProposal.mockReturnValueOnce(applyPromise)
    const { root, handlers } = await openReadyDialog([makeCandidate()])

    const insert = findButton(root, '插入选中的 1 张卡片')
    tap(insert)
    tap(insert)
    tap(insert)
    await flush()
    expect(apiMock.applyProposal).toHaveBeenCalledTimes(1)
    expect(notesStoreMock.flushSave).toHaveBeenCalledTimes(1)

    const result = makeApplyResult()
    resolveApply(result)
    await flush()
    expect(handlers.onApplied).toHaveBeenCalledWith(result)
    expect(notesStoreMock.applyRestoredNote).toHaveBeenCalledWith(result.note)
  })

  it('应用冲突显示固定提示，重新生成使用保存后的最新内容哈希', async () => {
    apiMock.applyProposal.mockRejectedValueOnce(
      new Error('AI_CARD_PROPOSAL_CONFLICT: 原文已发生变化'),
    )
    const { root } = await openReadyDialog([makeCandidate()])
    tap(findButton(root, '插入选中的 1 张卡片'))
    await flush()

    expect(textOf(root)).toContain(AI_CARD_CONFLICT_MESSAGE)
    expect(hasButton(root, '重新生成')).toBe(true)
    expect(hasButton(root, '取消')).toBe(true)

    notesStoreMock.note = makeNote('更新后的笔记内容')
    notesStoreMock.draft.content = '更新后的笔记内容'
    apiMock.startGeneration.mockClear()
    tap(findButton(root, '重新生成'))
    await flush()
    expect(notesStoreMock.flushSave).toHaveBeenCalled()
    expect(apiMock.startGeneration).toHaveBeenCalledWith(
      expect.objectContaining({
        baseContentHash: sha256Hex('更新后的笔记内容'),
        selectedText: '链表特点',
      }),
    )
  })

  it('无云端授权时展示原因并提供设置与手动制卡兜底', async () => {
    ragMock.listInferenceProviders.mockResolvedValue([
      makeProvider({ id: 'p-cloud', kind: 'openai_compatible', has_api_key: false }),
    ])
    ragMock.getBackendSettings.mockResolvedValue(
      makeSettings(),
    )
    const { root, handlers } = await mountDialog()

    expect(textOf(root)).toContain('对话模型缺少 API Key：请前往设置填写')
    expect(hasButton(root, '去设置')).toBe(true)
    expect(hasButton(root, '开始生成')).toBe(false)

    tap(findButton(root, '挖空卡'))
    await flush()
    tap(findButton(root, '手动制卡'))
    await flush()
    expect(handlers.onManual).toHaveBeenCalledWith('cloze')
    expect(apiMock.startGeneration).not.toHaveBeenCalled()
  })

  it('关闭弹窗会取消进行中的任务并触发 close', async () => {
    const { root, handlers } = await mountDialog()
    tap(findButton(root, '开始生成'))
    await flush()
    expect(findByLabel(root, '模型提供方')).toBeDefined()

    const cancelButton = findButton(root, '取消')
    tap(cancelButton)
    await flush()
    expect(apiMock.cancelGeneration).toHaveBeenCalledWith('job-1')
    expect(handlers.onClose).toHaveBeenCalledTimes(1)
  })

  it('提供方被阻止时点击去设置触发 open-settings', async () => {
    ragMock.listInferenceProviders.mockResolvedValue([
      makeProvider({ id: 'p-cloud', kind: 'openai_compatible', has_api_key: false }),
    ])
    const { root, handlers } = await mountDialog()
    tap(findButton(root, '去设置'))
    await flush()
    expect(handlers.onOpenSettings).toHaveBeenCalledTimes(1)
  })
})
