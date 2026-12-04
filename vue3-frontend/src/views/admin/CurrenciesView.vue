<script setup lang="ts">
// Currencies offered to customers. Rates come from the exchange-rate provider on a schedule;
// a currency whose rate is missing or stale is withdrawn automatically until it refreshes.
import { onMounted, ref } from 'vue'

import { adminApi } from '@/api'
import type { Currency } from '@/api/types'
import { t } from '@/i18n'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'
import { formatDateTime } from '@/utils/format'

const toast = useToastStore()
const store = useCurrencyStore()
const currencies = ref<Currency[] | null>(null)
const refreshing = ref(false)
const busy = ref<string | null>(null)

async function load(): Promise<void> {
  try {
    currencies.value = await adminApi.currencies()
  } catch (err) {
    toast.error(err)
  }
}
onMounted(load)

async function refresh(): Promise<void> {
  refreshing.value = true
  try {
    const report = await adminApi.refreshRates()
    toast.success(t('admin.currencies.refreshed', { count: report.applied }))
    await Promise.all([load(), store.refresh()])
  } catch (err) {
    toast.error(err)
  } finally {
    refreshing.value = false
  }
}

async function toggle(c: Currency): Promise<void> {
  busy.value = c.code
  try {
    const updated = await adminApi.setCurrencyActive(c.code, !c.is_active)
    Object.assign(c, updated)
    toast.success(t(updated.is_active ? 'admin.currencies.turned_on' : 'admin.currencies.turned_off', { code: c.code }))
    void store.refresh()
  } catch (err) {
    toast.error(err)
  } finally {
    busy.value = null
  }
}

function state(c: Currency): { label: string; tone: string } {
  if (c.is_base) return { label: t('admin.currencies.base'), tone: 'badge-primary' }
  if (!c.is_active) return { label: t('admin.currencies.inactive'), tone: '' }
  if (!c.rate) return { label: t('admin.currencies.no_rate'), tone: 'badge-warning' }
  if (!c.available) return { label: t('admin.currencies.stale'), tone: 'badge-danger' }
  return { label: t('admin.currencies.available'), tone: 'badge-success' }
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>{{ $t('titles.currencies') }}</h1>
        <p class="muted">{{ $t('admin.currencies.lead', { base: store.baseCode }) }}</p>
      </div>
      <button class="btn btn-primary" type="button" :disabled="refreshing" @click="refresh">
        {{ refreshing ? $t('admin.currencies.refreshing') : $t('admin.currencies.refresh') }}
      </button>
    </div>

    <div v-if="currencies === null" class="skeleton" style="height: 240px; border-radius: 14px" />
    <div v-else class="table-wrap">
      <table class="table">
        <thead>
          <tr>
            <th>{{ $t('admin.currencies.code') }}</th>
            <th>{{ $t('admin.currencies.currency') }}</th>
            <th class="num">{{ $t('admin.currencies.rate', { base: store.baseCode }) }}</th>
            <th>{{ $t('admin.currencies.updated') }}</th>
            <th>{{ $t('common.status') }}</th>
            <th class="num">{{ $t('admin.currencies.offered') }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="c in currencies" :key="c.code">
            <td><strong>{{ c.code }}</strong></td>
            <td>{{ c.symbol }} · {{ c.name }}</td>
            <td class="num mono">{{ c.rate ?? $t('common.none') }}</td>
            <td class="small">{{ c.rate_updated_at ? formatDateTime(c.rate_updated_at) : $t('common.none') }}</td>
            <td><span class="badge" :class="state(c).tone">{{ state(c).label }}</span></td>
            <td class="num">
              <label v-if="!c.is_base" class="switch">
                <input type="checkbox" :checked="c.is_active" :disabled="busy === c.code" :aria-label="`${c.code}: ${$t('admin.currencies.offered')}`" @change="toggle(c)" />
                <span>{{ c.is_active ? $t('common.yes') : $t('common.no') }}</span>
              </label>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.mono {
  font-variant-numeric: tabular-nums;
}

.small {
  font-size: 0.85rem;
}

.switch {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
}
</style>
