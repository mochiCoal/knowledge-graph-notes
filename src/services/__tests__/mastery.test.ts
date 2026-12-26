import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  MASTERY_ERROR_CODES,
  masteryApi,
  parseMasteryError,
} from '../mastery'

const invokeMock = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}))

beforeEach(() => {
  invokeMock.mockReset()
  invokeMock.mockResolvedValue({ ok: true })
})

describe('parseMasteryError', () => {
  it('拆分掌握度错误码与中文提示', () => {
    expect(parseMasteryError('MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除')).toEqual({
      code: 'MASTERY_POINT_NOT_FOUND',
      message: '知识点不存在或已删除',
    })
    expect(parseMasteryError(new Error('COURSE_NOT_FOUND: 课程不存在或已删除'))).toEqual({
      code: 'COURSE_NOT_FOUND',
      message: '课程不存在或已删除',
    })
    expect(parseMasteryError('MASTERY_QUERY_FAILED: 查询课程掌握度失败（locked）')).toEqual({
      code: 'MASTERY_QUERY_FAILED',
      message: '查询课程掌握度失败（locked）',
    })
  })

  it('覆盖全部错误码并保留多行提示', () => {
    for (const code of MASTERY_ERROR_CODES) {
      expect(parseMasteryError(`${code}: 后端提示`)).toEqual({
        code,
        message: '后端提示',
      })
    }
    expect(parseMasteryError('MASTERY_QUERY_FAILED: 第一行\n第二行')).toEqual({
      code: 'MASTERY_QUERY_FAILED',
      message: '第一行\n第二行',
    })
  })

  it('非掌握度前缀、空值与对象错误兜底', () => {
    expect(parseMasteryError('数据库锁定')).toEqual({
      code: null,
      message: '数据库锁定',
    })
    expect(parseMasteryError('REVIEW_SCOPE_INVALID: 作用域非法')).toEqual({
      code: null,
      message: 'REVIEW_SCOPE_INVALID: 作用域非法',
    })
    expect(parseMasteryError('')).toEqual({
      code: null,
      message: '学习情况加载失败，请稍后重试',
    })
    expect(parseMasteryError('   ')).toEqual({
      code: null,
      message: '学习情况加载失败，请稍后重试',
    })
    expect(parseMasteryError('MASTERY_POINT_NOT_FOUND:')).toEqual({
      code: 'MASTERY_POINT_NOT_FOUND',
      message: '学习情况加载失败，请稍后重试',
    })
    expect(parseMasteryError({ code: 500 })).toEqual({
      code: null,
      message: '{"code":500}',
    })
  })
})

describe('masteryApi 参数映射', () => {
  it('getCourseMastery 使用 camelCase 并映射 now 缺省 null', async () => {
    await masteryApi.getCourseMastery('fx-course-ds')
    expect(invokeMock).toHaveBeenLastCalledWith('get_course_mastery', {
      courseId: 'fx-course-ds',
      includeDescendants: false,
      now: null,
    })

    await masteryApi.getCourseMastery('fx-course-ds', true, '2026-12-21T02:00:00Z')
    expect(invokeMock).toHaveBeenLastCalledWith('get_course_mastery', {
      courseId: 'fx-course-ds',
      includeDescendants: true,
      now: '2026-12-21T02:00:00Z',
    })
  })

  it('getPointMasteryDetail 使用 camelCase 并映射 now 缺省 null', async () => {
    await masteryApi.getPointMasteryDetail('fx-kp-linked')
    expect(invokeMock).toHaveBeenLastCalledWith('get_point_mastery_detail', {
      pointId: 'fx-kp-linked',
      includeDescendants: false,
      now: null,
    })

    await masteryApi.getPointMasteryDetail('fx-kp-linear', true, '2026-12-10T02:00:00Z')
    expect(invokeMock).toHaveBeenLastCalledWith('get_point_mastery_detail', {
      pointId: 'fx-kp-linear',
      includeDescendants: true,
      now: '2026-12-10T02:00:00Z',
    })
  })
})
