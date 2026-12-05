<script setup lang="ts">
import { computed } from 'vue'

import type { Product } from '@/api/types'
import ProductImage from '@/components/ProductImage.vue'
import { useCartStore } from '@/stores/cart'
import { t } from '@/i18n'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'

const props = defineProps<{ product: Product }>()
const cart = useCartStore()
const toast = useToastStore()
const currency = useCurrencyStore()

const soldOut = computed(() => props.product.stock < 1)
const lowStock = computed(() => props.product.stock > 0 && props.product.stock <= 10)
const to = computed(() => ({ name: 'product', params: { id: props.product.id, slug: props.product.slug } }))

function addToCart(): void {
  if (cart.add(props.product)) toast.success(t('product.added', { name: props.product.name }))
  else toast.push(t('product.no_more_stock'), 'info')
}
</script>

<template>
  <article class="product-card card">
    <RouterLink :to="to" class="media" tabindex="-1" aria-hidden="true">
      <ProductImage :name="product.name" :image-url="product.image_url" :category="product.category_name" />
      <span v-if="soldOut" class="ribbon badge badge-danger">{{ $t('product.sold_out') }}</span>
      <span v-else-if="lowStock" class="ribbon badge badge-warning">{{ $t('product.only_left', { count: product.stock }) }}</span>
    </RouterLink>
    <div class="body">
      <span class="category">{{ product.category_name }}</span>
      <h3 class="name">
        <RouterLink :to="to">{{ product.name }}</RouterLink>
      </h3>
      <p class="excerpt muted">{{ product.description }}</p>
      <div class="foot">
        <span class="price">{{ currency.format(product.price_cents) }}</span>
        <button class="btn btn-primary btn-sm" type="button" :disabled="soldOut" :aria-label="$t('product.add_named', { name: product.name })" @click="addToCart">
          <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z" /></svg>
          {{ $t('product.add') }}
        </button>
      </div>
    </div>
  </article>
</template>

<style scoped>
.product-card {
  display: flex;
  flex-direction: column;
  overflow: hidden;
  transition: transform 0.25s var(--ease), box-shadow 0.25s var(--ease), border-color 0.25s;
}

.product-card:hover {
  transform: translateY(-4px);
  box-shadow: var(--shadow-lg);
  border-color: color-mix(in srgb, var(--primary) 35%, var(--border));
}

.media {
  position: relative;
  display: block;
}

.media :deep(.product-image) {
  transition: transform 0.4s var(--ease);
}

.product-card:hover .media :deep(.product-image) {
  transform: scale(1.04);
}

.ribbon {
  position: absolute;
  top: 10px;
  left: 10px;
  box-shadow: var(--shadow-sm);
}

.body {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 14px 16px 16px;
  flex: 1;
}

.category {
  font-size: 0.72rem;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  color: var(--primary);
}

.name {
  font-size: 1rem;
  margin: 0;
  line-height: 1.3;
}

.name a {
  color: var(--text);
}

.excerpt {
  margin: 0;
  font-size: 0.85rem;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: auto;
  padding-top: 8px;
}

.price {
  font-size: 1.15rem;
}

@media (max-width: 520px) {
  .excerpt {
    display: none;
  }

  .body {
    padding: 10px 12px 12px;
  }

  .foot {
    flex-direction: column;
    align-items: stretch;
  }
}
</style>
