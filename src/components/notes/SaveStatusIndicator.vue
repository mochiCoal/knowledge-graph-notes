<script setup lang="ts">
import AppIcon from '@/components/common/AppIcon.vue'
import { computed } from 'vue'
import { formatTime } from '@/utils/format'
import type { SaveStatus } from '@/types'

const props = defineProps<{
  status: SaveStatus
  savedAt: Date | null
}>()

const emit = defineEmits<{ retry: [] }>()

const label = computed(() => {
  switch (props.status) {
    case 'dirty':
      return '未保存'
    case 'saving':
      return '保存中'
    case 'saved':
      return '已保存'
    case 'error':
      return '保存失败'
    default:
      return ''
  }
})

const time = computed(() =>
  props.status === 'saved' && props.savedAt ? formatTime(props.savedAt) : '',
)
</script>

<template>
  <span
    v-if="label"
    class="save-status"
    :class="`save-status--${status}`"
    role="status"
    aria-live="polite"
  >
    <span v-if="status === 'saving'" class="spinner" aria-hidden="true" />
    <AppIcon v-else :name="status === 'saved' ? 'check' : status === 'error' ? 'alert' : 'pencil'" :size="14" />
    <span>{{ label }}</span>
    <span v-if="time" class="save-status__time">{{ time }}</span>
    <button
      v-if="status === 'error'"
      type="button"
      class="save-status__retry"
      @click="emit('retry')"
    >
      重试
    </button>
  </span>
</template>

<style scoped>
.save-status {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 5px;
  align-items: center;
  color: var(--color-text-muted);
  font-size: 11.5px;
  white-space: nowrap;
}

.save-status--saving {
  color: var(--color-accent);
}

.save-status--saved {
  color: var(--color-success);
}

.save-status--error {
  color: var(--color-danger);
}

.save-status__time {
  color: var(--color-text-muted);
}

.save-status__retry {
  padding: 0;
  color: var(--color-accent);
  font-size: 11.5px;
  text-decoration: underline;
  background: none;
  border: none;
}

@container (max-width: 880px) {
  .save-status__time { display: none; }
}
</style>
