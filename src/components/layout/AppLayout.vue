<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import AppHeader from './AppHeader.vue'
import AppSidebar from './AppSidebar.vue'
import GlobalSearchPalette from '@/components/search/GlobalSearchPalette.vue'
import NoteNavigationHost from '@/components/notes/NoteNavigationHost.vue'
import { useAppStore } from '@/stores/app'

const route = useRoute()
const appStore = useAppStore()
const contentRef = ref<HTMLElement | null>(null)

const isImmersive = computed(() => route.meta.immersive === true)

/** 页面过渡名称：沉浸式工作区使用纯淡入淡出，其余页面保留轻微位移 */
const transitionName = ref(isImmersive.value ? 'page-fade' : 'page')

/**
 * 实际生效的沉浸式布局。
 *
 * 内容区边距和高度在旧页面完全离场后再切换（before-enter），
 * 避免正在淡出的旧页面突然收缩，也保证新页面一入场就是最终布局。
 */
const appliedImmersive = ref(isImmersive.value)

watch(isImmersive, (immersive, previous) => {
  // 只要往返涉及沉浸式页面，就用纯淡入淡出，避免工作区 / 画布出现位移
  transitionName.value = immersive || previous ? 'page-fade' : 'page'
})

/** 旧页面已离场：切换内容区布局并归零滚动位置，再让新页面从顶部进入 */
function handleBeforeEnter(): void {
  appliedImmersive.value = isImmersive.value
  contentRef.value?.scrollTo({ top: 0 })
}

/** Ctrl + K / Cmd + K 打开或关闭全局搜索；搜索打开时 Esc 也能关闭 */
function handleGlobalKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && appStore.searchOpen) {
    event.preventDefault()
    appStore.closeSearch()
    return
  }

  if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'k') return

  event.preventDefault()
  appStore.toggleSearch()
}

onMounted(() => document.addEventListener('keydown', handleGlobalKeydown))
onBeforeUnmount(() => document.removeEventListener('keydown', handleGlobalKeydown))
</script>

<template>
  <div class="app-body" :class="{ 'app-body--focus': appStore.focusMode }">
    <AppSidebar v-show="!appStore.focusMode" />

    <div class="app-main">
      <AppHeader v-show="!appStore.focusMode" />

      <main
        ref="contentRef"
        class="app-content"
        :class="{ 'app-content--flush': appliedImmersive }"
      >
        <div
          class="app-content__inner"
          :class="{ 'app-content__inner--flush': appliedImmersive }"
        >
          <RouterView v-slot="{ Component, route: currentRoute }">
            <Transition :name="transitionName" mode="out-in" @before-enter="handleBeforeEnter">
              <component :is="Component" :key="currentRoute.path" />
            </Transition>
          </RouterView>
        </div>
      </main>
    </div>

    <GlobalSearchPalette :open="appStore.searchOpen" @close="appStore.closeSearch()" />
    <NoteNavigationHost />
  </div>
</template>

<style scoped>
.app-body {
  display: flex;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.app-body--focus {
  padding-left: var(--shell-inset);
}

.app-main {
  display: flex;
  flex: 1;
  flex-direction: column;
  min-width: 0;
  padding: 0 var(--shell-inset) var(--shell-inset) 0;
}

.app-content {
  flex: 1;
  min-width: 0;
  min-height: 0;
  padding: 24px var(--space-page) 64px;
  overflow-y: auto;
  background: var(--color-bg);
  border: 1px solid var(--shell-border);
  border-radius: var(--shell-panel-radius);
  scrollbar-gutter: stable;
}

.app-content__inner {
  width: 100%;
}

/* 普通页面按扣除全局导航和边距后的实际宽度切换布局。 */
.app-content__inner:not(.app-content__inner--flush) {
  container: page / inline-size;
}

/* 沉浸式页面：占满整个内容区，由页面自己管理滚动 */
.app-content--flush {
  scrollbar-gutter: auto;
  padding: 0;
  overflow: hidden;
}

.app-content__inner--flush {
  height: 100%;
}

@media (max-width: 800px) {
  .app-content:not(.app-content--flush) {
    padding: 28px 24px 56px;
    scrollbar-gutter: auto;
  }
}

@media (max-width: 520px) {
  .app-content:not(.app-content--flush) {
    padding: 24px 16px 48px;
  }
}
</style>
