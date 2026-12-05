import { defineStore } from 'pinia'
import { ref } from 'vue'

import { ApiError } from '@/api/http'
import { t } from '@/i18n'

export type ToastKind = 'success' | 'error' | 'info' | 'warning'

export interface ToastAction {
  label: string
  /** Router location to open */
  to: string
}

export interface Toast {
  id: number
  kind: ToastKind
  message: string
  action?: ToastAction
}

const MAX_VISIBLE = 4

export const useToastStore = defineStore('toast', () => {
  const toasts = ref<Toast[]>([])
  let nextId = 1

  function push(message: string, kind: ToastKind = 'info', ttl = 4000, action?: ToastAction): void {
    const id = nextId++
    toasts.value.push({ id, kind, message, action })
    if (toasts.value.length > MAX_VISIBLE) toasts.value.shift()
    setTimeout(() => dismiss(id), ttl)
  }

  function dismiss(id: number): void {
    toasts.value = toasts.value.filter((toast) => toast.id !== id)
  }

  const success = (message: string) => push(message, 'success')
  /** Something the user must act on (e.g. verify their email): stays longer */
  const warning = (message: string) => push(message, 'warning', 8000)

  /**
   * Shows what went wrong: the API's message (translated server side, with a reference for
   * 5xx), else the given fallback. Internals (stack traces, raw exceptions) are never shown.
   */
  function error(err: unknown, fallback?: string): void {
    const message = err instanceof ApiError ? err.display : (fallback ?? t('errors.generic'))
    push(message, 'error', 6000)
  }

  return { toasts, push, dismiss, success, warning, error }
})
