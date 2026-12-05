<script setup lang="ts">
// "Check your inbox" panel with a resend button and its cooldown. Shown after registering
// and when a password sign-in is refused because the address is not verified yet.
import { computed, onBeforeUnmount, ref, watch } from 'vue'

import { authApi } from '@/api'
import { ApiError } from '@/api/http'
import { t } from '@/i18n'
import { useToastStore } from '@/stores/toast'

const props = withDefaults(
  defineProps<{
    email: string
    /** `registered`: just signed up. `unverified`: a sign-in was refused. */
    variant: 'registered' | 'unverified'
    /** Seconds before the first resend is allowed (the API's `resend_cooldown`) */
    cooldown?: number
  }>(),
  { cooldown: 0 },
)

const toast = useToastStore()
const remaining = ref(0)
const sending = ref(false)
let timer: ReturnType<typeof setInterval> | null = null

function startCooldown(seconds: number): void {
  if (timer) clearInterval(timer)
  remaining.value = Math.max(0, Math.ceil(seconds))
  if (remaining.value === 0) return
  timer = setInterval(() => {
    remaining.value -= 1
    if (remaining.value <= 0 && timer) {
      clearInterval(timer)
      timer = null
    }
  }, 1000)
}

// A new address (another sign-in attempt) starts from the given cooldown
watch(
  () => [props.email, props.cooldown] as const,
  ([, seconds]) => startCooldown(seconds),
  { immediate: true },
)
onBeforeUnmount(() => {
  if (timer) clearInterval(timer)
})

const title = computed(() => (props.variant === 'registered' ? t('auth.verify.check_inbox') : t('auth.verify.unverified_title')))
const body = computed(() =>
  props.variant === 'registered'
    ? t('auth.verify.sent_to', { email: props.email })
    : t('auth.verify.unverified_body', { email: props.email }),
)

async function resend(): Promise<void> {
  if (sending.value || remaining.value > 0) return
  sending.value = true
  try {
    const res = await authApi.resendVerification(props.email)
    toast.success(res.message)
    startCooldown(res.resend_cooldown ?? 60)
  } catch (err) {
    // 429: the server's cooldown is the truth; show its message and count down
    if (err instanceof ApiError && err.status === 429) startCooldown(err.retryAfter ?? 60)
    toast.error(err)
  } finally {
    sending.value = false
  }
}
</script>

<template>
  <section class="notice" :class="variant" aria-live="polite">
    <div class="icon" aria-hidden="true">
      <svg viewBox="0 0 24 24" width="28" height="28" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
        <rect x="3" y="5" width="18" height="14" rx="2.5" />
        <path d="m4 7 8 6 8-6" />
      </svg>
    </div>
    <h2>{{ title }}</h2>
    <p>{{ body }}</p>
    <p class="muted hint">{{ $t('auth.verify.spam_hint') }}</p>
    <button class="btn btn-block" :class="variant === 'unverified' ? 'btn-primary' : ''" type="button" :disabled="sending || remaining > 0" @click="resend">
      <template v-if="sending">{{ $t('auth.verify.resending') }}</template>
      <template v-else-if="remaining > 0">{{ $t('auth.verify.resend_in', { seconds: remaining }) }}</template>
      <template v-else>{{ $t('auth.verify.resend') }}</template>
    </button>
  </section>
</template>

<style scoped>
.notice {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding: 20px;
  border-radius: var(--radius);
  background: var(--primary-soft);
  border: 1px solid var(--border);
  text-align: center;
}

.notice.unverified {
  background: var(--warning-soft);
}

.icon {
  display: grid;
  place-items: center;
  width: 56px;
  height: 56px;
  border-radius: 50%;
  background: var(--surface);
  color: var(--primary);
  box-shadow: var(--shadow-sm, none);
}

.unverified .icon {
  color: var(--warning);
}

h2 {
  margin: 4px 0 0;
  font-size: 1.15rem;
}

p {
  margin: 0;
  overflow-wrap: anywhere;
}

.hint {
  font-size: 0.85rem;
}

.btn {
  margin-top: 6px;
}
</style>
