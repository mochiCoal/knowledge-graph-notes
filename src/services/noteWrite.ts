import { notesApi, type CreateIndependentNoteInput } from './notes'
import type { Note } from '@/types'

type Input = Omit<CreateIndependentNoteInput, 'createId'>

/** 单次弹窗确认的创建意图。响应丢失时只重发原请求。 */
export function newWriteIntent() {
  let request: CreateIndependentNoteInput | null = null
  return async (input: Input) => {
    if (request && (request.knowledgePointId !== input.knowledgePointId ||
        request.title !== input.title || request.content !== input.content)) {
      throw new Error('上次写入结果未确认，请先核对笔记列表，再重新打开弹窗')
    }
    request ??= { ...input, createId: crypto.randomUUID() }
    try { return await notesApi.createIndependentNote(request) }
    catch (error) {
      if (String(error).includes('NOTE_CREATE_ROLLED_BACK:')) request = null
      throw error
    }
  }
}

export async function writePreview(input: Input, original: Note, append: boolean) {
  const current = await notesApi.getNote(input.knowledgePointId, original.id)
  if (!current || current.id !== original.id || current.knowledge_point_id !== input.knowledgePointId ||
      original.knowledge_point_id !== input.knowledgePointId || current.updated_at !== original.updated_at ||
      current.title !== original.title || current.content !== original.content ||
      (append && !input.content.startsWith(original.content))) {
    throw new Error('目标笔记已变化，请重新选择并预览')
  }
  return notesApi.saveNote({
    ...input, noteId: original.id, ...(append ? {} : { saveReason: 'import' as const }),
    expected: { updatedAt: original.updated_at, title: original.title, content: original.content, append },
  })
}
