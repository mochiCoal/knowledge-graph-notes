<script setup lang="ts">
import { computed } from 'vue'
import { locatorLabel } from '@/utils/materialReading'
import { estimatedPrice, type StudyPreview, type StudySource } from '@/services/materialStudy'
import type { Material } from '@/services/materials'

const props = defineProps<{
  preview: Omit<StudyPreview, 'token'>
  files: Material[]
  expanded?: boolean
}>()
defineEmits<{ open: [source: StudySource] }>()
const names = computed(() => new Map(props.files.map(file => [file.id, file.name])))
const reasons = { no_text: '无可用文字', no_match: '未命中', duplicate: '内容重复', sample: '未抽到', budget: '超出本次限额' }
</script>

<template>
  <div class="evidence">
    <strong>本次来源 · {{ preview.sources.length }} 段 · 覆盖 {{ preview.covered_files }}/{{ preview.total_files }} 份资料</strong>
    <span>可检索 {{ preview.searchable_files }}/{{ preview.total_files }} 份</span>
    <div v-if="preview.capacity">
      上下文 {{ preview.capacity.window }} token · 预计输入 {{ preview.estimated_input }} · 预留输出 {{ preview.reserved_output }} ·
      {{ estimatedPrice(preview.capacity, preview.cost) }} · 最多 1 次请求
    </div>
    <p v-if="!preview.searchable_files">没有可检索文字。请补建缺失索引，扫描页请先做 OCR。</p>
    <p v-else-if="!preview.sources.length">没有匹配关键词。请补充具体概念或调整范围，本次不会发送请求。</p>
    <p v-if="preview.focus_missed">未找到指定重点，以下为按位置抽样的片段。</p>
    <p v-if="preview.context_limited && !preview.problem">已按当前模型的估算容量缩减来源。</p>
    <details v-if="preview.omitted_files.length">
      <summary>未覆盖 {{ preview.omitted_files.length }} 份，查看原因</summary>
      <ul class="omitted">
        <li v-for="item in preview.omitted_files" :key="item.id">
          {{ names.get(item.id) || '范围内新增资料' }} · {{ reasons[item.reason] }}
        </li>
      </ul>
    </details>
    <details v-if="preview.sources.length" :open="expanded">
      <summary>核对原文片段</summary>
      <div class="excerpts" tabindex="0" aria-label="本次原文片段">
        <div v-for="(s, i) in preview.sources" :key="i" class="source">
          <button @click="$emit('open', s)">[{{ i + 1 }}] {{ s.name }} · {{ locatorLabel(s.kind, s.locator) }}</button>
          <small>{{ s.selection === 'match' ? '关键词命中' : '位置抽样' }}{{ s.ocr ? ' · OCR 识别' : '' }}</small>
          <b v-if="s.title">{{ s.title }}</b>
          <div>{{ s.excerpt }}</div>
        </div>
      </div>
    </details>
  </div>
</template>

<style scoped>
.evidence { padding: 14px 16px; border: 1px solid var(--color-border); border-radius: var(--radius-lg); background: var(--color-surface); font-size: 13px; }
span, small { display: inline-block; margin-left: 10px; color: var(--color-text-muted); font-size: 12px; }
details, p { margin-top: 7px; }
p { color: var(--color-warning); }
summary { cursor: pointer; color: var(--color-text-secondary); }
.omitted, .excerpts { max-height: min(30vh, 290px); overflow-y: auto; padding-right: 8px; }
.source { padding: 10px 0; }
.source + .source { border-top: 1px solid var(--color-border); }
.source div { white-space: pre-wrap; color: var(--color-text-secondary); }
b { display: block; font-weight: 500; margin: 3px 0; }
button { border: none; background: transparent; color: var(--color-accent); padding: 0; text-align: left; overflow-wrap: anywhere; }
button:hover { text-decoration: underline; }
</style>
