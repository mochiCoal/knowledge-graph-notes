import { computed, reactive, ref } from 'vue'
import { defineStore } from 'pinia'
import { coursesApi } from '@/services/courses'
import { notesApi, type CreateKnowledgePointInput } from '@/services/notes'
import { relationsApi } from '@/services/relations'
import { tagsApi } from '@/services/tags'
import { useMasteryStore } from '@/stores/mastery'
import type {
  Course,
  KnowledgePoint,
  KnowledgeRelation,
  Note,
  RelationSuggestion,
  RelationType,
  SaveStatus,
  Tag,
} from '@/types'
import { countCharacters } from '@/utils/format'

/** 上次选中的知识点，重新打开应用时恢复 */
const LAST_POINT_KEY = 'kgn:notes:last-point'
/** 自动保存延迟（毫秒） */
const SAVE_DELAY = 800

function readLastPointId(): string | null {
  try {
    return window.localStorage.getItem(LAST_POINT_KEY)
  } catch {
    return null
  }
}

function persistLastPointId(pointId: string | null): void {
  try {
    if (pointId) {
      window.localStorage.setItem(LAST_POINT_KEY, pointId)
    } else {
      window.localStorage.removeItem(LAST_POINT_KEY)
    }
  } catch {
    // ignore
  }
}

function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return String(error)
}

export interface RelatedItem {
  relation: KnowledgeRelation
  point: KnowledgePoint
}

/**
 * 笔记工作区数据与保存状态
 *
 * - 课程 / 知识点 / 笔记 / 标签 / 关联全部来自 SQLite，不使用模拟数据；
 * - 草稿修改后 800ms 自动保存，切换知识点前会先落盘；
 * - 保存状态统一为 idle | dirty | saving | saved | error，供界面展示。
 */
export const useNotesStore = defineStore('notes', () => {
  const courses = ref<Course[]>([])
  const knowledgePoints = ref<KnowledgePoint[]>([])
  const relations = ref<KnowledgeRelation[]>([])
  const relationTypes = ref<RelationType[]>([])
  const allTags = ref<Tag[]>([])
  const noteTags = ref<Tag[]>([])
  const suggestions = ref<RelationSuggestion[]>([])

  const selectedPointId = ref<string | null>(null)
  const note = ref<Note | null>(null)
  const draft = reactive({ title: '', content: '' })

  const saveStatus = ref<SaveStatus>('idle')
  const lastSavedAt = ref<Date | null>(null)
  const isLoading = ref(false)
  const isLoadingNote = ref(false)
  const loadFailed = ref(false)
  let requestedNoteId: string | undefined
  let noteRequest = 0
  const isLoadingSuggestions = ref(false)
  const errorMessage = ref<string | null>(null)
  const suggestionsError = ref<string | null>(null)
  const initialized = ref(false)

  let saveTimer: number | null = null
  let saveTask: Promise<void> | null = null
  let suggestionsRequest = 0

  const pointIndex = computed(() => {
    const map = new Map<string, KnowledgePoint>()
    for (const point of knowledgePoints.value) {
      map.set(point.id, point)
    }
    return map
  })

  function pointById(id: string | null): KnowledgePoint | null {
    return id ? (pointIndex.value.get(id) ?? null) : null
  }

  const selectedPoint = computed(() => pointById(selectedPointId.value))
  const selectedCourse = computed(
    () => courses.value.find((course) => course.id === selectedPoint.value?.course_id) ?? null,
  )

  const childrenByParent = computed(() => {
    const map = new Map<string, KnowledgePoint[]>()
    for (const point of knowledgePoints.value) {
      const key = point.parent_id ?? '__root__'
      const list = map.get(key)
      if (list) {
        list.push(point)
      } else {
        map.set(key, [point])
      }
    }
    return map
  })

  /** 某个父知识点下的直接子节点 */
  function childrenOf(parentId: string): KnowledgePoint[] {
    return childrenByParent.value.get(parentId) ?? []
  }

  /** 某门课程的顶层知识点 */
  function rootPointsOf(courseId: string): KnowledgePoint[] {
    return (childrenByParent.value.get('__root__') ?? []).filter(
      (point) => point.course_id === courseId,
    )
  }

  /** 某门课程下的全部知识点（用于计数） */
  function pointsOfCourse(courseId: string): KnowledgePoint[] {
    return knowledgePoints.value.filter((point) => point.course_id === courseId)
  }

  /** 当前知识点的完整路径（课程根 -> 当前节点） */
  const selectedPointPath = computed<KnowledgePoint[]>(() => {
    const path: KnowledgePoint[] = []
    const visited = new Set<string>()
    let current = selectedPoint.value

    while (current && !visited.has(current.id)) {
      visited.add(current.id)
      path.unshift(current)
      current = pointById(current.parent_id)
    }

    return path
  })

  const relatedItems = computed<RelatedItem[]>(() => {
    const currentId = selectedPointId.value
    if (!currentId) return []

    const items: RelatedItem[] = []
    for (const relation of relations.value) {
      const otherId =
        relation.source_id === currentId
          ? relation.target_id
          : relation.target_id === currentId
            ? relation.source_id
            : null
      if (!otherId) continue

      const point = pointById(otherId)
      if (point) {
        items.push({ relation, point })
      }
    }
    return items
  })

  const characterCount = computed(() => countCharacters(draft.content))

  function relationTypeOf(typeId: string): RelationType | null {
    return relationTypes.value.find((type) => type.id === typeId) ?? null
  }

  function relationLabel(typeId: string): string {
    return relationTypeOf(typeId)?.label ?? typeId
  }

  function relationColor(typeId: string): string {
    return relationTypeOf(typeId)?.color ?? 'var(--color-accent)'
  }

  async function loadWorkspaceData(): Promise<void> {
    const [courseList, pointList, relationList, typeList, tagList] = await Promise.all([
      coursesApi.list(),
      notesApi.listKnowledgePoints(),
      notesApi.listRelations(),
      relationsApi.listTypes(),
      tagsApi.list(),
    ])

    courses.value = courseList
    knowledgePoints.value = pointList
    relations.value = relationList
    relationTypes.value = typeList
    allTags.value = tagList
  }

  /** 初始化工作区：加载数据并恢复上次选择的知识点 */
  async function initialize(force = false, pointId?: string, noteId?: string): Promise<void> {
    if (initialized.value && !force) return

    initialized.value = true
    isLoading.value = true
    errorMessage.value = null

    try {
      await loadWorkspaceData()

      // 课程 / 知识点可能在课程管理页被删除：丢弃已失效的选中状态，
      // 避免把草稿保存回已经删除的知识点。
      if (selectedPointId.value && !pointById(selectedPointId.value)) {
        clearSelection()
      }

      const lastPoint = pointById(readLastPointId())
      const target = pointById(pointId ?? null) ?? lastPoint ?? knowledgePoints.value[0] ?? null
      if (target) {
        await selectPoint(target.id, target.id === pointId ? noteId : undefined)
      } else {
        clearSelection()
        persistLastPointId(null)
      }
    } catch (error) {
      errorMessage.value = errorText(error)
    } finally {
      isLoading.value = false
    }
  }

  /** 静默刷新目录数据（课程管理页可能新增 / 改名 / 删除课程与知识点） */
  async function refreshCatalog(): Promise<void> {
    try {
      await loadWorkspaceData()

      const current = selectedPointId.value ? pointById(selectedPointId.value) : null
      if (current) return

      // 选中的知识点已不存在：清理草稿状态，切到第一个可用知识点
      clearSelection()
      const target = knowledgePoints.value[0] ?? null
      if (target) {
        await selectPoint(target.id)
      } else {
        persistLastPointId(null)
      }
    } catch (error) {
      errorMessage.value = errorText(error)
    }
  }

  async function selectPoint(pointId: string, noteId?: string): Promise<void> {
    if (selectedPointId.value === pointId && !loadFailed.value &&
        (!noteId || note.value?.id === noteId)) return

    const saved = await flushSave()
    if (!saved) {
      errorMessage.value = '当前笔记保存失败，已暂停切换知识点，请重试保存后再切换。'
      return
    }

    const point = pointById(pointId)
    if (!point) return

    selectedPointId.value = pointId
    persistLastPointId(pointId)
    note.value = null
    noteTags.value = []
    draft.title = point.title
    draft.content = ''
    saveStatus.value = 'idle'
    lastSavedAt.value = null
    errorMessage.value = null

    await Promise.all([loadNote(pointId, noteId), loadSuggestions(pointId)])
  }

  async function loadNote(pointId: string, noteId?: string): Promise<void> {
    const request = ++noteRequest
    requestedNoteId = noteId
    loadFailed.value = false
    isLoadingNote.value = true
    try {
      const existing = await notesApi.getNote(pointId, noteId)
      if (request !== noteRequest || selectedPointId.value !== pointId) return
      if (!existing) return

      note.value = existing
      draft.title = existing.title
      draft.content = existing.content
      saveStatus.value = 'saved'
      lastSavedAt.value = new Date(existing.updated_at)
      try {
        const tags = await tagsApi.listNoteTags(existing.id)
        if (request === noteRequest && note.value?.id === existing.id) noteTags.value = tags
      } catch (error) {
        if (request === noteRequest) errorMessage.value = errorText(error)
      }
    } catch (error) {
      if (request === noteRequest && selectedPointId.value === pointId) {
        errorMessage.value = errorText(error)
        loadFailed.value = true
      }
    } finally {
      if (request === noteRequest) isLoadingNote.value = false
    }
  }

  async function retryLoad(): Promise<void> {
    if (!selectedPointId.value) return
    errorMessage.value = null
    await loadNote(selectedPointId.value, requestedNoteId)
  }

  /** 重新加载当前知识点的笔记（导入 Markdown 后刷新草稿） */
  async function reloadSelectedNote(): Promise<void> {
    if (!selectedPointId.value) return
    await loadNote(selectedPointId.value)
  }

  /** 生成当前知识点的关联建议（本地文本相似度，不依赖网络） */
  async function loadSuggestions(pointId: string): Promise<void> {
    const requestId = ++suggestionsRequest
    isLoadingSuggestions.value = true
    suggestionsError.value = null

    try {
      const result = await relationsApi.generateSuggestions(pointId, 4)
      if (requestId === suggestionsRequest && selectedPointId.value === pointId) {
        suggestions.value = result
      }
    } catch (error) {
      if (requestId === suggestionsRequest) {
        suggestions.value = []
        suggestionsError.value = errorText(error)
      }
    } finally {
      if (requestId === suggestionsRequest) {
        isLoadingSuggestions.value = false
      }
    }
  }

  async function refreshSuggestions(): Promise<void> {
    if (!selectedPointId.value) return
    await loadSuggestions(selectedPointId.value)
  }

  /** 接受建议：写入正式关联并同步「相关知识点」 */
  async function acceptSuggestion(suggestionId: string): Promise<void> {
    await relationsApi.acceptSuggestion(suggestionId)
    suggestions.value = suggestions.value.filter((item) => item.id !== suggestionId)
    relations.value = await notesApi.listRelations()
  }

  /** 拒绝建议：后端记录后不会再次推荐 */
  async function rejectSuggestion(suggestionId: string): Promise<void> {
    await relationsApi.rejectSuggestion(suggestionId)
    suggestions.value = suggestions.value.filter((item) => item.id !== suggestionId)
  }

  function updateTitle(value: string): void {
    if (draft.title === value) return
    draft.title = value
    markDirty()
  }

  function updateContent(value: string): void {
    if (draft.content === value) return
    draft.content = value
    markDirty()
  }

  function markDirty(): void {
    if (!selectedPointId.value || isLoadingNote.value) return

    saveStatus.value = 'dirty'
    scheduleSave()
  }

  function scheduleSave(): void {
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
    }

    saveTimer = window.setTimeout(() => {
      saveTimer = null
      void saveNow()
    }, SAVE_DELAY)
  }

  /** 立即保存（自动保存计时器与手动 Ctrl+S 共用） */
  async function saveNow(options: { force?: boolean } = {}): Promise<void> {
    if (!selectedPointId.value || loadFailed.value || isLoadingNote.value) return

    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
      saveTimer = null
    }

    while (saveTask) {
      await saveTask
    }

    const needsSave = saveStatus.value === 'dirty' || saveStatus.value === 'error'
    // 内容为空且标题仍是知识点默认标题时，不创建空笔记（例如只是切换了知识点）
    const hasContent =
      note.value !== null ||
      draft.content.trim() !== '' ||
      draft.title.trim() !== (selectedPoint.value?.title ?? '')

    if (!needsSave) return
    if (!hasContent && !options.force) return

    const pointId = selectedPointId.value
    const payload = {
      noteId: note.value?.id ?? null,
      knowledgePointId: pointId,
      title: draft.title,
      content: draft.content,
    }

    saveStatus.value = 'saving'

    const task = (async () => {
      try {
        const saved = await notesApi.saveNote(payload)
        if (selectedPointId.value !== pointId) return

        errorMessage.value = null
        note.value = saved
        lastSavedAt.value = new Date(saved.updated_at)
        useMasteryStore().invalidate()

        // 保存期间用户又输入了内容时，保持 dirty 状态，等待下一次自动保存
        if (saveStatus.value === 'saving') {
          saveStatus.value = 'saved'
        }
      } catch (error) {
        if (selectedPointId.value === pointId) {
          saveStatus.value = 'error'
          errorMessage.value = errorText(error)
        }
      }
    })()

    saveTask = task.finally(() => {
      saveTask = null
    })

    await saveTask
  }

  /** 切换知识点 / 关闭页面前调用，确保草稿落盘；返回是否保存成功 */
  async function flushSave(): Promise<boolean> {
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
      saveTimer = null
    }

    if (saveTask) {
      await saveTask
    }

    const needsSave = saveStatus.value === 'dirty' || saveStatus.value === 'error'
    const hasContent =
      note.value !== null ||
      draft.content.trim() !== '' ||
      draft.title.trim() !== (selectedPoint.value?.title ?? '')

    if (needsSave && !hasContent) {
      return true
    }

    if (needsSave) {
      await saveNow()
    }

    return saveStatus.value !== 'error'
  }

  /** 应用后端已恢复的历史版本：覆盖笔记与草稿，清除脏状态 */
  function applyRestoredNote(restored: Note): void {
    if (note.value?.id !== restored.id) return
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
      saveTimer = null
    }
    note.value = restored
    draft.title = restored.title
    draft.content = restored.content
    saveStatus.value = 'saved'
    lastSavedAt.value = new Date(restored.updated_at)
    errorMessage.value = null
  }

  /** 恢复历史版本：先落盘当前草稿，再调用后端事务恢复并覆盖编辑器 */
  async function restoreVersion(versionId: string): Promise<Note> {
    const target = note.value
    if (!target) throw new Error('当前没有可恢复的笔记')
    const saved = await flushSave()
    if (!saved) throw new Error('当前笔记保存失败，请重试保存后再恢复历史版本')
    const result = await notesApi.restoreNoteVersion(target.id, versionId)
    if (note.value?.id === target.id) applyRestoredNote(result.note)
    useMasteryStore().invalidate()
    return result.note
  }

  /** 清空当前编辑器状态（选中的知识点被删除时使用） */  /** 清空当前编辑器状态（选中的知识点被删除时使用） */
  function clearSelection(): void {
    noteRequest += 1
    isLoadingNote.value = false
    loadFailed.value = false
    selectedPointId.value = null
    note.value = null
    noteTags.value = []
    suggestions.value = []
    suggestionsRequest += 1
    isLoadingSuggestions.value = false
    draft.title = ''
    draft.content = ''
    saveStatus.value = 'idle'
    lastSavedAt.value = null
  }

  async function deleteCurrentNote(): Promise<void> {
    const target = note.value
    if (!target) return

    // 取消尚未触发的自动保存，并等待在途保存完成后再删除，避免保存把已删笔记写回
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
      saveTimer = null
    }
    if (saveTask) {
      await saveTask
    }
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
      saveTimer = null
    }
    if (note.value?.id !== target.id) return

    await notesApi.deleteNote(target.id)
    if (note.value?.id !== target.id) return

    note.value = null
    noteTags.value = []
    draft.title = selectedPoint.value?.title ?? ''
    draft.content = ''
    saveStatus.value = 'idle'
    lastSavedAt.value = null
    saveTimer = null
    useMasteryStore().invalidate()
  }

  /** 在笔记页新建课程后同步目录（课程表单由课程管理模块统一提供） */
  function addCourse(course: Course): void {
    if (courses.value.some((item) => item.id === course.id)) return
    courses.value = [...courses.value, course]
  }

  async function createKnowledgePoint(
    input: CreateKnowledgePointInput,
  ): Promise<KnowledgePoint> {
    const point = await notesApi.createKnowledgePoint(input)
    knowledgePoints.value = [...knowledgePoints.value, point]
    await selectPoint(point.id)
    return point
  }

  async function addTagToNote(name: string): Promise<void> {
    const trimmed = name.trim()
    if (!trimmed || !selectedPointId.value || loadFailed.value || isLoadingNote.value) return

    const saved = await flushSave()
    if (!saved) {
      throw new Error('当前笔记保存失败，请稍后重试')
    }

    // 还没有笔记时先创建一条，避免标签无所依附
    if (!note.value) {
      saveStatus.value = 'dirty'
      await saveNow({ force: true })
    }
    if (!note.value) return

    const tag = await tagsApi.create(trimmed)
    const noteId = note.value.id
    await tagsApi.attachToNote(noteId, tag.id)

    noteTags.value = await tagsApi.listNoteTags(noteId)
    allTags.value = await tagsApi.list()
  }

  async function removeTagFromNote(tag: Tag): Promise<void> {
    if (!note.value) return

    const noteId = note.value.id
    await tagsApi.detachFromNote(noteId, tag.id)
    noteTags.value = noteTags.value.filter((item) => item.id !== tag.id)
  }

  function dismissError(): void {
    errorMessage.value = null
  }

  return {
    // 数据
    courses,
    knowledgePoints,
    relations,
    relationTypes,
    allTags,
    noteTags,
    suggestions,
    // 选择与草稿
    selectedPointId,
    selectedPoint,
    selectedPointPath,
    selectedCourse,
    note,
    draft,
    characterCount,
    relatedItems,
    // 状态
    saveStatus,
    lastSavedAt,
    isLoading,
    isLoadingNote,
    loadFailed,
    retryLoad,
    isLoadingSuggestions,
    errorMessage,
    suggestionsError,
    initialized,
    // 行为
    initialize,
    refreshCatalog,
    selectPoint,
    updateTitle,
    updateContent,
    saveNow,
    flushSave,
    reloadSelectedNote,
    loadSuggestions,
    refreshSuggestions,
    acceptSuggestion,
    rejectSuggestion,
    relationTypeOf,
    relationLabel,
    relationColor,
    deleteCurrentNote,
    applyRestoredNote,
    restoreVersion,
    addCourse,
    createKnowledgePoint,
    addTagToNote,
    removeTagFromNote,
    childrenOf,
    rootPointsOf,
    pointsOfCourse,
    dismissError,
  }
})
