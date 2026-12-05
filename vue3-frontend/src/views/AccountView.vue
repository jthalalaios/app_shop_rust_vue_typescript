<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { authApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Profile } from '@/api/types'
import { permissionKey } from '@/auth/permissions'
import { isLocale, LOCALE_LABELS, LOCALES, t, tMaybe } from '@/i18n'
import { currencyName, roleLabel } from '@/i18n/labels'
import { useAuthStore } from '@/stores/auth'
import { useCurrencyStore } from '@/stores/currency'
import { usePreferencesStore } from '@/stores/preferences'
import { useToastStore } from '@/stores/toast'
import { formatDate, formatDateTime } from '@/utils/format'

const auth = useAuthStore()
const toast = useToastStore()
const currency = useCurrencyStore()
const preferences = usePreferencesStore()
const route = useRoute()
const router = useRouter()

const profile = ref<Profile | null>(null)
const form = reactive({ current: '', password: '', confirm: '' })
const errors = ref<Record<string, string[]>>({})
const saving = ref(false)
const linking = ref(false)
const oauthError = ref('')

/** Google-only accounts set a first password (no current password to confirm) */
const hasPassword = computed(() => profile.value?.has_password ?? true)
const googleEnabled = computed(() => currency.meta?.google_login === true)

// Preferences apply instantly; main.ts saves them on the account
const selectedLocale = computed({
  get: () => preferences.locale,
  set: (value: string) => {
    if (isLocale(value)) preferences.locale = value
  },
})
const selectedCurrency = computed({
  get: () => currency.active.code,
  set: (code: string) => currency.select(code),
})
const currencies = computed(() => currency.currencies.filter((c) => c.available))

async function loadProfile(): Promise<void> {
  try {
    profile.value = await authApi.profile()
  } catch (err) {
    toast.error(err)
  }
}

onMounted(() => {
  // Back from Google: ?linked=google, or ?oauth_error=<code>
  const { linked, oauth_error: code, ...rest } = route.query
  if (linked === 'google') toast.success(t('account.google_linked_toast'))
  if (typeof code === 'string') oauthError.value = tMaybe(`auth.oauth.${code}`) ?? t('auth.oauth.server')
  if (linked !== undefined || code !== undefined) void router.replace({ query: rest })
  void loadProfile()
})

async function changePassword(): Promise<void> {
  errors.value = {}
  if (form.password !== form.confirm) {
    errors.value = { confirm: [t('auth.mismatch')] }
    return
  }
  saving.value = true
  try {
    await authApi.changePassword(hasPassword.value ? form.current : null, form.password)
    Object.assign(form, { current: '', password: '', confirm: '' })
    toast.success(t('account.password_changed'))
    void loadProfile()
  } catch (err) {
    if (err instanceof ApiError && err.isValidation) {
      errors.value = err.errors
      const other = err.unshown(['current_password', 'password', 'confirm'])
      if (other) toast.push(other, 'error', 6000)
    } else toast.error(err)
  } finally {
    saving.value = false
  }
}

async function linkGoogle(): Promise<void> {
  linking.value = true
  oauthError.value = ''
  try {
    const { url } = await authApi.googleLink()
    window.location.assign(url) // continues at Google, comes back to /account
  } catch (err) {
    toast.error(err)
    linking.value = false
  }
}

async function unlinkGoogle(): Promise<void> {
  if (!window.confirm(t('account.unlink_confirm'))) return
  try {
    await authApi.googleUnlink()
    toast.success(t('account.google_unlinked'))
    void loadProfile()
  } catch (err) {
    toast.error(err)
  }
}

async function signOutEverywhere(): Promise<void> {
  if (!window.confirm(t('account.sign_out_everywhere_confirm'))) return
  try {
    await auth.logoutEverywhere()
    toast.success(t('account.signed_out_everywhere'))
    void router.push({ name: 'login' })
  } catch (err) {
    toast.error(err)
  }
}

const first = (field: string) => errors.value[field]?.[0]
</script>

<template>
  <div class="container page">
    <h1>{{ $t('account.title') }}</h1>
    <p v-if="oauthError" class="alert" role="alert">{{ oauthError }}</p>
    <div class="account-grid">
      <div class="stack">
        <section class="card">
          <div class="card-body stack">
            <div class="profile-head">
              <img v-if="profile?.avatar_url" :src="profile.avatar_url" alt="" class="avatar avatar-img" referrerpolicy="no-referrer" />
              <div v-else class="avatar" aria-hidden="true">{{ auth.user?.name.charAt(0).toUpperCase() }}</div>
              <div>
                <h2>{{ auth.user?.name }}</h2>
                <p class="muted">{{ auth.user?.email }}</p>
              </div>
            </div>
            <dl class="facts">
              <dt>{{ $t('account.role') }}</dt>
              <dd><span class="badge badge-primary">{{ auth.user ? roleLabel(auth.user.role) : '' }}</span></dd>
              <template v-if="profile">
                <dt>{{ $t('account.member_since') }}</dt>
                <dd>{{ formatDate(profile.created_at) }}</dd>
              </template>
              <dt>{{ $t('account.session_expires') }}</dt>
              <dd>{{ auth.user ? formatDateTime(auth.user.token_expires_at) : '' }}</dd>
              <dt>{{ $t('account.permissions') }}</dt>
              <dd class="perms">
                <span v-for="p in auth.user?.permissions" :key="p" class="badge">{{ $t(permissionKey(p)) }}</span>
              </dd>
            </dl>
            <div class="row">
              <RouterLink to="/orders" class="btn">{{ $t('nav.my_orders') }}</RouterLink>
              <button class="btn btn-danger" type="button" @click="signOutEverywhere">{{ $t('account.sign_out_everywhere') }}</button>
            </div>
          </div>
        </section>

        <section class="card">
          <div class="card-body stack">
            <h2 class="card-title">{{ $t('account.preferences') }}</h2>
            <div class="pref-grid">
              <div class="field">
                <label for="account-locale">{{ $t('nav.language') }}</label>
                <select id="account-locale" v-model="selectedLocale" class="select">
                  <option v-for="code in LOCALES" :key="code" :value="code" :lang="code">{{ LOCALE_LABELS[code].name }}</option>
                </select>
              </div>
              <div class="field">
                <label for="account-currency">{{ $t('nav.currency') }}</label>
                <select id="account-currency" v-model="selectedCurrency" class="select">
                  <option v-for="c in currencies" :key="c.code" :value="c.code">{{ c.symbol }} {{ c.code }} · {{ currencyName(c.code, c.name) }}</option>
                </select>
                <p v-if="currency.isConverted" class="muted small">
                  {{ $t('money.rate_title', { rate: currency.rateText(), inverse: currency.inverseRateText() }) }}
                </p>
              </div>
            </div>
          </div>
        </section>

        <section v-if="googleEnabled || profile?.google_linked" class="card">
          <div class="card-body stack">
            <h2 class="card-title">{{ $t('account.sign_in_methods') }}</h2>
            <div class="method">
              <span>{{ profile?.google_linked ? $t('account.google_linked') : $t('account.google_not_linked') }}</span>
              <button
                v-if="profile?.google_linked"
                class="btn btn-sm"
                type="button"
                :disabled="!hasPassword"
                :title="hasPassword ? undefined : $t('account.set_password_note')"
                @click="unlinkGoogle"
              >
                {{ $t('account.unlink_google') }}
              </button>
              <button v-else-if="profile" class="btn btn-sm btn-primary" type="button" :disabled="linking" @click="linkGoogle">
                {{ $t('account.link_google') }}
              </button>
            </div>
          </div>
        </section>
      </div>

      <form class="card" novalidate @submit.prevent="changePassword">
        <div class="card-body stack">
          <h2 class="card-title">{{ hasPassword ? $t('account.change_password') : $t('account.set_password') }}</h2>
          <p v-if="!hasPassword" class="muted small">{{ $t('account.set_password_note') }}</p>
          <div v-if="hasPassword" class="field">
            <label for="current">{{ $t('account.current_password') }}</label>
            <input id="current" v-model="form.current" class="input" type="password" autocomplete="current-password" required :aria-invalid="!!first('current_password')" />
            <p v-if="first('current_password')" class="field-error">{{ first('current_password') }}</p>
          </div>
          <div class="field">
            <label for="new">{{ $t('account.new_password') }}</label>
            <input id="new" v-model="form.password" class="input" type="password" autocomplete="new-password" required minlength="10" maxlength="128" :aria-invalid="!!first('password')" />
            <p v-if="first('password')" class="field-error">{{ first('password') }}</p>
            <p v-else class="muted small">{{ $t('auth.password_hint') }}</p>
          </div>
          <div class="field">
            <label for="confirm">{{ $t('account.confirm_new') }}</label>
            <input id="confirm" v-model="form.confirm" class="input" type="password" autocomplete="new-password" required :aria-invalid="!!first('confirm')" />
            <p v-if="first('confirm')" class="field-error">{{ first('confirm') }}</p>
          </div>
          <button class="btn btn-primary" type="submit" :disabled="saving || (hasPassword && !form.current) || form.password.length < 10">
            {{ saving ? $t('common.saving') : hasPassword ? $t('account.update_password') : $t('account.set_password') }}
          </button>
          <p class="muted small">{{ $t('account.password_note') }}</p>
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

.avatar-img {
  object-fit: cover;
}

.method {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.pref-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}

@media (max-width: 860px) {
  .account-grid {
    grid-template-columns: 1fr;
  }
}
</style>
