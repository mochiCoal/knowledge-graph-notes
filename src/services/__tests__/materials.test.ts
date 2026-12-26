import { describe, expect, it, vi, beforeEach } from 'vitest'
import { materials, type Material } from '../materials'
import { safeMarkdown, preview } from '@/utils/materialPreview'

const invoke = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke }))
const sample = { id: 'temp', size: 4, kind: 'md' } as Material

describe('课程资料', () => {
  beforeEach(() => {
    invoke.mockReset()
  })
  it('按实际读取的字节数推进，并保留临时文件身份', async () => {
    invoke
      .mockResolvedValueOnce(new Uint8Array([1, 2, 3]).buffer)
      .mockResolvedValueOnce(new Uint8Array([4]).buffer)
    const data = await materials.read(sample, true, new AbortController().signal)
    expect([...data]).toEqual([1, 2, 3, 4])
    expect(invoke).toHaveBeenLastCalledWith('read_material', {
      id: 'temp',
      temporary: true,
      offset: 3,
    })
  })
  it('不为截断的原件补零', async () => {
    invoke.mockResolvedValue(new ArrayBuffer(0))
    await expect(materials.read(sample, false, new AbortController().signal)).rejects.toThrow(
      '不完整',
    )
  })
  it('切换资料后不再读取上一份文件', async () => {
    const ctrl = new AbortController()
    invoke.mockImplementation(async () => {
      ctrl.abort()
      return new Uint8Array([0]).buffer
    })
    await expect(preview(sample, true, ctrl.signal)).rejects.toThrow()
    expect(invoke).toHaveBeenCalledTimes(1)
  })
  it('资料预览保留制卡标记并阻止外部资源加载', () => {
    const html = safeMarkdown(
      '# 标题\n\n重点 #card\n\n![外部](https://example.invalid/a.png)\n\n<img src=x>\n\n[链接](file:///a)',
    )
    expect(html).toContain('#card')
    expect(html).toContain('<h1>标题</h1>')
    expect(html).not.toMatch(/<img|<a href|<script/)
  })
  it('大于 100 MB 的文件不分配预览缓冲区', async () => {
    await expect(
      materials.read({ ...sample, size: 104857601 }, false, new AbortController().signal),
    ).rejects.toThrow('大小异常')
    expect(invoke).not.toHaveBeenCalled()
  })
  it('阅读进度、书签、索引、草稿与转换组件调用对应命令', async () => {
    await materials.converterStatus()
    expect(invoke).toHaveBeenLastCalledWith('office_converter_status', undefined)
    await materials.readingState('m1')
    expect(invoke).toHaveBeenLastCalledWith('get_material_reading_state', { id: 'm1' })
    await materials.saveProgress('m1', 'page:2', 1.25)
    expect(invoke).toHaveBeenLastCalledWith('save_material_progress', {
      id: 'm1',
      locator: 'page:2',
      zoom: 1.25,
    })
    await materials.addBookmark('m1', '重点', 'page:2')
    expect(invoke).toHaveBeenLastCalledWith('add_material_bookmark', {
      id: 'm1',
      title: '重点',
      locator: 'page:2',
    })
    await materials.deleteBookmark('b1')
    expect(invoke).toHaveBeenLastCalledWith('delete_material_bookmark', { bookmarkId: 'b1' })
    await materials.indexSections('m1', [{ locator: 'page:1', title: '首页', content: '正文' }])
    expect(invoke).toHaveBeenLastCalledWith('index_material_sections', {
      id: 'm1',
      sections: [{ locator: 'page:1', title: '首页', content: '正文' }],
    })
    await materials.clearSections('m1')
    expect(invoke).toHaveBeenLastCalledWith('clear_material_sections', { id: 'm1' })
    await materials.noteDraft('m1')
    expect(invoke).toHaveBeenLastCalledWith('get_material_note_draft', { id: 'm1' })
    await materials.saveNoteDraft('m1', '笔记')
    expect(invoke).toHaveBeenLastCalledWith('save_material_note_draft', {
      id: 'm1',
      content: '笔记',
    })
  })
  it('资料关联、标签、摘录与来源解析命令映射参数', async () => {
    await materials.links('m1')
    expect(invoke).toHaveBeenLastCalledWith('get_material_links', { materialId: 'm1' })
    await materials.addLink('m1', 'p1', 'page:2', 'page:4')
    expect(invoke).toHaveBeenLastCalledWith('add_material_link', {
      materialId: 'm1',
      knowledgePointId: 'p1',
      locator: 'page:2',
      endLocator: 'page:4',
    })
    await materials.removeLink('m1', 'p1')
    expect(invoke).toHaveBeenLastCalledWith('remove_material_link', {
      materialId: 'm1',
      knowledgePointId: 'p1',
    })
    await materials.pointMaterials('p1')
    expect(invoke).toHaveBeenLastCalledWith('list_point_materials', { knowledgePointId: 'p1' })
    await materials.moveImpact('m1', 'c2')
    expect(invoke).toHaveBeenLastCalledWith('get_material_move_impact', {
      materialId: 'm1',
      targetCourseId: 'c2',
    })
    await materials.pointMoveImpact('p1', 'c2')
    expect(invoke).toHaveBeenLastCalledWith('get_knowledge_point_move_impact', {
      knowledgePointId: 'p1',
      targetCourseId: 'c2',
    })
    await materials.tags('m1')
    expect(invoke).toHaveBeenLastCalledWith('get_material_tags', { materialId: 'm1' })
    await materials.attachTag('m1', 't1')
    expect(invoke).toHaveBeenLastCalledWith('attach_material_tag', {
      materialId: 'm1',
      tagId: 't1',
    })
    await materials.detachTag('m1', 't1')
    expect(invoke).toHaveBeenLastCalledWith('detach_material_tag', {
      materialId: 'm1',
      tagId: 't1',
    })
    await materials.excerpts('m1')
    expect(invoke).toHaveBeenLastCalledWith('list_material_excerpts', { materialId: 'm1' })
    await materials.addExcerpt({
      material_id: 'm1',
      knowledge_point_id: 'p1',
      locator: 'page:2',
      end_locator: 'page:3',
      chapter: '第一章',
      quote: '重点内容',
      note: '备注',
    })
    expect(invoke).toHaveBeenLastCalledWith('add_material_excerpt', {
      input: {
        material_id: 'm1',
        knowledge_point_id: 'p1',
        locator: 'page:2',
        end_locator: 'page:3',
        chapter: '第一章',
        quote: '重点内容',
        note: '备注',
      },
    })
    await materials.removeExcerpt('e1')
    expect(invoke).toHaveBeenLastCalledWith('remove_material_excerpt', { excerptId: 'e1' })
    await materials.resolveReference('material://m1#page:2')
    expect(invoke).toHaveBeenLastCalledWith('resolve_material_reference', {
      reference: 'material://m1#page:2',
    })
  })
})
