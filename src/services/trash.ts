import { invokeCommand } from './tauri'
import type {
  Note,
  TrashEmptyResult,
  TrashNoteItem,
  TrashSettingsView,
  TrashSubtreeItem,
  TrashSubtreeRestoreOptions,
  TrashSubtreeRestorePreview,
  TrashSubtreeRestoreResult,
} from '@/types'

export const TRASH_RETENTION_MIN = 1
export const TRASH_RETENTION_MAX = 365
export const TRASH_RETENTION_HINT = '新期限从下次删除开始生效'

/** 校验回收站保留期限是否为 1–365 的整数 */
export function isValidRetentionDays(value: number): boolean {
  return Number.isInteger(value) && value >= TRASH_RETENTION_MIN && value <= TRASH_RETENTION_MAX
}

/** 回收站（笔记与子树）后端命令封装 */
export const trashApi = {
  listTrashNotes: () => invokeCommand<TrashNoteItem[]>('list_trash_notes'),

  restoreNote: (noteId: string) =>
    invokeCommand<Note>('restore_note_from_trash', { noteId }),

  purgeNote: (noteId: string) =>
    invokeCommand<void>('purge_note_from_trash', { noteId }),

  emptyTrash: () => invokeCommand<TrashEmptyResult>('empty_trash'),

  getSettings: () => invokeCommand<TrashSettingsView>('get_trash_settings'),

  updateSettings: (retentionDays: number) =>
    invokeCommand<TrashSettingsView>('update_trash_settings', { retentionDays }),

  listSubtrees: () => invokeCommand<TrashSubtreeItem[]>('list_trash_subtrees'),

  getSubtreeRestorePreview: (batchId: string) =>
    invokeCommand<TrashSubtreeRestorePreview>('get_trash_subtree_restore_preview', { batchId }),

  restoreSubtree: (batchId: string, options: TrashSubtreeRestoreOptions = {}) => {
    const payload: Record<string, unknown> = {}
    if ('parentId' in options && options.parentId !== undefined) {
      payload.parentId = options.parentId
    }
    if (options.onDuplicateTitle !== undefined) {
      payload.onDuplicateTitle = options.onDuplicateTitle
    }
    return invokeCommand<TrashSubtreeRestoreResult>('restore_trash_subtree', {
      batchId,
      options: Object.keys(payload).length > 0 ? payload : null,
    })
  },

  purgeSubtree: (batchId: string) =>
    invokeCommand<void>('purge_trash_subtree', { batchId }),
}
