// @vitest-environment web-node
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { renderer, createFakeNode, textOf, flush, findButton, tap, allNodes } from '@/test/webNodeRenderer'
import AssistantMaterialPicker from '../AssistantMaterialPicker.vue'
import type { AssistantMaterialTarget } from '@/utils/assistant'

const list = vi.hoisted(() => vi.fn())
vi.mock('@/services/materials', () => ({ materials: { list } }))
vi.mock('@/components/common/BaseModal.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return { default: defineComponent({
    setup(_, { slots }) { return () => h('div', [slots.default?.(), slots.footer?.()]) },
  }) }
})

const files = ['a','b','c'].map(id => ({ id, course_id: id === 'a' ? 'c1' : 'c2', name: id }))
const select = vi.fn()
let unmount: () => void
async function mount(target: AssistantMaterialTarget) {
  const root = createFakeNode('root')
  const app = renderer.createApp(AssistantMaterialPicker, { target, onSelect: select })
  app.mount(root)
  unmount = () => app.unmount()
  await flush()
  return root
}
beforeEach(() => {
  vi.stubGlobal('Document', class Document {})
  vi.stubGlobal('ShadowRoot', class ShadowRoot {})
  select.mockReset()
  list.mockReset().mockResolvedValue(files)
})
afterEach(() => { unmount(); vi.unstubAllGlobals() })

it('连续勾选和过滤后仍按选择顺序提交', async () => {
  const root = await mount({})
  const inputs = allNodes(root).filter(n => n.props.type === 'checkbox')
  for (const i of [2,0]) (inputs[i].props.onChange as () => void)()
  const search = allNodes(root).find(n => n.props.type === 'search')!
  const filter = search.props['onUpdate:modelValue'] as (value: string) => void
  filter('a')
  await flush()
  expect(textOf(root)).toContain('已选 2 份')
  tap(findButton(root, '使用所选资料'))
  expect(select).toHaveBeenCalledWith({ course: '', files: [files[2], files[0]] })
})
it('资料已移课后不得改查课程', async () => {
  const root = await mount({ course: 'c2', material: 'a' })
  expect(textOf(root)).toContain('已移动或删除')
  expect(findButton(root, '使用所选资料').props.disabled).toBe(true)
  expect(select).not.toHaveBeenCalled()
})
it('整课只包含目标课程，加载失败可以重试', async () => {
  list.mockRejectedValueOnce('失败')
  const root = await mount({ course: 'c2' })
  tap(findButton(root,'重试'))
  await flush()
  expect(select).toHaveBeenCalledWith({ course: 'c2', files: files.slice(1) })
})

it('空课程不会自动改选其他课程', async () => {
  const root = await mount({ course: 'empty' })
  expect(textOf(root)).toContain('这门课没有可用资料')
  expect(findButton(root, '使用所选资料').props.disabled).toBe(true)
  expect(select).not.toHaveBeenCalled()
})

it('手动选择到 100 份后仍能取消，取消最后一份不触发提交', async () => {
  list.mockResolvedValue(Array.from({ length: 101 }, (_, i) => ({ ...files[0], id: String(i) })))
  const root = await mount({})
  const checks = allNodes(root).filter(n => n.props.type === 'checkbox')
  const toggle = () => checks.slice(0, 100).forEach(n => (n.props.onChange as () => void)())
  toggle()
  await flush()
  expect(checks[100].props.disabled).toBe(true)
  expect(checks[0].props.disabled).toBe(false)
  toggle()
  await flush()
  expect(findButton(root, '使用所选资料').props.disabled).toBe(true)
  expect(select).not.toHaveBeenCalled()
})
