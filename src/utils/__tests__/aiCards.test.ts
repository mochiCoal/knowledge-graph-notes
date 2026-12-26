import { describe, expect, it } from 'vitest'
import type { BackendSettingsView, InferenceProvider } from '@/types/rag'
import type { AiCardCandidateView, AiCardCandidateDraft } from '@/types/aiCards'
import {
  AI_CARD_CONFLICT_MESSAGE,
  AI_CARD_UNDO_CONFLICT_MESSAGE,
  evaluateAiCardCandidateFields,
  evaluateAiCardDrafts,
  formatAiCardApplyBanner,
  getAiCardDuplicateLabel,
  getAiCardProviderBlock,
  isAiCardProviderEligible,
  reconcileAiCardProviderId,
  toAiCardCandidateDraft,
} from '@/utils/aiCards'

function makeProvider(overrides: Partial<InferenceProvider> = {}): InferenceProvider {
  return {
    id: 'p-ollama',
    kind: 'ollama',
    label: '本地 Ollama',
    base_url: 'http://127.0.0.1:11434',
    model: 'qwen2.5:7b',
    api_key_ref: null,
    has_api_key: false,
    capabilities: {},
    timeout_ms: 60000,
    enabled: true,
    is_builtin: true,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    ...overrides,
  }
}

function makeSettings(overrides: {
  cloudEnabled?: boolean
  consentAt?: string | null
} = {}): BackendSettingsView {
  return {
    chat: {
      default_provider_id: 'p-ollama',
      routing: 'local_first',
      allow_cloud_fallback: false,
      cloud_enabled: overrides.cloudEnabled ?? false,
    },
    privacy: {
      local_only_course_ids: [],
      local_only_tag_ids: [],
      cloud_consent_at:
        overrides.consentAt === undefined ? '2026-01-01T00:00:00Z' : overrides.consentAt,
    },
  } as unknown as BackendSettingsView
}

function makeCandidateView(overrides: Partial<AiCardCandidateView> = {}): AiCardCandidateView {
  return {
    index: 0,
    kind: 'basic',
    front: '链表特点？',
    back: '插入删除 O(1)',
    text: null,
    evidence: '插入删除 O(1)',
    evidence_verified: true,
    duplicate_of_card_id: null,
    duplicate_of_front_md: null,
    duplicate_of_index: null,
    front_md: '链表特点？',
    back_md: '插入删除 O(1)',
    diagnostics: [],
    selectable_default: true,
    ...overrides,
  }
}

function makeDraft(overrides: Partial<AiCardCandidateDraft> = {}): AiCardCandidateDraft {
  return {
    index: 0,
    kind: 'basic',
    front: '链表特点？',
    back: '插入删除 O(1)',
    text: '',
    evidence: '插入删除 O(1)',
    evidenceVerified: true,
    duplicateOfCardId: null,
    duplicateOfIndex: null,
    duplicateOfFrontMd: null,
    frontMd: '链表特点？',
    backMd: '插入删除 O(1)',
    diagnostics: [],
    selectableDefault: true,
    checked: true,
    ...overrides,
  }
}

describe('AI 制卡工具', () => {
  it('导出冲突与撤销冲突文案常量', () => {
    expect(AI_CARD_CONFLICT_MESSAGE).toBe('原文已发生变化，请重新生成或取消')
    expect(AI_CARD_UNDO_CONFLICT_MESSAGE).toBe('笔记内容已变化，无法自动撤销本次制卡')
  })

  it('仅允许已启用且支持对话与流式输出的提供方', () => {
    expect(isAiCardProviderEligible(makeProvider())).toBe(true)
    expect(
      isAiCardProviderEligible(
        makeProvider({ kind: 'openai_compatible', capabilities: { chat: true, streaming: true } }),
      ),
    ).toBe(true)
    expect(isAiCardProviderEligible(makeProvider({ enabled: false }))).toBe(false)
    expect(
      isAiCardProviderEligible(
        makeProvider({ kind: 'embedding' as unknown as InferenceProvider['kind'] }),
      ),
    ).toBe(false)
    expect(isAiCardProviderEligible(makeProvider({ capabilities: { streaming: false } }))).toBe(false)
    expect(isAiCardProviderEligible(makeProvider({ capabilities: { chat: false } }))).toBe(false)
  })

  it('根据当前选择与默认配置校正提供方', () => {
    const first = makeProvider({ id: 'p-1' })
    const second = makeProvider({ id: 'p-2' })
    expect(reconcileAiCardProviderId([first, second], 'p-2', 'p-1')).toBe('p-1')
    expect(reconcileAiCardProviderId([first, second], 'p-2', 'p-removed')).toBe('p-2')
    expect(reconcileAiCardProviderId([first], null, null)).toBe('p-1')
    expect(reconcileAiCardProviderId([first, second], null, null)).toBeNull()
  })

  it('校验云端闸门与不可用提供方', () => {
    const local = makeProvider()
    expect(getAiCardProviderBlock(null, null)).toBeNull()
    expect(getAiCardProviderBlock(local, null)).toBeNull()
    expect(getAiCardProviderBlock(makeProvider({ enabled: false }), null)?.code).toBe(
      'CHAT_PROVIDER_UNAVAILABLE',
    )

    const cloud = makeProvider({ kind: 'openai_compatible', has_api_key: false })
    expect(getAiCardProviderBlock(cloud, makeSettings())).toEqual({
      code: 'CREDENTIAL_NOT_FOUND',
      message: '对话模型缺少 API Key：请前往设置填写',
    })

    const cloudWithKey = makeProvider({ kind: 'openai_compatible', has_api_key: true })
    expect(getAiCardProviderBlock(cloudWithKey, makeSettings({ consentAt: null }))?.code).toBe(
      'CONSENT_REQUIRED',
    )
    expect(
      getAiCardProviderBlock(cloudWithKey, makeSettings({ cloudEnabled: false }))?.code,
    ).toBe('CLOUD_NOT_ENABLED')
    expect(getAiCardProviderBlock(cloudWithKey, makeSettings({ cloudEnabled: true }))).toBeNull()
  })

  it('转换候选视图并按证据与默认可选状态勾选', () => {
    const draft = toAiCardCandidateDraft(makeCandidateView())
    expect(draft.evidenceVerified).toBe(true)
    expect(draft.selectableDefault).toBe(true)
    expect(draft.checked).toBe(true)
    expect(draft.frontMd).toBe('链表特点？')

    const unverified = toAiCardCandidateDraft(
      makeCandidateView({ evidence_verified: false, selectable_default: true }),
    )
    expect(unverified.checked).toBe(false)

    const duplicate = toAiCardCandidateDraft(
      makeCandidateView({ duplicate_of_card_id: 'card-1', selectable_default: false }),
    )
    expect(duplicate.checked).toBe(false)
    expect(duplicate.duplicateOfCardId).toBe('card-1')
  })

  it('生成重复标记文案', () => {
    expect(
      getAiCardDuplicateLabel({ duplicateOfCardId: 'card-1', duplicateOfIndex: null }),
    ).toBe('与现有卡片重复')
    expect(
      getAiCardDuplicateLabel({ duplicateOfCardId: null, duplicateOfIndex: 0 }),
    ).toBe('与第 1 张重复')
    expect(getAiCardDuplicateLabel({ duplicateOfCardId: null, duplicateOfIndex: null })).toBeNull()
  })

  it('校验问答卡字段并清洗预览文本', () => {
    const result = evaluateAiCardCandidateFields({
      kind: 'basic',
      front: 'a::b\n#card',
      back: '第一行\n第二行 #card',
      text: '',
      frontMd: '',
      backMd: '',
    })
    expect(result.errors).toEqual([])
    expect(result.frontMd).toBe('a：：b \\#card')
    expect(result.backMd).toBe('第一行 第二行 \\#card')
    expect(result.paragraph).toBe('a：：b \\#card :: 第一行 第二行 \\#card #card')

    const empty = evaluateAiCardCandidateFields({
      kind: 'basic',
      front: '  ',
      back: '',
      text: '',
      frontMd: '',
      backMd: '',
    })
    expect(empty.errors).toEqual(['问答卡正面不能为空', '问答卡背面不能为空'])
    expect(empty.paragraph).toBe('')
  })

  it('校验挖空卡规则并生成带提示预览', () => {
    const ok = evaluateAiCardCandidateFields({
      kind: 'cloze',
      front: '',
      back: '',
      text: '链表插入是 {{c1::O(1)::复杂度}} 的',
      frontMd: '',
      backMd: '',
    })
    expect(ok.errors).toEqual([])
    expect(ok.frontMd).toBe('链表插入是 [提示：复杂度] 的')
    expect(ok.backMd).toBe('链表插入是 **O(1)** 的')
    expect(ok.paragraph).toBe('链表插入是 {{c1::O(1)::复杂度}} 的 #card/cloze')

    const noHint = evaluateAiCardCandidateFields({
      kind: 'cloze',
      front: '',
      back: '',
      text: '链表是 {{c1::线性表}}',
      frontMd: '',
      backMd: '',
    })
    expect(noHint.frontMd).toBe('链表是 […]')
    expect(noHint.backMd).toBe('链表是 **线性表**')

    const invalid = evaluateAiCardCandidateFields({
      kind: 'cloze',
      front: '',
      back: '',
      text: '#card\n\n```\n{{c1::a}} {{c2::b}}',
      frontMd: '',
      backMd: '',
    })
    expect(invalid.errors).toContain('挖空卡文本不能包含空行')
    expect(invalid.errors).toContain('挖空卡文本不能包含代码围栏')
    expect(invalid.errors).toContain('挖空卡文本不能包含顶层 #card 标记')
    expect(invalid.errors).toContain('挖空卡必须且只能包含一个 {{c1::...}} 标记')
  })

  it('批量评估选中数量、证据错误与同批重复', () => {
    const first = makeDraft({ index: 0 })
    const second = makeDraft({
      index: 1,
      back: '插入删除 O(1)',
    })
    const unverified = makeDraft({
      index: 2,
      front: '栈特点？',
      back: '后进先出',
      evidenceVerified: false,
      checked: true,
    })
    const result = evaluateAiCardDrafts([first, second, unverified])

    expect(result.selectedCount).toBe(2)
    expect(result.hasBlockingErrors).toBe(true)
    expect(result.errorsByIndex[2]).toContain('原文依据未在选中文字中找到，无法选择该卡片')
    expect(result.errorsByIndex[1]).toContain('与第 1 张候选卡片完全相同')
    expect(result.selections).toHaveLength(2)
    expect(result.selections[0]).toEqual({
      candidateIndex: 0,
      kind: 'basic',
      front: '链表特点？',
      back: '插入删除 O(1)',
      evidence: '插入删除 O(1)',
    })
  })

  it('生成插入成功横幅文案（含实际新增为 0）', () => {
    expect(
      formatAiCardApplyBanner({ insertedCount: 3, actualNewCount: 2, restoredCount: 1 }),
    ).toBe('已插入 3 张卡片，实际新增 2 张复习卡（恢复 1 张）')
    expect(
      formatAiCardApplyBanner({ insertedCount: 2, actualNewCount: 0, restoredCount: 0 }),
    ).toBe('已插入 2 张卡片，未新增复习卡（可能与现有卡片合并或重复）')
    expect(
      formatAiCardApplyBanner({ insertedCount: 2, actualNewCount: 0, restoredCount: 1 }),
    ).toBe('已插入 2 张卡片，未新增复习卡（可能与现有卡片合并或重复）（恢复 1 张）')
  })
})
