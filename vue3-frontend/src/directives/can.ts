// v-can="'catalog.manage'" (or an array: any of them) removes the element when the user lacks
// the permission. UX only: the API enforces every permission on its own.

import type { Directive } from 'vue'

import type { Permission } from '@/auth/permissions'
import { useAuthStore } from '@/stores/auth'

type Value = Permission | Permission[]

function allowed(value: Value): boolean {
  const auth = useAuthStore()
  return Array.isArray(value) ? auth.canAny(value) : auth.can(value)
}

function apply(el: HTMLElement, value: Value): void {
  el.style.display = allowed(value) ? '' : 'none'
  if (!allowed(value)) el.setAttribute('aria-hidden', 'true')
  else el.removeAttribute('aria-hidden')
}

export const vCan: Directive<HTMLElement, Value> = {
  mounted: (el, binding) => apply(el, binding.value),
  updated: (el, binding) => apply(el, binding.value),
}

declare module 'vue' {
  interface GlobalDirectives {
    vCan: typeof vCan
  }
}
