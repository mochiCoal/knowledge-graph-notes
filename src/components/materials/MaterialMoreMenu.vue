<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import { materialActions, menuPlacement, type MaterialAction } from './materialMenu'

const props = defineProps<{ anchor: HTMLButtonElement; startAtEnd: boolean }>()
const emit = defineEmits<{ close: []; select: [action: MaterialAction] }>()
const menu = ref<HTMLElement>()

function position() {
  const el = menu.value
  const button = props.anchor
  if (!el || !button.isConnected) return emit('close')
  const rect = button.getBoundingClientRect()
  if (rect.bottom <= 0 || rect.top >= window.innerHeight) return emit('close')
  const fullHeight = el.scrollHeight + el.offsetHeight - el.clientHeight
  const { top, left, maxHeight } = menuPlacement(
    rect, el.offsetWidth, fullHeight, window.innerWidth, window.innerHeight,
  )
  el.style.left = left + 'px'
  el.style.top = top + 'px'
  el.style.maxHeight = maxHeight + 'px'
  const focused = document.activeElement
  if (focused instanceof HTMLElement && el.contains(focused)) {
    focused.scrollIntoView({ block: 'nearest' })
  }
}

function close(action?: MaterialAction) {
  // 在打开确认弹窗之前还原焦点，弹窗关闭后可继续操作当前资料。
  props.anchor.focus({ preventScroll: true })
  if (action) emit('select', action)
  else emit('close')
}

function outside(event: Event) {
  const target = event.target as Node
  if (!menu.value?.contains(target) && !props.anchor.contains(target)) emit('close')
}

function onScroll(event: Event) {
  if (!menu.value?.contains(event.target as Node)) close()
}

function navigate(event: KeyboardEvent) {
  if (event.key === 'Escape' || event.key === 'Tab') {
    if (event.key === 'Escape') event.preventDefault()
    close()
    return
  }
  const buttons = menu.value!.querySelectorAll('button')
  const current = Array.from(buttons).indexOf(event.target as HTMLButtonElement)
  let next: number
  switch (event.key) {
    case 'ArrowUp': next = (current + buttons.length - 1) % buttons.length; break
    case 'ArrowDown': next = (current + 1) % buttons.length; break
    case 'Home': next = 0; break
    case 'End': next = buttons.length - 1; break
    default: return
  }
  event.preventDefault()
  buttons[next].focus()
}

function dismiss() {
  emit('close')
}

onMounted(() => {
  position()
  const buttons = menu.value!.querySelectorAll('button')
  buttons[props.startAtEnd ? buttons.length - 1 : 0].focus()
  document.addEventListener('pointerdown', outside, true)
  document.addEventListener('focusin', outside, true)
  document.addEventListener('scroll', onScroll, true)
  window.addEventListener('resize', position)
  window.addEventListener('blur', dismiss)
})

onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', outside, true)
  document.removeEventListener('focusin', outside, true)
  document.removeEventListener('scroll', onScroll, true)
  window.removeEventListener('resize', position)
  window.removeEventListener('blur', dismiss)
})
</script>

<template>
  <Teleport to="body">
    <div
      ref="menu"
      class="material-menu"
      role="menu"
      :aria-labelledby="anchor.id"
      @keydown="navigate"
    >
      <template v-for="item in materialActions" :key="item.value">
        <div v-if="['export', 'rebuild', 'trash'].includes(item.value)" role="separator" />
        <button
          type="button"
          role="menuitem"
          tabindex="-1"
          :class="{ danger: item.value === 'trash' }"
          @click="close(item.value)"
        >
          <AppIcon :name="item.icon" :size="17" :stroke-width="1.7" />
          <span>{{ item.label }}</span>
        </button>
      </template>
    </div>
  </Teleport>
</template>

<style scoped>
.material-menu {
  position: fixed;
  z-index: 150;
  width: min(224px, 100vw - 16px);
  padding: 6px;
  overflow-y: auto;
  overscroll-behavior: contain;
  scroll-padding-block: 6px;
  background: var(--color-surface);
  color: var(--color-text);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
  box-shadow: var(--shadow-md), var(--shadow-pop);
}
[role='separator'] {
  height: 1px;
  margin: 5px 10px;
  background: var(--color-border);
}
button {
  display: flex;
  align-items: center;
  gap: 11px;
  width: 100%;
  padding: 8px 11px;
  border: 0;
  border-radius: var(--radius-md);
  background: transparent;
  font-size: 14px;
  line-height: 1.5;
  text-align: left;
  overflow-wrap: anywhere;
  transition: color var(--transition-fast), background-color var(--transition-fast);
}
button .app-icon {
  color: var(--color-text-muted);
}
button:hover,
button:focus-visible {
  background: var(--color-accent-soft);
  color: var(--color-accent-strong);
}
button:focus-visible {
  outline: 2px solid currentColor;
  outline-offset: -2px;
}
button.danger {
  color: var(--color-danger);
}
button.danger:is(:hover, :focus-visible) {
  background: var(--color-danger-soft);
}
button:is(:hover, :focus-visible, .danger) .app-icon {
  color: inherit;
}
</style>
