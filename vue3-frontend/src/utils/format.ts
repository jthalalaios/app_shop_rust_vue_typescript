// Formatting and parsing helpers. Everything locale-dependent follows the selected language
// (reading `intlTag` inside makes templates re-render when it changes).

import { formatDate, formatDateTime, formatTime, intlTag } from '@/i18n'

export { formatDate, formatDateTime, formatTime }

const moneyFormats = new Map<string, Intl.NumberFormat>()
/**
 * Currencies written with their bare symbol in every language: the US dollar is "$", not the
 * British-English "US$". Other dollars keep their prefix (A$, CA$, HK$) so they stay distinct.
 */
const NARROW_SYMBOL = new Set(['USD'])
/** Between the amount and its symbol: a no-break space, so "739.09 £" never wraps apart */
const NBSP = '\u00a0'

/**
 * An integer amount of minor units (cents, or yen for JPY) in a currency, for the current locale,
 * always written amount first, then the symbol: "739.09 £", "1,234.50 $", "154,164 JP¥" in English,
 * "739,09 £" in Greek. The number keeps the locale's digits, grouping, decimal mark and sign.
 */
export function formatMinor(amount: number, currency: string, minorUnit: number): string {
  const key = `${intlTag.value}|${currency}|${minorUnit}`
  let format = moneyFormats.get(key)
  if (!format) {
    try {
      format = new Intl.NumberFormat(intlTag.value, {
        style: 'currency',
        currency,
        currencyDisplay: NARROW_SYMBOL.has(currency) ? 'narrowSymbol' : 'symbol',
        minimumFractionDigits: minorUnit,
        maximumFractionDigits: minorUnit,
      })
    } catch {
      // A code this runtime does not know: plain number followed by the code
      const plain = new Intl.NumberFormat(intlTag.value, { minimumFractionDigits: minorUnit, maximumFractionDigits: minorUnit })
      return `${plain.format(amount / 10 ** minorUnit)}${NBSP}${currency}`
    }
    moneyFormats.set(key, format)
  }
  let symbol = ''
  let number = ''
  for (const part of format.formatToParts(amount / 10 ** minorUnit)) {
    if (part.type === 'currency') symbol = part.value
    // The spacing Intl puts around a leading or trailing symbol is replaced by our own
    else if (part.type !== 'literal' || !/^\s+$/u.test(part.value)) number += part.value
  }
  return symbol ? `${number}${NBSP}${symbol}` : number
}

/** Base-currency cents (the catalog's stored prices) without conversion */
export const formatCents = (cents: number, currency = 'EUR'): string => formatMinor(cents, currency, 2)

/** Decimal string -> [integer mantissa, scale]: "1.0834" -> [10834n, 4] */
function parseDecimal(value: string): [bigint, number] | null {
  const match = /^(\d+)(?:\.(\d+))?$/.exec(value.trim())
  if (!match) return null
  const [, whole = '0', fraction = ''] = match
  return [BigInt(whole + fraction), fraction.length]
}

/**
 * Converts base-currency minor units (catalog prices) to minor units of a currency, exactly as
 * the API does at checkout (`round(amount * rate * 10^(minor_unit - base_minor_unit))`, half
 * away from zero), so the price a customer sees is the price they are charged. Decimals come
 * from each currency's ISO 4217 minor unit (USD 2, JPY 0, KWD 3). BigInt: no floating point.
 */
export function convertCents(cents: number, rate: string, minorUnit: number, baseMinorUnit = 2): number {
  const parsed = parseDecimal(rate)
  if (!parsed || !Number.isSafeInteger(cents)) return Number.NaN
  const [mantissa, scale] = parsed
  const negative = cents < 0
  let numerator = BigInt(Math.abs(cents)) * mantissa
  let denominator = 10n ** BigInt(scale)
  const shift = minorUnit - baseMinorUnit
  if (shift > 0) numerator *= 10n ** BigInt(shift)
  else if (shift < 0) denominator *= 10n ** BigInt(-shift)
  const rounded = (2n * numerator + denominator) / (2n * denominator)
  return Number(negative ? -rounded : rounded)
}

/**
 * The other way, for filters only (approximate): minor units of a currency -> base cents.
 * `round` picks the direction (floor for a minimum, ceil for a maximum keeps bounds inclusive).
 */
export function toBaseCents(
  minor: number,
  rate: string,
  minorUnit: number,
  round: (n: number) => number = Math.round,
  baseMinorUnit = 2,
): number {
  const r = Number(rate)
  if (!Number.isFinite(r) || r <= 0) return Number.NaN
  return round((minor * 10 ** (baseMinorUnit - minorUnit)) / r)
}

/**
 * Decimals worth showing for an exchange rate: 4 for rates of 1 and more (1.0825, 174.0015),
 * 4 significant digits below 1 (0.8342, 0.006125), never more than 8
 */
export function rateDecimals(rate: number): number {
  if (!Number.isFinite(rate) || rate <= 0) return 4
  if (rate >= 1) return 4
  return Math.min(8, 3 - Math.floor(Math.log10(rate)))
}

const rateFormats = new Map<string, Intl.NumberFormat>()

/** An exchange rate in the current locale ("1.0825", "1,0825" in Greek), trailing zeros dropped */
export function formatRate(rate: string | number): string {
  const value = typeof rate === 'number' ? rate : Number(rate)
  if (!Number.isFinite(value) || value <= 0) return String(rate)
  const decimals = rateDecimals(value)
  const key = `${intlTag.value}|${decimals}`
  let format = rateFormats.get(key)
  if (!format) {
    format = new Intl.NumberFormat(intlTag.value, { minimumFractionDigits: 0, maximumFractionDigits: decimals })
    rateFormats.set(key, format)
  }
  return format.format(value)
}

/** A duration in the current locale, in its largest whole unit: "1 minute", "2 hours", "1 day" */
export function formatDuration(seconds: number): string {
  const [value, unit] =
    seconds % 86400 === 0 ? [seconds / 86400, 'day'] : seconds % 3600 === 0 ? [seconds / 3600, 'hour'] : seconds % 60 === 0 ? [seconds / 60, 'minute'] : [seconds, 'second']
  return new Intl.NumberFormat(intlTag.value, { style: 'unit', unit, unitDisplay: 'long' }).format(value)
}

/** ["1 minute", "1 hour"] -> "1 minute and 1 hour" in the current locale */
export function formatList(items: string[]): string {
  return new Intl.ListFormat(intlTag.value, { style: 'long', type: 'conjunction' }).format(items)
}

/** "12.50" / "12,50" -> 1250 (with 2 decimals); empty or invalid -> undefined */
export function toMinor(value: string | number | null | undefined, minorUnit = 2): number | undefined {
  if (value === null || value === undefined || value === '') return undefined
  const n = typeof value === 'number' ? value : Number(String(value).trim().replace(',', '.'))
  return Number.isFinite(n) && n >= 0 ? Math.round(n * 10 ** minorUnit) : undefined
}

export const minorToInput = (minor: number | undefined, minorUnit = 2): string =>
  minor === undefined ? '' : (minor / 10 ** minorUnit).toFixed(minorUnit)

/** Single query value as string ('' if absent or repeated) */
export function queryString(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

/** Positive integer query value, or undefined */
export function queryInt(value: unknown): number | undefined {
  const n = Number(queryString(value))
  return Number.isInteger(n) && n > 0 ? n : undefined
}

/** An amount in an order's own currency (what the customer was charged), from its snapshot */
export function formatOrderAmount(minor: number, order: { currency: string; currency_minor_unit: number }): string {
  return formatMinor(minor, order.currency, order.currency_minor_unit)
}
