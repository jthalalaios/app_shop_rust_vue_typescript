import { createPinia } from 'pinia'
import { createApp, watch } from 'vue'

import App from './App.vue'
import { authApi } from './api'
import { ApiError, isAbort } from './api/http'
import { vCan } from './directives/can'
import { i18nPlugin, isLocale, locale, setLocale, t } from './i18n'
import * as socket from './realtime/socket'
import router, { applyTitle } from './router'
import { useAuthStore } from './stores/auth'
import { useChatStore } from './stores/chat'
import { useCurrencyStore } from './stores/currency'
import { useSupportStore } from './stores/support'
import { useToastStore } from './stores/toast'
import './styles/main.css'

const app = createApp(App)
app.use(createPinia())
app.use(router)
app.use(i18nPlugin)
app.directive('can', vCan)

const auth = useAuthStore()
const toast = useToastStore()
const currency = useCurrencyStore()
const chat = useChatStore()
const support = useSupportStore()

void currency.load()

// Token expired, revoked (logout elsewhere, password change) or account disabled
auth.onSessionEnded((reason) => {
  toast.push(t(reason === 'expired' ? 'session.expired' : 'session.signed_out'), 'info')
  const current = router.currentRoute.value
  const protectedPage = current.matched.some(({ meta }) => meta.requiresAuth || meta.permission || meta.anyPermission)
  if (protectedPage) void router.push({ name: 'login', query: { redirect: current.fullPath } })
})

// Language and currency are account preferences: applied on sign-in, saved when changed.
// `synced` is what the server holds, so applying the account's values does not echo them back.
const synced = { locale: '', currency: '' }

auth.onSignedIn((user) => {
  synced.locale = user.locale
  synced.currency = user.currency
  if (isLocale(user.locale)) setLocale(user.locale)
  currency.select(user.currency)
})

function savePreference(changes: { locale?: typeof locale.value; currency?: string }): void {
  if (!auth.isAuthenticated) return
  authApi
    .updatePreferences(changes)
    .then((user) => {
      synced.locale = user.locale
      synced.currency = user.currency
    })
    // The choice still applies on this device; say why the account did not take it
    .catch((err) => toast.error(err, t('account.preference_not_saved')))
}

watch(locale, (value) => {
  applyTitle(router.currentRoute.value)
  socket.restart() // server-sent messages follow the connection's language
  if (value !== synced.locale) savePreference({ locale: value })
})

watch(
  () => currency.selectedCode,
  (code) => {
    if (code !== synced.currency) savePreference({ currency: code })
  },
)

// New exchange rates are pushed by the server: reload them at once, so displayed prices
// follow the rate checkout will charge (guests reload on the store's 10-minute timer)
socket.on('currencies.updated', () => void currency.refresh())
socket.on('system.resync', () => void currency.refresh())

// One live connection while signed in
chat.bind()
support.bind()
watch(
  () => auth.isAuthenticated,
  (signedIn) => {
    if (signedIn) {
      socket.start({
        verifySession: async () => {
          try {
            await auth.refreshUser()
            return true
          } catch (err) {
            // 401 has already ended the session; offline keeps it for the next attempt
            return !(err instanceof ApiError && err.status === 401)
          }
        },
        sessionChanged: () => auth.refreshUser(),
      })
    } else {
      socket.stop()
      chat.reset()
      support.reset()
      synced.locale = ''
      synced.currency = ''
    }
  },
  { immediate: true },
)

// Last line of defence: an error nobody caught still tells the user what happened
app.config.errorHandler = (err) => {
  console.error(err)
  toast.error(err)
}

window.addEventListener('unhandledrejection', (event) => {
  const reason: unknown = event.reason
  if (isAbort(reason)) {
    event.preventDefault()
    return
  }
  if (reason instanceof ApiError) {
    event.preventDefault()
    toast.error(reason)
  }
})

app.mount('#app')
