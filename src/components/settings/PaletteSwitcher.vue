<script setup lang="ts">
import AppIcon from '@/components/common/AppIcon.vue'
import { PALETTE_OPTIONS } from '@/services/theme'
import { useThemeStore } from '@/stores/theme'

const theme = useThemeStore()
</script>

<template>
  <div class="palette-switcher" role="group" aria-label="界面配色">
    <button
      v-for="option in PALETTE_OPTIONS"
      :key="option.value"
      type="button"
      :aria-pressed="theme.palette === option.value"
      @click="theme.setPalette(option.value)"
    >
      <span class="swatch" :style="{ background: 'var(--palette-' + option.value + ')' }">
        <AppIcon v-if="theme.palette === option.value" name="check" :size="12" :stroke-width="3" />
      </span>
      {{ option.label }}
    </button>
  </div>
</template>

<style scoped>
.palette-switcher {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 8px;
}

button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  padding: 7px 12px;
  font-size: 13px;
  color: var(--color-text-secondary);
  background: var(--color-surface);
  border: 1px solid var(--color-border-strong);
  border-radius: var(--radius-lg);
}

button:hover {
  background: var(--color-surface-hover);
}

button[aria-pressed='true'] {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent);
}

.swatch {
  display: grid;
  place-items: center;
  width: 16px;
  height: 16px;
  color: var(--color-accent-contrast);
  border-radius: 50%;
}

@container settings (max-width: 400px) {
  .palette-switcher {
    width: 100%;
    grid-template-columns: repeat(2, 1fr);
  }
}
</style>
