<script setup lang="ts">
// The order page's payment card. The owner of a pending order pays here: the API opens (or
// resumes) the order's one payment, Stripe's Payment Element collects the card in Stripe's own
// iframes, and the API reads the outcome back from Stripe. Live updates (`payment.updated`)
// keep it current when the bank answers later (3-D Secure, bank debits, refunds).
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { paymentsApi } from '@/api'
import { ApiError } from '@/api/http'
import type { Order, Payment, PaymentStatus } from '@/api/types'
import { locale, t } from '@/i18n'
import { paymentStatusLabel } from '@/i18n/labels'
import { stripeClient, type StripeClient, type StripeElements, type StripePaymentElement } from '@/payments/stripe'
import * as socket from '@/realtime/socket'
import { useAuthStore } from '@/stores/auth'
import { useCurrencyStore } from '@/stores/currency'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatMinor } from '@/utils/format'

const props = defineProps<{ order: Order }>()
const emit = defineEmits<{ changed: [] }>()

const auth = useAuthStore()
const currency = useCurrencyStore()
const toast = useToastStore()
const route = useRoute()
const router = useRouter()

const payment = ref<Payment | null>(null)
const loaded = ref(false)
const busy = ref(false)
const error = ref<string | null>(null)
/** Stripe's form is mounted and waiting for the customer */
const formOpen = ref(false)
const formReady = ref(false)
const mountEl = ref<HTMLElement | null>(null)

let stripe: StripeClient | null = null
let elements: StripeElements | null = null
let element: StripePaymentElement | null = null

const settings = computed(() => currency.meta?.payments ?? null)
const isOwner = computed(() => props.order.user_id === auth.user?.id)
/** The customer still has to act on this payment */
const awaitingCustomer = computed(() => payment.value?.status === 'pending' || payment.value?.status === 'requires_action')
const canPay = computed(
  () =>
    isOwner.value &&
    props.order.status === 'pending' &&
    settings.value?.enabled === true &&
    (payment.value === null || awaitingCustomer.value || ['failed', 'cancelled', 'refunded'].includes(payment.value.status)) &&
    // Past the deadline only a payment already under way may finish
    (!overdue.value || awaitingCustomer.value),
)
/** The order's payment deadline, while it still applies */
const dueAt = computed(() => (props.order.status === 'pending' && payment.value?.status !== 'processing' ? props.order.payment_due_at : null))
const overdue = computed(() => dueAt.value !== null && new Date(dueAt.value).getTime() <= Date.now())
const visible = computed(() => loaded.value && (payment.value !== null || (isOwner.value && props.order.status === 'pending')))

const BADGES: Record<PaymentStatus, string> = {
  pending: 'badge-warning',
  requires_action: 'badge-warning',
  processing: 'badge-info',
  succeeded: 'badge-success',
  failed: 'badge-danger',
  cancelled: 'badge-danger',
  refunded: 'badge-primary',
}

function money(minor: number): string {
  const p = payment.value
  return p ? formatMinor(minor, p.currency, p.currency_minor_unit) : formatMinor(minor, props.order.currency, props.order.currency_minor_unit)
}

const modeNote = computed(() => {
  if (settings.value?.provider === 'fake') return t('payment.fake_mode')
  if (settings.value?.provider === 'stripe') return settings.value.livemode ? t('payment.secure') : `${t('payment.secure')} ${t('payment.test_mode')}`
  return null
})

/** Shows a payment the API returned; announces a change of status once */
function update(next: Payment): void {
  const before = payment.value?.status
  payment.value = next
  if (next.status !== 'pending' && next.status !== 'requires_action') closeForm()
  if (before !== undefined && before !== next.status) {
    if (next.status === 'succeeded') toast.success(t('payment.paid_toast'))
    emit('changed')
  }
}

async function load(): Promise<void> {
  try {
    update(await paymentsApi.get(props.order.id))
  } catch (err) {
    if (!(err instanceof ApiError && err.status === 404)) toast.error(err)
  } finally {
    loaded.value = true
  }
}

/** Opens or resumes the payment (the API makes repeating this safe), then shows Stripe's form */
async function start(): Promise<void> {
  busy.value = true
  error.value = null
  try {
    const next = await paymentsApi.start(props.order.id)
    const hadPayment = payment.value !== null
    update(next)
    if (!hadPayment && next.status === 'succeeded') {
      // Instant providers (fake) succeed in the same call: `update` saw no previous status
      toast.success(t('payment.paid_toast'))
      emit('changed')
    }
    const key = settings.value?.provider === 'stripe' ? settings.value.publishable_key : null
    if (next.client_secret && key) await openForm(key, next.client_secret)
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : t('payment.form_failed')
  } finally {
    busy.value = false
  }
}

async function openForm(publishableKey: string, clientSecret: string): Promise<void> {
  if (formOpen.value) return
  stripe = await stripeClient(publishableKey)
  formOpen.value = true
  formReady.value = false
  await nextTick()
  if (!mountEl.value) return
  elements = stripe.elements({ clientSecret, locale: locale.value, appearance: { theme: 'stripe' } })
  element = elements.create('payment', { layout: 'tabs' })
  element.on('ready', () => (formReady.value = true))
  element.mount(mountEl.value)
}

function closeForm(): void {
  element?.destroy()
  element = null
  elements = null
  formOpen.value = false
  formReady.value = false
}

/** Where Stripe sends the customer back after a redirect-based method (some banks, wallets) */
function returnUrl(): string {
  return new URL(router.resolve({ name: 'order', params: { id: props.order.id } }).href, window.location.origin).toString()
}

async function confirm(): Promise<void> {
  if (!stripe || !elements) return
  busy.value = true
  error.value = null
  try {
    const submitted = await elements.submit()
    if (submitted.error) {
      // Incomplete or invalid fields: Stripe shows them inline, in the customer's language
      error.value = submitted.error.message ?? t('payment.declined_generic')
      return
    }
    const result = await stripe.confirmPayment({ elements, confirmParams: { return_url: returnUrl() }, redirect: 'if_required' })
    if (result.error) {
      error.value = result.error.message ?? t('payment.declined_generic')
      return
    }
    // Ask the API to read the outcome from Stripe now instead of waiting for the webhook
    update(await paymentsApi.start(props.order.id))
  } catch (err) {
    error.value = err instanceof ApiError ? err.message : t('payment.declined_generic')
  } finally {
    busy.value = false
  }
}

let offUpdated: (() => void) | null = null
let offResync: (() => void) | null = null

onMounted(async () => {
  offUpdated = socket.on('payment.updated', (event) => {
    if (event.order_id === props.order.id) void load()
  })
  offResync = socket.on('system.resync', () => void load())

  // Back from a redirect-based payment method: Stripe appended the PaymentIntent and its client
  // secret to the URL. Strip them (secrets do not belong in history), then refresh from Stripe.
  if (typeof route.query.payment_intent === 'string') {
    await router.replace({ query: {} })
    await load()
    if (isOwner.value) await start()
    return
  }
  // Fresh from checkout: open Stripe's form right away. Never with the instant (fake) provider,
  // where starting *is* paying: that must stay an explicit click.
  const fromCheckout = route.query.pay === '1'
  if (fromCheckout) await router.replace({ query: {} })
  await load()
  if (fromCheckout && canPay.value && settings.value?.provider === 'stripe') await start()
})

onBeforeUnmount(() => {
  offUpdated?.()
  offResync?.()
  closeForm()
})

// The order page reloads the order after a change; a cancellation closes the form
watch(
  () => props.order.status,
  (status) => {
    if (status !== 'pending') closeForm()
  },
)
</script>

<template>
  <section v-if="visible" class="card payment" aria-live="polite">
    <div class="card-body stack">
      <div class="head">
        <h2 class="card-title">{{ $t('payment.title') }}</h2>
        <span v-if="payment" class="badge" :class="BADGES[payment.status]">{{ paymentStatusLabel(payment.status) }}</span>
      </div>

      <template v-if="payment">
        <p v-if="payment.status === 'succeeded' && payment.succeeded_at">
          {{ $t('payment.paid', { amount: money(payment.amount_minor), date: formatDateTime(payment.succeeded_at) }) }}
        </p>
        <p v-else-if="payment.status === 'refunded' && payment.refunded_at">
          {{ $t('payment.refunded', { amount: money(payment.amount_refunded_minor), date: formatDateTime(payment.refunded_at) }) }}
        </p>
        <p v-else-if="payment.status === 'processing'" class="muted">{{ $t('payment.processing') }}</p>
        <p v-else-if="payment.status === 'requires_action'" class="muted">{{ $t('payment.requires_action') }}</p>
        <p v-else-if="payment.status === 'failed' && payment.failure_code === 'order_closed'" class="muted">{{ $t('payment.voided') }}</p>
        <p v-else-if="payment.status === 'failed'" class="muted">{{ $t('payment.failed') }}</p>
        <p v-else-if="payment.status === 'cancelled'" class="muted">{{ $t('payment.cancelled') }}</p>

        <p v-if="payment.refund_due" class="alert alert-info">
          {{ $t('payment.refund_due', { amount: money(payment.amount_minor - payment.amount_refunded_minor) }) }}
        </p>
        <p v-else-if="payment.status === 'succeeded' && payment.amount_refunded_minor > 0" class="muted">
          {{ $t('payment.partially_refunded', { amount: money(payment.amount_refunded_minor) }) }}
        </p>
        <p v-if="payment.status === 'pending' && (payment.failure_message || payment.failure_code)" class="field-error">
          {{ $t('payment.declined', { reason: payment.failure_message ?? payment.failure_code ?? '' }) }}
        </p>
        <p v-if="!isOwner && payment.provider_payment_id" class="muted small reference">
          {{ $t('payment.reference', { provider: payment.provider, id: payment.provider_payment_id }) }}
        </p>
      </template>

      <p v-if="isOwner && order.status === 'pending' && settings?.enabled === false" class="muted">{{ $t('payment.disabled') }}</p>
      <p v-else-if="isOwner && dueAt && overdue && !awaitingCustomer" class="alert" role="status">{{ $t('payment.expired') }}</p>
      <p v-else-if="isOwner && dueAt" class="muted">{{ $t('payment.due', { date: formatDateTime(dueAt) }) }}</p>

      <div v-show="formOpen" ref="mountEl" class="stripe-form" />
      <p v-if="error" class="field-error" role="alert">{{ error }}</p>

      <button v-if="formOpen" class="btn btn-primary btn-block" type="button" :disabled="busy || !formReady" @click="confirm">
        {{ busy ? $t('payment.paying') : $t('payment.pay', { amount: money(payment?.amount_minor ?? order.currency_total_minor) }) }}
      </button>
      <button v-else-if="canPay" class="btn btn-primary btn-block" type="button" :disabled="busy" @click="start">
        {{
          busy
            ? $t('payment.starting')
            : awaitingCustomer
              ? $t('payment.continue')
              : $t('payment.pay', { amount: money(order.currency_total_minor) })
        }}
      </button>

      <p v-if="modeNote && (canPay || formOpen)" class="muted small">{{ modeNote }}</p>
    </div>
  </section>
</template>

<style scoped>
.payment {
  margin-bottom: 24px;
}

.head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.head .card-title {
  margin: 0;
}

.stripe-form {
  min-height: 40px;
}

.reference {
  word-break: break-all;
}

.small {
  font-size: 0.85rem;
}

p {
  margin: 0;
}
</style>
