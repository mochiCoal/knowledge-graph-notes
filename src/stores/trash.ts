import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { parseNoteError } from '@/services/notes'
import { useMasteryStore } from '@/stores/mastery'
import {
  isValidRetentionDays,
  trashApi,
  TRASH_RETENTION_HINT,
} from '@/services/trash'
import type {
  Note,
  TrashNoteItem,
  TrashSettingsView,
  TrashSubtreeItem,
  TrashSubtreeRestoreOptions,
  TrashSubtreeRestorePreview,
  TrashSubtreeRestoreResult,
} from '@/types'

export type TrashTab = 'notes' | 'subtrees'

function errorMessage(error: unknown): string {
  return parseNoteError(error).message
}

/** 笔记回收站与知识点 / 课程子树回收站状态 */
export const useTrashStore = defineStore('trash', () => {
  const activeTab = ref<TrashTab>('notes')
  const notes = ref<TrashNoteItem[]>([])
  const subtrees = ref<TrashSubtreeItem[]>([])
  const settings = ref<TrashSettingsView>({ retention_days: 30 })

  const notesLoaded = ref(false)
  const subtreesLoaded = ref(false)
  const isLoadingNotes = ref(false)
  const isLoadingSubtrees = ref(false)
  const isLoadingSettings = ref(false)
  const updatingSettings = ref(false)
  const emptyBusy = ref(false)
  const actionBusyId = ref<string | null>(null)

  const notesError = ref('')
  const subtreesError = ref('')
  const settingsError = ref('')
  const actionError = ref('')
  const notice = ref('')

  let notesRequest = 0
  let subtreesRequest = 0
  let settingsRequest = 0

  const hasAnyTrash = computed(() => notes.value.length > 0 || subtrees.value.length > 0)

  function clearNotice(): void {
    notice.value = ''
  }

  function clearActionError(): void {
    actionError.value = ''
  }

  async function loadSettings(): Promise<void> {
    const request = ++settingsRequest
    isLoadingSettings.value = true
    settingsError.value = ''
    try {
      const result = await trashApi.getSettings()
      if (request === settingsRequest) settings.value = result
    } catch (error) {
      if (request === settingsRequest) settingsError.value = errorMessage(error)
    } finally {
      if (request === settingsRequest) isLoadingSettings.value = false
    }
  }

  async function loadNotes(): Promise<void> {
    const request = ++notesRequest
    isLoadingNotes.value = true
    notesError.value = ''
    try {
      const result = await trashApi.listTrashNotes()
      if (request === notesRequest) {
        notes.value = result
        notesLoaded.value = true
      }
    } catch (error) {
      if (request === notesRequest) notesError.value = errorMessage(error)
    } finally {
      if (request === notesRequest) isLoadingNotes.value = false
    }
  }

  async function loadSubtrees(): Promise<void> {
    const request = ++subtreesRequest
    isLoadingSubtrees.value = true
    subtreesError.value = ''
    try {
      const result = await trashApi.listSubtrees()
      if (request === subtreesRequest) {
        subtrees.value = result
        subtreesLoaded.value = true
      }
    } catch (error) {
      if (request === subtreesRequest) subtreesError.value = errorMessage(error)
    } finally {
      if (request === subtreesRequest) isLoadingSubtrees.value = false
    }
  }

  async function initialize(): Promise<void> {
    actionError.value = ''
    notice.value = ''
    await loadNotes()
    if (activeTab.value === 'subtrees') await loadSubtrees()
  }

  async function selectTab(tab: TrashTab): Promise<void> {
    activeTab.value = tab
    actionError.value = ''
    if (tab === 'notes') {
      await loadNotes()
    } else if (!subtreesLoaded.value || subtreesError.value) {
      await loadSubtrees()
    }
  }

  async function updateRetentionDays(days: number): Promise<boolean> {
    if (updatingSettings.value) return false
    actionError.value = ''
    if (!isValidRetentionDays(days)) {
      actionError.value = '保留期限必须是 1–365 之间的整数'
      return false
    }
    updatingSettings.value = true
    try {
      settings.value = await trashApi.updateSettings(days)
      notice.value = `保留期限已更新为 ${settings.value.retention_days} 天，${TRASH_RETENTION_HINT}`
      return true
    } catch (error) {
      actionError.value = errorMessage(error)
      return false
    } finally {
      updatingSettings.value = false
    }
  }

  async function restoreNote(item: TrashNoteItem): Promise<Note | null> {
    if (actionBusyId.value) return null
    actionBusyId.value = `note:${item.note_id}`
    actionError.value = ''
    try {
      const restored = await trashApi.restoreNote(item.note_id)
      notes.value = notes.value.filter((entry) => entry.note_id !== item.note_id)
      notice.value = `已恢复笔记「${restored.title}」`
      useMasteryStore().invalidate()
      return restored
    } catch (error) {
      actionError.value = errorMessage(error)
      return null
    } finally {
      actionBusyId.value = null
    }
  }

  async function purgeNote(item: TrashNoteItem): Promise<boolean> {
    if (actionBusyId.value) return false
    actionBusyId.value = `note:${item.note_id}`
    actionError.value = ''
    try {
      await trashApi.purgeNote(item.note_id)
      notes.value = notes.value.filter((entry) => entry.note_id !== item.note_id)
      notice.value = `已彻底删除笔记「${item.title}」`
      useMasteryStore().invalidate()
      return true
    } catch (error) {
      actionError.value = errorMessage(error)
      return false
    } finally {
      actionBusyId.value = null
    }
  }

  async function emptyAll(): Promise<boolean> {
    if (emptyBusy.value || actionBusyId.value) return false
    emptyBusy.value = true
    actionError.value = ''
    try {
      const result = await trashApi.emptyTrash()
      notes.value = []
      subtrees.value = []
      notice.value = `已清空回收站：彻底删除 ${result.notes_purged} 条笔记、${result.subtrees_purged} 个知识点或课程快照`
      useMasteryStore().invalidate()
      return true
    } catch (error) {
      actionError.value = errorMessage(error)
      return false
    } finally {
      emptyBusy.value = false
    }
  }

  async function loadSubtreePreview(batchId: string): Promise<TrashSubtreeRestorePreview> {
    actionError.value = ''
    try {
      return await trashApi.getSubtreeRestorePreview(batchId)
    } catch (error) {
      actionError.value = errorMessage(error)
      throw error
    }
  }

  async function restoreSubtree(
    item: TrashSubtreeItem,
    options: TrashSubtreeRestoreOptions,
  ): Promise<TrashSubtreeRestoreResult | null> {
    if (actionBusyId.value) return null
    actionBusyId.value = `subtree:${item.batch_id}`
    actionError.value = ''
    try {
      const result = await trashApi.restoreSubtree(item.batch_id, options)
      subtrees.value = subtrees.value.filter((entry) => entry.batch_id !== item.batch_id)
      useMasteryStore().invalidate()
      notice.value =
        `已恢复「${result.renamed_root ? `${item.root_title}（已恢复）` : item.root_title}」：` +
        `${result.restored_points} 个知识点、${result.restored_notes} 条笔记、` +
        `${result.restored_cards} 张卡片` +
        (result.skipped_relations > 0 ? `，跳过 ${result.skipped_relations} 条失效关联` : '')
      return result
    } catch (error) {
      actionError.value = errorMessage(error)
      return null
    } finally {
      actionBusyId.value = null
    }
  }

  async function purgeSubtree(item: TrashSubtreeItem): Promise<boolean> {
    if (actionBusyId.value) return false
    actionBusyId.value = `subtree:${item.batch_id}`
    actionError.value = ''
    try {
      await trashApi.purgeSubtree(item.batch_id)
      subtrees.value = subtrees.value.filter((entry) => entry.batch_id !== item.batch_id)
      notice.value = `已彻底删除「${item.root_title}」的回收站快照`
      useMasteryStore().invalidate()
      return true
    } catch (error) {
      actionError.value = errorMessage(error)
      return false
    } finally {
      actionBusyId.value = null
    }
  }

  return {
    activeTab,
    notes,
    subtrees,
    settings,
    notesLoaded,
    subtreesLoaded,
    isLoadingNotes,
    isLoadingSubtrees,
    isLoadingSettings,
    updatingSettings,
    emptyBusy,
    actionBusyId,
    notesError,
    subtreesError,
    settingsError,
    actionError,
    notice,
    hasAnyTrash,
    clearNotice,
    clearActionError,
    loadSettings,
    loadNotes,
    loadSubtrees,
    initialize,
    selectTab,
    updateRetentionDays,
    restoreNote,
    purgeNote,
    emptyAll,
    loadSubtreePreview,
    restoreSubtree,
    purgeSubtree,
  }
})
