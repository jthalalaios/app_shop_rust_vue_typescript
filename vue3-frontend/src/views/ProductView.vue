<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { catalogApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Product } from '@/api/types'
import EmptyState from '@/components/EmptyState.vue'
import ProductImage from '@/components/ProductImage.vue'
import QuantityStepper from '@/components/QuantityStepper.vue'
import { t } from '@/i18n'
import { useCartStore } from '@/stores/cart'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'

const props = defineProps<{ id: number }>()
const cart = useCartStore()
const toast = useToastStore()
const currency = useCurrencyStore()

const product = ref<Product | null>(null)
const notFound = ref(false)
const loading = ref(true)
const quantity = ref(1)

const inCart = computed(() => cart.lines.find((l) => l.product_id === props.id)?.quantity ?? 0)
const available = computed(() => (product.value ? Math.max(0, cart.maxFor(product.value) - inCart.value) : 0))

watch(
  () => props.id,
  async (id) => {
    loading.value = true
    notFound.value = false
    quantity.value = 1
    try {
      product.value = await catalogApi.product(id)
      document.title = `${product.value.name} · ${t('app.name')}`
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) notFound.value = true
      else toast.error(err, t('product.load_failed'))
    } finally {
      loading.value = false
    }
  },
  { immediate: true },
)

function addToCart(): void {
  if (!product.value) return
  if (cart.add(product.value, quantity.value)) {
    toast.success(t('product.added_qty', { qty: quantity.value, name: product.value.name }))
    quantity.value = 1
  } else {
    toast.push(t('product.no_more_stock'), 'info')
  }
}
</script>

<template>
  <div class="container page">
    <EmptyState v-if="notFound" :title="$t('product.not_found_title')" :text="$t('product.not_found_text')">
      <RouterLink to="/products" class="btn btn-primary">{{ $t('product.browse') }}</RouterLink>
    </EmptyState>

    <div v-else-if="loading" class="detail">
      <div class="skeleton" style="aspect-ratio: 1; border-radius: 20px" />
      <div class="stack">
        <div class="skeleton" style="height: 14px; width: 30%" />
        <div class="skeleton" style="height: 34px; width: 80%" />
        <div class="skeleton" style="height: 28px; width: 25%" />
        <div class="skeleton" style="height: 90px" />
      </div>
    </div>

    <template v-else-if="product">
      <nav class="crumbs muted" :aria-label="$t('product.breadcrumb')">
        <RouterLink to="/products">{{ $t('nav.products') }}</RouterLink>
        <span>/</span>
        <RouterLink :to="{ name: 'catalog', query: { category: product.category_id } }">{{ product.category_name }}</RouterLink>
      </nav>

      <div class="detail">
        <ProductImage :name="product.name" :image-url="product.image_url" :category="product.category_name" size="large" />

        <div class="info">
          <span class="category">{{ product.category_name }}</span>
          <h1>{{ product.name }}</h1>
          <div class="price-line">
            <span class="price big">{{ currency.format(product.price_cents) }}</span>
            <span v-if="product.stock === 0" class="badge badge-danger">{{ $t('product.sold_out') }}</span>
            <span v-else-if="product.stock <= 10" class="badge badge-warning">{{ $t('product.only_left', { count: product.stock }) }}</span>
            <span v-else class="badge badge-success">{{ $t('product.in_stock') }}</span>
          </div>
          <p v-if="currency.isConverted" class="muted small">
            {{ $t('money.converted_note', { currency: currency.active.code, base: currency.base.code }) }}
          </p>

          <p class="description">{{ product.description }}</p>

          <div class="buy card">
            <div class="card-body stack">
              <div v-if="available > 0" class="row">
                <QuantityStepper v-model="quantity" :max="available" />
                <button class="btn btn-primary btn-lg spacer" type="button" @click="addToCart">{{ $t('product.add_to_cart') }}</button>
              </div>
              <p v-else-if="product.stock > 0" class="muted">{{ $t('product.all_in_cart') }}</p>
              <button v-else class="btn btn-lg" type="button" disabled>{{ $t('product.sold_out') }}</button>
              <p v-if="inCart" class="muted small">
                {{ $t('product.in_cart', { count: inCart }) }} · <RouterLink to="/cart">{{ $t('product.view_cart') }}</RouterLink>
              </p>
              <ul class="perks muted">
                <li>{{ $t('product.perk_shipping') }}</li>
                <li>{{ $t('product.perk_returns') }}</li>
                <li>{{ $t('product.perk_secure') }}</li>
              </ul>
            </div>
          </div>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.crumbs {
  display: flex;
  gap: 8px;
  margin-bottom: 18px;
  font-size: 0.9rem;
}

.detail {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 40px;
  align-items: start;
}

.category {
  font-size: 0.8rem;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--primary);
}

.info h1 {
  margin: 8px 0 14px;
}

.price-line {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 18px;
}

.big {
  font-size: 2rem;
}

.description {
  white-space: pre-line;
  color: var(--text-muted);
  font-size: 1.02rem;
  margin: 0 0 22px;
}

.perks {
  list-style: none;
  padding: 0;
  margin: 0;
  display: grid;
  gap: 4px;
  font-size: 0.9rem;
}

.small {
  margin: 0;
  font-size: 0.9rem;
}

@media (max-width: 800px) {
  .detail {
    grid-template-columns: 1fr;
    gap: 24px;
  }
}
</style>
