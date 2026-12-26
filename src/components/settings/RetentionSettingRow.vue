<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { isValidRetentionDays, TRASH_RETENTION_MAX, TRASH_RETENTION_MIN } from '@/services/trash'

const props = defineProps<{
  label: string
  load: () => Promise<number>
  save: (days: number) => Promise<number>
}>()

const savedDays = ref<number | null>(null)
const days = ref<number | ''>('')
const busy = ref(false)
const error = ref('')
const saved = ref(false)
const dirty = computed(() => days.value !== savedDays.value)
const valid = computed(() => days.value !== '' && isValidRetentionDays(days.value))

async function load(): Promise<void> {
  busy.value = true
  error.value = ''
  try {
    savedDays.value = await props.load()
    days.value = savedDays.value
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    busy.value = false
  }
}

async function save(): Promise<void> {
  if (busy.value || !dirty.value || !valid.value || days.value === '') return
  busy.value = true
  error.value = ''
  try {
    savedDays.value = await props.save(days.value)
    days.value = savedDays.value
    saved.value = true
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e)
  } finally {
    busy.value = false
  }
}

function clearFeedback(): void {
  error.value = ''
  saved.value = false
}

onMounted(load)
</script>

<template>
  <form class="retention-row" :aria-label="label + '保留期限'" @submit.prevent="save">
    <div class="retention-info">
      <strong>{{ label }}</strong>
      <p><slot /></p>
      <span v-if="error" class="error" role="alert">{{ error }}</span>
      <span v-else-if="savedDays !== null && !valid" class="error" role="alert">请输入 1–365 之间的整数</span>
      <span v-else-if="saved" class="success" role="status">已保存，保留 {{ savedDays }} 天</span>
    </div>
    <template v-if="savedDays !== null">
      <label class="days-field">
        <input
          v-model.number="days"
          class="input"
          type="number"
          :aria-label="label + '保留天数'"
          :aria-invalid="!valid"
          :min="TRASH_RETENTION_MIN"
          :max="TRASH_RETENTION_MAX"
          :disabled="busy"
          inputmode="numeric"
          required
          @input="clearFeedback"
        />
        天
      </label>
      <button type="submit" class="primary-button" :disabled="busy || !dirty || !valid">
        {{ busy ? '保存中…' : '保存期限' }}
      </button>
      <button
        v-if="dirty"
        type="button"
        class="ghost-button"
        :disabled="busy"
        @click="days = savedDays; clearFeedback()"
      >取消</button>
    </template>
    <span v-else-if="busy" class="spinner" role="status" aria-label="读取保留期限" />
    <button v-else type="button" class="ghost-button" @click="load">重试</button>
  </form>
</template>

<style scoped>
.retention-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 16px 8px;
}

.retention-row + .retention-row {
  border-top: 1px solid var(--color-border);
}

.retention-info {
  flex: 1 1 280px;
  min-width: 0;
  padding-right: 12px;
  font-size: 12px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.retention-info strong { font-size: 13px; font-weight: 600; }
.retention-info p { margin-top: 3px; color: var(--color-text-muted); }
.error { color: var(--color-danger); }
.success { color: var(--color-success); }
.days-field { display: flex; align-items: center; gap: 6px; font-size: 12px; }
.days-field input { width: 80px; }
.retention-row button { padding: 0 12px; }

@container settings (max-width: 560px) {
  .retention-info { flex-basis: 100%; }
}
</style>
