import { beforeEach, describe, expect, it, vi } from 'vitest'
import { NOTE_HISTORY_SOURCE_LABELS, notesApi, parseNoteError } from '@/services/notes'
import { isValidRetentionDays, trashApi } from '@/services/trash'

it('独立创建、核对回执和受保护更新使用不同参数', async () => {
  const input = { knowledgePointId: 'P', createId: 'uuid', title: '标题', content: '正文' }
  await notesApi.createIndependentNote(input)
  expect(invokeMock).toHaveBeenLastCalledWith('create_independent_note', input)
  invokeMock.mockResolvedValueOnce({ status: 'missing' })
  expect(await notesApi.checkNoteCreation('P', 'uuid')).toEqual({ status: 'missing' })
  expect(invokeMock).toHaveBeenLastCalledWith('check_note_creation', { knowledgePointId: 'P', createId: 'uuid' })
  const expected = { updatedAt: 't', content: '原文', title: '原标题', append: false }
  await notesApi.saveNote({ noteId: 'A', knowledgePointId: 'P', title: '标题', content: '正文', expected, saveReason: 'import' })
  expect(invokeMock).toHaveBeenLastCalledWith('save_note', expect.objectContaining({ noteId: 'A', expected }))
})

const invokeMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }))

beforeEach(() => {
  invokeMock.mockReset()
  invokeMock.mockResolvedValue({ ok: true })
})

describe('parseNoteError 与历史来源文案', () => {
  it('拆分错误码并保留中文提示', () => {
    expect(parseNoteError('NOTE_TRASHED: 当前笔记已在回收站中')).toEqual({
      code: 'NOTE_TRASHED',
      message: '当前笔记已在回收站中',
    })
    expect(parseNoteError(new Error('TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点'))).toEqual({
      code: 'TRASH_RESTORE_CONFLICT',
      message: '原课程已不存在，无法恢复该知识点',
    })
    expect(parseNoteError('数据库锁定')).toEqual({ code: null, message: '数据库锁定' })
    expect(parseNoteError('')).toEqual({ code: null, message: '操作失败，请稍后重试' })
  })

  it('锁定六种历史来源标签', () => {
    expect(NOTE_HISTORY_SOURCE_LABELS).toEqual({
      auto: '自动保存',
      manual: '手动重要版本',
      import_overwrite: '导入覆盖前',
      ai_update: 'AI 改写前',
      ai_cards: 'AI 制卡前',
      pre_restore: '恢复前',
    })
  })
})

describe('notesApi 保存理由与历史版本映射', () => {
  it('普通保存显式传 saveReason null，导入覆盖传 import', async () => {
    await notesApi.saveNote({
      noteId: null,
      knowledgePointId: 'kp-1',
      title: '标题',
      content: '正文',
    })
    expect(invokeMock).toHaveBeenLastCalledWith('save_note', {
      noteId: null,
      knowledgePointId: 'kp-1',
      title: '标题',
      content: '正文',
      saveReason: null,
    })

    await notesApi.saveNote({
      noteId: 'note-1',
      knowledgePointId: 'kp-1',
      title: '导入标题',
      content: '导入正文',
      saveReason: 'import',
    })
    expect(invokeMock).toHaveBeenLastCalledWith('save_note', {
      noteId: 'note-1',
      knowledgePointId: 'kp-1',
      title: '导入标题',
      content: '导入正文',
      saveReason: 'import',
    })
  })

  it('历史版本列表 / 详情 / 手动版本 / 恢复命令参数映射', async () => {
    await notesApi.listNoteVersions('note-1')
    expect(invokeMock).toHaveBeenLastCalledWith('list_note_versions', {
      noteId: 'note-1',
      limit: null,
      offset: null,
    })

    await notesApi.listNoteVersions('note-1', 50, 10)
    expect(invokeMock).toHaveBeenLastCalledWith('list_note_versions', {
      noteId: 'note-1',
      limit: 50,
      offset: 10,
    })

    await notesApi.getNoteVersion('v-1')
    expect(invokeMock).toHaveBeenLastCalledWith('get_note_version', { versionId: 'v-1' })

    await notesApi.createNoteVersion('note-1', '考前重点')
    expect(invokeMock).toHaveBeenLastCalledWith('create_note_version', {
      noteId: 'note-1',
      label: '考前重点',
    })

    await notesApi.createNoteVersion('note-1')
    expect(invokeMock).toHaveBeenLastCalledWith('create_note_version', {
      noteId: 'note-1',
      label: null,
    })

    await notesApi.restoreNoteVersion('note-1', 'v-1')
    expect(invokeMock).toHaveBeenLastCalledWith('restore_note_version', {
      noteId: 'note-1',
      versionId: 'v-1',
    })
  })
})

describe('trashApi 回收站与子树命令映射', () => {
  it('笔记回收站命令参数', async () => {
    await trashApi.listTrashNotes()
    expect(invokeMock).toHaveBeenLastCalledWith('list_trash_notes', undefined)
    await trashApi.restoreNote('note-1')
    expect(invokeMock).toHaveBeenLastCalledWith('restore_note_from_trash', { noteId: 'note-1' })
    await trashApi.purgeNote('note-1')
    expect(invokeMock).toHaveBeenLastCalledWith('purge_note_from_trash', { noteId: 'note-1' })
    await trashApi.emptyTrash()
    expect(invokeMock).toHaveBeenLastCalledWith('empty_trash', undefined)
    await trashApi.getSettings()
    expect(invokeMock).toHaveBeenLastCalledWith('get_trash_settings', undefined)
    await trashApi.updateSettings(14)
    expect(invokeMock).toHaveBeenLastCalledWith('update_trash_settings', { retentionDays: 14 })
  })

  it('子树命令选项仅传递已设置字段，空选项传 null', async () => {
    await trashApi.listSubtrees()
    expect(invokeMock).toHaveBeenLastCalledWith('list_trash_subtrees', undefined)
    await trashApi.getSubtreeRestorePreview('batch-1')
    expect(invokeMock).toHaveBeenLastCalledWith('get_trash_subtree_restore_preview', {
      batchId: 'batch-1',
    })

    await trashApi.restoreSubtree('batch-1', {})
    expect(invokeMock).toHaveBeenLastCalledWith('restore_trash_subtree', {
      batchId: 'batch-1',
      options: null,
    })

    await trashApi.restoreSubtree('batch-1', {
      parentId: 'kp-parent',
      onDuplicateTitle: 'rename',
    })
    expect(invokeMock).toHaveBeenLastCalledWith('restore_trash_subtree', {
      batchId: 'batch-1',
      options: { parentId: 'kp-parent', onDuplicateTitle: 'rename' },
    })

    await trashApi.restoreSubtree('batch-1', { parentId: null })
    expect(invokeMock).toHaveBeenLastCalledWith('restore_trash_subtree', {
      batchId: 'batch-1',
      options: { parentId: null },
    })

    await trashApi.purgeSubtree('batch-1')
    expect(invokeMock).toHaveBeenLastCalledWith('purge_trash_subtree', { batchId: 'batch-1' })
  })

  it('保留期限只接受 1–365 整数', () => {
    expect(isValidRetentionDays(1)).toBe(true)
    expect(isValidRetentionDays(365)).toBe(true)
    expect(isValidRetentionDays(0)).toBe(false)
    expect(isValidRetentionDays(366)).toBe(false)
    expect(isValidRetentionDays(1.5)).toBe(false)
    expect(isValidRetentionDays(Number.NaN)).toBe(false)
  })
})
