import { describe, expect, it } from 'vitest'
import {
  FIXTURE_DAILY_NEW_LIMIT,
  FIXTURE_DAILY_REVIEW_LIMIT,
  FIXTURE_FAKE_API_KEY,
  FIXTURE_HISTORY_SOURCE_LABELS,
  FIXTURE_IDS,
  FIXTURE_LEGACY_CHAT,
  FIXTURE_MASTERY_RULE_TEXT,
  FIXTURE_MASTERY_STATUS_LABELS,
  FIXTURE_MASTERY_THRESHOLDS,
  FIXTURE_MENTION_ERRORS,
  FIXTURE_MENTION_MAX_COUNT,
  FIXTURE_MENTION_NOTE_TITLES,
  FIXTURE_MENTION_TITLE_MAX_CHARS,
  FIXTURE_NOW,
  FIXTURE_NOTE_CONTENTS,
  FIXTURE_TRASH_DELETED_AT,
  FIXTURE_TRASH_EXPIRE_AT,
  FIXTURE_TRASH_REMAINING_DAYS,
  FIXTURE_TRASH_RETENTION_DAYS,
  FIXTURE_WINDOW_DAYS,
  buildFixtureAiCardFinishedEvent,
  buildFixtureLegacyConversationDetail,
  buildFixtureMentionBoundaryNotes,
  buildFixtureNoteSummaries,
  buildFixtureProviders,
  buildFixtureTrashNotes,
  buildStandardFixture,
  fixtureLongMentionTitle,
} from '../fixtures'

describe('标准前端测试夹具', () => {
  it('包含两门课程、同知识点多篇笔记与历史复习卡片队列', () => {
    const fixture = buildStandardFixture()

    expect(fixture.now).toBe(FIXTURE_NOW)
    expect(fixture.window_days).toEqual([...FIXTURE_WINDOW_DAYS])
    expect(fixture.window_days).toHaveLength(7)
    expect(fixture.window_days[0]).toBe('2026-12-15')
    expect(fixture.window_days[6]).toBe('2026-12-21')

    expect(fixture.courses.map((course) => course.id)).toEqual([
      FIXTURE_IDS.courseDs,
      FIXTURE_IDS.courseOs,
    ])

    const linear = fixture.knowledge_points.find(
      (point) => point.id === FIXTURE_IDS.kpLinear,
    )
    expect(linear?.children.map((child) => child.id)).toEqual([
      FIXTURE_IDS.kpLinked,
      FIXTURE_IDS.kpArray,
    ])
    expect(fixture.graph_points).toHaveLength(4)

    const linkedNotes = fixture.notes.filter(
      (note) => note.knowledge_point_id === FIXTURE_IDS.kpLinked,
    )
    expect(linkedNotes.map((note) => note.id)).toEqual([
      FIXTURE_IDS.noteA,
      FIXTURE_IDS.noteB,
    ])
    const noteA = linkedNotes.find((note) => note.id === FIXTURE_IDS.noteA)
    const noteB = linkedNotes.find((note) => note.id === FIXTURE_IDS.noteB)
    expect(noteA).toBeDefined()
    expect(noteB).toBeDefined()
    expect(noteB!.updated_at > noteA!.updated_at).toBe(true)

    expect(fixture.notes).toHaveLength(4)
    expect(fixture.notes.map((note) => note.id)).toContain(FIXTURE_IDS.noteTrash)
    expect(fixture.note_summaries.map((note) => note.id)).not.toContain(
      FIXTURE_IDS.noteTrash,
    )
    expect(fixture.note_summaries).toHaveLength(3)
    const noteBSummary = fixture.note_summaries.find(
      (note) => note.id === FIXTURE_IDS.noteB,
    )
    expect(noteBSummary?.excerpt).toBe(
      '链表笔记（新版） 单链表 单链表插入节点前需要先找到它的前驱。 :: 修改前驱节点的 next 指针 #card',
    )
    expect(
      noteBSummary?.character_count,
    ).toBe(FIXTURE_NOTE_CONTENTS.noteB.replace(/\s+/g, '').length)

    const queue = fixture.review_queue
    expect(queue.items.map((item) => item.card_id)).toEqual([
      FIXTURE_IDS.cardADue,
      FIXTURE_IDS.cardBNew,
    ])
    expect(queue.items[0].phase).toBe('review')
    expect(queue.items[0].due_at).toBe('2026-12-20T10:00:00Z')
    expect(queue.items[1].phase).toBe('new')
    expect(queue.items[1].is_new).toBe(true)
    expect(queue.counts).toEqual({
      due_learning: 0,
      due_review: 1,
      new_available: 1,
    })
    expect(queue.next_due_at).toBe('2026-12-28T02:00:00Z')

    expect(fixture.review_settings.daily_new_limit).toBe(FIXTURE_DAILY_NEW_LIMIT)
    expect(fixture.review_settings.daily_review_limit).toBe(FIXTURE_DAILY_REVIEW_LIMIT)
    expect(fixture.tags).toEqual([{ id: FIXTURE_IDS.tagFocus, name: '重点' }])
    expect(fixture.relations).toHaveLength(1)
    expect(fixture.relations[0].relation_type).toBe('related')
  })

  it('每次构建返回互相独立的新对象', () => {
    const first = buildStandardFixture()
    const second = buildStandardFixture()

    expect(first).not.toBe(second)
    expect(first.courses).not.toBe(second.courses)
    expect(first.courses[0]).not.toBe(second.courses[0])
    expect(first.notes[0]).not.toBe(second.notes[0])

    first.courses[0].name = '已修改'
    first.notes[0].content = '已修改'
    first.note_summaries.pop()
    first.review_queue.items.pop()

    const fresh = buildStandardFixture()
    expect(fresh.courses[0].name).toBe('数据结构')
    expect(fresh.notes[0].content).toContain('链表节点包含数据域与指针域。')
    expect(fresh.note_summaries).toHaveLength(3)
    expect(fresh.review_queue.items).toHaveLength(2)

    const summaries = buildFixtureNoteSummaries()
    summaries[0].title = '已修改'
    expect(buildFixtureNoteSummaries()[0].title).toBe('链表笔记（旧版）')
  })

  it('AI 提供方 Mock 只包含离线占位信息与假密钥引用', () => {
    const providers = buildFixtureProviders()
    expect(providers.map((provider) => provider.kind)).toEqual([
      'local_onnx',
      'ollama',
      'openai_compatible',
    ])

    const ollama = providers.find((provider) => provider.id === FIXTURE_IDS.ollamaProvider)
    expect(ollama?.enabled).toBe(true)
    expect(ollama?.api_key_ref).toBeNull()
    expect(ollama?.capabilities).toMatchObject({ chat: true, streaming: true })

    const cloud = providers.find((provider) => provider.id === FIXTURE_IDS.cloudProvider)
    expect(cloud?.api_key_ref).toBe(`kgn:provider:${FIXTURE_IDS.cloudProvider}`)
    expect(cloud?.has_api_key).toBe(true)
    expect(cloud?.base_url).toBe('https://api.example.invalid/v1')

    const builtin = providers.find((provider) => provider.kind === 'local_onnx')
    expect(builtin?.is_builtin).toBe(true)

    expect(FIXTURE_FAKE_API_KEY).toBe('sk-fixture-dummy-0000000000000000')
    expect(FIXTURE_FAKE_API_KEY).toContain('dummy')
    expect(JSON.stringify(providers)).not.toContain(FIXTURE_FAKE_API_KEY)
  })

  it('回收站条目、AI 完成事件与掌握度锁定值符合约定', () => {
    const trashNotes = buildFixtureTrashNotes()
    expect(trashNotes).toHaveLength(1)
    const item = trashNotes[0]
    expect(item.note_id).toBe(FIXTURE_IDS.noteTrash)
    expect(item.deleted_at).toBe(FIXTURE_TRASH_DELETED_AT)
    expect(item.expire_at).toBe(FIXTURE_TRASH_EXPIRE_AT)
    expect(item.remaining_days).toBe(FIXTURE_TRASH_REMAINING_DAYS)
    expect(item.active_card_count).toBe(1)
    expect(item.expire_at > item.deleted_at).toBe(true)

    expect(FIXTURE_TRASH_RETENTION_DAYS).toBe(30)

    const ready = buildFixtureAiCardFinishedEvent()
    expect(ready.status).toBe('ready')
    expect(ready.proposal_id).toBe(FIXTURE_IDS.aiProposal)
    expect(ready.error_code).toBeNull()

    const failed = buildFixtureAiCardFinishedEvent({
      status: 'failed',
      error_code: 'AI_CARD_TIMEOUT',
      error_message: '生成超时',
    })
    expect(failed.proposal_id).toBeNull()
    expect(failed.error_code).toBe('AI_CARD_TIMEOUT')
    expect(failed.error_message).toBe('生成超时')

    const cancelled = buildFixtureAiCardFinishedEvent({
      status: 'cancelled',
      job_id: 'fx-ai-job-2',
    })
    expect(cancelled.proposal_id).toBeNull()
    expect(cancelled.job_id).toBe('fx-ai-job-2')
    expect(cancelled.error_code).toBe('AI_CARD_CANCELLED')

    expect(FIXTURE_MASTERY_THRESHOLDS).toEqual({
      min_reviews_for_stable: 6,
      recent_again_min: 2,
      recent_again_force: 3,
      recent_again_ratio: 0.25,
      window_days: 7,
    })
    expect(FIXTURE_MASTERY_STATUS_LABELS).toEqual({
      no_cards: '尚无卡片',
      needs_consolidation: '需要巩固',
      due: '待复习',
      insufficient: '数据不足',
      stable: '表现稳定',
    })
    expect(FIXTURE_MASTERY_RULE_TEXT).toBe('近 7 天忘记 ≥2 次且占比 ≥25%，或忘记 ≥3 次')

    expect(FIXTURE_HISTORY_SOURCE_LABELS).toEqual({
      auto: '自动保存',
      manual: '手动重要版本',
      import_overwrite: '导入覆盖前',
      ai_update: 'AI 改写前',
      ai_cards: 'AI 制卡前',
      pre_restore: '恢复前',
    })
  })

  it('提及夹具覆盖边界标题、已删除笔记与无 mentions 的历史会话', () => {
    const standard = buildStandardFixture()
    expect(standard.notes).toHaveLength(4)
    expect(standard.notes.map((note) => note.id)).not.toContain(FIXTURE_IDS.noteDeleted)

    const notes = buildFixtureMentionBoundaryNotes()
    expect(notes.map((note) => note.id)).toEqual([
      FIXTURE_IDS.mentionEmojiNote,
      FIXTURE_IDS.mentionLongNote,
    ])
    const emoji = notes[0]
    expect(emoji.knowledge_point_id).toBe(FIXTURE_IDS.kpLinked)
    expect(emoji.title).toBe(FIXTURE_MENTION_NOTE_TITLES.emoji)
    expect(Array.from(emoji.title)).toHaveLength(7)
    expect(emoji.title).toHaveLength(8)
    expect(emoji.title).toContain(' ')
    expect(emoji.title).toContain('🚀')
    expect(emoji.content).toContain('MENTION_EMOJI_UNIQUE')

    const long = notes[1]
    expect(long.title).toBe(fixtureLongMentionTitle())
    expect(long.title).toBe(fixtureLongMentionTitle(FIXTURE_MENTION_TITLE_MAX_CHARS))
    expect(long.title).toHaveLength(FIXTURE_MENTION_TITLE_MAX_CHARS)
    expect(Array.from(long.title)).toHaveLength(FIXTURE_MENTION_TITLE_MAX_CHARS)
    expect(fixtureLongMentionTitle(201)).toHaveLength(201)
    expect(long.content).toContain('MENTION_LONG_UNIQUE')
    expect(FIXTURE_MENTION_MAX_COUNT).toBe(5)

    const noteB = standard.notes.find((note) => note.id === FIXTURE_IDS.noteB)!
    expect(noteB.updated_at > emoji.updated_at).toBe(true)
    expect(noteB.updated_at > long.updated_at).toBe(true)

    const fresh = buildFixtureMentionBoundaryNotes()
    expect(fresh[0]).not.toBe(notes[0])
    notes[0].title = '已修改'
    expect(fresh[0].title).toBe(FIXTURE_MENTION_NOTE_TITLES.emoji)

    const legacy = buildFixtureLegacyConversationDetail()
    expect(legacy.conversation.id).toBe(FIXTURE_IDS.legacyConversation)
    expect(legacy.messages.map((message) => message.role)).toEqual([
      'user',
      'assistant',
    ])
    expect(legacy.messages[0].content).toBe(FIXTURE_LEGACY_CHAT.userContent)
    expect(legacy.messages[1].content).toBe(FIXTURE_LEGACY_CHAT.assistantContent)
    for (const message of legacy.messages) {
      expect('mentions' in message).toBe(true)
      expect(message.mentions).toEqual([])
    }
    expect(legacy.actions).toEqual([])

    const legacyAgain = buildFixtureLegacyConversationDetail()
    expect(legacyAgain).not.toBe(legacy)
    expect(legacyAgain.messages[0]).not.toBe(legacy.messages[0])

    expect(FIXTURE_MENTION_ERRORS).toEqual({
      invalidCode: 'CHAT_MENTION_INVALID',
      invalidMessage: '所选笔记已失效或提及格式不正确，请移除后重新选择',
      requiredCode: 'CHAT_MENTION_REQUIRED',
      requiredMessage: '请先输入 @ 选择要整理的笔记',
    })
  })
})
