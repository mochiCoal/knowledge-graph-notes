<script setup lang="ts">
import { computed } from 'vue'
import { storeToRefs } from 'pinia'
import { useRoute } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import { useAppStore } from '@/stores/app'

interface Crumb {
  title: string
  path: string
}

const route = useRoute()
const appStore = useAppStore()
const { sidebarCollapsed } = storeToRefs(appStore)

/** 根据当前路由的 title / parent 元信息生成面包屑 */
const crumbs = computed<Crumb[]>(() => {
  if (route.path === '/') {
    return [{ title: '首页', path: '/' }]
  }

  const items: Crumb[] = [{ title: '首页', path: '/' }]

  if (route.meta.parent) {
    items.push(route.meta.parent)
  }

  items.push({ title: route.meta.title ?? '未知页面', path: route.path })

  return items
})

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
      <template v-for="(crumb, index) in crumbs" :key="crumb.path">
        <span v-if="index > 0" class="breadcrumb__separator" aria-hidden="true">/</span>
        <RouterLink v-if="index < crumbs.length - 1" :to="crumb.path" class="breadcrumb__link">
          {{ crumb.title }}
        </RouterLink>
        <span v-else class="breadcrumb__current">{{ crumb.title }}</span>
      </template>
    </nav>

    <button
      type="button"
      class="app-header__search"
      :class="{ 'is-active': appStore.searchOpen }"
      aria-label="打开全局搜索"
      title="全局搜索（Ctrl + K）"
      @click="appStore.openSearch()"
    >
      <AppIcon name="search" :size="16" />
      <span class="app-header__search-label">搜索</span>
      <kbd>Ctrl K</kbd>
    </button>
  </header>
</template>

<style scoped>
.app-header {
  display: flex;
  flex: 0 0 auto;
  gap: 12px;
  align-items: center;
  height: var(--header-height);
  padding: 0 20px 0 14px;
  background: var(--color-bg);
  border-bottom: 1px solid var(--color-border);
}

.app-header__search {
  display: inline-flex;
  flex: 0 0 auto;
  gap: 7px;
  align-items: center;
  height: 30px;
  padding: 0 8px;
  color: var(--color-text-muted);
  font-size: 11.5px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  transition:
    background-color var(--transition-fast),
    border-color var(--transition-fast),
    color var(--transition-fast),
    transform var(--transition-fast);
}

.app-header__search:hover,
.app-header__search.is-active {
  color: var(--color-accent-strong);
  background: var(--color-accent-soft);
  border-color: var(--color-accent-border);
  transform: translateY(-1px);
}

.app-header__search kbd {
  height: 16px;
  color: var(--color-text-muted);
  font-size: 9px;
  background: var(--color-surface-soft);
}

.breadcrumb {
  display: flex;
  flex: 1;
  gap: 8px;
  align-items: center;
  min-width: 0;
  font-size: 12.5px;
}

.breadcrumb__link {
  color: var(--color-text-muted);
  transition: color var(--transition-fast);
}

.breadcrumb__link:hover {
  color: var(--color-accent);
}

.breadcrumb__separator {
  color: var(--color-border-strong);
}

.breadcrumb__current {
  overflow: hidden;
  color: var(--color-text);
  font-weight: 500;
  white-space: nowrap;
  text-overflow: ellipsis;
}

@media (max-width: 900px) {
  .app-header__search-label,
  .app-header__search kbd {
    display: none;
  }

  .app-header__search {
    justify-content: center;
    width: 32px;
    padding: 0;
  }
}

@media (max-width: 600px) {
  .app-header {
    gap: 8px;
    padding-right: 12px;
    padding-left: 8px;
  }
}
</style>
