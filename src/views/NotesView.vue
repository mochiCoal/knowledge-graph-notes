<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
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
const pointId = () => typeof route.query.point === 'string' ? route.query.point : undefined
const noteId = () => typeof route.query.note === 'string' ? route.query.note : undefined
let ready = false
let routeTargetToken = 0
let activeRouteTarget: { token: number; point: string } | null = null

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

function restoreCurrentRoute(): void {
  const currentPoint = notes.selectedPointId
  const currentNote = notes.note?.id
  if (currentPoint && currentNote) {
    void router.replace(buildNoteRoute(currentPoint, currentNote))
  } else if (currentPoint) {
    void router.replace(buildNoteRoute(currentPoint))
  } else {
    void router.replace({ name: 'notes' })
  }
}

async function openRouteTarget(point: string, article: string | null): Promise<void> {
  if (
    notes.selectedPointId === point &&
    article !== null &&
    notes.note?.id === article
  ) {
    return
  }

  const token = ++routeTargetToken
  activeRouteTarget = { token, point }
  try {
    let titles: [string, string][]
    try {
      titles = await notesApi.listPointNotes(point)
    } catch (error) {
      if (token !== routeTargetToken) return
      noteNav.notifyError(
        `无法打开笔记：${error instanceof Error ? error.message : String(error)}`,
      )
      restoreCurrentRoute()
      return
    }
    if (token !== routeTargetToken) return

    const extras = noteRouteExtras(route.query)
    const target = resolveNoteTarget(titles, article)
    if (target.kind === 'stale') {
      noteNav.notifyStale()
      restoreCurrentRoute()
      return
    }
    if (target.kind === 'choose') {
      noteNav.presentChoices(point, target.choices, extras)
      return
    }

    if (target.kind === 'empty') {
      await notes.selectPoint(point)
      if (token !== routeTargetToken) return
      await syncRouteToSelection(point, extras)
      return
    }

    await notes.selectPoint(point, target.noteId)
    if (token !== routeTargetToken) return
    if (notes.selectedPointId === point && notes.note?.id === target.noteId) {
      await syncRouteToSelection(point, extras)
    }
  } finally {
    if (activeRouteTarget?.token === token) activeRouteTarget = null
  }
}

async function syncRouteToSelection(
  point: string,
  extras: Record<string, string>,
): Promise<void> {
  if (route.name !== 'notes') return
  const currentNote = notes.note?.id ?? null
  if (pointId() === point && (noteId() ?? null) === currentNote) return
  await router.replace(buildNoteRoute(point, currentNote, extras))
}

onMounted(async () => {
  window.addEventListener('resize', measure)
  if (notes.initialized) await notes.refreshCatalog()
  else await notes.initialize(false)
  if (!directory.value) return
  ready = true
  const target = pointId()
  if (target) {
    await openRouteTarget(target, noteId() ?? null)
  }
  if (route.query.create === '1') {
    directory.value?.startNote()
    void router.replace({ name: 'notes' })
  }
})

watch([pointId, noteId], ([point, article]) => {
  if (ready && point) void openRouteTarget(point, article ?? null)
})
watch(() => notes.selectedPointId, point => {
  workspace.drawer = null
  if (activeRouteTarget?.point === point) return
  if (ready && point && route.name === 'notes' && point !== pointId()) {
    void router.replace(buildNoteRoute(point, notes.note?.id, noteRouteExtras(route.query)))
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
