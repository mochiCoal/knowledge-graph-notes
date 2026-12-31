import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  DRAFT_MIRROR_KEY,
  clearDraftMirror,
  readDraftMirror,
  writeDraftMirror,
  type DraftMirror,
} from '@/utils/draftMirror'

const SAMPLE: DraftMirror = {
  version: 1,
  pointId: 'kp-1',
  noteId: 'note-1',
  title: '标题',
  content: '未保存正文 #秘密',
  ts: 1766900000000,
}

function createMemoryStorage() {
  const map = new Map<string, string>()
  return {
    map,
    getItem: vi.fn((key: string) => map.get(key) ?? null),
    setItem: vi.fn((key: string, value: string) => {
      map.set(key, value)
    }),
    removeItem: vi.fn((key: string) => {
      map.delete(key)
    }),
  }
}

let storage: ReturnType<typeof createMemoryStorage>

beforeEach(() => {
  storage = createMemoryStorage()
  vi.stubGlobal('window', { localStorage: storage })
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('draftMirror 本地单槽读写（V13 / V15 / D9）', () => {
  it('使用固定 key 写入并读取完整字段，noteId 允许为 null', () => {
    expect(DRAFT_MIRROR_KEY).toBe('kgn:notes:draft-mirror')
    expect(readDraftMirror()).toBeNull()
    writeDraftMirror(SAMPLE)
    expect(storage.map.has(DRAFT_MIRROR_KEY)).toBe(true)
    expect(readDraftMirror()).toEqual(SAMPLE)

    const unsavedNewNote: DraftMirror = { ...SAMPLE, noteId: null, pointId: 'kp-new' }
    writeDraftMirror(unsavedNewNote)
    expect(readDraftMirror()).toEqual(unsavedNewNote)

    clearDraftMirror()
    expect(storage.map.has(DRAFT_MIRROR_KEY)).toBe(false)
    expect(readDraftMirror()).toBeNull()
  })

  it('损坏 JSON、非对象、缺字段或版本不符视为无镜像并尝试删除', () => {
    const badValues = [
      '{broken json',
      'null',
      '[]',
      '"text"',
      JSON.stringify({ ...SAMPLE, version: 2 }),
      JSON.stringify({ ...SAMPLE, pointId: 123 }),
      JSON.stringify({ ...SAMPLE, noteId: undefined }),
      JSON.stringify({ ...SAMPLE, title: undefined }),
      JSON.stringify({ ...SAMPLE, content: undefined }),
      JSON.stringify({ ...SAMPLE, ts: 'now' }),
    ]
    for (const raw of badValues) {
      storage.map.set(DRAFT_MIRROR_KEY, raw)
      expect(readDraftMirror()).toBeNull()
      expect(storage.map.has(DRAFT_MIRROR_KEY)).toBe(false)
    }
  })

  it('localStorage 缺失、getter 抛错、读写删抛错均静默不抛异常', () => {
    expect(() => writeDraftMirror(SAMPLE)).not.toThrow()

    vi.stubGlobal('window', undefined)
    expect(readDraftMirror()).toBeNull()
    expect(() => writeDraftMirror(SAMPLE)).not.toThrow()
    expect(() => clearDraftMirror()).not.toThrow()

    vi.stubGlobal('window', {
      get localStorage(): Storage {
        throw new Error('SecurityError')
      },
    })
    expect(readDraftMirror()).toBeNull()
    expect(() => writeDraftMirror(SAMPLE)).not.toThrow()
    expect(() => clearDraftMirror()).not.toThrow()

    vi.stubGlobal('window', {
      localStorage: {
        getItem: () => {
          throw new Error('read denied')
        },
        setItem: () => {
          throw new Error('QuotaExceededError')
        },
        removeItem: () => {
          throw new Error('remove denied')
        },
      },
    })
    expect(readDraftMirror()).toBeNull()
    expect(() => writeDraftMirror(SAMPLE)).not.toThrow()
    expect(() => clearDraftMirror()).not.toThrow()

    // 写入失败时也不会把正文塞进错误信息抛出
    try {
      writeDraftMirror(SAMPLE)
    } catch (error) {
      expect(String(error)).not.toContain(SAMPLE.content)
    }
  })

  it('读写与清理过程不向控制台输出镜像正文', () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const logSpy = vi.spyOn(console, 'log').mockImplementation(() => {})

    writeDraftMirror(SAMPLE)
    readDraftMirror()
    storage.map.set(DRAFT_MIRROR_KEY, '{损坏')
    readDraftMirror()
    clearDraftMirror()

    expect(errorSpy).not.toHaveBeenCalled()
    expect(warnSpy).not.toHaveBeenCalled()
    expect(logSpy).not.toHaveBeenCalled()
  })
})
