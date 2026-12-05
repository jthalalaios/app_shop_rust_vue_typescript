<script setup lang="ts">
import { Permission } from '@/auth/permissions'
import EmptyState from '@/components/EmptyState.vue'
import ProductImage from '@/components/ProductImage.vue'
import QuantityStepper from '@/components/QuantityStepper.vue'
import { useAuthStore } from '@/stores/auth'
import { useCartStore } from '@/stores/cart'
import { useCurrencyStore } from '@/stores/currency'

const cart = useCartStore()
const currency = useCurrencyStore()
const auth = useAuthStore()
</script>

<template>
  <div class="container page">
    <div class="page-head">
      <h1>{{ $t('cart.title') }}</h1>
      <button v-if="cart.lines.length" class="btn btn-ghost btn-sm" type="button" @click="cart.clear()">{{ $t('cart.empty_cart') }}</button>
    </div>

    <EmptyState v-if="cart.lines.length === 0" :title="$t('cart.empty_title')" :text="$t('cart.empty_text')">
      <RouterLink to="/products" class="btn btn-primary">{{ $t('cart.start_shopping') }}</RouterLink>
    </EmptyState>

    <div v-else class="cart-layout">
      <ul class="lines card">
        <li v-for="line in cart.lines" :key="line.product_id" class="line">
          <ProductImage :name="line.name" :image-url="line.image_url" :category="line.category_name" size="thumb" />
          <div class="line-info">
            <RouterLink :to="{ name: 'product', params: { id: line.product_id } }" class="line-name">{{ line.name }}</RouterLink>
            <span class="muted small">{{ $t('cart.each', { price: currency.format(line.price_cents) }) }}</span>
          </div>
          <QuantityStepper
            :model-value="line.quantity"
            :max="Math.max(1, cart.maxFor(line))"
            :label="$t('product.quantity_of', { name: line.name })"
            @update:model-value="cart.setQuantity(line.product_id, $event)"
          />
          <span class="price line-total">{{ currency.formatLines([line]) }}</span>
          <button class="icon-btn" type="button" :aria-label="$t('cart.remove', { name: line.name })" @click="cart.remove(line.product_id)">
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path fill="currentColor" d="M9 3h6l1 2h4v2H4V5h4zm-3 6h12l-1 12H7z" /></svg>
          </button>
        </li>
      </ul>

      <aside class="card summary">
        <div class="card-body">
          <h2 class="card-title">{{ $t('cart.summary') }}</h2>
          <div class="summary-row"><span class="muted">{{ $t('cart.items') }}</span><span>{{ cart.count }}</span></div>
          <div class="summary-row"><span class="muted">{{ $t('cart.shipping') }}</span><span class="badge badge-success">{{ $t('cart.free') }}</span></div>
          <div class="summary-row summary-total">
            <span>{{ $t('cart.subtotal') }}</span><span class="price">{{ currency.formatLines(cart.lines) }}</span>
          </div>
          <p v-if="currency.isConverted" class="muted small">
            {{ $t('money.converted_note', { currency: currency.active.code, base: currency.base.code }) }}
          </p>
          <p class="muted small">{{ $t('cart.confirm_note') }}</p>
          <RouterLink v-if="!auth.isAuthenticated" :to="{ name: 'login', query: { redirect: '/checkout' } }" class="btn btn-primary btn-lg btn-block">
            {{ $t('cart.sign_in_to_checkout') }}
          </RouterLink>
          <RouterLink v-else-if="auth.can(Permission.OrdersCreate)" to="/checkout" class="btn btn-primary btn-lg btn-block">{{ $t('cart.checkout') }}</RouterLink>
        </div>
      </aside>
    </div>
  </div>
</template>

<style scoped>
.cart-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 340px;
  gap: 24px;
  align-items: start;
}

.lines {
  list-style: none;
  margin: 0;
  padding: 0;
}

.line {
  display: grid;
  grid-template-columns: 56px minmax(0, 1fr) auto 110px 40px;
  align-items: center;
  gap: 14px;
  padding: 14px 16px;
  border-bottom: 1px solid var(--border);
}

.line:last-child {
  border-bottom: 0;
}

.line-info {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.line-name {
  color: var(--text);
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.line-total {
  text-align: right;
}

.small {
  font-size: 0.85rem;
}

.summary {
  position: sticky;
  top: 84px;
}

@media (max-width: 860px) {
  .cart-layout {
    grid-template-columns: 1fr;
  }

  .line {
    grid-template-columns: 56px minmax(0, 1fr) 40px;
  }

  .line :deep(.stepper),
  .line-total {
    grid-column: 2;
    text-align: left;
  }
}
</style>
