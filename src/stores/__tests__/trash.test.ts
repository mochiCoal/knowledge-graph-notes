import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useTrashStore } from '@/stores/trash'
import { useMasteryStore } from '@/stores/mastery'
import type { TrashNoteItem, TrashSubtreeItem } from '@/types'

const trashApiMock = vi.hoisted(() => ({
  listTrashNotes: vi.fn(),
  restoreNote: vi.fn(),
  purgeNote: vi.fn(),
  emptyTrash: vi.fn(),
  getSettings: vi.fn(),
  updateSettings: vi.fn(),
  listSubtrees: vi.fn(),
  getSubtreeRestorePreview: vi.fn(),
  restoreSubtree: vi.fn(),
  purgeSubtree: vi.fn(),
}))

vi.mock('@/services/trash', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/services/trash')>()
  return { ...actual, trashApi: trashApiMock }
})

function makeNote(): TrashNoteItem {
  return {
    note_id: 'fx-note-trash',
    title: '数组笔记',
    excerpt: '数组摘要',
    course_id: 'fx-course-ds',
    course_name: '数据结构',
    knowledge_point_id: 'fx-kp-array',
    knowledge_point_title: '数组',
    deleted_at: '2026-12-20T00:00:00Z',
    expire_at: '2027-01-19T00:00:00Z',
    remaining_days: 28,
    active_card_count: 1,
    version_count: 0,
  }
}

function makeSubtree(): TrashSubtreeItem {
  return {
    batch_id: 'batch-1',
    entity_type: 'knowledge_point',
    root_id: 'kp-deleted',
    root_title: '已删除知识点',
    course_id: 'fx-course-ds',
    course_name: '数据结构',
    parent_id: null,
    deleted_at: '2026-12-20T00:00:00Z',
    expire_at: '2027-01-19T00:00:00Z',
    remaining_days: 28,
    note_count: 2,
    card_count: 3,
    relation_count: 1,
  }
}

beforeEach(() => {
  setActivePinia(createPinia())
  Object.values(trashApiMock).forEach((mock) => mock.mockReset())
  trashApiMock.getSettings.mockResolvedValue({ retention_days: 30 })
  trashApiMock.listTrashNotes.mockResolvedValue([makeNote()])
  trashApiMock.listSubtrees.mockResolvedValue([makeSubtree()])
})

describe('trash store 列表与设置', () => {
  it('打开回收站只读取列表，保留期限在设置页单独读取', async () => {
    const store = useTrashStore()
    await store.initialize()
    expect(trashApiMock.getSettings).not.toHaveBeenCalled()
    expect(store.notes).toHaveLength(1)
    expect(store.notesLoaded).toBe(true)
    expect(store.notesError).toBe('')
    expect(trashApiMock.listSubtrees).not.toHaveBeenCalled()
  })

  it('切换页签首次加载子树，加载失败保留可读中文错误', async () => {
    const store = useTrashStore()
    trashApiMock.listSubtrees.mockRejectedValueOnce(new Error('TRASH_SETTING_INVALID: 回收站保留期限必须是 1–365 的整数'))
    await store.initialize()
    await store.selectTab('subtrees')
    expect(store.activeTab).toBe('subtrees')
    expect(store.subtreesError).toBe('回收站保留期限必须是 1–365 的整数')
    expect(store.subtrees).toEqual([])

    trashApiMock.listSubtrees.mockResolvedValueOnce([makeSubtree()])
    await store.selectTab('notes')
    await store.selectTab('subtrees')
    expect(store.subtrees).toHaveLength(1)
    expect(store.subtreesError).toBe('')
  })

  it('更新保留期限校验范围并保留新期限提示', async () => {
    const store = useTrashStore()
    await store.loadSettings()
    expect(store.settings.retention_days).toBe(30)

    expect(await store.updateRetentionDays(0)).toBe(false)
    expect(store.actionError).toContain('1–365')
    expect(trashApiMock.updateSettings).not.toHaveBeenCalled()

    trashApiMock.updateSettings.mockResolvedValueOnce({ retention_days: 14 })
    expect(await store.updateRetentionDays(14)).toBe(true)
    expect(store.settings.retention_days).toBe(14)
    expect(store.notice).toContain('新期限从下次删除开始生效')

    trashApiMock.updateSettings.mockRejectedValueOnce(
      new Error('TRASH_SETTING_INVALID: 回收站保留期限必须是 1–365 的整数'),
    )
    expect(await store.updateRetentionDays(200)).toBe(false)
    expect(store.settings.retention_days).toBe(14)
    expect(store.actionError).toBe('回收站保留期限必须是 1–365 的整数')
  })
})

describe('trash store 恢复与彻底删除', () => {
  it('恢复笔记移出列表并设置成功提示', async () => {
    const store = useTrashStore()
    await store.initialize()
    const item = store.notes[0]!
    const restored = {
      id: item.note_id,
      knowledge_point_id: item.knowledge_point_id,
      title: item.title,
      content: '# 数组笔记',
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-21T00:00:00Z',
    }
    trashApiMock.restoreNote.mockResolvedValueOnce(restored)
    const result = await store.restoreNote(item)
    expect(result).toEqual(restored)
    expect(store.notes).toEqual([])
    expect(store.notice).toBe('已恢复笔记「数组笔记」')
    expect(store.actionBusyId).toBeNull()
  })

  it('彻底删除失败保留条目并展示解析后的错误', async () => {
    const store = useTrashStore()
    await store.initialize()
    const item = store.notes[0]!
    trashApiMock.purgeNote.mockRejectedValueOnce(new Error('TRASH_ITEM_NOT_FOUND: 回收站中不存在该笔记'))
    expect(await store.purgeNote(item)).toBe(false)
    expect(store.notes).toHaveLength(1)
    expect(store.actionError).toBe('回收站中不存在该笔记')
  })

  it('清空回收站同时清空笔记与子树并提示数量', async () => {
    const store = useTrashStore()
    await store.initialize()
    store.subtrees = [makeSubtree()]
    trashApiMock.emptyTrash.mockResolvedValueOnce({ notes_purged: 1, subtrees_purged: 1 })
    expect(await store.emptyAll()).toBe(true)
    expect(store.notes).toEqual([])
    expect(store.subtrees).toEqual([])
    expect(store.notice).toContain('1 条笔记')
    expect(store.notice).toContain('1 个知识点或课程快照')
  })
})

describe('trash store 子树预览与带选项恢复', () => {
  it('恢复成功后移除子树并汇总跳过关联', async () => {
    const store = useTrashStore()
    await store.initialize()
    await store.selectTab('subtrees')
    const item = store.subtrees[0]!
    trashApiMock.restoreSubtree.mockResolvedValueOnce({
      restored_points: 2,
      restored_notes: 2,
      restored_cards: 3,
      restored_relations: 1,
      skipped_relations: 2,
      renamed_root: false,
      root_id: item.root_id,
    })
    const result = await store.restoreSubtree(item, { parentId: null, onDuplicateTitle: 'keep' })
    expect(result?.restored_points).toBe(2)
    expect(trashApiMock.restoreSubtree).toHaveBeenCalledWith('batch-1', {
      parentId: null,
      onDuplicateTitle: 'keep',
    })
    expect(store.subtrees).toEqual([])
    expect(store.notice).toContain('跳过 2 条失效关联')
  })

  it('预览失败抛出原错误并写入 actionError', async () => {
    const store = useTrashStore()
    trashApiMock.getSubtreeRestorePreview.mockRejectedValueOnce(
      new Error('TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点'),
    )
    await expect(store.loadSubtreePreview('batch-1')).rejects.toThrow('原课程已不存在')
    expect(store.actionError).toBe('原课程已不存在，无法恢复该知识点')
  })
})

describe('trash store 恢复 / 彻底删除后通知掌握度刷新', () => {
  it('笔记恢复与清理、子树恢复与清理、清空回收站均递增修订号', async () => {
    const store = useTrashStore()
    const mastery = useMasteryStore()
    await store.initialize()
    await store.selectTab('subtrees')
    const note = store.notes[0]!
    const subtree = store.subtrees[0]!

    trashApiMock.restoreNote.mockResolvedValueOnce({
      id: note.note_id,
      knowledge_point_id: note.knowledge_point_id,
      title: note.title,
      content: '# 数组笔记',
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-21T00:00:00Z',
    })
    await store.restoreNote(note)
    expect(mastery.revision).toBe(1)

    trashApiMock.purgeNote.mockResolvedValueOnce(undefined)
    await store.purgeNote(note)
    expect(mastery.revision).toBe(2)

    trashApiMock.restoreSubtree.mockResolvedValueOnce({
      restored_points: 1,
      restored_notes: 1,
      restored_cards: 1,
      restored_relations: 0,
      skipped_relations: 0,
      renamed_root: false,
      root_id: subtree.root_id,
    })
    await store.restoreSubtree(subtree, { parentId: null, onDuplicateTitle: 'keep' })
    expect(mastery.revision).toBe(3)

    trashApiMock.purgeSubtree.mockResolvedValueOnce(undefined)
    await store.purgeSubtree(subtree)
    expect(mastery.revision).toBe(4)

    trashApiMock.emptyTrash.mockResolvedValueOnce({ notes_purged: 0, subtrees_purged: 0 })
    await store.emptyAll()
    expect(mastery.revision).toBe(5)
  })
})
