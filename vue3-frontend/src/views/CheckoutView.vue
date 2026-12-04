<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'

import { ordersApi } from '@/api'
import { ApiError } from '@/api/http'
import EmptyState from '@/components/EmptyState.vue'
import { useAuthStore } from '@/stores/auth'
import { useCartStore } from '@/stores/cart'
import { useToastStore } from '@/stores/toast'
import { formatMoney } from '@/utils/format'

const cart = useCartStore()
const auth = useAuthStore()
const toast = useToastStore()
const router = useRouter()

const form = reactive({
  shipping_name: auth.user?.name ?? '',
  shipping_address: '',
  shipping_city: '',
  shipping_postal_code: '',
  notes: '',
})
const errors = ref<Record<string, string[]>>({})
const submitting = ref(false)

/** Errors about cart lines ("items.2.quantity") shown next to the product they concern */
const lineErrors = computed(() => {
  const out: Record<number, string> = {}
  for (const [field, messages] of Object.entries(errors.value)) {
    const match = /^items\.(\d+)\./.exec(field)
    const line = match ? cart.lines[Number(match[1])] : undefined
    if (line && messages[0]) out[line.product_id] = messages[0]
  }
  return out
})

async function placeOrder(): Promise<void> {
  if (submitting.value) return
  submitting.value = true
  errors.value = {}
  try {
    const order = await ordersApi.create(
      {
        items: cart.lines.map((l) => ({ product_id: l.product_id, quantity: l.quantity })),
        shipping_name: form.shipping_name,
        shipping_address: form.shipping_address,
        shipping_city: form.shipping_city,
        shipping_postal_code: form.shipping_postal_code,
        notes: form.notes.trim() || null,
      },
      cart.checkoutKey,
    )
    cart.clear()
    toast.success(`Order #${order.id} placed. Thank you!`)
    void router.replace({ name: 'order', params: { id: order.id } })
  } catch (err) {
    if (err instanceof ApiError && err.isValidation) {
      errors.value = err.errors
      toast.push('Please check the highlighted fields.', 'error')
    } else {
      toast.error(err, 'Could not place the order.')
    }
  } finally {
    submitting.value = false
  }
}

const first = (field: string) => errors.value[field]?.[0]
</script>

<template>
  <div class="container page">
    <h1>Checkout</h1>

    <EmptyState v-if="cart.lines.length === 0" title="Nothing to check out" text="Your cart is empty.">
      <RouterLink to="/products" class="btn btn-primary">Browse products</RouterLink>
    </EmptyState>

    <form v-else class="checkout" novalidate @submit.prevent="placeOrder">
      <section class="card">
        <div class="card-body">
          <h2 class="card-title">Shipping address</h2>
          <div class="form-grid">
            <div class="field full">
              <label for="ship-name">Full name</label>
              <input id="ship-name" v-model="form.shipping_name" class="input" autocomplete="name" required maxlength="100" :aria-invalid="!!first('shipping_name')" />
              <p v-if="first('shipping_name')" class="field-error">{{ first('shipping_name') }}</p>
            </div>
            <div class="field full">
              <label for="ship-address">Street address</label>
              <input id="ship-address" v-model="form.shipping_address" class="input" autocomplete="street-address" required maxlength="255" :aria-invalid="!!first('shipping_address')" />
              <p v-if="first('shipping_address')" class="field-error">{{ first('shipping_address') }}</p>
            </div>
            <div class="field">
              <label for="ship-city">City</label>
              <input id="ship-city" v-model="form.shipping_city" class="input" autocomplete="address-level2" required maxlength="100" :aria-invalid="!!first('shipping_city')" />
              <p v-if="first('shipping_city')" class="field-error">{{ first('shipping_city') }}</p>
            </div>
            <div class="field">
              <label for="ship-postal">Postal code</label>
              <input id="ship-postal" v-model="form.shipping_postal_code" class="input" autocomplete="postal-code" required maxlength="20" :aria-invalid="!!first('shipping_postal_code')" />
              <p v-if="first('shipping_postal_code')" class="field-error">{{ first('shipping_postal_code') }}</p>
            </div>
            <div class="field full">
              <label for="ship-notes">Delivery notes (optional)</label>
              <textarea id="ship-notes" v-model="form.notes" class="textarea" maxlength="500" />
              <p v-if="first('notes')" class="field-error">{{ first('notes') }}</p>
            </div>
          </div>
        </div>
      </section>

      <aside class="card summary">
        <div class="card-body">
          <h2 class="card-title">Your order</h2>
          <ul class="items">
            <li v-for="line in cart.lines" :key="line.product_id">
              <div class="row item-row">
                <span class="item-name">{{ line.quantity }} × {{ line.name }}</span>
                <span class="price">{{ formatMoney(line.price_cents * line.quantity) }}</span>
              </div>
              <p v-if="lineErrors[line.product_id]" class="field-error">{{ lineErrors[line.product_id] }}</p>
            </li>
          </ul>
          <div class="summary-row summary-total">
            <span>Total</span><span class="price">{{ formatMoney(cart.subtotalCents) }}</span>
          </div>
          <p v-if="first('items')" class="field-error">{{ first('items') }}</p>
          <button class="btn btn-primary btn-lg btn-block" type="submit" :disabled="submitting">
            {{ submitting ? 'Placing order…' : 'Place order' }}
          </button>
          <p class="muted small">Payment is collected on delivery. You can cancel while the order is pending.</p>
          <RouterLink to="/cart" class="small">← Back to cart</RouterLink>
        </div>
      </aside>
    </form>
  </div>
</template>

<style scoped>
.checkout {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 380px;
  gap: 24px;
  align-items: start;
}

.items {
  list-style: none;
  margin: 0 0 8px;
  padding: 0;
  display: grid;
  gap: 8px;
}

.item-row {
  justify-content: space-between;
  flex-wrap: nowrap;
}

.item-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.summary {
  position: sticky;
  top: 84px;
}

.summary .btn {
  margin-top: 16px;
}

.small {
  font-size: 0.85rem;
}

@media (max-width: 860px) {
  .checkout {
    grid-template-columns: 1fr;
  }
}
</style>
