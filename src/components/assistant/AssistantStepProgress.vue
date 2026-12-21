<script setup lang="ts">
import { ref } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import {
  stepKindLabel,
  stepStatusLabel,
  type AgentStepEntry,
  type AgentStepSummary,
} from '@/utils/assistantSteps'

const props = defineProps<{
  steps: AgentStepEntry[]
  summary: AgentStepSummary
}>()

const detailsOpen = ref(false)
</script>

<template>
  <div v-if="props.summary.hasSteps" class="step-progress" aria-label="整理步骤进度">
    <button
      type="button"
      class="step-progress__summary"
      :aria-expanded="detailsOpen"
      @click="detailsOpen = !detailsOpen"
    >
      <span v-if="props.summary.working" class="spinner step-progress__spinner" aria-hidden="true" />
      <AppIcon v-else name="check" :size="14" class="step-progress__done-icon" />
      <span class="step-progress__text">{{ props.summary.label }}</span>
      <span class="step-progress__toggle-hint">{{ detailsOpen ? '收起明细' : '展开明细' }}</span>
      <AppIcon
        name="chevron-right"
        :size="13"
        class="step-progress__chevron"
        :class="{ 'is-open': detailsOpen }"
      />
    </button>

    <ol v-if="detailsOpen" class="step-progress__details">
      <li
        v-for="step in props.steps"
        :key="step.key"
        class="step-progress__item"
        :class="`step-progress__item--${step.status}`"
      >
        <div class="step-progress__item-head">
          <span class="step-progress__index">#{{ step.stepIndex }}</span>
          <span class="step-progress__kind">{{ stepKindLabel(step.kind) }}</span>
          <code class="step-progress__name">{{ step.name }}</code>
          <span class="step-progress__status" :class="`step-progress__status--${step.status}`">
            {{ stepStatusLabel(step.status) }}
          </span>
        </div>
        <p class="step-progress__item-summary">{{ step.summary }}</p>
      </li>
    </ol>
  </div>
</template>

<style scoped>
.step-progress {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  max-height: 42%;
  overflow-y: auto;
  background: var(--color-surface);
  border-top: 1px solid var(--color-border);
}

.step-progress__summary {
  display: flex;
  gap: 7px;
  align-items: center;
  width: 100%;
  min-width: 0;
  padding: 8px 16px;
  color: var(--color-text-secondary);
  font-size: 11.5px;
  line-height: 1.5;
  text-align: left;
  cursor: pointer;
  background: transparent;
  border: 0;
}

.step-progress__summary:hover {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.step-progress__spinner {
  flex: 0 0 auto;
  width: 13px;
  height: 13px;
}

.step-progress__done-icon {
  flex: 0 0 auto;
  color: var(--color-success);
}

.step-progress__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.step-progress__toggle-hint {
  flex: 0 0 auto;
  color: var(--color-text-muted);
  font-size: 11px;
}

.step-progress__chevron {
  flex: 0 0 auto;
  color: var(--color-text-muted);
  transition: transform var(--transition-fast);
}

.step-progress__chevron.is-open {
  transform: rotate(90deg);
}

.step-progress__details {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0 16px 10px;
  list-style: none;
}

.step-progress__item {
  padding: 6px 8px;
  background: var(--color-bg);
  border: 1px solid var(--color-border);
  border-left: 3px solid var(--color-border-strong);
  border-radius: var(--radius-sm);
}

.step-progress__item--running {
  border-left-color: var(--color-accent);
}

.step-progress__item--done {
  border-left-color: var(--color-success);
}

.step-progress__item--failed {
  border-left-color: var(--color-danger);
}

.step-progress__item-head {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 7px;
  align-items: center;
  min-width: 0;
  font-size: 11px;
}

.step-progress__index {
  color: var(--color-text-muted);
  font-family: var(--font-mono);
  font-size: 10.5px;
}

.step-progress__kind {
  color: var(--color-text-secondary);
}

.step-progress__name {
  padding: 0 5px;
  color: var(--color-text);
  font-family: var(--font-mono);
  font-size: 10.5px;
  background: var(--color-surface-soft);
  border-radius: 4px;
  overflow-wrap: anywhere;
}

.step-progress__status {
  margin-left: auto;
  font-size: 10.5px;
  font-weight: 600;
}

.step-progress__status--running {
  color: var(--color-accent);
}

.step-progress__status--done {
  color: var(--color-success);
}

.step-progress__status--failed {
  color: var(--color-danger);
}

.step-progress__item-summary {
  margin: 4px 0 0;
  color: var(--color-text-secondary);
  font-size: 11px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

@container chat (max-width: 520px) {
  .step-progress__summary {
    padding: 7px 12px;
  }

  .step-progress__details {
    padding: 0 12px 8px;
  }

  .step-progress__toggle-hint {
    display: none;
  }
}
</style>
