// Shopping cart, kept in localStorage so it survives reloads (also for guests).
// Prices here are display snapshots only: the API recomputes the total from the database.

import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'

import type { Product } from '@/api/types'

const STORAGE_KEY = 'shop.cart.v1'
export const MAX_LINES = 50
export const MAX_QUANTITY = 100

export interface CartLine {
  product_id: number
  name: string
  price_cents: number
  image_url: string | null
  category_name: string
  stock: number
  quantity: number
}

function load(): CartLine[] {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '[]') as unknown
    if (!Array.isArray(raw)) return []
    return raw.filter(
      (l): l is CartLine =>
        typeof l === 'object' && l !== null && Number.isInteger(l.product_id) && Number.isInteger(l.quantity) && l.quantity > 0,
    )
  } catch {
    return []
  }
}

/** 128 random bits as hex; getRandomValues also works on plain http (randomUUID does not) */
function newKey(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16))
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('')
}

export const useCartStore = defineStore('cart', () => {
  const lines = ref<CartLine[]>(load())
  /** Idempotency key of the current checkout attempt: a retried submit never orders twice */
  const checkoutKey = ref(newKey())

  const count = computed(() => lines.value.reduce((sum, l) => sum + l.quantity, 0))
  const subtotalCents = computed(() => lines.value.reduce((sum, l) => sum + l.price_cents * l.quantity, 0))

  watch(
    lines,
    (value) => {
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(value))
      } catch {
        /* storage full or disabled: the cart lives in memory */
      }
      // The order content changed: this is a new checkout, not a retry
      checkoutKey.value = newKey()
    },
    { deep: true },
  )

  function maxFor(line: Pick<CartLine, 'stock'>): number {
    return Math.max(0, Math.min(line.stock, MAX_QUANTITY))
  }

  /** Returns false when the product cannot be added (out of stock, cart full) */
  function add(product: Product, quantity = 1): boolean {
    const existing = lines.value.find((l) => l.product_id === product.id)
    if (existing) {
      existing.stock = product.stock
      existing.price_cents = product.price_cents
      const next = Math.min(existing.quantity + quantity, maxFor(existing))
      if (next === existing.quantity) return false
      existing.quantity = next
      return true
    }
    if (lines.value.length >= MAX_LINES || product.stock < 1) return false
    lines.value.push({
      product_id: product.id,
      name: product.name,
      price_cents: product.price_cents,
      image_url: product.image_url,
      category_name: product.category_name,
      stock: product.stock,
      quantity: Math.min(quantity, maxFor(product)),
    })
    return true
  }

  function setQuantity(productId: number, quantity: number): void {
    const line = lines.value.find((l) => l.product_id === productId)
    if (!line) return
    if (quantity < 1) return remove(productId)
    line.quantity = Math.min(Math.floor(quantity), Math.max(1, maxFor(line)))
  }

  function remove(productId: number): void {
    lines.value = lines.value.filter((l) => l.product_id !== productId)
  }

  function clear(): void {
    lines.value = []
  }

  /** The order changed in another way (e.g. the payment currency): a new checkout, not a retry */
  function renewCheckoutKey(): void {
    checkoutKey.value = newKey()
  }

  return { lines, count, subtotalCents, checkoutKey, add, setQuantity, remove, clear, maxFor, renewCheckoutKey }
})
