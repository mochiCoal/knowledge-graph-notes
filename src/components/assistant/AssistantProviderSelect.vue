<script setup lang="ts">
import { computed } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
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

function providerLabel(provider: InferenceProvider) {
  return `${provider.label} · ${provider.model}`
}

const selectedLabel = computed(() => {
  const provider = props.providers.find((item) => item.id === props.modelValue)
  return provider ? providerLabel(provider) : undefined
})
</script>

<template>
  <div class="provider-select">
    <span v-if="loading || saving" class="spinner provider-select__spinner" aria-hidden="true" />
    <AppIcon v-else name="sparkles" :size="14" class="provider-select__icon" />
    <FilterSelect
      class="provider-select__control"
      :model-value="props.modelValue ?? ''"
      :title="selectedLabel"
      :disabled="props.disabled || props.loading || props.saving || props.providers.length === 0"
      aria-label="对话模型"
      @update:model-value="emit('update:modelValue', $event)"
    >
      <!-- 列表异步载入时替换占位项，让原生 selectedcontent 同步更新。 -->
      <option v-if="props.providers.length" value="" disabled hidden>选择对话模型</option>
      <option v-else value="" disabled hidden>暂无可用对话模型</option>
      <option v-for="provider in props.providers" :key="provider.id" :value="provider.id">
        {{ providerLabel(provider) }}
      </option>
    </FilterSelect>
  </div>
</template>

<style scoped>
.provider-select {
  position: relative;
  display: inline-flex;
  align-items: center;
  min-width: 0;
  max-width: 276px;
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
  height: 34px;
  padding-left: 31px;
  font-size: 12px;
}

.provider-select__control::picker(select) {
  position-area: block-end span-inline-start;
  position-try-fallbacks: flip-block;
  min-width: min(100vw - 16px, anchor-size(width));
  margin-inline-end: 0;
}

.provider-select__control:disabled {
  cursor: not-allowed;
  opacity: 0.65;
}

@container chat (max-width: 520px) {
  .provider-select {
    max-width: 190px;
  }
}
</style>
