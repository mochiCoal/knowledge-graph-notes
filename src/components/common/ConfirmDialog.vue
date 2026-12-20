<script setup lang="ts">
import BaseModal from './BaseModal.vue'

const props = withDefaults(
  defineProps<{
    open: boolean
    title: string
    message: string
    confirmText?: string
    confirmTone?: 'danger' | 'primary'
    busy?: boolean
  }>(),
  {
    confirmText: '删除',
    confirmTone: 'danger',
    busy: false,
  },
)

const emit = defineEmits<{ cancel: []; confirm: [] }>()

function requestCancel(): void {
  if (props.busy) return
  emit('cancel')
}
</script>

<template>
  <BaseModal :open="open" :title="title" :width="420" @close="requestCancel">
    <p class="confirm-message">{{ message }}</p>

    <template #footer>
      <button type="button" class="ghost-button" :disabled="busy" @click="requestCancel">
        取消
      </button>
      <button
        type="button"
        :class="confirmTone === 'primary' ? 'primary-button' : 'danger-button'"
        :disabled="busy"
        @click="emit('confirm')"
      >
        {{ busy ? '处理中…' : confirmText }}
      </button>
    </template>
  </BaseModal>
</template>

<style scoped>
.confirm-message {
  color: var(--color-text-secondary);
  font-size: 13px;
  line-height: 1.7;
  overflow-wrap: anywhere;
  white-space: pre-line;
}
</style>
