<script setup lang="ts">
import { reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { ApiError } from '@/api/http'
import { safeRedirect } from '@/router'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'

const auth = useAuthStore()
const toast = useToastStore()
const route = useRoute()
const router = useRouter()

const form = reactive({ email: '', password: '', remember: false })
const error = ref('')
const submitting = ref(false)

async function submit(): Promise<void> {
  if (submitting.value) return
  submitting.value = true
  error.value = ''
  try {
    await auth.login(form.email, form.password, form.remember)
    toast.success(`Welcome back, ${auth.user?.name}!`)
    void router.replace(safeRedirect(route.query.redirect))
  } catch (err) {
    if (err instanceof ApiError && err.status === 429) {
      error.value = `Too many attempts. Try again in ${err.retryAfter ?? 60} seconds.`
    } else if (err instanceof ApiError && err.status !== 0) {
      error.value = err.isValidation ? 'Please enter your email and password.' : err.message
    } else {
      error.value = 'Network error. Check your connection.'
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
          <h1>Sign in</h1>
          <p class="muted">Welcome back! Sign in to continue.</p>
        </div>
        <p v-if="error" class="alert" role="alert">{{ error }}</p>
        <div class="field">
          <label for="email">Email</label>
          <input id="email" v-model="form.email" class="input" type="email" autocomplete="username" required maxlength="254" />
        </div>
        <div class="field">
          <label for="password">Password</label>
          <input id="password" v-model="form.password" class="input" type="password" autocomplete="current-password" required maxlength="128" />
        </div>
        <label class="checkbox">
          <input v-model="form.remember" type="checkbox" />
          Keep me signed in on this device
        </label>
        <button class="btn btn-primary btn-lg btn-block" type="submit" :disabled="submitting || !form.email || !form.password">
          {{ submitting ? 'Signing in…' : 'Sign in' }}
        </button>
        <p class="muted center">
          New here? <RouterLink :to="{ name: 'register', query: route.query }">Create an account</RouterLink>
        </p>
      </div>
    </form>
  </div>
</template>

<style>
.auth-page {
  display: grid;
  place-items: center;
}

.auth-card {
  width: 100%;
  max-width: 420px;
  box-shadow: var(--shadow-lg);
}

.auth-card .card-body {
  padding: 32px;
}

.auth-card h1 {
  margin-bottom: 4px;
}

.auth-card p {
  margin: 0;
}

.center {
  text-align: center;
}
</style>
