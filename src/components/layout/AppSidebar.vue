<script setup lang="ts">
import { onBeforeUnmount, onMounted, watch } from 'vue'
import { useReviewStore } from '@/stores/review'
import { storeToRefs } from 'pinia'
import { useRoute } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import { navItems } from '@/router/navigation'
import { useAppStore } from '@/stores/app'

const route = useRoute()
const appStore = useAppStore()
const { sidebarCollapsed } = storeToRefs(appStore)
const review = useReviewStore()
const groups = [...new Set(navItems.map(item => item.group))]
  .filter(group => group !== '底部')
  .map(title => ({ title, items: navItems.filter(item => item.group === title) }))

// 复习页面自行刷新队列，避免后台刷新覆盖正在进行的评分反馈。
function refreshDue() {
  if (route.name && route.name !== 'review' && !review.isSessionActive) {
    void review.loadOverview()
  }
}

watch([() => route.name, () => review.isSessionActive], refreshDue, {
  immediate: true, flush: 'post',
})
onMounted(() => window.addEventListener('focus', refreshDue))
onBeforeUnmount(() => window.removeEventListener('focus', refreshDue))

function isActive(path: string): boolean {
  if (path === '/') return route.path === '/'
  return route.path === path || route.path.startsWith(`${path}/`)
}
</script>

<template>
  <aside class="sidebar" :class="{ 'is-collapsed': sidebarCollapsed }">
    <button class="nav-item search" aria-label="全局搜索" :data-tooltip="sidebarCollapsed ? '全局搜索 Ctrl K' : undefined" @click="appStore.openSearch()">
      <AppIcon name="search" :size="17" />
      <span v-if="!sidebarCollapsed">全局搜索</span>
      <kbd v-if="!sidebarCollapsed">Ctrl K</kbd>
    </button>
    <nav class="sidebar__nav" aria-label="主导航">
      <section v-for="group in groups" :key="group.title" :aria-label="group.title">
        <h2 v-if="!sidebarCollapsed">{{ group.title }}</h2>
        <RouterLink
          v-for="item in group.items"
          :key="item.path"
          :to="item.path"
          class="nav-item"
          :class="{ 'is-active': isActive(item.path) }"
          :aria-current="isActive(item.path) ? 'page' : undefined"
          :aria-label="item.title"
          :data-tooltip="sidebarCollapsed ? item.title : undefined"
        >
          <span class="nav-item__icon"><AppIcon :name="item.icon" :size="18" /></span>
          <span class="nav-item__label">{{ item.title }}</span>
          <span
            v-if="item.path === '/review' && review.dueCount && !review.errorMessage"
            class="badge"
            :title="`已到期 ${review.dueCount} 张`"
            :aria-label="`已到期 ${review.dueCount} 张`"
          >
            {{ review.dueCount }}
          </span>
        </RouterLink>
      </section>
    </nav>

    <footer class="sidebar__footer">
      <RouterLink
        to="/settings"
        class="sidebar__settings"
        :class="{ 'is-active': route.path === '/settings' }"
        aria-label="设置"
        :data-tooltip="sidebarCollapsed ? '设置' : undefined"
      >
        <AppIcon name="settings" :size="18" />
        <span>设置</span>
      </RouterLink>
    </footer>
  </aside>
</template>

<style scoped>
.sidebar {
  position: relative;
  z-index: 20;
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  width: var(--sidebar-width);
  height: 100%;
  min-height: 0;
  padding: var(--shell-tab-inset) var(--shell-nav-padding) var(--shell-nav-padding);
}

.sidebar.is-collapsed {
  width: var(--sidebar-width-collapsed);
  padding-right: 12px;
  padding-left: 12px;
}

.sidebar__nav {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: var(--shell-nav-gap);
  min-height: 0;
  padding-top: var(--shell-nav-gap);
}

.nav-item,
.sidebar__settings {
  position: relative;
  display: flex;
  flex: 0 0 auto;
  gap: var(--shell-nav-padding);
  align-items: center;
  height: 38px;
  padding: 0 var(--shell-nav-padding);
  color: var(--color-text-secondary);
  font-size: var(--font-ui);
  font-weight: 500;
  white-space: nowrap;
  border-radius: var(--radius-md);
  transition:
    color var(--transition-fast),
    background-color var(--transition-fast);
}

.nav-item:hover,
.sidebar__settings:hover {
  color: var(--color-text);
  background: var(--color-surface-hover);
}

.nav-item.is-active,
.sidebar__settings.is-active {
  color: var(--shell-accent);
  font-weight: 600;
  background: var(--shell-selected);
}

.nav-item__icon {
  display: grid;
  flex: 0 0 auto;
  place-items: center;
  width: 20px;
}

.nav-item__label {
  overflow: hidden;
  text-overflow: ellipsis;
}

.sidebar__footer {
  display: block;
  flex: 0 0 auto;
  margin-top: 12px;
}

.is-collapsed .nav-item__label,
.is-collapsed .sidebar__settings span {
  display: none;
}

.is-collapsed .nav-item,
.is-collapsed .sidebar__settings {
  justify-content: center;
  gap: 0;
  padding: 0;
}

.is-collapsed [data-tooltip]::after {
  position: absolute;
  z-index: 50;
  top: 50%;
  left: calc(100% + 12px);
  padding: 5px 8px;
  color: var(--color-text);
  font-size: 12px;
  font-weight: 400;
  line-height: 1.4;
  white-space: nowrap;
  visibility: hidden;
  background: var(--color-surface-raised);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-sm);
  box-shadow: var(--shadow-md);
  opacity: 0;
  content: attr(data-tooltip);
  pointer-events: none;
  transform: translate(-4px, -50%);
  transition:
    opacity var(--transition-fast),
    transform var(--transition-fast),
    visibility var(--transition-fast);
}

.is-collapsed [data-tooltip]:hover::after,
.is-collapsed [data-tooltip]:focus-visible::after {
  visibility: visible;
  opacity: 1;
  transform: translate(0, -50%);
}
.nav-item.search {
  height: var(--shell-tab-height);
  background: var(--color-bg);
  border: 1px solid var(--shell-border);
}
.search:hover {
  border-color: var(--color-border-strong);
}
kbd {
  margin-left: auto;
  color: var(--color-text-muted);
  font: 12px var(--font-sans);
}
h2 {
  margin: 0 var(--shell-nav-padding) 6px;
  font-size: 12px;
  font-weight: 500;
  color: var(--color-text-muted);
}
.is-collapsed section + section {
  padding-top: 10px;
  border-top: 1px solid var(--color-border);
}
.badge {
  margin-left: auto;
  padding: 0 4px;
  color: var(--color-accent-strong);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.is-collapsed .badge {
  position: absolute;
  top: -3px;
  right: -6px;
  padding: 0 4px;
  color: var(--color-accent-contrast);
  background: var(--color-accent);
  font-size: 10px;
}
@media (max-height: 720px) {
  .sidebar__nav { gap: 9px; padding-top: 10px; }
  .nav-item { height: 34px; }
}
@media (max-height: 600px) {
  .sidebar__nav { overflow-y: auto; }
  .is-collapsed [data-tooltip]::after {
    position: fixed;
    top: 48px;
    left: 68px;
  }
}
</style>
