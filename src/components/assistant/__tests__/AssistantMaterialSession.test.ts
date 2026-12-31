// @vitest-environment web-node
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { createPinia } from 'pinia'
import { useNotesStore } from '@/stores/notes'
import { renderer, createFakeNode, textOf, flush, findButton, tap, allNodes, type FakeNode } from '@/test/webNodeRenderer'
import type { Material } from '@/services/materials'
import type { StudyPreview } from '@/services/materialStudy'
import AssistantMaterialSession from '../AssistantMaterialSession.vue'
import { renderStudyMarkdown } from '@/utils/markdown'

const invoke = vi.hoisted(() => vi.fn())
// 自定义渲染器没有 document.body，只替换 Teleport 外壳，保留所有实际操作组件。
vi.mock('@/components/common/BaseModal.vue', () => ({
  default: defineComponent({
    setup: (_, { slots }) => () => h('section', [slots.default?.(), slots.footer?.()]),
  }),
}))
vi.mock('@tauri-apps/api/core', async importOriginal => ({
  ...await importOriginal<typeof import('@tauri-apps/api/core')>(), invoke,
}))
const file = { id: 'm', name: '教材', course_id: 'c', course_name: '数学', kind: 'pdf' } as Material
const source = { id: 'm', course_id: 'c', kind: 'pdf', name: '教材', locator: 'page:2', ocr: true,
  title: '第二章', selection: 'match' as const, excerpt: '导数定义' }
const result: StudyPreview = { destination: '本地模型', token: 'token', problem: null, sources: [source],
  total_files: 2, searchable_files: 1, covered_files: 1, context_limited: false, focus_missed: false,
  omitted_files: [{ id: 'b', reason: 'no_text' }] }
const scope = ref({ course: '', files: [file] })
const saving = ref(false)
const blocked = ref(false)
let unmount: () => void
let root: FakeNode
let response: StudyPreview
function update(type: string, value: unknown) {
  const n = allNodes(root).find(n => n.type === type)!
  const set = n.props['onUpdate:modelValue'] as (v: unknown) => void
  set(value)
}
beforeEach(() => {
  vi.stubGlobal('Document', class Document {})
  vi.stubGlobal('ShadowRoot', class ShadowRoot {})
  response = result
  saving.value = blocked.value = false
  scope.value = { course: '', files: [file] }
  invoke.mockReset().mockImplementation(async command => {
    if (command === 'preview_material_study') return response
    if (command === 'generate_material_study') return { result_id: crypto.randomUUID(), answer: [
      { text: '**回答**', sources: [1] }, { text: '资料不足 [1]', sources: [] },
    ] }
    if (command === 'release_study_save') return
    if (command === 'resolve_material_reference') return { status: 'trashed', reason: '资料在回收站' }
    throw Error(command)
  })
  root = createFakeNode('root')
  const app = renderer.createApp(defineComponent({ setup: () => () => h(AssistantMaterialSession,
    { scope: scope.value, providerId: 'local', providerBusy: saving.value, blocked: blocked.value }) }))
  app.use(createPinia())
  app.mount(root)
  unmount = () => app.unmount()
})
afterEach(() => { unmount(); vi.unstubAllGlobals() })

async function inspect() {
  update('textarea', '什么是导数')
  await flush()
  tap(findButton(root, '本地检索并预览'))
  await flush()
}

it('真实输入、仅本地预览、逐次确认、Markdown 和两轮同号回跳互相隔离', async () => {
  for (const locator of ['page:2','page:8']) {
    response = { ...result, sources: [{ ...source, locator }] }
    await inspect()
    expect(invoke).toHaveBeenCalledWith('preview_material_study', { input: {
      scope: { files: [{ id: 'm', course_id: 'c' }] }, mode: 'qa', question: '什么是导数' } })
    for (const text of ['OCR 识别','第二章','覆盖 1/2','无可用文字','本地模型']) expect(textOf(root)).toContain(text)
    const submit = findButton(root,'发送并生成')
    expect(submit.props.disabled).toBe(true)
    tap(submit)
    update('input',true)
    await flush()
    tap(submit)
    await flush()
    expect(textOf(root)).toContain('未标明可核对来源')
    expect(allNodes(root).some(n => String(n.props.innerHTML).includes('<strong>回答</strong>'))).toBe(true)
  }
  const cites = allNodes(root).filter(n => n.type === 'button' && textOf(n).trim() === '[1]')
  expect(cites.length).toBe(2)
  for (const btn of cites) { tap(btn); await flush() }
  expect(invoke.mock.calls.filter(c => c[0] === 'resolve_material_reference').map(c => c[1].reference))
    .toEqual(['material://m#page:2','material://m#page:8'])
  expect(textOf(root)).toContain('资料在回收站')
  expect(invoke.mock.calls.filter(c => c[0] === 'generate_material_study')).toHaveLength(2)
  expect(invoke.mock.calls.some(c => c[0] === 'start_chat_run')).toBe(false)
})

it('按本轮的 PDF 页、幻灯片、文档段落和文本偏移量查原文，失效后不替换文件', async () => {
  for (const [kind, locator] of [['pdf','page:4'], ['pptx','slide:2'], ['docx','block:3'], ['txt','offset:20']]) {
    response = { ...result, sources: [{ ...source, kind, locator }] }
    await inspect()
    tap(findButton(root, '[1] 教材'))
    await flush()
    expect(invoke).toHaveBeenLastCalledWith('resolve_material_reference', { reference: 'material://m#' + locator })
    expect(textOf(root)).toContain('资料在回收站')
  }
})

it('切任务、模型和范围清除预览，不会把改选降级为普通聊天', async () => {
  await inspect()
  update('input',true)
  saving.value = true
  await flush()
  expect(textOf(root)).not.toContain('导数定义')
  saving.value = false
  await flush()
  expect(textOf(root)).not.toContain('发送并生成')
  await inspect()
  scope.value = { course: 'c', files: [file] }
  await flush()
  expect(textOf(root)).not.toContain('导数定义')
  update('textarea','')
  for (const [label, mode] of [['总结','summary'],['出题','quiz']]) {
    tap(findButton(root,label,true))
    await flush()
    expect(textOf(root)).not.toContain('导数定义')
    tap(findButton(root, '快速', true))
    await flush()
    tap(findButton(root,'本地检索并预览'))
    await flush()
    expect(invoke).toHaveBeenLastCalledWith('preview_material_study', { input: { mode, question: '', scope: { course: 'c' } } })
    update('input',true)
  }
  expect(invoke.mock.calls.every(c => c[0] === 'preview_material_study')).toBe(true)
})

it('无模型与空结果时仍可检索，输入法回车与换行不会触发提交', async () => {
  blocked.value = true
  response = { ...result, token: null, problem: '未配置模型' }
  update('textarea','树')
  await flush()
  const key = allNodes(root).find(n => n.type === 'textarea')!.props.onKeydown as (e: object) => void
  key({ key: 'Enter', isComposing: true })
  key({ key: 'Enter', shiftKey: true })
  expect(invoke).not.toHaveBeenCalled()
  key({ key: 'Enter', preventDefault() {} })
  await flush()
  expect(textOf(root)).toContain('导数定义')
  expect(textOf(root)).toContain('未配置模型')
  response = { ...response, problem: null, sources: [], covered_files: 0 }
  await inspect()
  expect(textOf(root)).toContain('没有匹配关键词')
  expect(textOf(root)).not.toContain('发送并生成')
  expect(invoke.mock.calls.every(c => c[0] === 'preview_material_study')).toBe(true)
})

it('问题按 Unicode 字符计数，超过 600 字禁止检索和补索引', async () => {
  update('textarea', '📖'.repeat(600))
  await flush()
  expect(findButton(root, '本地检索并预览').props.disabled).toBe(false)
  update('textarea', '📖'.repeat(601))
  await flush()
  expect(findButton(root, '本地检索并预览').props.disabled).toBe(true)
  expect(findButton(root, '补建缺失索引并检索').props.disabled).toBe(true)
  expect(invoke).not.toHaveBeenCalled()
})

it('回答渲染不会加载远程资源、跳转或执行 HTML', () => {
  const html = renderStudyMarkdown('- **结论** [1]\n- ![图](https://example.org/img) [链接](https://example.org) <script>alert(1)</script>')
  expect(html).toContain('<li>')
  expect(html).not.toMatch(/<(img|a |script)|https:\/\//)
})

it('总结默认使用全文，逐批预览、确认、查看最终结果与原文', async () => {
  const status = { id: 'job', sent: 0, reported: 0, done: 0, reads: 1, total: 2, token: 'a', chars: 0 }
  invoke.mockImplementation(async (command, args) => {
    if (command === 'preview_full_study') return {
      status, input: args.input, destination: '测试模型', capacity: { window: 8192, options: {} },
      coverage: [{ ...file, chars: 4, problems: [], gaps: [] }],
      nodes: [{ file: 0, chars: 4, children: [] }, { file: null, children: [0] }],
    }
    if (command === 'get_material_study_batch') return {
      inputs: [], count: 1, page: 0, sources: [source], points: [{ text: '合成要点', sources: [1] }],
    }
    if (command === 'run_material_study_step') {
      const done = args.approval.index + 1
      return { ...status, sent: done, done, chars: 4, token: done === 1 ? 'b' : null, complete: done === 2 }
    }
    if (command === 'resolve_material_reference') return { status: 'trashed', reason: '已删除' }
  })
  tap(findButton(root, '总结', true))
  await flush()
  update('input', true)
  await flush()
  tap(findButton(root, '本地检索并预览'))
  await flush()
  expect(textOf(root)).toContain('1 批原文')
  expect(textOf(root)).toContain('费用未知')
  expect(invoke.mock.calls.map(c => c[0])).toEqual(['preview_full_study','get_material_study_batch'])
  const authorize = async () => {
    const box = allNodes(root).find(n => n.type === 'label' && textOf(n).includes('同意将'))!
    const c = allNodes(box).find(n => n.type === 'input')!
    ;(c.props['onUpdate:modelValue'] as (v: boolean) => void)(true)
    await flush()
  }
  await authorize()
  const start = findButton(root, '确认并开始')
  tap(start)
  tap(start)
  await flush()
  expect(textOf(root)).toContain('已完成 1/2')
  expect(textOf(root)).not.toContain('保存到知识点')
  expect(findButton(root, '确认并继续').props.disabled).toBe(true)
  await authorize()
  tap(findButton(root, '确认并继续'))
  await flush()
  expect(textOf(root)).toContain('全文处理完成')
  expect(textOf(root)).toContain('保存到知识点')
  expect(invoke.mock.calls.filter(c => c[0] === 'run_material_study_step').map(c => c[1].approval.token)).toEqual(['a','b'])
  tap(findButton(root, '[1]', true))
  await flush()
  expect(invoke).toHaveBeenLastCalledWith('resolve_material_reference', { reference: 'material://m#page:2' })
})

const receipt = { course_id: 'c', point_id: 'p', note_id: 'n', linked: 1, retained: 0, created_point: true, appended: false }
const ctx = {
  courses: [{ id: 'c', name: '数学' }], scope_label: '', linked: { m: ['p'] },
  points: ['p', 'q'].map(id => ({ id, title: id, path: '目录 / ' + id, course_id: 'c', parent_id: null })),
  parts: [{ text: '## 导数', sources: [1] }, { text: '不保存', sources: [] }], sources: [source],
}
const write = { preview_id: 't', path: '数学 / 导数', title: '导数', before: '', content: '示例', links: [] }
const n = { id: 'n', title: '已有', updated_at: '2026-12-27T00:00', first: '开头' }

async function action(label: string) {
  tap(findButton(root, label, true))
  await flush()
}
function enter(label: string, value: unknown) {
  const input = allNodes(root).find(a => a.props['aria-label'] === label)!
  if (input.type === 'select') {
    expect(input.props.class).toContain('filter-select')
    input.value = String(value)
    ;(input.props.onChange as (event: unknown) => void)({ target: input })
    return
  }
  ;(input.props['onUpdate:modelValue'] as (v: unknown) => void)(value)
}
async function startSave(overrides: Record<string, (args: Record<string, unknown>) => unknown> = {}) {
  const base = invoke.getMockImplementation()!
  const commands: typeof overrides = {
    study_save_context: () => ctx, study_save_notes: () => [n],
    preview_study_knowledge_save: () => write, apply_study_knowledge_save: () => receipt,
    ...overrides,
  }
  invoke.mockImplementation(async (cmd, args) => commands[cmd] ? commands[cmd](args) : base(cmd, args))
  await inspect()
  expect(textOf(root)).not.toContain('保存到知识点')
  update('input', true)
  await flush()
  await action('发送并生成')
  await action('保存到知识点')
}

it('生成两轮同号引用并切换任务后，保存第一轮仍使用第一轮资料、标题和结果标识', async () => {
  scope.value = { course: '', files: [file, { ...file, id: 'b', name: '讲义' }] }
  await flush()
  const base = invoke.getMockImplementation()!
  let round = 0
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === 'generate_material_study') {
      return { result_id: 'round-' + ++round, answer: [{ text: '回答', sources: [1] }] }
    }
    if (cmd === 'study_save_context') return { ...ctx, parts: [{ text: '回答', sources: [1] }] }
    if (cmd === 'preview_study_knowledge_save') return write
    if (cmd === 'apply_study_knowledge_save') return receipt
    return base(cmd, args)
  })
  for (const current of [source, { ...source, id: 'b', name: '讲义', locator: 'page:8' }]) {
    response = { ...result, sources: [current] }
    update('textarea', current.name + ' 的问题')
    await flush()
    await action('本地检索并预览')
    update('input', true)
    await flush()
    await action('发送并生成')
  }
  await action('出题')
  const buttons = allNodes(root).filter(a => a.type === 'button' && textOf(a).trim() === '保存到知识点')
  expect(buttons).toHaveLength(2)
  tap(buttons[0])
  await flush()
  expect(invoke).toHaveBeenLastCalledWith('study_save_context', { resultId: 'round-1' })
  expect(textOf(root)).toContain('已选 1 / 1 段')
  await action('预览写入')
  expect(invoke.mock.lastCall![1].draft).toMatchObject({
    result_id: 'round-1', target: { title: '教材 的问题' }, parts: [{ index: 0, sources: [1] }],
  })
  await action('确认新建')
  expect(textOf(root)).toContain('已保存')
})

it('从真实回答勾选、编辑、预览、双击确认，响应丢失只查询一次回执', async () => {
  await startSave({
    apply_study_knowledge_save: () => { throw Error('模拟响应丢失') },
    study_save_receipt: () => receipt,
  })
  expect(textOf(root)).toContain('已关联资料')
  await action('取消全选')
  expect(findButton(root, '预览写入').props.disabled).toBe(true)
  await action('全选')
  enter('选择第 2段', false)
  await action('编辑')
  enter('编辑第 1段', '新内容')
  await flush()
  await action('预览写入')
  const payload = invoke.mock.calls.find(c => c[0] === 'preview_study_knowledge_save')![1].draft
  expect(payload.parts).toEqual([{ index: 0, text: '新内容', sources: [1] }])
  expect(payload.target.kind).toBe('create_point')
  expect(invoke.mock.calls.some(c => c[0] === 'apply_study_knowledge_save')).toBe(false)
  const confirm = findButton(root, '确认新建')
  tap(confirm)
  tap(confirm)
  await flush()
  expect(invoke.mock.calls.filter(c => c[0] === 'apply_study_knowledge_save')).toHaveLength(1)
  expect(invoke).toHaveBeenCalledWith('study_save_receipt', { previewId: 't' })
  expect(textOf(root)).toContain('查看笔记')
  expect(invoke.mock.calls.filter(c => c[0] === 'generate_material_study')).toHaveLength(1)
  expect(invoke.mock.calls.some(c => /embedding|start_chat/.test(c[0]))).toBe(false)
})

it('同名改为补充、未保存草稿受保护，预览后返回编辑丢弃旧凭证', async () => {
  await startSave()
  enter('知识点名称', 'p')
  await flush()
  await action('改为补充')
  const store = useNotesStore()
  store.selectedPointId = 'p'
  store.saveStatus = 'dirty'
  await action('预览写入')
  expect(textOf(root)).toContain('草稿')
  expect(invoke.mock.calls.some(c => c[0] === 'preview_study_knowledge_save')).toBe(false)
  store.saveStatus = 'saved'
  await action('预览写入')
  expect(invoke.mock.lastCall![1].draft.target).toMatchObject({ kind: 'append_note', point_id: 'p', note_id: 'n', heading: '' })
  await action('返回编辑')
  expect(invoke).toHaveBeenCalledWith('release_study_save', { previewId: 't' })
  enter('写入位置', 'new')
  await flush()
  await action('预览写入')
  expect(invoke.mock.lastCall![1].draft.target).toMatchObject({ kind: 'create_note', point_id: 'p' })
  await action('确认新建笔记')
  expect(textOf(root)).toContain('已保存')
})

it('切换目标丢弃过期的笔记列表，多篇须选择，零篇只建新笔记，取消不写入', async () => {
  let resolve!: (v: unknown) => void
  await startSave({ study_save_notes: a => a.pointId === 'p' ? new Promise(r => { resolve = r }) : [] })
  await action('补充已有知识点')
  enter('目标知识点', 'p')
  await flush()
  enter('目标知识点', 'q')
  await flush()
  resolve([n, { ...n, id: 'n2' }])
  await flush()
  await action('预览写入')
  expect(invoke.mock.lastCall![1].draft.target).toMatchObject({ kind: 'create_note', point_id: 'q' })
  await action('返回编辑')
  enter('目标知识点', 'p')
  await flush()
  resolve([n, { ...n, id: 'n2' }])
  await flush()
  expect(findButton(root, '预览写入').props.disabled).toBe(true)
  await action('取消')
  expect(invoke.mock.calls.some(c => c[0] === 'apply_study_knowledge_save')).toBe(false)
})

it('写入后刷新失败仍保留回执，重试刷新不会再次提交', async () => {
  await startSave()
  const store = useNotesStore()
  store.initialized = true
  const reload = vi.spyOn(store, 'refreshCatalog')
    .mockRejectedValueOnce(Error('刷新失败')).mockResolvedValueOnce(undefined)
  await action('预览写入')
  await action('确认新建')
  expect(textOf(root)).toContain('查看笔记')
  await action('刷新失败，重新加载')
  expect(reload).toHaveBeenCalledTimes(2)
  expect(textOf(root)).not.toContain('刷新失败，重新加载')
  expect(invoke.mock.calls.filter(c => c[0] === 'apply_study_knowledge_save')).toHaveLength(1)
  await action('再次保存')
  expect(textOf(root)).toContain('这些内容已保存')
  expect(findButton(root, '预览写入').props.disabled).toBe(true)
})

it('预览返回前更改内容使旧请求失效，移除单段引用不影响原回答', async () => {
  let resolve!: (p: typeof write) => void
  await startSave({ preview_study_knowledge_save: () => new Promise(r => { resolve = r }) })
  await action('预览写入')
  enter('保留引用 1', [])
  await flush()
  resolve(write)
  await flush()
  expect(invoke).toHaveBeenCalledWith('release_study_save', { previewId: 't' })
  expect(textOf(root)).not.toContain('确认新建')
  expect(ctx.parts[0].sources).toEqual([1])
  expect(invoke.mock.calls.some(c => c[0] === 'apply_study_knowledge_save')).toBe(false)
})
