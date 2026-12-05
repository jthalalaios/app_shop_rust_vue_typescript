<script setup lang="ts">
// Currencies offered to customers. Rates come from the exchange-rate provider on a schedule;
// a currency whose rate is missing or stale is withdrawn automatically until it refreshes.
import { computed, onMounted, ref } from 'vue'

import { adminApi } from '@/api'
import type { Currency, SyncStatus } from '@/api/types'
import { t } from '@/i18n'
import { currencyName } from '@/i18n/labels'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatDuration, formatList, formatRate } from '@/utils/format'

const toast = useToastStore()
const store = useCurrencyStore()
const currencies = ref<Currency[] | null>(null)
const refreshing = ref(false)
const busy = ref<string | null>(null)
const sync = ref<SyncStatus | null>(null)

async function load(): Promise<void> {
  try {
    const [list, status] = await Promise.all([adminApi.currencies(), adminApi.currencySync()])
    currencies.value = list
    sync.value = status
  } catch (err) {
    toast.error(err)
  }
}

/** "every 1 hour; retries after 1 minute, 1 hour, 2 hours and 1 day": built from the API's ladder */
const syncPlan = computed(() => {
  const s = sync.value
  if (!s) return ''
  return t('admin.currencies.sync_every', {
    interval: formatDuration(s.refresh_interval_minutes * 60),
    plan: formatList(s.retry_delays_seconds.map(formatDuration)),
  })
})
const syncHealthy = computed(() => (sync.value?.consecutive_failures ?? 0) === 0)
onMounted(load)

async function refresh(): Promise<void> {
  refreshing.value = true
  try {
    const report = await adminApi.refreshRates()
    toast.success(t('admin.currencies.refreshed', { count: report.applied }))
    if (report.held_back.length) toast.warning(t('admin.currencies.held_back', { codes: report.held_back.join(', ') }))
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

    <section v-if="sync" class="card sync">
      <div class="card-body">
        <div class="sync-head">
          <h2 class="card-title">{{ $t('admin.currencies.sync_title') }}</h2>
          <span v-if="sync.enabled" class="badge" :class="syncHealthy ? 'badge-success' : 'badge-warning'">
            {{ syncHealthy ? $t('admin.currencies.healthy') : $t('admin.currencies.retrying') }}
          </span>
        </div>
        <p v-if="!sync.enabled" class="muted">{{ $t('admin.currencies.sync_off') }}</p>
        <template v-else>
          <p class="muted small">{{ syncPlan }}</p>
          <dl class="sync-grid">
            <div>
              <dt>{{ $t('admin.currencies.last_success') }}</dt>
              <dd>{{ sync.last_success_at ? formatDateTime(sync.last_success_at) : $t('admin.currencies.never') }}</dd>
            </div>
            <div>
              <dt>{{ $t('admin.currencies.next_attempt') }}</dt>
              <dd>{{ formatDateTime(sync.next_attempt_at) }}</dd>
            </div>
            <div v-if="!syncHealthy">
              <dt>{{ $t('admin.currencies.failures') }}</dt>
              <dd>{{ sync.consecutive_failures }}</dd>
            </div>
          </dl>
          <p v-if="!syncHealthy && sync.last_error" class="alert small">
            <strong>{{ $t('admin.currencies.last_error') }}:</strong> {{ sync.last_error }}
          </p>
        </template>
      </div>
    </section>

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
            <td>{{ c.symbol }} · {{ currencyName(c.code, c.name) }}</td>
            <td class="num mono" :title="c.rate ?? undefined">{{ c.rate ? formatRate(c.rate) : $t('common.none') }}</td>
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
.sync {
  margin-bottom: 16px;
}

.sync-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.sync-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 12px;
  margin: 12px 0 0;
}

.sync-grid dt {
  color: var(--text-muted);
  font-size: 0.8rem;
}

.sync-grid dd {
  margin: 2px 0 0;
  font-weight: 600;
}

.alert.small {
  margin: 12px 0 0;
}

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
