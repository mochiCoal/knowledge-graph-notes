// @vitest-environment web-node
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { renderer, createFakeNode, flush } from '@/test/webNodeRenderer'
import type { Material } from '@/services/materials'
import { useMaterialStudy } from '../useMaterialStudy'

const api = vi.hoisted(() => ({
  plan: vi.fn(), split: vi.fn(), drop: vi.fn(), step: vi.fn(), status: vi.fn(),
  preview: vi.fn(), generate: vi.fn(), releaseResult: vi.fn(), cancel: vi.fn(), readingState: vi.fn(), rebuild: vi.fn(),
}))
vi.mock('@/services/materialStudy', () => ({ materialStudy: api }))
vi.mock('@/services/materials', () => ({ materials: api, message: String }))
vi.mock('@/utils/materialReading', () => ({ rebuildMaterialIndex: api.rebuild }))

let study: ReturnType<typeof useMaterialStudy>
let unmount: () => void
const files = ['b', 'a'].map(id => ({ id, course_id: 'c', name: id } as Material))
beforeEach(() => {
  vi.resetAllMocks()
  api.preview.mockResolvedValue({ token: 'one', sources: [{ id: 'a' }] })
  api.generate.mockResolvedValue({ result_id: 'turn', answer: [{ text: '答案', sources: [1] }] })
  api.releaseResult.mockResolvedValue(undefined)
  api.drop.mockResolvedValue(undefined)
  api.cancel.mockResolvedValue(undefined)
  const app = renderer.createApp(defineComponent({ setup() {
    study = useMaterialStudy()
    return () => h('div')
  } }))
  app.mount(createFakeNode('root'))
  unmount = () => app.unmount()
  study.scope.value = { course: '', files }
  study.question.value = '树'
})
afterEach(() => unmount())

it('按勾选顺序补缺失索引，改选和取消后丢弃迟到预览', async () => {
  api.readingState.mockImplementation((id: string) => ({ indexed: id === 'a' }))
  await study.inspect(true)
  expect(api.rebuild).toHaveBeenCalledTimes(1)
  expect(api.rebuild.mock.calls[0][0].id).toBe('b')
  expect(api.preview.mock.calls[0][0].scope.files.map((f: Material) => f.id)).toEqual(['b','a'])
  study.authorized.value = true
  study.scope.value = { course: 'c', files }
  expect(study.authorized.value).toBe(false)
  const pending = study.inspect()
  study.reset()
  await pending
  expect(study.preview.value).toBeUndefined()
  expect(api.generate).not.toHaveBeenCalled()
})

it('每次独立授权，双击只生成一次，退出才清除历史且从不保留凭证', async () => {
  await study.inspect()
  await study.generate()
  expect(api.generate).not.toHaveBeenCalled()
  study.authorized.value = true
  await Promise.all([study.generate(), study.generate()])
  expect(api.generate).toHaveBeenCalledTimes(1)
  expect(study.turns.value[0].preview).not.toHaveProperty('token')
  study.mode.value = 'summary'
  study.strategy.value = 'quick'
  await study.inspect()
  expect(study.authorized.value).toBe(false)
  study.authorized.value = true
  await study.generate()
  expect(study.turns.value).toHaveLength(2)
  expect(study.preview.value).toBeUndefined()
  study.exit()
  expect(study.turns.value).toHaveLength(0)
})

it('生成中切换会话按 jobId 取消，迟到内容不会恢复', async () => {
  await study.inspect()
  study.authorized.value = true
  const pending = study.generate()
  study.exit()
  await pending
  expect(api.cancel).toHaveBeenCalledWith(api.generate.mock.calls[0][3])
  expect(api.releaseResult).toHaveBeenCalledWith('turn')
  expect(study.turns.value).toEqual([])
})

it('取消补索引时中止任务，生成失败不复用授权', async () => {
  api.readingState.mockResolvedValue({ indexed: false })
  api.rebuild.mockImplementation((_file, signal: AbortSignal) =>
    new Promise(resolve => signal.addEventListener('abort', resolve)))
  const pending = study.inspect(true)
  await flush()
  study.reset()
  await pending
  expect(api.preview).not.toHaveBeenCalled()
  await study.inspect()
  study.authorized.value = true
  api.generate.mockRejectedValue('请求中断')
  await study.generate()
  expect(study.question.value).toBe('树')
  expect(study.preview.value).toBeUndefined()
  expect(study.authorized.value).toBe(false)
  expect(study.issue.value).toBe('请求中断')
})

it('暂停等待当前批次，恢复需重新确认，取消后迟到结果不写回', async () => {
  const status = { id: 'j', token: 't', done: 0, reads: 2, total: 3 }
  api.plan.mockImplementation(async input => ({ input, status, coverage: [] }))
  study.mode.value = 'summary'
  await study.inspect()
  const p = study.plan.value!
  expect(p.input.query.mode).toBe('summary')
  api.step.mockResolvedValue({ ...status, done: 1, token: 'u', remaining: 2 })
  study.authorized.value = true
  const first = study.generate()
  study.pausing.value = true
  await first
  expect(api.step).toHaveBeenCalledTimes(1)
  expect(study.plan.value?.status.done).toBe(1)
  const restore = study.plan.value
  study.persist.value = true
  study.exit()
  expect(api.drop).toHaveBeenCalledWith('j', true)
  study.select({ course: '', files, restore })
  await study.generate()
  expect(api.step).toHaveBeenCalledTimes(1)
  study.authorized.value = true
  const pending = study.generate()
  study.cancel()
  await pending
  expect(api.step.mock.calls[1][1]).toMatchObject({ index: 1, token: 'u', confirm: true, limit: 2 })
  expect(api.drop).toHaveBeenCalledWith('j', false)
  expect(study.turns.value).toEqual([])
  expect(study.plan.value).toBeUndefined()
})

it('超限后只拆当前批次，撤销旧许可，重新核对才续发', async () => {
  const status = { id: 'j', token: 't', done: 0, reads: 2, total: 3 }
  api.plan.mockImplementation(async input => ({ input, status, coverage: [] }))
  study.mode.value = 'summary'
  await study.inspect()
  api.step.mockRejectedValue('模型无法容纳本次请求')
  api.status.mockResolvedValue({ ...status, done: 1, sent: 2, token: 'b' })
  study.authorized.value = true
  await study.generate()
  expect(study.canSplit.value).toBe(true)
  api.split.mockResolvedValue({ ...study.plan.value, status: { ...status, token: 'new', done: 1, total: 5 } })
  await study.split()
  expect(api.split).toHaveBeenCalledWith('j','b')
  expect(study.limit.value).toBe(4)
  expect(study.revised.value).toContain('已保留 1')
  await study.generate()
  expect(api.step).toHaveBeenCalledTimes(1)
})
