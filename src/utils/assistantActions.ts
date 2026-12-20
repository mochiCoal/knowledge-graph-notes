import type { ChatAction, ChatActionStatus, ChatActionType } from '@/types/assistant'

export const CHAT_ACTION_TYPE_LABELS: Record<ChatActionType, string> = {
  create_knowledge_point: '新建知识点',
  update_note: '改写笔记',
  create_relation: '新建关联',
  attach_tag: '贴标签',
}

export const CHAT_ACTION_STATUS_LABELS: Record<ChatActionStatus, string> = {
  pending: '待确认',
  applied: '已应用',
  rejected: '已拒绝',
  failed: '失败',
  undone: '已撤销',
}

export type ChatActionButton = 'apply' | 'reject' | 'undo'

export function getActionTypeLabel(type: ChatActionType): string {
  return CHAT_ACTION_TYPE_LABELS[type] ?? type
}

export function getActionStatusLabel(status: ChatActionStatus): string {
  return CHAT_ACTION_STATUS_LABELS[status] ?? status
}

export function getActionButtons(status: ChatActionStatus): ChatActionButton[] {
  if (status === 'pending') return ['apply', 'reject']
  if (status === 'applied') return ['undo']
  return []
}

export function getActionButtonLabel(button: ChatActionButton): string {
  if (button === 'apply') return '应用'
  if (button === 'reject') return '拒绝'
  return '撤销'
}

export function getActionButtonLoadingLabel(button: ChatActionButton): string {
  if (button === 'apply') return '应用中…'
  if (button === 'reject') return '拒绝中…'
  return '撤销中…'
}

export function getActionErrorText(
  action: Pick<ChatAction, 'status' | 'error_message'>,
  inlineError?: string | null,
): string {
  const inline = inlineError?.trim()
  if (inline) return inline
  if (action.status === 'failed' || action.status === 'pending') {
    return action.error_message?.trim() ?? ''
  }
  return ''
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (value && typeof value === 'object' && !Array.isArray(value)) {
    return value as Record<string, unknown>
  }
  return null
}

function text(value: unknown): string {
  if (typeof value === 'string') return value
  if (typeof value === 'number') return String(value)
  return ''
}

function firstText(...values: unknown[]): string {
  for (const value of values) {
    const candidate = text(value).trim()
    if (candidate) return candidate
  }
  return ''
}

export interface CreateKnowledgePointPreviewView {
  courseName: string
  parentTitle: string
  title: string
  description: string
}

export function readCreateKnowledgePointPreview(preview: unknown): CreateKnowledgePointPreviewView {
  const root = asRecord(preview) ?? {}
  const course = asRecord(root.course) ?? {}
  const parent = asRecord(root.parent)
  return {
    courseName: firstText(course.name, course.id) || '未命名课程',
    parentTitle: parent ? firstText(parent.title, parent.id) || '未命名知识点' : '',
    title: firstText(root.title),
    description: text(root.description).trim(),
  }
}

export interface UpdateNotePreviewView {
  beforeTitle: string
  beforeContent: string
  afterTitle: string
  afterContent: string
  titleChanged: boolean
}

export function readUpdateNotePreview(preview: unknown): UpdateNotePreviewView {
  const root = asRecord(preview) ?? {}
  const before = asRecord(root.before) ?? {}
  const after = asRecord(root.after) ?? {}
  const beforeTitle = text(before.title)
  const afterTitle = text(after.title)
  return {
    beforeTitle,
    beforeContent: text(before.content),
    afterTitle,
    afterContent: text(after.content),
    titleChanged: beforeTitle !== afterTitle,
  }
}

export interface CreateRelationPreviewView {
  sourceTitle: string
  relationLabel: string
  targetTitle: string
  description: string
}

export function readCreateRelationPreview(preview: unknown): CreateRelationPreviewView {
  const root = asRecord(preview) ?? {}
  const source = asRecord(root.source) ?? {}
  const target = asRecord(root.target) ?? {}
  return {
    sourceTitle: firstText(source.title, source.id) || '未知知识点',
    relationLabel: firstText(root.relation_label, root.relation_type) || '关联',
    targetTitle: firstText(target.title, target.id) || '未知知识点',
    description: text(root.description).trim(),
  }
}

export interface AttachTagPreviewView {
  noteTitle: string
  tagName: string
  tagWillBeCreated: boolean
}

export function readAttachTagPreview(preview: unknown): AttachTagPreviewView {
  const root = asRecord(preview) ?? {}
  const note = asRecord(root.note) ?? {}
  const tag = asRecord(root.tag) ?? {}
  return {
    noteTitle: firstText(note.title, note.id) || '未知笔记',
    tagName: firstText(tag.name, tag.id) || '未命名标签',
    tagWillBeCreated: root.tag_will_be_created === true,
  }
}
