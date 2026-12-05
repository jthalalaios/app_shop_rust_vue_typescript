<script setup lang="ts">
// "Continue with Google": a full-page navigation to the API, which sets the state cookie and
// redirects to Google (authorization code + PKCE). Shown only when the API has it configured.
import { computed } from 'vue'

import { authApi } from '@/api'
import { locale } from '@/i18n'
import { safeRedirect } from '@/router'
import { useCurrencyStore } from '@/stores/currency'

const props = defineProps<{ redirect?: unknown }>()
const settings = useCurrencyStore()
const enabled = computed(() => settings.meta?.google_login === true)

function start(): void {
  window.location.assign(authApi.googleRedirectUrl(safeRedirect(props.redirect), locale.value))
}
</script>

<template>
  <template v-if="enabled">
    <div class="divider" role="separator"><span>{{ $t('auth.or') }}</span></div>
    <button class="btn btn-lg btn-block google" type="button" @click="start">
      <svg viewBox="0 0 48 48" width="20" height="20" aria-hidden="true">
        <path fill="#FFC107" d="M43.6 20.5H42V20H24v8h11.3C33.7 32.7 29.2 36 24 36c-6.6 0-12-5.4-12-12s5.4-12 12-12c3.1 0 5.8 1.2 7.9 3l5.7-5.7C34 6.1 29.3 4 24 4 12.9 4 4 12.9 4 24s8.9 20 20 20 20-8.9 20-20c0-1.3-.1-2.4-.4-3.5" />
        <path fill="#FF3D00" d="m6.3 14.7 6.6 4.8C14.7 15.1 19 12 24 12c3.1 0 5.8 1.2 7.9 3l5.7-5.7C34 6.1 29.3 4 24 4 16.3 4 9.7 8.3 6.3 14.7" />
        <path fill="#4CAF50" d="M24 44c5.2 0 9.9-2 13.4-5.2l-6.2-5.2A11.9 11.9 0 0 1 24 36c-5.2 0-9.6-3.3-11.3-7.9l-6.5 5C9.5 39.6 16.2 44 24 44" />
        <path fill="#1976D2" d="M43.6 20.5H42V20H24v8h11.3a12 12 0 0 1-4.1 5.6l6.2 5.2C37 39.2 44 34 44 24c0-1.3-.1-2.4-.4-3.5" />
      </svg>
      {{ $t('auth.google') }}
    </button>
  </template>
</template>

<style scoped>
.divider {
  display: flex;
  align-items: center;
  gap: 12px;
  color: var(--text-muted);
  font-size: 0.85rem;
}

.divider::before,
.divider::after {
  content: '';
  flex: 1;
  border-top: 1px solid var(--border);
}

.google {
  gap: 10px;
}
</style>
