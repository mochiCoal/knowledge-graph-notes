import { describe, expect, it } from 'vitest'
import { computeAnchorScrollTop } from '@/utils/scrollSync'

function run(overrides: Partial<Parameters<typeof computeAnchorScrollTop>[0]> = {}): number {
  return computeAnchorScrollTop({
    anchors: [],
    topLine: 0,
    editorScrollTop: 0,
    editorMaxScroll: 1000,
    previewMaxScroll: 2000,
    ...overrides,
  })
}

describe('computeAnchorScrollTop（E07，V18 / D11）', () => {
  it('空锚点回退比例算法并处理边界比例', () => {
    expect(run({ editorScrollTop: 250 })).toBe(500)
    expect(run({ editorScrollTop: 1000 })).toBe(2000)
    expect(run({ editorScrollTop: 5000 })).toBe(2000)
    expect(run({ editorScrollTop: -50 })).toBe(0)
    expect(run({ editorScrollTop: 500, editorMaxScroll: 0 })).toBe(0)
  })

  it('previewMaxScroll 为 0 或负值、topLine 非有限数值时安全收敛', () => {
    expect(run({ previewMaxScroll: 0, topLine: 50 })).toBe(0)
    expect(run({ previewMaxScroll: -100, anchors: [{ line: 0, top: 20 }], topLine: 5 })).toBe(0)
    // topLine 非有限时回退比例
    expect(run({ topLine: Number.NaN, editorScrollTop: 500 })).toBe(1000)
  })

  it('多锚点之间按源行线性插值，精确落在锚点行时取锚点 top', () => {
    const anchors = [
      { line: 10, top: 200 },
      { line: 30, top: 600 },
      { line: 50, top: 1200 },
    ]
    expect(run({ anchors, topLine: 10 })).toBe(200)
    expect(run({ anchors, topLine: 20 })).toBe(400)
    expect(run({ anchors, topLine: 30 })).toBe(600)
    expect(run({ anchors, topLine: 40 })).toBe(900)
    expect(run({ anchors, topLine: 30.5 })).toBeCloseTo(615, 6)
  })

  it('单锚点与首锚点前的上方插值、顶部与底部钳制', () => {
    // 首锚点行号之前的段落从 (0,0) 线性过渡
    expect(run({ anchors: [{ line: 20, top: 400 }], topLine: 5 })).toBe(100)
    expect(run({ anchors: [{ line: 20, top: 400 }], topLine: -5 })).toBe(0)
    // 单锚点在行号处返回该锚点 top，向下延伸到 previewMax 并钳制
    const single = [{ line: 10, top: 200 }]
    expect(run({ anchors: single, topLine: 10 })).toBe(200)
    expect(run({ anchors: single, topLine: 99999 })).toBe(2000)
    // 首锚点 line 为 0 时从 0 开始
    expect(run({ anchors: [{ line: 0, top: 0 }, { line: 10, top: 200 }], topLine: -100 })).toBe(0)
  })

  it('乱序、重复、越界或非法锚点输入被清洗且输出恒在 [0, previewMaxScroll]', () => {
    const messy = [
      { line: 30, top: 600 },
      { line: 10, top: 200 },
      { line: 10, top: 260 },
      { line: -4, top: 50 },
      { line: Number.NaN, top: 10 },
      { line: 20, top: Number.POSITIVE_INFINITY },
      { line: 40, top: 999999 },
    ]
    // 清洗后为 line10(top200), line30(top600), line40(top clamp 2000)
    expect(run({ anchors: messy, topLine: 20 })).toBe(400)
    expect(run({ anchors: messy, topLine: 35 })).toBe(1300)
    for (const topLine of [-100, 0, 1, 9, 10, 11, 29, 30, 39, 40, 500, 1e9]) {
      const value = run({ anchors: messy, topLine })
      expect(Number.isFinite(value)).toBe(true)
      expect(value).toBeGreaterThanOrEqual(0)
      expect(value).toBeLessThanOrEqual(2000)
    }
    // 全部锚点非法时回退比例
    expect(run({ anchors: [{ line: -1, top: 10 }], editorScrollTop: 500 })).toBe(1000)
  })
})
