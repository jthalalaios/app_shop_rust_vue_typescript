// Mirrors the Rust API resources (rust-api/src/http/resources, models).
// Money: integer minor units. Base-currency (EUR) amounts are `*_cents`; amounts in the order's
// own currency are `*_minor` with `currency_minor_unit` decimals. Exchange rates are exact
// decimal strings (never floats in transit).

import type { Permission } from '@/auth/permissions'
import type { Locale } from '@/i18n'

export type Role = 'user' | 'operator' | 'admin'
export const ROLES: readonly Role[] = ['user', 'operator', 'admin']

export type OrderStatus = 'pending' | 'paid' | 'shipped' | 'delivered' | 'cancelled'
export type PaymentStatus = 'pending' | 'requires_action' | 'processing' | 'succeeded' | 'failed' | 'cancelled' | 'refunded'
export const ORDER_STATUSES: readonly OrderStatus[] = ['pending', 'paid', 'shipped', 'delivered', 'cancelled']

/** Mirrors OrderStatus::can_become in the API (the API enforces it; this only drives the UI) */
export const NEXT_STATUSES: Record<OrderStatus, OrderStatus[]> = {
  pending: ['paid', 'cancelled'],
  paid: ['shipped', 'cancelled'],
  shipped: ['delivered'],
  delivered: [],
  cancelled: [],
}

export interface PageMeta {
  current_page: number
  per_page: number
  total: number
  last_page: number
  from: number | null
  to: number | null
}

export interface Paginated<T> {
  data: T[]
  meta: PageMeta
}

export interface Me {
  id: number
  name: string
  email: string
  role: Role
  permissions: Permission[]
  token_expires_at: string
}

export interface User {
  id: number
  name: string
  email: string
  role: Role
  permissions: Permission[]
  is_active: boolean
  locale: Locale
  currency: string
  avatar_url: string | null
  /** False for accounts created with Google that never set a password */
  has_password: boolean
  /** Null until the owner follows the emailed link (cannot sign in with a password before) */
  email_verified_at: string | null
  last_login_at: string | null
  created_at: string
  updated_at: string
}

export interface Profile extends User {
  google_linked: boolean
}

export interface TokenResponse {
  token: string
  token_type: 'Bearer'
  expires_at: string
  user: User
}

/** Registration accepted: the account must be verified before signing in */
export interface RegisterResponse {
  message: string
  email: string
  verification_required: boolean
  /** Seconds before another verification email may be requested */
  resend_cooldown: number
}

/** A localised confirmation from the API (email verified, verification link sent) */
export interface NoticeResponse {
  message: string
  email?: string
  resend_cooldown?: number
}

export interface Category {
  id: number
  name: string
  slug: string
  product_count: number
  created_at: string
}

export interface Product {
  id: number
  name: string
  slug: string
  description: string
  price_cents: number
  stock: number
  image_url: string | null
  is_active: boolean
  /** Optimistic lock: send it back with an edit; a newer one on the server means 409 */
  version: number
  category_id: number
  category_name: string
  category_slug: string
  created_at: string
  updated_at: string
}

export type ProductSort = 'newest' | 'price_asc' | 'price_desc' | 'name'

export interface ProductQuery {
  page?: number
  per_page?: number
  search?: string
  category_id?: number
  min_price?: number
  max_price?: number
  in_stock?: boolean
  sort?: ProductSort
  status?: 'active' | 'inactive' | 'all'
}

export interface ProductInput {
  category_id: number
  name: string
  description: string
  price_cents: number
  stock: number
  image_url: string | null
  is_active: boolean
  version?: number
}

export interface OrderItem {
  id: number
  product_id: number | null
  product_name: string
  unit_price_cents: number
  quantity: number
  line_total_cents: number
  currency_unit_price_minor: number
  currency_line_total_minor: number
}

export interface Order {
  id: number
  user_id: number
  user_name: string
  user_email: string
  status: OrderStatus
  total_cents: number
  /** What the customer was charged in, and the rate locked in at checkout */
  currency: string
  exchange_rate: string
  currency_minor_unit: number
  currency_total_minor: number
  item_count: number
  shipping_name: string
  shipping_address: string
  shipping_city: string
  shipping_postal_code: string
  notes: string | null
  /** Still unpaid then, the order is cancelled and its stock released (null: no deadline) */
  payment_due_at: string | null
  created_at: string
  updated_at: string
  items?: OrderItem[]
}

/** A payment of an order (the API's ledger; the provider is the source of truth) */
export interface Payment {
  id: number
  order_id: number
  user_id: number
  /** 'stripe' | 'fake' | ... */
  provider: string
  provider_payment_id: string | null
  status: PaymentStatus
  amount_minor: number
  currency: string
  currency_minor_unit: number
  amount_refunded_minor: number
  /** Succeeded but cannot pay its order: being refunded */
  refund_due: boolean
  /** The last decline while the customer may still retry */
  failure_code: string | null
  failure_message: string | null
  last_synced_at: string | null
  succeeded_at: string | null
  failed_at: string | null
  cancelled_at: string | null
  refunded_at: string | null
  created_at: string
  updated_at: string
  /** Only in the payer's own start / resume response, while something is left to do */
  client_secret?: string
}

export interface PaymentsMeta {
  enabled: boolean
  provider: string | null
  /** Stripe.js key (public) */
  publishable_key: string | null
  /** Real money (live keys) or test mode */
  livemode: boolean
  /** Minutes an order may stay unpaid before it is cancelled (null: never) */
  unpaid_order_timeout_minutes: number | null
}

export interface CreateOrderInput {
  items: { product_id: number; quantity: number }[]
  shipping_name: string
  shipping_address: string
  shipping_city: string
  shipping_postal_code: string
  notes: string | null
  currency?: string
  /** The rate the customer was shown; the API refuses (409 currency.rate_changed) if it moved since */
  expected_rate?: string
}

export interface DashboardStats {
  users_total: number
  users_new_7d: number
  products_total: number
  products_active: number
  products_low_stock: number
  orders_total: number
  orders_pending: number
  orders_paid: number
  orders_shipped: number
  orders_delivered: number
  orders_cancelled: number
  revenue_cents: number
}

export interface Meta {
  app_name: string
  base_currency: string
  locales: Locale[]
  google_login: boolean
  chat_cooldown_seconds: number
  payments: PaymentsMeta
}

export interface Currency {
  code: string
  name: string
  symbol: string
  /** ISO 4217 decimals: 2 for EUR, 0 for JPY */
  minor_unit: number
  /** Units per 1 base currency, exact decimal string; null until first fetched */
  rate: string | null
  is_base: boolean
  is_active: boolean
  rate_updated_at: string | null
  /** Offered right now (active, rate known and fresh) */
  available: boolean
}

/** State of the hourly exchange-rate job (GET /admin/currencies/sync) */
export interface SyncStatus {
  enabled: boolean
  refresh_interval_minutes: number
  /** Waits after the 1st, 2nd, ... consecutive failure; the last one repeats */
  retry_delays_seconds: number[]
  next_attempt_at: string
  consecutive_failures: number
  last_attempt_at: string | null
  last_success_at: string | null
  last_error: string | null
}

export interface RefreshReport {
  applied: number
  /** Currencies whose new rate moved implausibly far and was not applied */
  held_back: string[]
  provider_updated_at: string | null
}

// Global chat

/** Someone with the app open right now: public name and role only */
export interface OnlineUser {
  id: number
  name: string
  role: Role
}

/** Who is online, grouped as the chat shows it */
export interface PresenceSnapshot {
  /** Everyone online, listed or not */
  total: number
  administrators: OnlineUser[]
  operators: OnlineUser[]
  members: OnlineUser[]
  /** More members are online than listed */
  members_truncated: boolean
}

export interface ChatMessage {
  id: number
  body: string
  created_at: string
  user_id: number
  user_name: string
  user_role: Role
}

export interface ChatStatus {
  muted: boolean
  mute_expires_at: string | null
  mute_reason: string | null
  cooldown_seconds: number
  can_moderate: boolean
}

export interface ChatHistory {
  data: ChatMessage[]
  has_more: boolean
  me: ChatStatus
}

export interface Mute {
  user_id: number
  reason: string | null
  expires_at: string | null
  created_at: string
}

export interface MuteListItem {
  user_id: number
  user_name: string
  user_email: string
  user_role: Role
  muted_by: number | null
  muted_by_name: string | null
  reason: string | null
  expires_at: string | null
  created_at: string
}

// Support conversations

export type ConversationStatus = 'waiting' | 'active' | 'closed'
export type SupportScope = 'own' | 'queue' | 'mine' | 'all'

export interface Conversation {
  id: number
  order_id: number
  customer_id: number
  customer_name: string
  operator_id: number | null
  operator_name: string | null
  status: ConversationStatus
  subject: string
  created_at: string
  accepted_at: string | null
  closed_at: string | null
  updated_at: string
}

export interface SupportMessage {
  id: number
  conversation_id: number
  sender_id: number | null
  sender_name: string | null
  sender_role: Role | null
  body: string
  created_at: string
}

export interface ConversationWithMessages extends Conversation {
  messages: SupportMessage[]
}
