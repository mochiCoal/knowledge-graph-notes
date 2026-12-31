<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { OutlineController } from './usePdfOutline'
import { changeSummary, editTree, partial, subtreeEnd, type Edit } from '@/utils/pdfOutline'

const props = defineProps<{ o: OutlineController; page: number }>()
const v = computed(() => props.o.draft!.version)
const rows = computed(() => v.value.entries)
const selected = ref(rows.value[0]?.id || '')
const i = computed(() => rows.value.findIndex((e) => e.id === selected.value))
const entry = computed(() => rows.value[i.value])
const evidence = computed(() => props.o.draft!.evidence[selected.value])
const review = ref(false),
  deleting = ref(false),
  replace = ref(false),
  accept = ref(false)
const offset = ref(0)
const filtered = computed(() => rows.value.filter((e) => !review.value || !e.reviewed))
const changes = computed(() => changeSummary(props.o.saved?.current?.entries || [], rows.value))
const incomplete = computed(() => partial(v.value, props.o.doc!.total))
const depth = computed(() => rows.value.reduce((n, e) => Math.max(n, e.depth + 1), 0))
const firstError = computed(() => props.o.error.match(/第 (\d+) 项/)?.[1])
watch(review, () => {
  offset.value = 0
})
watch(selected, () => {
  deleting.value = false
})
function act(action: Edit) {
  const old = i.value
  const next = editTree(v.value, old, action, props.page)
  if (next != null) review.value = false
  if (next != null || action === 'remove' || action === 'branch') {
    const target = Math.max(0, Math.min(next ?? old, rows.value.length - 1))
    selected.value = rows.value[target]?.id || ''
    offset.value = 100 * Math.floor(target / 100)
  }
}
function selectEntry(id: string, page: number) {
  selected.value = id
  if (page >= 1 && page <= props.o.doc!.total) props.o.trial(page)
}
function usePage() {
  entry.value.page = props.page
  mark(true)
}
function mark(location = false) {
  const e = entry.value
  e.edited = true
  e.reviewed = true
  if (location) e.origin = 'manual'
}
</script>
<template>
  <section class="editor">
    <small
      >{{ rows.length }} 项 · 最深 {{ depth }} 级 · {{ o.pending }} 待核对 · 按 PDF
      实际页跳转</small
    >
    <p v-if="o.draft?.omitted">有 {{ o.draft.omitted }} 个参考标题可能遗漏，请对照原文核实。</p>
    <p v-if="!o.editing && o.saved?.revision">
      新增 {{ changes.added }}，移除 {{ changes.removed }}，可能替换 {{ changes.manual }} 个手改项。
    </p>
    <fieldset :disabled="o.saving">
      <div class="buttons">
        <label><input v-model="review" type="checkbox" />仅待核对</label>
        <button v-if="offset" @click="offset -= 100">上 100 项</button>
        <button v-if="offset + 100 < filtered.length" @click="offset += 100">下 100 项</button>
        <button v-if="o.returnPage" @click="o.back">返回第 {{ o.returnPage }} 页</button>
      </div>
      <div class="entries">
        <button
          v-for="e in filtered.slice(offset, offset + 100)"
          :key="e.id"
          :aria-pressed="selected === e.id"
          :style="{ paddingLeft: 8 + 12 * e.depth + 'px' }"
          @click="selectEntry(e.id, e.page)"
        >
          <span
            >{{ !e.reviewed ? '待核对 · ' : e.edited ? '手改 · ' : ''
            }}{{ e.title || '未命名' }}</span
          >
          <b>{{ e.page }}</b>
        </button>
        <small v-if="!filtered.length">暂无条目</small>
      </div>
      <template v-if="entry">
        <label>标题 <input v-model="entry.title" type="text" @input="mark()" /></label>
        <div class="buttons">
          <label
            >PDF 页
            <input
              v-model.number="entry.page"
              type="number"
              min="1"
              :max="o.doc?.total"
              @input="mark(true)"
          /></label>
          <button
            @click="usePage"
          >
            取当前页
          </button>
          <button
            :disabled="entry.page < 1 || entry.page > o.doc!.total"
            @click="o.trial(entry.page)"
          >
            试跳
          </button>
          <button v-if="!entry.reviewed" @click="entry.reviewed = true">已核对</button>
        </div>
        <div class="buttons">
          <button :disabled="!entry.depth" @click="act('promote')">提升</button>
          <button
            :disabled="!i || rows[i - 1].depth < entry.depth || entry.depth + 1 >= v.levels"
            @click="act('demote')"
          >
            降低
          </button>
          <button :disabled="rows.length >= 5000" @click="act('sibling')">加同级</button>
          <button
            :disabled="entry.depth + 1 >= v.levels || rows.length >= 5000"
            @click="act('child')"
          >
            加子级
          </button>
          <button @click="subtreeEnd(rows, i) > i + 1 ? (deleting = true) : act('remove')">
            删除
          </button>
        </div>
        <div v-if="deleting" class="buttons">
          <button @click="act('remove')">保留子级并上移</button
          ><button @click="act('branch')">删除整支</button
          ><button @click="deleting = false">取消</button>
        </div>
        <small
          >第 {{ i + 1 }} 项 · {{ entry.depth + 1 }} 级 ·
          {{
            entry.origin === 'manual' ? '人工定位' : entry.origin === 'ocr' ? 'OCR' : '正文'
          }}</small
        >
        <div v-if="evidence" class="context">
          <strong>{{ evidence.title }}</strong> · PDF {{ evidence.page }}
          <span v-if="evidence.printed">（印刷 {{ evidence.printed }}）</span>
          <p>{{ evidence.context }}</p>
          <p v-if="evidence.reasons.length">{{ evidence.reasons.join('、') }}</p>
        </div>
      </template>
      <button v-else @click="act('sibling')">添加首章</button>
      <p v-if="o.error" role="alert">
        {{ o.error }}
        <button v-if="firstError" @click="selected = rows[Number(firstError) - 1].id">
          定位错误项
        </button>
      </p>
      <label v-if="incomplete"
        ><input v-model="accept" type="checkbox" />确认仅保存已有文字的部分目录</label
      >
      <label v-if="o.saved?.revision"
        ><input v-model="replace" type="checkbox" />确认替换当前版本及其手改内容</label
      >
      <p v-if="o.leaving" role="alert">目录尚未保存，请选择保存、放弃或继续编辑。</p>
      <div class="buttons">
        <button
          class="primary-button"
          :disabled="
            !!o.error || !!o.pending || (incomplete && !accept) || (!!o.saved?.revision && !replace)
          "
          @click="o.save(false, accept)"
        >
          {{ o.saving ? '保存中…' : '保存并使用' }}
        </button>
        <template v-if="o.leaving">
          <button @click="o.discard">放弃草稿</button
          ><button @click="o.finishLeave(false)">继续编辑</button>
        </template>
        <button v-else @click="o.guard">退出编辑</button>
      </div>
    </fieldset>
  </section>
</template>
<style scoped>
fieldset {
  border: 0;
  margin: 0;
  padding: 0;
  min-width: 0;
}
.entries {
  max-height: clamp(100px, 22vh, 240px);
  overflow: auto;
  margin: 8px 0;
  border: 1px solid var(--color-border);
  border-radius: 8px;
}
.entries button {
  display: flex;
  justify-content: space-between;
  text-align: left;
  width: 100%;
  border: 0;
  border-radius: 0;
  gap: 8px;
}
.entries [aria-pressed='true'],
.context {
  background: var(--color-accent-soft);
}
.context {
  padding: 8px;
  border-radius: 6px;
  overflow-wrap: anywhere;
}
input[type='text'] {
  width: calc(100% - 42px);
}
input[type='number'] {
  width: 75px;
}
</style>
