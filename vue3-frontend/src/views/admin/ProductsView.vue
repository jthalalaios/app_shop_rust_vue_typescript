<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'

import { adminApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Category, Paginated, Product, ProductInput, ProductQuery } from '@/api/types'
import EmptyState from '@/components/EmptyState.vue'
import ModalDialog from '@/components/ModalDialog.vue'
import PaginationBar from '@/components/PaginationBar.vue'
import ProductImage from '@/components/ProductImage.vue'
import { useDebounced } from '@/composables/useDebounced'
import { useLatest } from '@/composables/useLatest'
import { useToastStore } from '@/stores/toast'
import { centsToInput, formatMoney, toCents } from '@/utils/format'

const toast = useToastStore()
const latest = useLatest()

const categories = ref<Category[]>([])
const result = ref<Paginated<Product> | null>(null)
const loading = ref(false)

const filters = reactive<{ search: string; status: 'all' | 'active' | 'inactive'; category_id: number | ''; page: number }>({
  search: '',
  status: 'all',
  category_id: '',
  page: 1,
})
const search = ref('')
const debouncedSearch = useDebounced(search, 350)
watch(debouncedSearch, (v) => {
  filters.search = v.trim()
  filters.page = 1
})

async function load(): Promise<void> {
  loading.value = true
  const query: ProductQuery = {
    page: filters.page,
    per_page: 20,
    search: filters.search || undefined,
    status: filters.status,
    category_id: filters.category_id || undefined,
    sort: 'newest',
  }
  try {
    const page = await latest((signal) => adminApi.products(query, signal))
    if (page) result.value = page
  } catch (err) {
    toast.error(err, 'Could not load products.')
  } finally {
    loading.value = false
  }
}

watch(filters, load, { deep: true })
onMounted(async () => {
  void load()
  categories.value = await adminApi.categories().catch(() => [])
})

// ---------------------------------------------------------------- editor
const editorOpen = ref(false)
const editing = ref<Product | null>(null)
const saving = ref(false)
const errors = ref<Record<string, string[]>>({})
const form = reactive({ category_id: 0, name: '', description: '', price: '', stock: 0, image_url: '', is_active: true })

function openEditor(product: Product | null): void {
  editing.value = product
  errors.value = {}
  Object.assign(form, {
    category_id: product?.category_id ?? categories.value[0]?.id ?? 0,
    name: product?.name ?? '',
    description: product?.description ?? '',
    price: product ? centsToInput(product.price_cents) : '',
    stock: product?.stock ?? 0,
    image_url: product?.image_url ?? '',
    is_active: product?.is_active ?? true,
  })
  editorOpen.value = true
}

async function save(): Promise<void> {
  const price = toCents(form.price)
  if (price === undefined) {
    errors.value = { price_cents: ['Enter a valid price.'] }
    return
  }
  const input: ProductInput = {
    category_id: Number(form.category_id),
    name: form.name,
    description: form.description,
    price_cents: price,
    stock: Number(form.stock),
    image_url: form.image_url.trim() || null,
    is_active: form.is_active,
  }
  saving.value = true
  errors.value = {}
  try {
    if (editing.value) {
      await adminApi.updateProduct(editing.value.id, input)
      toast.success('Product updated.')
    } else {
      await adminApi.createProduct(input)
      toast.success('Product created.')
    }
    editorOpen.value = false
    await load()
  } catch (err) {
    if (err instanceof ApiError && err.isValidation) errors.value = err.errors
    else toast.error(err)
  } finally {
    saving.value = false
  }
}

async function remove(product: Product): Promise<void> {
  if (!window.confirm(`Delete “${product.name}”? Past orders keep their copy of the name and price.`)) return
  try {
    await adminApi.deleteProduct(product.id)
    toast.success('Product deleted.')
    await load()
  } catch (err) {
    toast.error(err)
  }
}

const first = (field: string) => errors.value[field]?.[0]
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>Products</h1>
        <p class="muted">{{ result?.meta.total.toLocaleString() ?? '…' }} products in the catalog</p>
      </div>
      <button class="btn btn-primary" type="button" :disabled="categories.length === 0" @click="openEditor(null)">+ New product</button>
    </div>

    <div class="toolbar">
      <input v-model="search" class="input" type="search" placeholder="Search by name…" aria-label="Search products" maxlength="100" />
      <select v-model="filters.category_id" class="select" aria-label="Category" @change="filters.page = 1">
        <option value="">All categories</option>
        <option v-for="c in categories" :key="c.id" :value="c.id">{{ c.name }}</option>
      </select>
      <select v-model="filters.status" class="select" aria-label="Status" @change="filters.page = 1">
        <option value="all">All statuses</option>
        <option value="active">Active</option>
        <option value="inactive">Hidden</option>
      </select>
    </div>

    <EmptyState v-if="result && result.data.length === 0" title="No products match" text="Change the filters or create a product." />
    <div v-else class="table-wrap" :class="{ dimmed: loading }">
      <table class="table">
        <thead>
          <tr>
            <th>Product</th>
            <th>Category</th>
            <th class="num">Price</th>
            <th class="num">Stock</th>
            <th>Status</th>
            <th class="num">Actions</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="!result">
            <td colspan="6"><div class="skeleton" style="height: 200px" /></td>
          </tr>
          <tr v-for="p in result?.data" :key="p.id">
            <td>
              <div class="product-cell">
                <ProductImage :name="p.name" :image-url="p.image_url" :category="p.category_name" size="thumb" />
                <div>
                  <strong>{{ p.name }}</strong>
                  <div class="muted small">#{{ p.id }}</div>
                </div>
              </div>
            </td>
            <td>{{ p.category_name }}</td>
            <td class="num">{{ formatMoney(p.price_cents) }}</td>
            <td class="num">
              <span :class="{ 'badge badge-danger': p.stock === 0, 'badge badge-warning': p.stock > 0 && p.stock < 10 }">{{ p.stock }}</span>
            </td>
            <td>
              <span class="badge" :class="p.is_active ? 'badge-success' : ''">{{ p.is_active ? 'Active' : 'Hidden' }}</span>
            </td>
            <td class="num actions">
              <button class="btn btn-sm" type="button" @click="openEditor(p)">Edit</button>
              <button class="btn btn-sm btn-danger" type="button" @click="remove(p)">Delete</button>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
    <PaginationBar v-if="result" :meta="result.meta" @change="(p) => (filters.page = p)" />

    <ModalDialog :open="editorOpen" :title="editing ? `Edit ${editing.name}` : 'New product'" wide @close="editorOpen = false">
      <form class="form-grid" novalidate @submit.prevent="save">
        <div class="field full">
          <label for="p-name">Name</label>
          <input id="p-name" v-model="form.name" class="input" required maxlength="200" :aria-invalid="!!first('name')" />
          <p v-if="first('name')" class="field-error">{{ first('name') }}</p>
        </div>
        <div class="field">
          <label for="p-category">Category</label>
          <select id="p-category" v-model="form.category_id" class="select" :aria-invalid="!!first('category_id')">
            <option v-for="c in categories" :key="c.id" :value="c.id">{{ c.name }}</option>
          </select>
          <p v-if="first('category_id')" class="field-error">{{ first('category_id') }}</p>
        </div>
        <div class="field">
          <label for="p-price">Price (€)</label>
          <input id="p-price" v-model="form.price" class="input" type="number" min="0" step="0.01" required :aria-invalid="!!first('price_cents')" />
          <p v-if="first('price_cents')" class="field-error">{{ first('price_cents') }}</p>
        </div>
        <div class="field">
          <label for="p-stock">Stock</label>
          <input id="p-stock" v-model.number="form.stock" class="input" type="number" min="0" step="1" required :aria-invalid="!!first('stock')" />
          <p v-if="first('stock')" class="field-error">{{ first('stock') }}</p>
        </div>
        <div class="field">
          <label for="p-image">Image URL (https, optional)</label>
          <input id="p-image" v-model="form.image_url" class="input" type="url" placeholder="https://…" maxlength="2048" :aria-invalid="!!first('image_url')" />
          <p v-if="first('image_url')" class="field-error">{{ first('image_url') }}</p>
        </div>
        <div class="field full">
          <label for="p-description">Description</label>
          <textarea id="p-description" v-model="form.description" class="textarea" maxlength="5000" :aria-invalid="!!first('description')" />
          <p v-if="first('description')" class="field-error">{{ first('description') }}</p>
        </div>
        <label class="checkbox full">
          <input v-model="form.is_active" type="checkbox" />
          Visible in the store
        </label>
        <p v-if="first('body')" class="field-error full">{{ first('body') }}</p>
        <div class="row full end">
          <button class="btn" type="button" @click="editorOpen = false">Cancel</button>
          <button class="btn btn-primary" type="submit" :disabled="saving">{{ saving ? 'Saving…' : 'Save product' }}</button>
        </div>
      </form>
    </ModalDialog>
  </div>
</template>

<style scoped>
.toolbar {
  display: grid;
  grid-template-columns: minmax(0, 2fr) minmax(0, 1fr) minmax(0, 1fr);
  gap: 12px;
  margin-bottom: 16px;
}

.product-cell {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 240px;
}

.small {
  font-size: 0.8rem;
}

.actions {
  white-space: nowrap;
}

.actions .btn + .btn {
  margin-left: 6px;
}

.end {
  justify-content: flex-end;
}

.dimmed {
  opacity: 0.6;
}

@media (max-width: 700px) {
  .toolbar {
    grid-template-columns: 1fr;
  }
}
</style>
