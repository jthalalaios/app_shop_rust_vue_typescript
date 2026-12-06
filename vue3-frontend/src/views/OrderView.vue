<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'

import { ordersApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Order } from '@/api/types'
import { Permission } from '@/auth/permissions'
import EmptyState from '@/components/EmptyState.vue'
import PaymentPanel from '@/components/PaymentPanel.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { t } from '@/i18n'
import * as socket from '@/realtime/socket'
import { orderStatusLabel } from '@/i18n/labels'
import { useAuthStore } from '@/stores/auth'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatOrderAmount, formatRate } from '@/utils/format'

const props = defineProps<{ id: number }>()
const auth = useAuthStore()
const toast = useToastStore()
const currency = useCurrencyStore()

const order = ref<Order | null>(null)
const notFound = ref(false)
const cancelling = ref(false)

const STEPS = ['pending', 'paid', 'shipped', 'delivered'] as const
const stepIndex = computed(() => (order.value ? STEPS.indexOf(order.value.status as (typeof STEPS)[number]) : -1))
const isOwner = computed(() => order.value?.user_id === auth.user?.id)
const canCancel = computed(() => order.value?.status === 'pending' && isOwner.value)
const canAskHelp = computed(() => isOwner.value && auth.can(Permission.SupportCreate))
/** Charged in another currency than the base: show the locked-in rate and the base amount */
const converted = computed(() => order.value !== null && order.value.currency !== currency.baseCode)

async function load(id: number): Promise<void> {
  notFound.value = false
  try {
    order.value = await ordersApi.get(id)
  } catch (err) {
    if (err instanceof ApiError && err.status === 404) notFound.value = true
    else toast.error(err, t('order.load_failed'))
  }
}

watch(() => props.id, load, { immediate: true })

// Staff moved it, another tab cancelled it, or it expired unpaid: show it as it is now
const offUpdated = socket.on('order.updated', (event) => {
  if (event.order_id === props.id) void load(props.id)
})
const offResync = socket.on('system.resync', () => void load(props.id))
onBeforeUnmount(() => {
  offUpdated()
  offResync()
})

async function cancel(): Promise<void> {
  if (!order.value || !window.confirm(t('order.cancel_confirm'))) return
  cancelling.value = true
  try {
    order.value = await ordersApi.cancel(order.value.id)
    toast.success(t('order.cancelled_toast'))
  } catch (err) {
    toast.error(err)
  } finally {
    cancelling.value = false
  }
}
</script>

<template>
  <div class="container page">
    <EmptyState v-if="notFound" :title="$t('order.not_found_title')" :text="$t('order.not_found_text')">
      <RouterLink to="/orders" class="btn btn-primary">{{ $t('nav.my_orders') }}</RouterLink>
    </EmptyState>

    <div v-else-if="!order" class="skeleton" style="height: 320px; border-radius: 14px" />

    <template v-else>
      <div class="page-head">
        <div>
          <h1>{{ $t('order.title', { id: order.id }) }}</h1>
          <p class="muted">{{ $t('order.placed', { date: formatDateTime(order.created_at) }) }}</p>
        </div>
        <div class="row">
          <StatusBadge :status="order.status" />
          <button v-if="canCancel" class="btn btn-danger btn-sm" type="button" :disabled="cancelling" @click="cancel">{{ $t('order.cancel') }}</button>
          <RouterLink v-if="canAskHelp" :to="{ name: 'support', query: { order: order.id } }" class="btn btn-sm">{{ $t('order.help') }}</RouterLink>
        </div>
      </div>

      <ol v-if="order.status !== 'cancelled'" class="progress card" :aria-label="$t('order.progress')">
        <li v-for="(step, i) in STEPS" :key="step" :class="{ done: i <= stepIndex, current: i === stepIndex }">
          <span class="dot" aria-hidden="true" />
          <span class="step-label">{{ orderStatusLabel(step) }}</span>
        </li>
      </ol>
      <p v-else class="alert">{{ $t('order.was_cancelled') }}</p>

      <div class="grid">
        <section class="table-wrap">
          <table class="table">
            <thead>
              <tr>
                <th>{{ $t('order.product') }}</th>
                <th class="num">{{ $t('order.price') }}</th>
                <th class="num">{{ $t('order.qty') }}</th>
                <th class="num">{{ $t('order.total') }}</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="item in order.items" :key="item.id">
                <td>
                  <RouterLink v-if="item.product_id" :to="{ name: 'product', params: { id: item.product_id } }">{{ item.product_name }}</RouterLink>
                  <span v-else>{{ item.product_name }} <span class="muted">{{ $t('order.discontinued') }}</span></span>
                </td>
                <td class="num">{{ formatOrderAmount(item.currency_unit_price_minor, order) }}</td>
                <td class="num">{{ item.quantity }}</td>
                <td class="num">{{ formatOrderAmount(item.currency_line_total_minor, order) }}</td>
              </tr>
            </tbody>
            <tfoot>
              <tr>
                <td colspan="3"><strong>{{ $t('order.total') }}</strong></td>
                <td class="num price">{{ formatOrderAmount(order.currency_total_minor, order) }}</td>
              </tr>
            </tfoot>
          </table>
          <p v-if="converted" class="muted small rate-note">
            {{
              $t('order.charged_in', {
                currency: order.currency,
                base: currency.baseCode,
                rate: formatRate(order.exchange_rate),
                amount: currency.formatBase(order.total_cents),
              })
            }}
          </p>
        </section>

        <aside>
          <!-- Keyed by order: navigating between orders starts a fresh payment form -->
          <PaymentPanel :key="order.id" :order="order" @changed="load(order.id)" />
          <div class="card">
            <div class="card-body">
              <h2 class="card-title">{{ $t('order.shipping_to') }}</h2>
              <address>
                <strong>{{ order.shipping_name }}</strong><br />
                {{ order.shipping_address }}<br />
                {{ order.shipping_postal_code }} {{ order.shipping_city }}
              </address>
              <p v-if="order.notes" class="muted notes">“{{ order.notes }}”</p>
              <p v-if="!isOwner" class="muted small">{{ $t('order.customer', { name: order.user_name, email: order.user_email }) }}</p>
            </div>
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
