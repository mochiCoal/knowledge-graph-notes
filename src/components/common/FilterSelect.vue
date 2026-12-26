<script setup lang="ts">
defineProps<{ modelValue: string | number }>()
const emit = defineEmits<{ 'update:modelValue': [value: string] }>()

function onChange(event: Event) {
  emit('update:modelValue', (event.target as HTMLSelectElement).value)
}
</script>

<template>
  <select class="filter-select" :value="modelValue" @change="onChange">
    <!-- 使用动态标签，让 Vue 按原生可定制 select 的结构渲染选中值。 -->
    <component is="button" type="button">
      <component is="selectedcontent" />
    </component>
    <slot />
  </select>
</template>

<style>
/* 保留原生单选、焦点与键盘行为，旧版 WebView 使用系统选择框。 */
.filter-select > button {
  display: none;
}

/* 工具栏筛选独立于表单 .select，各页面只需按相邻控件调整尺寸。 */
.filter-select {
  min-width: 0;
  height: 32px;
  padding: 0 9px;
  color: var(--color-text-secondary);
  font-size: 13px;
  line-height: 1.4;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  cursor: pointer;
  text-overflow: ellipsis;
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.filter-select:hover {
  background-color: var(--color-surface-soft);
  border-color: var(--color-border-strong);
  color: var(--color-text);
}

.filter-select:is(:focus-visible, :open) {
  background-color: var(--color-accent-soft);
  border-color: var(--color-accent-border);
  color: var(--color-accent-strong);
}

.filter-select:focus-visible {
  outline: 2px solid var(--color-accent);
  outline-offset: 2px;
}

@supports (appearance: base-select) and selector(select::picker(select)) {
  .filter-select,
  .filter-select::picker(select) {
    appearance: base-select;
  }

  .filter-select {
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    overflow: hidden;
    white-space: nowrap;
  }

  .filter-select > button {
    all: unset;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .filter-select::picker-icon {
    content: '';
    flex: none;
    width: 6px;
    height: 6px;
    margin: 0 3px 3px;
    color: var(--color-text-muted);
    border: solid currentColor;
    border-width: 0 1.5px 1.5px 0;
    rotate: 45deg;
    transition: rotate var(--transition-fast);
  }

  .filter-select:open::picker-icon {
    color: var(--color-accent-strong);
    rotate: 225deg;
    margin-block: 3px 0;
  }

  .filter-select::picker(select) {
    box-sizing: border-box;
    width: max-content;
    min-width: min(152px, 100vw - 16px);
    max-width: min(360px, 100vw - 16px);
    /* 保留浏览器的锚点翻转与高度限制，让长列表在面板内滚动。 */
    position-try-order: most-height;
    margin-block: 6px;
    margin-inline-end: 8px;
    padding: 6px;
    overflow: auto;
    overscroll-behavior: contain;
    scroll-padding-block: 6px;
    scrollbar-width: thin;
    scrollbar-color: var(--color-border-strong) transparent;
    background: var(--color-surface);
    color: var(--color-text);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-md);
  }

  .filter-select--course::picker(select) {
    min-width: min(224px, 100vw - 16px);
  }

  .filter-select option {
    position: relative;
    padding: 6px 32px 6px 10px;
    border-radius: var(--radius-md);
    color: var(--color-text);
    font-size: 13px;
    line-height: 1.5;
    white-space: normal;
    overflow-wrap: anywhere;
    cursor: pointer;
    transition: color var(--transition-fast), background-color var(--transition-fast);
  }

  .filter-select option + option {
    margin-block-start: 2px;
  }

  .filter-select option:hover {
    color: var(--color-accent-strong);
    background: var(--color-surface-hover);
  }

  .filter-select option:is(:checked, :focus-visible) {
    color: var(--color-accent-strong);
    background: var(--color-accent-soft);
  }

  .filter-select option:checked {
    font-weight: 600;
  }

  .filter-select option::checkmark {
    position: absolute;
    right: 12px;
    color: var(--color-accent);
  }

  .filter-select option:focus-visible {
    outline: 2px solid currentColor;
    outline-offset: -2px;
  }
}
</style>
