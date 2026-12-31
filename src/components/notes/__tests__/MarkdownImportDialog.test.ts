// @vitest-environment web-node
import { h, ref } from 'vue'
import { expect, vi, it } from 'vitest'
import { allNodes, createFakeNode, renderer, textOf, tap, findButton, flush } from '@/test/webNodeRenderer'
import { workspaceNote, workspacePoints } from '@/test/workspaceFixtures'
import { newWriteIntent, writePreview } from '@/services/noteWrite'
import MarkdownImportDialog from '../MarkdownImportDialog.vue'

const api = vi.hoisted(() => ({ getNote:vi.fn(), saveNote:vi.fn(), createIndependentNote:vi.fn(),
  listKnowledgePoints: async () => workspacePoints, listPointNotes:vi.fn() }))
vi.mock('@/services/notes', () => ({ notesApi:api }))
vi.mock('@/services/courses', () => ({ coursesApi: { list:async () => [{ id:'course',name:'数据结构' }] } }))
vi.mock('@/services/markdownFiles', () => ({ pickMarkdownFile:async () => 'a.md',
  readMarkdownFile:async () => ({title:'导入',content:'正文',file_name:'a.md'}) }))
vi.mock('@/components/common/BaseModal.vue', () => ({ default: {
  setup(_:unknown, {slots}:any) { return () => h('div',[slots.default(),slots.footer()]) },
} }))

it('默认独立创建，连按确认仅一次且以返回 ID 打开', async () => {
  const open = ref(false)
  const imported = vi.fn()
  api.createIndependentNote.mockResolvedValueOnce(workspaceNote('C'))
  const root = createFakeNode('root')
  const app = renderer.createApp({ render: () => h(MarkdownImportDialog,{open:open.value,defaultPointId:'P',onImported:imported}) })
  app.mount(root)
  open.value = true
  await flush()
  tap(findButton(root,'选择文件'))
  await flush()
  expect(textOf(root)).toContain('新建独立笔记')
  const btn = findButton(root,'导入笔记')
  tap(btn)
  tap(btn)
  await flush()
  expect(api.createIndependentNote).toHaveBeenCalledTimes(1)
  expect(api.saveNote).not.toHaveBeenCalled()
  expect(imported).toHaveBeenCalledWith('P',expect.any(String),'C')
  app.unmount()
})

it('覆盖指定 A 须二次确认，改选知识点撤销授权', async () => {
  const open = ref(false)
  const a = workspaceNote('A','旧文')
  api.getNote.mockResolvedValue(a)
  api.saveNote.mockReset().mockResolvedValue(a)
  api.listPointNotes.mockResolvedValue([['B','同名'],['A','同名']])
  const root = createFakeNode('root')
  const app = renderer.createApp({ render: () => h(MarkdownImportDialog,{open:open.value,defaultPointId:'P'}) })
  app.mount(root)
  open.value = true
  await flush()
  tap(findButton(root,'选择文件'))
  await flush()
  async function choose(index:number,value:string) {
    const select = allNodes(root).filter(n => n.type === 'select')[index]
    expect(select.props.class).toContain('filter-select')
    expect(select.options.some(opt => opt.value === value)).toBe(true)
    select.value = value
    ;(select.props.onChange as (event: unknown) => void)({ target: select })
    await flush()
  }
  await choose(2,'overwrite')
  expect(textOf(root)).toContain('请选择要覆盖的笔记')
  await choose(2,'create')
  expect(textOf(root)).not.toContain('请选择要覆盖的笔记')
  await choose(2,'overwrite')
  expect(textOf(root)).toContain('同名 · A')
  await choose(3,'A')
  const submit = findButton(root,'导入笔记')
  expect(submit.props.disabled).toBe(true)
  async function accept() {
    const checkbox = allNodes(root).find(n=>n.props.type === 'checkbox')!
    checkbox.checked = true
    for (const handler of checkbox.listeners.change) handler({target:checkbox})
    await flush()
  }
  await accept()
  expect(submit.props.disabled).toBe(false)
  await choose(1,'Q')
  expect(submit.props.disabled).toBe(true)
  expect(allNodes(root).some(n=>n.props.type === 'checkbox')).toBe(false)
  await choose(1,'P')
  await choose(3,'A')
  await accept()
  tap(submit)
  await flush()
  expect(api.saveNote).toHaveBeenCalledWith(expect.objectContaining({noteId:'A',saveReason:'import'}))
  app.unmount()
  api.saveNote.mockClear()
})

it('覆盖和追加只写所选版本，版本不一致、消失和读取失败均拒绝', async () => {
  const a = workspaceNote('A','旧文  \n')
  const input = { knowledgePointId:'P',title:a.title,content:'新文' }
  api.getNote.mockResolvedValue(a)
  await writePreview(input,a,false)
  expect(api.saveNote).toHaveBeenCalledWith(expect.objectContaining({noteId:'A',saveReason:'import',expected:expect.objectContaining({content:a.content})}))
  await writePreview({...input,content:a.content+'来源'},a,true)
  expect(api.saveNote).toHaveBeenLastCalledWith(expect.objectContaining({noteId:'A',content:a.content+'来源',expected:expect.objectContaining({append:true})}))
  for (const note of [null,workspaceNote('B'),{...a,content:'变化'},{...a,updated_at:'变化'}]) {
    api.getNote.mockResolvedValueOnce(note)
    await expect(writePreview(input,a,false)).rejects.toThrow()
  }
  api.getNote.mockRejectedValueOnce(new Error('读取失败'))
  await expect(writePreview(input,a,false)).rejects.toThrow()
  expect(api.saveNote).toHaveBeenCalledTimes(2)
})

it('创建结果不明时重复确认只重发同一 ID', async () => {
  const create = newWriteIntent()
  api.createIndependentNote.mockReset().mockRejectedValueOnce('未知').mockResolvedValueOnce(workspaceNote('C'))
  const input = {knowledgePointId:'P',title:'导入',content:'内容'}
  await expect(create(input)).rejects.toBe('未知')
  await expect(create({...input,content:'其他'})).rejects.toThrow()
  await create(input)
  expect(api.createIndependentNote.mock.calls[0]).toEqual(api.createIndependentNote.mock.calls[1])
})
