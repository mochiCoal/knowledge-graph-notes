import { describe, expect, it, vi } from 'vitest'
import { mountPdfStyles } from '../pdfViewerStyles'

vi.mock('../pdfViewer.css?inline', () => ({
  default: '@layer pdfjs { :root { --size: 10px } @media screen { :root { --size: 20px } } .sidebar { min-width: 180px } }',
}))

const height = '--viewer-container-height'

function styles() {
  const values = new Map<string, string>()
  return {
    setProperty: (key: string, value: string) => values.set(key, value),
    getPropertyValue: (key: string) => values.get(key) ?? '',
    getPropertyPriority: () => '',
    removeProperty: (key: string) => values.delete(key),
  }
}

function reader() {
  const root = styles()
  const sheet = { textContent: '', remove: vi.fn() }
  const host = {
    style: styles(),
    ownerDocument: { documentElement: { style: root }, createElement: () => sheet },
    append: vi.fn(),
  }
  const controller = new AbortController()
  const mount = () => mountPdfStyles(host as unknown as HTMLDivElement, controller.signal)
  return { root, host, sheet, controller, mount }
}

describe('PDF 阅读器样式隔离', () => {
  it('把整个第三方样式表限制在阅读区，连同媒体查询内的根变量一起隔离', () => {
    const { host, sheet, controller, mount } = reader()
    mount()
    expect(host.append).toHaveBeenCalledWith(sheet)
    expect(sheet.textContent).toMatch(/^@scope \{[\s\S]*\.sidebar \{ min-width: 180px \} \}\s*\}$/)
    expect(sheet.textContent).not.toContain(':root')
    expect(sheet.textContent.match(/:scope/g)).toHaveLength(2)
    controller.abort()
    expect(sheet.remove).toHaveBeenCalledOnce()
  })

  it('阅读器调整高度后保留原有根变量，关闭后清理局部高度', () => {
    const { root, host, controller, mount } = reader()
    root.setProperty(height, '42px')
    const sync = mount()
    for (const pixels of [680, 510]) {
      root.setProperty(height, pixels + 'px')
      sync(pixels)
      expect(root.getPropertyValue(height)).toBe('42px')
      expect(host.style.getPropertyValue(height)).toBe(pixels + 'px')
    }
    controller.abort()
    expect(host.style.getPropertyValue(height)).toBe('')
    expect(root.getPropertyValue(height)).toBe('42px')
  })

  it('不覆盖其他组件设置的高度', () => {
    const { root, controller, mount } = reader()
    const sync = mount()
    root.setProperty(height, '75vh')
    sync(500)
    controller.abort()
    expect(root.getPropertyValue(height)).toBe('75vh')
  })
})
