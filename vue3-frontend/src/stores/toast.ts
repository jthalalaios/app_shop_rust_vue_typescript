import { defineStore } from 'pinia'
import { ref } from 'vue'

import { ApiError } from '@/api/http'

export type ToastKind = 'success' | 'error' | 'info'

export interface Toast {
  id: number
  kind: ToastKind
  message: string
}

export const useToastStore = defineStore('toast', () => {
  const toasts = ref<Toast[]>([])
  let nextId = 1

  function push(message: string, kind: ToastKind = 'info', ttl = 4000): void {
    const id = nextId++
    toasts.value.push({ id, kind, message })
    if (toasts.value.length > 4) toasts.value.shift()
    setTimeout(() => dismiss(id), ttl)
  }

  function dismiss(id: number): void {
    toasts.value = toasts.value.filter((t) => t.id !== id)
  }

  const success = (message: string) => push(message, 'success')

  /** Shows the API's message (never raw internals) */
  function error(err: unknown, fallback = 'Something went wrong.'): void {
    const message = err instanceof ApiError ? err.message : fallback
    push(message, 'error', 6000)
  }

  return { toasts, push, dismiss, success, error }
})
