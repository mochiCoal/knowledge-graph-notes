/**
 * 三项重点建设（task_3）共享前端测试夹具。
 *
 * 与后端 `src-tauri/src/test_support/mod.rs` 的 ID、时间、阈值与文案保持一致，
 * 全部为离线确定性数据，不依赖个人数据库或真实凭据。
 */

import type {
  Course,
  GraphPoint,
  KnowledgePointNode,
  KnowledgeRelation,
  Note,
  NoteSummary,
  Tag,
} from '@/types'
import type { ChatConversationDetail } from '@/types/assistant'
import type { ReviewQueueResult, ReviewSettingsView } from '@/types/review'
import type { InferenceProvider } from '@/types/rag'

export const FIXTURE_NOW = '2026-12-21T02:00:00Z'
export const FIXTURE_NOW_LOCAL = '2026-12-21T10:00:00+08:00'
export const FIXTURE_TZ_OFFSET_HOURS = 8
export const FIXTURE_DAY_CUTOFF_HOUR = 4
export const FIXTURE_WINDOW_DAYS = [
  '2026-12-15',
  '2026-12-16',
  '2026-12-17',
  '2026-12-18',
  '2026-12-19',
  '2026-12-20',
  '2026-12-21',
] as const

export const FIXTURE_DAILY_NEW_LIMIT = 10
export const FIXTURE_DAILY_REVIEW_LIMIT = 50

/** 仅用于离线测试的占位假密钥；不是任何真实服务凭据。 */
export const FIXTURE_FAKE_API_KEY = 'sk-fixture-dummy-0000000000000000'

export const FIXTURE_IDS = {
  courseDs: 'fx-course-ds',
  courseOs: 'fx-course-os',
  kpLinear: 'fx-kp-linear',
  kpLinked: 'fx-kp-linked',
  kpArray: 'fx-kp-array',
  kpProcess: 'fx-kp-process',
  noteA: 'fx-note-a',
  noteB: 'fx-note-b',
  noteDeleted: 'fx-note-deleted',
  noteTrash: 'fx-note-trash',
  noteOs: 'fx-note-os',
  mentionEmojiNote: 'fx-note-mention-emoji',
  mentionLongNote: 'fx-note-mention-long',
  legacyConversation: 'fx-conv-legacy',
  legacyUserMessage: 'fx-msg-legacy-user',
  legacyAssistantMessage: 'fx-msg-legacy-assistant',
  cardADue: 'fx-card-a-due',
  cardAFuture: 'fx-card-a-future',
  cardAOrphan: 'fx-card-a-orphan',
  cardBNew: 'fx-card-b-new',
  cardTrash: 'fx-card-trash',
  cardOsNew: 'fx-card-os-new',
  tagFocus: 'fx-tag-focus',
  relationLinkedArray: 'fx-rel-linked-array',
  ollamaProvider: 'fx-provider-ollama',
  cloudProvider: 'fx-provider-openai',
  aiJob: 'fx-ai-job-1',
  aiProposal: 'fx-ai-proposal-1',
} as const

export const FIXTURE_TRASH_DELETED_AT = '2026-12-19T02:00:00Z'
export const FIXTURE_TRASH_EXPIRE_AT = '2027-01-18T02:00:00Z'
export const FIXTURE_TRASH_REMAINING_DAYS = 28
export const FIXTURE_TRASH_RETENTION_DAYS = 30

export const FIXTURE_NOTE_CONTENTS = {
  noteA: `# 链表笔记（旧版）

## 单链表

链表节点包含数据域与指针域。 :: 每个节点保存数据与指向后继的地址 #card

## 双向链表

双向链表节点同时保存前驱与后继指针。 :: 便于双向遍历 #card

## 循环链表

循环链表的尾节点会 {{c1::指向头节点}}。 #card/cloze
`,
  noteB: `# 链表笔记（新版）

## 单链表

单链表插入节点前需要先找到它的前驱。 :: 修改前驱节点的 next 指针 #card
`,
  noteTrash: `# 数组笔记

## 动态数组

动态数组扩容时通常按两倍容量重新分配。 :: 均摊插入复杂度为 O(1) #card
`,
  noteOs: `# 进程管理笔记

## 进程调度

进程调度的主要目标是提高系统吞吐量。 :: 同时保证响应时间与公平性 #card
`,
  mentionEmoji: `# 提及边界笔记

MENTION_EMOJI_UNIQUE 用于验证 emoji 与空格标题的提及偏移。
`,
  mentionLong: `# 长标题笔记

MENTION_LONG_UNIQUE 用于验证 200 字边界标题。
`,
} as const

export const FIXTURE_MENTION_NOTE_TITLES = {
  emoji: '🚀 链表 笔记',
  longUnit: '超长标题',
} as const
export const FIXTURE_MENTION_TITLE_MAX_CHARS = 200
export const FIXTURE_MENTION_MAX_COUNT = 5
export const FIXTURE_MENTION_ERRORS = {
  invalidCode: 'CHAT_MENTION_INVALID',
  invalidMessage: '所选笔记已失效或提及格式不正确，请移除后重新选择',
  requiredCode: 'CHAT_MENTION_REQUIRED',
  requiredMessage: '请先输入 @ 选择要整理的笔记',
} as const
export const FIXTURE_LEGACY_CHAT = {
  title: '什么是链表',
  userContent: '什么是链表？',
  assistantContent: '链表是一种线性数据结构。',
  timestamp: '2026-12-17T00:00:00Z',
} as const

export const FIXTURE_HISTORY_SOURCE_LABELS = {
  auto: '自动保存',
  manual: '手动重要版本',
  import_overwrite: '导入覆盖前',
  ai_update: 'AI 改写前',
  ai_cards: 'AI 制卡前',
  pre_restore: '恢复前',
} as const

export const FIXTURE_MASTERY_THRESHOLDS = {
  min_reviews_for_stable: 6,
  recent_again_min: 2,
  recent_again_force: 3,
  recent_again_ratio: 0.25,
  window_days: 7,
} as const

export const FIXTURE_MASTERY_STATUS_LABELS = {
  no_cards: '尚无卡片',
  needs_consolidation: '需要巩固',
  due: '待复习',
  insufficient: '数据不足',
  stable: '表现稳定',
} as const

export const FIXTURE_MASTERY_RULE_TEXT =
  '近 7 天忘记 ≥2 次且占比 ≥25%，或忘记 ≥3 次'

export interface FixtureTrashNoteItem {
  note_id: string
  title: string
  excerpt: string
  course_id: string
  course_name: string
  knowledge_point_id: string
  knowledge_point_title: string
  deleted_at: string
  expire_at: string
  remaining_days: number
  active_card_count: number
  version_count: number
}

export interface FixtureTrashSettingsView {
  retention_days: number
}

export interface FixtureAiCardFinishedEvent {
  job_id: string
  note_id: string
  status: 'ready' | 'cancelled' | 'failed'
  proposal_id: string | null
  error_code: string | null
  error_message: string | null
  created_at: string
}

export interface StandardFixture {
  now: string
  now_local: string
  window_days: string[]
  courses: Course[]
  knowledge_points: KnowledgePointNode[]
  graph_points: GraphPoint[]
  notes: Note[]
  note_summaries: NoteSummary[]
  tags: Tag[]
  relations: KnowledgeRelation[]
  review_queue: ReviewQueueResult
  review_settings: ReviewSettingsView
  providers: InferenceProvider[]
  trash_notes: FixtureTrashNoteItem[]
  trash_settings: FixtureTrashSettingsView
}

function countCharsIgnoringWhitespace(text: string): number {
  return text.replace(/\s+/g, '').length
}

function chars(text: string): string[] {
  return Array.from(text)
}

function truncateChars(text: string, limit: number): string {
  const list = chars(text)
  if (list.length <= limit) {
    return text
  }
  return `${list.slice(0, limit).join('')}…`
}

/** 与后端 `src-tauri/src/text.rs::excerpt` 保持一致（上限 120 字符）。 */
function excerptOf(content: string): string {
  const limit = 120
  let buffer = ''
  for (const line of content.split(/\r?\n/)) {
    const trimmed = line.trim()
    if (trimmed.length === 0) {
      continue
    }
    const trimmedChars = chars(trimmed)
    if (
      trimmedChars.length >= 3 &&
      trimmedChars.every((ch) => '-*_='.includes(ch))
    ) {
      continue
    }
    const stripped = trimmed.replace(/^[#>|\-*+` ]+/, '')
    const cleaned = chars(stripped)
      .filter((ch) => ch !== '`' && ch !== '*')
      .join('')
      .trim()
    if (cleaned.length === 0) {
      continue
    }
    if (buffer.length > 0) {
      buffer += ' '
    }
    buffer += cleaned
    if (chars(buffer).length >= limit * 2) {
      break
    }
  }
  return truncateChars(buffer, limit)
}

export function buildFixtureCourses(): Course[] {
  return [
    {
      id: FIXTURE_IDS.courseDs,
      name: '数据结构',
      description: '夹具课程一',
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
      knowledge_point_count: 3,
      note_count: 3,
    },
    {
      id: FIXTURE_IDS.courseOs,
      name: '操作系统',
      description: '夹具课程二',
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
      knowledge_point_count: 1,
      note_count: 1,
    },
  ]
}

export function buildFixtureKnowledgePoints(): KnowledgePointNode[] {
  return [
    {
      id: FIXTURE_IDS.kpLinear,
      course_id: FIXTURE_IDS.courseDs,
      parent_id: null,
      title: '线性表',
      description: '线性结构',
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
      depth: 0,
      child_count: 2,
      note_count: 0,
      children: [
        {
          id: FIXTURE_IDS.kpLinked,
          course_id: FIXTURE_IDS.courseDs,
          parent_id: FIXTURE_IDS.kpLinear,
          title: '链表',
          description: '链式存储',
          created_at: '2026-12-01T00:00:00Z',
          updated_at: '2026-12-01T00:00:00Z',
          depth: 1,
          child_count: 0,
          note_count: 2,
          children: [],
        },
        {
          id: FIXTURE_IDS.kpArray,
          course_id: FIXTURE_IDS.courseDs,
          parent_id: FIXTURE_IDS.kpLinear,
          title: '数组',
          description: '顺序存储',
          created_at: '2026-12-01T00:00:00Z',
          updated_at: '2026-12-01T00:00:00Z',
          depth: 1,
          child_count: 0,
          note_count: 0,
          children: [],
        },
      ],
    },
    {
      id: FIXTURE_IDS.kpProcess,
      course_id: FIXTURE_IDS.courseOs,
      parent_id: null,
      title: '进程管理',
      description: '进程与线程',
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-01T00:00:00Z',
      depth: 0,
      child_count: 0,
      note_count: 1,
      children: [],
    },
  ]
}

function flattenGraphPoints(
  nodes: KnowledgePointNode[],
  target: GraphPoint[],
): GraphPoint[] {
  for (const node of nodes) {
    target.push({
      id: node.id,
      course_id: node.course_id,
      parent_id: node.parent_id,
      title: node.title,
      description: node.description,
      created_at: node.created_at,
      updated_at: node.updated_at,
      depth: node.depth,
      child_count: node.child_count,
      note_count: node.note_count,
    })
    flattenGraphPoints(node.children, target)
  }
  return target
}

export function buildFixtureGraphPoints(): GraphPoint[] {
  return flattenGraphPoints(buildFixtureKnowledgePoints(), [])
}

export function buildFixtureNotes(): Note[] {
  return [
    {
      id: FIXTURE_IDS.noteA,
      knowledge_point_id: FIXTURE_IDS.kpLinked,
      title: '链表笔记（旧版）',
      content: FIXTURE_NOTE_CONTENTS.noteA,
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-10T00:00:00Z',
    },
    {
      id: FIXTURE_IDS.noteB,
      knowledge_point_id: FIXTURE_IDS.kpLinked,
      title: '链表笔记（新版）',
      content: FIXTURE_NOTE_CONTENTS.noteB,
      created_at: '2026-12-05T00:00:00Z',
      updated_at: '2026-12-18T08:00:00Z',
    },
    {
      id: FIXTURE_IDS.noteTrash,
      knowledge_point_id: FIXTURE_IDS.kpArray,
      title: '数组笔记',
      content: FIXTURE_NOTE_CONTENTS.noteTrash,
      created_at: '2026-12-02T00:00:00Z',
      updated_at: '2026-12-08T00:00:00Z',
    },
    {
      id: FIXTURE_IDS.noteOs,
      knowledge_point_id: FIXTURE_IDS.kpProcess,
      title: '进程管理笔记',
      content: FIXTURE_NOTE_CONTENTS.noteOs,
      created_at: '2026-12-03T00:00:00Z',
      updated_at: '2026-12-15T00:00:00Z',
    },
  ]
}

export function buildFixtureNoteSummaries(): NoteSummary[] {
  return [
    {
      id: FIXTURE_IDS.noteA,
      knowledge_point_id: FIXTURE_IDS.kpLinked,
      title: '链表笔记（旧版）',
      excerpt: excerptOf(FIXTURE_NOTE_CONTENTS.noteA),
      created_at: '2026-12-01T00:00:00Z',
      updated_at: '2026-12-10T00:00:00Z',
      knowledge_point_title: '链表',
      course_id: FIXTURE_IDS.courseDs,
      course_name: '数据结构',
      character_count: countCharsIgnoringWhitespace(FIXTURE_NOTE_CONTENTS.noteA),
      tag_names: ['重点'],
    },
    {
      id: FIXTURE_IDS.noteB,
      knowledge_point_id: FIXTURE_IDS.kpLinked,
      title: '链表笔记（新版）',
      excerpt: excerptOf(FIXTURE_NOTE_CONTENTS.noteB),
      created_at: '2026-12-05T00:00:00Z',
      updated_at: '2026-12-18T08:00:00Z',
      knowledge_point_title: '链表',
      course_id: FIXTURE_IDS.courseDs,
      course_name: '数据结构',
      character_count: countCharsIgnoringWhitespace(FIXTURE_NOTE_CONTENTS.noteB),
      tag_names: [],
    },
    {
      id: FIXTURE_IDS.noteOs,
      knowledge_point_id: FIXTURE_IDS.kpProcess,
      title: '进程管理笔记',
      excerpt: excerptOf(FIXTURE_NOTE_CONTENTS.noteOs),
      created_at: '2026-12-03T00:00:00Z',
      updated_at: '2026-12-15T00:00:00Z',
      knowledge_point_title: '进程管理',
      course_id: FIXTURE_IDS.courseOs,
      course_name: '操作系统',
      character_count: countCharsIgnoringWhitespace(FIXTURE_NOTE_CONTENTS.noteOs),
      tag_names: [],
    },
  ]
}

export function buildFixtureTags(): Tag[] {
  return [{ id: FIXTURE_IDS.tagFocus, name: '重点' }]
}

export function buildFixtureRelations(): KnowledgeRelation[] {
  return [
    {
      id: FIXTURE_IDS.relationLinkedArray,
      source_id: FIXTURE_IDS.kpLinked,
      target_id: FIXTURE_IDS.kpArray,
      relation_type: 'related',
      description: '链表与数组对比',
      created_at: '2026-12-05T00:00:00Z',
    },
  ]
}

export function buildFixtureReviewQueue(): ReviewQueueResult {
  return {
    items: [
      {
        card_id: FIXTURE_IDS.cardADue,
        note_id: FIXTURE_IDS.noteA,
        knowledge_point_id: FIXTURE_IDS.kpLinked,
        course_id: FIXTURE_IDS.courseDs,
        note_title: '链表笔记（旧版）',
        knowledge_point_title: '链表',
        course_name: '数据结构',
        kind: 'basic',
        cloze_index: 0,
        front_md: '链表节点包含数据域与指针域。',
        heading_path: '链表笔记（旧版） / 单链表',
        phase: 'review',
        due_at: '2026-12-20T10:00:00Z',
        is_new: false,
      },
      {
        card_id: FIXTURE_IDS.cardBNew,
        note_id: FIXTURE_IDS.noteB,
        knowledge_point_id: FIXTURE_IDS.kpLinked,
        course_id: FIXTURE_IDS.courseDs,
        note_title: '链表笔记（新版）',
        knowledge_point_title: '链表',
        course_name: '数据结构',
        kind: 'basic',
        cloze_index: 0,
        front_md: '单链表插入节点前需要先找到它的前驱。',
        heading_path: '链表笔记（新版） / 单链表',
        phase: 'new',
        due_at: null,
        is_new: true,
      },
    ],
    counts: {
      due_learning: 0,
      due_review: 1,
      new_available: 1,
    },
    next_due_at: '2026-12-28T02:00:00Z',
  }
}

export function buildFixtureReviewSettings(): ReviewSettingsView {
  return {
    desired_retention: 0.9,
    daily_new_limit: FIXTURE_DAILY_NEW_LIMIT,
    daily_review_limit: FIXTURE_DAILY_REVIEW_LIMIT,
    day_cutoff_hour: FIXTURE_DAY_CUTOFF_HOUR,
    again_delay_minutes: 10,
    max_interval_days: 36500,
    model_version: 'fsrs-7',
    uses_default_parameters: true,
    parameters_hash: 'fx-params-hash',
    updated_at: '2026-01-01T00:00:00Z',
  }
}

export function buildFixtureProviders(): InferenceProvider[] {
  return [
    {
      id: 'builtin-local-onnx',
      kind: 'local_onnx',
      label: '本地 ONNX 嵌入',
      base_url: '',
      model: 'bge-small-zh-v1.5',
      api_key_ref: null,
      has_api_key: false,
      capabilities: { embedding_dim: 512 },
      timeout_ms: 60000,
      enabled: true,
      is_builtin: true,
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    },
    {
      id: FIXTURE_IDS.ollamaProvider,
      kind: 'ollama',
      label: '夹具本地 Ollama',
      base_url: 'http://127.0.0.1:11434',
      model: 'fixture-qwen',
      api_key_ref: null,
      has_api_key: false,
      capabilities: { chat: true, streaming: true, context_window: 4096 },
      timeout_ms: 60000,
      enabled: true,
      is_builtin: false,
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    },
    {
      id: FIXTURE_IDS.cloudProvider,
      kind: 'openai_compatible',
      label: '夹具云端对话',
      base_url: 'https://api.example.invalid/v1',
      model: 'fixture-chat',
      api_key_ref: `kgn:provider:${FIXTURE_IDS.cloudProvider}`,
      has_api_key: true,
      capabilities: {
        chat: true,
        streaming: true,
        tool_calling: 'native',
        context_window: 8192,
      },
      timeout_ms: 60000,
      enabled: true,
      is_builtin: false,
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    },
  ]
}

export function buildFixtureTrashNotes(): FixtureTrashNoteItem[] {
  return [
    {
      note_id: FIXTURE_IDS.noteTrash,
      title: '数组笔记',
      excerpt: excerptOf(FIXTURE_NOTE_CONTENTS.noteTrash),
      course_id: FIXTURE_IDS.courseDs,
      course_name: '数据结构',
      knowledge_point_id: FIXTURE_IDS.kpArray,
      knowledge_point_title: '数组',
      deleted_at: FIXTURE_TRASH_DELETED_AT,
      expire_at: FIXTURE_TRASH_EXPIRE_AT,
      remaining_days: FIXTURE_TRASH_REMAINING_DAYS,
      active_card_count: 1,
      version_count: 0,
    },
  ]
}

export function buildFixtureTrashSettings(): FixtureTrashSettingsView {
  return { retention_days: FIXTURE_TRASH_RETENTION_DAYS }
}

/** 按 Unicode 标量循环拼接「超长标题」单位生成指定长度标题（200 合法 / 201 越界）。 */
export function fixtureLongMentionTitle(
  length: number = FIXTURE_MENTION_TITLE_MAX_CHARS,
): string {
  const unit = Array.from(FIXTURE_MENTION_NOTE_TITLES.longUnit)
  return Array.from({ length }, (_, index) => unit[index % unit.length]).join('')
}

/** 提及边界笔记：默认不混入 `buildStandardFixture`，避免改变既有笔记计数与摘要。 */
export function buildFixtureMentionBoundaryNotes(): Note[] {
  return [
    {
      id: FIXTURE_IDS.mentionEmojiNote,
      knowledge_point_id: FIXTURE_IDS.kpLinked,
      title: FIXTURE_MENTION_NOTE_TITLES.emoji,
      content: FIXTURE_NOTE_CONTENTS.mentionEmoji,
      created_at: '2026-12-11T00:00:00Z',
      updated_at: '2026-12-16T00:00:00Z',
    },
    {
      id: FIXTURE_IDS.mentionLongNote,
      knowledge_point_id: FIXTURE_IDS.kpLinked,
      title: fixtureLongMentionTitle(),
      content: FIXTURE_NOTE_CONTENTS.mentionLong,
      created_at: '2026-12-11T00:00:00Z',
      updated_at: '2026-12-14T00:00:00Z',
    },
  ]
}

/** 历史会话夹具：两条消息、显式空提及数组（旧库读回无记录时的前端兜底形态）。 */
export function buildFixtureLegacyConversationDetail(): ChatConversationDetail {
  const timestamp = FIXTURE_LEGACY_CHAT.timestamp
  const conversationId = FIXTURE_IDS.legacyConversation
  return {
    conversation: {
      id: conversationId,
      title: FIXTURE_LEGACY_CHAT.title,
      provider_id: null,
      created_at: timestamp,
      updated_at: timestamp,
    },
    messages: [
      {
        id: FIXTURE_IDS.legacyUserMessage,
        conversation_id: conversationId,
        role: 'user',
        mode: 'qa',
        content: FIXTURE_LEGACY_CHAT.userContent,
        status: 'complete',
        provider_id: null,
        model: null,
        retrieval_status: null,
        sources: null,
        error_code: null,
        error_message: null,
        created_at: timestamp,
        updated_at: timestamp,
        actions: [],
        mentions: [],
      },
      {
        id: FIXTURE_IDS.legacyAssistantMessage,
        conversation_id: conversationId,
        role: 'assistant',
        mode: 'qa',
        content: FIXTURE_LEGACY_CHAT.assistantContent,
        status: 'complete',
        provider_id: null,
        model: null,
        retrieval_status: 'empty',
        sources: null,
        error_code: null,
        error_message: null,
        created_at: timestamp,
        updated_at: timestamp,
        actions: [],
        mentions: [],
      },
    ],
    actions: [],
  }
}

export function buildFixtureAiCardFinishedEvent(
  overrides: Partial<FixtureAiCardFinishedEvent> = {},
): FixtureAiCardFinishedEvent {
  const status = overrides.status ?? 'ready'
  const defaultErrorCode =
    status === 'failed'
      ? 'AI_CARD_TIMEOUT'
      : status === 'cancelled'
        ? 'AI_CARD_CANCELLED'
        : null
  return {
    job_id: FIXTURE_IDS.aiJob,
    note_id: FIXTURE_IDS.noteA,
    status,
    proposal_id: status === 'ready' ? FIXTURE_IDS.aiProposal : null,
    error_code: defaultErrorCode,
    error_message: null,
    created_at: FIXTURE_NOW,
    ...overrides,
  }
}

export function buildStandardFixture(): StandardFixture {
  return {
    now: FIXTURE_NOW,
    now_local: FIXTURE_NOW_LOCAL,
    window_days: [...FIXTURE_WINDOW_DAYS],
    courses: buildFixtureCourses(),
    knowledge_points: buildFixtureKnowledgePoints(),
    graph_points: buildFixtureGraphPoints(),
    notes: buildFixtureNotes(),
    note_summaries: buildFixtureNoteSummaries(),
    tags: buildFixtureTags(),
    relations: buildFixtureRelations(),
    review_queue: buildFixtureReviewQueue(),
    review_settings: buildFixtureReviewSettings(),
    providers: buildFixtureProviders(),
    trash_notes: buildFixtureTrashNotes(),
    trash_settings: buildFixtureTrashSettings(),
  }
}
