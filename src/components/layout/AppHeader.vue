<script setup lang="ts">
import { computed } from 'vue'
import { storeToRefs } from 'pinia'
import { useRoute } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import { useAppStore } from '@/stores/app'

const route = useRoute()
const appStore = useAppStore()
const { sidebarCollapsed } = storeToRefs(appStore)

const collapseLabel = computed(() => (sidebarCollapsed.value ? '展开侧边栏' : '收起侧边栏'))
</script>

<template>
  <header class="app-header">
    <button
      type="button"
      class="icon-button"
      :aria-label="collapseLabel"
      :title="collapseLabel"
      @click="appStore.toggleSidebar()"
    >
      <AppIcon name="panel-left" :size="18" />
    </button>

    <nav class="breadcrumb" aria-label="面包屑导航">
      <template v-if="route.meta.parent">
        <RouterLink :to="route.meta.parent.path" class="breadcrumb__link">
          {{ route.meta.parent.title }}
        </RouterLink>
        <span class="breadcrumb__separator" aria-hidden="true">/</span>
      </template>
      <span class="breadcrumb__current" aria-current="page">{{ route.meta.title ?? '未知页面' }}</span>
    </nav>
  </header>
</template>

<style scoped>
.app-header {
  display: flex;
  flex: 0 0 auto;
  gap: var(--shell-tab-inset);
  align-items: center;
  padding: var(--shell-tab-inset) var(--shell-nav-padding) 0;
}

.breadcrumb {
  display: flex;
  flex: 1;
  gap: 8px;
  align-items: center;
  height: var(--shell-tab-height);
  min-width: 0;
  font-size: 13px;
}

.breadcrumb__link {
  color: var(--color-text-muted);
  transition: color var(--transition-fast);
}

.breadcrumb__link:hover {
  color: var(--color-accent);
}

.breadcrumb__separator {
  color: var(--color-text-muted);
}

.breadcrumb__current {
  align-content: center;
  height: 100%;
  padding-inline: 14px;
  overflow: hidden;
  color: var(--shell-accent);
  font-weight: 600;
  white-space: nowrap;
  text-overflow: ellipsis;
  background: var(--shell-selected);
  border-radius: var(--radius-lg) var(--radius-lg) 0 0;
}

@media (max-width: 600px) {
  .app-header {
    padding-right: 12px;
    padding-left: 8px;
  }
}
</style>
