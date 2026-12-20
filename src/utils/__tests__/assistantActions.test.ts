import { describe, expect, it } from 'vitest'
import type { ChatAction } from '@/types/assistant'
import {
  getActionButtonLabel,
  getActionButtonLoadingLabel,
  getActionButtons,
  getActionErrorText,
  getActionStatusLabel,
  getActionTypeLabel,
  readAttachTagPreview,
  readCreateKnowledgePointPreview,
  readCreateRelationPreview,
  readUpdateNotePreview,
} from '@/utils/assistantActions'

function makeAction(overrides: Partial<ChatAction> = {}): ChatAction {
  return {
    id: 'act-1',
    conversation_id: 'c1',
    message_id: 'a1',
    action_type: 'update_note',
    title: '改写笔记：线性表',
    input: {},
    preview: {},
    status: 'pending',
    result: null,
    undo: null,
    error_message: null,
    created_at: '2026-12-20T00:00:00Z',
    updated_at: '2026-12-20T00:00:00Z',
    decided_at: null,
    ...overrides,
  }
}

describe('动作类型、状态与按钮矩阵', () => {
  it('四类动作与五种状态中文标签', () => {
    expect(getActionTypeLabel('create_knowledge_point')).toBe('新建知识点')
    expect(getActionTypeLabel('update_note')).toBe('改写笔记')
    expect(getActionTypeLabel('create_relation')).toBe('新建关联')
    expect(getActionTypeLabel('attach_tag')).toBe('贴标签')
    expect(getActionStatusLabel('pending')).toBe('待确认')
    expect(getActionStatusLabel('applied')).toBe('已应用')
    expect(getActionStatusLabel('rejected')).toBe('已拒绝')
    expect(getActionStatusLabel('failed')).toBe('失败')
    expect(getActionStatusLabel('undone')).toBe('已撤销')
  })

  it('仅待确认可应用/拒绝，已应用可撤销，其余无按钮', () => {
    expect(getActionButtons('pending')).toEqual(['apply', 'reject'])
    expect(getActionButtons('applied')).toEqual(['undo'])
    expect(getActionButtons('rejected')).toEqual([])
    expect(getActionButtons('failed')).toEqual([])
    expect(getActionButtons('undone')).toEqual([])
    expect(getActionButtonLabel('apply')).toBe('应用')
    expect(getActionButtonLabel('reject')).toBe('拒绝')
    expect(getActionButtonLabel('undo')).toBe('撤销')
    expect(getActionButtonLoadingLabel('apply')).toBe('应用中…')
    expect(getActionButtonLoadingLabel('reject')).toBe('拒绝中…')
    expect(getActionButtonLoadingLabel('undo')).toBe('撤销中…')
  })

  it('错误文案优先内联错误，其次失败/待确认动作自带错误', () => {
    expect(getActionErrorText(makeAction({ status: 'failed', error_message: '应用失败' }))).toBe(
      '应用失败',
    )
    expect(
      getActionErrorText(
        makeAction({ status: 'pending', error_message: '应用失败' }),
        '冲突：笔记已修改',
      ),
    ).toBe('冲突：笔记已修改')
    expect(getActionErrorText(makeAction({ status: 'pending', error_message: '   ' }))).toBe('')
    expect(getActionErrorText(makeAction({ status: 'applied', error_message: '历史错误' }))).toBe(
      '',
    )
    expect(getActionErrorText(makeAction({ status: 'undone', error_message: '历史错误' }))).toBe(
      '',
    )
  })
})

describe('动作预览安全解析', () => {
  it('新建知识点预览含课程、父知识点与回退文案', () => {
    expect(
      readCreateKnowledgePointPreview({
        course: { id: 'course-1', name: '数据结构' },
        parent: { id: 'kp-0', title: '线性表' },
        title: '链表',
        description: '知识点描述',
      }),
    ).toEqual({
      courseName: '数据结构',
      parentTitle: '线性表',
      title: '链表',
      description: '知识点描述',
    })
    expect(readCreateKnowledgePointPreview({ course: { id: 'course-1' } })).toEqual({
      courseName: 'course-1',
      parentTitle: '',
      title: '',
      description: '',
    })
    expect(readCreateKnowledgePointPreview(null)).toEqual({
      courseName: '未命名课程',
      parentTitle: '',
      title: '',
      description: '',
    })
    expect(
      readCreateKnowledgePointPreview({ parent: { id: 'kp-0' } }).parentTitle,
    ).toBe('kp-0')
    expect(readCreateKnowledgePointPreview({ parent: {} }).parentTitle).toBe('未命名知识点')
  })

  it('改写笔记预览识别标题变化与正文', () => {
    expect(
      readUpdateNotePreview({
        before: { title: '旧标题', content: '旧正文' },
        after: { title: '新标题', content: '新正文' },
      }),
    ).toEqual({
      beforeTitle: '旧标题',
      beforeContent: '旧正文',
      afterTitle: '新标题',
      afterContent: '新正文',
      titleChanged: true,
    })
    expect(readUpdateNotePreview({ before: { title: '同' }, after: { title: '同' } })).toEqual({
      beforeTitle: '同',
      beforeContent: '',
      afterTitle: '同',
      afterContent: '',
      titleChanged: false,
    })
    expect(readUpdateNotePreview('bad')).toMatchObject({
      beforeContent: '',
      afterContent: '',
      titleChanged: false,
    })
  })

  it('新建关联预览优先 relation_label，缺失时回退', () => {
    expect(
      readCreateRelationPreview({
        source: { id: 'kp-1', title: '线性表' },
        target: { id: 'kp-2', title: '树' },
        relation_type: 'related',
        relation_label: '相关知识',
        description: '说明',
      }),
    ).toEqual({
      sourceTitle: '线性表',
      relationLabel: '相关知识',
      targetTitle: '树',
      description: '说明',
    })
    expect(readCreateRelationPreview({ relation_type: 'prerequisite' })).toEqual({
      sourceTitle: '未知知识点',
      relationLabel: 'prerequisite',
      targetTitle: '未知知识点',
      description: '',
    })
    expect(readCreateRelationPreview({})).toEqual({
      sourceTitle: '未知知识点',
      relationLabel: '关联',
      targetTitle: '未知知识点',
      description: '',
    })
  })

  it('贴标签预览识别新建标签标记并容忍缺字段', () => {
    expect(
      readAttachTagPreview({
        note: { id: 'n1', title: '链表笔记' },
        tag: { id: null, name: '重点' },
        tag_will_be_created: true,
      }),
    ).toEqual({
      noteTitle: '链表笔记',
      tagName: '重点',
      tagWillBeCreated: true,
    })
    expect(readAttachTagPreview({ note: { id: 'n1' }, tag: { id: 't1' } })).toEqual({
      noteTitle: 'n1',
      tagName: 't1',
      tagWillBeCreated: false,
    })
    expect(readAttachTagPreview(undefined)).toEqual({
      noteTitle: '未知笔记',
      tagName: '未命名标签',
      tagWillBeCreated: false,
    })
  })
})
