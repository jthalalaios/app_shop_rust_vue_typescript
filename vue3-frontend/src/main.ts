import { createPinia } from 'pinia'
import { createApp, watch } from 'vue'

import App from './App.vue'
import { ApiError, isAbort } from './api/http'
import { vCan } from './directives/can'
import { i18nPlugin, locale, t } from './i18n'
import router, { applyTitle } from './router'
import { useAuthStore } from './stores/auth'
import { useCurrencyStore } from './stores/currency'
import { usePreferencesStore } from './stores/preferences'
import { useRealtimeStore } from './stores/realtime'
import { useToastStore } from './stores/toast'
import './styles/main.css'

const app = createApp(App)
app.use(createPinia())
app.use(router)
app.use(i18nPlugin)
app.directive('can', vCan)

const auth = useAuthStore()
const toast = useToastStore()
void useCurrencyStore().load()

// Token expired, revoked (logout elsewhere, password change) or account disabled
auth.onSessionEnded((reason) => {
  toast.push(t(reason === 'expired' ? 'session.expired' : 'session.signed_out'), 'info')
  const current = router.currentRoute.value
  const protectedPage = current.matched.some(({ meta }) => meta.requiresAuth || meta.permission || meta.anyPermission)
  if (protectedPage) void router.push({ name: 'login', query: { redirect: current.fullPath } })
})

// Language and currency follow the account; the page title follows the language
usePreferencesStore().bind()
watch(locale, () => applyTitle(router.currentRoute.value))

// One live connection while signed in (chat, support, pushed exchange rates)
useRealtimeStore().bind()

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
