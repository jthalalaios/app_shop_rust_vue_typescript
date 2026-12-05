<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'

import { ApiError } from '@/api/http'
import type { RegisterResponse } from '@/api/types'
import GoogleSignIn from '@/components/GoogleSignIn.vue'
import VerificationNotice from '@/components/VerificationNotice.vue'
import { t } from '@/i18n'
import { useAuthStore } from '@/stores/auth'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'

const auth = useAuthStore()
const toast = useToastStore()
const route = useRoute()

const form = reactive({ name: '', email: '', password: '', confirm: '' })
const errors = ref<Record<string, string[]>>({})
const error = ref('')
const submitting = ref(false)
/** Set once the account exists: the page turns into "check your inbox" */
const registered = ref<RegisterResponse | null>(null)

const mismatch = computed(() => form.confirm.length > 0 && form.password !== form.confirm)
const strength = computed(() => {
  const p = form.password
  let score = 0
  if (p.length >= 10) score++
  if (p.length >= 14) score++
  if (/[a-z]/.test(p) && /[A-Z]/.test(p)) score++
  if (/\d/.test(p)) score++
  if (/[^A-Za-z0-9]/.test(p)) score++
  return score
})

async function submit(): Promise<void> {
  if (submitting.value || mismatch.value) return
  submitting.value = true
  errors.value = {}
  error.value = ''
  try {
    registered.value = await auth.register(form.name, form.email, form.password, useCurrencyStore().active.code)
    toast.success(registered.value.message)
    form.password = ''
    form.confirm = ''
  } catch (err) {
    if (err instanceof ApiError && err.isValidation) {
      errors.value = err.errors
      error.value = err.unshown(['name', 'email', 'password']) ?? ''
    }
    else error.value = err instanceof ApiError ? err.display : t('errors.generic')
  } finally {
    submitting.value = false
  }
}

const first = (field: string) => errors.value[field]?.[0]
</script>

<template>
  <div class="container page auth-page">
    <div v-if="registered" class="card auth-card">
      <div class="card-body stack">
        <VerificationNotice variant="registered" :email="registered.email" :cooldown="registered.resend_cooldown" />
        <RouterLink class="btn btn-primary btn-lg btn-block" :to="{ name: 'login', query: { ...route.query, email: registered.email } }">
          {{ $t('auth.verify.back_to_login') }}
        </RouterLink>
      </div>
    </div>
    <form v-else class="card auth-card" novalidate @submit.prevent="submit">
      <div class="card-body stack">
        <div>
          <h1>{{ $t('auth.create_account') }}</h1>
          <p class="muted">{{ $t('auth.create_lead') }}</p>
        </div>
        <p v-if="error" class="alert" role="alert">{{ error }}</p>
        <div class="field">
          <label for="name">{{ $t('common.name') }}</label>
          <input id="name" v-model="form.name" class="input" autocomplete="name" required maxlength="100" :aria-invalid="!!first('name')" />
          <p v-if="first('name')" class="field-error">{{ first('name') }}</p>
        </div>
        <div class="field">
          <label for="email">{{ $t('common.email') }}</label>
          <input id="email" v-model="form.email" class="input" type="email" autocomplete="email" required maxlength="254" :aria-invalid="!!first('email')" />
          <p v-if="first('email')" class="field-error">{{ first('email') }}</p>
        </div>
        <div class="field">
          <label for="password">{{ $t('common.password') }}</label>
          <input id="password" v-model="form.password" class="input" type="password" autocomplete="new-password" required minlength="10" maxlength="128" :aria-invalid="!!first('password')" />
          <div class="meter" :data-score="strength" aria-hidden="true"><span /></div>
          <p v-if="first('password')" class="field-error">{{ first('password') }}</p>
          <p v-else class="muted hint">{{ $t('auth.password_hint') }}</p>
        </div>
        <div class="field">
          <label for="confirm">{{ $t('auth.confirm_password') }}</label>
          <input id="confirm" v-model="form.confirm" class="input" type="password" autocomplete="new-password" required maxlength="128" :aria-invalid="mismatch" />
          <p v-if="mismatch" class="field-error">{{ $t('auth.mismatch') }}</p>
        </div>
        <button class="btn btn-primary btn-lg btn-block" type="submit" :disabled="submitting || mismatch || form.password.length < 10">
          {{ submitting ? $t('auth.creating') : $t('auth.create_account') }}
        </button>
        <GoogleSignIn :redirect="route.query.redirect" />
        <p class="muted center">
          {{ $t('auth.already') }} <RouterLink :to="{ name: 'login', query: route.query }">{{ $t('auth.sign_in') }}</RouterLink>
        </p>
      </div>
    </form>
  </div>
</template>

<style scoped>
.hint {
  font-size: 0.82rem;
}

.meter {
  height: 5px;
  border-radius: 999px;
  background: var(--surface-2);
  overflow: hidden;
}

.meter span {
  display: block;
  height: 100%;
  width: 0;
  transition: width 0.25s, background 0.25s;
}

.meter[data-score='1'] span { width: 20%; background: var(--danger); }
.meter[data-score='2'] span { width: 45%; background: var(--warning); }
.meter[data-score='3'] span { width: 65%; background: var(--warning); }
.meter[data-score='4'] span { width: 85%; background: var(--success); }
.meter[data-score='5'] span { width: 100%; background: var(--success); }
</style>
