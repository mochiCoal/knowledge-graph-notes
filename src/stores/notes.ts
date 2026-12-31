import { computed, onScopeDispose, reactive, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { coursesApi } from '@/services/courses'
import { notesApi, type CreateIndependentNoteInput, type CreateKnowledgePointInput } from '@/services/notes'
import { relationsApi } from '@/services/relations'
import { tagsApi } from '@/services/tags'
import { useMasteryStore } from '@/stores/mastery'
import {
  readNewDrafts, writeNewDraft, removeNewDraft, type NewDraftMirror,
  clearDraftMirror,
  readDraftMirror,
  writeDraftMirror,
} from '@/utils/draftMirror'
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
/** 崩溃草稿镜像节流写入间隔（毫秒） */
const MIRROR_WRITE_DELAY = 400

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
  const sessionKey = ref(0)
  const revision = ref(0)
  const createId = ref<string | null>(null)
  let firstRequest: CreateIndependentNoteInput | null = null
  let defaultTitle = ''
  const draft = reactive({ title: '', content: '' })

  watch(() => draft.content, () => { revision.value++ }, { flush: 'sync' })
  const saveStatus = ref<SaveStatus>('idle')
  const lastSavedAt = ref<Date | null>(null)
  const isLoading = ref(false)
  const isLoadingNote = ref(false)
  const loadFailed = ref(false)
  const retryTarget = ref<{ pointId: string, noteId?: string } | null>(null)
  const focusTitle = ref(0)
  const focusEditor = ref(0)
  const articlesOpen = ref(true)
  let deleting = false
  const pointNotes = ref<[string, string][]>([])
  const listLoading = ref(false)
  const listError = ref('')
  let listRequest = 0
  let listPoint: string | null = null
  let listPending: Promise<void> | null = null

  function refreshPointNotes(pointId = selectedPointId.value, force = false): Promise<void> {
    if (!pointId || pointId !== selectedPointId.value) return Promise.resolve()
    if (!force && listPending && listPoint === pointId) return listPending
    if (listPoint !== pointId) pointNotes.value = []
    listPoint = pointId
    const request = ++listRequest
    listLoading.value = true
    listError.value = ''
    listPending = (async () => {
      try {
        const rows = await notesApi.listPointNotes(pointId)
        if (request === listRequest && selectedPointId.value === pointId) pointNotes.value = rows
      } catch {
        if (request === listRequest) listError.value = '笔记列表加载失败'
      } finally {
        if (request === listRequest) { listLoading.value = false; listPending = null }
      }
    })()
    return listPending
  }

  function savedInList(saved: Note, refresh: boolean) {
    pointNotes.value = [[saved.id, saved.title], ...pointNotes.value.filter(([id]) => id !== saved.id)]
    if (refresh || listLoading.value) void refreshPointNotes(saved.knowledge_point_id, true)
  }
  let noteRequest = 0
  const isLoadingSuggestions = ref(false)
  const errorMessage = ref<string | null>(null)
  const suggestionsError = ref<string | null>(null)
  const initialized = ref(false)

  let saveTimer: number | null = null
  let saveTask: Promise<void> | null = null
  let suggestionsRequest = 0

  // E05 崩溃草稿镜像：仅本机 localStorage 单槽，不写日志、不进备份 / 历史 / RAG（D9）
  const recoveryDraft = ref<{ title: string; content: string; ts: number } | null>(null)
  type Recovery = NewDraftMirror & { state: 'checking' | 'missing' | 'invalid' | 'error' | 'different', saved?: Note, legacy?: boolean }
  const pendingDrafts = ref<Recovery[]>([])
  let mirrorTimer: number | null = null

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
  function pointPath(id: string | null) {
    const path: KnowledgePoint[] = []
    const visited = new Set<string>()
    let current = pointById(id)

    while (current && !visited.has(current.id)) {
      visited.add(current.id)
      path.unshift(current)
      current = pointById(current.parent_id)
    }

    return path
  }
  const selectedPointPath = computed(() => pointPath(selectedPointId.value))
  function pathLabel(id: string) {
    const point = pointById(id)
    const course = courses.value.find(c => c.id === point?.course_id)
    return point ? [course?.name, ...pointPath(id).map(p => p.title)].filter(Boolean).join(' › ') : '知识点已失效'
  }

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
  async function initialize(force = false, pointId?: string, noteId?: string, catalogOnly = false): Promise<void> {
    if (initialized.value && !force) return

    initialized.value = true
    isLoading.value = true
    errorMessage.value = null

    try {
      await loadWorkspaceData()
      void scanPendingDrafts()

      // 课程 / 知识点可能在课程管理页被删除：丢弃已失效的选中状态，
      // 避免把草稿保存回已经删除的知识点。
      if (selectedPointId.value && !pointById(selectedPointId.value)) {
        clearSelection()
      }

      if (catalogOnly) return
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
      if (current) { await refreshPointNotes(); return }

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

  function beginSession(point: KnowledgePoint, saved: Note | null, id?: string) {
    sessionKey.value++
    defaultTitle = point.title
    firstRequest = null
    createId.value = saved ? null : id ?? crypto.randomUUID()
    if (selectedPointId.value !== point.id) suggestions.value = []
    selectedPointId.value = point.id
    retryTarget.value = null
    if (listPoint !== point.id) void refreshPointNotes(point.id)
    persistLastPointId(point.id)
    note.value = saved
    noteTags.value = []
    recoveryDraft.value = null
    draft.title = saved?.title ?? point.title
    draft.content = saved?.content ?? ''
    saveStatus.value = saved ? 'saved' : 'idle'
    lastSavedAt.value = saved ? new Date(saved.updated_at) : null
    errorMessage.value = null
    loadFailed.value = false
    isLoadingNote.value = false
    clearMirrorTimer()
  }

  function hasChanges() {
    const title = draft.title.trim()
    return !!note.value || !!firstRequest || !!draft.content.trim() ||
      (!!title && title !== (defaultTitle || selectedPoint.value?.title || '').trim())
  }

  function cancelOpen() {
    noteRequest++
    isLoadingNote.value = false
  }

  async function startIndependentNote(pointId: string): Promise<boolean> {
    if (deleting) return false
    const point = pointById(pointId)
    cancelOpen()
    const request = noteRequest
    if (!point || !(await flushSave()) || request !== noteRequest) return false
    focusTitle.value++
    if (selectedPointId.value === pointId && createId.value && !hasChanges()) return true
    beginSession(point, null)
    void loadSuggestions(pointId)
    return true
  }

  async function selectPoint(pointId: string, noteId?: string, force = false, clearMirror = false): Promise<boolean> {
    if (deleting) return false
    cancelOpen()
    const request = noteRequest
    if (!force && selectedPointId.value === pointId && !loadFailed.value &&
        (note.value || createId.value) && (!noteId || note.value?.id === noteId)) return true
    const point = pointById(pointId)
    if (!point || !await flushSave() || request !== noteRequest) return false
    isLoadingNote.value = true
    try {
      const existing = await notesApi.getNote(pointId, noteId)
      if (request !== noteRequest) return false
      if ((noteId && existing?.id !== noteId) || (existing && existing.knowledge_point_id !== pointId)) {
        throw new Error('笔记已失效，请刷新后重试')
      }
      beginSession(point, existing)
      const session = sessionKey.value
      if (existing && !listLoading.value && !pointNotes.value.some(([id]) => id === existing.id)) {
        void refreshPointNotes(pointId)
      }
      if (clearMirror) clearMirrorState()
      else detectRecoveryMirror()
      void loadSuggestions(pointId)
      if (existing) {
        try {
          const tags = await tagsApi.listNoteTags(existing.id)
          if (session === sessionKey.value && note.value?.id === existing.id) noteTags.value = tags
        } catch (error) {
          if (session === sessionKey.value) errorMessage.value = errorText(error)
        }
      }
      return session === sessionKey.value
    } catch (error) {
      if (request === noteRequest) {
        errorMessage.value = errorText(error)
        retryTarget.value = { pointId, noteId }
        loadFailed.value = !note.value && !createId.value
        if (pointId === selectedPointId.value) void refreshPointNotes()
      }
      return false
    } finally {
      if (request === noteRequest) isLoadingNote.value = false
    }
  }

  async function retryLoad() {
    const point = retryTarget.value?.pointId ?? selectedPointId.value
    return point ? selectPoint(point, retryTarget.value?.noteId ?? note.value?.id, true) : false
  }

  async function reloadSelectedNote(noteId?: string) {
    if (!selectedPointId.value) return false
    const ok = await selectPoint(selectedPointId.value, noteId, true, true)
    if (ok) void refreshPointNotes()
    return ok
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
    scheduleMirrorWrite()
  }

  // ---------- E05 崩溃草稿镜像（D9：本机单槽、静默容错、不写日志） ----------
  function clearMirrorTimer(): void {
    if (mirrorTimer !== null) {
      if (typeof window !== 'undefined' && typeof window.clearTimeout === 'function') {
        window.clearTimeout(mirrorTimer)
      } else {
        clearTimeout(mirrorTimer)
      }
      mirrorTimer = null
    }
  }

  function clearMirrorState(): void {
    clearMirrorTimer()
    if (createId.value) removeNewDraft(createId.value)
    const mirror = readDraftMirror()
    if (mirror && mirror.pointId === selectedPointId.value && mirror.noteId === (note.value?.id ?? null)) clearDraftMirror()
    recoveryDraft.value = null
  }

  function savedTitle(): string {
    return note.value ? note.value.title : (selectedPoint.value?.title ?? '')
  }

  function savedContent(): string {
    return note.value ? note.value.content : ''
  }

  function draftMatchesSaved(): boolean {
    return draft.title === savedTitle() && draft.content === savedContent()
  }

  function writeMirrorNow(): void {
    clearMirrorTimer()
    if (!selectedPointId.value || isLoadingNote.value || loadFailed.value) return
    if (createId.value) {
      if (hasChanges()) writeNewDraft(currentMirror(createId.value))
      else removeNewDraft(createId.value)
      return
    }
    if (draftMatchesSaved()) {
      clearMirrorState()
      return
    }
    writeDraftMirror({
      version: 1,
      pointId: selectedPointId.value,
      noteId: note.value?.id ?? null,
      title: draft.title,
      content: draft.content,
      ts: Date.now(),
    })
  }

  function currentMirror(id: string): NewDraftMirror {
    return { version: 2, kind: 'new', createId: id, pointId: selectedPointId.value!,
      title: draft.title.trim() || defaultTitle, content: draft.content, ts: Date.now() }
  }

  function discardPending(item: Recovery) {
    if (item.legacy) {
      const mirror = readDraftMirror()
      if (mirror?.noteId === null && mirror.ts === item.ts && mirror.pointId === item.pointId) clearDraftMirror()
    } else removeNewDraft(item.createId)
    pendingDrafts.value = pendingDrafts.value.filter(d => d.createId !== item.createId)
  }

  async function checkPending(item: Recovery) {
    item.state = 'checking'
    try {
      const result = await notesApi.checkNoteCreation(item.pointId, item.createId)
      if (!pendingDrafts.value.includes(item)) return
      if (result.status !== 'saved') { item.state = result.status; return }
      if (result.note.title === item.title && result.note.content === item.content) {
        discardPending(item)
      } else {
        item.saved = result.note
        item.state = 'different'
      }
    } catch { item.state = 'error' }
  }

  async function scanPendingDrafts() {
    const items: Recovery[] = readNewDrafts().filter(d => d.createId !== createId.value)
      .map(d => ({ ...d, state: 'checking' }))
    const legacy = readDraftMirror()
    if (legacy?.noteId === null) {
      const converted: NewDraftMirror = { version: 2, kind: 'new', createId: crypto.randomUUID(),
        pointId: legacy.pointId, title: legacy.title, content: legacy.content, ts: legacy.ts }
      const migrated = writeNewDraft(converted)
      if (migrated) clearDraftMirror()
      items.push({ ...converted, legacy: !migrated, state: 'checking' })
    }
    pendingDrafts.value = items
    await Promise.all(pendingDrafts.value.map(checkPending))
  }

  async function recoverPending(item: Recovery, copyTo?: string) {
    if (!pendingDrafts.value.includes(item) || ['error','checking'].includes(item.state)) return false
    const point = pointById(copyTo ?? item.pointId)
    if (!point || (!copyTo && item.state !== 'missing')) return false
    const active = createId.value === item.createId
    if (!copyTo) {
      await checkPending(item)
      if (item.state !== 'missing' || !pendingDrafts.value.includes(item)) return false
    }
    if (!active && !await flushSave()) return false
    if (!pendingDrafts.value.includes(item)) return false
    const source = active ? currentMirror(item.createId) : item
    noteRequest++
    beginSession(point, null, copyTo ? undefined : item.createId)
    draft.title = source.title
    draft.content = source.content
    if (writeNewDraft(currentMirror(createId.value!)) && (copyTo || item.legacy)) discardPending(item)
    else pendingDrafts.value = pendingDrafts.value.filter(d => d.createId !== item.createId)
    markDirty()
    void loadSuggestions(point.id)
    return true
  }

  function scheduleMirrorWrite(): void {
    if (!selectedPointId.value || isLoadingNote.value || loadFailed.value) return
    // 节流：已有窗口内的待写定时器时沿用，到点写入最新草稿
    if (mirrorTimer !== null) return
    if (typeof window !== 'undefined' && typeof window.setTimeout === 'function') {
      mirrorTimer = window.setTimeout(writeMirrorNow, MIRROR_WRITE_DELAY)
    }
  }

  function detectRecoveryMirror(): void {
    recoveryDraft.value = null
    const mirror = readDraftMirror()
    if (
      !mirror ||
      mirror.pointId !== selectedPointId.value ||
      mirror.noteId !== (note.value?.id ?? null)
    ) {
      return
    }
    if (mirror.title === draft.title && mirror.content === draft.content) {
      clearDraftMirror()
      return
    }
    recoveryDraft.value = { title: mirror.title, content: mirror.content, ts: mirror.ts }
  }

  function restoreRecoveryDraft(): void {
    const recovery = recoveryDraft.value
    if (!recovery) return
    // 先清横幅与镜像，再走正常 markDirty 草稿流进入 800ms 自动保存
    clearMirrorState()
    draft.title = recovery.title
    draft.content = recovery.content
    markDirty()
  }

  function discardRecoveryDraft(): void {
    clearMirrorState()
  }

  // 用户在横幅展示期间未点击「恢复」而是直接继续编辑（含直接改草稿并置脏），隐藏横幅并清旧镜像
  watch(
    saveStatus,
    (status) => {
      if (status === 'dirty' && recoveryDraft.value) clearMirrorState()
    },
    { flush: 'sync' },
  )

  function onPageHideMirror(): void {
    if (!draftMatchesSaved()) writeMirrorNow()
  }

  function onVisibilityChangeMirror(): void {
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
      if (!draftMatchesSaved()) writeMirrorNow()
    }
  }

  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('pagehide', onPageHideMirror)
  }
  if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
    document.addEventListener('visibilitychange', onVisibilityChangeMirror)
  }
  onScopeDispose(() => {
    clearMirrorTimer()
    if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
      window.removeEventListener('pagehide', onPageHideMirror)
    }
    if (typeof document !== 'undefined' && typeof document.removeEventListener === 'function') {
      document.removeEventListener('visibilitychange', onVisibilityChangeMirror)
    }
  })

  function scheduleSave(): void {
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
    }

    saveTimer = window.setTimeout(() => {
      saveTimer = null
      void saveNow()
    }, SAVE_DELAY)
  }

  function cancelAutoSave() {
    if (saveTimer !== null) window.clearTimeout(saveTimer)
    saveTimer = null
  }

  async function saveNow(options: { force?: boolean } = {}): Promise<void> {
    const pointId = selectedPointId.value
    const session = sessionKey.value
    if (!pointId || loadFailed.value || isLoadingNote.value) return
    cancelAutoSave()
    while (saveTask) {
      await saveTask
      if (session !== sessionKey.value || saveStatus.value === 'error') return
    }
    if (saveStatus.value !== 'dirty' && saveStatus.value !== 'error' && !options.force) return
    if (!options.force && !hasChanges()) {
      saveStatus.value = 'idle'
      clearMirrorState()
      return
    }

    const id = note.value?.id
    const input = {
      knowledgePointId: pointId,
      title: draft.title.trim() || defaultTitle || selectedPoint.value?.title || '',
      content: draft.content,
    }
    if (!id && !firstRequest) {
      createId.value ??= crypto.randomUUID()
      firstRequest = { ...input, createId: createId.value }
    }
    const request = firstRequest
    if (request) writeMirrorNow()
    saveStatus.value = 'saving'
    const task = (async () => {
      try {
        const saved = request
          ? await notesApi.createIndependentNote(request)
          : await notesApi.saveNote({ ...input, noteId: id! })
        if (sessionKey.value !== session || selectedPointId.value !== pointId) return
        if (saved.knowledge_point_id !== pointId || saved.id !== (request?.createId ?? id)) {
          throw new Error('保存回执与当前笔记不匹配，请重试')
        }
        const renamed = note.value?.title !== saved.title
        note.value = saved
        savedInList(saved, renamed)
        firstRequest = null
        createId.value = null
        lastSavedAt.value = new Date(saved.updated_at)
        errorMessage.value = null
        useMasteryStore().invalidate()
        const submitted = request ?? input
        const currentTitle = draft.title.trim() || defaultTitle || selectedPoint.value?.title
        if (draft.content === submitted.content && currentTitle === submitted.title) {
          draft.title = saved.title
          saveStatus.value = 'saved'
          clearMirrorState()
          if (request) removeNewDraft(request.createId)
        } else {
          if (request && writeDraftMirror({ version: 1, noteId: saved.id, pointId,
            title: draft.title, content: draft.content, ts: Date.now() })) removeNewDraft(request.createId)
          saveStatus.value = 'dirty'
          scheduleSave()
        }
      } catch (error) {
        if (sessionKey.value === session && selectedPointId.value === pointId) {
          const message = errorText(error)
          if (request && message.includes('NOTE_CREATE_ROLLED_BACK:')) firstRequest = null
          saveStatus.value = 'error'
          errorMessage.value = message
          if (request && message.includes('NOTE_CREATE_CONFLICT:')) {
            pendingDrafts.value = [{ ...currentMirror(request.createId), state: 'checking' },
              ...pendingDrafts.value.filter(d => d.createId !== request.createId)]
            void checkPending(pendingDrafts.value[0])
          }
        }
      }
    })()
    saveTask = task.finally(() => { saveTask = null })
    await saveTask
  }

  async function flushSave(): Promise<boolean> {
    const session = sessionKey.value
    do {
      cancelAutoSave()
      if (saveTask) await saveTask
      else if (saveStatus.value === 'dirty' || saveStatus.value === 'error') {
        if (loadFailed.value || isLoadingNote.value) return false
        await saveNow()
      }
      if (session !== sessionKey.value || saveStatus.value === 'error') return false
    } while (saveTask || saveStatus.value === 'dirty')
    return true
  }

  /** 应用后端已恢复的历史版本：覆盖笔记与草稿，清除脏状态 */
  function applyRestoredNote(restored: Note): void {
    if (note.value?.id !== restored.id) return
    clearMirrorState()
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer)
      saveTimer = null
    }
    note.value = restored
    savedInList(restored, true)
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

  /** 清空当前编辑器状态（选中的知识点被删除时使用） */
  function clearSelection(): void {
    sessionKey.value++
    firstRequest = null
    createId.value = null
    clearMirrorState()
    noteRequest += 1
    isLoadingNote.value = false
    loadFailed.value = false
    listRequest++
    listPoint = null
    listPending = null
    pointNotes.value = []
    listError.value = ''
    listLoading.value = false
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

    if (deleting) return
    deleting = true
    const point = selectedPoint.value!
    const rows = pointNotes.value
    const at = rows.findIndex(([id]) => id === target.id)
    const next = rows[at + 1] ?? rows[at - 1]
    cancelOpen()
    try {
      if (!await flushSave()) throw new Error('保存失败，请重试')
      isLoadingNote.value = true
      await notesApi.deleteNote(target.id)
      clearMirrorState()
      pointNotes.value = rows.filter(([id]) => id !== target.id)
      useMasteryStore().invalidate()
    } finally {
      isLoadingNote.value = false
      deleting = false
    }
    // 已删除的 ID 不能再用于写入。下一篇读取失败时只提供读取重试。
    note.value = null
    noteTags.value = []
    draft.title = point.title
    draft.content = ''
    lastSavedAt.value = null
    saveStatus.value = 'idle'
    if (next || listError.value || listLoading.value) {
      await selectPoint(point.id, next?.[0], true)
    } else beginSession(point, null)
    void refreshPointNotes(point.id, true)
  }

  /** 在笔记页新建课程后同步目录（课程表单由课程管理模块统一提供） */
  function addCourse(course: Course): void {
    if (courses.value.some((item) => item.id === course.id)) return
    courses.value = [...courses.value, course]
  }

  async function createKnowledgePoint(
    input: CreateKnowledgePointInput,
  ): Promise<KnowledgePoint> {
    if (!await flushSave()) throw new Error('当前笔记保存失败，请重试')
    const point = await notesApi.createKnowledgePoint(input)
    knowledgePoints.value = [...knowledgePoints.value, point]
    await startIndependentNote(point.id)
    return point
  }

  async function addTagToNote(name: string): Promise<void> {
    const trimmed = name.trim()
    if (!trimmed || !selectedPointId.value || loadFailed.value || isLoadingNote.value) return

    const session = sessionKey.value
    const saved = await flushSave()
    if (!saved || session !== sessionKey.value) {
      throw new Error('当前笔记保存失败，请稍后重试')
    }

    // 还没有笔记时先创建一条，避免标签无所依附
    if (!note.value) {
      saveStatus.value = 'dirty'
      await saveNow({ force: true })
    }
    if (!note.value || session !== sessionKey.value) throw new Error('当前笔记尚未保存')
    const noteId = note.value.id
    const tag = await tagsApi.create(trimmed)
    await tagsApi.attachToNote(noteId, tag.id)

    const tags = await tagsApi.listNoteTags(noteId)
    if (note.value?.id === noteId) noteTags.value = tags
    allTags.value = await tagsApi.list()
  }

  async function removeTagFromNote(tag: Tag): Promise<void> {
    if (!note.value) return

    const noteId = note.value.id
    await tagsApi.detachFromNote(noteId, tag.id)
    if (note.value?.id !== noteId) return
    noteTags.value = noteTags.value.filter((item) => item.id !== tag.id)
  }

  function dismissError(): void {
    errorMessage.value = null
  }

  return {
    focusTitle, focusEditor, articlesOpen,
    pointNotes, listLoading, listError, refreshPointNotes, retryTarget, cancelOpen,
    pendingDrafts, scanPendingDrafts, checkPending, recoverPending, discardPending,
    sessionKey, revision, createId, startIndependentNote,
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
    selectedPointPath, pathLabel,
    selectedCourse,
    note,
    draft,
    characterCount,
    recoveryDraft,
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
    restoreRecoveryDraft,
    discardRecoveryDraft,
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
