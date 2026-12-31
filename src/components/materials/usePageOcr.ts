import { onBeforeUnmount, ref, watch } from 'vue'
import { materialStudy } from '@/services/materialStudy'
import { message } from '@/services/materials'
import type { Preview } from '@/utils/materialPreview'

function grayscale(canvas: HTMLCanvasElement) {
  const scale = Math.min(1, 2400 / Math.max(canvas.width, canvas.height))
  const copy = document.createElement('canvas')
  const width = copy.width = Math.max(1, Math.round(canvas.width * scale))
  const height = copy.height = Math.max(1, Math.round(canvas.height * scale))
  const ctx = copy.getContext('2d')
  if (!ctx) throw Error('无法获取页面图像')
  ctx.fillStyle = '#fff'
  ctx.fillRect(0, 0, width, height)
  ctx.drawImage(canvas, 0, 0, width, height)
  const { data } = ctx.getImageData(0, 0, width, height)
  const gray = new Uint8Array(width * height)
  for (let i = 0; i < gray.length; i++) {
    const j = i * 4
    gray[i] = (77 * data[j] + 150 * data[j + 1] + 29 * data[j + 2]) >> 8
  }
  let raw = ''
  for (let i = 0; i < gray.length; i += 16384)
    raw += String.fromCharCode(...gray.subarray(i, i + 16384))
  return { width, height, pixels: btoa(raw) }
}

export function usePageOcr(current: () => { id: string; page: number; render: Preview['render'] } | null) {
  const text = ref('')
  const language = ref('')
  const issue = ref('')
  const job = ref('')
  let serial = 0
  function cancel() {
    serial++
    if (job.value) void materialStudy.cancel(job.value).catch(() => {})
    job.value = ''
  }
  watch(current, async (item) => {
    cancel()
    text.value = ''
    issue.value = ''
    if (!item) return
    const token = serial
    try {
      const saved = await materialStudy.ocrText(item.id, item.page)
      if (token === serial) text.value = saved || ''
    } catch (e) {
      if (token === serial) issue.value = message(e)
    }
  }, { immediate: true, flush: 'sync' })
  onBeforeUnmount(cancel)
  async function start() {
    const item = current()
    if (!item?.render || job.value) return
    const token = ++serial
    const id = job.value = crypto.randomUUID()
    issue.value = ''
    try {
      const canvas = document.createElement('canvas')
      await item.render(canvas, item.page, 2)
      if (token !== serial) return
      const value = await materialStudy.recognize(id, item.id, item.page, language.value, grayscale(canvas))
      if (token === serial) {
        text.value = value
        return true
      }
    } catch (e) {
      if (token === serial) issue.value = message(e)
    } finally {
      if (token === serial) job.value = ''
    }
  }
  return { text, language, issue, job, cancel, start }
}
