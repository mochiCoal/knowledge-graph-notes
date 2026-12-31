<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { estimatedPrice, materialStudy, type FullPlan, type StudyPage, type StudySource } from '@/services/materialStudy'
import { message } from '@/services/materials'
import { locatorLabel } from '@/utils/materialReading'
import { renderStudyMarkdown } from '@/utils/markdown'

const props = defineProps<{ plan: FullPlan; running?: boolean; pausing?: boolean; blocked?: boolean }>()
const emit = defineEmits<{ open: [source: StudySource]; generate: []; pause: []; cancel: [] }>()
const consent = defineModel<boolean>('consent')
const persist = defineModel<boolean>('persist')
const limit = defineModel<number>('limit')
const s = computed(() => props.plan.status)
const cap = computed(() => props.plan.capacity)
const total = computed(() => props.plan.coverage.reduce((n, f) => n + f.chars, 0))
const gaps = computed(() => props.plan.coverage.filter(f => f.problems.length))
const maximum = computed(() => props.plan.input.per_step ? 1 : s.value.total - s.value.done)
const amount = ref<number | ''>('')
const affordable = computed(() => {
  if (amount.value === '' || !cap.value.options.pricing) return maximum.value
  let remaining = Math.floor(amount.value * 1e6)
  for (let i = 0; i < maximum.value; i++) {
    const cost = props.plan.nodes[s.value.done + i].cost
    if (cost == null || cost > remaining) return i
    remaining -= cost
  }
  return maximum.value
})
watch(amount, () => {
  consent.value = false
  limit.value = Math.min(maximum.value, affordable.value)
})
const current = computed(() => Math.max(0, Math.min(s.value.done, s.value.total - 1)))
const index = ref(0)
const page = shallowRef<StudyPage>()
const issue = ref('')
watch(() => s.value.done, () => { if (amount.value !== '') amount.value = '' })
const ready = computed(() => !!page.value && (!props.plan.input.per_step || index.value === current.value) &&
  Number.isInteger(limit.value) && limit.value! > 0 && limit.value! <= affordable.value)
let serial = 0
function title(i: number) {
  const n = props.plan.nodes[i]
  if (!n) return ''
  if (n.children.length) return i + 1 === s.value.total ? '最终汇总' : '阶段汇总'
  return s.value.total === 1 ? '直接阅读' : props.plan.coverage[n.file!]?.name + ' · ' + n.chars + ' 字'
}
async function load(i: number, p = 0) {
  const token = ++serial
  index.value = i
  issue.value = ''
  page.value = undefined
  if (props.running || !s.value.total) return
  try {
    const result = await materialStudy.page(s.value.id, i, p)
    if (token === serial) page.value = result
  } catch (e) {
    if (token === serial) issue.value = message(e)
  }
}
async function cite(n: number) {
  const p = Math.floor((n - 1) / 12)
  const token = serial
  if (page.value?.page !== p) await load(index.value, p)
  if (serial > token + 1) return
  const source = page.value?.sources[(n - 1) % 12]
  if (source && p === page.value?.page) emit('open', source)
}
watch(() => [s.value.id, s.value.done, props.running], () => void load(current.value), { immediate: true })
onBeforeUnmount(() => { serial++ })
</script>

<template>
  <section class="plan" aria-label="全文学习">
    <header>
      <strong>{{ gaps.length ? '仅已有文字' : '全文' }} · {{ plan.coverage.length }} 份 · {{ total.toLocaleString() }} 字</strong>
      <span>{{ s.reads }} 批原文 · {{ s.total - s.reads }} 次汇总</span>
    </header>
    <p v-if="plan.input.query.question">本轮要求 · {{ plan.input.query.question }}</p>
    <p v-if="gaps.length" class="warn">{{ gaps.length }} 份资料有缺口，无法确认全文覆盖。扫描页请先做 OCR。</p>
    <details>
      <summary>逐份核对范围和缺页</summary>
      <ul tabindex="0">
        <li v-for="f in plan.coverage" :key="f.id">
          {{ f.name }} · {{ f.chars }} 字 · 已检查 {{ f.visited }}/{{ f.total ?? '未知' }} 个单元
          <span class="warn">{{ f.problems.join('，') }} {{ f.gaps.length ? ' · 缺字位置 ' + f.gaps.join('、') : '' }}</span>
        </li>
      </ul>
    </details>
    <small v-if="!plan.destination && plan.problem">未获得可用模型，以下容量仅供本地预览。</small>
    <p v-if="plan.destination">{{ plan.destination }} · {{ cap.local ? '本机执行' : '按远程处理' }}</p>
    <small>上下文 {{ cap.window }} token · 配置 {{ cap.configured ?? '未填写' }} · 运行值 {{ cap.observed ?? '未检测' }}
      {{ !cap.configured && !cap.observed ? ' · 使用保守估算' : '' }}</small>
    <p v-if="plan.problem"  class="warn" role="alert">{{ plan.problem }}</p>
    <div v-if="s.total" class="progress" role="status">
      <progress :value="s.done" :max="s.total" aria-label="已完成请求" />
      {{ s.complete ? (gaps.length ? '已有文字处理完成' : '全文处理完成') : '已完成' }} {{ s.done }}/{{ s.total }} ·
      已读 {{ s.chars }}/{{ total }} 字 · 已汇总 {{ Math.max(0, s.done - s.reads) }}/{{ s.total - s.reads }} · 已尝试 {{ s.sent }} 次
      <span v-if="running"> · 当前批计入授权，剩余 {{ Math.max(0, (s.remaining || limit || 1) - 1) }} 次</span>
    </div>
    <small v-if="s.sent">服务端报告 {{ s.reported }}/{{ s.sent }} 次<span v-if="s.reported">，输入 {{ s.input }} / 输出 {{ s.output }} token</span>。未报告部分用量未知。</small>
    <p v-if="s.unknown" class="warn">上次请求未取得可用结果，可能已计费。继续将重试本批。</p>
    <template v-if="running">
      <div class="row">
        <button class="ghost-button" :disabled="pausing" @click="emit('pause')">{{ pausing ? '本批结束后暂停' : '暂停' }}</button>
        <button class="action" @click="emit('cancel')">取消并清除</button>
      </div>
    </template>
    <template v-else-if="s.total">
      <div v-if="s.total > 1" class="row">
        <label>查看批次
          <FilterSelect :model-value="index" @update:model-value="load(Number($event))">
            <option v-for="(node, i) in plan.nodes" :key="i" :value="i" :disabled="node.children.some(child => child >= s.done)">
              {{ i + 1 }} · {{ title(i) }} {{ i < s.done ? '✓' : '' }}
            </option>
          </FilterSelect>
        </label>
        <button v-if="index !== current" class="action" @click="load(current)">{{ s.complete ? '返回最终结果' : '返回待发送批次' }}</button>
      </div>
      <p v-if="issue" role="alert" class="warn">{{ issue }}</p>
      <p v-else-if="!page" role="status">正在读取批次…</p>
      <template v-else>
        <p v-if="plan.input.query.mode === 'quiz' && s.complete && index === current">
          已生成 {{ page.points.length }}/{{ plan.input.question_count }} 题。重复、缺答案或缺出处的题目已排除。
        </p>
        <article v-for="(item, i) in page.points" :key="i">
          <div class="markdown-body" v-html="renderStudyMarkdown(item.text)" />
          <small v-if="!item.sources.length" class="warn">未标明可核对来源</small>
          <button v-for="n in item.sources" :key="n" class="action" @click="cite(n)">[{{ n }}]</button>
        </article>
        <div v-if="page.inputs.length" class="body" tabindex="0">
          <p v-for="(row, i) in page.inputs" :key="i">[{{ i + 1 }}] 来自第 {{ row.stage }} 批{{ row.verified ? '' : ' · 缺少依据' }} · {{ row.text }}</p>
        </div>
        <details v-if="page.count" :open="!page.points.length">
          <summary>核对原文 · {{ page.count }} 段</summary>
          <div class="body" tabindex="0">
            <article v-for="(src, i) in page.sources" :key="i">
              <button class="action" @click="emit('open', src)">[{{ page.page * 12 + i + 1 }}] {{ src.name }} · {{ locatorLabel(src.kind, src.locator) }}{{ src.ocr ? ' · OCR' : '' }}</button>
              <small>{{ src.title }}</small>
              <div class="excerpt">{{ src.excerpt }}</div>
            </article>
          </div>
          <div v-if="page.count > 12" class="row">
            <button class="action" :disabled="!page.page" @click="load(index, page.page - 1)">上一页</button>
            {{ page.page + 1 }}/{{ Math.ceil(page.count / 12) }}
            <button class="action" :disabled="(page.page + 1) * 12 >= page.count" @click="load(index, page.page + 1)">下一页</button>
          </div>
        </details>
        <slot v-if="s.complete && index === current && page.points.length" name="save" />
      </template>
      <template v-if="s.token && !plan.problem">
        <p>余下 {{ s.total - s.done }} 次请求，预计输入 {{ s.estimate_input }}、预留输出 {{ s.estimate_output }} token · {{ estimatedPrice(cap, s.cost) }}。实际用量与账单以服务端为准。</p>
        <label v-if="cap.options.pricing">按本次预估金额提醒
          <input v-model.number="amount" type="number" min="0" step="0.01" placeholder="可选" /> {{ cap.options.pricing.currency }}
        </label>
        <small v-if="amount !== ''">按各批估算最多可发送 {{ affordable }} 次，超出前暂停。此金额不约束实际账单。</small>
        <label v-if="maximum > 1">本次最多发送 <input v-model.number="limit" type="number" min="1" :max="affordable" /> 次，到达上限暂停</label>
        <p v-if="!affordable" class="warn">提醒金额不足以发送下一批，请调整后确认。</p>
        <label><input v-model="persist" type="checkbox" /> 在本机加密保存未完成进度（7 天）</label>
        <small v-if="persist">保存要求、阶段结果、引用和计数，可能含敏感信息。退出后从「选择资料」恢复，取消会清除。</small>
        <label><input v-model="consent" type="checkbox" :disabled="!ready || blocked" />
          同意将{{ plan.input.per_step ? '当前批次' : '计划范围内的原文及后续生成的阶段摘要' }}、文件名、标题、位置、OCR 标记和要求发送给上述模型，最多 {{ limit }} 次。已发送内容无法撤回。
        </label>
        <div class="row">
          <button class="primary-button" :disabled="!ready || !consent || blocked" @click="emit('generate')">{{ s.sent ? '确认并继续' : '确认并开始' }}</button>
          <button class="action" @click="emit('cancel')">取消并清除</button>
        </div>
      </template>
    </template>
  </section>
</template>

<style scoped>
.plan { display: grid; gap: 8px; min-width: 0; padding: 14px; border: 1px solid var(--color-border); border-radius: var(--radius-lg); font-size: 13px; background: var(--color-surface); }
.plan > *, article { min-width: 0; overflow-wrap: anywhere; }
header, .row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
header { justify-content: space-between; }
header span, small { color: var(--color-text-muted); }
.warn { color: var(--color-warning); }
summary, label { cursor: pointer; }
summary, .progress { color: var(--color-text-secondary); }
progress { width: 100%; display: block; accent-color: var(--color-accent); }
ul, .body { max-height: min(30vh, 320px); overflow: auto; padding: 6px 12px; }
.body { background: var(--color-accent-soft); border-radius: var(--radius-md); }
.excerpt { white-space: pre-wrap; }
article { padding-block: 6px; font-size: 14px; }
article :deep(pre) { overflow-x: auto; }
.action { border: 0; background: transparent; color: var(--color-accent-strong); text-align: left; padding: 3px; }
.action:hover { text-decoration: underline; }
button:disabled { opacity: .55; cursor: default; }
input[type=number] { width: 78px; border: 1px solid var(--color-border); background: var(--color-surface); color: inherit; padding: 4px; border-radius: var(--radius-sm); }
.filter-select { width: min(280px, 50cqi); }
</style>
