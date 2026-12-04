<script setup lang="ts">
import { onMounted, ref } from 'vue'

import { adminApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Category } from '@/api/types'
import { formatNumber, t } from '@/i18n'
import { useToastStore } from '@/stores/toast'

const toast = useToastStore()
const categories = ref<Category[]>([])
const loading = ref(true)
const newName = ref('')
const createError = ref('')
const editingId = ref<number | null>(null)
const editName = ref('')
const busy = ref(false)

async function load(): Promise<void> {
  try {
    categories.value = await adminApi.categories()
  } catch (err) {
    toast.error(err)
  } finally {
    loading.value = false
  }
}
onMounted(load)

function message(err: unknown): string {
  if (err instanceof ApiError) return err.field('name') ?? err.display
  return t('errors.generic')
}

async function create(): Promise<void> {
  if (busy.value) return
  busy.value = true
  createError.value = ''
  try {
    await adminApi.createCategory(newName.value)
    newName.value = ''
    toast.success(t('admin.categories.created'))
    await load()
  } catch (err) {
    createError.value = message(err)
  } finally {
    busy.value = false
  }
}

function startEdit(c: Category): void {
  editingId.value = c.id
  editName.value = c.name
}

async function rename(c: Category): Promise<void> {
  if (busy.value) return
  busy.value = true
  try {
    await adminApi.updateCategory(c.id, editName.value)
    editingId.value = null
    toast.success(t('admin.categories.renamed'))
    await load()
  } catch (err) {
    toast.push(message(err), 'error')
  } finally {
    busy.value = false
  }
}

async function remove(c: Category): Promise<void> {
  if (!window.confirm(t('admin.categories.delete_confirm', { name: c.name }))) return
  try {
    await adminApi.deleteCategory(c.id)
    toast.success(t('admin.categories.deleted'))
    await load()
  } catch (err) {
    toast.error(err)
  }
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>{{ $t('titles.categories') }}</h1>
        <p class="muted">{{ $t('admin.categories.lead') }}</p>
      </div>
    </div>

    <form class="card new" novalidate @submit.prevent="create">
      <div class="card-body row">
        <input v-model="newName" class="input spacer" :placeholder="$t('admin.categories.new_placeholder')" maxlength="100" :aria-label="$t('admin.categories.new_placeholder')" :aria-invalid="!!createError" />
        <button class="btn btn-primary" type="submit" :disabled="busy || newName.trim().length < 2">{{ $t('admin.categories.add') }}</button>
        <p v-if="createError" class="field-error full-row">{{ createError }}</p>
      </div>
    </form>

    <div class="table-wrap">
      <table class="table">
        <thead>
          <tr>
            <th>{{ $t('common.name') }}</th>
            <th>{{ $t('admin.categories.slug') }}</th>
            <th class="num">{{ $t('admin.categories.active_products') }}</th>
            <th class="num">{{ $t('common.actions') }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="loading"><td colspan="4"><div class="skeleton" style="height: 120px" /></td></tr>
          <tr v-for="c in categories" :key="c.id">
            <td>
              <form v-if="editingId === c.id" class="row" @submit.prevent="rename(c)">
                <input v-model="editName" class="input" maxlength="100" :aria-label="$t('admin.categories.name_label')" />
                <button class="btn btn-sm btn-primary" type="submit" :disabled="busy">{{ $t('common.save') }}</button>
                <button class="btn btn-sm" type="button" @click="editingId = null">{{ $t('common.cancel') }}</button>
              </form>
              <strong v-else>{{ c.name }}</strong>
            </td>
            <td class="muted">{{ c.slug }}</td>
            <td class="num">{{ formatNumber(c.product_count) }}</td>
            <td class="num actions">
              <button class="btn btn-sm" type="button" @click="startEdit(c)">{{ $t('common.rename') }}</button>
              <button class="btn btn-sm btn-danger" type="button" :disabled="c.product_count > 0" :title="c.product_count > 0 ? $t('admin.categories.has_products') : ''" @click="remove(c)">{{ $t('common.delete') }}</button>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.new {
  margin-bottom: 16px;
}

.full-row {
  flex-basis: 100%;
}

.actions {
  white-space: nowrap;
}

.actions .btn + .btn {
  margin-left: 6px;
}
</style>
