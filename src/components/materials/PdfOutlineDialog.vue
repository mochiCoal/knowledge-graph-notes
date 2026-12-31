<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import type { OutlineController } from './usePdfOutline'
import PdfOutlineEditor from './PdfOutlineEditor.vue'
import { labels, rangeText } from '@/utils/pdfOutline'

const props = defineProps<{
  o: OutlineController
  name: string
  page: number
  indexHint: string
  indexing: boolean
}>()
defineEmits<{ rebuild: []; ocr: []; settings: [] }>()
const plan = computed(() => props.o.progress)
const coverage = computed(() => props.o.draft?.version.coverage || plan.value?.coverage)
const box = ref<HTMLElement>()
watch(
  () => [props.o.drawer, props.o.leaving],
  async () => {
    if (props.o.drawer) {
      await nextTick()
      box.value?.focus()
    }
  },
)
</script>
<template>
  <aside
    v-if="o.doc && o.drawer"
    ref="box"
    class="outline-drawer"
    aria-label="AI 目录"
    tabindex="-1"
  >
    <header>
      <strong>{{ o.draft ? '核对与编辑目录' : '生成 AI 目录' }}</strong>
      <button @click="o.escape">{{ o.leaving ? '继续编辑' : '收起' }}</button>
    </header>
    <div class="content">
      <b>{{ name }}</b> · {{ o.doc.total }} 页
      <p v-if="o.problem || plan?.problem" role="alert">{{ o.problem || plan?.problem }}</p>
      <p v-if="o.notice">{{ o.notice }}</p>
      <details v-if="coverage" :open="!o.draft">
        <summary>
          索引已访问 {{ coverage.visited }} / {{ o.doc.total }} 页 ·
          {{
            coverage.missing.length || coverage.visited < o.doc.total ? '部分分析' : '全页有文字'
          }}
        </summary>
        <p>
          OCR 补足 {{ rangeText(coverage.ocr) }}<br />缺字 {{ rangeText(coverage.missing)
          }}<br />未访问
          {{ coverage.visited < o.doc.total ? coverage.visited + 1 + '–' + o.doc.total : '无' }}
        </p>
        <p v-if="coverage.gaps.length">长区间未发现标题 {{ rangeText(coverage.gaps) }}</p>
      </details>
      <PdfOutlineEditor v-if="o.draft" :o="o" :page="page" />
      <template v-else>
        <template v-if="!plan?.batches">
          <p>智能还原 · 仅分析这份 PDF。按原文保留标题、编号与语言，先在本地检查来源和费用。</p>
          <fieldset :disabled="!!o.busy">
            <label
              >详细程度
              <FilterSelect class="select" :model-value="o.settings.levels" @update:model-value="o.settings.levels = Number($event)">
                <option v-for="level in [2, 3, 4]" :key="level" :value="level">
                  {{ labels[level] }} · 最多 {{ level }} 级
                </option>
              </FilterSelect>
            </label>
            <label
              >对话模型
              <FilterSelect class="select" v-model="o.settings.provider">
                <option value="">
                  {{ o.models.length ? '请选择对话模型' : '未配置可用模型' }}
                </option>
                <option v-for="m in o.models" :key="m.id" :value="m.id">{{ m.label }}</option>
              </FilterSelect>
            </label>
            <div><button @click="$emit('settings')">模型设置</button></div>
            <label
              ><input v-model="o.settings.partial" type="checkbox" />有缺字时仅处理已有文字</label
            >
            <label><input v-model="o.settings.per_step" type="checkbox" />每批单独确认</label>
            <small>{{
              indexing ? '正在提取或索引，请稍候' : indexHint || '本地分析会复核分段索引与已有 OCR'
            }}</small>
            <div class="buttons">
              <button class="primary-button" :disabled="indexing" @click="o.analyze">
                本地分析并预览
              </button>
              <button :disabled="indexing" @click="$emit('rebuild')">重建索引</button>
              <button @click="$emit('ocr')">本页 OCR</button>
            </div>
          </fieldset>
        </template>
        <template v-else>
          <p>{{ labels[o.settings.levels] }} · {{ plan.count }} 个候选 · {{ plan.destination }}</p>
          <p v-if="plan.unmatched">有 {{ plan.unmatched }} 个参考标题未找到正文，不会直接定位。</p>
          <progress :value="plan.done" :max="plan.batches.length" />
          <p>已完成 {{ plan.done }} / {{ plan.batches.length }} 批 · 已发 {{ plan.sent }} 次请求</p>
          <p v-if="plan.batches[plan.done]">
            当前 PDF 第 {{ plan.batches[plan.done].from }}–{{ plan.batches[plan.done].to }} 页 ·
            含本批还需完成 {{ plan.batches.length - plan.done }} 批
          </p>
          <p>
            窗口 {{ plan.window }} · 预计剩余输入 {{ plan.tokens }} token · 每批预留输出
            {{ plan.reserved }} token
          </p>
          <strong>{{
            plan.cost
              ? '剩余预估费用 ' + (plan.cost.micros / 1000000).toFixed(6) + ' ' + plan.cost.currency
              : '费用未知'
          }}</strong>
          <p>
            {{ plan.perStep ? '逐批确认' : '一次确认' }} ·
            <template v-if="!o.busy">
              本次请求上限 {{ plan.perStep ? 1 : plan.batches.length - plan.done }} 次。
            </template>
            发送标题、相邻信息和校对指令。已发请求可能计费。
          </p>
          <template v-if="!o.busy">
            <FilterSelect
              class="select"
              :model-value="o.index"
              aria-label="预览批次"
              @update:model-value="o.viewBatch(Number($event))"
            >
              <option v-for="(b, i) in plan.batches" :key="i" :value="i">
                第 {{ i + 1 }} 批 · {{ b.from }}–{{ b.to }} 页 · {{ b.tokens }} token
              </option>
            </FilterSelect>
            <details v-if="o.batch">
              <summary>查看本批实际发送内容</summary>
              <pre v-for="m in o.batch.messages" :key="m.role">{{ m.role }} · {{ m.content }}</pre>
            </details>
            <div class="buttons">
              <button
                v-if="o.index !== plan.done || !o.batch?.token"
                @click="o.viewBatch(plan.done)"
              >
                查看当前批
              </button>
              <button v-else class="primary-button" @click="o.confirm">
                {{ o.problem ? '重新确认并重试' : '确认并生成' }}
              </button>
              <button @click="o.split">拆分当前批</button
              ><button @click="o.stop(false)">调整设置</button>
            </div>
          </template>
        </template>
        <p v-if="o.busy" role="status">{{ o.busy }}</p>
        <button v-if="o.busy || o.task" @click="o.stop()">
          {{ o.busy ? '停止' : '取消计划' }}
        </button>
      </template>
    </div>
  </aside>
</template>
<style scoped>
.outline-drawer {
  position: absolute;
  z-index: 6;
  top: 50px;
  right: 12px;
  max-height: calc(100% - 64px);
  width: min(390px, calc(100% - 24px));
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 12px;
  box-shadow: 0 8px 32px #0002;
  display: flex;
  flex-direction: column;
  font-size: 13px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
header {
  padding: 10px 14px;
  border-bottom: 1px solid var(--color-border);
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.content {
  padding: 14px;
  overflow: auto;
  overscroll-behavior: contain;
}
fieldset {
  border: 0;
  display: grid;
  gap: 8px;
  margin: 0;
  padding: 0;
  min-width: 0;
}
:deep(.buttons) {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  margin: 8px 0;
}
:deep(button:not(.primary-button, .filter-select > button)),
:deep(input:not([type='checkbox'])) {
  font: inherit;
  background: var(--color-surface);
  color: inherit;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  padding: 5px 8px;
  max-width: 100%;
  box-sizing: border-box;
}
:deep(button:not(.filter-select > button)):hover {
  background: var(--color-accent-soft);
  color: var(--color-accent-strong);
}
:deep(button),
summary {
  cursor: pointer;
}
:deep(button:disabled) {
  opacity: 0.55;
  cursor: default;
}
:deep(label) {
  display: block;
  margin: 4px 0;
}
:deep([role='alert']) {
  color: var(--color-danger, #b54c2e);
}
:deep(p) {
  margin: 6px 0;
}
details {
  background: var(--color-surface-soft);
  padding: 8px;
  border-radius: 8px;
  margin: 8px 0;
}
pre {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  line-height: 1.5;
  font-size: 12px;
  max-height: 200px;
  overflow: auto;
}
progress {
  width: 100%;
}
</style>
