// @vitest-environment web-node
import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive, ref } from 'vue'
import EditorFindBar from '@/components/notes/EditorFindBar.vue'
import { allNodes, createFakeNode, renderer, type FakeNode } from '@/test/webNodeRenderer'

function findByAriaLabel(root: FakeNode, tag: string, label: string): FakeNode {
  const node = allNodes(root).find(
    (item) => item.type === tag && item.props['aria-label'] === label,
  )
  if (!node) throw new Error(`未找到节点：${tag}[aria-label=${label}]`)
  return node
}

function keyEvent(key: string, extra: Record<string, unknown> = {}) {
  return {
    key,
    shiftKey: false,
    isComposing: false,
    defaultPrevented: false,
    propagationStopped: false,
    preventDefault() {
      this.defaultPrevented = true
    },
    stopPropagation() {
      this.propagationStopped = true
    },
    ...extra,
  }
}

describe('EditorFindBar', () => {
  const cleanups: Array<() => void> = []

  afterEach(() => {
    while (cleanups.length) cleanups.pop()?.()
  })

  function mountBar(initial: Record<string, unknown> = {}) {
    const state = reactive({
      query: 'foo',
      replacement: 'bar',
      caseSensitive: false,
      matchCount: 3,
      activeIndex: 1,
      notice: '',
      ...initial,
    })
    const emits: string[] = []
    const barRef = ref<InstanceType<typeof EditorFindBar> | null>(null)
    const App = defineComponent({
      setup() {
        return () =>
          h(EditorFindBar, {
            ref: barRef,
            ...state,
            'onUpdate:query': (v: string) => {
              emits.push(`query:${v}`)
              state.query = v
            },
            'onUpdate:replacement': (v: string) => {
              emits.push(`replacement:${v}`)
              state.replacement = v
            },
            'onUpdate:caseSensitive': (v: boolean) => {
              emits.push(`case:${String(v)}`)
              state.caseSensitive = v
            },
            onPrevious: () => emits.push('previous'),
            onNext: () => emits.push('next'),
            'onReplace-current': () => emits.push('replace-current'),
            'onReplace-all': () => emits.push('replace-all'),
            onClose: () => emits.push('close'),
          })
      },
    })
    const root = createFakeNode('root')
    const app = renderer.createApp(App)
    app.mount(root)
    cleanups.push(() => app.unmount())
    return { root, state, emits, barRef }
  }

  it('显示控件、计数文案、aria 标签与空查询禁用规则', () => {
    const empty = mountBar({ query: '', matchCount: 0, activeIndex: -1 })
    const textNodes = allNodes(empty.root)
      .map((node) => node.text)
      .filter(Boolean)
      .join('|')
    expect(textNodes).toContain('共 0 项')
    expect(
      (findByAriaLabel(empty.root, 'button', '替换当前') as FakeNode).props.disabled,
    ).toBe(true)
    expect(
      (findByAriaLabel(empty.root, 'button', '全部替换') as FakeNode).props.disabled,
    ).toBe(true)
    expect(
      (findByAriaLabel(empty.root, 'button', '上一个匹配') as FakeNode).props.disabled,
    ).toBe(true)

    const none = mountBar({ query: 'abc', matchCount: 0, activeIndex: -1 })
    expect(allNodes(none.root).some((n) => n.text === '无匹配结果')).toBe(true)
    expect(
      (findByAriaLabel(none.root, 'button', '替换当前') as FakeNode).props.disabled,
    ).toBe(true)

    const has = mountBar({ query: 'foo', matchCount: 5, activeIndex: 1 })
    expect(allNodes(has.root).some((n) => n.text === '第 2 项，共 5 项')).toBe(true)
    expect(
      (findByAriaLabel(has.root, 'button', '替换当前') as FakeNode).props.disabled,
    ).toBe(false)
    expect(
      (findByAriaLabel(has.root, 'button', '全部替换') as FakeNode).props.disabled,
    ).toBe(false)
    expect(findByAriaLabel(has.root, 'input', '查找内容')).toBeTruthy()
    expect(findByAriaLabel(has.root, 'input', '替换内容')).toBeTruthy()
    expect(findByAriaLabel(has.root, 'input', '区分大小写')).toBeTruthy()
  })

  it('输入与按钮事件透传，替换当前与全部替换只在有匹配时响应', async () => {
    const { root, emits, state } = mountBar()
    const query = findByAriaLabel(root, 'input', '查找内容')
    const replacement = findByAriaLabel(root, 'input', '替换内容')
    const caseBox = findByAriaLabel(root, 'input', '区分大小写')

    ;(query.props.onInput as (e: unknown) => void)({ target: { value: '新词' } })
    await nextTick()
    ;(replacement.props.onInput as (e: unknown) => void)({ target: { value: '新值' } })
    ;(caseBox.props.onChange as (e: unknown) => void)({ target: { checked: true } })
    expect(state.query).toBe('新词')
    expect(state.replacement).toBe('新值')
    expect(state.caseSensitive).toBe(true)

    ;(findByAriaLabel(root, 'button', '上一个匹配').props.onClick as () => void)()
    ;(findByAriaLabel(root, 'button', '下一个匹配').props.onClick as () => void)()
    ;(findByAriaLabel(root, 'button', '替换当前').props.onClick as () => void)()
    ;(findByAriaLabel(root, 'button', '全部替换').props.onClick as () => void)()
    ;(findByAriaLabel(root, 'button', '关闭查找替换').props.onClick as () => void)()

    expect(emits).toEqual([
      'query:新词',
      'replacement:新值',
      'case:true',
      'previous',
      'next',
      'replace-current',
      'replace-all',
      'close',
    ])
  })

  it('Enter / Shift+Enter 循环导航，输入法组合期间不触发', () => {
    const { root, emits } = mountBar()
    const query = findByAriaLabel(root, 'input', '查找内容')
    const replacement = findByAriaLabel(root, 'input', '替换内容')

    const enter = keyEvent('Enter')
    ;(query.props.onKeydown as (e: unknown) => void)(enter)
    expect(enter.defaultPrevented).toBe(true)
    const shiftEnter = keyEvent('Enter', { shiftKey: true })
    ;(query.props.onKeydown as (e: unknown) => void)(shiftEnter)
    const imeEnter = keyEvent('Enter', { isComposing: true })
    ;(query.props.onKeydown as (e: unknown) => void)(imeEnter)
    const keyCodeEnter = keyEvent('Enter', { keyCode: 229 })
    ;(query.props.onKeydown as (e: unknown) => void)(keyCodeEnter)
    expect(imeEnter.defaultPrevented).toBe(false)

    ;(replacement.props.onKeydown as (e: unknown) => void)(keyEvent('Enter'))
    ;(replacement.props.onKeydown as (e: unknown) => void)(keyEvent('Enter', { shiftKey: true }))
    ;(replacement.props.onKeydown as (e: unknown) => void)(keyEvent('Enter', { isComposing: true }))

    expect(emits).toEqual(['next', 'previous', 'replace-current', 'previous'])
  })

  it('查找条内 Esc 关闭并阻止冒泡（抽屉不关），输入法组合 Esc 只阻止冒泡不关闭', () => {
    const { root, emits } = mountBar()
    const bar = root.children[0]
    const barKeydown = bar.props.onKeydown as (e: unknown) => void

    const esc = keyEvent('Escape')
    barKeydown(esc)
    expect(esc.propagationStopped).toBe(true)
    expect(esc.defaultPrevented).toBe(true)
    expect(emits).toEqual(['close'])

    emits.length = 0
    const imeEsc = keyEvent('Escape', { isComposing: true })
    barKeydown(imeEsc)
    expect(imeEsc.propagationStopped).toBe(true)
    expect(emits).toEqual([])
  })

  it('focusInput 聚焦查找输入框且缺少 focus 方法时不抛错', () => {
    const { root, barRef } = mountBar()
    const query = findByAriaLabel(root, 'input', '查找内容')
    const focus = vi.fn()
    query.focus = focus
    barRef.value?.focusInput()
    expect(focus).toHaveBeenCalledTimes(1)

    Reflect.set(query, 'focus', undefined)
    expect(() => barRef.value?.focusInput()).not.toThrow()
  })
})
