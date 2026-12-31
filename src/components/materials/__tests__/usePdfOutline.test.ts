// @vitest-environment web-node
import { it, expect, vi, beforeEach, afterEach } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { renderer, createFakeNode, flush, textOf } from '@/test/webNodeRenderer'
import type { PdfChapter } from '@/utils/pdfReading'
import { usePdfOutline, type OutlineController } from '../usePdfOutline'
import PdfOutlinePanel from '../PdfOutlinePanel.vue'
import { allowOutlineExit } from '@/utils/pdfOutlineExit'
const api = vi.hoisted(() => ({
  get: vi.fn(),
  inspect: vi.fn(),
  preview: vi.fn(),
  run: vi.fn(),
  cancel: vi.fn(),
  write: vi.fn(),
  status: vi.fn(),
}))
vi.mock('@/services/pdfOutline', () => ({ outlineApi: api }))
vi.mock('@/services/materials', () => ({ message: String }))
vi.mock('@/services/rag', () => ({
  ragApi: {
    listInferenceProviders: async () => [],
    getBackendSettings: async () => ({ chat: {} }),
  },
}))
const d = { id: 'id', digest: 'digest', total: 7 }
const pdf = {
  numPages: 1,
  getPage: vi.fn(async () => ({
    getTextContent: async () => ({ items: [] }),
    getViewport: () => ({ width: 600 }),
    cleanup: vi.fn(),
  })),
}
const coverage = { visited: 7, missing: [], ocr: [], gaps: [] }
const version = {
  coverage,
  levels: 3,
  entries: [
    {
      id: 'a',
      title: '<img src=x>',
      page: 2,
      depth: 0,
      edited: false,
      origin: 'text',
      reviewed: true,
    },
    { id: 'b', title: '同页', page: 2, depth: 1, edited: false, origin: 'text', reviewed: true },
  ],
}
const saved = { revision: 1, current: version, can_restore: false }
const plan = {
  count: 2,
  coverage,
  batches: [
    { from: 1, to: 4 },
    { from: 5, to: 7 },
  ],
  done: 0,
  sent: 0,
  perStep: true,
  result: null,
}
let mounted: () => void
function mount() {
  const page = ref(1),
    source = ref<PdfChapter[]>([{ title: '原始', page: 1, depth: 0 }])
  let o!: OutlineController
  const root = createFakeNode('root')
  const app = renderer.createApp(
    defineComponent({
      setup() {
        o = usePdfOutline(page, source, source, (p) => {
          page.value = p
        })
        return () => h(PdfOutlinePanel, { o, loading: false, embedded: true })
      },
    }),
  )
  app.mount(root)
  mounted = () => app.unmount()
  return { o, page, source, root }
}
beforeEach(() => {
  vi.resetAllMocks()
  vi.stubGlobal('Document', class Document {})
  vi.stubGlobal('ShadowRoot', class ShadowRoot {})
  const storage = new Map()
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => storage.get(k),
    setItem: (k: string, v: string) => storage.set(k, v),
  })
  api.get.mockResolvedValue(saved)
  api.cancel.mockResolvedValue(undefined)
  api.preview.mockResolvedValue(plan)
  api.inspect.mockImplementation(async (_, i) => ({ token: 't' + i, messages: [] }))
})
afterEach(() => {
  mounted()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})
it('keeps native results separate from saved navigation and never analyzes on open', async () => {
  const { o, page, source, root } = mount()
  await o.load(d, pdf as never)
  expect(o.titleAt(2)).toBe('原始')
  o.select(true)
  source.value = [{ title: '晚到', page: 2, depth: 0 }]
  expect(page.value).toBe(1)
  o.jump(0)
  await flush()
  expect(o.titleAt(2)).toBe('<img src=x>')
  expect(textOf(root)).toContain('<img src=x>')
  page.value = 7
  page.value = 2
  expect(o.titleAt(2)).toBe('同页')
  o.edit()
  o.draft!.version.entries[1].title = '草稿'
  expect(o.titleAt(2)).toBe('同页')
  o.select(false)
  expect(o.titleAt(2)).toBe('晚到')
  expect(pdf.getPage).not.toHaveBeenCalled()
  expect(api.run).not.toHaveBeenCalled()
})
it('does not send during preview, double clicks, trial jumps or a failed local save', async () => {
  const { o, page } = mount()
  await o.load(d, pdf as never)
  await o.analyze()
  expect(api.run).not.toHaveBeenCalled()
  api.run
    .mockResolvedValueOnce({ ...plan, done: 1, sent: 1 })
    .mockResolvedValueOnce({
      ...plan,
      done: 2,
      sent: 2,
      result: { version: structuredClone(version), evidence: {}, omitted: 0 },
    })
  await Promise.all([o.confirm(), o.confirm()])
  expect(api.run).toHaveBeenCalledTimes(1)
  expect(o.draft).toBeUndefined()
  o.drawer = false
  await o.open()
  expect(o.progress?.done).toBe(1)
  await o.confirm()
  expect(api.run).toHaveBeenCalledTimes(2)
  o.trial(3)
  expect(page.value).toBe(3)
  o.back()
  expect(page.value).toBe(1)
  api.write.mockRejectedValueOnce(Error('失败')).mockResolvedValueOnce({ ...saved, revision: 2 })
  await o.save()
  expect(o.draft).toBeDefined()
  expect(o.saved?.revision).toBe(1)
  await o.save()
  expect(api.write.mock.calls[1][0]).toEqual(api.write.mock.calls[0][0])
  expect(o.ai).toBe(true)
  expect(o.draft).toBeUndefined()
  expect(api.run).toHaveBeenCalledTimes(2)
})
it('protects unsaved drafts and remembers an offline version only for the same file', async () => {
  const { o } = mount()
  await o.load(d, pdf as never)
  o.select(true)
  o.edit()
  const g = allowOutlineExit()
  expect(o.leaving).toBe(true)
  o.finishLeave(false)
  expect(await g).toBe(false)
  const g2 = allowOutlineExit()
  o.discard()
  expect(await g2).toBe(true)
  o.reset()
  await o.load(d, pdf as never)
  expect(o.ai).toBe(true)
  o.reset()
  await o.load({ ...d, digest: 'other' }, pdf as never)
  expect(o.ai).toBe(false)
  expect(api.run).not.toHaveBeenCalled()
})
it('shows a sent request while waiting for its response without reissuing it', async () => {
  const { o } = mount()
  await o.load(d, pdf as never)
  await o.analyze()
  vi.useFakeTimers()
  api.status.mockResolvedValue({ ...plan, sent: 1 })
  let finish!: (value: unknown) => void
  api.run.mockReturnValue(new Promise((resolve) => (finish = resolve)))
  const sending = o.confirm()
  await vi.advanceTimersByTimeAsync(1000)
  expect(o.progress).toMatchObject({ done: 0, sent: 1 })
  expect(api.status).toHaveBeenCalledTimes(1)
  expect(api.run).toHaveBeenCalledTimes(1)
  finish({ ...plan, done: 1, sent: 1 })
  await sending
  expect(o.progress?.done).toBe(1)
})
it('ignores a late result after cancellation and never schedules another step', async () => {
  const { o } = mount()
  await o.load(d, pdf as never)
  api.preview.mockResolvedValue({ ...plan, perStep: false })
  await o.analyze()
  let answer!: (v: unknown) => void
  api.run.mockImplementation(
    () =>
      new Promise((r) => {
        answer = r
      }),
  )
  const sending = o.confirm()
  await o.stop()
  answer({ ...plan, done: 1, sent: 1 })
  await sending
  expect(o.draft).toBeUndefined()
  expect(o.progress).toBeUndefined()
  expect(api.run).toHaveBeenCalledTimes(1)
})
it('shows a coverage problem without authorizing any step', async () => {
  const { o } = mount()
  await o.load(d, pdf as never)
  await o.open()
  expect(o.models).toEqual([])
  api.preview.mockResolvedValue({
    problem: '请先选择仅处理已有文字',
    coverage: { ...coverage, missing: [[1, 2]] },
  })
  await o.analyze()
  await o.confirm()
  expect(o.progress?.coverage.missing).toEqual([[1, 2]])
  expect(api.run).not.toHaveBeenCalled()
})
