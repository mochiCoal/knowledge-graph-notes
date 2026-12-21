<script setup lang="ts">
import AppLayout from '@/components/layout/AppLayout.vue'
import TitleBar from '@/components/layout/TitleBar.vue'
import WindowResizeHandles from '@/components/layout/WindowResizeHandles.vue'
</script>

<template>
  <div class="app-shell">
    <TitleBar />
    <AppLayout />
    <WindowResizeHandles />
  </div>
</template>

<style scoped>
.app-shell {
  display: grid;
  grid-template-rows: var(--header-height) minmax(0, 1fr);
  grid-template-columns: minmax(0, 1fr);
  height: 100vh;
  height: 100dvh;
  overflow: hidden;
  background: var(--shell-bg);
}
</style>
