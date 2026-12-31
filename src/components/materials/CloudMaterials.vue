<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { materials, bytes, message } from '@/services/materials'
const enabled = ref(false),
  size = ref(0),
  busy = ref(true),
  error = ref('')
async function policy(allow?: boolean) {
  busy.value = true
  try {
    const [state, total] = await materials.policy(allow)
    enabled.value = state
    size.value = total
    error.value = ''
  } catch (e) {
    error.value = message(e)
  } finally {
    busy.value = false
  }
}
onMounted(() => policy())
</script>
<template>
  <section class="cloud-materials">
    <strong>课程资料原件 · {{ bytes(size) }}</strong>
    <p>笔记和复习卡片引用的本地图片会随笔记一起备份。下方开关只控制课程资料及其分屏草稿。</p>
    <p>
      本地备份包含原件及回收站资料。{{
        enabled
          ? '本机后续云备份将包含所有课程资料和可恢复原件。'
          : '本机云备份不含课程资料。仅从云端恢复将无法找回这些资料。'
      }}
      已有快照不受此选项影响。
    </p>
    <button class="ghost-button" :disabled="busy" @click="policy(!enabled)">
      {{ enabled ? '后续云备份排除资料' : '允许云备份包含全部资料原件' }}
    </button>
    <span v-if="error" role="alert">{{ error }}</span>
  </section>
</template>
<style scoped>
.cloud-materials {
  padding: 18px;
  border: 1px solid var(--color-border);
  border-radius: 12px;
  font-size: 14px;
}
.cloud-materials p {
  color: var(--color-text-muted);
  margin: 8px 0;
  line-height: 1.6;
}
</style>
