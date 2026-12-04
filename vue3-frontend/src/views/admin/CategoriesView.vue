<script setup lang="ts">
import { onMounted, ref } from 'vue'

import { adminApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Category } from '@/api/types'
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
  if (err instanceof ApiError) return err.field('name') ?? err.message
  return 'Something went wrong.'
}

async function create(): Promise<void> {
  if (busy.value) return
  busy.value = true
  createError.value = ''
  try {
    await adminApi.createCategory(newName.value)
    newName.value = ''
    toast.success('Category created.')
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
    toast.success('Category renamed.')
    await load()
  } catch (err) {
    toast.push(message(err), 'error')
  } finally {
    busy.value = false
  }
}

async function remove(c: Category): Promise<void> {
  if (!window.confirm(`Delete the category “${c.name}”?`)) return
  try {
    await adminApi.deleteCategory(c.id)
    toast.success('Category deleted.')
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
        <h1>Categories</h1>
        <p class="muted">Categories with products cannot be deleted.</p>
      </div>
    </div>

    <form class="card new" novalidate @submit.prevent="create">
      <div class="card-body row">
        <input v-model="newName" class="input spacer" placeholder="New category name" maxlength="100" aria-label="New category name" :aria-invalid="!!createError" />
        <button class="btn btn-primary" type="submit" :disabled="busy || newName.trim().length < 2">Add category</button>
        <p v-if="createError" class="field-error full-row">{{ createError }}</p>
      </div>
    </form>

    <div class="table-wrap">
      <table class="table">
        <thead>
          <tr><th>Name</th><th>Slug</th><th class="num">Active products</th><th class="num">Actions</th></tr>
        </thead>
        <tbody>
          <tr v-if="loading"><td colspan="4"><div class="skeleton" style="height: 120px" /></td></tr>
          <tr v-for="c in categories" :key="c.id">
            <td>
              <form v-if="editingId === c.id" class="row" @submit.prevent="rename(c)">
                <input v-model="editName" class="input" maxlength="100" aria-label="Category name" />
                <button class="btn btn-sm btn-primary" type="submit" :disabled="busy">Save</button>
                <button class="btn btn-sm" type="button" @click="editingId = null">Cancel</button>
              </form>
              <strong v-else>{{ c.name }}</strong>
            </td>
            <td class="muted">{{ c.slug }}</td>
            <td class="num">{{ c.product_count.toLocaleString() }}</td>
            <td class="num actions">
              <button class="btn btn-sm" type="button" @click="startEdit(c)">Rename</button>
              <button class="btn btn-sm btn-danger" type="button" :disabled="c.product_count > 0" :title="c.product_count > 0 ? 'Has products' : ''" @click="remove(c)">Delete</button>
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
