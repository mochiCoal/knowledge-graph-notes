import { unzipSync } from 'fflate'

self.onmessage = (e: MessageEvent<Uint8Array>) => {
  try {
    let size = 0,
      count = 0
    const files = unzipSync(e.data, {
      filter(entry) {
        size += entry.originalSize
        if (++count > 5000 || size > 200 * 1024 * 1024 || entry.originalSize > 32 * 1024 * 1024)
          throw Error('文档解压后超过限制（总计 200 MB，单项 32 MB，最多 5000 项）')
        if (entry.name.split(/[\\/]/).includes('..')) throw Error('文档包含无效路径')
        return /^(word|ppt)\/.*\.(xml|rels|png|jpe?g|gif|webp|bmp)$/i.test(entry.name)
      },
    })
    self.postMessage({ files })
  } catch (error) {
    self.postMessage({ error: String(error) })
  }
}
