const money = new Intl.NumberFormat(undefined, { style: 'currency', currency: 'EUR' })
const dateTime = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })
const dateOnly = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium' })

export const formatMoney = (cents: number): string => money.format(cents / 100)
export const formatDateTime = (iso: string): string => dateTime.format(new Date(iso))
export const formatDate = (iso: string): string => dateOnly.format(new Date(iso))

/** "12.50" -> 1250; empty or invalid -> undefined */
export function toCents(value: string | number | null | undefined): number | undefined {
  if (value === null || value === undefined || value === '') return undefined
  const n = typeof value === 'number' ? value : Number(String(value).replace(',', '.'))
  return Number.isFinite(n) && n >= 0 ? Math.round(n * 100) : undefined
}

export const centsToInput = (cents: number | undefined): string => (cents === undefined ? '' : (cents / 100).toFixed(2))

/** Single query value as string ('' if absent or repeated) */
export function queryString(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

/** Positive integer query value, or undefined */
export function queryInt(value: unknown): number | undefined {
  const n = Number(queryString(value))
  return Number.isInteger(n) && n > 0 ? n : undefined
}
