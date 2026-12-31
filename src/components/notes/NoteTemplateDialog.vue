<script setup lang="ts">
import { computed, ref } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import { buildNoteTemplate, templates, type NoteTemplateId } from '@/utils/noteTemplates'

defineProps<{ separate: boolean }>()
const emit = defineEmits<{ close: [], apply: [id: NoteTemplateId] }>()
const selected = ref<NoteTemplateId>('lecture')
const current = computed(() => templates.find(t => t.id === selected.value)!)
const preview = computed(() => buildNoteTemplate(selected.value).content)
</script>

<template>
  <BaseModal open :title="separate ? '用模板新建一篇' : '使用模板'" :width="520" @close="emit('close')">
    <div class="options">
      <button v-for="t in templates" :key="t.id" class="ghost-button" :aria-pressed="selected === t.id"
        @click="selected = t.id">{{ t.name }}</button>
    </div>
    <p>{{ current.description }}</p>
    <pre>{{ preview }}</pre>
    <template #footer>
      <button class="ghost-button" @click="emit('close')">取消</button>
      <button class="primary-button" @click="emit('apply', selected)">使用此模板</button>
    </template>
  </BaseModal>
</template>

<style scoped>
.options { display: flex; gap: 6px; flex-wrap: wrap; }
.options button[aria-pressed=true] { color: var(--color-accent-strong); background: var(--color-accent-soft); }
p { font-size: 13px; color: var(--color-text-secondary); }
pre { border: 1px solid var(--color-border); border-radius: 8px; padding: 14px; line-height: 1.6; margin: 0; }
</style>
