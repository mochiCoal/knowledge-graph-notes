import { describe, expect, it } from 'vitest'

import { routeEdge } from '@/utils/graphRouting'
import { borderAnchor, boxCenter, styledNodeBox, type GraphBox } from '@/utils/graphGeometry'
import { GRAPH_STYLE_OPTIONS } from '@/utils/graphStyle'

const boxA: GraphBox = { x: 0, y: 0, width: 200, height: 66 }
const boxB: GraphBox = { x: 500, y: 0, width: 200, height: 66 }

/** 从 path 中提取所有数值，验证没有 NaN / Infinity */
function pathNumbers(path: string): number[] {
  return (path.match(/-?\d+(\.\d+)?/g) ?? []).map(Number)
}

describe('图谱样式与连线', () => {
  const slot = { x: 10, y: 100, width: 200, height: 84 }

  it.each(GRAPH_STYLE_OPTIONS)('%s 切换后保持节点中心，图形留在布局区域内', (style) => {
    const box = styledNodeBox(slot, style)
    expect(boxCenter(box)).toEqual(boxCenter(slot))
    expect(box.width).toBeLessThanOrEqual(slot.width)
    expect(box.height).toBeLessThanOrEqual(slot.height)
  })

  it('气泡斜向连线与自环的两端落在圆周上', () => {
    const a = styledNodeBox(slot, 'bubble')
    const b = styledNodeBox({ ...slot, x: 390, y: 300 }, 'bubble')
    for (const target of [a, b]) {
      const { path } = routeEdge({ source: a, target, selfLoop: a === target })
      const values = pathNumbers(path)
      const start = boxCenter(a)
      const end = boxCenter(target)
      expect(Math.hypot(values[0] - start.x, values[1] - start.y)).toBeCloseTo(a.width / 2)
      expect(Math.hypot(values[6] - end.x, values[7] - end.y)).toBeCloseTo(target.width / 2)
    }
  })

  it('思维导图的层级边从下划线两端引出，语义边仍使用矩形边界', () => {
    const branch = styledNodeBox(slot, 'mindmap', true)
    const to = { x: 410, y: 142 }
    expect(borderAnchor(branch, to)).toEqual({
      x: branch.x + branch.width, y: branch.y + branch.height - 1, position: 'right',
    })
    expect(borderAnchor(styledNodeBox(slot, 'mindmap'), to).y).toBe(to.y)
  })
})

describe('routeEdge', () => {
  it('水平相邻节点：从右边中点连到左边中点，标签位于两端之间', () => {
    const route = routeEdge({ source: boxA, target: boxB })

    expect(route.path.startsWith('M 200 33 C')).toBe(true)
    expect(route.path.endsWith('500 33')).toBe(true)
    expect(route.labelX).toBeGreaterThan(200)
    expect(route.labelX).toBeLessThan(500)
    expect(route.labelY).toBeCloseTo(33)
    for (const value of pathNumbers(route.path)) {
      expect(Number.isFinite(value)).toBe(true)
    }
  })

  it('目标在正下方：从底边连到顶边', () => {
    const route = routeEdge({
      source: boxA,
      target: { x: 0, y: 400, width: 200, height: 66 },
    })

    expect(route.path.startsWith('M 100 66 C')).toBe(true)
    expect(route.path.endsWith('100 400')).toBe(true)
  })

  it('自环边：在节点上方画弧，标签位于节点之上', () => {
    const route = routeEdge({ source: boxA, target: boxA, selfLoop: true })

    expect(route.path).toContain('C')
    expect(route.labelY).toBeLessThan(0)
    for (const value of pathNumbers(route.path)) {
      expect(Number.isFinite(value)).toBe(true)
    }
  })

  it('多条平行边被分散到不同弧线，单条边保持直线对称', () => {
    const first = routeEdge({ source: boxA, target: boxB, parallelIndex: 0, parallelCount: 2 })
    const second = routeEdge({ source: boxA, target: boxB, parallelIndex: 1, parallelCount: 2 })
    const single = routeEdge({ source: boxA, target: boxB })

    expect(first.path).not.toBe(second.path)
    // 两条平行边向两侧对称偏移
    expect(first.labelY + second.labelY).toBeCloseTo(single.labelY * 2)
    expect(single.labelY).toBeCloseTo(33)
  })

  it('曲线穿过中间节点时加大弧避让', () => {
    const obstacle: GraphBox = { x: 280, y: -20, width: 200, height: 120 }
    const direct = routeEdge({ source: boxA, target: boxB })
    const avoided = routeEdge({ source: boxA, target: boxB, obstacles: [obstacle] })

    expect(avoided.path).not.toBe(direct.path)
    expect(Math.abs(avoided.labelY - direct.labelY)).toBeGreaterThan(30)
    for (const value of pathNumbers(avoided.path)) {
      expect(Number.isFinite(value)).toBe(true)
    }
  })

  it('同一份输入的路由结果完全一致', () => {
    const input = {
      source: boxA,
      target: { x: 320, y: 260, width: 200, height: 66 },
      parallelIndex: 1,
      parallelCount: 3,
      obstacles: [{ x: 240, y: 60, width: 200, height: 66 }],
    }
    expect(routeEdge(input)).toEqual(routeEdge(input))
  })
})
