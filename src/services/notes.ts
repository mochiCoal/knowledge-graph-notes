import { invokeCommand } from './tauri'
import type {
  KnowledgePoint,
  KnowledgeRelation,
  MarkdownFile,
  Note,
  NoteSummary,
  NoteVersionDetail,
  NoteVersionSummary,
  RestoreNoteVersionResult,
} from '@/types'

export type SaveReason = 'import'

/** 新建知识点入参 */
export interface CreateKnowledgePointInput {
  courseId: string
  parentId: string | null
  title: string
  description: string
}

export interface CreateIndependentNoteInput {
  knowledgePointId: string
  createId: string
  title: string
  content: string
}

export type CreationState = { status: 'missing' | 'invalid' } | { status: 'saved', note: Note }

/** 空 ID 仅供旧调用方复用最近文章。 */
export interface SaveNoteInput {
  noteId: string | null
  knowledgePointId: string
  title: string
  content: string
  /** 非普通保存时携带，例如 Markdown 导入覆盖传 'import' */
  saveReason?: SaveReason
  expected?: { updatedAt: string, title: string, content: string, append: boolean }
}

export const NOTE_HISTORY_SOURCE_LABELS: Record<string, string> = {
  auto: '自动保存',
  manual: '手动重要版本',
  import_overwrite: '导入覆盖前',
  ai_update: 'AI 改写前',
  ai_cards: 'AI 制卡前',
  pre_restore: '恢复前',
}

export const NOTE_HISTORY_MAX_VERSIONS = 50

/** 拆分后端统一错误格式 `"CODE: 中文提示"`，保留可读中文 */
export function parseNoteError(error: unknown): { code: string | null; message: string } {
  const raw =
    typeof error === 'string'
      ? error
      : error instanceof Error
        ? error.message
        : (() => {
            try {
              return JSON.stringify(error)
            } catch {
              return String(error)
            }
          })()
  const normalized = raw.trim()
  const match = normalized.match(/^([A-Z][A-Z0-9_]+):\s*([\s\S]*)$/)
  if (!match) return { code: null, message: normalized || '操作失败，请稍后重试' }
  return { code: match[1] ?? null, message: match[2]?.trim() || '操作失败，请稍后重试' }
}

/**
 * 笔记工作区使用的后端命令封装。
 *
 * 注意：Tauri 会把 Rust 的 snake_case 参数名映射为 camelCase，
 * 因此这里调用时统一使用 camelCase 参数。
 */
export const notesApi = {
  listKnowledgePoints: () => invokeCommand<KnowledgePoint[]>('list_knowledge_points'),

  createKnowledgePoint: (input: CreateKnowledgePointInput) =>
    invokeCommand<KnowledgePoint>('create_knowledge_point', {
      courseId: input.courseId,
      parentId: input.parentId,
      title: input.title,
      description: input.description,
    }),

  getNote: (knowledgePointId: string, noteId?: string) =>
    invokeCommand<Note | null>('get_note', { knowledgePointId, noteId }),

  listPointNotes: (knowledgePointId: string) =>
    invokeCommand<[string, string][]>('list_point_notes', { knowledgePointId }),

  createIndependentNote: (input: CreateIndependentNoteInput) =>
    invokeCommand<Note>('create_independent_note', { ...input }),

  checkNoteCreation: (knowledgePointId: string, createId: string) =>
    invokeCommand<CreationState>('check_note_creation', { knowledgePointId, createId }),

  saveNote: (input: SaveNoteInput) =>
    invokeCommand<Note>('save_note', {
      noteId: input.noteId,
      knowledgePointId: input.knowledgePointId,
      title: input.title,
      content: input.content,
      saveReason: input.saveReason ?? null,
      ...(input.expected ? { expected: input.expected } : {}),
    }),

  /** 移入回收站（软删除），重复删除幂等成功 */
  deleteNote: (noteId: string) => invokeCommand<void>('delete_note', { noteId }),

  listNoteVersions: (noteId: string, limit: number | null = null, offset: number | null = null) =>
    invokeCommand<NoteVersionSummary[]>('list_note_versions', { noteId, limit, offset }),

  getNoteVersion: (versionId: string) =>
    invokeCommand<NoteVersionDetail>('get_note_version', { versionId }),

  createNoteVersion: (noteId: string, label: string | null = null) =>
    invokeCommand<NoteVersionSummary>('create_note_version', { noteId, label }),

  restoreNoteVersion: (noteId: string, versionId: string) =>
    invokeCommand<RestoreNoteVersionResult>('restore_note_version', { noteId, versionId }),

  /** 全部笔记摘要（笔记库列表），可按标签筛选 */
  listNotes: (tagId: string | null = null) =>
    invokeCommand<NoteSummary[]>('list_notes', { tagId }),

  /** 按关键字搜索笔记标题与正文，可按标签筛选 */
  searchNotes: (keyword: string, tagId: string | null = null) =>
    invokeCommand<NoteSummary[]>('search_notes', { keyword, tagId }),

  /** 把笔记导出为 Markdown 文件，返回实际写入路径 */
  exportNote: (noteId: string, filePath: string) =>
    invokeCommand<string>('export_note_markdown', { noteId, filePath }),

  /** 读取本地 Markdown 文件（导入前预览标题与正文） */
  readMarkdownFile: (filePath: string) =>
    invokeCommand<MarkdownFile>('read_markdown_file', { filePath }),

  listRelations: () => invokeCommand<KnowledgeRelation[]>('list_relations'),
}
