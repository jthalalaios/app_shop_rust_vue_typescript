// Stripe.js, loaded on demand from js.stripe.com: Stripe requires it to be served by Stripe
// (never bundled or self-hosted, for PCI compliance). Card fields live in Stripe's own iframes,
// so card data never touches this app. Only the few calls the payment panel uses are typed.

export interface StripeError {
  type: string
  code?: string
  decline_code?: string
  message?: string
}

export interface StripePaymentElement {
  mount(target: HTMLElement): void
  destroy(): void
  on(event: 'ready', handler: () => void): void
}

export interface StripeElements {
  create(type: 'payment', options?: { layout?: 'tabs' | 'accordion' }): StripePaymentElement
  /** Validates the form (and collects wallet details) before confirming */
  submit(): Promise<{ error?: StripeError }>
}

export interface StripeClient {
  elements(options: { clientSecret: string; locale?: string; appearance?: { theme?: 'stripe' | 'night' | 'flat' } }): StripeElements
  confirmPayment(options: {
    elements: StripeElements
    confirmParams: { return_url: string }
    /** Stay on the page unless the payment method needs a redirect (some banks, wallets) */
    redirect: 'if_required'
  }): Promise<{ error?: StripeError; paymentIntent?: { id: string; status: string } }>
}

declare global {
  interface Window {
    Stripe?: (publishableKey: string) => StripeClient
  }
}

const STRIPE_JS = 'https://js.stripe.com/v3/'
const LOAD_TIMEOUT_MS = 15_000

let script: Promise<void> | null = null
const clients = new Map<string, StripeClient>()

function loadScript(): Promise<void> {
  if (window.Stripe) return Promise.resolve()
  script ??= new Promise<void>((resolve, reject) => {
    const el = document.createElement('script')
    el.src = STRIPE_JS
    el.async = true
    const fail = (message: string) => {
      clearTimeout(timer)
      el.remove()
      // A later attempt (network back) may try again
      script = null
      reject(new Error(message))
    }
    const timer = setTimeout(() => fail('Stripe.js took too long to load'), LOAD_TIMEOUT_MS)
    el.onload = () => {
      clearTimeout(timer)
      if (window.Stripe) resolve()
      else fail('Stripe.js loaded but did not initialise')
    }
    el.onerror = () => fail('Stripe.js could not be loaded')
    document.head.appendChild(el)
  })
  return script
}

/** The Stripe client for a publishable key (one per key, as Stripe recommends) */
export async function stripeClient(publishableKey: string): Promise<StripeClient> {
  await loadScript()
  let client = clients.get(publishableKey)
  if (!client) {
    client = window.Stripe!(publishableKey)
    clients.set(publishableKey, client)
  }
  return client
}
