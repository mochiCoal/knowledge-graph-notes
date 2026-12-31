import { it, expect } from 'vitest'
import { isVerifiedLocal, studyCapabilities, studySettings } from '../studyCapabilities'
import type { InferenceProvider } from '@/types/rag'

it('保存容量与价格保留已有能力，远程或转发不能作为本机', () => {
  const p = { kind: 'ollama', model: 'm', base_url: 'http://127.0.0.1:11434',
    capabilities: { chat: true, custom: 42, context_window: 4096 } } as unknown as InferenceProvider
  const form = studySettings(p)
  expect(form.window).toBe('4096')
  expect(isVerifiedLocal(p)).toBe(false)
  p.capabilities = studyCapabilities(p, { ...form, inputPrice: '0.25', outputPrice: '3', local: true }, true)
  expect(p.capabilities).toMatchObject({ custom: 42, chat: true, material_study: { pricing: { input_micros: 250000 } } })
  expect(isVerifiedLocal(p)).toBe(true)
  expect(isVerifiedLocal({ ...p, model: 'm:cloud' })).toBe(false)
  expect(isVerifiedLocal({ ...p, base_url: 'https://remote.invalid' })).toBe(false)
  expect(() => studyCapabilities(p, { ...form, output: '-2' }, false)).toThrow()
})

it('资料学习关闭思考需要显式选择，配置不影响 Ollama', () => {
  const form = studySettings()
  expect(form.disableThinking).toBe(false)
  form.disableThinking = true
  const cloud = studyCapabilities(null, form, false)
  expect(cloud.material_study.disable_thinking).toBe(true)
  expect(studySettings({ capabilities: cloud } as unknown as InferenceProvider).disableThinking).toBe(true)
  expect(studyCapabilities(null, form, true).material_study.disable_thinking).toBe(false)
})
