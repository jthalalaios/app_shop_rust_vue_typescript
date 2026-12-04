<script setup lang="ts">
import { computed, ref, watch } from 'vue'

import { ordersApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Order } from '@/api/types'
import EmptyState from '@/components/EmptyState.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatMoney } from '@/utils/format'

const props = defineProps<{ id: number }>()
const auth = useAuthStore()
const toast = useToastStore()

const order = ref<Order | null>(null)
const notFound = ref(false)
const cancelling = ref(false)

const STEPS = ['pending', 'paid', 'shipped', 'delivered'] as const
const stepIndex = computed(() => (order.value ? STEPS.indexOf(order.value.status as (typeof STEPS)[number]) : -1))
const canCancel = computed(() => order.value?.status === 'pending' && order.value.user_id === auth.user?.id)

watch(
  () => props.id,
  async (id) => {
    notFound.value = false
    try {
      order.value = await ordersApi.get(id)
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) notFound.value = true
      else toast.error(err, 'Could not load the order.')
    }
  },
  { immediate: true },
)

async function cancel(): Promise<void> {
  if (!order.value || !window.confirm('Cancel this order? Items go back in stock.')) return
  cancelling.value = true
  try {
    order.value = await ordersApi.cancel(order.value.id)
    toast.success('Order cancelled.')
  } catch (err) {
    toast.error(err)
  } finally {
    cancelling.value = false
  }
}
</script>

<template>
  <div class="container page">
    <EmptyState v-if="notFound" title="Order not found" text="It does not exist or belongs to another account.">
      <RouterLink to="/orders" class="btn btn-primary">My orders</RouterLink>
    </EmptyState>

    <div v-else-if="!order" class="skeleton" style="height: 320px; border-radius: 14px" />

    <template v-else>
      <div class="page-head">
        <div>
          <h1>Order #{{ order.id }}</h1>
          <p class="muted">Placed {{ formatDateTime(order.created_at) }}</p>
        </div>
        <div class="row">
          <StatusBadge :status="order.status" />
          <button v-if="canCancel" class="btn btn-danger btn-sm" type="button" :disabled="cancelling" @click="cancel">Cancel order</button>
        </div>
      </div>

      <ol v-if="order.status !== 'cancelled'" class="progress card" aria-label="Order progress">
        <li v-for="(step, i) in STEPS" :key="step" :class="{ done: i <= stepIndex, current: i === stepIndex }">
          <span class="dot" aria-hidden="true" />
          <span class="step-label">{{ step }}</span>
        </li>
      </ol>
      <p v-else class="alert">This order was cancelled.</p>

      <div class="grid">
        <section class="table-wrap">
          <table class="table">
            <thead>
              <tr><th>Product</th><th class="num">Price</th><th class="num">Qty</th><th class="num">Total</th></tr>
            </thead>
            <tbody>
              <tr v-for="item in order.items" :key="item.id">
                <td>
                  <RouterLink v-if="item.product_id" :to="{ name: 'product', params: { id: item.product_id } }">{{ item.product_name }}</RouterLink>
                  <span v-else>{{ item.product_name }} <span class="muted">(discontinued)</span></span>
                </td>
                <td class="num">{{ formatMoney(item.unit_price_cents) }}</td>
                <td class="num">{{ item.quantity }}</td>
                <td class="num">{{ formatMoney(item.line_total_cents) }}</td>
              </tr>
            </tbody>
            <tfoot>
              <tr><td colspan="3"><strong>Total</strong></td><td class="num price">{{ formatMoney(order.total_cents) }}</td></tr>
            </tfoot>
          </table>
        </section>

        <aside class="card">
          <div class="card-body">
            <h2 class="card-title">Shipping to</h2>
            <address>
              <strong>{{ order.shipping_name }}</strong><br />
              {{ order.shipping_address }}<br />
              {{ order.shipping_postal_code }} {{ order.shipping_city }}
            </address>
            <p v-if="order.notes" class="muted notes">“{{ order.notes }}”</p>
            <p v-if="order.user_id !== auth.user?.id" class="muted small">Customer: {{ order.user_name }} ({{ order.user_email }})</p>
          </div>
        </aside>
      </div>
    </template>
  </div>
</template>

<style scoped>
.progress {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  list-style: none;
  margin: 0 0 24px;
  padding: 20px;
}

.progress li {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  position: relative;
  color: var(--text-muted);
  font-weight: 600;
  text-transform: capitalize;
  font-size: 0.9rem;
}

.progress li::before {
  content: '';
  position: absolute;
  top: 8px;
  left: -50%;
  width: 100%;
  height: 3px;
  background: var(--border);
  z-index: 0;
}

.progress li:first-child::before {
  display: none;
}

.progress li.done::before {
  background: var(--primary);
}

.dot {
  width: 18px;
  height: 18px;
  border-radius: 50%;
  background: var(--surface);
  border: 3px solid var(--border);
  position: relative;
  z-index: 1;
}

.done .dot {
  background: var(--primary);
  border-color: var(--primary);
}

.done {
  color: var(--text);
}

.current .dot {
  box-shadow: 0 0 0 5px var(--primary-soft);
}

.grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 320px;
  gap: 24px;
  align-items: start;
}

.alert {
  margin-bottom: 24px;
}

address {
  font-style: normal;
  line-height: 1.7;
}

.notes {
  font-style: italic;
}

.small {
  font-size: 0.85rem;
}

tfoot td {
  border-top: 1px solid var(--border);
}

@media (max-width: 860px) {
  .grid {
    grid-template-columns: 1fr;
  }
}
</style>
