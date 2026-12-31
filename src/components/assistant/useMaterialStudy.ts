import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { materials, message, type Material } from '@/services/materials'
import { materialStudy, type FullPlan, type Paragraph, type StudyPreview, type StudyQuery } from '@/services/materialStudy'
import { rebuildMaterialIndex } from '@/utils/materialReading'
import type { SaveReceipt } from '@/services/studySave'

export interface MaterialScope {
  restore?: FullPlan
  course: string
  files: Material[]
}

export interface StudyTurn {
  id: string
  task: StudyQuery['mode']
  topic: string
  receipt?: SaveReceipt
  refreshFailed?: boolean
  savedSelections?: string[]
  label: string
  question: string
  files: Material[]
  full?: FullPlan
  preview?: Omit<StudyPreview, 'token'>
  answer: Paragraph[]
}

export const studyTasks = { qa: '提问', summary: '总结', quiz: '出题' }
export const studyLimit = 600

// 资料轮次只在当前助手页面存活。不要交给普通会话 store 或聊天历史。
export function useMaterialStudy() {
  const scope = shallowRef<MaterialScope>()
  const mode = ref<StudyQuery['mode']>('qa')
  const question = ref('')
  const strategy = ref<'full' | 'quick'>('full')
  const full = computed(() => mode.value !== 'qa' && strategy.value === 'full')
  const plan = shallowRef<FullPlan>()
  const perStep = ref(false)
  const partial = ref(false)
  const persist = ref(false)
  const count = ref(3)
  const batchLimit = ref<number | ''>('')
  const limit = ref(1)
  const pausing = ref(false)
  const canSplit = ref(false)
  const revised = ref('')
  const preview = shallowRef<StudyPreview>()
  const turns = ref<StudyTurn[]>([])
  const authorized = ref(false)
  const issue = ref('')
  const status = ref('')
  const label = computed(() => {
    const group = scope.value
    if (!group) return ''
    if (group.course) return group.files[0].course_name + ' · 整课 ' + group.files.length + ' 份'
    return group.files.length === 1 ? group.files[0].name : '已选 ' + group.files.length + ' 份资料'
  })
  const input = computed<StudyQuery | null>(() => {
    const group = scope.value
    if (!group?.files.length || (!group.course && group.files.length > 100)) return null
    if (group.files.some(f => !f.course_id || (group.course && group.course !== f.course_id))) return null
    const text = question.value.trim()
    if ((!text && mode.value === 'qa') || [...question.value].length > studyLimit) return null
    return {
      mode: mode.value, question: text,
      scope: group.course ? { course: group.course } :
        { files: group.files.map(m => ({ id: m.id, course_id: m.course_id! })) },
    }
  })

  let serial = 0
  let indexing: AbortController | undefined
  let job = ''
  function release(id: string, keep = false) {
    const version = serial
    void materialStudy.drop(id, keep).catch(e => {
      if (serial === version) issue.value = message(e)
    })
  }
  function reset() {
    serial++
    if (plan.value) release(plan.value.status.id, persist.value)
    plan.value = undefined
    persist.value = false
    pausing.value = false
    canSplit.value = false
    revised.value = ''
    indexing?.abort()
    indexing = undefined
    if (job) void materialStudy.cancel(job).catch(() => {})
    job = ''
    status.value = ''
    authorized.value = false
    preview.value = undefined
    issue.value = ''
  }

  function exit() {
    reset()
    scope.value = undefined
    question.value = ''
    mode.value = 'qa'
    for (const turn of turns.value) {
      if (turn.full) release(turn.full.status.id)
      else void materialStudy.releaseResult(turn.id).catch(() => {})
    }
    turns.value = []
  }
  function cancel() {
    persist.value = false
    reset()
  }
  watch([scope, question, mode, strategy, count, perStep, partial, batchLimit], reset, { flush: 'sync' })
  watch([limit, persist], () => { authorized.value = false }, { flush: 'sync' })

  function show(p: FullPlan) {
    plan.value = p
    limit.value = p.input.per_step ? 1 : p.status.total - p.status.done
  }
  function select(group: MaterialScope) {
    scope.value = { course: group.course, files: group.files }
    const p = group.restore
    if (!p) return
    mode.value = p.input.query.mode
    question.value = p.input.query.question
    strategy.value = 'full'
    partial.value = p.input.partial
    perStep.value = p.input.per_step
    count.value = p.input.question_count
    batchLimit.value = p.input.batch_limit ?? ''
    show(p)
    persist.value = true
  }
  onBeforeUnmount(exit)

  async function inspect(build = false) {
    const query = input.value
    if (!query || !scope.value || !canInspect.value) return
    const needs = plan.value?.coverage.filter(f => f.problems.length).map(f => f.id)
    reset()
    const token = serial
    const errors: string[] = []
    try {
      if (build) {
        for (const file of scope.value.files) {
          if (token !== serial) return
          const ctrl = indexing = new AbortController()
          const timer = setTimeout(() => ctrl.abort(), 120000)
          try {
            status.value = '正在检查索引 · ' + file.name
            const state = await materials.readingState(file.id)
            if (token !== serial) return
            if (!state.indexed || (full.value && (!needs || needs.includes(file.id)))) await rebuildMaterialIndex(file, ctrl.signal)
          } catch {
            errors.push(file.name)
          } finally {
            clearTimeout(timer)
            ctrl.abort()
          }
        }
      }
      if (token !== serial) return
      if (full.value) {
        status.value = '正在本地核对正文与分批计划…'
        job = crypto.randomUUID()
        const result = await materialStudy.plan({
          query, partial: partial.value, per_step: perStep.value,
          question_count: query.mode === 'quiz' ? count.value : 3,
          batch_limit: batchLimit.value || null,
        }, job)
        if (token !== serial) { release(result.status.id); return }
        show(result)
      } else {
        status.value = '正在检索所选资料…'
        const result = await materialStudy.preview(query)
        if (token !== serial) return
        preview.value = result
      }
      if (errors.length) issue.value = '未能补建索引，请检查原件或先做 OCR · ' + errors.join('、')
    } catch (e) {
      if (token === serial) issue.value = message(e)
    } finally {
      if (token === serial) { status.value = ''; job = '' }
    }
  }

  async function split() {
    const p = plan.value
    if (!p?.status.token || status.value || !canSplit.value) return
    const version = ++serial
    status.value = '正在重新划分本批…'
    authorized.value = false
    try {
      const next = await materialStudy.split(p.status.id, p.status.token)
      if (version !== serial) return
      show(next)
      canSplit.value = false
      issue.value = ''
      revised.value = '已保留 ' + next.status.done + ' 个完成步骤。计划由 ' + p.status.total + ' 次调整为 ' + next.status.total + ' 次，请重新核对。'
    } catch (e) {
      if (version === serial) issue.value = message(e)
    } finally {
      if (version === serial) status.value = ''
    }
  }

  async function run(p: FullPlan) {
    const group = scope.value
    const max = p.input.per_step ? 1 : p.status.total - p.status.done
    if (!group || p.problem || status.value || !authorized.value || !p.status.token ||
      !Number.isInteger(limit.value) || limit.value < 1 || limit.value > max) return
    const version = ++serial
    authorized.value = false
    issue.value = ''
    canSplit.value = false
    revised.value = ''
    const files = group.files
    let s = p.status
    let confirm = true
    const keep = persist.value
    const query = p.input.query
    function update(next: FullPlan['status']) {
      if (!next.complete) { show({ ...p, status: next }); return }
      turns.value.push({
        id: next.id, task: query.mode, topic: query.question,
        label: label.value, files, answer: [],
        question: [studyTasks[query.mode], query.question].filter(Boolean).join(' · '),
        full: { ...p, status: { ...next, token: null } },
      })
      plan.value = undefined
      persist.value = false
      question.value = ''
    }
    try {
      while (s.token && version === serial) {
        status.value = s.done < s.reads
          ? '正在阅读第 ' + (s.done + 1) + ' / ' + s.reads + ' 批原文'
          : '正在汇总第 ' + (s.done - s.reads + 1) + ' / ' + (s.total - s.reads) + ' 批'
        s = await materialStudy.step(s.id, {
          token: s.token, index: s.done, confirm, limit: limit.value, persist: keep,
        })
        if (version !== serial) return
        confirm = false
        if (s.complete || pausing.value || p.input.per_step || !s.remaining) {
          update(s)
          return
        }
        plan.value = { ...p, status: s }
      }
    } catch (e) {
      if (version !== serial) return
      try {
        const next = await materialStudy.status(s.id)
        if (version !== serial) return
        update(next)
        canSplit.value = !next.complete && /容纳|容量|超出|过长|截断|超过|不完整/.test(message(e))
      } catch {
        if (version !== serial) return
        reset()
      }
      issue.value = message(e)
    } finally {
      if (version === serial) { status.value = ''; pausing.value = false }
    }
  }
  async function generate() {
    if (plan.value) return run(plan.value)
    const query = input.value
    const current = preview.value
    if (!query || !scope.value || !authorized.value || !current?.token || current.problem ||
      !current.sources.length || status.value) return
    const token = ++serial
    authorized.value = false
    issue.value = ''
    status.value = '正在生成…'
    try {
      job = crypto.randomUUID()
      const { result_id, answer } = await materialStudy.generate(query, current.token, true, job)
      if (token !== serial) {
        void materialStudy.releaseResult(result_id).catch(() => {})
        return
      }
      const { token: _credential, ...snapshot } = current
      turns.value.push({
        id: result_id, task: query.mode, topic: query.question,
        files: scope.value.files,
        label: label.value,
        question: [studyTasks[query.mode], query.mode !== 'qa' ? '快速抽样' : '', query.question].filter(Boolean).join(' · '),
        preview: snapshot, answer,
      })
      job = ''
      question.value = ''
    } catch (e) {
      if (token === serial) issue.value = message(e)
    } finally {
      if (token === serial) {
        job = ''
        status.value = ''
        preview.value = undefined
      }
    }
  }
  const canInspect = computed(() => !!input.value && !status.value && (!full.value ||
    ((mode.value !== 'quiz' || Number.isInteger(count.value) && count.value >= 1 && count.value <= 20) &&
    (batchLimit.value === '' || Number.isSafeInteger(batchLimit.value) && batchLimit.value > 0))))
  return { scope, mode, plan, full, strategy, persist, partial, count, perStep, limit, batchLimit, pausing, select, split, canSplit, revised, cancel, question, preview, turns, status, issue, authorized, label, canInspect, inspect, generate, reset, exit }
}
