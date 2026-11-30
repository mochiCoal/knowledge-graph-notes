<script setup lang="ts">
import { storeToRefs } from 'pinia'
import { useRoute } from 'vue-router'
import AppIcon from '@/components/common/AppIcon.vue'
import { navItems } from '@/router/navigation'
import { useAppStore } from '@/stores/app'

const route = useRoute()
const appStore = useAppStore()
const { sidebarCollapsed } = storeToRefs(appStore)
const primaryNavItems = navItems.filter((item) => item.path !== '/settings')

function isActive(path: string): boolean {
  if (path === '/') return route.path === '/'
  return route.path === path || route.path.startsWith(`${path}/`)
}
</script>

<template>
  <aside class="sidebar" :class="{ 'is-collapsed': sidebarCollapsed }">
    <nav class="sidebar__nav" aria-label="主导航">
      <RouterLink
        v-for="item in primaryNavItems"
        :key="item.path"
        :to="item.path"
        class="nav-item"
        :class="{ 'is-active': isActive(item.path) }"
        :aria-label="item.title"
        :data-tooltip="sidebarCollapsed ? item.title : undefined"
      >
        <span class="nav-item__icon">
          <AppIcon :name="item.icon" :size="18" />
        </span>
        <span class="nav-item__label">{{ item.title }}</span>
      </RouterLink>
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
  padding: 12px 10px;
  background: var(--color-bg);
  border: 0;
  transition: width var(--transition-base);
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
  gap: 3px;
  min-height: 0;
  padding-top: 4px;
}

.nav-item,
.sidebar__settings {
  position: relative;
  display: flex;
  flex: 0 0 auto;
  gap: 11px;
  align-items: center;
  height: 38px;
  padding: 0 10px;
  color: var(--color-text-secondary);
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  border-radius: var(--radius-sm);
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
  color: var(--color-text);
  font-weight: 600;
  background: var(--color-surface-hover);
}

.nav-item.is-active .nav-item__icon,
.sidebar__settings.is-active {
  color: var(--color-accent-strong);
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
</style>
