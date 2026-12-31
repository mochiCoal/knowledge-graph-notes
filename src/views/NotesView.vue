<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { onBeforeRouteLeave, useRoute, useRouter } from 'vue-router'
import NoteMetaPanel from '@/components/notes/NoteMetaPanel.vue'
import NoteWorkspace from '@/components/notes/NoteWorkspace.vue'
import NotesSidebar from '@/components/notes/NotesSidebar.vue'
import { useNoteNavigation } from '@/composables/useNoteNavigation'
import { notesApi } from '@/services/notes'
import { useAppStore } from '@/stores/app'
import { useNotesStore } from '@/stores/notes'
import { useWorkspaceStore } from '@/stores/workspace'
import {
  buildNoteRoute,
  noteRouteExtras,
  resolveNoteTarget,
} from '@/utils/noteNavigation'

const route = useRoute()
const router = useRouter()
const notes = useNotesStore()
const workspace = useWorkspaceStore()
const app = useAppStore()
const noteNav = useNoteNavigation()
const directory = ref<InstanceType<typeof NotesSidebar> | null>(null)
const editor = ref<InstanceType<typeof NoteWorkspace> | null>(null)
const meta = ref<InstanceType<typeof NoteMetaPanel> | null>(null)
const pointId = () => typeof route.query.point === 'string' ? route.query.point : undefined
const noteId = () => typeof route.query.note === 'string' ? route.query.note : undefined
let ready = false
let routeTargetToken = 0
let applying = false
let leaving = false
let internalTarget: string | null = null
let extras: Record<string, string> = {}

function measure() {
  workspace.width = window.innerWidth
}
app.notesNavigation = true
workspace.resetTemporaryLayout()
measure()
watch(
  () => workspace.layout.compact,
  value => { app.compactNavigation = value },
  { immediate: true },
)

async function syncActive() {
  if (!ready || leaving || route.name !== 'notes') return
  const point = notes.selectedPointId
  const id = notes.note?.id
  const draft = !!point && !id && !!notes.createId
  if (pointId() === (point ?? undefined) && noteId() === id &&
      (route.query.draft === '1') === draft && !route.query.create) return
  const target = point ? buildNoteRoute(point, id, extras) : { name: 'notes', query: { ...extras } }
  if (draft) target.query.draft = '1'
  const signature = JSON.stringify(target.query)
  internalTarget = signature
  try { await router.replace(target) }
  finally { if (internalTarget === signature) internalTarget = null }
}

async function followRoute(returning = false) {
  const point = pointId()
  const id = noteId()
  const incoming = noteRouteExtras(route.query)
  const token = ++routeTargetToken
  applying = true
  notes.cancelOpen()
  try {
    if (route.query.create === '1') {
      extras = incoming
      directory.value?.startNote()
      return
    }
    if (!point) {
      extras = incoming
      if (returning && notes.note) await notes.reloadSelectedNote(notes.note.id)
      return
    }
    if (!id && route.query.draft === '1' && notes.selectedPointId === point && notes.createId) {
      extras = incoming
      return
    }
    if (id && notes.selectedPointId === point && notes.note?.id === id && !returning) {
      extras = incoming
      return
    }
    if (!notes.knowledgePoints.some(p => p.id === point)) { noteNav.notifyStale(); return }
    let targetId = id
    if (!id) {
      const rows = await notesApi.listPointNotes(point)
      if (token !== routeTargetToken) return
      const target = resolveNoteTarget(rows)
      if (target.kind === 'choose') {
        noteNav.presentChoices(point, target.choices, incoming)
        return
      }
      if (target.kind === 'single') targetId = target.noteId
    }
    const ok = await notes.selectPoint(point, targetId, returning || !targetId)
    if (token !== routeTargetToken) return
    if (ok) extras = incoming
    else if (notes.saveStatus !== 'error') noteNav.notifyStale()
  } catch {
    if (token === routeTargetToken) noteNav.notifyError('无法读取笔记，请稍后重试')
  } finally {
    if (token === routeTargetToken) {
      applying = false
      await syncActive()
    }
  }
}

onMounted(async () => {
  window.addEventListener('resize', measure)
  const returning = notes.initialized
  if (returning) await notes.refreshCatalog()
  else await notes.initialize(false, undefined, undefined, !!pointId())
  if (!directory.value) return
  ready = true
  await followRoute(returning)
})

watch(() => route.fullPath, () => {
  if (internalTarget === JSON.stringify(route.query)) return
  if (ready && route.name === 'notes') void followRoute()
})
watch(() => [notes.selectedPointId, notes.note?.id, notes.createId], () => {
  workspace.drawer = null
  if (!applying) void syncActive()
})

onBeforeRouteLeave(async () => {
  notes.cancelOpen()
  routeTargetToken++
  applying = false
  leaving = true
  const ok = await notes.flushSave()
  if (!ok) { leaving = false; await syncActive() }
  return ok
})

onBeforeUnmount(() => {
  ready = false
  routeTargetToken++
  window.removeEventListener('resize', measure)
  workspace.resetTemporaryLayout()
  app.focusMode = false
  app.compactNavigation = false
  app.notesNavigation = false
})
</script>

<template>
  <div class="notes-layout" @keydown.esc="workspace.drawer = null">
    <button v-if="workspace.drawer && !app.focusMode" class="shade" aria-label="关闭面板" @click="workspace.drawer = null" />
    <NotesSidebar ref="directory" :class="{ drawer: workspace.drawer === 'directory' }"
      @choose-template="editor?.chooseTemplate()" />
    <NoteWorkspace ref="editor" :outline-target="meta?.outlineTarget" @new-note="directory?.startNote()" />
    <NoteMetaPanel
      v-if="workspace.metaOpen"
      ref="meta"
      :class="{ drawer: workspace.drawer === 'meta' }"
      :card-busy="editor?.cardBusy"
      @card-menu="editor?.showCardMenu($event)"
    />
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
