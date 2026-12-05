<script setup lang="ts">
// Google sign-in lands here: /auth/callback#code=<one-time code>&redirect=<path>.
// The code sits in the fragment (never sent to any server, absent from logs and Referer) and is
// exchanged once for a session. It is removed from the address bar before anything else.
import { onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'

import { ApiError } from '@/api/http'
import { t } from '@/i18n'
import { safeRedirect } from '@/router'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'

const auth = useAuthStore()
const toast = useToastStore()
const router = useRouter()
const error = ref('')

onMounted(async () => {
  const params = new URLSearchParams(window.location.hash.slice(1))
  const code = params.get('code')
  const redirect = safeRedirect(params.get('redirect'))
  history.replaceState(history.state, '', window.location.pathname)

  if (!code) {
    void router.replace({ name: 'login', query: { oauth_error: 'expired' } })
    return
  }
  try {
    await auth.loginWithGoogle(code)
    toast.success(t('auth.welcome_named', { name: auth.user?.name ?? '' }))
    void router.replace(redirect)
  } catch (err) {
    error.value = err instanceof ApiError ? err.display : t('auth.oauth.server')
  }
})
</script>

<template>
  <div class="container page auth-page">
    <div class="card auth-card">
      <div class="card-body stack center">
        <template v-if="error">
          <p class="alert" role="alert">{{ error }}</p>
          <RouterLink :to="{ name: 'login' }" class="btn btn-primary">{{ $t('auth.sign_in') }}</RouterLink>
        </template>
        <p v-else class="muted" role="status">{{ $t('auth.finishing') }}</p>
      </div>
    </div>
  </div>
</template>
