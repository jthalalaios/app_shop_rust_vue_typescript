<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'

import { authApi } from '@/api'
import { ApiError } from '@/api/http'
import type { User } from '@/api/types'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'
import { formatDate, formatDateTime } from '@/utils/format'

const auth = useAuthStore()
const toast = useToastStore()
const router = useRouter()

const profile = ref<User | null>(null)
const form = reactive({ current: '', password: '', confirm: '' })
const errors = ref<Record<string, string[]>>({})
const saving = ref(false)

onMounted(async () => {
  try {
    profile.value = await authApi.profile()
  } catch (err) {
    toast.error(err)
  }
})

async function changePassword(): Promise<void> {
  errors.value = {}
  if (form.password !== form.confirm) {
    errors.value = { confirm: ['Passwords do not match.'] }
    return
  }
  saving.value = true
  try {
    await authApi.changePassword(form.current, form.password)
    Object.assign(form, { current: '', password: '', confirm: '' })
    toast.success('Password changed. Your other sessions were signed out.')
  } catch (err) {
    if (err instanceof ApiError && err.isValidation) errors.value = err.errors
    else toast.error(err)
  } finally {
    saving.value = false
  }
}

async function signOutEverywhere(): Promise<void> {
  if (!window.confirm('Sign out on every device, including this one?')) return
  await auth.logoutEverywhere()
  toast.success('Signed out everywhere.')
  void router.push({ name: 'login' })
}

const first = (field: string) => errors.value[field]?.[0]
</script>

<template>
  <div class="container page">
    <h1>My account</h1>
    <div class="account-grid">
      <section class="card">
        <div class="card-body stack">
          <div class="profile-head">
            <div class="avatar" aria-hidden="true">{{ auth.user?.name.charAt(0).toUpperCase() }}</div>
            <div>
              <h2>{{ auth.user?.name }}</h2>
              <p class="muted">{{ auth.user?.email }}</p>
            </div>
          </div>
          <dl class="facts">
            <dt>Role</dt>
            <dd><span class="badge badge-primary">{{ auth.user?.role }}</span></dd>
            <template v-if="profile">
              <dt>Member since</dt>
              <dd>{{ formatDate(profile.created_at) }}</dd>
            </template>
            <dt>Session expires</dt>
            <dd>{{ auth.user ? formatDateTime(auth.user.token_expires_at) : '' }}</dd>
            <dt>Permissions</dt>
            <dd class="perms">
              <span v-for="p in auth.user?.permissions" :key="p" class="badge">{{ p }}</span>
            </dd>
          </dl>
          <div class="row">
            <RouterLink to="/orders" class="btn">My orders</RouterLink>
            <button class="btn btn-danger" type="button" @click="signOutEverywhere">Sign out everywhere</button>
          </div>
        </div>
      </section>

      <form class="card" novalidate @submit.prevent="changePassword">
        <div class="card-body stack">
          <h2 class="card-title">Change password</h2>
          <div class="field">
            <label for="current">Current password</label>
            <input id="current" v-model="form.current" class="input" type="password" autocomplete="current-password" required :aria-invalid="!!first('current_password')" />
            <p v-if="first('current_password')" class="field-error">{{ first('current_password') }}</p>
          </div>
          <div class="field">
            <label for="new">New password</label>
            <input id="new" v-model="form.password" class="input" type="password" autocomplete="new-password" required minlength="10" maxlength="128" :aria-invalid="!!first('password')" />
            <p v-if="first('password')" class="field-error">{{ first('password') }}</p>
          </div>
          <div class="field">
            <label for="confirm">Confirm new password</label>
            <input id="confirm" v-model="form.confirm" class="input" type="password" autocomplete="new-password" required :aria-invalid="!!first('confirm')" />
            <p v-if="first('confirm')" class="field-error">{{ first('confirm') }}</p>
          </div>
          <button class="btn btn-primary" type="submit" :disabled="saving || !form.current || form.password.length < 10">
            {{ saving ? 'Saving…' : 'Update password' }}
          </button>
          <p class="muted small">Changing your password signs out all your other devices.</p>
        </div>
      </form>
    </div>
  </div>
</template>

<style scoped>
.account-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 24px;
  align-items: start;
}

.profile-head {
  display: flex;
  align-items: center;
  gap: 16px;
}

.profile-head h2,
.profile-head p {
  margin: 0;
}

.avatar {
  width: 60px;
  height: 60px;
  border-radius: 50%;
  display: grid;
  place-items: center;
  font-size: 1.5rem;
  font-weight: 800;
  color: #fff;
  background: linear-gradient(135deg, var(--primary), var(--accent));
}

.facts {
  display: grid;
  grid-template-columns: 140px 1fr;
  gap: 10px 16px;
  margin: 0;
}

.facts dt {
  color: var(--text-muted);
  font-weight: 600;
}

.facts dd {
  margin: 0;
}

.perms {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.small {
  margin: 0;
  font-size: 0.85rem;
}

@media (max-width: 860px) {
  .account-grid {
    grid-template-columns: 1fr;
  }
}
</style>
