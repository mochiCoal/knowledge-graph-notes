<script setup lang="ts">
import { useRoute, useRouter } from 'vue-router'
import MaterialPanel from '@/components/materials/MaterialPanel.vue'
const route = useRoute()
const router = useRouter()
const importing = route.query.import === '1'
if (importing) void router.replace('/materials')
</script>
<template>
  <div class="page"><MaterialPanel :auto-import="importing" /></div>
</template>
