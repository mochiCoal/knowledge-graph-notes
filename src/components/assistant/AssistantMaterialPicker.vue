<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { materials, type Material } from '@/services/materials'
import type { AssistantMaterialTarget } from '@/utils/assistant'
import { materialStudy, type Checkpoint } from '@/services/materialStudy'
import type { MaterialScope } from './useMaterialStudy'

const props = defineProps<{ target: AssistantMaterialTarget; current?: MaterialScope }>()
const emit = defineEmits<{ close: []; select: [scope: MaterialScope]; library: [] }>()
const items = ref<Material[]>([])
const loading = ref(true)
const failed = ref(false)
const issue = ref('')
const course = ref('')
const filter = ref('')
const selected = ref<string[]>([])
const courses = computed(() => new Map(items.value.map(m => [m.course_id!, m.course_name])))
const byId = computed(() => new Map(items.value.map(m => [m.id, m])))
const chosen = computed(() => course.value
  ? items.value.filter(m => m.course_id === course.value)
  : selected.value.map(id => byId.value.get(id)!))
const visible = computed(() => {
  const word = filter.value.trim().toLowerCase()
  return course.value ? chosen.value : items.value.filter(m =>
    [m.name, m.course_name].some(value => value?.toLowerCase().includes(word)))
})
let closed = false
onBeforeUnmount(() => { closed = true })

async function load() {
  loading.value = true
  failed.value = false
  issue.value = ''
  try {
    const result = await materials.list(false)
    if (closed) return
    items.value = result.filter(m => m.course_id)
    const { material, course: id, invalid } = props.target
    if (invalid) {
      issue.value = '资料参数有冲突，请重新选择范围'
    } else if (material || id) {
      const files = items.value.filter(m => m.course_id === id && (!material || material === m.id))
      if (files.length) emit('select', { course: material ? '' : id!, files })
      else issue.value = material ? '资料已移动或删除，请重新选择' : '这门课没有可用资料，请先导入或重新选择'
    } else if (props.current) {
      const current = props.current
      if (current.files.some(m => byId.value.get(m.id)?.course_id !== m.course_id)) {
        issue.value = '部分资料已移动或删除，请重新选择'
      } else if (current.course) {
        course.value = current.course
      } else {
        selected.value = current.files.map(m => m.id)
      }
    }
  } catch {
    failed.value = true
    issue.value = '无法加载资料列表'
  } finally {
    loading.value = false
  }
}
onMounted(load)

const saved = ref<Checkpoint[]>()
const working = ref(false)
async function progress(id?: string, remove = false) {
  if (working.value) return
  working.value = true
  issue.value = ''
  try {
    if (id && !remove) {
      const restore = await materialStudy.resume(id)
      const files = restore.coverage.map(f => byId.value.get(f.id))
      if (closed || files.some(file => !file)) {
        await materialStudy.drop(id, true)
        issue.value = '范围已变化，请重新选择'
        return
      }
      const scope = restore.input.query.scope
      emit('select', { course: 'course' in scope ? scope.course : '', files: files as Material[], restore })
      return
    }
    if (id) await materialStudy.remove(id)
    saved.value = await materialStudy.checkpoints()
  } catch (e) {
    issue.value = typeof e === 'string' ? e : '无法读取进度，请核对资料和模型配置'
  } finally {
    working.value = false
  }
}

function toggleFile(id: string) {
  const index = selected.value.indexOf(id)
  if (index !== -1) selected.value.splice(index, 1)
  else if (selected.value.length < 100) selected.value.push(id)
}

function confirm() {
  if (!chosen.value.length || (!course.value && chosen.value.length > 100)) return
  emit('select', { course: course.value, files: chosen.value })
}
</script>

<template>
  <BaseModal :open="true" title="选择资料" :width="620" @close="emit('close')">
    <p v-if="loading" role="status">正在核对资料…</p>
    <template v-else>
      <p v-if="issue" class="alert-bar alert-bar--error" role="alert">{{ issue }}</p>
      <button v-if="failed" class="ghost-button" @click="load">重试</button>
      <p v-else-if="!items.length">暂无可用资料，请先在资料库导入教材或讲义。</p>
      <div v-else class="picker">
        <FilterSelect v-model="course" aria-label="检索范围">
          <option value="">勾选单份或多份资料</option>
          <option v-for="[id, name] in courses" :key="id" :value="id">整门课程 · {{ name }}</option>
        </FilterSelect>
        <input v-if="!course" v-model="filter" class="input" type="search"
          placeholder="搜索文件名或课程" aria-label="搜索文件名或课程" />
        <div class="files">
          <label v-for="item in visible" :key="item.id">
            <input v-if="!course" type="checkbox" :value="item.id"
              :checked="selected.includes(item.id)" @change="toggleFile(item.id)"
              :disabled="selected.length >= 100 && !selected.includes(item.id)" />
            <span>{{ item.name }}</span>
            <small>{{ item.course_name }}</small>
          </label>
          <p v-if="!visible.length">没有匹配资料</p>
        </div>
        <small aria-live="polite">已选 {{ chosen.length }} 份{{ course ? ' · 包含本课程全部资料' : ' · 最多勾选 100 份' }}</small>
      </div>
      <button class="ghost-button" :disabled="working" @click="progress()">查看未完成任务</button>
      <div v-if="saved" class="saved">
        <p v-if="!saved.length">没有保存的进度</p>
        <div v-for="item in saved" :key="item.id">
          <span>{{ item.broken ? '进度已损坏或密钥不可用' : (item.question || '全文学习') }}</span>
          <small v-if="!item.broken">已完成 {{ item.done }} 批 · 已尝试 {{ item.sent }} 次{{ item.unknown ? ' · 上次结果未知' : '' }}</small>
          <button v-if="!item.broken" class="ghost-button" :disabled="working" @click="progress(item.id)">恢复并核对</button>
          <button class="ghost-button" :disabled="working" @click="progress(item.id, true)">删除进度</button>
        </div>
      </div>
    </template>
    <template #footer>
      <button v-if="!loading && !items.length && !failed" class="ghost-button" @click="emit('library')">前往资料库</button>
      <button class="ghost-button" @click="emit('close')">取消</button>
      <button class="primary-button" :disabled="loading || !chosen.length" @click="confirm">使用所选资料</button>
    </template>
  </BaseModal>
</template>

<style scoped>
.saved { max-height: 20vh; overflow: auto; }
.saved > div { padding-block: 8px; display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
.saved span { overflow-wrap: anywhere; }
.picker { display: grid; gap: 12px; grid-template-columns: minmax(0, 1fr); }
.files { max-height: 40vh; overflow: auto; border: 1px solid var(--color-border); border-radius: var(--radius-lg); }
label { display: flex; align-items: center; gap: 10px; padding: 11px; overflow-wrap: anywhere; font-size: 13px; }
label + label { border-top: 1px solid var(--color-border); }
label:has(input) { cursor: pointer; }
label:has(input):hover { background: var(--color-surface-soft); }
label:has(input:checked) { background: var(--color-accent-soft); }
small { color: var(--color-text-muted); font-size: 12px; }
label small { margin-left: auto; max-width: 38%; }
</style>
