import { computed, onBeforeUnmount, reactive, ref, shallowRef, watch, type Ref } from 'vue'
import type { PDFDocumentProxy } from 'pdfjs-dist'
import {
  outlineApi,
  type Batch,
  type Draft,
  type OutlineDoc,
  type Progress,
  type Saved,
  type Settings,
  type Write,
} from '@/services/pdfOutline'
import { ragApi } from '@/services/rag'
import { message } from '@/services/materials'
import { isChatProviderEligible } from '@/utils/assistant'
import { pdfLayout } from '@/utils/pdfLayout'
import { activeIndex, checkVersion } from '@/utils/pdfOutline'
import { registerOutlineExit } from '@/utils/pdfOutlineExit'
import type { PdfChapter } from '@/utils/pdfReading'

export function usePdfOutline(
  page: Ref<number>,
  original: Ref<PdfChapter[]>,
  native: Ref<PdfChapter[]>,
  go: (page: number) => void,
) {
  const doc = shallowRef<OutlineDoc>()
  const saved = shallowRef<Saved>()
  const ai = ref(false),
    clicked = ref(-1),
    drawer = ref(false)
  const active = computed(() =>
    ai.value && saved.value?.current ? saved.value.current.entries : original.value,
  )
  const current = computed(() => activeIndex(active.value, page.value, clicked.value))
  const problem = ref(''),
    readError = ref(''),
    notice = ref('')
  const settings = reactive<Settings>({ provider: '', partial: false, per_step: false, levels: 3 })
  const models = ref<{ id: string; label: string }[]>([])
  const busy = ref(''),
    progress = shallowRef<Progress>(),
    batch = shallowRef<Batch>(),
    index = ref(0)
  const draft = ref<Draft>(),
    editing = ref(false),
    returnPage = ref(0),
    leaving = ref(false)
  const error = computed(() =>
    draft.value ? checkVersion(draft.value.version, doc.value!.total) : '',
  )
  const pending = computed(
    () => draft.value?.version.entries.filter((e) => !e.reviewed).length || 0,
  )
  const task = ref(''),
    saving = ref(false)
  let pdf: PDFDocumentProxy | undefined,
    controller: AbortController | undefined,
    request = 0,
    query = 0
  let previousWrite: Write | undefined, exitResolver: ((leave: boolean) => void) | undefined
  const key = (d: OutlineDoc) => 'pdf-outline:' + d.id + ':' + d.digest
  function select(use: boolean) {
    ai.value = use
    clicked.value = -1
    if (doc.value && (!use || saved.value?.current)) {
      try {
        localStorage.setItem(key(doc.value), use ? 'ai' : 'original')
      } catch {
        /* Storage may be disabled. */
      }
    }
  }
  function jump(i: number) {
    const entry = active.value[i]
    if (!entry) return
    clicked.value = i
    go(entry.page)
  }
  watch(
    page,
    (p) => {
      if (active.value[clicked.value]?.page !== p) clicked.value = -1
    },
    { flush: 'sync' },
  )
  function titleAt(p: number) {
    const list = active.value
    return list[activeIndex(list, p, clicked.value)]?.title
  }
  async function stop(warn = true) {
    request++
    query++
    controller?.abort()
    const id = task.value
    task.value = ''
    if (warn)
      notice.value =
        progress.value?.sent || busy.value === '生成中'
          ? '已停止，已发送的请求可能计费'
          : '已取消，原目录保持不变'
    busy.value = ''
    progress.value = undefined
    batch.value = undefined
    index.value = 0
    if (id) await outlineApi.cancel(id).catch(() => {})
  }
  function reset() {
    void stop(false)
    saved.value = undefined
    doc.value = undefined
    draft.value = undefined
    pdf = undefined
    ai.value = drawer.value = editing.value = false
    clicked.value = -1
    returnPage.value = 0
    previousWrite = undefined
    problem.value = readError.value = notice.value = ''
    settings.partial = false
    settings.levels = 3
    settings.provider = ''
    settings.per_step = false
    finishLeave(false)
  }
  async function load(d: OutlineDoc, source: PDFDocumentProxy) {
    doc.value = d
    pdf = source
    try {
      const state = await outlineApi.get(d)
      if (doc.value !== d) return
      saved.value = state
      try {
        ai.value = !!state.current && localStorage.getItem(key(d)) === 'ai'
      } catch {
        /* use original */
      }
    } catch (e) {
      if (doc.value === d) readError.value = message(e)
    }
  }
  async function open() {
    drawer.value = true
    if (draft.value || busy.value || progress.value) return
    problem.value = notice.value = ''
    const token = ++request
    busy.value = '读取模型配置'
    try {
      const [providers, view] = await Promise.all([
        ragApi.listInferenceProviders(),
        ragApi.getBackendSettings(),
      ])
      if (token !== request) return
      models.value = providers
        .filter(isChatProviderEligible)
        .map((p) => ({ id: p.id, label: p.label + ' · ' + p.model }))
      const preferred = view.chat.default_provider_id
      settings.provider = models.value.find((m) => m.id === preferred)?.id || ''
    } catch (e) {
      if (token === request) problem.value = message(e)
    } finally {
      if (token === request) busy.value = ''
    }
  }
  async function inspect(i: number) {
    const n = ++query
    batch.value = undefined
    index.value = i
    const detail = await outlineApi.inspect(task.value, i)
    if (n === query) batch.value = detail
  }
  async function analyze() {
    if (!doc.value || !pdf || busy.value || draft.value) return
    await stop(false)
    if (!doc.value || !pdf || busy.value) return
    const token = ++request
    controller = new AbortController()
    busy.value = '分析版面'
    notice.value = problem.value = ''
    try {
      const hints = await pdfLayout(pdf, controller.signal, (n) => {
        if (token === request) busy.value = '分析版面 · ' + n + ' / ' + doc.value!.total
      })
      if (token !== request) return
      const id = crypto.randomUUID()
      task.value = id
      busy.value = '核对文字与预算'
      const data = await outlineApi.preview(
        id,
        { ...settings, doc: doc.value },
        hints,
        native.value,
      )
      if (token !== request) {
        void outlineApi.cancel(id).catch(() => {})
        return
      }
      progress.value = data
      if (data.problem) {
        task.value = ''
        return
      }
      await inspect(0)
    } catch (e) {
      if (token === request) {
        if (!progress.value) task.value = ''
        problem.value = message(e)
      }
    } finally {
      if (token === request) busy.value = ''
    }
  }
  async function viewBatch(i: number) {
    if (busy.value) return
    const token = request
    try {
      await inspect(i)
    } catch (e) {
      if (token === request) problem.value = message(e)
    }
  }
  async function split() {
    if (busy.value || !progress.value) return
    const token = request
    busy.value = '拆分当前批次'
    try {
      const data = await outlineApi.split(task.value, progress.value.done)
      if (token !== request) return
      progress.value = data
      problem.value = ''
      notice.value = '已拆分，请核对剩余请求上限并重新确认'
      await inspect(data.done)
    } catch (e) {
      if (token === request) problem.value = message(e)
    } finally {
      if (token === request) busy.value = ''
    }
  }
  async function confirm() {
    if (busy.value || !progress.value || !batch.value?.token || index.value !== progress.value.done)
      return
    const token = request,
      id = task.value
    problem.value = notice.value = ''
    busy.value = '生成中'
    let limit = progress.value.perStep ? 1 : progress.value.batches.length - progress.value.done
    try {
      while (token === request && batch.value?.token) {
        const approval = { index: index.value, token: batch.value.token, limit }
        batch.value = undefined
        // A slow response can arrive long after the provider received the request.
        const refresh = setTimeout(async () => {
          if (token !== request) return
          try {
            const status = await outlineApi.status(id)
            if (
              token === request &&
              progress.value?.done === approval.index &&
              status.done === approval.index &&
              status.sent > progress.value.sent
            ) {
              progress.value = { ...progress.value, sent: status.sent }
            }
          } catch {
            // A status read must never interrupt or retry a generation request.
          }
        }, 300)
        const data = await outlineApi.run(id, approval).finally(() => clearTimeout(refresh))
        if (token !== request) return
        progress.value = data
        if (data.result) {
          draft.value = data.result
          editing.value = false
          break
        }
        await inspect(data.done)
        if (data.perStep) break
        limit = 0
      }
    } catch (e) {
      if (token !== request) return
      problem.value = message(e)
      try {
        const data = await outlineApi.status(id)
        if (token !== request) return
        progress.value = data
        if (data.result) draft.value = data.result
        else await inspect(data.done)
      } catch {
        /* Keep the original failure. */
      }
    } finally {
      if (token === request) busy.value = ''
    }
  }
  function edit() {
    if (!saved.value?.current || draft.value || busy.value || progress.value) return
    draft.value = { version: structuredClone(saved.value.current), evidence: {}, omitted: 0 }
    problem.value = notice.value = ''
    editing.value = drawer.value = true
  }
  function trial(p: number) {
    if (!returnPage.value) returnPage.value = page.value
    go(p)
  }
  function back() {
    if (returnPage.value) go(returnPage.value)
    returnPage.value = 0
  }
  function finishLeave(value: boolean) {
    leaving.value = false
    exitResolver?.(value)
    exitResolver = undefined
  }
  function guard(): Promise<boolean> {
    if (saving.value || exitResolver) return Promise.resolve(false)
    if (!draft.value) return Promise.resolve(true)
    drawer.value = leaving.value = true
    return new Promise((resolve) => {
      exitResolver = resolve
    })
  }
  function discard() {
    if (saving.value) return
    draft.value = undefined
    previousWrite = undefined
    drawer.value = false
    problem.value = ''
    back()
    void stop(false)
    finishLeave(true)
  }
  async function save(restore = false, partial = false) {
    if (!doc.value || !saved.value || saving.value || busy.value) return
    if (
      restore
        ? !saved.value.can_restore || draft.value
        : !draft.value || error.value || pending.value
    )
      return
    const version = restore ? null : JSON.parse(JSON.stringify(draft.value!.version))
    if (version) for (const e of version.entries) e.title = e.title.trim()
    const input: Write = {
      doc: doc.value,
      expected: saved.value.revision,
      operation: '',
      version,
      task: restore || editing.value ? null : task.value,
      partial,
    }
    if (
      previousWrite &&
      JSON.stringify({ ...previousWrite, operation: '' }) === JSON.stringify(input)
    )
      input.operation = previousWrite.operation
    else input.operation = crypto.randomUUID()
    previousWrite = input
    saving.value = true
    problem.value = ''
    try {
      const state = await outlineApi.write(input)
      if (doc.value !== input.doc) return
      saved.value = state
      previousWrite = undefined
      draft.value = undefined
      drawer.value = false
      returnPage.value = 0
      select(true)
      notice.value = restore ? '已恢复上一版' : '目录已保存在本机'
      void stop(false)
      finishLeave(true)
    } catch (e) {
      problem.value = message(e)
      finishLeave(false)
    } finally {
      saving.value = false
    }
  }
  function escape() {
    if (leaving.value) finishLeave(false)
    else if (drawer.value) drawer.value = false
  }
  const release = registerOutlineExit(guard)
  onBeforeUnmount(() => {
    release()
    reset()
  })
  return reactive({
    doc,
    saved,
    ai,
    active,
    current,
    drawer,
    settings,
    models,
    busy,
    progress,
    batch,
    index,
    draft,
    editing,
    returnPage,
    leaving,
    task,
    saving,
    problem,
    readError,
    notice,
    error,
    pending,
    reset,
    load,
    select,
    jump,
    titleAt,
    open,
    analyze,
    viewBatch,
    confirm,
    split,
    stop,
    edit,
    trial,
    back,
    guard,
    finishLeave,
    discard,
    save,
    escape,
  })
}
export type OutlineController = ReturnType<typeof usePdfOutline>
