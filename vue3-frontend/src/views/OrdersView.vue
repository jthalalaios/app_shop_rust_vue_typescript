<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { ordersApi } from '@/api'
import { ORDER_STATUSES, type Order, type OrderStatus, type Paginated } from '@/api/types'
import EmptyState from '@/components/EmptyState.vue'
import PaginationBar from '@/components/PaginationBar.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatMoney, queryInt, queryString } from '@/utils/format'

const route = useRoute()
const router = useRouter()
const toast = useToastStore()

const result = ref<Paginated<Order> | null>(null)
const loading = ref(false)

const page = computed(() => queryInt(route.query.page) ?? 1)
const status = computed(() => {
  const s = queryString(route.query.status) as OrderStatus
  return ORDER_STATUSES.includes(s) ? s : undefined
})

async function load(): Promise<void> {
  loading.value = true
  try {
    result.value = await ordersApi.list({ page: page.value, status: status.value })
  } catch (err) {
    toast.error(err, 'Could not load your orders.')
  } finally {
    loading.value = false
  }
}

watch([page, status], () => {
  if (route.name === 'orders') void load()
}, { immediate: true })

function setStatus(value: string): void {
  void router.push({ query: value ? { status: value } : {} })
}
</script>

<template>
  <div class="container page">
    <div class="page-head">
      <h1>My orders</h1>
      <select class="select filter" :value="status ?? ''" aria-label="Filter by status" @change="setStatus(($event.target as HTMLSelectElement).value)">
        <option value="">All statuses</option>
        <option v-for="s in ORDER_STATUSES" :key="s" :value="s">{{ s }}</option>
      </select>
    </div>

    <div v-if="loading && !result" class="stack">
      <div v-for="i in 4" :key="i" class="skeleton" style="height: 84px; border-radius: 14px" />
    </div>

    <template v-else-if="result">
      <EmptyState v-if="result.data.length === 0" title="No orders yet" text="When you place an order it will show up here.">
        <RouterLink to="/products" class="btn btn-primary">Start shopping</RouterLink>
      </EmptyState>
      <div v-else class="stack">
        <RouterLink v-for="o in result.data" :key="o.id" :to="{ name: 'order', params: { id: o.id } }" class="order card">
          <div>
            <strong>Order #{{ o.id }}</strong>
            <div class="muted small">{{ formatDateTime(o.created_at) }} · {{ o.item_count }} items</div>
          </div>
          <StatusBadge :status="o.status" />
          <span class="price">{{ formatMoney(o.total_cents) }}</span>
        </RouterLink>
      </div>
      <PaginationBar :meta="result.meta" @change="(p) => router.push({ query: { ...route.query, page: String(p) } })" />
    </template>
  </div>
</template>

<style scoped>
.filter {
  width: auto;
  min-width: 170px;
  text-transform: capitalize;
}

.order {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto 120px;
  align-items: center;
  gap: 16px;
  padding: 18px 20px;
  color: var(--text);
  transition: transform 0.2s var(--ease), box-shadow 0.2s, border-color 0.2s;
}

.order:hover {
  text-decoration: none;
  transform: translateY(-2px);
  box-shadow: var(--shadow);
  border-color: var(--primary);
}

.order .price {
  text-align: right;
}

.small {
  font-size: 0.85rem;
}
</style>
