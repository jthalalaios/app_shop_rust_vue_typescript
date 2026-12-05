// Device and account preferences: colour theme, language, and keeping the account in step.
//
// * Theme: light, dark or the system's (followed live), applied to <html data-theme> and kept
//   in this browser.
// * Language: the i18n engine owns the active locale, because the HTTP client and the formatters
//   need it outside components. This store is the place to read and change it.
// * Account sync: on sign-in the account's language and currency are applied; a later change is
//   saved to the account. `synced` mirrors what the server holds, so applying the account's own
//   values never echoes them back.
import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'

import { authApi } from '@/api'
import { isLocale, locale as activeLocale, setLocale, t, type Locale } from '@/i18n'
import { useAuthStore } from '@/stores/auth'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'

export type ThemeMode = 'light' | 'dark' | 'system'

const THEME_KEY = 'shop.theme'

function storedTheme(): ThemeMode {
  try {
    const value = localStorage.getItem(THEME_KEY)
    return value === 'light' || value === 'dark' ? value : 'system'
  } catch {
    return 'system'
  }
}

export const usePreferencesStore = defineStore('preferences', () => {
  // --- Theme -------------------------------------------------------------------------------
  const theme = ref<ThemeMode>(storedTheme())
  const media = window.matchMedia('(prefers-color-scheme: dark)')
  const systemDark = ref(media.matches)
  media.addEventListener('change', (event) => {
    systemDark.value = event.matches
  })

  const isDark = computed(() => (theme.value === 'system' ? systemDark.value : theme.value === 'dark'))

  watch(
    theme,
    (mode) => {
      const root = document.documentElement
      if (mode === 'system') delete root.dataset.theme
      else root.dataset.theme = mode
      try {
        if (mode === 'system') localStorage.removeItem(THEME_KEY)
        else localStorage.setItem(THEME_KEY, mode)
      } catch {
        /* private mode: lasts for this page load */
      }
    },
    { immediate: true },
  )

  function setTheme(mode: ThemeMode): void {
    theme.value = mode
  }

  /** Flips what is on screen now (from "system" too) */
  function toggleTheme(): void {
    theme.value = isDark.value ? 'light' : 'dark'
  }

  // --- Language ----------------------------------------------------------------------------
  const locale = computed<Locale>({
    get: () => activeLocale.value,
    set: (value) => setLocale(value),
  })

  // --- Account sync ------------------------------------------------------------------------
  const synced = { locale: '', currency: '' }
  let bound = false

  function save(changes: { locale?: Locale; currency?: string }): void {
    const auth = useAuthStore()
    if (!auth.isAuthenticated) return
    authApi
      .updatePreferences(changes)
      .then((user) => {
        synced.locale = user.locale
        synced.currency = user.currency
      })
      // The choice still applies on this device; say why the account did not take it
      .catch((err) => useToastStore().error(err, t('account.preference_not_saved')))
  }

  /** Wires sign-in, sign-out and changes to the account; once, at startup */
  function bind(): void {
    if (bound) return
    bound = true
    const auth = useAuthStore()
    const currency = useCurrencyStore()

    auth.onSignedIn((user) => {
      synced.locale = user.locale
      synced.currency = user.currency
      if (isLocale(user.locale)) setLocale(user.locale)
      currency.select(user.currency)
    })

    watch(activeLocale, (value) => {
      if (value !== synced.locale) save({ locale: value })
    })

    watch(
      () => currency.selectedCode,
      (code) => {
        if (code !== synced.currency) save({ currency: code })
      },
    )

    watch(
      () => auth.isAuthenticated,
      (signedIn) => {
        if (!signedIn) {
          synced.locale = ''
          synced.currency = ''
        }
      },
    )
  }

  return { theme, isDark, setTheme, toggleTheme, locale, bind }
})
