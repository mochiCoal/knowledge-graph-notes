<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { message, type Material, type MaterialSection } from '@/services/materials'
import { knowledgePointsApi } from '@/services/knowledgePoints'
import { materialStudy } from '@/services/materialStudy'
import { useCoursesStore } from '@/stores/courses'
import { extractStructure, recommendCourse, selectedNodes } from '@/utils/materialStructure'
import { locatorLabel } from '@/utils/materialReading'
import type { KnowledgePoint } from '@/types'

const props = defineProps<{ item: Material; sections: MaterialSection[] }>()
const emit = defineEmits<{ close: []; saved: [notice: string] }>()
const courses = useCoursesStore()
const courseId = props.item.course_id!
const rows = ref(extractStructure(props.sections))
const points = ref<KnowledgePoint[]>([])
const original = ref('')
const description = ref(recommendCourse(props.item.name, props.sections, []).description)
const replace = ref(false)
const loading = ref(true)
const busy = ref(false)
const error = ref('')
const nodes = computed(() => selectedNodes(rows.value))
const sameName = (title: string) => points.value.find(p => p.title.trim().toLowerCase() === title.trim().toLowerCase())
const depths = computed(() => {
  const levels: number[] = []
  for (const row of rows.value) levels.push(row.parent === null ? 0 : levels[row.parent] + 1)
  return levels
})
onMounted(async () => {
  try {
    const [course, list] = await Promise.all([courses.getCourse(courseId), knowledgePointsApi.listByCourse(courseId)])
    original.value = course.description
    points.value = list
    loading.value = false
  } catch (e) { error.value = message(e) }
})
async function apply() {
  if (loading.value || busy.value || (!replace.value && !nodes.value.length)) return
  busy.value = true
  error.value = ''
  try {
    const result = await materialStudy.apply({
      id: props.item.id, course_id: courseId, original_description: original.value,
      description: replace.value ? description.value : null, nodes: nodes.value,
    })
    await courses.fetchCourses(true)
    emit('saved', '已新增 ' + result.created + ' 个知识点，合并 ' + result.reused + ' 项' + (replace.value ? '，已更新课程简介' : ''))
  } catch (e) { error.value = message(e) }
  finally { busy.value = false }
}
</script>

<template>
  <BaseModal :open="true" title="课程结构草案" :width="840" @close="!busy && emit('close')">
    <fieldset :disabled="busy || loading">
      <strong>{{ item.course_name }} · {{ item.name }}</strong>
      <label><input type="checkbox" v-model="replace" /> 更新课程简介</label>
      <small v-if="original">原简介（勾选后替换） · {{ original }}</small>
      <textarea v-model="description" maxlength="500" rows="3" aria-label="建议课程简介" />
      <div class="line">
        <strong>知识点 · 已选 {{ nodes.length }} / {{ rows.length }}</strong>
        <button class="ghost-button" @click="rows.forEach(r => r.selected = true)">全选</button>
        <button class="ghost-button" @click="rows.forEach(r => r.selected = false)">全不选</button>
      </div>
      <small>本地按标题和段落提取，最多 100 项。合并会保留已有节点、层级和定位。取消父项时子项上移。</small>
      <small v-if="!rows.length">没有可用文字，扫描页请先识别。</small>
      <div v-for="(row, i) in rows" :key="i" class="line branch"
        :style="{ marginLeft: Math.min(depths[i], 5) * 14 + 'px' }">
        <label><input type="checkbox" v-model="row.selected" /> {{ i + 1 }}</label>
        <input class="title" v-model="row.title" maxlength="80" :disabled="!!row.merge" aria-label="知识点标题" />
        <FilterSelect
          :model-value="row.parent ?? ''"
          aria-label="父知识点"
          :disabled="!!row.merge"
          @update:model-value="row.parent = $event === '' ? null : Number($event)"
        >
          <option value="">顶层</option>
          <option v-for="(p, j) in rows.slice(0, i)" :key="j" :value="j">归入 {{ j + 1 }} · {{ p.title }}</option>
        </FilterSelect>
        <FilterSelect v-model="row.merge" aria-label="合并到已有知识点">
          <option value="">{{ sameName(row.title) ? '同名合并' : '新增或同名合并' }}</option>
          <option v-for="p in points" :key="p.id" :value="p.id">合并到 {{ p.title }}</option>
        </FilterSelect>
        <small>{{ locatorLabel(item.kind, row.locator) }}</small>
      </div>
    </fieldset>
    <p v-if="error" class="alert-bar alert-bar--error" role="alert">{{ error }}</p>
    <template #footer>
      <button class="ghost-button" :disabled="busy" @click="emit('close')">取消</button>
      <button class="primary-button" :disabled="loading || busy || (!replace && !nodes.length)" @click="apply">确认写入并关联</button>
    </template>
  </BaseModal>
</template>

<style scoped>
fieldset { display: grid; gap: 10px; border: 0; padding: 0; min-width: 0; max-height: 60vh; overflow: auto; }
.line { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
.branch { border-left: 2px solid var(--color-border); padding-left: 8px; }
.title { flex: 1; min-width: 130px; }
textarea, input.title {
  color: inherit;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 6px;
  padding: 6px;
}
textarea { width: 100%; }
.filter-select { max-width: 155px; }
small { color: var(--color-text-secondary); overflow-wrap: anywhere; }
</style>
