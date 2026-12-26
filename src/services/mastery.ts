import { invokeCommand } from './tauri'
import type {
  CourseMasteryView,
  GetCourseMasteryInput,
  GetPointMasteryDetailInput,
  PointMasteryDetailView,
} from '@/types/mastery'

export interface MasteryErrorInfo {
  code: string | null
  message: string
}

export const MASTERY_ERROR_CODES = [
  'MASTERY_QUERY_FAILED',
  'MASTERY_POINT_NOT_FOUND',
  'COURSE_NOT_FOUND',
] as const

const MASTERY_ERROR_PATTERN = /^(MASTERY_[A-Z0-9_]+|COURSE_NOT_FOUND):\s*([\s\S]*)$/

function rawErrorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  try {
    return JSON.stringify(error)
  } catch {
    return String(error)
  }
}

export function parseMasteryError(error: unknown): MasteryErrorInfo {
  const raw = rawErrorMessage(error).trim()
  const match = raw.match(MASTERY_ERROR_PATTERN)
  if (!match) {
    return { code: null, message: raw || '学习情况加载失败，请稍后重试' }
  }
  return {
    code: match[1] ?? null,
    message: match[2]?.trim() || '学习情况加载失败，请稍后重试',
  }
}

export const masteryApi = {
  getCourseMastery(
    courseId: string,
    includeDescendants = false,
    now?: string | null,
  ): Promise<CourseMasteryView> {
    const input: GetCourseMasteryInput = {
      courseId,
      includeDescendants,
      now: now ?? null,
    }
    return invokeCommand<CourseMasteryView>('get_course_mastery', { ...input })
  },

  getPointMasteryDetail(
    pointId: string,
    includeDescendants = false,
    now?: string | null,
  ): Promise<PointMasteryDetailView> {
    const input: GetPointMasteryDetailInput = {
      pointId,
      includeDescendants,
      now: now ?? null,
    }
    return invokeCommand<PointMasteryDetailView>('get_point_mastery_detail', { ...input })
  },
}
