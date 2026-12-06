<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { useRouter } from 'vue-router'

import { ordersApi } from '@/api'
import { ApiError } from '@/api/http'
import EmptyState from '@/components/EmptyState.vue'
import RateNote from '@/components/RateNote.vue'
import { t } from '@/i18n'
import { formatDuration } from '@/utils/format'
import { currencyName } from '@/i18n/labels'
import { useAuthStore } from '@/stores/auth'
import { useCartStore } from '@/stores/cart'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'

const cart = useCartStore()
const auth = useAuthStore()
const toast = useToastStore()
const currency = useCurrencyStore()
const router = useRouter()

/** How the customer pays: on delivery, or online on the order page (maybe against a deadline) */
const paymentNote = computed(() => {
  const payments = currency.meta?.payments
  if (!payments?.enabled) return t('checkout.payment_note')
  const minutes = payments.unpaid_order_timeout_minutes
  return minutes ? t('checkout.payment_note_deadline', { duration: formatDuration(minutes * 60) }) : t('checkout.payment_note_online')
})

/** The payment currency is the display currency: what the customer sees is what is charged */
const payIn = computed({
  get: () => currency.active.code,
  set: (code: string) => currency.select(code),
})
const payable = computed(() => currency.currencies.filter((c) => c.available))
watch(payIn, () => cart.renewCheckoutKey())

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
        currency: currency.active.code,
        // Pins the price the customer saw: a rate refreshed meanwhile is a 409, never a silent change
        ...(currency.active.is_base || !currency.active.rate ? {} : { expected_rate: currency.active.rate }),
      },
      cart.checkoutKey,
    )
    cart.clear()
    toast.success(t('checkout.placed', { id: order.id }))
    // `pay`: the order page opens the payment form straight away
    void router.replace({ name: 'order', params: { id: order.id }, query: currency.meta?.payments.enabled ? { pay: '1' } : {} })
  } catch (err) {
    if (err instanceof ApiError && err.code === 'currency.rate_changed') {
      // The hourly refresh landed between showing the total and placing the order: show the new
      // prices and let the customer confirm them (same idempotency key: nothing was placed)
      await currency.refresh()
      toast.warning(err.display)
    } else if (err instanceof ApiError && err.isValidation) {
      errors.value = err.errors
      // The currency was withdrawn meanwhile (stale rate): show current prices
      if (err.errors.currency) void currency.refresh()
      const shown = ['items', 'items.', 'currency', 'notes', 'shipping_address', 'shipping_city', 'shipping_name', 'shipping_postal_code']
      toast.push(err.unshown(shown) ?? (err.message || t('errors.check_fields')), 'error', 6000)
    } else {
      // Stock sold meanwhile (409), busy database (503: already retried server side), ...
      toast.error(err, t('checkout.failed'))
    }
  } finally {
    submitting.value = false
  }
}

const first = (field: string) => errors.value[field]?.[0]
</script>

<template>
  <div class="container page">
    <h1>{{ $t('checkout.title') }}</h1>

    <EmptyState v-if="cart.lines.length === 0" :title="$t('checkout.nothing_title')" :text="$t('checkout.nothing_text')">
      <RouterLink to="/products" class="btn btn-primary">{{ $t('checkout.browse') }}</RouterLink>
    </EmptyState>

    <form v-else class="checkout" novalidate @submit.prevent="placeOrder">
      <section class="card">
        <div class="card-body">
          <h2 class="card-title">{{ $t('checkout.shipping_address') }}</h2>
          <div class="form-grid">
            <div class="field full">
              <label for="ship-name">{{ $t('checkout.full_name') }}</label>
              <input id="ship-name" v-model="form.shipping_name" class="input" autocomplete="name" required maxlength="100" :aria-invalid="!!first('shipping_name')" />
              <p v-if="first('shipping_name')" class="field-error">{{ first('shipping_name') }}</p>
            </div>
            <div class="field full">
              <label for="ship-address">{{ $t('checkout.street') }}</label>
              <input id="ship-address" v-model="form.shipping_address" class="input" autocomplete="street-address" required maxlength="255" :aria-invalid="!!first('shipping_address')" />
              <p v-if="first('shipping_address')" class="field-error">{{ first('shipping_address') }}</p>
            </div>
            <div class="field">
              <label for="ship-city">{{ $t('checkout.city') }}</label>
              <input id="ship-city" v-model="form.shipping_city" class="input" autocomplete="address-level2" required maxlength="100" :aria-invalid="!!first('shipping_city')" />
              <p v-if="first('shipping_city')" class="field-error">{{ first('shipping_city') }}</p>
            </div>
            <div class="field">
              <label for="ship-postal">{{ $t('checkout.postal_code') }}</label>
              <input id="ship-postal" v-model="form.shipping_postal_code" class="input" autocomplete="postal-code" required maxlength="20" :aria-invalid="!!first('shipping_postal_code')" />
              <p v-if="first('shipping_postal_code')" class="field-error">{{ first('shipping_postal_code') }}</p>
            </div>
            <div class="field full">
              <label for="ship-notes">{{ $t('checkout.notes') }}</label>
              <textarea id="ship-notes" v-model="form.notes" class="textarea" maxlength="500" />
              <p v-if="first('notes')" class="field-error">{{ first('notes') }}</p>
            </div>
          </div>
        </div>
      </section>

      <aside class="card summary">
        <div class="card-body">
          <h2 class="card-title">{{ $t('checkout.your_order') }}</h2>
          <ul class="items">
            <li v-for="line in cart.lines" :key="line.product_id">
              <div class="row item-row">
                <span class="item-name">{{ line.quantity }} × {{ line.name }}</span>
                <span class="price">{{ currency.formatLines([line]) }}</span>
              </div>
              <p v-if="lineErrors[line.product_id]" class="field-error">{{ lineErrors[line.product_id] }}</p>
            </li>
          </ul>
          <div class="summary-row summary-total">
            <span>{{ $t('common.total') }}</span><span class="price">{{ currency.formatLines(cart.lines) }}</span>
          </div>
          <div v-if="payable.length > 1" class="field">
            <label for="pay-in">{{ $t('checkout.pay_in') }}</label>
            <select id="pay-in" v-model="payIn" class="select" :disabled="submitting">
              <option v-for="c in payable" :key="c.code" :value="c.code">{{ c.code }} · {{ currencyName(c.code, c.name) }}</option>
            </select>
            <p v-if="first('currency')" class="field-error">{{ first('currency') }}</p>
          </div>
          <RateNote />
          <p v-if="first('items')" class="field-error">{{ first('items') }}</p>
          <button class="btn btn-primary btn-lg btn-block" type="submit" :disabled="submitting">
            {{ submitting ? $t('checkout.placing') : $t('checkout.place_order') }}
          </button>
          <p class="muted small">{{ paymentNote }}</p>
          <RouterLink to="/cart" class="small">{{ $t('checkout.back_to_cart') }}</RouterLink>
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
