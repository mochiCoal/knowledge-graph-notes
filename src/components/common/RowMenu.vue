<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef } from 'vue'
import AppIcon from './AppIcon.vue'
import type { IconName } from './icons'

export interface RowMenuAction {
  label: string
  title?: string
  icon: IconName
  run: () => void
  disabled?: boolean
  danger?: boolean
}

const menu = ref<HTMLElement | null>(null)
// 笔记保存状态、复习计数在展开期间也可能变化。
type ActionSource = RowMenuAction[] | (() => RowMenuAction[])
const source = shallowRef<ActionSource>([])
const actions = computed(() => typeof source.value === 'function' ? source.value() : source.value)
let trigger: HTMLElement | null = null

function dismiss() {
  if (!trigger) return
  source.value = []
  trigger?.setAttribute('aria-expanded', 'false')
  trigger = null
  document.removeEventListener('pointerdown', outside, true)
  document.removeEventListener('scroll', dismiss, true)
  window.removeEventListener('resize', dismiss)
}

function outside(event: PointerEvent) {
  const target = event.target as Node
  if (!menu.value?.contains(target) && !trigger?.contains(target)) dismiss()
}

function close() {
  const button = trigger
  dismiss()
  button?.focus({ preventScroll: true })
}

async function open(event: MouseEvent, items: ActionSource) {
  const row = event.currentTarget as HTMLElement
  const button = row.querySelector<HTMLElement>('[aria-haspopup="menu"]') ?? row
  if (event.type === 'click' && button === trigger) return close()
  dismiss()
  const rect = button.getBoundingClientRect()
  const atPointer = event.type === 'contextmenu' && Boolean(event.clientX || event.clientY)
  source.value = items
  trigger = button
  button.setAttribute('aria-expanded', 'true')
  await nextTick()
  if (!menu.value || trigger !== button) return
  const { offsetWidth: width, offsetHeight: height } = menu.value
  const x = atPointer ? event.clientX : rect.right - width
  const y = atPointer ? event.clientY : rect.bottom + 4
  const above = (atPointer ? event.clientY : rect.top) - height - 4
  menu.value.style.left = Math.max(8, Math.min(x, innerWidth - width - 8)) + 'px'
  menu.value.style.top = Math.max(8, y + height + 8 > innerHeight ? above : y) + 'px'
  menu.value.querySelector<HTMLButtonElement>('button:enabled')?.focus({ preventScroll: true })
  document.addEventListener('pointerdown', outside, true)
  document.addEventListener('scroll', dismiss, true)
  window.addEventListener('resize', dismiss)
}

function navigate(event: KeyboardEvent) {
  if (event.key === 'Escape' || event.key === 'Tab') {
    if (event.key === 'Escape') event.preventDefault()
    close()
    return
  }
  if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return
  event.preventDefault()
  const buttons = Array.from(menu.value!.querySelectorAll<HTMLButtonElement>('button:enabled'))
  const current = buttons.indexOf(event.target as HTMLButtonElement)
  let index = current + (event.key === 'ArrowDown' ? 1 : -1)
  if (event.key === 'Home') index = 0
  if (event.key === 'End') index = buttons.length - 1
  buttons[(index + buttons.length) % buttons.length]?.focus()
}

onBeforeUnmount(dismiss)
defineExpose({ open })
</script>

<template>
  <Teleport v-if="actions.length" to="body">
    <div ref="menu" role="menu" :aria-label="trigger?.getAttribute('aria-label') || '更多操作'" class="row-menu" @keydown="navigate">
      <button
        v-for="item in actions"
        :key="item.label"
        type="button"
        role="menuitem"
        tabindex="-1"
        :title="item.title"
        :disabled="item.disabled"
        :class="{ danger: item.danger }"
        @click="close(); item.run()"
      >
        <AppIcon :name="item.icon" :size="15" />
        {{ item.label }}
      </button>
    </div>
  </Teleport>
</template>

<style scoped>
.row-menu {
  position: fixed;
  z-index: 1000;
  min-width: 158px;
  padding: 5px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  box-shadow: var(--shadow-md);
}
button {
  display: flex;
  width: 100%;
  align-items: center;
  gap: 10px;
  padding: 7px 10px;
  background: none;
  border: 0;
  font-size: 13px;
  border-radius: var(--radius-sm);
}
button:hover, button:focus-visible { background: var(--color-surface-hover); outline-offset: -2px; }
button:disabled { opacity: 0.55; cursor: wait; }
.danger { color: var(--color-danger); }
</style>
