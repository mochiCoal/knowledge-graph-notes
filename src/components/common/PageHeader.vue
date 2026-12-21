<script setup lang="ts">
defineProps<{
  /** 页面标题 */
  title: string
  /** 页面说明，可选 */
  description?: string
}>()
</script>

<template>
  <header class="page-header">
    <div class="page-header__text">
      <h1 class="page-header__title">{{ title }}</h1>
      <p v-if="description" class="page-header__description">{{ description }}</p>
    </div>

    <div v-if="$slots.actions" class="page-header__actions">
      <slot name="actions" />
    </div>
  </header>
</template>

<style scoped>
.page-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
}

.page-header__text {
  display: flex;
  flex: 1 1 185px;
  flex-direction: column;
  gap: 6px;
  overflow-wrap: anywhere;
  min-width: 0;
}

.page-header__title {
  font-size: var(--font-page);
  font-weight: 700;
  line-height: 1.5;
  letter-spacing: -0.025em;
}

.page-header__description {
  max-width: 640px;
  color: var(--color-text-secondary);
  font-size: 13px;
  line-height: 1.65;
}

.page-header__actions {
  display: flex;
  flex-wrap: wrap;
  max-width: 100%;
  align-items: center;
  gap: 8px;
}

@container page (max-width: 460px) {
  .page-header__actions {
    width: 100%;
  }
}
</style>
