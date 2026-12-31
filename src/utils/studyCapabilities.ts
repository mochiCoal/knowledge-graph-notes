import type { InferenceProvider } from '@/types/rag'

export function studySettings(source?: InferenceProvider | null) {
  const caps = source?.capabilities as Record<string, unknown> | null
  const study = caps?.material_study as { execution_location?: string; max_output_tokens?: number
    output_parameter?: string; supports_usage?: boolean; disable_thinking?: boolean
    pricing?: { currency: string; input_micros: number; output_micros: number } } | undefined
  const price = study?.pricing
  return {
    window: typeof caps?.context_window === 'number' && Number.isSafeInteger(caps.context_window) && caps.context_window > 0 ? String(caps.context_window) : '',
    output: String(study?.max_output_tokens ?? ''),
    parameter: study?.output_parameter ?? '', usage: study?.supports_usage ?? false,
    disableThinking: study?.disable_thinking === true,
    local: study?.execution_location === 'local',
    currency: price?.currency ?? 'CNY',
    inputPrice: price ? String(price.input_micros / 1e6) : '',
    outputPrice: price ? String(price.output_micros / 1e6) : '',
  }
}

export function studyCapabilities(source: InferenceProvider | null, form: ReturnType<typeof studySettings>, ollama: boolean) {
  const caps = { ...source?.capabilities as Record<string, unknown> }
  for (const value of [form.window, form.output]) {
    if (value !== '' && (!Number.isSafeInteger(+value) || +value <= 0 || +value > 16777216))
      throw Error('模型容量和输出上限必须是有效的正整数')
  }
  if (form.window !== '') caps.context_window = +form.window
  else delete caps.context_window
  const prices = [form.inputPrice, form.outputPrice]
  const priced = prices.some(p => p !== '')
  if (priced && prices.some(p => p === '' || !Number.isFinite(+p) || +p < 0 || +p > 1000000))
    throw Error('请同时填写有效的输入和输出单价，或全部留空')
  return { ...caps, material_study: {
    ...caps.material_study as object,
    execution_location: ollama && form.local ? 'local' : 'remote',
    max_output_tokens: form.output !== '' ? +form.output : null,
    output_parameter: form.parameter, supports_usage: form.usage,
    disable_thinking: !ollama && form.disableThinking,
    pricing: priced ? { currency: form.currency, input_micros: Math.round(+form.inputPrice * 1e6),
      output_micros: Math.round(+form.outputPrice * 1e6) } : null,
  } }
}

export function isVerifiedLocal(p: InferenceProvider) {
  if (p.kind !== 'ollama' || /cloud/i.test(p.model) || !studySettings(p).local) return false
  return /^https?:\/\/(?:localhost|127\.0\.0\.1|\[::1\])(?::\d+)?(?:\/[^?#@]*)?$/i.test(p.base_url || 'http://localhost')
}
