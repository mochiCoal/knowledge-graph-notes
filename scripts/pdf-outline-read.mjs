// Repeatable PDF.js reading benchmark and input for the opt-in model evaluation.
import fs from 'node:fs'
import { pageLayout } from '../src/utils/pdfLayout.ts'
import path from 'node:path'
import { createCanvas } from '@napi-rs/canvas'
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs'
const dir = path.resolve('src-tauri/target/outline-fixtures')
const assets = path.resolve('node_modules/pdfjs-dist').replaceAll('\\', '/') + '/'
for (const id of ['E', 'A1', 'B', 'A3', 'A2', 'C1', 'C2', 'C3', 'D1', 'D2', 'F']) {
  const start = performance.now()
  const task = getDocument({
    data: new Uint8Array(fs.readFileSync(path.join(dir, id + '.pdf'))),
    cMapUrl: assets + 'cmaps/',
    cMapPacked: true,
    standardFontDataUrl: assets + 'standard_fonts/',
    useSystemFonts: true,
    verbosity: 0,
  })
  const pdf = await task.promise
  async function paint(n) {
    const p = await pdf.getPage(n)
    await p.render({ canvas: createCanvas(600, 800), viewport: p.getViewport({ scale: 1 }) })
      .promise
  }
  await paint(1)
  const first = performance.now()
  await paint(pdf.numPages)
  const last = performance.now()
  const outline = (await pdf.getOutline()) || [],
    native = []
  for (const item of outline) {
    try {
      native.push({ page: 1 + (await pdf.getPageIndex(item.dest[0])), title: item.title })
    } catch {}
  }
  const pages = [],
    layout = []
  for (let n = 1; n <= pdf.numPages; n++) {
    const page = await pdf.getPage(n)
    const { items } = await page.getTextContent()
    if (!process.argv.includes('--reading-only'))
      layout.push(...pageLayout(n, items, page.getViewport({ scale: 1 }).width))
    let text = ''
    for (const { str, hasEOL } of items) {
      if (str && /[A-Za-z0-9]$/.test(text) && /^[A-Za-z0-9]/.test(str)) text += ' '
      text += (str || '') + (hasEOL ? '\n' : '')
    }
    pages.push(
      text
        .replace(/[ \t]+\n/g, '\n')
        .replace(/\n{3,}/g, '\n\n')
        .trim(),
    )
    page.cleanup()
  }
  console.log(
    id,
    pages.length,
    native.length,
    outline.length,
    Math.round(first - start),
    Math.round(last - first),
    Math.round(performance.now() - last),
    process.resourceUsage().maxRSS,
  )
  if (!process.argv.includes('--reading-only'))
    fs.writeFileSync(path.join(dir, id + '.input.json'), JSON.stringify({ pages, native, layout }))
  await task.destroy()
}
