<script setup lang="ts">
// Product catalog. The URL is the single source of truth for filters and page, so results
// are shareable, bookmarkable and survive reloads / back navigation.

import { computed, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter, type LocationQueryRaw } from 'vue-router'

import { catalogApi } from '@/api'
import type { Category, Paginated, Product, ProductQuery, ProductSort } from '@/api/types'
import EmptyState from '@/components/EmptyState.vue'
import PaginationBar from '@/components/PaginationBar.vue'
import ProductCard from '@/components/ProductCard.vue'
import ProductGridSkeleton from '@/components/ProductGridSkeleton.vue'
import { useDebounced } from '@/composables/useDebounced'
import { useLatest } from '@/composables/useLatest'
import { formatNumber, type MessageKey, t } from '@/i18n'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'
import { convertCents, minorToInput, queryInt, queryString, toBaseCents, toMinor } from '@/utils/format'

const PER_PAGE = 24
const SORTS: { value: ProductSort; label: MessageKey }[] = [
  { value: 'newest', label: 'catalog.sort_newest' },
  { value: 'price_asc', label: 'catalog.sort_price_asc' },
  { value: 'price_desc', label: 'catalog.sort_price_desc' },
  { value: 'name', label: 'catalog.sort_name' },
]

const route = useRoute()
const router = useRouter()
const toast = useToastStore()
const currency = useCurrencyStore()
const latest = useLatest()

const categories = ref<Category[]>([])
const result = ref<Paginated<Product> | null>(null)
const loading = ref(false)
const filtersOpen = ref(false)

// Parsed, validated view of the URL query
const query = computed<ProductQuery>(() => {
  const sort = queryString(route.query.sort) as ProductSort
  return {
    page: queryInt(route.query.page) ?? 1,
    per_page: PER_PAGE,
    search: queryString(route.query.search).slice(0, 100) || undefined,
    category_id: queryInt(route.query.category),
    min_price: queryInt(route.query.min),
    max_price: queryInt(route.query.max),
    in_stock: route.query.in_stock === '1' || undefined,
    sort: SORTS.some((s) => s.value === sort) ? sort : 'newest',
  }
})

// Local form state, written back to the URL
const search = ref(query.value.search ?? '')
const debouncedSearch = useDebounced(search, 400)

// The URL keeps base-currency cents (what the API filters on); the inputs show the display
// currency, converted both ways
function centsToDisplay(cents: number | undefined): string {
  if (cents === undefined) return ''
  const c = currency.active
  return minorToInput(c.is_base || !c.rate ? cents : convertCents(cents, c.rate, c.minor_unit, currency.base.minor_unit), c.minor_unit)
}

function displayToCents(value: string, round: (n: number) => number): number | undefined {
  const c = currency.active
  const minor = toMinor(value, c.minor_unit)
  if (minor === undefined) return undefined
  const cents = c.is_base || !c.rate ? minor : toBaseCents(minor, c.rate, c.minor_unit, round, currency.base.minor_unit)
  return Number.isFinite(cents) ? cents : undefined
}

const minPrice = ref(centsToDisplay(query.value.min_price))
const maxPrice = ref(centsToDisplay(query.value.max_price))

watch(
  () => [currency.active.code, query.value.min_price, query.value.max_price] as const,
  () => {
    minPrice.value = centsToDisplay(query.value.min_price)
    maxPrice.value = centsToDisplay(query.value.max_price)
  },
)

function update(changes: LocationQueryRaw, resetPage = true): void {
  const next: LocationQueryRaw = { ...route.query, ...changes }
  if (resetPage) delete next.page
  for (const [k, v] of Object.entries(next)) if (v === undefined || v === null || v === '') delete next[k]
  void router.push({ query: next })
}

watch(debouncedSearch, (value) => {
  if (value.trim() !== (query.value.search ?? '')) update({ search: value.trim() || undefined })
})

// The header search box navigates here with ?search=; keep the input in sync
watch(
  () => query.value.search,
  (value) => {
    if ((value ?? '') !== search.value.trim()) search.value = value ?? ''
  },
)

function applyPrice(): void {
  const min = displayToCents(minPrice.value, Math.floor)
  const max = displayToCents(maxPrice.value, Math.ceil)
  update({ min: min ? String(min) : undefined, max: max ? String(max) : undefined })
}

function clearFilters(): void {
  search.value = ''
  minPrice.value = ''
  maxPrice.value = ''
  void router.push({ query: {} })
}

const activeCategory = computed(() => categories.value.find((c) => c.id === query.value.category_id))
const hasFilters = computed(() => Boolean(query.value.search || query.value.category_id || query.value.min_price || query.value.max_price || query.value.in_stock))

async function load(): Promise<void> {
  loading.value = true
  try {
    const page = await latest((signal) => catalogApi.products(query.value, signal))
    if (page) {
      result.value = page
      // Out-of-range page (e.g. stale link): jump to the last real page
      if (page.data.length === 0 && page.meta.total > 0 && (query.value.page ?? 1) > page.meta.last_page) {
        update({ page: String(page.meta.last_page) }, false)
      }
    }
  } catch (err) {
    toast.error(err, t('catalog.load_failed'))
  } finally {
    loading.value = false
  }
}

// The route also changes while navigating away (before unmount): only reload for this page
watch(query, () => {
  if (route.name === 'catalog') void load()
})

onMounted(async () => {
  void load()
  try {
    categories.value = await catalogApi.categories()
  } catch {
    /* the filter list is optional */
  }
})

function goToPage(page: number): void {
  update({ page: String(page) }, false)
  window.scrollTo({ top: 0, behavior: 'smooth' })
}
</script>

<template>
  <div class="container page">
    <div class="page-head">
      <div>
        <h1>{{ activeCategory?.name ?? (query.search ? $t('catalog.results_for', { term: query.search }) : $t('catalog.all_products')) }}</h1>
        <p class="muted">
          <template v-if="result">{{ $tn('catalog.count', result.meta.total) }}</template>
          <template v-else>&nbsp;</template>
        </p>
      </div>
      <div class="row">
        <button class="btn filters-toggle" type="button" :aria-expanded="filtersOpen" @click="filtersOpen = !filtersOpen">{{ $t('catalog.filters') }}</button>
        <label class="sr-only" for="sort">{{ $t('catalog.sort_by') }}</label>
        <select id="sort" class="select sort" :value="query.sort" @change="update({ sort: ($event.target as HTMLSelectElement).value })">
          <option v-for="s in SORTS" :key="s.value" :value="s.value">{{ $t(s.label) }}</option>
        </select>
      </div>
    </div>

    <div class="layout-sidebar">
      <aside class="filters card" :class="{ open: filtersOpen }" :aria-label="$t('catalog.filters')">
        <div class="card-body stack">
          <div class="field">
            <label for="catalog-search">{{ $t('common.search') }}</label>
            <input id="catalog-search" v-model="search" class="input" type="search" :placeholder="$t('catalog.search_placeholder')" maxlength="100" />
          </div>

          <div class="field">
            <span class="label">{{ $t('catalog.category') }}</span>
            <div class="category-list">
              <button type="button" class="cat" :class="{ active: !query.category_id }" @click="update({ category: undefined })">{{ $t('catalog.all_categories') }}</button>
              <button
                v-for="c in categories"
                :key="c.id"
                type="button"
                class="cat"
                :class="{ active: c.id === query.category_id }"
                @click="update({ category: String(c.id) })"
              >
                <span>{{ c.name }}</span>
                <span class="muted count">{{ formatNumber(c.product_count) }}</span>
              </button>
            </div>
          </div>

          <form class="field" @submit.prevent="applyPrice">
            <span class="label">{{ $t('catalog.price', { symbol: currency.active.symbol }) }}</span>
            <div class="price-range">
              <input v-model="minPrice" class="input" type="number" min="0" :step="currency.active.minor_unit ? 10 ** -currency.active.minor_unit : 1" :placeholder="$t('catalog.min')" :aria-label="$t('catalog.min_label')" />
              <span class="muted">–</span>
              <input v-model="maxPrice" class="input" type="number" min="0" :step="currency.active.minor_unit ? 10 ** -currency.active.minor_unit : 1" :placeholder="$t('catalog.max')" :aria-label="$t('catalog.max_label')" />
            </div>
            <button class="btn btn-sm" type="submit">{{ $t('catalog.apply_price') }}</button>
          </form>

          <label class="checkbox">
            <input type="checkbox" :checked="query.in_stock" @change="update({ in_stock: ($event.target as HTMLInputElement).checked ? '1' : undefined })" />
            {{ $t('catalog.in_stock_only') }}
          </label>

          <button v-if="hasFilters" class="btn btn-ghost btn-sm" type="button" @click="clearFilters">{{ $t('catalog.clear_all') }}</button>
        </div>
      </aside>

      <section aria-live="polite">
        <ProductGridSkeleton v-if="loading && !result" :count="12" />
        <template v-else-if="result">
          <EmptyState v-if="result.data.length === 0" :title="$t('catalog.none_title')" :text="$t('catalog.none_text')">
            <button class="btn btn-primary" type="button" @click="clearFilters">{{ $t('catalog.clear') }}</button>
          </EmptyState>
          <div v-else class="product-grid" :class="{ dimmed: loading }">
            <ProductCard v-for="p in result.data" :key="p.id" :product="p" />
          </div>
          <PaginationBar :meta="result.meta" @change="goToPage" />
        </template>
      </section>
    </div>
  </div>
</template>

<style scoped>
.sort {
  width: auto;
  min-width: 190px;
}

.filters {
  position: sticky;
  top: 84px;
}

.category-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 320px;
  overflow: auto;
}

.cat {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 10px;
  border: 0;
  border-radius: var(--radius-sm);
  background: none;
  color: var(--text);
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.cat:hover {
  background: var(--surface-2);
}

.cat.active {
  background: var(--primary-soft);
  color: var(--primary);
  font-weight: 700;
}

.count {
  font-size: 0.8rem;
}

.price-range {
  display: flex;
  align-items: center;
  gap: 8px;
}

.dimmed {
  opacity: 0.55;
  transition: opacity 0.2s;
}

.filters-toggle {
  display: none;
}

@media (max-width: 900px) {
  .filters-toggle {
    display: inline-flex;
  }

  .filters {
    display: none;
    position: static;
  }

  .filters.open {
    display: block;
  }
}
</style>
