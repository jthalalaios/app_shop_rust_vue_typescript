// Formatting and parsing helpers. Everything locale-dependent follows the selected language
// (reading `intlTag` inside makes templates re-render when it changes).

import { formatDate, formatDateTime, formatTime, intlTag } from '@/i18n'

export { formatDate, formatDateTime, formatTime }

const moneyFormats = new Map<string, Intl.NumberFormat>()

/** An integer amount of minor units (cents, or yen for JPY) in a currency, for the current locale */
export function formatMinor(amount: number, currency: string, minorUnit: number): string {
  const key = `${intlTag.value}|${currency}|${minorUnit}`
  let format = moneyFormats.get(key)
  if (!format) {
    try {
      format = new Intl.NumberFormat(intlTag.value, {
        style: 'currency',
        currency,
        minimumFractionDigits: minorUnit,
        maximumFractionDigits: minorUnit,
      })
    } catch {
      // A code this runtime does not know: plain number followed by the code
      const plain = new Intl.NumberFormat(intlTag.value, { minimumFractionDigits: minorUnit, maximumFractionDigits: minorUnit })
      return `${plain.format(amount / 10 ** minorUnit)} ${currency}`
    }
    moneyFormats.set(key, format)
  }
  return format.format(amount / 10 ** minorUnit)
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
 * Converts base-currency cents to minor units of a currency, exactly as the API does at
 * checkout (`round(cents * rate * 10^(minor_unit - 2))`, half away from zero), so the price a
 * customer sees is the price they are charged. BigInt: no floating point anywhere.
 */
export function convertCents(cents: number, rate: string, minorUnit: number): number {
  const parsed = parseDecimal(rate)
  if (!parsed || !Number.isSafeInteger(cents)) return Number.NaN
  const [mantissa, scale] = parsed
  const negative = cents < 0
  let numerator = BigInt(Math.abs(cents)) * mantissa
  let denominator = 10n ** BigInt(scale)
  const shift = minorUnit - 2
  if (shift > 0) numerator *= 10n ** BigInt(shift)
  else if (shift < 0) denominator *= 10n ** BigInt(-shift)
  const rounded = (2n * numerator + denominator) / (2n * denominator)
  return Number(negative ? -rounded : rounded)
}

/**
 * The other way, for filters only (approximate): minor units of a currency -> base cents.
 * `round` picks the direction (floor for a minimum, ceil for a maximum keeps bounds inclusive).
 */
export function toBaseCents(minor: number, rate: string, minorUnit: number, round: (n: number) => number = Math.round): number {
  const r = Number(rate)
  if (!Number.isFinite(r) || r <= 0) return Number.NaN
  return round((minor * 10 ** (2 - minorUnit)) / r)
}

/** "12.50" / "12,50" -> 1250 (with 2 decimals); empty or invalid -> undefined */
export function toMinor(value: string | number | null | undefined, minorUnit = 2): number | undefined {
  if (value === null || value === undefined || value === '') return undefined
  const n = typeof value === 'number' ? value : Number(String(value).trim().replace(',', '.'))
  return Number.isFinite(n) && n >= 0 ? Math.round(n * 10 ** minorUnit) : undefined
}

export const toCents = (value: string | number | null | undefined): number | undefined => toMinor(value, 2)

export const minorToInput = (minor: number | undefined, minorUnit = 2): string =>
  minor === undefined ? '' : (minor / 10 ** minorUnit).toFixed(minorUnit)

export const centsToInput = (cents: number | undefined): string => minorToInput(cents, 2)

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
