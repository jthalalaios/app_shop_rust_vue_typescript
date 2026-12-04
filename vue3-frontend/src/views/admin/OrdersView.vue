<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'

import { adminApi } from '@/api'
import { NEXT_STATUSES, ORDER_STATUSES, type Order, type OrderStatus, type Paginated } from '@/api/types'
import { Permission } from '@/auth/permissions'
import EmptyState from '@/components/EmptyState.vue'
import PaginationBar from '@/components/PaginationBar.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { useDebounced } from '@/composables/useDebounced'
import { useLatest } from '@/composables/useLatest'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatMoney } from '@/utils/format'

const auth = useAuthStore()
const toast = useToastStore()
const latest = useLatest()

const result = ref<Paginated<Order> | null>(null)
const loading = ref(false)
const updating = ref<number | null>(null)
const filters = reactive<{ status: OrderStatus | ''; email: string; page: number }>({ status: '', email: '', page: 1 })
const email = ref('')
const debouncedEmail = useDebounced(email, 400)
watch(debouncedEmail, (v) => {
  filters.email = v.trim()
  filters.page = 1
})

async function load(): Promise<void> {
  loading.value = true
  try {
    const page = await latest((signal) =>
      adminApi.orders({ page: filters.page, status: filters.status || undefined, email: filters.email || undefined }, signal),
    )
    if (page) result.value = page
  } catch (err) {
    toast.error(err, 'Could not load orders.')
  } finally {
    loading.value = false
  }
}

watch(filters, load, { deep: true })
onMounted(load)

async function setStatus(order: Order, status: OrderStatus): Promise<void> {
  if (status === 'cancelled' && !window.confirm(`Cancel order #${order.id}? Its items go back in stock.`)) return
  updating.value = order.id
  try {
    const updated = await adminApi.setOrderStatus(order.id, status)
    Object.assign(order, updated)
    toast.success(`Order #${order.id} is now ${status}.`)
  } catch (err) {
    toast.error(err)
    await load()
  } finally {
    updating.value = null
  }
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>Orders</h1>
        <p class="muted">{{ result?.meta.total.toLocaleString() ?? '…' }} orders</p>
      </div>
    </div>

    <div class="toolbar">
      <input v-model="email" class="input" type="search" placeholder="Customer email…" aria-label="Search by customer email" maxlength="254" />
      <select v-model="filters.status" class="select" aria-label="Status" @change="filters.page = 1">
        <option value="">All statuses</option>
        <option v-for="s in ORDER_STATUSES" :key="s" :value="s">{{ s }}</option>
      </select>
    </div>

    <EmptyState v-if="result && result.data.length === 0" title="No orders found" />
    <div v-else class="table-wrap" :class="{ dimmed: loading }">
      <table class="table">
        <thead>
          <tr>
            <th>Order</th>
            <th>Customer</th>
            <th>Placed</th>
            <th class="num">Items</th>
            <th class="num">Total</th>
            <th>Status</th>
            <th v-if="auth.can(Permission.OrdersUpdateStatus)">Move to</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="!result"><td colspan="7"><div class="skeleton" style="height: 200px" /></td></tr>
          <tr v-for="o in result?.data" :key="o.id">
            <td><RouterLink :to="{ name: 'order', params: { id: o.id } }">#{{ o.id }}</RouterLink></td>
            <td>
              <div>{{ o.user_name }}</div>
              <div class="muted small">{{ o.user_email }}</div>
            </td>
            <td class="small">{{ formatDateTime(o.created_at) }}</td>
            <td class="num">{{ o.item_count }}</td>
            <td class="num">{{ formatMoney(o.total_cents) }}</td>
            <td><StatusBadge :status="o.status" /></td>
            <td v-if="auth.can(Permission.OrdersUpdateStatus)" class="actions">
              <button
                v-for="next in NEXT_STATUSES[o.status]"
                :key="next"
                class="btn btn-sm"
                :class="{ 'btn-danger': next === 'cancelled' }"
                type="button"
                :disabled="updating === o.id"
                @click="setStatus(o, next)"
              >
                {{ next }}
              </button>
              <span v-if="NEXT_STATUSES[o.status].length === 0" class="muted small">—</span>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
    <PaginationBar v-if="result" :meta="result.meta" @change="(p) => (filters.page = p)" />
  </div>
</template>

<style scoped>
.toolbar {
  display: grid;
  grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
  gap: 12px;
  margin-bottom: 16px;
}

.small {
  font-size: 0.82rem;
}

.actions {
  white-space: nowrap;
}

.actions .btn {
  text-transform: capitalize;
}

.actions .btn + .btn {
  margin-left: 6px;
}

.dimmed {
  opacity: 0.6;
}

select {
  text-transform: capitalize;
}
</style>
