// @vitest-environment web-node
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { renderer, createFakeNode, textOf, flush, findButton, tap, allNodes } from '@/test/webNodeRenderer'
import type { Material } from '@/services/materials'
import { usePageOcr } from '../usePageOcr'
import MaterialStructureDialog from '../MaterialStructureDialog.vue'

const api = vi.hoisted(() => ({
  cancel: vi.fn(), apply: vi.fn(),
  ocrText: vi.fn(), recognize: vi.fn(),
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
let unmount: () => void
function mount(content: () => ReturnType<typeof h>) {
  const root = createFakeNode('root')
  const app = renderer.createApp(defineComponent({ setup: () => content }))
  app.mount(root)
  unmount = () => app.unmount()
  return root
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.stubGlobal('Document', class Document {})
  vi.stubGlobal('ShadowRoot', class ShadowRoot {})
  api.cancel.mockResolvedValue(undefined)
  api.ocrText.mockResolvedValue(null)
  api.apply.mockResolvedValue({ created: 1, reused: 0 })
})
afterEach(() => { unmount?.(); vi.unstubAllGlobals() })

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

it('课程结构下拉区分顶层和第一个父知识点，改选后按原层级格式提交', async () => {
  const sections = ['# 导数', '## 极限', '# 微分'].map((content, i) => ({
    content, title: content, locator: 'page:' + (i + 1),
  }))
  const root = mount(() => h(MaterialStructureDialog, { item: material, sections }))
  await flush()
  const parents = allNodes(root).filter(n => n.props['aria-label'] === '父知识点')
  expect(parents.map(n => n.value)).toEqual(['', '0', ''])
  for (const [index, value] of [[1, ''], [2, '0']] as const) {
    const target = parents[index]
    expect(target.props.class).toContain('filter-select')
    target.value = value
    ;(target.props.onChange as (event: unknown) => void)({ target })
    await flush()
  }
  tap(findButton(root, '确认写入并关联'))
  await flush()
  expect(api.apply.mock.calls[0][0].nodes).toMatchObject([
    { title: '导数', parent: null }, { title: '极限', parent: null }, { title: '微分', parent: 0 },
  ])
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
