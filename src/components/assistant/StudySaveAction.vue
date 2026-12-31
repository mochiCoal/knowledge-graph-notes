<script setup lang="ts">
import type { SaveReceipt } from '@/services/studySave'
defineProps<{ receipt?: SaveReceipt; refreshFailed?: boolean }>()
defineEmits<{ save: []; view: [type: 'note' | 'point']; refresh: [] }>()
</script>

<template>
  <div class="study-actions">
    <template v-if="receipt">
      <span role="status">已保存 · {{ receipt.appended ? '已追加到笔记' : receipt.created_point ? '已新建知识点和笔记' : '已新建笔记' }}</span>
      <button class="link" @click="$emit('view', 'note')">查看笔记</button>
      <button class="link" @click="$emit('view', 'point')">查看知识点</button>
      <small v-if="receipt.index_pending">索引待更新</small>
      <button v-if="refreshFailed" class="link" @click="$emit('refresh')">刷新失败，重新加载</button>
    </template>
    <button class="ghost-button" @click="$emit('save')">{{ receipt ? '再次保存' : '保存到知识点' }}</button>
  </div>
</template>

<style scoped>
.study-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; font-size: 13px; }
.study-actions .ghost-button { margin-left: auto; color: var(--color-accent-strong); }
.link { color: var(--color-accent); background: transparent; border: 0; }
</style>
