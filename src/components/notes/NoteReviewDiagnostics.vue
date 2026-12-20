<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import type { CardDiagnostic } from '@/types/review'
import { formatReviewDiagnostic } from '@/utils/review'

const props = defineProps<{
  diagnostics: CardDiagnostic[]
}>()

const expanded = ref(false)
const hasMore = computed(() => props.diagnostics.length > 2)
const displayed = computed(() =>
  expanded.value ? props.diagnostics : props.diagnostics.slice(0, 2),
)

watch(
  () => props.diagnostics.length,
  (length) => {
    if (length <= 2) expanded.value = false
  },
)
</script>

<template>
  <div v-if="diagnostics.length" class="review-diagnostics">
    <div class="review-diagnostics__head">
      <span class="review-diagnostics__title">
        <AppIcon name="alert" :size="12" />
        诊断（{{ diagnostics.length }}）
      </span>
      <button
        v-if="hasMore"
        type="button"
        class="review-diagnostics__toggle"
        :aria-expanded="expanded"
        @click="expanded = !expanded"
      >
        {{ expanded ? '收起' : `展开全部（${diagnostics.length}）` }}
      </button>
    </div>
    <ul class="review-diagnostics__list">
      <li
        v-for="(diagnostic, index) in displayed"
        :key="`${diagnostic.line}-${diagnostic.column}-${index}`"
        class="review-diagnostics__item"
        :class="`review-diagnostics__item--${diagnostic.severity}`"
      >
        {{ formatReviewDiagnostic(diagnostic) }}
      </li>
    </ul>
  </div>
</template>

<style scoped>
.review-diagnostics {
  margin-top: 8px;
  padding: 8px 9px;
  background: var(--color-warning-soft);
  border: 1px solid var(--color-warning-soft);
  border-radius: var(--radius-sm);
}

.review-diagnostics__head {
  display: flex;
  gap: 6px;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 4px;
}

.review-diagnostics__title {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  color: var(--color-warning);
  font-size: 10.5px;
  font-weight: 600;
}

.review-diagnostics__toggle {
  padding: 0;
  color: var(--color-accent-strong);
  font-size: 10.5px;
  background: none;
  border: none;
}

.review-diagnostics__toggle:hover {
  text-decoration: underline;
  text-underline-offset: 2px;
}

.review-diagnostics__list {
  display: flex;
  flex-direction: column;
  gap: 3px;
  max-height: 168px;
  padding-right: 2px;
  overflow-y: auto;
}

.review-diagnostics__item {
  color: var(--color-text-secondary);
  font-size: 11px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}

.review-diagnostics__item--error {
  color: var(--color-danger);
}
</style>
