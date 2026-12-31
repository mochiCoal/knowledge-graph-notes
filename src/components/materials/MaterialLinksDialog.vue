<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import BaseModal from '@/components/common/BaseModal.vue'
import FilterSelect from '@/components/common/FilterSelect.vue'
import { knowledgePointsApi } from '@/services/knowledgePoints'
import { message, materials, type Material, type MaterialPointLink, type MaterialTag } from '@/services/materials'
import { tagsApi } from '@/services/tags'
import type { KnowledgePoint, Tag } from '@/types'
import { locatorTag, materialRangeLabel } from '@/utils/materialReading'

const props = defineProps<{ open: boolean; material: Material }>()
const emit = defineEmits<{ close: []; changed: [] }>()

const links = ref<MaterialPointLink[]>([])
const tags = ref<MaterialTag[]>([])
const points = ref<KnowledgePoint[]>([])
const allTags = ref<Tag[]>([])
const loading = ref(false)
const busy = ref(false)
const error = ref('')
const linkPointId = ref('')
const linkLocator = ref('')
const linkEndLocator = ref('')
const tagChoice = ref('')
const newTag = ref('')
let request = 0

const kind = computed(() => props.material.kind)
const locatorPlaceholder = computed(() => {
  const tag = locatorTag(kind.value)
  if (tag === 'page') return 'page:1（可选）'
  if (tag === 'slide') return 'slide:1（可选）'
  if (tag === 'block') return 'block:0（可选）'
  return 'offset:0（可选）'
})
const availableTags = computed(() => {
  const attached = new Set(tags.value.map((tag) => tag.id))
  return allTags.value.filter((tag) => !attached.has(tag.id))
})
const rangeLabel = (link: MaterialPointLink) =>
  materialRangeLabel(kind.value, link.locator, link.end_locator) || '全文'

async function load(token = ++request) {
  if (!props.open || !props.material.id) return
  loading.value = true
  error.value = ''
  try {
    const [nextLinks, nextTags, nextPoints, nextAllTags] = await Promise.all([
      materials.links(props.material.id),
      materials.tags(props.material.id),
      props.material.course_id
        ? knowledgePointsApi.listByCourse(props.material.course_id)
        : Promise.resolve([]),
      tagsApi.list(),
    ])
    if (token !== request) return
    links.value = nextLinks
    tags.value = nextTags
    points.value = nextPoints
    allTags.value = nextAllTags
    if (!nextPoints.some((point) => point.id === linkPointId.value)) linkPointId.value = ''
    if (!nextAllTags.some((tag) => tag.id === tagChoice.value)) tagChoice.value = ''
  } catch (e) {
    if (token === request) error.value = message(e)
  } finally {
    if (token === request) loading.value = false
  }
}

async function refreshAll() {
  await load(++request)
  emit('changed')
}

watch(
  () => [props.open, props.material.id] as const,
  ([open]) => {
    if (!open) return
    links.value = []
    tags.value = []
    points.value = []
    linkPointId.value = ''
    linkLocator.value = ''
    linkEndLocator.value = ''
    tagChoice.value = ''
    newTag.value = ''
    void load()
  },
  { immediate: true },
)

async function addLink() {
  if (busy.value) return
  const pointId = linkPointId.value
  if (!pointId) {
    error.value = '请选择要关联的知识点'
    return
  }
  const locator = linkLocator.value.trim() || null
  const endLocator = linkEndLocator.value.trim() || null
  if ((locator === null) !== (endLocator === null)) {
    error.value = '起止位置需要同时填写，或都留空表示全文'
    return
  }
  busy.value = true
  error.value = ''
  try {
    await materials.addLink(props.material.id, pointId, locator, endLocator)
    linkLocator.value = ''
    linkEndLocator.value = ''
    await refreshAll()
  } catch (e) {
    error.value = message(e)
  } finally {
    busy.value = false
  }
}

async function removeLink(link: MaterialPointLink) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    await materials.removeLink(props.material.id, link.knowledge_point_id)
    await refreshAll()
  } catch (e) {
    error.value = message(e)
  } finally {
    busy.value = false
  }
}

async function attachExistingTag() {
  if (busy.value || !tagChoice.value) return
  busy.value = true
  error.value = ''
  try {
    await materials.attachTag(props.material.id, tagChoice.value)
    tagChoice.value = ''
    await refreshAll()
  } catch (e) {
    error.value = message(e)
  } finally {
    busy.value = false
  }
}

async function createAndAttachTag() {
  if (busy.value) return
  const name = newTag.value.trim()
  if (!name) {
    error.value = '请输入标签名称'
    return
  }
  busy.value = true
  error.value = ''
  try {
    const tag = await tagsApi.create(name)
    await materials.attachTag(props.material.id, tag.id)
    newTag.value = ''
    await refreshAll()
  } catch (e) {
    error.value = message(e)
  } finally {
    busy.value = false
  }
}

async function detachTag(tag: MaterialTag) {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    await materials.detachTag(props.material.id, tag.id)
    await refreshAll()
  } catch (e) {
    error.value = message(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <BaseModal :open="open" :title="`关联知识点与标签 · ${material.name}`" :width="680" @close="emit('close')">
    <div class="links-dialog">
      <p v-if="error" class="alert-bar alert-bar--error" role="alert">{{ error }}</p>
      <p v-if="loading" role="status">正在读取关联…</p>
      <template v-else>
        <section>
          <h4>关联知识点 · {{ links.length }}</h4>
          <p v-if="!links.length" class="hint">还没有关联知识点。</p>
          <div v-for="link in links" :key="link.knowledge_point_id" class="row">
            <div>
              <strong>{{ link.knowledge_point_title }}</strong>
              <small>{{ rangeLabel(link) }}</small>
            </div>
            <button type="button" class="ghost-button" :disabled="busy" @click="removeLink(link)">
              解除关联
            </button>
          </div>
          <div class="add-row">
            <FilterSelect v-model="linkPointId" class="select" aria-label="选择知识点" :disabled="busy || !points.length">
              <option value="">选择同一课程的知识点</option>
              <option v-for="point in points" :key="point.id" :value="point.id">
                {{ point.title }}
              </option>
            </FilterSelect>
            <input
              v-model="linkLocator"
              class="input"
              :placeholder="locatorPlaceholder"
              aria-label="起始位置"
              :disabled="busy"
            />
            <input
              v-model="linkEndLocator"
              class="input"
              :placeholder="locatorPlaceholder.replace('（可选）', '')"
              aria-label="结束位置"
              :disabled="busy"
            />
            <button
              type="button"
              class="primary-button"
              :disabled="busy || !linkPointId || !points.length"
              @click="addLink"
            >
              添加关联
            </button>
          </div>
          <p class="hint">
            定位格式：{{ locatorTag(kind) }}:数字；填充结束位置可关联指定范围，留空关联全文。
          </p>
        </section>

        <section>
          <h4>资料标签 · {{ tags.length }}</h4>
          <p v-if="!tags.length" class="hint">还没有标签。</p>
          <div class="tag-list">
            <span v-for="tag in tags" :key="tag.id" class="tag-chip">
              {{ tag.name }}
              <button
                type="button"
                aria-label="移除标签"
                :disabled="busy"
                @click="detachTag(tag)"
              >
                ×
              </button>
            </span>
          </div>
          <div class="add-row">
            <FilterSelect v-model="tagChoice" class="select" aria-label="选择已有标签" :disabled="busy || !availableTags.length">
              <option value="">选择已有标签</option>
              <option v-for="tag in availableTags" :key="tag.id" :value="tag.id">
                {{ tag.name }}
              </option>
            </FilterSelect>
            <button
              type="button"
              class="ghost-button"
              :disabled="busy || !tagChoice"
              @click="attachExistingTag"
            >
              添加标签
            </button>
            <input
              v-model="newTag"
              class="input"
              maxlength="30"
              placeholder="或新建标签名称"
              aria-label="新建标签名称"
              :disabled="busy"
              @keydown.enter.prevent="createAndAttachTag"
            />
            <button
              type="button"
              class="ghost-button"
              :disabled="busy || !newTag.trim()"
              @click="createAndAttachTag"
            >
              新建并添加
            </button>
          </div>
        </section>
      </template>
    </div>
    <template #footer>
      <button type="button" class="primary-button" @click="emit('close')">关闭</button>
    </template>
  </BaseModal>
</template>

<style scoped>
.links-dialog {
  display: grid;
  gap: 16px;
  max-height: 65vh;
  overflow: auto;
}
.links-dialog section {
  display: grid;
  gap: 8px;
}
.links-dialog h4 {
  margin: 0;
  font-size: 13px;
  color: var(--color-text-secondary);
}
.row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border: 1px solid var(--color-border);
  border-radius: 8px;
}
.row > div {
  display: grid;
  gap: 2px;
}
.row small,
.hint {
  color: var(--color-text-muted);
  font-size: 12px;
}
.add-row {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.add-row :is(.input, .select) {
  flex: 1 1 132px;
  min-width: 0;
  height: 36px;
  padding: 0 10px;
  font-size: 13px;
}
.add-row .select {
  flex-basis: 180px;
}
.tag-list {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.tag-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 3px 8px;
  border-radius: 999px;
  background: var(--color-accent-soft);
  color: var(--color-accent);
  font-size: 12px;
}
.tag-chip button {
  border: none;
  background: none;
  color: inherit;
  cursor: pointer;
}
</style>
