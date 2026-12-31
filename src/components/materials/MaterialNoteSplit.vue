<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from 'vue'
import MarkdownEditorPanes from '@/components/notes/MarkdownEditorPanes.vue'
import SaveStatusIndicator from '@/components/notes/SaveStatusIndicator.vue'
import { materials, message } from '@/services/materials'
import type { EditorMode, SaveStatus } from '@/types'

const props = defineProps<{ materialId: string; materialName?: string }>()
const emit = defineEmits<{ close: [] }>()

const modes: { value: EditorMode; label: string }[] = [
  { value: 'edit', label: '编辑' },
  { value: 'split', label: '分屏' },
  { value: 'preview', label: '预览' },
]
const mode = ref<EditorMode>('split')
const panesRef = ref<InstanceType<typeof MarkdownEditorPanes> | null>(null)
const content = ref('')
const loaded = ref(false)
const loadError = ref('')
const saveError = ref('')
const status = ref<SaveStatus>('idle')
const savedAt = ref<Date | null>(null)

let currentId = ''
let token = 0
let dirty = false
let timer: number | null = null
let pending: Promise<void> = Promise.resolve()

function clearTimer() {
  if (timer !== null) {
    window.clearTimeout(timer)
    timer = null
  }
}

function flush(): Promise<void> {
  clearTimer()
  const id = currentId
  if (!id || !dirty) return pending
  dirty = false
  const snapshot = content.value
  status.value = 'saving'
  saveError.value = ''
  const run = materials
    .saveNoteDraft(id, snapshot)
    .then((stamp) => {
      if (currentId !== id) return
      if (content.value !== snapshot) {
        dirty = true
        status.value = 'dirty'
        return
      }
      status.value = 'saved'
      savedAt.value = new Date(stamp || Date.now())
    })
    .catch((e) => {
      if (currentId !== id) return
      dirty = true
      status.value = 'error'
      saveError.value = message(e)
    })
  pending = run.then(() => undefined)
  return pending
}

function schedule() {
  clearTimer()
  timer = window.setTimeout(() => {
    timer = null
    void flush()
  }, 800)
}

function updateContent(value: string) {
  content.value = value
  if (!loaded.value || loadError.value) return
  dirty = true
  status.value = 'dirty'
  schedule()
}

function onKeydown(event: KeyboardEvent) {
  if (event.isComposing) return
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's') {
    event.preventDefault()
    void flush()
  }
}

async function load(id: string) {
  await flush()
  const my = ++token
  currentId = id
  loaded.value = false
  loadError.value = ''
  saveError.value = ''
  status.value = 'idle'
  savedAt.value = null
  content.value = ''
  dirty = false
  try {
    const draft = await materials.noteDraft(id)
    if (my !== token) return
    content.value = draft?.content ?? ''
    loaded.value = true
    if (draft) {
      status.value = 'saved'
      savedAt.value = new Date(draft.updated_at)
    }
  } catch (e) {
    if (my !== token) return
    loadError.value = message(e)
    loaded.value = true
  }
}

watch(
  () => props.materialId,
  (id) => {
    panesRef.value?.closeFind(false)
    panesRef.value?.closeOutline(false)
    void load(id)
  },
  { immediate: true },
)

function onBeforeUnload() {
  void flush()
}
if (typeof window !== 'undefined') window.addEventListener('beforeunload', onBeforeUnload)
onBeforeUnmount(() => {
  if (typeof window !== 'undefined') window.removeEventListener('beforeunload', onBeforeUnload)
  void flush()
})
</script>

<template>
  <aside class="material-note" aria-label="资料分屏笔记">
    <header>
      <strong>分屏笔记</strong>
      <small>{{ materialName || '' }}</small>
      <div class="modes" role="group" aria-label="分屏笔记视图">
        <button
          v-for="item in modes"
          :key="item.value"
          type="button"
          :class="{ active: mode === item.value }"
          @click="mode = item.value"
        >
          {{ item.label }}
        </button>
      </div>
      <SaveStatusIndicator :status="status" :saved-at="savedAt" @retry="flush" />
      <button type="button" class="close" aria-label="关闭分屏笔记" @click="emit('close')">×</button>
    </header>
    <p v-if="loadError" class="alert-bar alert-bar--error" role="alert">{{ loadError }}</p>
    <p v-else-if="saveError" class="alert-bar alert-bar--error" role="alert">
      草稿保存失败：{{ saveError }}
    </p>
    <MarkdownEditorPanes
      :session-key="materialId"
      ref="panesRef"
      :model-value="content"
      :mode="loaded ? mode : 'preview'"
      :disabled="!loaded"
      :preview-placeholder="loaded ? '预览会显示在这里' : '正在加载草稿…'"
      placeholder="在这里记录阅读笔记…"
      aria-label="资料分屏笔记编辑区"
      @update:model-value="updateContent"
      @keydown="onKeydown"
    />
  </aside>
</template>

<style scoped>
.material-note {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
  background: var(--color-editor);
  border: 1px solid var(--color-border);
  border-radius: 10px;
  overflow: hidden;
}
header {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  padding: 6px 10px;
  border-bottom: 1px solid var(--color-border);
  background: var(--color-surface-soft);
  font-size: 13px;
}
header small {
  color: var(--color-text-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 180px;
}
.modes {
  display: inline-flex;
  gap: 4px;
  margin-left: auto;
}
.modes button,
.close {
  padding: 3px 8px;
  border: 1px solid var(--color-border);
  border-radius: 6px;
  background: var(--color-surface);
  color: inherit;
  font-size: 12px;
}
.modes button.active {
  border-color: var(--color-accent);
  color: var(--color-accent);
  font-weight: 600;
}
.close {
  font-size: 15px;
  line-height: 1;
}
.material-note :deep(.note-panes) {
  flex: 1;
  min-height: 0;
}
</style>
