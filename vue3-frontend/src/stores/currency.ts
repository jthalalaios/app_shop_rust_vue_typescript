// Display and checkout currency. Prices are stored in the base currency (EUR cents); other
// currencies are shown converted at the API's current rate, with the same rounding the API
// applies at checkout, so the displayed price is the charged price.

import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

import { metaApi } from '@/api'
import type { Currency, Meta } from '@/api/types'
import { convertCents, formatMinor, formatRate } from '@/utils/format'

const STORAGE_KEY = 'shop.currency'
const REFRESH_MS = 10 * 60_000

function stored(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY)
  } catch {
    return null
  }
}

export const useCurrencyStore = defineStore('currency', () => {
  const meta = ref<Meta | null>(null)
  const currencies = ref<Currency[]>([])
  const selectedCode = ref<string>(stored() ?? 'EUR')
  let loading: Promise<void> | null = null
  let refreshTimer: ReturnType<typeof setInterval> | undefined

  const baseCode = computed(() => meta.value?.base_currency ?? currencies.value.find((c) => c.is_base)?.code ?? 'EUR')
  const base = computed<Currency>(
    () =>
      currencies.value.find((c) => c.code === baseCode.value) ?? {
        code: baseCode.value,
        name: baseCode.value,
        symbol: '€',
        minor_unit: 2,
        rate: '1',
        is_base: true,
        is_active: true,
        rate_updated_at: null,
        available: true,
      },
  )

  /** The selected currency if it is offered right now, else the base */
  const active = computed<Currency>(() => {
    const found = currencies.value.find((c) => c.code === selectedCode.value && c.available && c.rate)
    return found ?? base.value
  })
  const isConverted = computed(() => !active.value.is_base)

  async function fetchAll(): Promise<void> {
    const [m, list] = await Promise.all([metaApi.get(), metaApi.currencies()])
    meta.value = m
    currencies.value = list
  }

  /** Loads the meta settings and currency list once (failures leave EUR in place) */
  function load(): Promise<void> {
    loading ??= fetchAll()
      .catch((err) => {
        loading = null // retry on the next call
        console.warn('currencies unavailable, showing base prices', err)
      })
      .finally(() => {
        // Rates change a few times a day and a currency can be withdrawn: keep the list fresh
        refreshTimer ??= setInterval(() => void fetchAll().catch(() => {}), REFRESH_MS)
      })
    return loading
  }

  /**
   * Refetches now: after an admin change, a rate refused at checkout, or the server's
   * `currencies.updated` push (the hourly job applied new rates)
   */
  async function refresh(): Promise<void> {
    try {
      await fetchAll()
    } catch (err) {
      console.warn('currencies unavailable', err)
    }
  }

  function select(code: string): void {
    selectedCode.value = code
    try {
      localStorage.setItem(STORAGE_KEY, code)
    } catch {
      /* lasts for this page load */
    }
  }

  /** Base-currency cents -> minor units of the active currency */
  function convert(cents: number): number {
    const currency = active.value
    if (currency.is_base || !currency.rate) return cents
    return convertCents(cents, currency.rate, currency.minor_unit, base.value.minor_unit)
  }

  /** "1 EUR = 1.0825 USD" for a currency (the active one by default) */
  function rateText(currency: Currency = active.value): string {
    return `1 ${base.value.code} = ${formatRate(currency.rate ?? '1')} ${currency.code}`
  }

  /** "1 USD = 0.9238 EUR": the same rate seen from the other side (display only) */
  function inverseRateText(currency: Currency = active.value): string {
    const rate = Number(currency.rate)
    if (!Number.isFinite(rate) || rate <= 0) return ''
    return `1 ${currency.code} = ${formatRate(1 / rate)} ${base.value.code}`
  }

  /** Formats base-currency cents in the active currency */
  function format(cents: number): string {
    const currency = active.value
    return formatMinor(convert(cents), currency.code, currency.minor_unit)
  }

  /**
   * Total of cart lines in the active currency, computed like the API does at checkout: each
   * unit price converted and rounded first, then multiplied (so it matches the charge exactly)
   */
  function formatLines(lines: { price_cents: number; quantity: number }[]): string {
    const currency = active.value
    const total = lines.reduce((sum, line) => sum + convert(line.price_cents) * line.quantity, 0)
    return formatMinor(total, currency.code, currency.minor_unit)
  }

  /** Formats base-currency cents in the base currency (back office, reference amounts) */
  function formatBase(cents: number): string {
    return formatMinor(cents, base.value.code, base.value.minor_unit)
  }

  return {
    meta,
    currencies,
    selectedCode,
    base,
    baseCode,
    active,
    isConverted,
    load,
    refresh,
    select,
    convert,
    format,
    formatLines,
    formatBase,
    rateText,
    inverseRateText,
  }
})
