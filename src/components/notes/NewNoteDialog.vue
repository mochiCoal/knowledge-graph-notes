<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { useNotesStore } from '@/stores/notes'

const props = defineProps<{ open: boolean }>()
const emit = defineEmits<{ close: [], course: [], point: [courseId: string] }>()
const notes = useNotesStore()
const course = ref('')
const point = ref('')
const busy = ref(false)
const points = computed(() => notes.pointsOfCourse(course.value))

watch(() => props.open, open => {
  if (open) {
    course.value = notes.selectedCourse?.id ?? notes.courses[0]?.id ?? ''
    point.value = notes.selectedPointId ?? points.value[0]?.id ?? ''
  }
}, { immediate: true })
watch(course, () => {
  if (!points.value.some(p => p.id === point.value)) point.value = points.value[0]?.id ?? ''
})
async function confirm() {
  if (!point.value || busy.value) return
  busy.value = true
  try {
    if (await notes.startIndependentNote(point.value)) emit('close')
  } finally { busy.value = false }
}
</script>

<template>
  <BaseModal :open="open" title="新建笔记" @close="emit('close')">
    <div v-if="notes.courses.length" class="form-stack">
      <label>课程
        <FilterSelect v-model="course" class="select">
          <option v-for="c in notes.courses" :key="c.id" :value="c.id">{{ c.name }}</option>
        </FilterSelect>
      </label>
      <label v-if="points.length">已有知识点
        <FilterSelect v-model="point" class="select">
          <option v-for="p in points" :key="p.id" :value="p.id">{{ notes.pathLabel(p.id) }}</option>
        </FilterSelect>
      </label>
      <p v-else>这门课程还没有知识点，请先新建一个。</p>
      <button class="ghost-button" :disabled="busy" @click="emit('point', course)">新建知识点并写笔记</button>
      <p v-if="notes.saveStatus === 'error'" role="alert">当前笔记保存失败，请重试。</p>
    </div>
    <button v-else class="primary-button" @click="emit('course')">先创建课程</button>
    <template #footer>
      <button class="ghost-button" @click="emit('close')">取消</button>
      <button class="primary-button" :disabled="busy || !point" @click="confirm">开始写笔记</button>
    </template>
  </BaseModal>
</template>
