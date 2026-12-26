<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { Preview } from '@/utils/materialPreview'

const props = defineProps<{ doc: Preview; page: number }>()
defineEmits<{ go: [page: number] }>()

// Fixed rows keep the scroll position stable even for mixed-size books.
const rowHeight = 146
const height = ref(0)
const top = ref(0)
const list = ref<HTMLDivElement>()
const first = computed(() => Math.max(0, Math.floor(top.value / rowHeight) - 1) * 2)
const visible = computed(() => {
  const count = Math.min(props.doc.total - first.value, (Math.ceil(height.value / rowHeight) + 3) * 2)
  return Array.from({ length: count }, (_, i) => first.value + i + 1)
})

function follow() {
  const el = list.value
  if (!el) return
  const y = Math.floor((props.page - 1) / 2) * rowHeight
  if (y < el.scrollTop || y + rowHeight > el.scrollTop + el.clientHeight) {
    el.scrollTop = y - (el.clientHeight - rowHeight) / 2
    top.value = el.scrollTop
  }
}

let version = 0
const observer = new ResizeObserver(() => {
  height.value = list.value?.clientHeight || 0
  follow()
})
onMounted(() => observer.observe(list.value!))
onBeforeUnmount(() => {
  version++
  observer.disconnect()
})
watch(() => props.page, follow)
watch(visible, async pages => {
  const token = ++version
  await nextTick()
  for (const page of pages) {
    if (token !== version) break
    const holder = list.value?.querySelector<HTMLElement>('[data-thumb="' + page + '"]')
    if (!holder || holder.childElementCount) continue
    const canvas = document.createElement('canvas')
    holder.append(canvas)
    try {
      await props.doc.render?.(canvas, page, 0.35)
    } catch {
      holder.textContent = '预览失败'
    }
  }
}, { immediate: true })
</script>

<template>
  <div ref="list" class="thumb-list" @scroll.passive="top = list!.scrollTop">
    <div class="rows" :style="{ height: Math.ceil(doc.total / 2) * rowHeight + 'px' }">
      <button v-for="n in visible" :key="n" type="button" :aria-label="'第 ' + n + ' 页'"
        :aria-current="n === page ? 'page' : undefined" @click="$emit('go', n)"
        :style="{ top: Math.floor((n - 1) / 2) * rowHeight + 'px', left: n % 2 ? '0' : '50%' }">
        <span :data-thumb="n"></span>{{ n }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.thumb-list {
  flex: 1;
  overflow-y: auto;
  overflow-anchor: none;
  min-height: 0;
}
.rows { position: relative; }
button {
  position: absolute;
  width: 49%;
  height: 140px;
  padding: 5px;
  border-radius: 6px;
  background: transparent;
  border: 1px solid transparent;
  font-size: 12px;
}
button:hover { background: var(--color-surface-hover); }
button[aria-current] {
  color: var(--color-accent-strong);
  border-color: var(--color-accent);
  background: var(--color-accent-soft);
}
span { display: grid; place-items: center; height: 106px; margin-bottom: 3px; }
span :deep(canvas) { width: 100%; height: 106px; object-fit: contain; }
</style>
