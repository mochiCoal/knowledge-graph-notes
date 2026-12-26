// @vitest-environment web-node
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { renderer, createFakeNode, textOf, flush, findButton, tap, allNodes, type FakeNode } from '@/test/webNodeRenderer'
import type { Material } from '@/services/materials'
import { usePageOcr } from '../usePageOcr'
import MaterialStudyDialog from '../MaterialStudyDialog.vue'
import MaterialStructureDialog from '../MaterialStructureDialog.vue'

const api = vi.hoisted(() => ({
  preview: vi.fn(), generate: vi.fn(), cancel: vi.fn(), apply: vi.fn(),
  ocrText: vi.fn(), recognize: vi.fn(), list: vi.fn(),
}))
vi.mock('@/services/materialStudy', () => ({ materialStudy: api }))
vi.mock('@/services/materials', () => ({ materials: api, message: String }))
vi.mock('@/services/knowledgePoints', () => ({ knowledgePointsApi: { listByCourse: async () => [] } }))
vi.mock('@/stores/courses', () => ({ useCoursesStore: () => ({
  getCourse: async () => ({ description: '旧简介' }), fetchCourses: async () => {},
}) }))
vi.mock('@/components/common/BaseModal.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return { default: defineComponent({
    setup(_, { slots }) { return () => h('div', [slots.default?.(), slots.footer?.()]) },
  }) }
})

const material = { id: 'm', name: '教材', course_id: 'c', course_name: '数学', kind: 'pdf' } as Material
const source = { id: 'm', course_id: 'c', kind: 'pdf', name: '教材', locator: 'page:2', ocr: true, excerpt: '导数定义' }
let unmount: () => void
function mount(content: () => ReturnType<typeof h>) {
  const root = createFakeNode('root')
  const app = renderer.createApp(defineComponent({ setup: () => content }))
  app.mount(root)
  unmount = () => app.unmount()
  return root
}

function update(node: FakeNode, value: unknown) {
  const set = node.props['onUpdate:modelValue'] as (value: unknown) => void
  set(value)
}
beforeEach(() => {
  vi.resetAllMocks()
  vi.stubGlobal('Document', class Document {})
  vi.stubGlobal('ShadowRoot', class ShadowRoot {})
  api.preview.mockResolvedValue({ destination: '云端模型', token: 'token', sources: [source] })
  api.generate.mockResolvedValue([{ text: '回答', sources: [1] }])
  api.cancel.mockResolvedValue(undefined)
  api.list.mockResolvedValue([material])
  api.ocrText.mockResolvedValue(null)
  api.apply.mockResolvedValue({ created: 1, reused: 0 })
})
afterEach(() => { unmount?.(); vi.unstubAllGlobals() })

async function inspect() {
  const read = vi.fn()
  const root = mount(() => h(MaterialStudyDialog, { items: [material], initialId: 'm', onRead: read }))
  const question = allNodes(root).find(n => n.type === 'textarea')!
  update(question, '什么是导数')
  await flush()
  tap(findButton(root, '本地检索并预览'))
  await flush()
  return { root, read, question }
}

it('仅在核对来源后发送，回答中的来源回到选中资料位置', async () => {
  const { root, read } = await inspect()
  expect(textOf(root)).toContain('OCR 识别')
  expect(api.preview).toHaveBeenCalledWith({ scope: { files: [{ id: 'm', course_id: 'c' }] }, mode: 'qa', question: '什么是导数' })
  tap(findButton(root, '发送并生成'))
  expect(api.generate).not.toHaveBeenCalled()
  update(allNodes(root).filter(n => n.type === 'input').pop()!, true)
  tap(findButton(root, '发送并生成'))
  await flush()
  expect(api.generate).toHaveBeenCalledTimes(1)
  expect(textOf(root)).toContain('回答')
  tap(findButton(root, '[1]', true))
  await flush()
  expect(read).toHaveBeenCalledWith(material, 'page:2')
  expect(findButton(root, '发送并生成').props.disabled).toBe(true)
})

it('切换范围立即清除授权和旧来源，空结果不自动发送', async () => {
  const { root } = await inspect()
  update(allNodes(root).filter(n => n.type === 'input').pop()!, true)
  const scope = allNodes(root).find(n => n.type === 'select' && n.props['aria-label'] === '检索范围')!
  const change = scope.props.onChange as (event: { target: { value: string } }) => void
  change({ target: { value: 'c' } })
  await flush()
  expect(textOf(root)).not.toContain('导数定义')
  api.preview.mockResolvedValue({ sources: [] })
  tap(findButton(root, '本地检索并预览'))
  await flush()
  expect(api.preview.mock.calls[1][0].scope).toEqual({ course: 'c' })
  expect(textOf(root)).toContain('没有匹配文字')
  expect(api.generate).not.toHaveBeenCalled()
})

it('总结和出题可不填问题，切换任务会清除旧预览和发送授权', async () => {
  const root = mount(() => h(MaterialStudyDialog, { items: [material], initialId: 'm' }))
  expect(findButton(root, '本地检索并预览').props.disabled).toBe(true)
  for (const [label, mode] of [['总结', 'summary'], ['出题', 'quiz']]) {
    tap(findButton(root, label, true))
    await flush()
    expect(textOf(root)).not.toContain('导数定义')
    const search = findButton(root, '本地检索并预览')
    expect(search.props.disabled).toBe(false)
    tap(search)
    await flush()
    expect(api.preview).toHaveBeenLastCalledWith(expect.objectContaining({ mode, question: '' }))
    expect(findButton(root, '发送并生成').props.disabled).toBe(true)
    update(allNodes(root).filter(n => n.type === 'input').pop()!, true)
    await flush()
    expect(findButton(root, '发送并生成').props.disabled).toBe(false)
  }
  expect(api.generate).not.toHaveBeenCalled()
})

it('课程结构草案关闭无写入，确认只发送选择的项目', async () => {
  const close = vi.fn()
  const root = mount(() => h(MaterialStructureDialog, { item: material,
    sections: [{ locator: 'page:2', content: '第一章 导数', title: '导数' }], onClose: close }))
  await flush()
  tap(findButton(root, '取消'))
  expect(close).toHaveBeenCalled()
  expect(api.apply).not.toHaveBeenCalled()
  tap(findButton(root, '确认写入并关联'))
  tap(findButton(root, '确认写入并关联'))
  await flush()
  expect(api.apply).toHaveBeenCalledTimes(1)
  expect(api.apply.mock.calls[0][0]).toMatchObject({
    description: null, nodes: [{ title: '导数', locator: 'page:2' }],
  })
})

it('OCR 翻页取消任务，晚到结果不会覆盖下一页', async () => {
  let done!: (text: string) => void
  api.recognize.mockReturnValue(new Promise(resolve => { done = resolve }))
  api.ocrText.mockImplementation(async (_id, page) => page === 2 ? '第二页' : null)
  const page = ref(1)
  let ocr!: ReturnType<typeof usePageOcr>
  const component = defineComponent({ setup() {
    ocr = usePageOcr(() => ({ id: 'm', page: page.value, render: async () => {} }))
    return () => h('div', ocr.text.value)
  } })
  const root = mount(() => h(component))
  vi.stubGlobal('document', { createElement: () => ({
    width: 1, height: 1,
    getContext: () => ({ fillRect() {}, drawImage() {}, getImageData: () => ({ data: [255, 255, 255, 255] }) }),
  }) })
  await flush()
  const run = ocr.start()
  await flush()
  expect(api.recognize).toHaveBeenCalledTimes(1)
  page.value = 2
  done('迟到的第一页')
  await run
  await flush()
  expect(api.cancel).toHaveBeenCalledTimes(1)
  expect(textOf(root)).toBe('第二页')
})
