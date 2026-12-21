// @vitest-environment web-node
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createRenderer } from '@vue/runtime-core'
import type {
  BackendSettingsView,
  CloudScopePreview,
  EmbeddingProfileView,
  IndexBuildTask,
  InferenceProvider,
  IndexStatusView,
} from '@/types/rag'

const invokeMock = vi.hoisted(() => vi.fn())
const listenMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }))
vi.mock('@tauri-apps/api/event', () => ({ listen: listenMock }))
vi.mock('@/components/common/RowMenu.vue', () => ({ default: { render: () => null } }))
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

import IndexSettingsPanel from '../IndexSettingsPanel.vue'

interface FakeNode {
  type: string
  props: Record<string, unknown>
  children: FakeNode[]
  parent: FakeNode | null
  text: string
  checked?: boolean
  value?: string
  addEventListener: (...args: unknown[]) => void
  removeEventListener: (...args: unknown[]) => void
}

function createFakeNode(type: string, text = ''): FakeNode {
  return {
    type,
    props: {},
    children: [],
    parent: null,
    text,
    addEventListener() {},
    removeEventListener() {},
  }
}

const renderer = createRenderer<FakeNode, FakeNode>({
  patchProp(el, key, _prev, next) {
    el.props[key] = next
    if (key === 'checked') el.checked = Boolean(next)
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

function findButtons(root: FakeNode): FakeNode[] {
  return allNodes(root).filter((node) => node.type === 'button')
}

function buttonByText(root: FakeNode, text: string): FakeNode | undefined {
  return findButtons(root).find((button) => textOf(button).includes(text))
}

async function flush(): Promise<void> {
  for (let round = 0; round < 4; round += 1) {
    await Promise.resolve()
    await new Promise((resolve) => setTimeout(resolve, 0))
  }
}

async function clickButton(root: FakeNode, label: string) {
  const button = buttonByText(root, label)
  expect(button, label).toBeDefined()
  expect(button?.props.disabled).not.toBe(true)
  const click = button?.props.onClick as () => void
  click()
  await flush()
}

function localProfile(overrides: Partial<EmbeddingProfileView> = {}): EmbeddingProfileView {
  return {
    id: 'local-1',
    provider_id: 'builtin-local-onnx',
    label: '本地常驻索引',
    model: 'bge-small-zh-v1.5',
    dim: 512,
    normalize: true,
    chunk_size: 400,
    chunk_overlap: 50,
    scope: 'all',
    created_at: '2026-12-15T08:00:00Z',
    updated_at: '2026-12-15T08:00:00Z',
    status: 'ready',
    active_generation: 1,
    building_generation: null,
    chunk_count: 1200,
    last_indexed_at: '2026-12-15T08:10:00Z',
    last_error: null,
    status_updated_at: '2026-12-15T08:10:00Z',
    is_active: true,
    is_queryable: true,
    resumable: false,
    role: 'local',
    is_cloud_bound: false,
    allowed_course_ids: [],
    allowed_tag_ids: [],
    ...overrides,
  }
}

function cloudProfile(overrides: Partial<EmbeddingProfileView> = {}): EmbeddingProfileView {
  return {
    id: 'cloud-1',
    provider_id: 'provider-1',
    label: '云端索引 A',
    model: 'text-embedding-3-small',
    dim: 1536,
    normalize: true,
    chunk_size: 400,
    chunk_overlap: 50,
    scope: 'all',
    created_at: '2026-12-15T08:00:00Z',
    updated_at: '2026-12-15T08:00:00Z',
    status: 'ready',
    active_generation: 1,
    building_generation: null,
    chunk_count: 320,
    last_indexed_at: '2026-12-15T08:10:00Z',
    last_error: null,
    status_updated_at: '2026-12-15T08:10:00Z',
    is_active: false,
    is_queryable: true,
    resumable: false,
    role: 'cloud',
    is_cloud_bound: false,
    allowed_course_ids: [],
    allowed_tag_ids: [],
    ...overrides,
  }
}

function provider(overrides: Partial<InferenceProvider> = {}): InferenceProvider {
  return {
    id: 'provider-1',
    kind: 'openai_compatible',
    label: '云端嵌入服务',
    base_url: 'https://api.example.com/v1',
    model: 'text-embedding-3-small',
    api_key_ref: 'kgn:provider:provider-1',
    has_api_key: true,
    capabilities: null,
    timeout_ms: 30000,
    enabled: true,
    is_builtin: false,
    created_at: '2026-12-15T08:00:00Z',
    updated_at: '2026-12-15T08:00:00Z',
    ...overrides,
  }
}

function statusView(profileId: string | null, task: IndexBuildTask | null): IndexStatusView {
  return {
    profile_id: profileId,
    status: task ? 'building' : 'ready',
    is_queryable: true,
    active_generation: 1,
    building_generation: task ? 2 : null,
    resumable: false,
    chunk_count: 120,
    last_indexed_at: '2026-12-15T08:10:00Z',
    last_error: null,
    updated_at: '2026-12-15T08:10:00Z',
    active_task: task,
  }
}

function backendSettings(
  overrides: Partial<BackendSettingsView> = {},
): BackendSettingsView {
  return {
    embedding: {
      mode: 'local',
      active_profile_id: 'local-1',
      auto_update: true,
      chunk_size: 400,
      chunk_overlap: 50,
    },
    retrieval: { routing: 'local_first', cloud_profile_id: null },
    chat: {
      default_provider_id: null,
      routing: 'local_first',
      allow_cloud_fallback: false,
      cloud_enabled: false,
    },
    privacy: {
      local_only_course_ids: [],
      local_only_tag_ids: [],
      cloud_consent_at: null,
    },
    index: { batch_size: 32, max_concurrency: 2 },
    usage: { retention_days: 30 },
    index_status: statusView('local-1', null),
    retrieval_status: {
      routing: 'local_first',
      cloud_profile_id: null,
      local_profile_id: 'local-1',
      cloud_bound: false,
      cloud_queryable: false,
      cloud_status: null,
      cloud_consent: false,
      cloud_consent_at: null,
      cloud_enabled: false,
      effective_routing: 'local_first',
      degraded_reason: null,
    },
    ...overrides,
  }
}

function scopePreview(overrides: Partial<CloudScopePreview> = {}): CloudScopePreview {
  return {
    profile_id: 'cloud-1',
    scope: 'all',
    allowed_course_count: 2,
    allowed_point_count: 8,
    allowed_note_count: 15,
    excluded_course_count: 1,
    excluded_point_count: 2,
    excluded_note_count: 3,
    estimated_chunk_count: 240,
    estimated_char_count: 12000,
    estimated_batch_count: 2,
    local_only_course_ids: ['course-1'],
    local_only_tag_ids: [],
    ...overrides,
  }
}

function buildTask(overrides: Partial<IndexBuildTask> = {}): IndexBuildTask {
  return {
    id: 'task-cloud',
    profile_id: 'cloud-1',
    generation: 2,
    mode: 'incremental',
    status: 'running',
    processed_chunks: 20,
    total_chunks: 100,
    embedded_chunks: 20,
    last_error: null,
    started_at: '2026-12-15T08:00:00Z',
    updated_at: '2026-12-15T08:00:05Z',
    finished_at: null,
    ...overrides,
  }
}

describe('IndexSettingsPanel 状态渲染（可控 Mock Tauri 后端）', () => {
  const mountedApps: Array<{ unmount: () => void }> = []
  const eventListeners: Record<string, Array<(event: { payload: unknown }) => void>> = {}

  beforeEach(() => {
    invokeMock.mockReset()
    listenMock.mockReset()
    for (const key of Object.keys(eventListeners)) delete eventListeners[key]
    listenMock.mockImplementation(async (name: string, handler: (event: { payload: unknown }) => void) => {
      ;(eventListeners[name] ??= []).push(handler)
      return () => {}
    })
  })

  afterEach(() => {
    while (mountedApps.length > 0) mountedApps.pop()?.unmount()
  })

  async function mountPanel() {
    const root = createFakeNode('root')
    const app = renderer.createApp(IndexSettingsPanel)
    mountedApps.push(app)
    app.mount(root)
    await flush()
    return root
  }

  function mockBackend(options: {
    settings: BackendSettingsView
    profiles: EmbeddingProfileView[]
    providers: InferenceProvider[]
    tasksByProfile?: Record<string, IndexBuildTask | null>
  }): void {
    invokeMock.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      switch (command) {
        case 'get_backend_settings':
          return options.settings
        case 'list_embedding_profiles':
          return options.profiles
        case 'list_inference_providers':
          return options.providers
        case 'list_courses':
          return [
            {
              id: 'course-1',
              name: '图论基础',
              description: '',
              created_at: '2026-12-15T08:00:00Z',
              updated_at: '2026-12-15T08:00:00Z',
              knowledge_point_count: 3,
              note_count: 5,
            },
          ]
        case 'list_tags':
          return [{ id: 'tag-1', name: '重点' }]
        case 'preview_cloud_scope':
          return scopePreview()
        case 'start_index_build':
          return {}
        case 'get_index_status': {
          const profileId = String(args?.profileId ?? options.settings.index_status.profile_id ?? '')
          const task =
            options.tasksByProfile?.[profileId] ??
            (options.settings.index_status.profile_id === profileId
              ? options.settings.index_status.active_task
              : null)
          return statusView(profileId || null, task)
        }
        default:
          throw new Error(`未预期的命令：${command}`)
      }
    })
  }

  it('首页只展示当前本地索引，在管理弹窗中显示全部配置与参数', async () => {
    mockBackend({
      settings: backendSettings(),
      profiles: [localProfile(), localProfile({ id: 'local-2', label: '备用配置', is_active: false })],
      providers: [],
    })
    const root = await mountPanel()
    expect(textOf(root)).not.toMatch(/分块|备用配置|新建本地配置/)
    expect(textOf(root)).toContain('重建索引')
    await clickButton(root, '管理配置')
    expect(textOf(root)).toContain('备用配置')
    expect(textOf(root)).toContain('分块 400 / 50')
    expect(buttonByText(root, '设为当前')?.props.disabled).toBe(false)
    expect(buttonByText(root, '新建本地配置')).toBeDefined()
  })

  it('首次开启云端先引导添加模型服务，不自动授权或上传', async () => {
    mockBackend({ settings: backendSettings(), profiles: [], providers: [] })
    const root = await mountPanel()
    const toggle = findButtons(root).find((item) => item.props.role === 'switch')
    const click = toggle?.props.onClick as () => void
    click()
    await flush()
    expect(textOf(root)).toContain('添加服务')
    expect(textOf(root)).not.toContain('新建云端配置')
    expect(toggle?.props['aria-checked']).toBe(false)
    expect(invokeMock.mock.calls.map(([cmd]) => cmd)).not.toContain('grant_cloud_consent')
    expect(invokeMock.mock.calls.map(([cmd]) => cmd)).not.toContain('start_index_build')
  })

  it('云端构建需先预览目标配置，在确认后才启动', async () => {
    const settings = backendSettings()
    settings.privacy.cloud_consent_at = '2026-12-15T08:00:00Z'
    settings.chat.cloud_enabled = true
    mockBackend({
      settings,
      profiles: [localProfile(), cloudProfile({ status: 'absent' })],
      providers: [provider()],
    })
    const root = await mountPanel()
    await clickButton(root, '管理云端服务')
    invokeMock.mockClear()
    await clickButton(root, '构建索引')
    expect(invokeMock.mock.calls.map(([cmd]) => cmd)).toEqual(['preview_cloud_scope'])
    expect(textOf(root)).toContain('预计上传：240 个文本块')
    expect(textOf(root)).toContain('云端嵌入服务')
    await clickButton(root, '全量构建')
    expect(invokeMock).toHaveBeenCalledWith('start_index_build', {
      profileId: 'cloud-1', mode: 'full', activateOnSuccess: false, fullScan: false,
    })
  })

  it('渲染未授权、未绑定、stale/incompatible 与禁用路由提示', async () => {
    const settings = backendSettings({
      retrieval: { routing: 'hybrid', cloud_profile_id: null },
      retrieval_status: {
        routing: 'hybrid',
        cloud_profile_id: null,
        local_profile_id: 'local-1',
        cloud_bound: false,
        cloud_queryable: false,
        cloud_status: null,
        cloud_consent: false,
        cloud_consent_at: null,
        cloud_enabled: false,
        effective_routing: 'local_first',
        degraded_reason: 'consent_required',
      },
    })
    mockBackend({
      settings,
      profiles: [
        localProfile(),
        cloudProfile({ id: 'cloud-stale', label: '过期云端配置', status: 'stale' }),
        cloudProfile({
          id: 'cloud-incompatible',
          label: '不兼容云端配置',
          status: 'incompatible',
          resumable: false,
        }),
      ],
      providers: [provider({ has_api_key: false })],
    })

    const root = await mountPanel()
    const overview = textOf(root)
    expect(overview).toContain('检索方式')
    expect(overview).toContain('当前生效的是本地优先')
    expect(overview).not.toMatch(/形态 [AB]|索引后端|分块|过期云端配置|local_first/)
    expect(overview).toContain('隐私与数据范围')
    await clickButton(root, '管理云端服务')
    const text = textOf(root)
    expect(text).toContain('未授权')
    expect(text).toContain('授权并启用云端')
    expect(text).toContain('云端索引')
    expect(text).toContain('内容或范围已更新，请手动刷新云端索引')
    expect(text).toContain('云端嵌入模型或维度已变更，旧索引不可用，请重建后重新绑定')
    expect(text).toContain('未设置 API Key')

    const cloudFirstOption = buttonByText(root, '云端优先')
    expect(cloudFirstOption?.props.disabled).toBe(true)
    expect(String(cloudFirstOption?.props.title)).toContain('授权')
    const localFirstOption = buttonByText(root, '本地优先')
    expect(localFirstOption?.props.disabled).toBe(false)

    const bindButtons = findButtons(root).filter((button) => textOf(button).trim() === '绑定')
    expect(bindButtons).toHaveLength(2)
    expect(bindButtons[0].props.disabled).toBe(false)
    expect(bindButtons[1].props.disabled).toBe(true)
    expect(String(bindButtons[1].props.title)).toContain('不兼容')
  })

  it('双任务构建中分别展示本地与云端进度并支持取消按钮', async () => {
    const localTask = buildTask({
      id: 'task-local',
      profile_id: 'local-1',
      mode: 'full',
      processed_chunks: 10,
      total_chunks: 50,
      embedded_chunks: 10,
    })
    const cloudTask = buildTask({
      id: 'task-cloud',
      profile_id: 'cloud-1',
      mode: 'incremental',
      processed_chunks: 30,
      total_chunks: 100,
      embedded_chunks: 30,
    })
    const settings = backendSettings({
      chat: {
        default_provider_id: null,
        routing: 'hybrid',
        allow_cloud_fallback: true,
        cloud_enabled: true,
      },
      privacy: {
        local_only_course_ids: ['course-1'],
        local_only_tag_ids: ['tag-1'],
        cloud_consent_at: '2026-12-15T08:00:00Z',
      },
      retrieval: { routing: 'hybrid', cloud_profile_id: 'cloud-1' },
      index_status: statusView('local-1', localTask),
      retrieval_status: {
        routing: 'hybrid',
        cloud_profile_id: 'cloud-1',
        local_profile_id: 'local-1',
        cloud_bound: true,
        cloud_queryable: false,
        cloud_status: statusView('cloud-1', cloudTask),
        cloud_consent: true,
        cloud_consent_at: '2026-12-15T08:00:00Z',
        cloud_enabled: true,
        effective_routing: 'local_first',
        degraded_reason: 'index_not_ready',
      },
    })
    mockBackend({
      settings,
      profiles: [
        localProfile({ status: 'building', is_active: true }),
        cloudProfile({ status: 'building', is_cloud_bound: true }),
      ],
      providers: [provider()],
      tasksByProfile: {
        'local-1': localTask,
        'cloud-1': cloudTask,
      },
    })

    const root = await mountPanel()
    const text = textOf(root)

    expect(text).toContain('索引构建进度')
    expect(text).toContain('本地常驻索引')
    expect(text).toContain('云端索引 A')
    expect(text).toContain('本地')
    expect(text).toContain('云端')
    expect(text).toContain('全量构建')
    expect(text).toContain('20%')
    expect(text).toContain('30%')
    expect(findButtons(root).find((node) => node.props.role === 'switch')?.props['aria-checked']).toBe(true)
    expect(text).toContain('仅本地保存 1 门课程、1 个标签')
    await clickButton(root, '隐私与数据范围')
    expect(textOf(root)).toContain('课程 · 图论基础')
    expect(textOf(root)).toContain('标签 · 重点')
    expect(textOf(root)).toContain('上传内容预览')
    expect(textOf(root)).toContain('撤销授权')
    expect(findButtons(root).filter((button) => textOf(button).includes('取消构建')).length).toBeGreaterThanOrEqual(2)

    const hybridOption = buttonByText(root, '混合')
    expect(hybridOption?.props.disabled).toBe(false)
    const localOnlyCourseCheckbox = allNodes(root).find(
      (node) => node.type === 'input' && node.props.type === 'checkbox' && node.props.checked === true,
    )
    expect(localOnlyCourseCheckbox).toBeDefined()

    // 通过事件回调追加新的云端进度，验证按 task_id 归并
    const progressListeners = eventListeners['rag://index-progress'] ?? []
    expect(progressListeners.length).toBe(1)
    progressListeners[0]({
      payload: {
        task_id: 'task-cloud',
        profile_id: 'cloud-1',
        mode: 'incremental',
        phase: 'writing',
        processed_chunks: 60,
        total_chunks: 100,
        embedded_chunks: 60,
        percent: 60,
        eta_seconds: 10,
        message: '正在写入索引',
      },
    })
    await flush()
    expect(textOf(root)).toContain('60%')
    expect(textOf(root)).toContain('正在写入索引')
  })

  it('点击授权打开确认弹窗并展示固定说明与外发预览', async () => {
    mockBackend({
      settings: backendSettings(),
      profiles: [localProfile(), cloudProfile({ status: 'ready' })],
      providers: [provider()],
    })

    const root = await mountPanel()
    await clickButton(root, '隐私与数据范围')
    const authButton = findButtons(root).find(
      (button) => textOf(button).trim() === '授权并启用云端',
    )
    expect(authButton).toBeDefined()
    const onClick = authButton?.props.onClick as (() => void) | undefined
    onClick?.()
    await flush()

    const text = textOf(root)
    expect(text).toContain('云端索引授权确认')
    expect(text).toContain(
      '云端索引会把全部笔记正文发送到所选服务商以生成向量，仅在你确认后开始。',
    )
    expect(text).toContain('我已阅读并确认上述外发内容与服务商')
    expect(text).toContain('允许范围：课程 2 / 知识点 8 / 笔记 15')
    expect(text).toContain('预计上传：240 个文本块 / 12,000 字符 / 2 个请求批次')
  })
})
