import css from './pdfViewer.css?inline'

// With no scope selector, the parent of <style> is the scope root. Keep PDF.js
// defaults (including those under @media) on that element instead of <html>.
const scopedCss = `@scope {\n${css.replace(/:root\b/g, ':scope')}\n}`
const heightProperty = '--viewer-container-height'

export function mountPdfStyles(host: HTMLDivElement, signal: AbortSignal) {
  const doc = host.ownerDocument
  const sheet = doc.createElement('style')
  sheet.textContent = scopedCss
  // PDFViewer uses the first child as its page container.
  host.append(sheet)

  // PDF.js also writes an inline variable on <html> at startup and on resize.
  // Keep the value local and only undo writes matching this viewer's height.
  const root = doc.documentElement.style
  const previous = root.getPropertyValue(heightProperty)
  const priority = root.getPropertyPriority(heightProperty)
  function syncHeight(height: number) {
    const value = `${height}px`
    host.style.setProperty(heightProperty, value)
    if (root.getPropertyValue(heightProperty) === value) {
      root.setProperty(heightProperty, previous, priority)
    }
  }

  signal.addEventListener('abort', () => {
    sheet.remove()
    host.style.removeProperty(heightProperty)
  }, { once: true })
  return syncHeight
}
