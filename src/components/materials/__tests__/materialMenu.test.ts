import { describe, expect, it } from 'vitest'
import { materialActions, menuPlacement } from '../materialMenu'
import { buildAssistantMaterialsRoute, parseAssistantRouteQuery } from '@/utils/assistant'

it('文件和整课快捷入口只传稳定 ID，不把单份扩大为整课', () => {
  expect(materialActions.find(a => a.value === 'study')?.label).toBe('在学习助手中提问')
  const single = buildAssistantMaterialsRoute('c', 'm')
  expect(single).toEqual({ path: '/assistant', query: { source: 'materials', course: 'c', material: 'm' } })
  expect(parseAssistantRouteQuery(single.query).materials).toEqual({ course: 'c', material: 'm' })
  expect(buildAssistantMaterialsRoute('c').query).toEqual({ source: 'materials', course: 'c' })
  expect(parseAssistantRouteQuery(buildAssistantMaterialsRoute(null,'m').query).materials?.invalid).toBe(true)
})

describe('资料库更多菜单定位', () => {
  it('下方能容纳菜单时优先向下展开，并与按钮右侧对齐', () => {
    const anchor = { top: 190, bottom: 226, right: 890 }
    const { top, left } = menuPlacement(anchor, 224, 417, 960, 760)
    expect(top).toBe(anchor.bottom + 6)
    expect(left + 224).toBe(anchor.right)
  })

  it('靠近底部时向上展开，菜单不遮挡按钮', () => {
    const anchor = { top: 560, bottom: 596, right: 700 }
    const { top, maxHeight } = menuPlacement(anchor, 224, 417, 736, 680)
    expect(top + 417).toBe(anchor.top - 6)
    expect(maxHeight).toBeGreaterThanOrEqual(417)
  })

  it('上下都放不下时使用空间更大的一侧，给内部滚动留出高度', () => {
    const anchor = { top: 220, bottom: 256, right: 290 }
    const above = menuPlacement(anchor, 224, 417, 320, 400)
    expect(above.top).toBe(8)
    expect(above.top + above.maxHeight).toBe(anchor.top - 6)
    const below = menuPlacement(anchor, 224, 417, 320, 520)
    expect(below.top).toBe(anchor.bottom + 6)
    expect(below.top + below.maxHeight).toBe(520 - 8)
  })

  it('窄窗口两侧均保留安全边距', () => {
    const anchor = { top: 100, bottom: 136, right: 100 }
    expect(menuPlacement(anchor, 224, 417, 320, 600).left).toBe(8)
    const { left } = menuPlacement({ ...anchor, right: 320 }, 224, 417, 320, 600)
    expect(left + 224).toBe(320 - 8)
  })
})
