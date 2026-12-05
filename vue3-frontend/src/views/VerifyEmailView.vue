<script setup lang="ts">
// Landing page of the emailed verification link (/verify-email?token=...).
//
// * The token is taken out of the address bar at once (history, screenshots, shared screens).
// * Verifying needs a click: mail security scanners open links, and some run scripts, so an
//   automatic verification could confirm an address its owner never looked at.
// * The API consumes the token (single use) and does not sign in: on success the user goes to
//   the sign-in page with the address filled in.
// * An expired, used or broken link gets a form to request a new one.
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { authApi } from '@/api'
import { ApiError } from '@/api/http'
import { t } from '@/i18n'
import { useToastStore } from '@/stores/toast'

const route = useRoute()
const router = useRouter()
const toast = useToastStore()

type Phase = 'ready' | 'verifying' | 'failed' | 'missing'

const token = ref('')
const phase = ref<Phase>('ready')
const error = ref('')

const resendEmail = ref('')
const resending = ref(false)
const resendError = ref('')
const resent = ref('')

onMounted(() => {
  const raw = route.query.token
  token.value = typeof raw === 'string' ? raw.trim() : ''
  if (!token.value) phase.value = 'missing'
  // Keep the secret out of the address bar and browser history
  const { token: _, ...rest } = route.query
  void router.replace({ query: rest })
})

async function verify(): Promise<void> {
  if (phase.value === 'verifying' || !token.value) return
  phase.value = 'verifying'
  error.value = ''
  try {
    const res = await authApi.verifyEmail(token.value)
    token.value = ''
    toast.success(res.message)
    void router.replace({ name: 'login', query: res.email ? { email: res.email } : {} })
  } catch (err) {
    phase.value = 'failed'
    error.value = err instanceof ApiError ? err.display : t('errors.generic')
  }
}

async function resend(): Promise<void> {
  if (resending.value) return
  resending.value = true
  resendError.value = ''
  resent.value = ''
  try {
    const res = await authApi.resendVerification(resendEmail.value.trim())
    resent.value = res.message
    toast.success(res.message)
  } catch (err) {
    if (err instanceof ApiError && err.isValidation) resendError.value = err.field('email') ?? err.display
    else if (err instanceof ApiError) resendError.value = err.display
    else resendError.value = t('errors.generic')
  } finally {
    resending.value = false
  }
}
</script>

<template>
  <div class="container page auth-page">
    <div class="card auth-card">
      <div class="card-body stack">
        <div class="head">
          <div class="icon" aria-hidden="true">
            <svg viewBox="0 0 24 24" width="30" height="30" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <path d="M12 3 4.5 6v5.5c0 4.4 3.1 8.3 7.5 9.5 4.4-1.2 7.5-5.1 7.5-9.5V6L12 3Z" />
              <path d="m8.8 12.2 2.2 2.2 4.4-4.6" />
            </svg>
          </div>
          <h1>{{ $t('auth.verify.title') }}</h1>
          <p class="muted">{{ $t('auth.verify.lead') }}</p>
        </div>

        <p v-if="phase === 'missing'" class="alert" role="alert">{{ $t('auth.verify.missing_token') }}</p>
        <p v-else-if="phase === 'failed'" class="alert" role="alert">{{ error }}</p>

        <button
          v-if="phase === 'ready' || phase === 'verifying'"
          class="btn btn-primary btn-lg btn-block"
          type="button"
          :disabled="phase === 'verifying'"
          @click="verify"
        >
          {{ phase === 'verifying' ? $t('auth.verify.confirming') : $t('auth.verify.confirm') }}
        </button>

        <form v-else class="stack" novalidate @submit.prevent="resend">
          <p class="muted">{{ $t('auth.verify.request_new') }}</p>
          <p v-if="resent" class="success" role="status">{{ resent }}</p>
          <div class="field">
            <label for="resend-email">{{ $t('common.email') }}</label>
            <input
              id="resend-email"
              v-model="resendEmail"
              class="input"
              type="email"
              autocomplete="email"
              required
              maxlength="254"
              :aria-invalid="!!resendError"
            />
            <p v-if="resendError" class="field-error">{{ resendError }}</p>
          </div>
          <button class="btn btn-primary btn-block" type="submit" :disabled="resending || !resendEmail.trim()">
            {{ resending ? $t('auth.verify.resending') : $t('auth.verify.resend') }}
          </button>
        </form>

        <p class="muted center">
          <RouterLink :to="{ name: 'login' }">{{ $t('auth.verify.back_to_login') }}</RouterLink>
        </p>
      </div>
    </div>
  </div>
</template>

<style scoped>
.head {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 6px;
}

.icon {
  display: grid;
  place-items: center;
  width: 60px;
  height: 60px;
  border-radius: 50%;
  background: var(--primary-soft);
  color: var(--primary);
}

.success {
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--radius);
  background: var(--success-soft, var(--primary-soft));
  color: var(--success);
}
</style>
