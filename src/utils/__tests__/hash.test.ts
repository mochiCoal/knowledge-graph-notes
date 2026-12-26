import { describe, expect, it } from 'vitest'
import { sha256Hex } from '@/utils/hash'

describe('sha256Hex', () => {
  it('匹配标准 SHA-256 测试向量', () => {
    expect(sha256Hex('')).toBe(
      'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855',
    )
    expect(sha256Hex('abc')).toBe(
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    )
  })

  it('按 UTF-8 编码计算中文与换行内容', () => {
    expect(sha256Hex('你好')).toBe(
      '670d9743542cae3ea7ebe36af56bd53648b0a1126162e78d81a32934a711302e',
    )
    expect(sha256Hex('a\r\nb\n中文')).toBe(
      'aee66372835b9b656cc9db06a55c8be540e944b345ff242efb7b75422f1ea9b8',
    )
  })
})
