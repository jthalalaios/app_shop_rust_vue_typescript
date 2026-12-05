<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { ApiError } from '@/api/http'
import GoogleSignIn from '@/components/GoogleSignIn.vue'
import VerificationNotice from '@/components/VerificationNotice.vue'
import { t, tMaybe } from '@/i18n'
import { safeRedirect } from '@/router'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'

const auth = useAuthStore()
const toast = useToastStore()
const route = useRoute()
const router = useRouter()

/** The API's code for a correct password on an address that is not verified yet */
const EMAIL_UNVERIFIED = 'auth.email_unverified'

// Prefilled after registering or verifying (?email=...)
const form = reactive({ email: typeof route.query.email === 'string' ? route.query.email : '', password: '', remember: false })
const error = ref('')
const submitting = ref(false)
/** The address whose sign-in was refused as unverified: shows the resend panel */
const unverifiedEmail = ref<string | null>(null)

onMounted(() => {
  if (typeof route.query.email === 'string') {
    const { email: _, ...rest } = route.query
    void router.replace({ query: rest })
  }
  // A failed Google sign-in lands here with ?oauth_error=<code>
  const code = route.query.oauth_error
  if (typeof code !== 'string') return
  error.value = tMaybe(`auth.oauth.${code}`) ?? t('auth.oauth.server')
  const { oauth_error: _, ...rest } = route.query
  void router.replace({ query: rest })
})

async function submit(): Promise<void> {
  if (submitting.value) return
  submitting.value = true
  error.value = ''
  unverifiedEmail.value = null
  try {
    await auth.login(form.email, form.password, form.remember)
    toast.success(t('auth.welcome_named', { name: auth.user?.name ?? '' }))
    void router.replace(safeRedirect(route.query.redirect))
  } catch (err) {
    if (err instanceof ApiError && err.code === EMAIL_UNVERIFIED) {
      // Right password, unverified address: a notification plus the way out (resend)
      unverifiedEmail.value = form.email.trim().toLowerCase()
      toast.warning(err.display)
    } else if (err instanceof ApiError && err.status === 429) {
      error.value = t('auth.too_many_attempts', { seconds: err.retryAfter ?? 60 })
    } else if (err instanceof ApiError) {
      // The API's message, in the selected language (wrong credentials, disabled account, ...)
      error.value = err.isValidation ? t('auth.enter_credentials') : err.display
    } else {
      error.value = t('errors.generic')
    }
  } finally {
    form.password = ''
    submitting.value = false
  }
}
</script>

<template>
  <div class="container page auth-page">
    <form class="card auth-card" novalidate @submit.prevent="submit">
      <div class="card-body stack">
        <div>
          <h1>{{ $t('auth.sign_in') }}</h1>
          <p class="muted">{{ $t('auth.welcome_back') }}</p>
        </div>
        <p v-if="error" class="alert" role="alert">{{ error }}</p>
        <VerificationNotice v-if="unverifiedEmail" variant="unverified" :email="unverifiedEmail" />
        <div class="field">
          <label for="email">{{ $t('common.email') }}</label>
          <input id="email" v-model="form.email" class="input" type="email" autocomplete="username" required maxlength="254" @input="unverifiedEmail = null" />
        </div>
        <div class="field">
          <label for="password">{{ $t('common.password') }}</label>
          <input id="password" v-model="form.password" class="input" type="password" autocomplete="current-password" required maxlength="128" />
        </div>
        <label class="checkbox">
          <input v-model="form.remember" type="checkbox" />
          {{ $t('auth.remember') }}
        </label>
        <button class="btn btn-primary btn-lg btn-block" type="submit" :disabled="submitting || !form.email || !form.password">
          {{ submitting ? $t('auth.signing_in') : $t('auth.sign_in') }}
        </button>
        <GoogleSignIn :redirect="route.query.redirect" />
        <p class="muted center">
          {{ $t('auth.new_here') }} <RouterLink :to="{ name: 'register', query: route.query }">{{ $t('auth.create_one') }}</RouterLink>
        </p>
      </div>
    </form>
  </div>
</template>
