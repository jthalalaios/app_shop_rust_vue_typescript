// Labels for API enums (roles, statuses), typed so a new enum value without a translation
// fails the typecheck.

import type { ConversationStatus, OrderStatus, Role } from '@/api/types'

import { t } from './index'

export const roleLabel = (role: Role): string => t(`roles.${role}` as const)
export const orderStatusLabel = (status: OrderStatus): string => t(`order_status.${status}` as const)
export const conversationStatusLabel = (status: ConversationStatus): string => t(`support.status.${status}` as const)
