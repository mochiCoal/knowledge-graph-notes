<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import type { ChatMode } from '@/types/assistant'
import { formatAssistantRelativeTime } from '@/utils/assistant'
import {
  MENTION_PICKER_EMPTY_TEXT,
  MENTION_PICKER_ERROR_TEXT,
  MENTION_PICKER_LISTBOX_ID,
  MENTION_PICKER_LOADING_TEXT,
  MENTION_PICKER_MODE_HINTS,
  MENTION_PICKER_RETRY_TEXT,
  type MentionPickerItem,
} from '@/utils/assistantMentionPicker'

const props = withDefaults(
  defineProps<{
    items: MentionPickerItem[]
    query?: string
    activeIndex?: number
    loading?: boolean
    error?: string
    mode: ChatMode
    listboxId?: string
    optionIdPrefix?: string
  }>(),
  {
    activeIndex: 0,
    query: '',
    loading: false,
    error: '',
    listboxId: MENTION_PICKER_LISTBOX_ID,
    optionIdPrefix: 'assistant-mention-option-',
  },
)

const emit = defineEmits<{
  select: [item: MentionPickerItem]
  hover: [index: number]
  retry: []
}>()

const listboxRef = ref<HTMLElement | null>(null)
const modeHint = (mode: ChatMode): string => MENTION_PICKER_MODE_HINTS[mode]

function optionId(index: number): string {
  return `${props.optionIdPrefix}${index}`
}

function titleParts(title: string) {
  const query = props.query
  const start = query ? title.toLowerCase().indexOf(query.toLowerCase()) : -1
  if (start < 0) return [`@${title}`]
  const end = start + query.length
  return [`@${title.slice(0, start)}`, title.slice(start, end), title.slice(end)]
}

function onOptionMousedown(event: Event, item: MentionPickerItem) {
  event.preventDefault()
  emit('select', item)
}

function scrollActiveIntoView() {
  void nextTick(() => {
    const list = listboxRef.value
    if (!list || typeof list.querySelector !== 'function') return
    const active = list.querySelector('[aria-selected="true"]') as HTMLElement | null
    active?.scrollIntoView?.({ block: 'nearest' })
  })
}

watch(
  () => [props.activeIndex, props.items.length],
  () => scrollActiveIntoView(),
)
</script>

<template>
  <section class="mention-picker" aria-label="选择要提及的笔记" @mousedown.prevent>
    <div class="mention-picker__search">
      <AppIcon name="search" :size="15" />
      <span v-if="props.query" class="mention-picker__query" :title="props.query">
        搜索「{{ props.query }}」
      </span>
      <template v-else>
        <span>最近笔记</span>
        <span class="mention-picker__tip">继续输入以搜索</span>
      </template>
    </div>

    <div v-if="props.loading" class="mention-picker__state" role="status">
      <span class="spinner mention-picker__spinner" aria-hidden="true" />
      <span>{{ MENTION_PICKER_LOADING_TEXT }}</span>
    </div>

    <div
      v-else-if="props.error"
      class="mention-picker__state mention-picker__state--error"
      role="alert"
    >
      <span>{{ props.error || MENTION_PICKER_ERROR_TEXT }}</span>
      <button
        class="ghost-button mention-picker__retry"
        type="button"
        @click="emit('retry')"
      >
        {{ MENTION_PICKER_RETRY_TEXT }}
      </button>
    </div>

    <div
      v-else-if="props.items.length === 0"
      class="mention-picker__state mention-picker__state--empty"
      role="status"
    >
      <AppIcon name="notes" :size="22" />
      <span>{{ props.query ? MENTION_PICKER_EMPTY_TEXT : '暂无可引用的笔记' }}</span>
      <span class="mention-picker__tip">
        {{ props.query ? '换个关键词，或清空搜索查看最近笔记' : '创建笔记后即可在这里引用' }}
      </span>
    </div>

    <div
      :id="props.listboxId"
      ref="listboxRef"
      class="mention-picker__list"
      role="listbox"
      aria-label="笔记列表"
      :aria-busy="props.loading"
    >
      <!-- 键盘滚动列表也会触发 mouseenter，仅鼠标实际移动时更改高亮。 -->
      <div
        v-for="(item, index) in props.items"
        :id="optionId(index)"
        :key="item.noteId"
        class="mention-picker__item"
        :class="{ 'is-active': index === props.activeIndex }"
        role="option"
        :aria-selected="index === props.activeIndex ? 'true' : 'false'"
        @mousedown="onOptionMousedown($event, item)"
        @mousemove="index !== props.activeIndex && emit('hover', index)"
      >
        <AppIcon name="notes" :size="18" />
        <div class="mention-picker__main">
          <span class="mention-picker__title" :title="item.title">
            <template v-for="(part, i) in titleParts(item.title)" :key="i">
              <mark v-if="i === 1">{{ part }}</mark>
              <template v-else>{{ part }}</template>
            </template>
          </span>
          <span v-if="item.path" class="mention-picker__path" :title="item.path">
            {{ item.path }}
          </span>
        </div>
        <span v-if="item.updatedAt" class="mention-picker__time">
          {{ formatAssistantRelativeTime(item.updatedAt) }}
        </span>
      </div>
    </div>
    <div class="mention-picker__hint" role="note">
      <AppIcon name="sparkles" :size="13" />
      <span>{{ modeHint(props.mode) }}</span>
    </div>
  </section>
</template>

<style scoped>
.mention-picker {
  display: flex;
  flex-direction: column;
  gap: 4px;
  max-height: min(348px, 46vh);
  padding: 6px;
  overflow-y: auto;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-xl);
  box-shadow: var(--shadow-pop);
}

.mention-picker__search,
.mention-picker__hint {
  display: flex;
  flex: none;
  gap: 8px;
  align-items: center;
  padding: 6px 10px;
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 1.5;
}

.mention-picker__search {
  font-weight: 600;
  color: var(--color-text-secondary);
}

.mention-picker__tip {
  color: var(--color-text-muted);
  font-size: 12px;
  font-weight: 400;
}

.mention-picker__search svg,
.mention-picker__hint svg,
.mention-picker__state--empty svg {
  color: var(--color-accent);
}

.mention-picker__state {
  display: flex;
  flex: 0 0 auto;
  gap: 8px;
  align-items: center;
  justify-content: center;
  min-height: 84px;
  padding: 12px;
  color: var(--color-text-muted);
  font-size: 13px;
}

.mention-picker__state--empty {
  flex-direction: column;
  gap: 4px;
  color: var(--color-text-secondary);
  text-align: center;
}

.mention-picker__state--error {
  color: var(--color-danger);
}

.mention-picker__spinner {
  width: 12px;
  height: 12px;
}

.mention-picker__retry {
  flex: 0 0 auto;
  height: 26px;
  padding: 0 9px;
  font-size: 11.5px;
}

.mention-picker__list {
  display: flex;
  flex: 0 1 auto;
  flex-direction: column;
  gap: 2px;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.mention-picker__list:empty {
  display: none;
}

.mention-picker__item {
  display: flex;
  flex: 0 0 auto;
  gap: 10px;
  align-items: center;
  padding: 8px 10px;
  color: var(--color-text-muted);
  cursor: pointer;
  border-radius: var(--radius-lg);
  transition: background-color var(--transition-fast);
}

.mention-picker__item:hover {
  background: var(--color-surface-hover);
}

.mention-picker__item.is-active {
  color: var(--color-accent);
  background: var(--color-accent-soft);
}

.mention-picker__item.is-active .mention-picker__title {
  color: var(--color-accent-strong);
}

.mention-picker__main {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.mention-picker__query,
.mention-picker__title,
.mention-picker__path {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.mention-picker__title {
  color: var(--color-text);
  font-size: 14px;
  font-weight: 500;
  line-height: 20px;
}

.mention-picker__title mark {
  color: var(--color-accent-strong);
  font-weight: 700;
  background: var(--color-accent-soft);
}

.mention-picker__path {
  color: var(--color-text-muted);
  font-size: 12px;
  line-height: 17px;
}

.mention-picker__time {
  flex: 0 0 auto;
  color: var(--color-text-muted);
  font-size: 11px;
  white-space: nowrap;
}

@container chat (max-width: 380px) {
  .mention-picker__time {
    display: none;
  }
}
</style>
