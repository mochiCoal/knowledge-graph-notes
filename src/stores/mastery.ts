import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { masteryApi, parseMasteryError } from '@/services/mastery'
import type {
  CourseMasteryView,
  MasterySummary,
  PointMasteryDetailView,
} from '@/types/mastery'

export const MASTERY_LAYER_STORAGE_KEY = 'kgn:graph:mastery-layer'

function readLayerEnabled(): boolean {
  try {
    if (typeof window === 'undefined') return false
    return window.localStorage.getItem(MASTERY_LAYER_STORAGE_KEY) === '1'
  } catch {
    return false
  }
}

function persistLayerEnabled(enabled: boolean): void {
  try {
    if (typeof window === 'undefined') return
    window.localStorage.setItem(MASTERY_LAYER_STORAGE_KEY, enabled ? '1' : '0')
  } catch {
    // ignore storage failures
  }
}

/**
 * 掌握度图层与详情状态。
 *
 * `revision` 只递增，用来通知图谱在评分、撤销、笔记保存/删除/恢复等 mutation 后刷新；
 * 真正的接口重新拉取由图谱页根据图层开关与选中状态触发。
 */
export const useMasteryStore = defineStore('mastery', () => {
  const layerEnabled = ref(readLayerEnabled())
  const includeDescendants = ref(false)
  const revision = ref(0)

  const courseView = ref<CourseMasteryView | null>(null)
  const detail = ref<PointMasteryDetailView | null>(null)
  const isLoadingCourse = ref(false)
  const isLoadingDetail = ref(false)
  const courseError = ref<string | null>(null)
  const detailError = ref<string | null>(null)

  let courseRequestToken = 0
  let detailRequestToken = 0

  const summaryByPoint = computed<Record<string, MasterySummary>>(() => {
    const map: Record<string, MasterySummary> = {}
    for (const item of courseView.value?.points ?? []) {
      map[item.point_id] = item
    }
    return map
  })

  function invalidate(): void {
    revision.value += 1
  }

  function clearCourse(): void {
    courseRequestToken += 1
    courseView.value = null
    courseError.value = null
    isLoadingCourse.value = false
  }

  function clearDetail(): void {
    detailRequestToken += 1
    detail.value = null
    detailError.value = null
    isLoadingDetail.value = false
  }

  function clearMasteryData(): void {
    clearCourse()
    clearDetail()
  }

  function setLayerEnabled(value: boolean): void {
    layerEnabled.value = value
    persistLayerEnabled(value)
    if (!value) clearMasteryData()
  }

  function toggleLayer(): void {
    setLayerEnabled(!layerEnabled.value)
  }

  function setIncludeDescendants(value: boolean): void {
    if (includeDescendants.value === value) return
    includeDescendants.value = value
  }

  async function loadCourseMastery(courseId: string): Promise<CourseMasteryView | null> {
    if (!layerEnabled.value || !courseId.trim()) {
      clearCourse()
      return null
    }
    const token = ++courseRequestToken
    isLoadingCourse.value = true
    courseError.value = null
    try {
      const result = await masteryApi.getCourseMastery(
        courseId,
        includeDescendants.value,
      )
      if (token !== courseRequestToken || !layerEnabled.value) return null
      courseView.value = result
      return result
    } catch (error) {
      if (token !== courseRequestToken) return null
      courseView.value = null
      courseError.value = parseMasteryError(error).message
      return null
    } finally {
      if (token === courseRequestToken) {
        isLoadingCourse.value = false
      }
    }
  }

  async function loadPointDetail(pointId: string): Promise<PointMasteryDetailView | null> {
    if (!layerEnabled.value || !pointId.trim()) {
      clearDetail()
      return null
    }
    const token = ++detailRequestToken
    isLoadingDetail.value = true
    detailError.value = null
    try {
      const result = await masteryApi.getPointMasteryDetail(
        pointId,
        includeDescendants.value,
      )
      if (token !== detailRequestToken || !layerEnabled.value) return null
      detail.value = result
      return result
    } catch (error) {
      if (token !== detailRequestToken) return null
      detail.value = null
      detailError.value = parseMasteryError(error).message
      return null
    } finally {
      if (token === detailRequestToken) {
        isLoadingDetail.value = false
      }
    }
  }

  return {
    layerEnabled,
    includeDescendants,
    revision,
    courseView,
    detail,
    isLoadingCourse,
    isLoadingDetail,
    courseError,
    detailError,
    summaryByPoint,
    invalidate,
    clearCourse,
    clearDetail,
    clearMasteryData,
    setLayerEnabled,
    toggleLayer,
    setIncludeDescendants,
    loadCourseMastery,
    loadPointDetail,
  }
})
