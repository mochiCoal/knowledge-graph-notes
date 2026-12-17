import { describe, expect, it } from 'vitest'
import type { EmbeddingProfileView, IndexBuildTask } from '@/types/rag'
import {
  buildSwitchConfirmMessage,
  calculateProgressPercent,
  canDeleteProfile,
  estimateLocalMinutes,
  formatBuildMode,
  formatBuildPhase,
  formatEta,
  formatLastIndexedAt,
  formatProgressCounts,
  formatProgressPercent,
  getDeleteAvailability,
  getEditAvailability,
  getIndexStatusPresentation,
  getProfileStatusHint,
  getRebuildAvailability,
  getResumeAvailability,
  progressFromTask,
  resolveSwitchPlan,
  shouldConfirmSwitch,
} from '../ragIndex'

function profile(overrides: Partial<EmbeddingProfileView> = {}): EmbeddingProfileView {
  return {
    id: 'p1',
    provider_id: 'builtin-local-onnx',
    label: '本地索引',
    model: 'bge-small-zh-v1.5',
    dim: 512,
    normalize: true,
    chunk_size: 400,
    chunk_overlap: 50,
    scope: 'all',
    created_at: '2026-12-15T08:00:00Z',
    updated_at: '2026-12-15T08:00:00Z',
    status: 'ready',
    active_generation: 1,
    building_generation: null,
    chunk_count: 1200,
    last_indexed_at: '2026-12-15T08:10:00Z',
    last_error: null,
    status_updated_at: '2026-12-15T08:10:00Z',
    is_active: false,
    is_queryable: true,
    resumable: false,
    role: 'local',
    is_cloud_bound: false,
    allowed_course_ids: [],
    allowed_tag_ids: [],
    ...overrides,
  }
}

describe('索引状态展示', () => {
  it('覆盖全部状态的中文文案、色调与提示', () => {
    expect(getIndexStatusPresentation('absent')).toMatchObject({ label: '未构建', tone: 'neutral' })
    expect(getIndexStatusPresentation('building')).toMatchObject({ label: '构建中', tone: 'accent' })
    expect(getIndexStatusPresentation('ready')).toMatchObject({ label: '就绪', tone: 'success' })
    expect(getIndexStatusPresentation('stale')).toMatchObject({
      label: '已过期',
      tone: 'warning',
      hint: '内容已更新，建议增量更新或重建',
    })
    expect(getIndexStatusPresentation('incompatible')).toMatchObject({
      label: '不兼容',
      tone: 'danger',
      hint: '嵌入模型或分块参数已变化，旧索引不可用，请重建后切换',
    })
    expect(getIndexStatusPresentation('error')).toMatchObject({
      label: '构建失败',
      tone: 'danger',
    })
    expect(getIndexStatusPresentation('partial')).toMatchObject({
      label: '部分完成',
      tone: 'warning',
    })
    expect(getIndexStatusPresentation('partial').hint).toContain('继续构建')
  })

  it('生效配置重建中额外提示旧索引仍在使用', () => {
    expect(getProfileStatusHint({ status: 'building', is_active: true })).toBe(
      '当前仍在用旧索引，完成后自动切换',
    )
    expect(getProfileStatusHint({ status: 'building', is_active: false })).toBe(
      '正在构建索引，请等待完成。',
    )
    expect(getProfileStatusHint({ status: 'stale', is_active: true })).toBe(
      '内容已更新，建议增量更新或重建',
    )
  })
})

describe('切换流程判定', () => {
  it('ready 直接切换且无需确认', () => {
    const plan = resolveSwitchPlan(profile({ status: 'ready' }), false)
    expect(plan).toEqual({ kind: 'direct' })
    expect(shouldConfirmSwitch(plan)).toBe(false)
  })

  it('stale 且无待续建代次走增量更新', () => {
    const plan = resolveSwitchPlan(profile({ status: 'stale', resumable: false }), false)
    expect(plan).toEqual({ kind: 'build', mode: 'incremental' })
    expect(shouldConfirmSwitch(plan)).toBe(true)
  })

  it('stale / partial / error 且可续建时走续建', () => {
    for (const status of ['stale', 'partial', 'error'] as const) {
      expect(resolveSwitchPlan(profile({ status, resumable: true }), false)).toEqual({
        kind: 'build',
        mode: 'resume',
      })
    }
  })

  it('absent / incompatible / 无续建的 error 与 partial 走全量构建', () => {
    for (const status of ['absent', 'incompatible', 'error', 'partial'] as const) {
      expect(resolveSwitchPlan(profile({ status, resumable: false }), false)).toEqual({
        kind: 'build',
        mode: 'full',
      })
    }
  })

  it('当前生效、构建中或已有运行任务时阻止切换', () => {
    expect(resolveSwitchPlan(profile({ is_active: true }), false)).toMatchObject({
      kind: 'blocked',
    })
    expect(resolveSwitchPlan(profile({ status: 'building' }), false)).toMatchObject({
      kind: 'blocked',
    })
    expect(resolveSwitchPlan(profile({ status: 'ready' }), true)).toMatchObject({
      kind: 'blocked',
    })
  })

  it('切换确认文案按已知块数估算，未知块数提示正在统计', () => {
    expect(buildSwitchConfirmMessage({ chunk_count: 2400 })).toBe(
      '切换嵌入模型需要重建索引。重建期间当前索引仍可使用，完成后自动切换。' +
        '预计处理 2,400 个文本块，预计耗时约 2 分钟。',
    )
    expect(buildSwitchConfirmMessage({ chunk_count: 0 })).toContain('正在统计')
    expect(buildSwitchConfirmMessage({ chunk_count: 0 })).toContain('取决于本机性能')
    expect(buildSwitchConfirmMessage({ chunk_count: 0 })).not.toContain('费用')
  })

  it('本地耗时估算至少 1 分钟并按 1200 块/分钟向上取整', () => {
    expect(estimateLocalMinutes(0)).toBe(1)
    expect(estimateLocalMinutes(1)).toBe(1)
    expect(estimateLocalMinutes(1200)).toBe(1)
    expect(estimateLocalMinutes(1201)).toBe(2)
    expect(estimateLocalMinutes(3600)).toBe(3)
  })
})

describe('操作可用性', () => {
  it('生效配置与构建中的配置不能删除', () => {
    expect(canDeleteProfile(profile({ is_active: true }), false)).toBe(false)
    expect(getDeleteAvailability(profile({ is_active: true }), false).reason).toContain('当前生效')

    expect(canDeleteProfile(profile({ status: 'building' }), false)).toBe(false)
    expect(canDeleteProfile(profile(), true)).toBe(false)
    expect(getDeleteAvailability(profile(), true).reason).toContain('构建进行中')

    expect(canDeleteProfile(profile(), false)).toBe(true)
  })

  it('构建进行中不能编辑或重新构建，无待续建代次不能继续构建', () => {
    expect(getEditAvailability(profile({ status: 'building' }), false).allowed).toBe(false)
    expect(getEditAvailability(profile(), true).allowed).toBe(false)
    expect(getEditAvailability(profile(), false).allowed).toBe(true)

    expect(getRebuildAvailability(profile({ status: 'building' }), false).allowed).toBe(false)
    expect(getRebuildAvailability(profile(), true).allowed).toBe(false)
    expect(getRebuildAvailability(profile({ status: 'incompatible' }), false).allowed).toBe(true)

    expect(getResumeAvailability(profile({ resumable: false }), false).allowed).toBe(false)
    expect(getResumeAvailability(profile({ status: 'partial', resumable: true }), false).allowed).toBe(
      true,
    )
    expect(getResumeAvailability(profile({ status: 'partial', resumable: true }), true).allowed).toBe(
      false,
    )
  })
})

describe('进度与 ETA 格式化', () => {
  it('进度百分比计算并限制在 0 到 100', () => {
    expect(calculateProgressPercent(0, 0)).toBe(0)
    expect(calculateProgressPercent(25, 0)).toBe(0)
    expect(calculateProgressPercent(1, 3)).toBe(33)
    expect(calculateProgressPercent(120, 100)).toBe(100)
    expect(calculateProgressPercent(-5, 100)).toBe(0)
    expect(formatProgressPercent(33.6)).toBe('34%')
    expect(formatProgressPercent(Number.NaN)).toBe('0%')
  })

  it('未知 ETA 显示「估算中」，已知值格式化为秒或分秒', () => {
    expect(formatEta(null)).toBe('估算中')
    expect(formatEta(undefined)).toBe('估算中')
    expect(formatEta(-1)).toBe('估算中')
    expect(formatEta(Number.POSITIVE_INFINITY)).toBe('估算中')
    expect(formatEta(0)).toBe('约 0 秒')
    expect(formatEta(45)).toBe('约 45 秒')
    expect(formatEta(60)).toBe('约 1 分钟')
    expect(formatEta(125)).toBe('约 2 分 5 秒')
  })

  it('块数、阶段、模式与最近索引时间格式化', () => {
    expect(formatProgressCounts(1234, 5000)).toBe('1,234 / 5,000')
    expect(formatProgressCounts(0, 0)).toBe('0 / —')
    expect(formatBuildPhase('planning')).toBe('规划索引范围')
    expect(formatBuildPhase('embedding')).toBe('生成文本向量')
    expect(formatBuildPhase('writing')).toBe('写入索引块')
    expect(formatBuildPhase('finalizing')).toBe('切换索引代次')
    expect(formatBuildMode('full')).toBe('全量构建')
    expect(formatBuildMode('resume')).toBe('继续构建')
    expect(formatBuildMode('incremental')).toBe('增量更新')
    expect(formatLastIndexedAt(null)).toBe('尚未索引')
    expect(formatLastIndexedAt('not-a-date')).toBe('—')
    expect(formatLastIndexedAt('2026-12-15T08:10:00')).toContain('2026-12-15')
  })

  it('从运行中的任务恢复进度', () => {
    const task: IndexBuildTask = {
      id: 't1',
      profile_id: 'p1',
      generation: 2,
      mode: 'resume',
      status: 'running',
      processed_chunks: 50,
      total_chunks: 200,
      embedded_chunks: 20,
      last_error: null,
      started_at: '2026-12-15T08:00:00Z',
      updated_at: '2026-12-15T08:01:00Z',
      finished_at: null,
    }

    const progress = progressFromTask(task)
    expect(progress).toMatchObject({
      task_id: 't1',
      profile_id: 'p1',
      mode: 'resume',
      phase: 'planning',
      processed_chunks: 50,
      total_chunks: 200,
      embedded_chunks: 20,
      percent: 25,
      eta_seconds: null,
      message: '正在继续构建索引',
    })
  })
})
