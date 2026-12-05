<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { ordersApi } from '@/api'
import { ORDER_STATUSES, type Order, type OrderStatus, type Paginated } from '@/api/types'
import EmptyState from '@/components/EmptyState.vue'
import PaginationBar from '@/components/PaginationBar.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import { t } from '@/i18n'
import { orderStatusLabel } from '@/i18n/labels'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatOrderAmount, queryInt, queryString } from '@/utils/format'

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
    toast.error(err, t('orders.load_failed'))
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
      <h1>{{ $t('orders.title') }}</h1>
      <select class="select filter" :value="status ?? ''" :aria-label="$t('orders.filter_status')" @change="setStatus(($event.target as HTMLSelectElement).value)">
        <option value="">{{ $t('orders.all_statuses') }}</option>
        <option v-for="s in ORDER_STATUSES" :key="s" :value="s">{{ orderStatusLabel(s) }}</option>
      </select>
    </div>

    <div v-if="loading && !result" class="stack">
      <div v-for="i in 4" :key="i" class="skeleton" style="height: 84px; border-radius: 14px" />
    </div>

    <template v-else-if="result">
      <EmptyState v-if="result.data.length === 0" :title="$t('orders.none_title')" :text="$t('orders.none_text')">
        <RouterLink to="/products" class="btn btn-primary">{{ $t('cart.start_shopping') }}</RouterLink>
      </EmptyState>
      <div v-else class="stack">
        <RouterLink v-for="o in result.data" :key="o.id" :to="{ name: 'order', params: { id: o.id } }" class="order card">
          <div>
            <strong>{{ $t('orders.order_no', { id: o.id }) }}</strong>
            <div class="muted small">{{ formatDateTime(o.created_at) }} · {{ $tn('orders.items', o.item_count) }}</div>
          </div>
          <StatusBadge :status="o.status" />
          <span class="price">{{ formatOrderAmount(o.currency_total_minor, o) }}</span>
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
