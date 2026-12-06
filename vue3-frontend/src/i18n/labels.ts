// Labels for API enums (roles, statuses), typed so a new enum value without a translation
// fails the typecheck.

import type { ConversationStatus, OrderStatus, PaymentStatus, Role } from '@/api/types'

import { intlTag, t } from './index'

export const roleLabel = (role: Role): string => t(`roles.${role}` as const)
export const orderStatusLabel = (status: OrderStatus): string => t(`order_status.${status}` as const)
export const paymentStatusLabel = (status: PaymentStatus): string => t(`payment_status.${status}` as const)
const currencyNames = new Map<string, Intl.DisplayNames | null>()

/**
 * A currency's name in the selected language ("US Dollar", "Δολάριο ΗΠΑ") from the browser's
 * CLDR data; the API's English name when the runtime has none
 */
export function currencyName(code: string, fallback: string): string {
  const tag = intlTag.value
  if (!currencyNames.has(tag)) {
    try {
      currencyNames.set(tag, new Intl.DisplayNames(tag, { type: 'currency' }))
    } catch {
      currencyNames.set(tag, null)
    }
  }
  const name = currencyNames.get(tag)?.of(code)
  return name && name !== code ? name : fallback
}

export const conversationStatusLabel = (status: ConversationStatus): string => t(`support.status.${status}` as const)
