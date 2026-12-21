<script setup lang="ts">
import { computed } from 'vue'
import AppIcon from '@/components/common/AppIcon.vue'
import BaseModal from '@/components/common/BaseModal.vue'
import { useNoteNavigation } from '@/composables/useNoteNavigation'

const nav = useNoteNavigation()
const pending = computed(() => nav.state.pending)
const notice = computed(() => nav.state.notice)
</script>

<template>
  <BaseModal
    :open="pending !== null"
    title="选择要打开的笔记"
    :width="440"
    @close="nav.cancelChoices()"
  >
    <template v-if="pending">
      <p class="note-chooser__hint">该知识点下有多篇笔记，请选择要打开的一篇。</p>
      <ul class="note-chooser__list">
        <li v-for="choice in pending.choices" :key="choice.noteId">
          <button
            type="button"
            class="note-chooser__item"
            :title="choice.title"
            @click="nav.chooseNote(choice.noteId)"
          >
            <AppIcon name="notes" :size="15" />
            <span class="note-chooser__title">{{ choice.title }}</span>
            <AppIcon name="chevron-right" :size="14" class="note-chooser__arrow" />
          </button>
        </li>
      </ul>
    </template>

    <template #footer>
      <button type="button" class="ghost-button" @click="nav.cancelChoices()">取消</button>
    </template>
  </BaseModal>

  <Teleport to="body">
    <div v-if="notice" class="note-navigation-notice" role="alert">
      <AppIcon name="alert" :size="15" />
      <span class="note-navigation-notice__text">{{ notice }}</span>
      <button
        type="button"
        class="note-navigation-notice__close"
        @click="nav.dismissNotice()"
      >
        关闭
      </button>
    </div>
  </Teleport>
</template>

<style scoped>
.note-chooser__hint {
  margin: 0 0 12px;
  color: var(--color-text-secondary);
  font-size: 12.5px;
  line-height: 1.6;
}

.note-chooser__list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.note-chooser__item {
  display: flex;
  gap: 8px;
  align-items: center;
  width: 100%;
  padding: 9px 10px;
  color: var(--color-text);
  font-size: 13px;
  text-align: left;
  cursor: pointer;
  background: var(--color-surface-soft);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast);
}

.note-chooser__item:hover {
  color: var(--color-accent-strong);
  background: var(--color-surface);
  border-color: var(--color-accent-border);
}

.note-chooser__title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.note-chooser__arrow {
  flex: 0 0 auto;
  color: var(--color-text-muted);
}

.note-navigation-notice {
  position: fixed;
  top: 16px;
  left: 50%;
  z-index: 210;
  display: flex;
  gap: 9px;
  align-items: center;
  width: max-content;
  max-width: min(560px, calc(100vw - 32px));
  padding: 10px 12px;
  color: var(--color-danger);
  font-size: 12.5px;
  line-height: 1.55;
  background: var(--color-surface-raised);
  border: 1px solid var(--color-danger);
  border-radius: var(--radius-md);
  box-shadow: var(--shadow-pop);
  transform: translateX(-50%);
}

.note-navigation-notice > svg {
  flex: 0 0 auto;
}

.note-navigation-notice__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.note-navigation-notice__close {
  flex: 0 0 auto;
  padding: 0;
  color: inherit;
  font-size: 12px;
  cursor: pointer;
  background: none;
  border: 0;
  text-decoration: underline;
  text-underline-offset: 3px;
}
</style>
