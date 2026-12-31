// @vitest-environment web-node
import { h } from 'vue'
import { it, expect, vi } from 'vitest'
import { createFakeNode, renderer, tap, findButton, flush, textOf } from '@/test/webNodeRenderer'
import NoteTemplateDialog from '../NoteTemplateDialog.vue'
vi.mock('@/components/common/BaseModal.vue', () => ({ default: {
  setup(_: unknown, {slots}:any) { return () => h('div',[slots.default(),slots.footer()]) },
} }))
it('切换预览与取消不写入，仅确认发出模板 ID', async () => {
  const root = createFakeNode('root')
  const onApply = vi.fn(), onClose = vi.fn()
  const app = renderer.createApp(NoteTemplateDialog, {separate:false,onApply,onClose})
  app.mount(root)
  tap(findButton(root,'错题复盘'))
  await flush()
  expect(textOf(root)).toContain('## 原题\n\n## 错误原因')
  tap(findButton(root,'取消'))
  expect(onClose).toHaveBeenCalledOnce()
  expect(onApply).not.toHaveBeenCalled()
  tap(findButton(root,'使用此模板'))
  expect(onApply).toHaveBeenCalledWith('mistake')
  app.unmount()
})
