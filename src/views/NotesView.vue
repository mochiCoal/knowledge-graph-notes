<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import NoteMetaPanel from '@/components/notes/NoteMetaPanel.vue'
import NoteWorkspace from '@/components/notes/NoteWorkspace.vue'
import NotesSidebar from '@/components/notes/NotesSidebar.vue'
import { useAppStore } from '@/stores/app'
import { useNotesStore } from '@/stores/notes'
import { useWorkspaceStore } from '@/stores/workspace'

const route = useRoute()
const router = useRouter()
const notes = useNotesStore()
const workspace = useWorkspaceStore()
const app = useAppStore()
const directory = ref<InstanceType<typeof NotesSidebar> | null>(null)
const pointId = () => typeof route.query.point === 'string' ? route.query.point : undefined
const noteId = () => typeof route.query.note === 'string' ? route.query.note : undefined
let ready = false

function measure() {
  workspace.width = window.innerWidth
}
workspace.resetTemporaryLayout()
measure()
watch(
  () => workspace.layout.compact,
  value => { app.compactNavigation = value },
  { immediate: true },
)

onMounted(async () => {
  window.addEventListener('resize', measure)
  if (notes.initialized) await notes.refreshCatalog()
  else await notes.initialize(false, pointId(), noteId())
  if (!directory.value) return
  ready = true
  const target = pointId()
  const article = noteId()
  if (target && (target !== notes.selectedPointId || (article && article !== notes.note?.id))) {
    await notes.selectPoint(target, article)
  }
  if (route.query.create === '1') {
    directory.value?.startNote()
    void router.replace({ name: 'notes' })
  }
})

watch([pointId, noteId], ([point, note]) => {
  if (ready && point) void notes.selectPoint(point, note)
})
watch(() => notes.selectedPointId, point => {
  workspace.drawer = null
  // 从目录手动换文时清掉上一条深链接的文章 ID。
  if (ready && point && route.name === 'notes' && point !== pointId()) {
    void router.replace({ name: 'notes', query: { point } })
  }
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', measure)
  workspace.resetTemporaryLayout()
  app.focusMode = false
  app.compactNavigation = false
  void notes.flushSave()
})
</script>

<template>
  <div class="notes-layout" @keydown.esc="workspace.drawer = null">
    <button v-if="workspace.drawer && !app.focusMode" class="shade" aria-label="关闭面板" @click="workspace.drawer = null" />
    <NotesSidebar ref="directory" :class="{ drawer: workspace.drawer === 'directory' }" />
    <NoteWorkspace />
    <NoteMetaPanel v-if="workspace.metaOpen" :class="{ drawer: workspace.drawer === 'meta' }" />
  </div>
</template>

<style scoped>
.notes-layout {
  display: flex;
  position: relative;
  width: 100%;
  height: 100%;
  min-height: 0;
  overflow: hidden;
  background: var(--color-bg);
}
.shade {
  position: absolute;
  inset: 0;
  z-index: 4;
  border: none;
  background: var(--color-overlay);
}
.notes-layout .drawer {
  position: absolute;
  z-index: 5;
  top: 0;
  box-shadow: var(--shadow-pop);
}
.drawer.notes-sidebar { left: 0; }
.drawer.note-meta { right: 0; }
</style>
