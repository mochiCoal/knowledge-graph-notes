<script lang="ts">
import { reactive } from 'vue'

/**
 * Teleport 的挂载顺序可能与弹窗打开顺序不同，显示层级和键盘交互共用这个栈。
 */
const openStack = reactive<symbol[]>([])
</script>

<script setup lang="ts">
import { nextTick, ref, onBeforeUnmount, onMounted, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'

const props = withDefaults(
  defineProps<{
    open: boolean
    title: string
    /** 卡片最大宽度 */
    width?: number
    reader?: boolean
  }>(),
  {
    width: 460,
  },
)

const emit = defineEmits<{ close: [] }>()

const modalId = Symbol('modal')

const card = ref<HTMLElement | null>(null)
let trigger: HTMLElement | null = null

function syncOpenState(open: boolean): void {
  const index = openStack.indexOf(modalId)
  if (open && index === -1) {
    trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null
    openStack.push(modalId)
    void nextTick(() => {
      if (openStack[openStack.length - 1] === modalId && !card.value?.contains(document.activeElement)) {
        card.value?.focus()
      }
    })
  }
  if (!open && index !== -1) {
    const top = index === openStack.length - 1
    openStack.splice(index, 1)
    const target = trigger
    if (top) void nextTick(() => target?.focus({ preventScroll: true }))
  }
}

watch(() => props.open, syncOpenState, { immediate: true })

// 只有位于栈顶（最上层）的弹窗才响应 Esc，
// 避免按一次 Esc 关掉所有弹窗、或关闭根本没打开的弹窗。
function onKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.defaultPrevented) return
  if (openStack[openStack.length - 1] !== modalId) return
  // 关闭后下层弹窗可能在同一次按键事件中成为栈顶。
  event.preventDefault()
  emit('close')
}

onMounted(() => document.addEventListener('keydown', onKeydown))
onBeforeUnmount(() => {
  document.removeEventListener('keydown', onKeydown)
  syncOpenState(false)
})
</script>

<template>
  <Teleport to="body">
    <Transition name="modal">
      <div
        v-if="open"
        class="modal-backdrop"
        :style="{ zIndex: 200 + openStack.indexOf(modalId) }"
        :inert="openStack[openStack.length - 1] !== modalId"
        @mousedown.self="emit('close')"
      >
        <div
          ref="card"
          tabindex="-1"
          class="modal-card"
          :class="{ 'modal-reader': reader }"
          role="dialog"
          aria-modal="true"
          :aria-label="title"
          :style="{ maxWidth: `${width}px` }"
        >
          <header class="modal-header">
            <h2 :title="title">{{ title }}</h2>
            <slot name="header-actions" />
            <button type="button" class="icon-button" aria-label="关闭" @click="emit('close')">
              <AppIcon name="x" :size="16" />
            </button>
          </header>

          <div class="modal-body">
            <slot />
          </div>

          <footer v-if="$slots.footer" class="modal-footer">
            <slot name="footer" />
          </footer>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.modal-backdrop {
  position: fixed;
  inset: 0;
  display: grid;
  place-items: center;
  padding: 24px;
  background: var(--color-overlay);
  backdrop-filter: blur(6px);
}

.modal-card {
  /* 只有弹窗内的表单和嵌套面板跟随弹窗底色，不改变页面表单。 */
  --color-surface-raised: var(--color-surface);
  accent-color: var(--color-accent);
  display: flex;
  flex-direction: column;
  min-width: 0;
  width: 100%;
  max-height: calc(100dvh - 48px);
  overflow: hidden;
  background: var(--color-surface);
  border: 1px solid var(--color-border-strong);
  border-radius: var(--radius-xl);
  box-shadow: var(--shadow-pop);
}

.modal-header {
  display: flex;
  flex: 0 0 auto;
  gap: 12px;
  align-items: center;
  justify-content: space-between;
  padding: 16px 20px 0;
}

.modal-header h2 {
  min-width: 0;
  overflow-wrap: anywhere;
  font-size: 15px;
  font-weight: 600;
  letter-spacing: -0.01em;
}

.modal-body {
  padding: 14px 20px 20px;
  overflow-y: auto;
}

.modal-reader {
  height: calc(100dvh - 48px);
}

.modal-reader .modal-header {
  padding: 8px 14px;
  border-bottom: 1px solid var(--color-border);
}

.modal-reader h2 {
  flex: 1;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.modal-reader .modal-body {
  flex: 1;
  display: flex;
  flex-direction: column;
  padding: 0;
  overflow: hidden;
}

.modal-footer {
  display: flex;
  flex: 0 0 auto;
  flex-wrap: wrap;
  gap: 8px;
  justify-content: flex-end;
  padding: 14px 20px 18px;
  border-top: 1px solid var(--color-border);
}

.modal-enter-active,
.modal-leave-active {
  transition: opacity 160ms ease;
}

.modal-enter-active .modal-card,
.modal-leave-active .modal-card {
  transition:
    transform 200ms cubic-bezier(0.16, 1, 0.3, 1),
    opacity 160ms ease;
}

.modal-enter-from,
.modal-leave-to {
  opacity: 0;
}

.modal-enter-from .modal-card,
.modal-leave-to .modal-card {
  opacity: 0;
  transform: translateY(12px) scale(0.97);
}

@media (max-width: 520px) {
  .modal-backdrop {
    padding: 16px;
  }

  .modal-card {
    max-height: calc(100dvh - 32px);
  }
}
</style>
