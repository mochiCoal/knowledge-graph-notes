import { onBeforeUnmount, onMounted, ref, toRaw, type Ref } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { dropTarget, pickNoteImages, saveNoteImage } from '@/services/noteImages'
import { isInsideFencedCode, type TextEditResult } from '@/utils/markdownEditing'

type ImageSource = File | string

function imageFiles(transfer: DataTransfer | null) {
  const files = Array.from(transfer?.files ?? [])
  if (!files.length) {
    for (const item of Array.from(transfer?.items ?? [])) {
      if (!item.type.startsWith('image/')) continue
      const file = item.getAsFile()
      if (file) files.push(file)
    }
  }
  return files.filter(file => file.type.startsWith('image/') || /\.(png|jpe?g|gif|webp)$/i.test(file.name))
}

export function useNoteImages(
  editor: Ref<HTMLTextAreaElement | null>,
  notice: Ref<string>,
  canEdit: () => boolean,
  sessionKey: () => string | number | undefined,
  apply: (edit: TextEditResult, el: HTMLTextAreaElement) => void,
) {
  const imageHover = ref(false)
  let disposed = false
  let busy = false
  let unlisten: (() => void) | undefined

  async function insertImages(files?: ImageSource[]) {
    const el = editor.value
    if (!el || !canEdit()) return
    if (busy) {
      notice.value = '正在保存图片，请稍后再试'
      return
    }
    const key = sessionKey()
    const { value, selectionStart: start, selectionEnd: end } = el
    if (isInsideFencedCode(value, start)) {
      notice.value = '请在代码块外插入图片'
      return
    }
    const current = () => !disposed && key === sessionKey() && el === editor.value
    busy = true
    try {
      const inputs = files ?? await pickNoteImages()
      if (!inputs?.length || !current()) return
      notice.value = '正在保存图片…'
      const links: string[] = []
      for (const input of inputs) {
        const path = await saveNoteImage(input)
        if (!current()) return
        if (!canEdit() || el.value !== value) {
          notice.value = '编辑内容已变化，请重新插入图片'
          return
        }
        links.push('![图片](' + path + ')')
      }
      const markdown = links.join('\n')
      const caret = start + markdown.length
      notice.value = ''
      el.focus({ preventScroll: true })
      apply({ content: value.slice(0, start) + markdown + value.slice(end),
        selectionStart: caret, selectionEnd: caret }, el)
    } catch (error) {
      if (current()) notice.value = error instanceof Error ? error.message : String(error)
    } finally {
      busy = false
    }
  }

  function pasteImage(event: ClipboardEvent) {
    const files = imageFiles(event.clipboardData)
    if (!files.length || !canEdit()) return
    event.preventDefault()
    return insertImages(files)
  }

  function dragImages(event: DragEvent) {
    if (!event.dataTransfer?.types.includes('Files')) return
    event.preventDefault()
    imageHover.value = canEdit()
  }

  function dropImages(event: DragEvent) {
    imageHover.value = false
    const files = imageFiles(event.dataTransfer)
    if (event.dataTransfer?.files.length) event.preventDefault()
    if (files.length) return insertImages(files)
  }

  onMounted(() => {
    if (!isTauri()) return
    void getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (disposed) return
      const over = payload.type !== 'leave' && canEdit() &&
        dropTarget(payload.position) === toRaw(editor.value)
      imageHover.value = over && payload.type !== 'drop'
      if (over && payload.type === 'drop') {
        const paths = payload.paths.filter(path => /\.(png|jpe?g|gif|webp)$/i.test(path))
        if (paths.length) void insertImages(paths)
        else notice.value = '请选择 PNG、JPEG、GIF 或 WebP 图片'
      }
    }).then(stop => {
      if (disposed) stop()
      else unlisten = stop
    }).catch(() => { notice.value = '拖放不可用，请使用插入图片按钮或粘贴截图' })
  })

  onBeforeUnmount(() => {
    disposed = true
    unlisten?.()
  })
  return { imageHover, insertImages, pasteImage, dragImages, dropImages }
}
