import { invokeCommand as call } from './tauri'
import { open, save } from '@tauri-apps/plugin-dialog'

export interface Material {
  id: string
  name: string
  original: string
  original_only: boolean
  missing: boolean
  size: number
  kind: string
  digest: string
  course_id: string | null
  course_name: string | null
  created_at: string
  expire_at: string | null
}

export interface OfficeConverterStatus {
  available: boolean
  name: string
  path: string
  version: string
}

export interface MaterialSection {
  locator: string
  title: string
  content: string
}

export interface MaterialProgress {
  material_id: string
  locator: string
  zoom: number
  updated_at: string
}

export interface MaterialBookmark {
  id: string
  material_id: string
  title: string
  locator: string
  created_at: string
}

export interface MaterialReadingState {
  progress: MaterialProgress | null
  bookmarks: MaterialBookmark[]
  indexed: boolean
  section_count: number
  parse_version: number
}

export interface MaterialNoteDraft {
  content: string
  updated_at: string
}

export interface MaterialPointLink {
  material_id: string
  knowledge_point_id: string
  knowledge_point_title: string
  course_id: string
  locator: string | null
  end_locator: string | null
  created_at: string
}

export interface PointMaterialLink {
  material_id: string
  material_name: string
  kind: string
  course_id: string
  locator: string | null
  end_locator: string | null
  created_at: string
}

export interface MaterialMoveImpact {
  material_id: string
  target_course_id: string
  target_course_name: string
  links: MaterialPointLink[]
}

export interface PointMoveImpact {
  knowledge_point_id: string
  target_course_id: string
  target_course_name: string
  links: PointMaterialLink[]
}

export interface MaterialTag {
  id: string
  name: string
}

export interface MaterialExcerpt {
  id: string
  material_id: string
  knowledge_point_id: string | null
  locator: string
  end_locator: string | null
  chapter: string
  quote: string
  note: string
  created_at: string
  updated_at: string
  material_name: string
  kind: string
}

export interface MaterialExcerptInput {
  material_id: string
  knowledge_point_id?: string | null
  locator: string
  end_locator?: string | null
  chapter?: string
  quote: string
  note?: string
}

export interface ReferenceResolution {
  status: 'ok' | 'missing' | 'trashed' | 'invalid'
  reason: string
  material_id: string | null
  material_name: string | null
  kind: string | null
  course_id: string | null
  course_name: string | null
  locator: string | null
  locator_label: string
  href: string | null
}

export const kinds = ['pdf', 'pptx', 'docx', 'md', 'txt']
export const legacyKinds = ['doc', 'ppt']
export const bytes = (n: number) =>
  n < 1024
    ? n + ' B'
    : n < 1048576
      ? (n / 1024).toFixed(1) + ' KB'
      : (n / 1048576).toFixed(1) + ' MB'
export const message = (e: unknown) => (e instanceof Error ? e.message : String(e))

export const materials = {
  list: (deleted = false) => call<Material[]>('list_materials', { deleted }),
  prepare: (path: string) => call<Material>('prepare_material_import', { path }),
  cancel: (id: string) => call<void>('cancel_material_import', { id }),
  commit: (input: {
    id: string
    target: string | null
    course: string
    description: string
    name: string
    keep: boolean
    original_only: boolean
  }) => call<string>('commit_material_import', { input }),
  manage: (id: string, action: string, value = '') =>
    call<void>('manage_material', { id, action, value }),
  policy: (allow?: boolean) => call<[boolean, number]>('material_cloud_policy', { allow }),
  converterStatus: () => call<OfficeConverterStatus>('office_converter_status'),
  readingState: (id: string) => call<MaterialReadingState>('get_material_reading_state', { id }),
  saveProgress: (id: string, locator: string, zoom: number) =>
    call<void>('save_material_progress', { id, locator, zoom }),
  addBookmark: (id: string, title: string, locator: string) =>
    call<MaterialBookmark>('add_material_bookmark', { id, title, locator }),
  deleteBookmark: (bookmarkId: string) =>
    call<void>('delete_material_bookmark', { bookmarkId }),
  indexSections: (id: string, sections: MaterialSection[], report?: { digest: string; total: number; visited: number }) =>
    call<number>('index_material_sections', { id, sections, ...(report ? { report } : {}) }),
  clearSections: (id: string) => call<void>('clear_material_sections', { id }),
  noteDraft: (id: string) => call<MaterialNoteDraft | null>('get_material_note_draft', { id }),
  saveNoteDraft: (id: string, content: string) =>
    call<string>('save_material_note_draft', { id, content }),
  links: (materialId: string) =>
    call<MaterialPointLink[]>('get_material_links', { materialId }),
  addLink: (
    materialId: string,
    knowledgePointId: string,
    locator: string | null = null,
    endLocator: string | null = null,
  ) =>
    call<MaterialPointLink>('add_material_link', {
      materialId,
      knowledgePointId,
      locator,
      endLocator,
    }),
  removeLink: (materialId: string, knowledgePointId: string) =>
    call<void>('remove_material_link', { materialId, knowledgePointId }),
  pointMaterials: (knowledgePointId: string) =>
    call<PointMaterialLink[]>('list_point_materials', { knowledgePointId }),
  moveImpact: (materialId: string, targetCourseId: string) =>
    call<MaterialMoveImpact>('get_material_move_impact', { materialId, targetCourseId }),
  pointMoveImpact: (knowledgePointId: string, targetCourseId: string) =>
    call<PointMoveImpact>('get_knowledge_point_move_impact', {
      knowledgePointId,
      targetCourseId,
    }),
  tags: (materialId: string) => call<MaterialTag[]>('get_material_tags', { materialId }),
  attachTag: (materialId: string, tagId: string) =>
    call<void>('attach_material_tag', { materialId, tagId }),
  detachTag: (materialId: string, tagId: string) =>
    call<void>('detach_material_tag', { materialId, tagId }),
  excerpts: (materialId: string) =>
    call<MaterialExcerpt[]>('list_material_excerpts', { materialId }),
  addExcerpt: (input: MaterialExcerptInput) =>
    call<MaterialExcerpt>('add_material_excerpt', { input }),
  removeExcerpt: (excerptId: string) =>
    call<void>('remove_material_excerpt', { excerptId }),
  resolveReference: (reference: string) =>
    call<ReferenceResolution>('resolve_material_reference', { reference }),
  async export(item: Material) {
    const name = item.name.toLowerCase().endsWith('.' + item.kind)
      ? item.name
      : item.name + '.' + item.kind
    const path = await save({
      title: '导出资料原件',
      defaultPath: name,
      filters: [{ name: item.kind.toUpperCase(), extensions: [item.kind] }],
    })
    if (path) await this.manage(item.id, 'export', path)
  },
  async repair(item: Material) {
    const path = await open({
      title: '选择内容相同的原件',
      multiple: false,
      filters: [{ name: item.kind, extensions: [item.kind] }],
    })
    if (path) await this.manage(item.id, 'repair', path)
  },
  async read(item: Material, temporary: boolean, signal: AbortSignal) {
    if (item.size <= 0 || item.size > 100 * 1024 * 1024) throw Error('文件大小异常')
    const data = new Uint8Array(item.size)
    for (let offset = 0; offset < item.size;) {
      signal.throwIfAborted()
      const chunk = await call<ArrayBuffer>('read_material', { id: item.id, temporary, offset })
      if (!chunk.byteLength) throw Error('原件不完整，请重新关联')
      data.set(new Uint8Array(chunk), offset)
      offset += chunk.byteLength
    }
    signal.throwIfAborted()
    return data
  },
}
export async function materialDeleteSummary(id: string) {
  const group = (await materials.list()).filter((m) => m.course_id === id)
  return group.length
    ? '另有 ' +
        group.length +
        ' 份课程资料（' +
        bytes(group.reduce((n, m) => n + m.size, 0)) +
        '）将随课程移入回收站。'
    : ''
}
