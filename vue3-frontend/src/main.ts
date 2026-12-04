import { createPinia } from 'pinia'
import { createApp } from 'vue'

import App from './App.vue'
import { vCan } from './directives/can'
import router from './router'
import { useAuthStore } from './stores/auth'
import { useToastStore } from './stores/toast'
import './styles/main.css'

const app = createApp(App)
app.use(createPinia())
app.use(router)
app.directive('can', vCan)

const auth = useAuthStore()
const toast = useToastStore()

// Token expired, revoked (logout elsewhere, password change) or account disabled
auth.onSessionEnded((reason) => {
  toast.push(reason === 'expired' ? 'Your session expired. Please sign in again.' : 'You have been signed out.', 'info')
  const current = router.currentRoute.value
  const protectedPage = current.matched.some(({ meta }) => meta.requiresAuth || meta.permission || meta.anyPermission)
  if (protectedPage) void router.push({ name: 'login', query: { redirect: current.fullPath } })
})

app.config.errorHandler = (err) => {
  console.error(err)
  toast.error(err)
}

app.mount('#app')
