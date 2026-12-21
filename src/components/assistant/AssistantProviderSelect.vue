<script setup lang="ts">
import AppIcon from '@/components/common/AppIcon.vue'
import type { InferenceProvider } from '@/types/rag'

const props = defineProps<{
  modelValue: string | null
  providers: InferenceProvider[]
  loading?: boolean
  saving?: boolean
  disabled?: boolean
}>()

const emit = defineEmits<{
  'update:modelValue': [providerId: string]
}>()

function onChange(event: Event) {
  emit('update:modelValue', (event.target as HTMLSelectElement).value)
}
</script>

<template>
  <label class="provider-select" :class="{ 'is-loading': loading || saving }">
    <span v-if="loading || saving" class="spinner provider-select__spinner" aria-hidden="true" />
    <AppIcon v-else name="sparkles" :size="14" class="provider-select__icon" />
    <select
      class="provider-select__control"
      :value="props.modelValue ?? ''"
      :disabled="props.disabled || props.loading || props.saving || props.providers.length === 0"
      aria-label="对话模型"
      @change="onChange"
    >
      <option value="" disabled>
        {{ props.providers.length > 0 ? '选择对话模型' : '暂无可用对话模型' }}
      </option>
      <option v-for="provider in props.providers" :key="provider.id" :value="provider.id">
        {{ provider.label }} · {{ provider.model }}
      </option>
    </select>
    <AppIcon name="chevron-right" :size="14" class="provider-select__chevron" />
  </label>
</template>

<style scoped>
.provider-select {
  position: relative;
  display: inline-flex;
  align-items: center;
  min-width: 0;
  max-width: 260px;
  height: 34px;
  color: var(--color-text-secondary);
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    border-color var(--transition-fast),
    background-color var(--transition-fast);
}

.provider-select:hover {
  background: var(--color-surface-hover);
}

.provider-select:focus-within {
  border-color: var(--color-accent-border);
}

.provider-select.is-loading {
  opacity: 0.8;
}

.provider-select__icon,
.provider-select__spinner {
  position: absolute;
  left: 10px;
  z-index: 1;
  flex: 0 0 auto;
  color: var(--color-text-muted);
  pointer-events: none;
}

.provider-select__spinner {
  width: 13px;
  height: 13px;
}

.provider-select__control {
  width: 100%;
  min-width: 0;
  height: 100%;
  padding: 0 30px 0 31px;
  overflow: hidden;
  color: var(--color-text);
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
  appearance: none;
  cursor: pointer;
  background: transparent;
  border: 0;
  outline: none;
}

.provider-select__control:disabled {
  cursor: not-allowed;
  opacity: 0.65;
}

.provider-select__chevron {
  position: absolute;
  right: 9px;
  color: var(--color-text-muted);
  pointer-events: none;
  transform: rotate(90deg);
}

@container chat (max-width: 520px) {
  .provider-select {
    max-width: 190px;
  }
}
</style>
