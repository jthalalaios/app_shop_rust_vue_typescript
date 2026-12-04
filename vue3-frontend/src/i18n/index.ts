// Internationalisation without a dependency: typed keys, {placeholder} interpolation, plurals
// through Intl.PluralRules, and Intl formatters that follow the selected language.
//
// * English is the source catalog; Greek is typed against it (missing keys fail the build).
// * The selected locale is reactive: every t() inside a template or computed re-renders.
// * The API receives it as Accept-Language and answers in the same language (errors included).

import { computed, ref, watch } from 'vue'

import el from './el'
import en from './en'

/** The catalog shape, with every leaf widened to string (translations differ in text only) */
type Widen<T> = { [K in keyof T]: T[K] extends string ? string : Widen<T[K]> }
export type Messages = Widen<typeof en>

/** Dotted paths to string leaves: 'nav.sign_in' */
type Leaves<T, P extends string = ''> = {
  [K in keyof T & string]: T[K] extends string
    ? `${P}${K}`
    : T[K] extends { one: string; other: string }
      ? never
      : Leaves<T[K], `${P}${K}.`>
}[keyof T & string]

/** Dotted paths to plural groups: 'catalog.count' */
type PluralLeaves<T, P extends string = ''> = {
  [K in keyof T & string]: T[K] extends string
    ? never
    : T[K] extends { one: string; other: string }
      ? `${P}${K}`
      : PluralLeaves<T[K], `${P}${K}.`>
}[keyof T & string]

export type MessageKey = Leaves<typeof en>
export type PluralKey = PluralLeaves<typeof en>
export type Params = Record<string, string | number>

export const LOCALES = ['en', 'el'] as const
export type Locale = (typeof LOCALES)[number]

export const LOCALE_LABELS: Record<Locale, { short: string; name: string }> = {
  en: { short: 'EN', name: 'English' },
  el: { short: 'ΕΛ', name: 'Ελληνικά' },
}

/** Intl tags: dates as dd/mm/yyyy in both (the shop is European) */
const INTL_TAGS: Record<Locale, string> = { en: 'en-GB', el: 'el-GR' }

const catalogs: Record<Locale, Messages> = { en, el }
const STORAGE_KEY = 'shop.locale'

export function isLocale(value: unknown): value is Locale {
  return typeof value === 'string' && (LOCALES as readonly string[]).includes(value)
}

function initialLocale(): Locale {
  try {
    const stored = localStorage.getItem(STORAGE_KEY)
    if (isLocale(stored)) return stored
  } catch {
    /* storage disabled */
  }
  // First visit: the browser's preference, English otherwise
  for (const tag of navigator.languages ?? [navigator.language]) {
    const base = tag.toLowerCase().split('-')[0]
    if (isLocale(base)) return base
  }
  return 'en'
}

const current = ref<Locale>(initialLocale())

export const locale = computed(() => current.value)
export const intlTag = computed(() => INTL_TAGS[current.value])

export function setLocale(next: Locale): void {
  current.value = next
}

watch(
  current,
  (value) => {
    document.documentElement.lang = value
    try {
      localStorage.setItem(STORAGE_KEY, value)
    } catch {
      /* the choice lasts for this page load */
    }
  },
  { immediate: true },
)

function lookup(catalog: Messages, key: string): unknown {
  let node: unknown = catalog
  for (const part of key.split('.')) {
    if (typeof node !== 'object' || node === null) return undefined
    node = (node as Record<string, unknown>)[part]
  }
  return node
}

function interpolate(template: string, params?: Params): string {
  if (!params) return template
  return template.replace(/\{(\w+)\}/g, (match, name: string) => (name in params ? String(params[name]) : match))
}

/** Translates a key in the current locale (falls back to English, then to the key itself) */
export function t(key: MessageKey, params?: Params): string {
  const value = lookup(catalogs[current.value], key) ?? lookup(en, key)
  return typeof value === 'string' ? interpolate(value, params) : key
}

const pluralRules = computed(() => new Intl.PluralRules(intlTag.value))

/** Plural form chosen by count; `{count}` is filled in (formatted for the locale) */
export function tn(key: PluralKey, count: number, params?: Params): string {
  const group = (lookup(catalogs[current.value], key) ?? lookup(en, key)) as { one: string; other: string } | undefined
  if (!group) return key
  const form = pluralRules.value.select(count) === 'one' ? group.one : group.other
  return interpolate(form, { count: formatNumber(count), ...params })
}

/** Translates a dynamic key that may not exist (e.g. a server-sent code); undefined if missing */
export function tMaybe(key: string, params?: Params): string | undefined {
  const value = lookup(catalogs[current.value], key) ?? lookup(en, key)
  return typeof value === 'string' ? interpolate(value, params) : undefined
}

// Formatters, rebuilt only when the language changes

const numberFormat = computed(() => new Intl.NumberFormat(intlTag.value))
const dateTimeFormat = computed(() => new Intl.DateTimeFormat(intlTag.value, { dateStyle: 'medium', timeStyle: 'short' }))
const dateFormat = computed(() => new Intl.DateTimeFormat(intlTag.value, { dateStyle: 'medium' }))
const timeFormat = computed(() => new Intl.DateTimeFormat(intlTag.value, { timeStyle: 'short' }))

export const formatNumber = (n: number): string => numberFormat.value.format(n)
export const formatDateTime = (iso: string): string => dateTimeFormat.value.format(new Date(iso))
export const formatDate = (iso: string): string => dateFormat.value.format(new Date(iso))
export const formatTime = (iso: string): string => timeFormat.value.format(new Date(iso))

// Template access: $t, $tn in every component

declare module 'vue' {
  interface ComponentCustomProperties {
    $t: typeof t
    $tn: typeof tn
  }
}

export const i18nPlugin = {
  install(app: import('vue').App): void {
    app.config.globalProperties.$t = t
    app.config.globalProperties.$tn = tn
  },
}
