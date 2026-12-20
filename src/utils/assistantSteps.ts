import type { ChatStepEvent, ChatStepKind, ChatStepStatus } from '@/types/assistant'

export interface AgentStepEntry {
  key: string
  runId: string
  conversationId: string
  messageId: string
  stepIndex: number
  kind: ChatStepKind
  name: string
  status: ChatStepStatus
  summary: string
  actionId: string | null
}

export interface AgentStepSummary {
  hasSteps: boolean
  working: boolean
  retrievalCount: number
  readCount: number
  proposalCount: number
  label: string
}

const RETRIEVAL_TOOL_NAMES = new Set(['retrieve_notes'])
const READ_TOOL_NAMES = new Set(['get_note', 'get_note_by_point'])

export function agentStepKey(conversationId: string, messageId: string): string {
  return `${conversationId}:${messageId}`
}

export function stepKindLabel(kind: ChatStepKind): string {
  switch (kind) {
    case 'tool_call':
      return '调用工具'
    case 'tool_result':
      return '工具结果'
    case 'proposal':
      return '生成提案'
    case 'notice':
      return '提示'
    default:
      return kind
  }
}

export function stepStatusLabel(status: ChatStepStatus): string {
  if (status === 'running') return '进行中'
  if (status === 'done') return '完成'
  return '失败'
}

function makeEntryKey(base: string, existing: AgentStepEntry[]): string {
  let candidate = base
  let suffix = 0
  while (existing.some((entry) => entry.key === candidate)) {
    suffix += 1
    candidate = `${base}#${suffix}`
  }
  return candidate
}

export function mergeAgentStepEvent(
  existing: AgentStepEntry[],
  event: ChatStepEvent,
): AgentStepEntry[] {
  const next = [...existing]
  const baseKey = `${event.run_id}:${event.step_index}:${event.kind}:${event.name}`

  if (event.status !== 'running') {
    for (let index = next.length - 1; index >= 0; index -= 1) {
      const candidate = next[index]!
      if (
        candidate.runId === event.run_id &&
        candidate.stepIndex === event.step_index &&
        candidate.kind === event.kind &&
        candidate.name === event.name &&
        candidate.status === 'running'
      ) {
        next[index] = {
          ...candidate,
          status: event.status,
          summary: event.summary,
          actionId: event.action_id ?? candidate.actionId,
        }
        return next
      }
    }
  }

  next.push({
    key: makeEntryKey(baseKey, next),
    runId: event.run_id,
    conversationId: event.conversation_id,
    messageId: event.message_id,
    stepIndex: event.step_index,
    kind: event.kind,
    name: event.name,
    status: event.status,
    summary: event.summary,
    actionId: event.action_id,
  })
  return next
}

export function finalizeAgentSteps(
  existing: AgentStepEntry[],
  terminalStatus: Exclude<ChatStepStatus, 'running'>,
): AgentStepEntry[] {
  let changed = false
  const next = existing.map((entry) => {
    if (entry.status !== 'running') return entry
    changed = true
    return { ...entry, status: terminalStatus }
  })
  return changed ? next : existing
}

export function summarizeAgentSteps(
  steps: AgentStepEntry[],
  active = false,
): AgentStepSummary {
  const retrievalCount = steps.filter(
    (step) =>
      step.kind === 'tool_call' &&
      step.status !== 'failed' &&
      RETRIEVAL_TOOL_NAMES.has(step.name),
  ).length

  const readCount = steps.filter(
    (step) =>
      step.kind === 'tool_result' &&
      step.status === 'done' &&
      READ_TOOL_NAMES.has(step.name),
  ).length

  const proposalIds = new Set<string>()
  let proposalWithoutId = 0
  for (const step of steps) {
    if (step.kind !== 'proposal' || step.status !== 'done') continue
    if (step.actionId) proposalIds.add(step.actionId)
    else proposalWithoutId += 1
  }
  const proposalCount = proposalIds.size + proposalWithoutId
  const working = active || steps.some((entry) => entry.status === 'running')
  const hasSteps = steps.length > 0
  const label = `已检索 ${retrievalCount} 次 · 读取 ${readCount} 篇 · 生成 ${proposalCount} 项待确认操作`

  return {
    hasSteps,
    working,
    retrievalCount,
    readCount,
    proposalCount,
    label,
  }
}
