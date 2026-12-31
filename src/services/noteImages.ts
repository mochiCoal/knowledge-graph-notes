import { open } from '@tauri-apps/plugin-dialog'
import { invokeCommand } from './tauri'

export function pickNoteImages() {
  return open({
    title: '插入图片',
    multiple: true,
    filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'gif', 'webp'] }],
  })
}

export async function saveNoteImage(input: File | string): Promise<string> {
  if (typeof input === 'string') return invokeCommand('import_note_image', { path: input })
  if (input.size > 16 * 1024 * 1024) throw new Error('单张图片不能超过 16 MB')
  return invokeCommand('save_note_image', await input.arrayBuffer())
}

// Tauri 发送整个 WebView 的物理坐标，编辑区与资料导入必须使用同一个落点。
export function dropTarget(position: { x: number, y: number }) {
  const scale = window.devicePixelRatio || 1
  return document.elementFromPoint(position.x / scale, position.y / scale)
}
