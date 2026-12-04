<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'

import { adminApi } from '@/api'
import type { DashboardStats } from '@/api/types'
import { useToastStore } from '@/stores/toast'
import { formatMoney } from '@/utils/format'

const toast = useToastStore()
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
    { label: 'Revenue', value: formatMoney(s.revenue_cents), hint: 'paid, shipped and delivered', tone: 'primary' },
    { label: 'Orders', value: s.orders_total.toLocaleString(), hint: `${s.orders_pending.toLocaleString()} pending`, tone: 'info' },
    { label: 'Customers', value: s.users_total.toLocaleString(), hint: `+${s.users_new_7d.toLocaleString()} this week`, tone: 'success' },
    { label: 'Products', value: s.products_active.toLocaleString(), hint: `${s.products_low_stock} low on stock`, tone: s.products_low_stock ? 'warning' : 'success' },
  ]
})

const statusRows = computed(() => {
  const s = stats.value
  if (!s) return []
  const rows = [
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
        <h1>Dashboard</h1>
        <p class="muted">Store health at a glance (refreshed every 30 seconds).</p>
      </div>
    </div>

    <div class="tiles">
      <template v-if="!stats">
        <div v-for="i in 4" :key="i" class="skeleton" style="height: 112px; border-radius: 14px" />
      </template>
      <div v-for="t in tiles" v-else :key="t.label" class="tile card" :class="t.tone">
        <span class="muted label">{{ t.label }}</span>
        <strong class="value">{{ t.value }}</strong>
        <span class="muted hint">{{ t.hint }}</span>
      </div>
    </div>

    <section v-if="stats" class="card">
      <div class="card-body">
        <h2 class="card-title">Orders by status</h2>
        <div v-for="r in statusRows" :key="r.status" class="bar-row">
          <span class="bar-label">{{ r.status }}</span>
          <div class="bar"><span :style="{ width: `${r.pct}%` }" /></div>
          <span class="bar-count">{{ r.count.toLocaleString() }}</span>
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
