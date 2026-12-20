import { describe, expect, it } from 'vitest'
import type { ChatStepEvent, ChatStepKind, ChatStepStatus } from '@/types/assistant'
import {
  agentStepKey,
  finalizeAgentSteps,
  mergeAgentStepEvent,
  stepKindLabel,
  stepStatusLabel,
  summarizeAgentSteps,
} from '@/utils/assistantSteps'

function makeStep(
  overrides: Partial<ChatStepEvent> & Pick<ChatStepEvent, 'step_index' | 'kind' | 'name' | 'status'>,
): ChatStepEvent {
  return {
    run_id: 'r1',
    conversation_id: 'c1',
    message_id: 'a1',
    summary: '',
    action_id: null,
    ...overrides,
  }
}

describe('整理步骤事件归并', () => {
  it('running 被同步骤终态事件原位更新，重复键追加后缀', () => {
    const started = makeStep({
      step_index: 0,
      kind: 'tool_call',
      name: 'retrieve_notes',
      status: 'running',
      summary: '正在检索',
    })
    let steps = mergeAgentStepEvent([], started)
    expect(steps).toHaveLength(1)
    expect(steps[0]).toMatchObject({
      key: 'r1:0:tool_call:retrieve_notes',
      status: 'running',
      actionId: null,
    })

    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 0,
        kind: 'tool_call',
        name: 'retrieve_notes',
        status: 'done',
        summary: '检索到 2 条',
      }),
    )
    expect(steps).toHaveLength(1)
    expect(steps[0]).toMatchObject({
      key: 'r1:0:tool_call:retrieve_notes',
      status: 'done',
      summary: '检索到 2 条',
    })

    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 0,
        kind: 'tool_call',
        name: 'retrieve_notes',
        status: 'running',
        summary: '第二次同键检索',
      }),
    )
    expect(steps).toHaveLength(2)
    expect(steps[1]?.key).toBe('r1:0:tool_call:retrieve_notes#1')
    expect(steps[1]?.summary).toBe('第二次同键检索')
  })

  it('终态事件保留已有 actionId 并补齐新 actionId', () => {
    const running = makeStep({
      step_index: 1,
      kind: 'proposal',
      name: 'propose_update_note',
      status: 'running',
      action_id: null,
    })
    let steps = mergeAgentStepEvent([], running)
    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 1,
        kind: 'proposal',
        name: 'propose_update_note',
        status: 'done',
        summary: '已生成待确认操作',
        action_id: 'act-1',
      }),
    )
    expect(steps[0]).toMatchObject({
      status: 'done',
      actionId: 'act-1',
      summary: '已生成待确认操作',
    })
    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 1,
        kind: 'proposal',
        name: 'propose_update_note',
        status: 'failed',
        summary: '失败',
        action_id: null,
      }),
    )
    expect(steps).toHaveLength(2)
    expect(steps[1]).toMatchObject({ status: 'failed', actionId: null })
  })

  it('不同 run 或不同 kind 不互相覆盖', () => {
    let steps = mergeAgentStepEvent(
      [],
      makeStep({ step_index: 0, kind: 'tool_call', name: 'get_note', status: 'running' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        run_id: 'r2',
        step_index: 0,
        kind: 'tool_call',
        name: 'get_note',
        status: 'done',
      }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({ step_index: 0, kind: 'tool_result', name: 'get_note', status: 'failed' }),
    )
    expect(steps).toHaveLength(3)
  })

  it('finalize 仅将运行中的步骤落为终态且无变化时返回原引用', () => {
    const entries = [
      ...mergeAgentStepEvent(
        [],
        makeStep({ step_index: 0, kind: 'tool_call', name: 'retrieve_notes', status: 'running' }),
      ),
      ...mergeAgentStepEvent(
        [],
        makeStep({ step_index: 1, kind: 'notice', name: 'plan', status: 'done' }),
      ),
    ]
    const finalized = finalizeAgentSteps(entries, 'failed')
    expect(finalized).not.toBe(entries)
    expect(finalized[0]?.status).toBe('failed')
    expect(finalized[1]?.status).toBe('done')
    expect(finalizeAgentSteps(finalized, 'done')).toBe(finalized)
  })
})

describe('步骤摘要统计', () => {
  it('按检索、读取、提案口径计数并合并重复 actionId', () => {
    let steps = mergeAgentStepEvent(
      [],
      makeStep({ step_index: 0, kind: 'tool_call', name: 'retrieve_notes', status: 'done' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({ step_index: 1, kind: 'tool_call', name: 'retrieve_notes', status: 'failed' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({ step_index: 2, kind: 'tool_call', name: 'retrieve_notes', status: 'done' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({ step_index: 3, kind: 'tool_result', name: 'get_note', status: 'done' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({ step_index: 4, kind: 'tool_result', name: 'get_note_by_point', status: 'done' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({ step_index: 5, kind: 'tool_result', name: 'get_note', status: 'failed' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({ step_index: 6, kind: 'tool_result', name: 'list_tags', status: 'done' }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 7,
        kind: 'proposal',
        name: 'propose_update_note',
        status: 'done',
        action_id: 'act-1',
      }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 8,
        kind: 'proposal',
        name: 'propose_attach_tag',
        status: 'done',
        action_id: 'act-1',
      }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 9,
        kind: 'proposal',
        name: 'propose_create_relation',
        status: 'done',
        action_id: 'act-2',
      }),
    )
    steps = mergeAgentStepEvent(
      steps,
      makeStep({
        step_index: 10,
        kind: 'proposal',
        name: 'propose_create_knowledge_point',
        status: 'failed',
        action_id: 'act-3',
      }),
    )

    const summary = summarizeAgentSteps(steps)
    expect(summary).toEqual({
      hasSteps: true,
      working: false,
      retrievalCount: 2,
      readCount: 2,
      proposalCount: 2,
      label: '已检索 2 次 · 读取 2 篇 · 生成 2 项待确认操作',
    })
    expect(summarizeAgentSteps(steps, true).working).toBe(true)
  })

  it('无 actionId 的完成提案按数量计数，空步骤仍返回完整骨架', () => {
    const withProposal = mergeAgentStepEvent(
      [],
      makeStep({ step_index: 0, kind: 'proposal', name: 'propose_update_note', status: 'done' }),
    )
    expect(summarizeAgentSteps(withProposal)).toMatchObject({
      hasSteps: true,
      proposalCount: 1,
      working: false,
    })
    expect(summarizeAgentSteps([])).toEqual({
      hasSteps: false,
      working: false,
      retrievalCount: 0,
      readCount: 0,
      proposalCount: 0,
      label: '已检索 0 次 · 读取 0 篇 · 生成 0 项待确认操作',
    })
  })

  it('键与展示标签稳定', () => {
    expect(agentStepKey('c1', 'a1')).toBe('c1:a1')
    for (const kind of ['tool_call', 'tool_result', 'proposal', 'notice'] as ChatStepKind[]) {
      expect(stepKindLabel(kind)).not.toBe('')
    }
    expect(stepKindLabel('tool_call')).toBe('调用工具')
    expect(stepKindLabel('tool_result')).toBe('工具结果')
    expect(stepKindLabel('proposal')).toBe('生成提案')
    expect(stepKindLabel('notice')).toBe('提示')
    for (const status of ['running', 'done', 'failed'] as ChatStepStatus[]) {
      expect(stepStatusLabel(status)).not.toBe('')
    }
    expect(stepStatusLabel('running')).toBe('进行中')
    expect(stepStatusLabel('done')).toBe('完成')
    expect(stepStatusLabel('failed')).toBe('失败')
  })
})
