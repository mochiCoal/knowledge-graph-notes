// @vitest-environment web-node
import { h } from 'vue'
import { it, expect, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useNotesStore } from '@/stores/notes'
import { createFakeNode, renderer, textOf, tap, findButton, flush } from '@/test/webNodeRenderer'
import { workspacePoints } from '@/test/workspaceFixtures'
import NewNoteDialog from '../NewNoteDialog.vue'

vi.mock('@/components/common/BaseModal.vue', () => ({ default: {
  setup(_:unknown, {slots}:any) { return () => h('div',[slots.default(),slots.footer()]) },
} }))

it.each([0,1,2])('新建路径（无课程、空课程、已有知识点）%i', async stage => {
  setActivePinia(createPinia())
  const notes = useNotesStore()
  if (stage) notes.courses = [{id:'course', name:'数据结构', description:'',created_at:'',updated_at:'',knowledge_point_count:0,note_count:0}]
  if (stage === 2) {
    notes.knowledgePoints = workspacePoints
    notes.selectedPointId = 'P'
  }
  const start = vi.spyOn(notes,'startIndependentNote').mockResolvedValue(true)
  const course = vi.fn(), point = vi.fn(), close = vi.fn()
  const root = createFakeNode('root')
  const app = renderer.createApp(NewNoteDialog,{open:true,onPoint:point,onCourse:course,onClose:close})
  app.mount(root)
  if (stage === 2) expect(textOf(root)).toContain('数据结构 › 查找 › 二分查找')
  tap(findButton(root,['先创建课程','新建知识点并写笔记','开始写笔记'][stage]))
  await flush()
  if (stage === 0) expect(course).toHaveBeenCalledOnce()
  if (stage === 1) expect(point).toHaveBeenCalledWith('course')
  if (stage === 2) expect(start).toHaveBeenCalledWith('P')
  else expect(start).not.toHaveBeenCalled()
  app.unmount()
})
