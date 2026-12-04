<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'

import { adminApi } from '@/api'
import type { DashboardStats, OrderStatus } from '@/api/types'
import { formatNumber, t } from '@/i18n'
import { orderStatusLabel } from '@/i18n/labels'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'

const toast = useToastStore()
const currency = useCurrencyStore()
const stats = ref<DashboardStats | null>(null)

onMounted(async () => {
  try {
    stats.value = await adminApi.dashboard()
  } catch (err) {
    toast.error(err)
  }
})

const tiles = computed(() => {
  const s = stats.value
  if (!s) return []
  return [
    // Revenue is in the base currency: orders in other currencies count at their base amount
    {
      label: t('admin.dashboard.revenue'),
      value: currency.formatBase(s.revenue_cents),
      hint: t('admin.dashboard.revenue_hint', { base: currency.baseCode }),
      tone: 'primary',
    },
    {
      label: t('admin.dashboard.orders'),
      value: formatNumber(s.orders_total),
      hint: t('admin.dashboard.pending_hint', { count: formatNumber(s.orders_pending) }),
      tone: 'info',
    },
    {
      label: t('admin.dashboard.customers'),
      value: formatNumber(s.users_total),
      hint: t('admin.dashboard.week_hint', { count: formatNumber(s.users_new_7d) }),
      tone: 'success',
    },
    {
      label: t('admin.dashboard.products'),
      value: formatNumber(s.products_active),
      hint: t('admin.dashboard.low_stock_hint', { count: formatNumber(s.products_low_stock) }),
      tone: s.products_low_stock ? 'warning' : 'success',
    },
  ]
})

const statusRows = computed(() => {
  const s = stats.value
  if (!s) return []
  const rows: { status: OrderStatus; count: number }[] = [
    { status: 'pending', count: s.orders_pending },
    { status: 'paid', count: s.orders_paid },
    { status: 'shipped', count: s.orders_shipped },
    { status: 'delivered', count: s.orders_delivered },
    { status: 'cancelled', count: s.orders_cancelled },
  ]
  const max = Math.max(1, ...rows.map((r) => r.count))
  return rows.map((r) => ({ ...r, pct: Math.round((r.count / max) * 100) }))
})
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>{{ $t('titles.dashboard') }}</h1>
        <p class="muted">{{ $t('admin.dashboard.lead') }}</p>
      </div>
    </div>

    <div class="tiles">
      <template v-if="!stats">
        <div v-for="i in 4" :key="i" class="skeleton" style="height: 112px; border-radius: 14px" />
      </template>
      <div v-for="tile in tiles" v-else :key="tile.label" class="tile card" :class="tile.tone">
        <span class="muted label">{{ tile.label }}</span>
        <strong class="value">{{ tile.value }}</strong>
        <span class="muted hint">{{ tile.hint }}</span>
      </div>
    </div>

    <section v-if="stats" class="card">
      <div class="card-body">
        <h2 class="card-title">{{ $t('admin.dashboard.by_status') }}</h2>
        <div v-for="r in statusRows" :key="r.status" class="bar-row">
          <span class="bar-label">{{ orderStatusLabel(r.status) }}</span>
          <div class="bar"><span :style="{ width: `${r.pct}%` }" /></div>
          <span class="bar-count">{{ formatNumber(r.count) }}</span>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.tiles {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  gap: 16px;
  margin-bottom: 24px;
}

.tile {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 18px 20px;
  border-top: 4px solid var(--primary);
}

.tile.info { border-top-color: var(--info); }
.tile.success { border-top-color: var(--success); }
.tile.warning { border-top-color: var(--warning); }

.label {
  font-size: 0.8rem;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.06em;
}

.value {
  font-size: 1.7rem;
  font-weight: 800;
  font-variant-numeric: tabular-nums;
}

.hint {
  font-size: 0.85rem;
}

.bar-row {
  display: grid;
  grid-template-columns: 100px 1fr 80px;
  align-items: center;
  gap: 12px;
  padding: 6px 0;
}

.bar-label {
  text-transform: capitalize;
  font-weight: 600;
}

.bar {
  height: 10px;
  border-radius: 999px;
  background: var(--surface-2);
  overflow: hidden;
}

.bar span {
  display: block;
  height: 100%;
  border-radius: 999px;
  background: linear-gradient(90deg, var(--primary), var(--accent));
}

.bar-count {
  text-align: right;
  font-variant-numeric: tabular-nums;
}
</style>
